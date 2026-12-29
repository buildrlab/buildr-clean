//! The catalogue of things that can be cleaned, and the scanner that looks for them.

use crate::env::now;
use crate::measure::{size, Progress};
use crate::remove::{self, How, Report, Target};
use crate::settings::Settings;
use crate::{guard, Env, Os, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const BUILT_IN: [&str; 6] = [
    include_str!("../rules/system.toml"),
    include_str!("../rules/browsers.toml"),
    include_str!("../rules/apps.toml"),
    include_str!("../rules/ai.toml"),
    include_str!("../rules/developer.toml"),
    include_str!("../rules/languages.toml"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Safety {
    /// Made again automatically. Nobody would miss it.
    Safe,
    /// Fine for most people, but it costs time or a download.
    Check,
    /// Yours, and cannot be made again. Never preselected.
    Careful,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub group: String,
    pub safety: Safety,
    /// Part of the one-button clean in easy mode. Only allowed on safe rules.
    #[serde(default)]
    pub easy: bool,
    pub what: String,
    pub after: String,
    #[serde(default)]
    pub tip: Option<String>,
    /// `trash` or `maven`, which need code of their own.
    #[serde(default)]
    pub kind: Option<String>,
    /// The package manager whose shared folder this is, such as "npm".
    #[serde(default)]
    pub manager: Option<String>,
    /// Programs that must be closed first.
    #[serde(default)]
    pub apps: Vec<String>,
    /// Skip anything that changed more recently than this.
    #[serde(default)]
    pub min_age_days: u64,
    /// Links to the version in use. Without one of them, nothing is offered.
    #[serde(default)]
    pub keep_linked: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub mac: Vec<String>,
    #[serde(default)]
    pub windows: Vec<String>,
    #[serde(default)]
    pub linux: Vec<String>,
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    rule: Vec<Rule>,
}

impl Rule {
    pub fn patterns(&self, os: Os) -> &[String] {
        match os {
            Os::Mac => &self.mac,
            Os::Windows => &self.windows,
            Os::Linux => &self.linux,
        }
    }

    pub fn is_trash(&self) -> bool {
        self.kind.as_deref() == Some("trash")
    }
}

pub fn parse(text: &str) -> Result<Vec<Rule>> {
    let rules = toml::from_str::<File>(text).map_err(|e| e.to_string())?.rule;
    for r in &rules {
        if r.easy && r.safety != Safety::Safe {
            return Err(format!("{}: only a safe rule can be part of easy mode", r.id));
        }
        for p in r.mac.iter().chain(&r.windows).chain(&r.linux) {
            let parts: Vec<&str> = p.split('/').collect();
            let rooted = p.starts_with("~/") || (p.starts_with('{') && p.contains("}/"));
            if !rooted || parts.contains(&"..") || p.contains("**") || p.contains('\\') {
                return Err(format!("{}: \"{p}\" must start with ~/ or a {{folder}}/ and may not use .., ** or \\", r.id));
            }
            if parts.iter().any(|x| x.is_empty()) || (p.starts_with("~/") && parts[1].starts_with('*')) {
                return Err(format!("{}: \"{p}\" is too broad", r.id));
            }
        }
    }
    Ok(rules)
}

/// Built-in rules, then the person's own from the `rules` folder in our data folder.
pub fn load(env: &Env) -> (Vec<Rule>, Vec<String>) {
    let mut rules: Vec<Rule> = BUILT_IN.iter().flat_map(|t| parse(t).expect("built-in rules are tested")).collect();
    let mut problems = vec![];
    for entry in std::fs::read_dir(env.data.join("rules")).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| parse(&t)) {
            Ok(own) => rules.extend(own.into_iter().map(|mut r| {
                r.id = format!("custom/{}", r.id);
                r.easy = false;
                r
            })),
            Err(e) => problems.push(format!("{name}: {e}")),
        }
    }
    (rules, problems)
}

#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
    pub newest: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Found {
    #[serde(flatten)]
    pub rule: Rule,
    pub items: Vec<Item>,
    pub bytes: u64,
    pub files: u64,
    /// A program that has to be closed before this can be cleaned.
    pub open_app: Option<String>,
}

/// Looks for everything the rules describe. With `only`, looks for just those rules.
pub fn scan(env: &Env, progress: &Progress, only: Option<&HashSet<String>>) -> Vec<Found> {
    let settings = Settings::load(env);
    // If we cannot tell what is open, treat apps as open rather than risk it.
    let running = running_programs();
    let rules: Vec<Rule> = load(env).0.into_iter().filter(|r| only.is_none_or(|o| o.contains(&r.id))).collect();
    let mut found: Vec<Found> = rules
        .into_par_iter()
        .filter_map(|rule| {
            if progress.stopped() {
                return None;
            }
            let items = if rule.is_trash() { trash_items(env, progress) } else { items(env, &rule, &settings, progress) };
            let open_app = rule.apps.iter().find(|a| running.as_ref().is_none_or(|r| r.contains(&a.to_lowercase()))).cloned();
            let bytes = items.iter().map(|i| i.bytes).sum();
            let files = items.iter().map(|i| i.files).sum();
            (!items.is_empty() && files > 0).then_some(Found { rule, items, bytes, files, open_app })
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.bytes));
    found
}

/// The shared folder of every package manager on this computer.
pub fn packages(env: &Env, progress: &Progress) -> Vec<Found> {
    let ids = load(env).0.into_iter().filter(|r| r.manager.is_some()).map(|r| r.id).collect();
    scan(env, progress, Some(&ids))
}

fn items(env: &Env, rule: &Rule, settings: &Settings, progress: &Progress) -> Vec<Item> {
    let mut paths: Vec<PathBuf> = rule.patterns(env.os).iter().flat_map(|p| env.expand(p)).collect();
    paths.sort();
    paths.dedup();
    // A folder and something inside it must not both count.
    let mut last: Option<PathBuf> = None;
    paths.retain(|p| {
        let nested = last.as_ref().is_some_and(|l| p.starts_with(l));
        if !nested {
            last = Some(p.clone());
        }
        !nested
    });
    paths.retain(|p| !rule.exclude.iter().any(|x| env.matches(x, p)) && !settings.excludes(p) && guard::check(env, p).is_ok());
    if rule.kind.as_deref() == Some("maven") {
        paths = paths.into_iter().flat_map(|p| maven_downloads(&p).unwrap_or_else(|| vec![p])).collect();
    }
    if !rule.keep_linked.is_empty() {
        paths = unused_versions(env, rule, paths);
    }
    let oldest_kept = now().saturating_sub(rule.min_age_days * 86400);
    let mut items: Vec<Item> = paths
        .into_par_iter()
        .map(|path| {
            let s = size(&path, progress);
            Item { path, bytes: s.bytes, files: s.files, newest: s.newest }
        })
        .filter(|i| i.files > 0 && (rule.min_age_days == 0 || i.newest < oldest_kept))
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.bytes));
    items
}

