//! Git worktrees: extra checkouts of a project. Coding agents make one for each task and often
//! leave it behind, with its own copy of every file and package.
//!
//! A worktree can hold the only copy of someone's work, so one is offered only when git itself
//! says that everything in it is saved somewhere else. Any doubt means it is kept.

use crate::env::now;
use crate::finder::{artifact_kind, root_or_home, sealed};
use crate::measure::{modified, size, walk, Progress};
use crate::remove::{self, How, Report, Target};
use crate::settings::Settings;
use crate::{guard, programs, Env, Result};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone, Debug, Serialize)]
pub struct Worktree {
    pub path: PathBuf,
    /// The project it belongs to.
    pub project: String,
    pub branch: String,
    /// The tool that made it, when its place or branch says so.
    pub agent: Option<&'static str>,
    pub bytes: u64,
    pub files: u64,
    pub used: u64,
    /// Why it must stay. None means that everything in it is saved elsewhere.
    pub keep: Option<String>,
    /// Things git ignores and so cannot vouch for, such as `.env`.
    pub ignored: Vec<String>,
}

/// Every linked worktree under `root`, wherever its project keeps it.
pub fn list(env: &Env, root: Option<PathBuf>, progress: &Progress) -> Result<Vec<Worktree>> {
    let found: Mutex<BTreeMap<PathBuf, PathBuf>> = Mutex::default();
    let add = |path: PathBuf| {
        if let Some(admin) = admin_folder(&path) {
            let key = path.canonicalize().map(guard::tidy).unwrap_or(path);
            found.lock().unwrap().insert(key, admin);
        }
    };
    // A project lists all of its worktrees, even those in hidden folders.
    let listed = |git: &Path| {
        for entry in std::fs::read_dir(git.join("worktrees")).into_iter().flatten().flatten() {
            if let Some(path) = read_line(&entry.path().join("gitdir")).and_then(|p| Path::new(&p).parent().map(Path::to_path_buf)) {
                add(path);
            }
        }
    };
    let look = |dir: &Path| {
        let git = dir.join(".git");
        match git.symlink_metadata() {
            Ok(m) if m.is_dir() => listed(&git),
            Ok(m) if m.is_file() => {
                add(dir.to_path_buf());
                if let Some(common) = admin_folder(dir).and_then(|a| Some(a.parent()?.parent()?.to_path_buf())) {
                    listed(&common);
                }
            }
            _ => {}
        }
    };
    let whole = root.is_none();
    let root = root_or_home(env, root)?;
    look(&root);
    walk(
        &root,
        progress,
        &|dir| {
            if artifact_kind(dir).is_some() || sealed(env, dir) {
                return false;
            }
            let hidden = dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            let system = dir.parent() == Some(&env.home) && dir.file_name().is_some_and(|n| n == "Library" || n == "AppData" || n == "go");
            if hidden || system {
                return false;
            }
            look(dir);
            true
        },
        &|_, _| {},
    );
    if whole {
        // Agents keep these apart from the projects. Some may have outlived theirs.
        for base in [env.codex().join("worktrees"), env.home.join(".cursor/worktrees"), env.claude().join("worktrees")] {
            for level in ["*", "*/*"] {
                let pattern = format!("{}/{level}/.git", glob::Pattern::escape(&base.to_string_lossy()));
                glob::glob(&pattern).into_iter().flatten().flatten().filter_map(|p| p.parent().map(Path::to_path_buf)).for_each(add);
            }
        }
    }
    let git = programs::git(env);
    let settings = Settings::load(env);
    let mut out: Vec<Worktree> = found
        .into_inner()
        .unwrap()
        .into_par_iter()
        .filter(|(path, _)| !settings.excludes(path) && !progress.stopped())
        .map(|(path, admin)| inspect(&path, &admin, git.as_deref(), progress))
        .collect();
    out.sort_by_key(|w| (w.keep.is_some(), std::cmp::Reverse(w.bytes)));
    Ok(out)
}

/// The folder inside the project's `.git` that describes this worktree. None when `path` is not
/// a linked worktree. The folder itself may be gone.
fn admin_folder(path: &Path) -> Option<PathBuf> {
    let file = path.join(".git");
    if !file.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let to = read_line(&file)?.strip_prefix("gitdir:")?.trim().to_string();
    let admin = path.join(to);
    // Submodules use the same kind of file, but point into "modules".
    (admin.parent()?.file_name()? == "worktrees").then_some(admin)
}

fn read_line(path: &Path) -> Option<String> {
    Some(std::fs::read_to_string(path).ok()?.lines().next()?.trim().to_string())
}

fn inspect(path: &Path, admin: &Path, git: Option<&Path>, progress: &Progress) -> Worktree {
    let branch = read_line(&admin.join("HEAD")).map(|h| h.strip_prefix("ref: refs/heads/").map(str::to_string).unwrap_or_default()).unwrap_or_default();
    let common = admin.parent().and_then(Path::parent).unwrap_or(admin);
    let project = if common.file_name().is_some_and(|n| n == ".git") { common.parent().unwrap_or(common) } else { common };
    let s = size(path, progress);
    let git_used = ["HEAD", "index", "logs/HEAD"].iter().filter_map(|f| admin.join(f).metadata().ok()).map(|m| modified(&m)).max().unwrap_or(0);
    let mut tree = Worktree {
        path: path.into(),
        project: project.file_name().unwrap_or_default().to_string_lossy().into(),
        agent: agent(path, &branch),
        branch,
        bytes: s.bytes,
        files: s.files,
        used: s.newest.max(git_used),
        keep: None,
        ignored: vec![],
    };
    tree.keep = reason_to_keep(&mut tree, admin, git, progress).err();
    tree
}

