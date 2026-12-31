//! Moving files to another disk, for people who want the space but not to lose the file.
//!
//! The order is what keeps it safe: copy under a temporary name, read the copy back and compare,
//! give it its real name, and only then remove the original through [`remove::run`].

use crate::finder::digest;
use crate::guard::{self, plain};
use crate::measure::{in_cloud, Progress};
use crate::remove::{self, How, Report, Target};
use crate::settings::Settings;
use crate::{Env, Result};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub fn move_files(env: &Env, paths: &[PathBuf], to: &Path, progress: &Progress) -> Result<Report> {
    let to = match to.canonicalize() {
        Ok(p) if to.is_absolute() && p.is_dir() => guard::tidy(p),
        _ => return Err(format!("{} is not a folder", to.display())),
    };
    let settings = Settings::load(env);
    let mut problems = vec![];
    let mut copied: Vec<(PathBuf, Metadata)> = vec![];
    for path in paths {
        if progress.stopped() {
            break;
        }
        let done = guard::check(env, path).and_then(|_| {
            if settings.excludes(path) {
                return Err(format!("{} is on your list of things to leave alone", path.display()));
            }
            if remove::on_same_disk(path, &to) {
                return Err(format!("{} is already on that disk, so moving it would free nothing", path.display()));
            }
            copy(env, path, &to, progress)
        });
        match done {
            Ok(m) => copied.push((path.clone(), m)),
            Err(e) => problems.push(e),
        }
    }
    // A file that changed after it was copied is newer than its copy, so it stays.
    let (same, changed): (Vec<_>, Vec<_>) = copied.into_iter().partition(|(p, m)| p.symlink_metadata().is_ok_and(|n| unchanged(m, &n)));
    problems.extend(changed.iter().map(|(p, _)| format!("{} changed while it was being moved, so it is still here as well", p.display())));
    let targets = same.into_iter().map(|(path, _)| Target { label: path.file_name().unwrap_or_default().to_string_lossy().into(), path, how: How::Delete, keep_dir: false }).collect();
    let mut report = remove::run(env, &format!("Moved to {}", to.display()), targets, false);
    problems.into_iter().for_each(|p| report.problem(p));
    Ok(report)
}

fn unchanged(a: &Metadata, b: &Metadata) -> bool {
    a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

/// Leaves a checked copy of `path` in `to`, and returns what the original looked like.
fn copy(env: &Env, path: &Path, to: &Path, progress: &Progress) -> Result<Metadata> {
    let fail = |e: std::io::Error| format!("{}: {}", path.display(), plain(&e));
    let before = path.symlink_metadata().map_err(fail)?;
    if !before.is_file() || in_cloud(&before) || guard::is_app_data(env, path) {
        return Err(format!("{} is not a file of yours on this disk, so it was left alone", path.display()));
    }
    let room = remove::disks(to).into_iter().find(|d| d.main).map(|d| d.free);
    if room.is_some_and(|free| free < before.len() + (50 << 20)) {
        return Err(format!("There is not enough room for {}", path.display()));
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let part = to.join(format!(".{name}.buildr-clean-part"));
    let result = (|| {
        let hash = write_copy(path, &part, progress).map_err(fail)?;
        if digest(&part, false, progress) != Some(hash) {
            return Err(if progress.stopped() { "Stopped".into() } else { format!("The copy of {} did not match, so the original was kept", path.display()) });
        }
        if !path.symlink_metadata().is_ok_and(|now| unchanged(&before, &now)) {
            return Err(format!("{} changed while it was being copied, so it was left alone", path.display()));
        }
        std::fs::rename(&part, free_name(to, &name)).map_err(fail)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part); // our own unfinished copy
    }
    result.map(|_| before)
}

fn write_copy(path: &Path, part: &Path, progress: &Progress) -> std::io::Result<blake3::Hash> {
    let mut from = File::open(path)?;
    let m = from.metadata()?;
    // One left by a crash is ours to replace, but never follow a link somebody put there.
    let _ = std::fs::remove_file(part);
    let mut out = OpenOptions::new().write(true).create_new(true).open(part)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if progress.stopped() {
            return Err(std::io::Error::other("Stopped"));
        }
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        progress.add(0, n as u64);
    }
    // Finder tags, comments and permissions. Some disks cannot hold them, and that is no reason to stop.
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: both files are open, and a null state is documented as "none".
        unsafe { libc::fcopyfile(from.as_raw_fd(), out.as_raw_fd(), std::ptr::null_mut(), libc::COPYFILE_METADATA) };
    }
    if let Ok(time) = m.modified() {
        let _ = out.set_modified(time);
    }
    out.sync_all()?;
    progress.add(1, 0);
    Ok(hasher.finalize())
}

/// "film.mov", or "film (2).mov" when that is taken.
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    std::iter::once(dir.join(name)).chain((2..).map(|n| dir.join(format!("{stem} ({n}){ext}")))).find(|p| p.symlink_metadata().is_err()).expect("the list never ends")
}