/// Maven's folder mixes libraries it downloaded with ones built on this computer, and those may
/// exist nowhere else. Next to each library Maven notes where it came from, and a local build has
/// no source there. Returns None when all of `dir` was downloaded, otherwise the parts that were.
fn maven_downloads(dir: &Path) -> Option<Vec<PathBuf>> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Some(vec![]) };
    let (mut folders, mut files) = (vec![], vec![]);
    for e in entries.flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() => folders.push(e.path()),
            Ok(t) if t.is_file() => files.push(e.file_name().to_string_lossy().to_string()),
            _ => return Some(vec![]),
        }
    }
    let library = |f: &&String| [".jar", ".pom", ".war", ".ear", ".aar", ".zip", ".gz", ".klib", ".module"].iter().any(|e| f.ends_with(e));
    let sources = std::fs::read_to_string(dir.join("_remote.repositories")).unwrap_or_default();
    let downloaded = |f: &String| {
        let mut from = sources.lines().filter_map(|l| l.strip_prefix(f.as_str())?.strip_prefix('>')).peekable();
        from.peek().is_some() && from.all(|source| !source.starts_with('='))
    };
    if files.iter().any(|f| f == "maven-metadata-local.xml") || !files.iter().filter(library).all(downloaded) {
        return Some(vec![]);
    }
    let parts: Vec<_> = folders.into_iter().map(|f| (maven_downloads(&f), f)).collect();
    if parts.iter().all(|(p, _)| p.is_none()) {
        return None;
    }
    Some(parts.into_iter().flat_map(|(p, f)| p.unwrap_or_else(|| vec![f])).collect())
}

/// Versions no launcher points to. If we cannot tell which one is in use, nothing is offered.
fn unused_versions(env: &Env, rule: &Rule, paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let live: Vec<PathBuf> = rule
        .keep_linked
        .iter()
        .filter_map(|l| {
            let (base, rest) = env.split(l)?;
            base.join(rest).canonicalize().ok().map(guard::tidy)
        })
        .collect();
    let real = |p: &PathBuf| p.canonicalize().map(guard::tidy).unwrap_or_else(|_| p.clone());
    let used = |p: &PathBuf| live.iter().any(|l| l.starts_with(real(p)));
    if !paths.iter().any(used) {
        return vec![];
    }
    let newest = paths.iter().max_by_key(|p| p.metadata().map(|m| crate::measure::modified(&m)).unwrap_or(0)).cloned();
    paths.into_iter().filter(|p| !used(p) && Some(p) != newest.as_ref()).collect()
}

