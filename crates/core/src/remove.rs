//! The only place that removes anything.
//!
//! A removal either deletes, or holds: a held file is moved to a private folder on the same disk,
//! which is instant, and can be put back until the holding time ends.

use crate::env::{now, read_json};
use crate::guard::{self, plain};
use crate::measure::{disk_bytes, shared_info, size, Progress};
use crate::settings::{write, Settings};
use crate::{Env, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

const HELD: &str = ".buildr-clean-held";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Delete,
    Hold,
}

impl How {
    /// What to do when the person did not say: delete what is safe, hold what might be missed.
    pub fn choose(settings: &Settings, asked: Option<How>, safe: bool) -> How {
        asked.unwrap_or(match settings.removal.as_str() {
            "hold" => How::Hold,
            "delete" => How::Delete,
            _ if safe => How::Delete,
            _ => How::Hold,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Target {
    pub path: PathBuf,
    /// What the person knows it as, such as "Slack cache".
    pub label: String,
    pub how: How,
    /// Empty the folder but leave the folder itself.
    pub keep_dir: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub id: String,
    pub time: u64,
    pub title: String,
    pub dry_run: bool,
    /// Given back to the disk now.
    pub freed: u64,
    /// Moved to the holding area, and given back later.
    pub held: u64,
    pub files: u64,
    pub items: Vec<Line>,
    pub problems: Vec<String>,
    pub problem_count: u64,
    /// Free space on the main disk before and after, as the system reports it.
    pub free_before: u64,
    pub free_after: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Line {
    pub label: String,
    pub bytes: u64,
    pub files: u64,
    pub held: bool,
}

impl Report {
    pub fn problem(&mut self, text: String) {
        self.problem_count += 1;
        if self.problems.len() < 30 {
            self.problems.push(text);
        }
    }

    fn line(&mut self, label: &str, bytes: u64, files: u64, held: bool) {
        self.files += files;
        *(if held { &mut self.held } else { &mut self.freed }) += bytes;
        match self.items.iter_mut().find(|l| l.label == label && l.held == held) {
            Some(l) => {
                l.bytes += bytes;
                l.files += files;
            }
            None => self.items.push(Line { label: label.into(), bytes, files, held }),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Held {
    from: PathBuf,
    to: PathBuf,
    bytes: u64,
    label: String,
    /// Fixed when it is held, so changing the setting later never shortens a promise already made.
    until: u64,
}

/// What the cleanup that is running now has done so far, for the screen.
pub static CLEANING: Progress = Progress::new();

/// Removes the targets, writes the result to the history and returns it.
pub fn run(env: &Env, title: &str, targets: Vec<Target>, dry_run: bool) -> Report {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let settings = Settings::load(env);
    let mut report = Report {
        id: format!("{}-{}-{}", now(), std::process::id(), NEXT.fetch_add(1, Relaxed)),
        time: now(),
        title: title.into(),
        dry_run,
        free_before: free_space(&env.home),
        ..Default::default()
    };
    CLEANING.reset();
    for target in &targets {
        if settings.excludes(&target.path) {
            report.problem(format!("{} is on your list of things to leave alone", target.path.display()));
            continue;
        }
        let paths = if target.keep_dir && target.path.is_dir() {
            // Check the folder's own place too, before looking inside it.
            if let Err(e) = guard::check(env, &target.path) {
                report.problem(e);
                continue;
            }
            let children = std::fs::read_dir(&target.path).map(|d| d.flatten().map(|e| e.path()).collect());
            children.unwrap_or_else(|_| vec![target.path.clone()])
        } else {
            vec![target.path.clone()]
        };
        for path in paths {
            if let Err(e) = one(env, &path, target, &mut report) {
                report.problem(e);
            }
        }
    }
    report.free_after = free_space(&env.home);
    if !dry_run {
        record(env, &report);
    }
    report
}

fn one(env: &Env, path: &Path, target: &Target, report: &mut Report) -> Result<()> {
    let is_link = path.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink());
    if is_link && target.keep_dir {
        // A link inside a cache folder: remove the link, never what it points to.
        if !report.dry_run {
            unlink(path).map_err(|e| format!("{}: {}", path.display(), plain(&e)))?;
        }
        return Ok(());
    }
    guard::check(env, path)?;
    let found = size(path, &Progress::default());
    if report.dry_run {
        report.line(&target.label, found.bytes, found.files, target.how == How::Hold);
        return Ok(());
    }
    if target.how == How::Hold {
        hold(env, path, &target.label, found.bytes, report)?;
        CLEANING.add(found.files, found.bytes);
        report.line(&target.label, found.bytes, found.files, true);
        return Ok(());
    }
    let mut done = Deleted::default();
    delete(path, &mut done);
    if done.files > 0 {
        report.line(&target.label, done.bytes, done.files, false);
    }
    report.problem_count += done.failed;
    report.problems.extend(done.problems.into_iter().take(30usize.saturating_sub(report.problems.len())));
    Ok(())
}

#[derive(Default)]
struct Deleted {
    bytes: u64,
    files: u64,
    failed: u64,
    problems: Vec<String>,
}

/// Deletes as much as it can. One file that is in use does not stop the rest.
fn delete(path: &Path, done: &mut Deleted) {
    let result = (|| {
        let m = path.symlink_metadata()?;
        if m.is_dir() {
            let before = done.failed;
            #[cfg(unix)]
            {
                // Go marks the folders of downloaded modules read-only, which protects their contents.
                use std::os::unix::fs::PermissionsExt;
                if m.permissions().mode() & 0o300 != 0o300 {
                    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
                }
            }
            for entry in std::fs::read_dir(path)? {
                delete(&entry?.path(), done);
            }
            // Something inside could not be removed, and that has been reported already.
            return if done.failed > before { Ok(()) } else { std::fs::remove_dir(path) };
        }
        let shared = shared_info(path, &m); // asked while the file is still there
        unlink(path)?;
        let bytes = if shared.is_none_or(|(_, names)| names <= 1) { disk_bytes(&m) } else { 0 };
        done.files += 1;
        done.bytes += bytes;
        CLEANING.add(1, bytes);
        Ok(())
    })();
    if let Err(e) = result {
        if e.kind() != std::io::ErrorKind::NotFound {
            done.failed += 1;
            if done.problems.len() < 30 {
                done.problems.push(format!("{}: {}", path.display(), plain(&e)));
            }
        }
    }
}

/// Removes one file or link.
fn unlink(path: &Path) -> std::io::Result<()> {
    let first = std::fs::remove_file(path);
    #[cfg(windows)]
    if first.is_err() {
        use std::os::windows::fs::FileTypeExt;
        let m = path.symlink_metadata()?;
        if m.file_type().is_symlink_dir() || (m.file_type().is_symlink() && !m.file_type().is_symlink_file()) {
            return std::fs::remove_dir(path);
        }
        if m.permissions().readonly() {
            let mut p = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)] // Windows only, where this clears one attribute
            p.set_readonly(false);
            std::fs::set_permissions(path, p)?;
            return std::fs::remove_file(path);
        }
    }
    first
}

fn manifest(env: &Env, run: &str) -> PathBuf {
    env.data.join("held").join(format!("{run}.jsonl"))
}

fn hold(env: &Env, path: &Path, label: &str, bytes: u64, report: &Report) -> Result<()> {
    let run = report.id.as_str();
    let until = report.time + Settings::load(env).hold_days * 86400;
    let fail = |e: std::io::Error| format!("{}: {}", path.display(), plain(&e));
    let name = path.file_name().unwrap_or_default();
    let mut root = env.data.join("held");
    for attempt in 0..2 {
        let mut n = 0;
        let slot = loop {
            let slot = root.join(run).join(n.to_string());
            if !slot.exists() {
                break slot;
            }
            n += 1;
        };
        if let Err(e) = std::fs::create_dir_all(&slot) {
            return Err(format!("{} could not be held for undo on its disk ({}). You can delete it instead", path.display(), plain(&e)));
        }
        let to = slot.join(name);
        // Written before the move, so a crash can never leave a held file nobody knows about.
        let line = serde_json::to_string(&Held { from: path.into(), to: to.clone(), bytes, label: label.into(), until }).map_err(|e| e.to_string())?;
        let file = manifest(env, run);
        std::fs::create_dir_all(env.data.join("held"))
            .and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(&file))
            .and_then(|mut f| writeln!(f, "{line}"))
            .map_err(fail)?;
        match std::fs::rename(path, &to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let _ = std::fs::remove_dir(&slot);
                if e.kind() == std::io::ErrorKind::CrossesDevices && attempt == 0 {
                    root = disk_root(path).join(HELD); // another disk: hold it there instead
                    continue;
                }
                return Err(fail(e));
            }
        }
    }
    Err(format!("{} could not be held for undo", path.display()))
}

/// The top folder of the disk that `path` is on.
fn disk_root(path: &Path) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let dev = |p: &Path| p.metadata().map(|m| m.dev()).ok();
        let start = path.parent().unwrap_or(path);
        let here = dev(start);
        start.ancestors().take_while(|p| dev(p) == here).last().unwrap_or(start).to_path_buf()
    }
    #[cfg(windows)]
    {
        path.ancestors().last().unwrap_or(path).to_path_buf()
    }
}

/// Whether two places share a disk. On a Mac one disk shows up under several top folders.
pub(crate) fn on_same_disk(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let dev = |p: &Path| p.metadata().map(|m| m.dev()).ok();
        dev(a) == dev(b)
    }
    #[cfg(windows)]
    {
        disk_root(a).to_string_lossy().eq_ignore_ascii_case(&disk_root(b).to_string_lossy())
    }
}