fn agent(path: &Path, branch: &str) -> Option<&'static str> {
    let p = path.to_string_lossy().replace('\\', "/");
    let by_place = [("/.claude/worktrees/", "Claude Code"), ("/.codex/worktrees/", "Codex"), ("/.cursor/worktrees/", "Cursor"), ("/conductor/workspaces/", "Conductor")];
    let by_branch = [("worktree-", "Claude Code"), ("claude/", "Claude Code"), ("codex/", "Codex"), ("cursor/", "Cursor")];
    by_place.iter().find(|(s, _)| p.contains(s)).or_else(|| by_branch.iter().find(|(s, _)| branch.starts_with(s))).map(|(_, name)| *name)
}

/// Ok only when git confirms that nothing would be lost. The error is the reason to keep it.
fn reason_to_keep(tree: &mut Worktree, admin: &Path, git: Option<&Path>, progress: &Progress) -> Result<()> {
    if !admin.is_dir() {
        return Err("The project it belongs to is gone, so its work cannot be checked".into());
    }
    // Both sides must agree, or git would answer about some other folder.
    let back = read_line(&admin.join("gitdir")).and_then(|p| Path::new(&p).canonicalize().ok());
    if back.is_none() || back != tree.path.join(".git").canonicalize().ok() {
        return Err("It was moved or copied, so git no longer tracks it".into());
    }
    if admin.join("locked").exists() {
        return Err("Locked, so an agent may be using it".into());
    }
    if tree.used + 86400 > now() {
        return Err("Used in the last day".into());
    }
    if ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "BISECT_LOG", "rebase-merge", "rebase-apply"].iter().any(|f| admin.join(f).exists()) {
        return Err("A merge or rebase is not finished".into());
    }
    if admin.join("modules").exists() {
        return Err("It has submodules, which need a check by hand".into());
    }
    let git = git.ok_or("Git is not installed, so its work cannot be checked")?;
    let ask = |args: &[&str]| -> Result<String> {
        let mut c = programs::quiet(git);
        // Read only, and without running anything the project's own settings ask for.
        c.arg("-C").arg(&tree.path).args(["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "core.quotePath=false"]).args(args);
        c.env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR"] {
            c.env_remove(name);
        }
        let out = programs::run(c, progress, Duration::from_secs(60))?;
        out.ok.then_some(out.text).ok_or_else(|| "Git could not check it".into())
    };
    let status = ask(&["status", "--porcelain", "--untracked-files=normal", "--ignored"])?;
    let (ignored, changed): (Vec<&str>, Vec<&str>) = status.lines().partition(|l| l.starts_with("!! "));
    if !changed.is_empty() {
        return Err(format!("{} not committed", if changed.len() == 1 { "1 change is".into() } else { format!("{} changes are", changed.len()) }));
    }
    // Commits that no server has, and that the main checkout does not have either.
    let mut args = vec!["rev-list", "--count", "HEAD", "--not", "--remotes"];
    if ask(&["rev-parse", "--verify", "--quiet", "main-worktree/HEAD"]).is_ok() {
        args.push("main-worktree/HEAD");
    }
    let unsaved: u64 = ask(&args)?.trim().parse().map_err(|_| "Git could not check it")?;
    if unsaved > 0 {
        return Err(format!("{} not pushed or merged", if unsaved == 1 { "1 commit is".into() } else { format!("{unsaved} commits are") }));
    }
    let made_again = ["__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".DS_Store", "dist", "build", "out", "coverage", ".cache"];
    tree.ignored = ignored
        .iter()
        .map(|l| l[3..].trim_matches('"').trim_end_matches('/').to_string())
        .filter(|p| artifact_kind(&tree.path.join(p)).is_none() && !made_again.contains(&p.rsplit('/').next().unwrap_or(p)))
        .collect();
    Ok(())
}

/// Removes worktrees. Each one is checked again now, because an agent may have started in it.
/// The branch stays in the project, and git forgets the missing folder by itself later.
pub fn clean(env: &Env, paths: &[PathBuf], how: Option<How>, dry_run: bool) -> Report {
    let how = How::choose(&Settings::load(env), how, false);
    let git = programs::git(env);
    let mut targets = vec![];
    let mut problems = vec![];
    for path in paths {
        let checked = admin_folder(path).ok_or_else(|| "it is not a worktree".to_string()).and_then(|admin| {
            let tree = inspect(path, &admin, git.as_deref(), &Progress::default());
            tree.keep.clone().map_or(Ok(tree), Err)
        });
        match checked {
            Ok(tree) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                targets.push(Target { path: path.clone(), label: format!("Worktree {name} of {}", tree.project), how, keep_dir: false });
            }
            Err(why) => problems.push(format!("{}: {why}", path.display())),
        }
    }
    let mut report = remove::run(env, "Worktrees", targets, dry_run);
    problems.into_iter().for_each(|p| report.problem(p));
    report
}
