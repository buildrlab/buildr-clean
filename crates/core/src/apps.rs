//! Installed apps, and the files they leave behind.

use crate::measure::{size, Progress};
use crate::remove::{self, How, Report, Target};
use crate::{guard, Env, Os, Result};
use rayon::prelude::*;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub bytes: u64,
    pub path: PathBuf,
    /// Mac only: settings and caches that belong to it.
    pub leftovers: Vec<Leftover>,
    /// False when the system has to remove it, not us.
    pub removable: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Leftover {
    pub path: PathBuf,
    pub bytes: u64,
}

pub fn list(env: &Env, progress: &Progress) -> Vec<App> {
    let mut apps = match env.os {
        Os::Mac => mac(env, &[PathBuf::from("/Applications"), env.home.join("Applications")], progress),
        Os::Windows => windows(),
        Os::Linux => vec![],
    };
    apps.sort_by_key(|a| (std::cmp::Reverse(a.bytes + a.leftovers.iter().map(|l| l.bytes).sum::<u64>()), a.name.to_lowercase()));
    apps
}

/// Reads app bundles. Apple's own apps are left out.
pub fn mac(env: &Env, folders: &[PathBuf], progress: &Progress) -> Vec<App> {
    let bundles: Vec<PathBuf> = folders
        .iter()
        .flat_map(|f| std::fs::read_dir(f).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "app") && !p.is_symlink())
        .collect();
    bundles
        .into_par_iter()
        .filter_map(|path| {
            let info = plist::Value::from_file(path.join("Contents/Info.plist")).ok()?.into_dictionary()?;
            let text = |k: &str| info.get(k).and_then(|v| v.as_string()).unwrap_or("").to_string();
            let id = text("CFBundleIdentifier");
            if !valid_id(&id) || id.starts_with("com.apple.") {
                return None;
            }
            Some(App {
                name: path.file_stem()?.to_string_lossy().into(),
                version: text("CFBundleShortVersionString"),
                publisher: String::new(),
                bytes: size(&path, progress).bytes,
                leftovers: leftovers(env, &id, progress),
                removable: true,
                id,
                path,
            })
        })
        .collect()
}

/// A bundle id becomes part of file names we look for, so it has to look like one.
fn valid_id(id: &str) -> bool {
    id.matches('.').count() >= 1 && id.len() > 5 && !id.starts_with('.') && id.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
}

/// Only files named after the app's exact id count. Matching on the app's name would sooner or
/// later catch another app's files.
fn leftovers(env: &Env, id: &str, progress: &Progress) -> Vec<Leftover> {
    let library = env.home.join("Library");
    let names = [
        format!("Application Support/{id}"),
        format!("Caches/{id}"),
        format!("Containers/{id}"),
        format!("HTTPStorages/{id}"),
        format!("HTTPStorages/{id}.binarycookies"),
        format!("WebKit/{id}"),
        format!("Logs/{id}"),
        format!("Preferences/{id}.plist"),
        format!("Saved Application State/{id}.savedState"),
        format!("LaunchAgents/{id}.plist"),
    ];
    names
        .iter()
        .map(|n| library.join(n))
        .filter(|p| p.exists() && guard::check(env, p).is_ok())
        .map(|path| Leftover { bytes: size(&path, progress).bytes, path })
        .collect()
}

// ---- Files whose app is gone --------------------------------------------------------------

/// Mac folders where apps put things named after their exact id, and that apps can make again.
const APP_FOLDERS: [&str; 5] = ["Caches", "HTTPStorages", "WebKit", "Saved Application State", "Logs"];

/// Files left by Mac apps that are no longer installed.
pub fn orphans(env: &Env, progress: &Progress) -> Vec<Orphan> {
    if env.os != Os::Mac {
        return vec![];
    }
    let places = ["/Applications", "/System/Applications", "/System/Library/CoreServices", "/Library/PreferencePanes"].map(PathBuf::from);
    orphans_beside(env, &installed_ids(&[&places[..], &[env.home.join("Applications")]].concat()), progress)
}

#[derive(Clone, Debug, Serialize)]
pub struct Orphan {
    pub id: String,
    pub bytes: u64,
    pub newest: u64,
    pub paths: Vec<PathBuf>,
}