fn load_held(env: &Env, run: &str) -> Result<Vec<Held>> {
    // The id becomes a file name, so it may only look like one we made.
    if run.is_empty() || !run.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return Err("That is not one of our cleanups".into());
    }
    let text = std::fs::read_to_string(manifest(env, run)).map_err(|_| "Nothing from that cleanup is held any more".to_string())?;
    let ours = |p: &Path| p.starts_with(env.data.join("held")) || p.components().any(|c| c.as_os_str() == HELD);
    Ok(text
        .lines()
        .filter_map(|l| serde_json::from_str::<Held>(l).ok())
        .filter(|h| ours(&h.to) && h.to.symlink_metadata().is_ok())
        .collect())
}

#[derive(Debug, Serialize)]
pub struct Restored {
    pub restored: usize,
    pub problems: Vec<String>,
}

/// Puts everything from one cleanup back where it was, or with `only` just those paths.
pub fn restore(env: &Env, run: &str, only: Option<&[PathBuf]>) -> Result<Restored> {
    let mut out = Restored { restored: 0, problems: vec![] };
    for h in load_held(env, run)?.into_iter().filter(|h| only.is_none_or(|o| o.contains(&h.from))) {
        if h.from.symlink_metadata().is_ok() {
            out.problems.push(format!("{} was made again since, so the old one is still held", h.from.display()));
            continue;
        }
        let moved = h.from.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::rename(&h.to, &h.from));
        match moved {
            Ok(()) => out.restored += 1,
            Err(e) => out.problems.push(format!("{}: {}", h.from.display(), plain(&e))),
        }
    }
    if load_held(env, run)?.is_empty() {
        forget(env, run);
    }
    Ok(out)
}

