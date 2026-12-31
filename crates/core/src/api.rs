//! One door for the app window and the command line: a command name and JSON in, JSON out.

use crate::measure::Progress;
use crate::remove::How;
use crate::rules::Pick;
use crate::schedule::Every;
use crate::settings::Settings;
use crate::{advice, ai, apps, finder, guard, histories, moves, remove, report, rules, schedule, startup, updates, worktrees, Env, Os, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, OnceLock};

/// Work in progress, by the name the screen gave it.
fn jobs() -> &'static Mutex<HashMap<String, Arc<Progress>>> {
    static JOBS: OnceLock<Mutex<HashMap<String, Arc<Progress>>>> = OnceLock::new();
    JOBS.get_or_init(Mutex::default)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Options {
    how: Option<How>,
    dry_run: bool,
    root: Option<PathBuf>,
    at_least: Option<u64>,
}

fn read<T: DeserializeOwned>(args: &Value, field: &str) -> Result<T> {
    serde_json::from_value(args.get(field).cloned().unwrap_or(Value::Null)).map_err(|e| format!("{field}: {e}"))
}

fn out(v: impl Serialize) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

pub fn call(env: &Env, command: &str, args: Value) -> Result<Value> {
    let o: Options = if args.is_null() { Options::default() } else { serde_json::from_value(args.clone()).map_err(|e| e.to_string())? };
    let job = args.get("job").and_then(|j| j.as_str()).unwrap_or(command).to_string();
    let tracked = |env: &Env, work: &dyn Fn(&Env, &Progress) -> Result<Value>| {
        let progress = Arc::new(Progress::default());
        jobs().lock().unwrap().insert(job.clone(), progress.clone());
        let result = work(env, &progress);
        jobs().lock().unwrap().remove(&job);
        (result, progress)
    };
    let started = |env: &Env, work: &dyn Fn(&Env, &Progress) -> Result<Value>| {
        let (result, progress) = tracked(env, work);
        if progress.stopped() {
            return Err("Stopped".into());
        }
        result
    };
    match command {
        "start" => {
            let purged = remove::purge_expired(env);
            out(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "os": env.os,
                "home": env.home,
                "data": env.data,
                "disks": remove::disks(&env.home),
                "settings": Settings::load(env),
                "held": remove::held(env).iter().map(|h| h.bytes).sum::<u64>(),
                "full_access": full_disk_access(env),
                "schedule": schedule::get(env, schedule::CLEAN),
                "rule_problems": rules::load(env).1,
                "purged": purged,
            }))
        }
        // Cleaning has no job of its own, because it must never be stopped half way.
        "progress" if job == "clean" => out(json!({ "files": remove::CLEANING.files.load(Relaxed), "bytes": remove::CLEANING.bytes.load(Relaxed) })),
        "progress" => {
            let jobs = jobs().lock().unwrap();
            out(jobs.get(&job).map(|p| json!({ "files": p.files.load(Relaxed), "bytes": p.bytes.load(Relaxed) })))
        }
        "cancel" => {
            if let Some(p) = jobs().lock().unwrap().get(&job) {
                p.cancel.store(true, Relaxed);
            }
            Ok(Value::Null)
        }
        "scan" => started(env, &|env, p| {
            let found = rules::scan(env, p, None);
            let ai = ai::overview(env, p);
            let disks = remove::disks(&env.home);
            if p.stopped() {
                return Err("Stopped".into());
            }
            out(json!({
                "advice": advice::advise(env, &found, &ai, &disks, p),
                "growth": advice::growth(env, &found, &ai),
                "found": found,
                "ai": ai,
                "disks": disks,
            }))
        }),
        "clean" => {
            let picks: Vec<Pick> = read(&args, "picks")?;
            out(rules::clean(env, &picks, o.how, o.dry_run, args.get("title").and_then(|t| t.as_str()).unwrap_or("Clean-up")))
        }
        "ai" => started(env, &|env, p| out(ai::overview(env, p))),
        "ai_inside" => out(ai::inside(env, &read::<PathBuf>(&args, "path")?)?),
        "clean_models" => out(ai::remove_models(env, &read::<Vec<String>>(&args, "ids")?, o.how, o.dry_run)),
        "large" => started(env, &|env, p| out(finder::large(env, o.root.clone(), o.at_least.unwrap_or(100 << 20), p)?)),
        "duplicates" => started(env, &|env, p| out(finder::duplicates(env, o.root.clone(), o.at_least.unwrap_or(1 << 20), p)?)),
        "projects" => started(env, &|env, p| out(finder::projects(env, o.root.clone(), p)?)),
        "map" => started(env, &|env, p| out(finder::map(env, o.root.clone(), p)?)),
        "clean_files" => out(finder::clean_files(env, &read::<Vec<PathBuf>>(&args, "paths")?, o.how, o.dry_run)),
        // Stopping half way still reports what was moved.
        "move_files" => tracked(env, &|env, p| out(moves::move_files(env, &read::<Vec<PathBuf>>(&args, "paths")?, &read::<PathBuf>(&args, "to")?, p)?)).0,
        // The engine picks the place, so the screen cannot make it write over anything.
        "save_report" => started(env, &|env, p| {
            let html = disk_report(env, p)?;
            let downloads = env.home.join("Downloads");
            out(report::save(if downloads.is_dir() { &downloads } else { &env.home }, &html)?)
        }),
        "clean_duplicates" => out(finder::clean_duplicates(env, &read::<Vec<finder::KeepOne>>(&args, "groups")?, o.how, o.dry_run)),
        "clean_projects" => out(finder::clean_projects(env, &read::<Vec<PathBuf>>(&args, "paths")?, o.how, o.dry_run)),
        "apps" => started(env, &|env, p| out(apps::list(env, p))),
        "orphans" => started(env, &|env, p| out(apps::orphans(env, p))),
        "clean_orphans" => out(apps::clean_orphans(env, &read::<Vec<String>>(&args, "ids")?, o.how, o.dry_run)),
        "worktrees" => started(env, &|env, p| out(worktrees::list(env, o.root.clone(), p)?)),
        "clean_worktrees" => out(worktrees::clean(env, &read::<Vec<PathBuf>>(&args, "paths")?, o.how, o.dry_run)),
        "packages" => started(env, &|env, p| out(rules::packages(env, p))),
        "updates" => started(env, &|env, p| out(updates::list(env, p))),
        "plan" => out(advice::plan(&read::<Vec<advice::Candidate>>(&args, "found")?, read(&args, "goal")?)),
        "uninstall" => out(apps::uninstall(env, &read::<String>(&args, "id")?, read(&args, "leftovers").unwrap_or(false), o.dry_run)?),
        "startup" => out(startup::list(env)),
        "set_startup" => out(startup::set(env, &read::<String>(&args, "id")?, read(&args, "enabled")?)?),
        "history" => out(json!({ "runs": remove::history(env), "held": remove::held(env) })),
        "restore" => out(remove::restore(env, &read::<String>(&args, "id")?, read::<Option<Vec<PathBuf>>>(&args, "paths")?.as_deref())?),
        "purge" => out(remove::purge(env, &read::<String>(&args, "id")?)?),
        "save_settings" => out(read::<Settings>(&args, "settings")?.save(env)?),
        "schedule" => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            out(schedule::set(env, schedule::CLEAN, read(&args, "every")?, &exe)?)
        }
        "warn_below" => {
            let gb: u64 = read(&args, "gb")?;
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            schedule::set(env, schedule::WATCH, if gb == 0 { Every::Never } else { Every::Day }, &exe)?;
            out(Settings { warn_below_gb: gb, ..Settings::load(env) }.save(env)?)
        }
        "histories" => started(env, &|env, p| out(histories::list(env, o.root.clone(), 50_000_000, p)?)),
        _ => Err(format!("Unknown command: {command}")),
    }
}