/// Everything running now, or None when the system will not say.
pub(crate) fn processes() -> Option<sysinfo::System> {
    let mut system = sysinfo::System::new().ok()?;
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    (!system.processes().is_empty()).then_some(system)
}

fn running_programs() -> Option<HashSet<String>> {
    Some(processes()?.processes().values().map(|p| p.name().to_string_lossy().trim_end_matches(".exe").to_lowercase()).collect())
}

/// Which rule to clean and, when only part of it was ticked, which of its paths.
#[derive(Clone, Debug, Deserialize)]
pub struct Pick {
    pub id: String,
    #[serde(default)]
    pub paths: Option<Vec<PathBuf>>,
}

/// Cleans the picked rules. Each rule is looked up and scanned again here, so a path is only
/// removed when the rule itself finds it right now, whatever the caller sent.
pub fn clean(env: &Env, picks: &[Pick], how: Option<How>, dry_run: bool, title: &str) -> Report {
    let settings = Settings::load(env);
    let wanted: HashMap<&str, &Pick> = picks.iter().map(|p| (p.id.as_str(), p)).collect();
    let only = wanted.keys().map(|k| k.to_string()).collect();
    let mut targets = vec![];
    let mut problems = vec![];
    let mut empty_bin = None;
    for f in scan(env, &Progress::default(), Some(&only)) {
        if let Some(app) = &f.open_app {
            problems.push(format!("{} was left alone because {app} is open. Close it and try again", f.rule.name));
            continue;
        }
        if f.rule.is_trash() && env.os == Os::Windows {
            empty_bin = Some(f);
            continue;
        }
        let pick = wanted[f.rule.id.as_str()];
        let how = if f.rule.is_trash() { How::Delete } else { How::choose(&settings, how, f.rule.safety == Safety::Safe) };
        for item in f.items {
            if pick.paths.as_ref().is_none_or(|p| p.contains(&item.path)) {
                let keep_dir = f.rule.safety == Safety::Safe && f.rule.keep_linked.is_empty() && f.rule.patterns(env.os).iter().any(|p| !p.ends_with('*') && env.matches(p, &item.path));
                targets.push(Target { path: item.path, label: f.rule.name.clone(), how, keep_dir });
            }
        }
    }
    let mut report = remove::run(env, title, targets, dry_run);
    problems.into_iter().for_each(|p| report.problem(p));
    if let Some(bin) = empty_bin {
        if dry_run || empty_recycle_bin() {
            remove::record_freed(env, &mut report, &bin.rule.name, bin.bytes, bin.files);
        } else {
            report.problem("Windows could not empty the Recycle Bin".into());
        }
    }
    report
}

#[cfg(windows)]
fn trash_items(_: &Env, _: &Progress) -> Vec<Item> {
    use windows_sys::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, i64Size: 0, i64NumItems: 0 };
    // SAFETY: a null path means every drive, and `info` is a valid struct with its size set.
    let ok = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) } == 0;
    // The struct is packed on 32-bit Windows, so copy the fields out before use.
    let (bytes, files) = (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64);
    if ok && files > 0 {
        vec![Item { path: "Recycle Bin".into(), bytes, files, newest: 0 }]
    } else {
        vec![]
    }
}

#[cfg(windows)]
fn empty_recycle_bin() -> bool {
    use windows_sys::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND};
    // SAFETY: null window and null path are documented as "no window" and "every drive".
    unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) == 0 }
}

#[cfg(not(windows))]
fn trash_items(env: &Env, progress: &Progress) -> Vec<Item> {
    let patterns: &[&str] = match env.os {
        Os::Mac => &["~/.Trash/*"],
        Os::Linux => &["~/.local/share/Trash/files/*", "~/.local/share/Trash/info/*"],
        Os::Windows => &[],
    };
    patterns
        .iter()
        .flat_map(|p| env.expand(p))
        .map(|path| {
            let s = size(&path, progress);
            Item { path, bytes: s.bytes, files: s.files, newest: s.newest }
        })
        .collect()
}

#[cfg(not(windows))]
fn empty_recycle_bin() -> bool {
    false
}
