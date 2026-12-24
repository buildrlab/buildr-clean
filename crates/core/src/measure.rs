//! Walking folders and adding up what they really take on disk.

use crate::env::secs;
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

/// Shared with the screen, so a long scan can show that it is alive and be stopped.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

impl Progress {
    pub const fn new() -> Self {
        Progress { files: AtomicU64::new(0), bytes: AtomicU64::new(0), cancel: AtomicBool::new(false) }
    }

    pub fn reset(&self) {
        self.files.store(0, Relaxed);
        self.bytes.store(0, Relaxed);
    }

    pub fn add(&self, files: u64, bytes: u64) {
        self.files.fetch_add(files, Relaxed);
        self.bytes.fetch_add(bytes, Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.cancel.load(Relaxed)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub bytes: u64,
    pub files: u64,
    /// When anything inside last changed, in seconds since 1970.
    pub newest: u64,
}

/// Space a file takes on disk. Cloud files that are not downloaded take none.
#[cfg(unix)]
pub fn disk_bytes(m: &Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    m.blocks() * 512
}

#[cfg(windows)]
pub fn disk_bytes(m: &Metadata) -> u64 {
    if in_cloud(m) {
        0
    } else {
        m.len()
    }
}

/// True for a cloud file that is only a placeholder here. Reading one would download it.
pub fn in_cloud(m: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS
        return m.file_attributes() & (0x1000 | 0x40000 | 0x400000) != 0;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        return m.st_flags() & 0x4000_0000 != 0; // SF_DATALESS
    }
    #[allow(unreachable_code)]
    {
        let _ = m;
        false
    }
}

/// Identity and number of names a file has, so shared files are not counted twice.
#[cfg(unix)]
pub fn link_info(m: &Metadata) -> Option<((u64, u64), u64)> {
    use std::os::unix::fs::MetadataExt;
    Some(((m.dev(), m.ino()), m.nlink()))
}

#[cfg(windows)]
pub fn link_info(_: &Metadata) -> Option<((u64, u64), u64)> {
    None
}

pub fn modified(m: &Metadata) -> u64 {
    m.modified().map(secs).unwrap_or(0)
}

/// Visits every file under `root` on all cores. Never follows links, never leaves the disk it
/// started on, and enters a folder only when `enter` agrees.
pub fn walk(root: &Path, progress: &Progress, enter: &(dyn Fn(&Path) -> bool + Sync), visit: &(dyn Fn(&Path, &Metadata) + Sync)) {
    let Ok(m) = root.symlink_metadata() else { return };
    if m.is_dir() {
        folder(root, device(&m), progress, enter, visit);
    } else if m.is_file() {
        count(progress, &m);
        visit(root, &m);
    }
}

fn count(progress: &Progress, m: &Metadata) {
    progress.add(1, disk_bytes(m));
}

#[cfg(unix)]
fn device(m: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::dev(m)
}

#[cfg(windows)]
fn device(_: &Metadata) -> u64 {
    0 // Other disks appear as junctions here, and those are never followed.
}

fn folder(dir: &Path, dev: u64, progress: &Progress, enter: &(dyn Fn(&Path) -> bool + Sync), visit: &(dyn Fn(&Path, &Metadata) + Sync)) {
    if progress.stopped() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut folders: Vec<PathBuf> = vec![];
    for entry in entries.flatten() {
        let Ok(m) = entry.metadata() else { continue }; // does not follow links
        let path = entry.path();
        if m.is_dir() {
            if device(&m) == dev && enter(&path) {
                folders.push(path);
            }
        } else if m.is_file() {
            count(progress, &m);
            visit(&path, &m);
        }
    }
    folders.par_iter().for_each(|f| folder(f, dev, progress, enter, visit));
}

/// How much space removing `path` would give back. A file with other names elsewhere (a hard
/// link, as pnpm and Git use) gives nothing back, so it is not counted.
pub fn size(path: &Path, progress: &Progress) -> Size {
    let (bytes, files, newest) = (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
    let shared: Mutex<HashMap<(u64, u64), u64>> = Mutex::default();
    walk(path, progress, &|_| true, &|_, m| {
        files.fetch_add(1, Relaxed);
        newest.fetch_max(modified(m), Relaxed);
        match link_info(m) {
            Some((id, names)) if names > 1 => {
                let mut shared = shared.lock().unwrap();
                let seen = shared.entry(id).or_default();
                *seen += 1;
                if *seen == names {
                    bytes.fetch_add(disk_bytes(m), Relaxed);
                }
            }
            _ => {
                bytes.fetch_add(disk_bytes(m), Relaxed);
            }
        }
    });
    let mut newest = newest.into_inner();
    if newest == 0 {
        newest = path.symlink_metadata().map(|m| modified(&m)).unwrap_or(0);
    }
    Size { bytes: bytes.into_inner(), files: files.into_inner(), newest }
}