/// The one-button clean: every safe rule that is part of easy mode.
pub fn easy_clean(env: &Env, dry_run: bool, title: &str) -> remove::Report {
    let picks: Vec<Pick> = rules::load(env).0.into_iter().filter(|r| r.easy).map(|r| Pick { id: r.id, paths: None }).collect();
    rules::clean(env, &picks, None, dry_run, title)
}

/// The regular clean, run by the system's scheduler. Says so when it cleared something worth knowing.
pub fn scheduled_clean(env: &Env) -> Option<(String, String)> {
    let old = remove::purge_expired(env);
    let r = easy_clean(env, false, "Regular clean");
    let freed = r.freed + old;
    (freed >= 1_000_000_000).then(|| (format!("{} is free again", report::size(freed)), "buildr-clean cleared things your computer makes again by itself.".into()))
}

/// Looks at everything and puts it on one page.
pub fn disk_report(env: &Env, progress: &Progress) -> Result<String> {
    let (found, ai, disks) = (rules::scan(env, progress, None), ai::overview(env, progress), remove::disks(&env.home));
    let large = finder::large(env, None, 100_000_000, progress)?;
    let advice = advice::advise(env, &found, &ai, &disks, progress);
    if progress.stopped() {
        return Err("Stopped".into());
    }
    Ok(report::html(env, &report::Parts { disks: &disks, found: &found, ai: &ai, advice: &advice, large: &large }))
}

/// macOS hides some folders until the person allows Full Disk Access. None on other systems.
fn full_disk_access(env: &Env) -> Option<bool> {
    (env.os == Os::Mac).then(|| std::fs::File::open(env.home.join("Library/Application Support/com.apple.TCC/TCC.db")).is_ok())
}

/// Whether the window may show this path in Finder or Explorer.
pub fn can_reveal(env: &Env, path: &std::path::Path) -> bool {
    path.is_absolute() && path.exists() && (path.starts_with(&env.home) || !guard::is_synced(path))
}
