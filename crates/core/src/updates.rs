//! Which apps have a newer version, according to the package manager that installed them.
//!
//! We only ask and show. The person runs the update, because it can need a password and can
//! change how their tools behave. Asking makes the package manager go online, so it happens
//! only when the person presses the button.

use crate::measure::Progress;
use crate::programs::{self, quiet};
use crate::{Env, Os, Result};
use rayon::prelude::*;
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Update {
    pub name: String,
    pub from: String,
    pub to: String,
    /// Held back on purpose, so it is shown but not offered.
    pub pinned: bool,
    /// The command to copy. None when the name has something odd in it.
    pub command: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Manager {
    pub name: &'static str,
    pub updates: Vec<Update>,
    /// Updates everything this manager installed.
    pub all: &'static str,
    pub note: Option<&'static str>,
    pub problem: Option<String>,
}

struct Kind {
    name: &'static str,
    all: &'static str,
    note: Option<&'static str>,
    program: fn(&Env) -> Option<PathBuf>,
    args: &'static [&'static str],
    read: fn(&str) -> Result<Vec<Update>>,
}

const KINDS: [Kind; 4] = [
    Kind { name: "Homebrew", all: "brew upgrade", note: Some("Afterwards, brew cleanup removes the old versions."), program: brew, args: &["outdated", "--json=v2"], read: read_brew },
    Kind { name: "Chocolatey", all: "choco upgrade all -y", note: Some("Use a terminal opened as administrator."), program: choco, args: &["outdated", "--limit-output", "--no-color"], read: read_choco },
    Kind {
        name: "winget",
        all: "winget upgrade --all",
        note: None,
        program: |env| (env.os == Os::Windows).then(|| programs::find(env, "winget.exe", &[env.local().join("Microsoft\\WindowsApps")])).flatten(),
        args: &["upgrade", "--source", "winget", "--disable-interactivity"],
        read: read_winget,
    },
    Kind { name: "npm global tools", all: "npm update -g", note: Some("Coding agents such as Claude Code and Codex can be installed this way."), program: npm, args: &["outdated", "--global", "--json"], read: read_npm },
];

fn brew(env: &Env) -> Option<PathBuf> {
    (env.os != Os::Windows).then(|| programs::find(env, "brew", &["/opt/homebrew/bin", "/usr/local/bin", "/home/linuxbrew/.linuxbrew/bin"].map(PathBuf::from))).flatten()
}

fn choco(env: &Env) -> Option<PathBuf> {
    let root = env.vars.get("ChocolateyInstall").map_or_else(|| PathBuf::from("C:\\ProgramData\\chocolatey"), PathBuf::from);
    (env.os == Os::Windows).then(|| programs::find(env, "choco.exe", &[root.join("bin")])).flatten()
}