/// Ids of every app in these folders, and in folders inside them such as Utilities or Setapp.
fn installed_ids(folders: &[PathBuf]) -> Vec<String> {
    let list = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let is_bundle = |p: &Path| p.join("Contents/Info.plist").is_file();
    folders
        .iter()
        .flat_map(|f| list(f))
        .flat_map(|p| if is_bundle(&p) { vec![p] } else { list(&p).into_iter().filter(|p| is_bundle(p)).collect() })
        .filter_map(|p| plist::Value::from_file(p.join("Contents/Info.plist")).ok()?.into_dictionary()?.get("CFBundleIdentifier")?.as_string().map(str::to_lowercase))
        .collect()
}

/// "com.example.app.helper" is made by "com.example".
fn maker(id: &str) -> Option<String> {
    let mut parts = id.split('.');
    Some(format!("{}.{}", parts.next()?, parts.next()?).to_lowercase())
}

/// Anything whose maker still has an app here is left out, because updaters and helpers use ids of
/// their own. So is anything touched in the last 90 days, in case its app lives somewhere unusual.
pub fn orphans_beside(env: &Env, installed: &[String], progress: &Progress) -> Vec<Orphan> {
    if installed.is_empty() {
        return vec![]; // We could not see the apps, so we cannot say what is missing.
    }
    let settings = crate::settings::Settings::load(env);
    let makers: std::collections::HashSet<String> = installed.iter().filter_map(|i| maker(i)).collect();
    let domains = ["com", "org", "net", "io", "co", "app", "dev", "me", "de", "uk", "fr", "us", "eu", "ai", "tv", "ru", "jp", "cn"];
    let mut out: Vec<Orphan> = vec![];
    for path in APP_FOLDERS.iter().flat_map(|f| std::fs::read_dir(env.home.join("Library").join(f)).into_iter().flatten().flatten()).map(|e| e.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let id = name.trim_end_matches(".savedState").trim_end_matches(".binarycookies").to_string();
        let looks_like_id = valid_id(&id) && id.matches('.').count() >= 2 && domains.contains(&id.split('.').next().unwrap_or(""));
        if !looks_like_id || id.starts_with("com.apple.") || id.starts_with("com.buildrlab.") || maker(&id).is_none_or(|m| makers.contains(&m)) {
            continue;
        }
        if settings.excludes(&path) || guard::check(env, &path).is_err() {
            continue;
        }
        let s = size(&path, progress);
        match out.iter_mut().find(|o| o.id == id) {
            Some(o) => {
                o.bytes += s.bytes;
                o.newest = o.newest.max(s.newest);
                o.paths.push(path);
            }
            None => out.push(Orphan { id, bytes: s.bytes, newest: s.newest, paths: vec![path] }),
        }
    }
    out.retain(|o| o.newest + 90 * 86400 < crate::env::now());
    out.sort_by_key(|o| std::cmp::Reverse(o.bytes));
    out
}

/// Removes leftovers by id. They are looked up again first.
pub fn clean_orphans(env: &Env, ids: &[String], how: Option<How>, dry_run: bool) -> Report {
    remove_orphans(env, orphans(env, &Progress::default()), ids, how, dry_run)
}

pub fn remove_orphans(env: &Env, found: Vec<Orphan>, ids: &[String], how: Option<How>, dry_run: bool) -> Report {
    let how = How::choose(&crate::settings::Settings::load(env), how, false);
    let targets = found
        .into_iter()
        .filter(|o| ids.contains(&o.id))
        .flat_map(|o| o.paths.into_iter().map(move |path| Target { path, label: o.id.clone(), how, keep_dir: false }))
        .collect();
    remove::run(env, "Files from removed apps", targets, dry_run)
}

/// Uninstalls one app. On a Mac the app and its files are held, so it can be put back.
/// On Windows this opens the app's own uninstaller.
pub fn uninstall(env: &Env, id: &str, with_leftovers: bool, dry_run: bool) -> Result<Report> {
    let app = list(env, &Progress::default()).into_iter().find(|a| a.id == id).ok_or("That app is no longer installed")?;
    if env.os == Os::Windows {
        if !dry_run {
            run_uninstaller(id)?;
        }
        return Ok(Report { title: format!("Opened the uninstaller for {}", app.name), dry_run, ..Default::default() });
    }
    Ok(uninstall_mac(env, &app, with_leftovers, dry_run))
}

