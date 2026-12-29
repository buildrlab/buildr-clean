//! Git histories that have grown untidy. Git packs its history now and then, but agents that
//! commit, rebase and stop half way can leave gigabytes of loose pieces between two tidy-ups.
//!
//! We never touch a `.git` folder. This finds the ones worth tidying and shows git's own command.

use crate::finder::{artifact_kind, root_or_home, sealed};
use crate::measure::{walk, Progress};
use crate::settings::Settings;
use crate::{programs, Env, Os, Result};
use rayon::prelude::*;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Debug, Serialize)]
pub struct History {
    pub path: PathBuf,
    pub bytes: u64,
    /// Loose pieces and abandoned downloads. Tidying usually gives most of this back.
    pub loose: u64,
    pub command: Option<String>,
}

/// Projects with at least `at_least` bytes of loose history.
pub fn list(env: &Env, root: Option<PathBuf>, at_least: u64, progress: &Progress) -> Result<Vec<History>> {
    let Some(git) = programs::git(env) else { return Ok(vec![]) };
    let settings = Settings::load(env);
    let found = Mutex::new(vec![]);
    let look = |dir: &Path| {
        if dir.join(".git").symlink_metadata().is_ok_and(|m| m.is_dir()) && !settings.excludes(dir) {
            found.lock().unwrap().push(dir.to_path_buf());
        }
    };
    let root = root_or_home(env, root)?;
    look(&root);
    walk(
        &root,
        progress,
        &|dir| {
            let hidden = dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            let system = dir.parent() == Some(&env.home) && dir.file_name().is_some_and(|n| n == "Library" || n == "AppData" || n == "go");
            if hidden || system || sealed(env, dir) || artifact_kind(dir).is_some() {
                return false;
            }
            look(dir);
            true
        },
        &|_, _| {},
    );
    let mut out: Vec<History> = found
        .into_inner()
        .unwrap()
        .into_par_iter()
        .filter_map(|path| {
            let answer = programs::ask_git(&git, &path, &["count-objects", "-v"], progress).ok()?;
            // Git counts these in KiB.
            let of = |name: &str| answer.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(": ")?.parse::<u64>().ok()).unwrap_or(0) * 1024;
            let loose = of("size") + of("size-garbage");
            (loose >= at_least).then(|| History { bytes: loose + of("size-pack"), loose, command: tidy_command(env, &path), path })
        })
        .collect();
    out.sort_by_key(|h| std::cmp::Reverse(h.loose));
    Ok(out)
}

/// None when the path holds a character that a terminal could read as something else.
fn tidy_command(env: &Env, path: &Path) -> Option<String> {
    let p = path.to_str()?;
    let slash = env.os == Os::Windows;
    p.chars().all(|c| c.is_alphanumeric() || " /._-+@:()".contains(c) || (slash && c == '\\')).then(|| format!("git -C \"{p}\" gc"))
}