/// Deletes what one cleanup is still holding, and returns the space given back.
pub fn purge(env: &Env, run: &str) -> Result<u64> {
    let mut done = Deleted::default();
    for h in load_held(env, run)? {
        delete(&h.to, &mut done);
    }
    if done.failed == 0 {
        forget(env, run);
    }
    Ok(done.bytes)
}

fn forget(env: &Env, run: &str) {
    let file = manifest(env, run);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    for h in text.lines().filter_map(|l| serde_json::from_str::<Held>(l).ok()) {
        // Only ever removes empty folders.
        for dir in h.to.ancestors().skip(1).take(2) {
            let _ = std::fs::remove_dir(dir);
        }
    }
    let _ = std::fs::remove_file(file);
}

#[derive(Debug, Serialize)]
pub struct HeldRun {
    pub id: String,
    pub time: u64,
    pub until: u64,
    pub bytes: u64,
    pub items: Vec<HeldItem>,
}

#[derive(Debug, Serialize)]
pub struct HeldItem {
    pub path: PathBuf,
    pub label: String,
    pub bytes: u64,
}

pub fn held(env: &Env) -> Vec<HeldRun> {
    let mut runs: Vec<HeldRun> = std::fs::read_dir(env.data.join("held"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".jsonl")?.to_string()))
        .filter_map(|id| {
            let items = load_held(env, &id).ok()?;
            let time: u64 = id.split('-').next()?.parse().ok()?;
            (!items.is_empty()).then(|| HeldRun {
                time,
                until: items.iter().map(|h| h.until).max().unwrap_or(time),
                bytes: items.iter().map(|h| h.bytes).sum(),
                items: items.into_iter().map(|h| HeldItem { path: h.from, label: h.label, bytes: h.bytes }).collect(),
                id,
            })
        })
        .collect();
    runs.sort_by_key(|r| std::cmp::Reverse(r.time));
    runs
}