fn npm(env: &Env) -> Option<PathBuf> {
    if env.os == Os::Windows {
        return programs::find(env, "npm.cmd", &["C:\\Program Files\\nodejs".into()]);
    }
    // The newest Node that nvm installed, compared as numbers so that v9 is older than v22.
    let number = |p: &Path| -> Vec<u32> { p.file_name().unwrap_or_default().to_string_lossy().trim_start_matches('v').split('.').filter_map(|n| n.parse().ok()).collect() };
    let nvm = std::fs::read_dir(env.home.join(".nvm/versions/node")).into_iter().flatten().flatten().map(|e| e.path()).max_by_key(|p| number(p)).map(|p| p.join("bin"));
    let places: Vec<PathBuf> = nvm.into_iter().chain([env.home.join(".volta/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into()]).collect();
    programs::find(env, "npm", &places)
}

/// Asks every package manager on this computer. One that fails does not hide the others.
pub fn list(env: &Env, progress: &Progress) -> Vec<Manager> {
    KINDS
        .par_iter()
        .filter_map(|k| {
            let mut c = quiet(&(k.program)(env)?);
            c.args(k.args).env("HOMEBREW_NO_ENV_HINTS", "1").env("HOMEBREW_NO_COLOR", "1").env("NO_UPDATE_NOTIFIER", "1").current_dir(&env.home);
            // Some of them report "there are updates" as a failure, so the text decides.
            let result = programs::run(c, progress, Duration::from_secs(180)).and_then(|out| {
                (k.read)(&out.text).map_err(|e| out.error.lines().find(|l| !l.trim().is_empty()).map_or(e, |l| l.trim().to_string()))
            });
            let (updates, problem) = match result {
                Ok(updates) => (updates, None),
                Err(e) => (vec![], Some(e)),
            };
            Some(Manager { name: k.name, updates, all: k.all, note: k.note, problem })
        })
        .collect()
}

/// The name ends up in a command that people paste into a terminal, so it may only hold
/// characters that mean nothing special there.
fn update(name: &str, from: &str, to: &str, pinned: bool, command: &str) -> Update {
    let plain = !name.is_empty() && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || "@/._+-".contains(c));
    Update { name: name.into(), from: from.into(), to: to.into(), pinned, command: (plain && !pinned).then(|| command.replace("{}", name)) }
}

const ODD: &str = "Its answer could not be read";

pub fn read_brew(text: &str) -> Result<Vec<Update>> {
    let v: Value = serde_json::from_str(text).map_err(|_| ODD)?;
    let mut out = vec![];
    for (key, command) in [("casks", "brew upgrade --cask {}"), ("formulae", "brew upgrade {}")] {
        for x in v[key].as_array().ok_or(ODD)? {
            let from = match &x["installed_versions"] {
                Value::Array(all) => all.last().and_then(Value::as_str).unwrap_or_default(),
                one => one.as_str().unwrap_or_default(),
            };
            out.push(update(x["name"].as_str().unwrap_or_default(), from, x["current_version"].as_str().unwrap_or_default(), x["pinned"].as_bool().unwrap_or(false), command));
        }
    }
    Ok(out)
}

/// `name|installed|available|pinned`, one on each line.
pub fn read_choco(text: &str) -> Result<Vec<Update>> {
    Ok(text
        .lines()
        .filter_map(|l| match l.trim().split('|').collect::<Vec<_>>()[..] {
            [name, from, to, pinned] if from != to => Some(update(name, from, to, pinned == "true", "choco upgrade {} -y")),
            _ => None,
        })
        .collect())
}

/// winget only prints a table, in the person's language, so columns are found by where the
/// headings start: Name, Id, Version, Available.
pub fn read_winget(text: &str) -> Result<Vec<Update>> {
    // A progress spinner is drawn over the first line with carriage returns.
    let lines: Vec<Vec<char>> = text.lines().map(|l| l.trim_end_matches('\r').rsplit('\r').next().unwrap_or(l).chars().collect()).collect();
    let mut out = vec![];
    for (n, line) in lines.iter().enumerate() {
        if n == 0 || line.len() < 10 || !line.iter().all(|c| *c == '-') {
            continue;
        }
        let head = &lines[n - 1];
        let starts: Vec<usize> = (0..head.len()).filter(|&i| head[i] != ' ' && (i == 0 || head[i - 1] == ' ')).collect();
        if starts.len() < 4 {
            return Err(ODD.into());
        }
        for row in &lines[n + 1..] {
            let cell = |c: usize| -> String {
                let end = starts.get(c + 1).copied().unwrap_or(row.len()).min(row.len());
                row.get(starts[c]..end).unwrap_or_default().iter().collect::<String>().trim().to_string()
            };
            // The line after the table is a sentence, such as "3 upgrades available."
            let aligned = (1..4).all(|c| starts[c] > 0 && row.get(starts[c] - 1) == Some(&' ') && !cell(c).is_empty());
            if !aligned || cell(1).contains(' ') {
                break;
            }
            let mut u = update(&cell(1), &cell(2), &cell(3), false, "winget upgrade --id {} --exact");
            u.name = cell(0);
            out.push(u);
        }
    }
    Ok(out)
}

pub fn read_npm(text: &str) -> Result<Vec<Update>> {
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    let v: Value = serde_json::from_str(text).map_err(|_| ODD)?;
    if let Some(e) = v.get("error").filter(|e| e.get("code").is_some()) {
        return Err(e["summary"].as_str().unwrap_or(ODD).into());
    }
    let s = |x: &Value, k: &str| x[k].as_str().unwrap_or_default().to_string();
    Ok(v.as_object()
        .ok_or(ODD)?
        .iter()
        .map(|(name, x)| {
            let x = x.as_array().and_then(|a| a.first()).unwrap_or(x);
            update(name, &s(x, "current"), &s(x, "latest"), false, "npm install -g {}@latest")
        })
        .filter(|u| u.from.trim_start_matches('v') != u.to.trim_start_matches('v') && !u.to.is_empty())
        .collect())
}