pub fn uninstall_mac(env: &Env, app: &App, with_leftovers: bool, dry_run: bool) -> Report {
    let title = format!("Uninstalled {}", app.name);
    let open = crate::rules::processes().is_none_or(|s| s.processes().values().any(|p| p.exe().is_some_and(|e| e.starts_with(&app.path))));
    if open {
        let mut r = Report { title, dry_run, ..Default::default() };
        r.problem(format!("{} is open. Quit it and try again", app.name));
        return r;
    }
    let target = |path: &Path| Target { path: path.into(), label: app.name.clone(), how: How::Hold, keep_dir: false };
    let mut report = remove::run(env, &title, vec![target(&app.path)], dry_run);
    if report.problem_count > 0 {
        report.problem(format!("Your Mac needs a password to remove {}. Drag it to the Trash in Finder instead", app.name));
        return report; // Never take the settings of an app that is still installed.
    }
    if with_leftovers && !app.leftovers.is_empty() {
        let more = remove::run(env, &format!("Files left by {}", app.name), app.leftovers.iter().map(|l| target(&l.path)).collect(), dry_run);
        report.held += more.held;
        report.files += more.files;
        report.problems.extend(more.problems);
        report.problem_count += more.problem_count;
    }
    report
}

#[cfg(windows)]
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
#[cfg(windows)]
const UNINSTALL_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

#[cfg(windows)]
fn windows() -> Vec<App> {
    use winreg::enums::*;
    use winreg::RegKey;
    let mut out: Vec<App> = vec![];
    for (hive, tag, root) in [(HKEY_LOCAL_MACHINE, "m", UNINSTALL), (HKEY_LOCAL_MACHINE, "m32", UNINSTALL_32), (HKEY_CURRENT_USER, "u", UNINSTALL)] {
        let Ok(list) = RegKey::predef(hive).open_subkey(root) else { continue };
        for key in list.enum_keys().flatten() {
            let Ok(k) = list.open_subkey(&key) else { continue };
            let text = |n: &str| k.get_value::<String, _>(n).unwrap_or_default();
            let number = |n: &str| k.get_value::<u32, _>(n).unwrap_or(0);
            let name = text("DisplayName");
            // Updates and parts of Windows are not apps a person installed.
            if name.is_empty() || number("SystemComponent") == 1 || !text("ParentKeyName").is_empty() || text("UninstallString").is_empty() {
                continue;
            }
            let app = App {
                id: format!("{tag}:{key}"),
                version: text("DisplayVersion"),
                publisher: text("Publisher"),
                bytes: number("EstimatedSize") as u64 * 1024,
                path: text("InstallLocation").trim_matches('"').into(),
                leftovers: vec![],
                removable: number("NoRemove") != 1,
                name,
            };
            if !out.iter().any(|a| a.name == app.name && a.version == app.version) {
                out.push(app);
            }
        }
    }
    out
}

/// The command comes from the registry by key, never from the screen.
#[cfg(windows)]
fn run_uninstaller(id: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use winreg::enums::*;
    let (tag, key) = id.split_once(':').ok_or("Unknown app")?;
    let (hive, root) = match tag {
        "m" => (HKEY_LOCAL_MACHINE, UNINSTALL),
        "m32" => (HKEY_LOCAL_MACHINE, UNINSTALL_32),
        "u" => (HKEY_CURRENT_USER, UNINSTALL),
        _ => return Err("Unknown app".into()),
    };
    let command: String = winreg::RegKey::predef(hive)
        .open_subkey(format!("{root}\\{key}"))
        .and_then(|k| k.get_value("UninstallString"))
        .map_err(|_| "This app did not register an uninstaller".to_string())?;
    // `cmd` starts it the way Windows Settings does, including the administrator question.
    std::process::Command::new("cmd")
        .raw_arg(format!("/S /C \"{command}\""))
        .creation_flags(0x0800_0000) // no console window
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("The uninstaller did not start: {e}"))
}

#[cfg(not(windows))]
fn windows() -> Vec<App> {
    vec![]
}

#[cfg(not(windows))]
fn run_uninstaller(_: &str) -> Result<()> {
    Err("Only Windows has uninstallers".into())
}