/// Runs when the app opens, and with everything it does in the background: deletes held files whose time is up.
pub fn purge_expired(env: &Env) -> u64 {
    held(env).iter().filter(|r| r.until <= now()).filter_map(|r| purge(env, &r.id).ok()).sum()
}

fn record(env: &Env, report: &Report) {
    let file = env.data.join("history.json");
    let mut all = history(env);
    all.insert(0, report.clone());
    all.truncate(200);
    if let Ok(bytes) = serde_json::to_vec(&all) {
        let _ = write(&file, &bytes);
    }
}

pub fn history(env: &Env) -> Vec<Report> {
    read_json(&env.data.join("history.json")).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

/// Lets special removals, such as emptying the Recycle Bin, appear in the history like any other.
pub fn record_freed(env: &Env, report: &mut Report, label: &str, bytes: u64, files: u64) {
    report.line(label, bytes, files, false);
    if !report.dry_run {
        let mut all = history(env);
        all.retain(|r| r.id != report.id);
        let _ = write(&env.data.join("history.json"), &serde_json::to_vec(&all).unwrap_or_default());
        record(env, report);
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Disk {
    pub name: String,
    pub mount: PathBuf,
    pub total: u64,
    pub free: u64,
    pub main: bool,
}

pub fn disks(home: &Path) -> Vec<Disk> {
    let Ok(list) = sysinfo::Disks::new_with_refreshed_list() else { return vec![] };
    let main = list.iter().filter(|d| home.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().as_os_str().len()).map(|d| d.mount_point().to_path_buf());
    let mut out: Vec<Disk> = list
        .iter()
        // Tiny disk images, and network drives that claim to be endless, are not useful here.
        .filter(|d| (1 << 30..1 << 50).contains(&d.total_space()))
        // macOS lists the same storage several times under /System/Volumes.
        .filter(|d| Some(d.mount_point()) == main.as_deref() || !(d.mount_point().starts_with("/System") || d.mount_point().starts_with("/private")))
        .map(|d| Disk {
            name: d.name().to_string_lossy().into(),
            mount: d.mount_point().into(),
            total: d.total_space(),
            free: d.available_space(),
            main: Some(d.mount_point()) == main.as_deref(),
        })
        .collect();
    let has_main = out.iter().any(|d| d.main);
    if cfg!(target_os = "macos") && has_main {
        out.retain(|d| d.main || d.mount != Path::new("/"));
    }
    out.sort_by_key(|d| !d.main);
    out
}

pub fn free_space(home: &Path) -> u64 {
    disks(home).iter().find(|d| d.main).map(|d| d.free).unwrap_or(0)
}
