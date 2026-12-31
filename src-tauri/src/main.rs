#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The desktop window. All the work happens in `buildr-clean-core`; this file only connects it.

use buildr_clean_core::{api, schedule, space, Env, Os};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri_plugin_notification::NotificationExt;

/// Runs an engine command on a worker thread, so a long scan never freezes the window.
#[tauri::command]
async fn call(name: String, args: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || api::call(&Env::real(), &name, args)).await.map_err(|e| e.to_string())?
}

fn start(program: &str, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    Command::new(program).args(args).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Shows a file in Finder or Explorer. It is selected, never opened.
#[tauri::command]
fn reveal(path: PathBuf) -> Result<(), String> {
    let env = Env::real();
    if !api::can_reveal(&env, &path) {
        return Err("That file is no longer there".into());
    }
    match env.os {
        Os::Mac => start("/usr/bin/open", &["-R".as_ref(), path.as_os_str()]),
        Os::Windows => select_in_explorer(&path),
        Os::Linux => start("xdg-open", &[path.parent().unwrap_or(&path).as_os_str()]),
    }
}

#[cfg(windows)]
fn select_in_explorer(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // Explorer reads its own command line and needs the quotes exactly here. A quote cannot be
    // part of a Windows path, so the path cannot break out of them.
    let shown = path.display().to_string().replace('/', "\\");
    Command::new("explorer").raw_arg(format!("/select,\"{shown}\"")).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn select_in_explorer(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Opens one of these places, and nothing else.
#[tauri::command]
fn open_place(place: &str) -> Result<(), String> {
    let env = Env::real();
    let target = match place {
        "full-disk-access" => "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles".into(),
        "login-items" => "x-apple.systempreferences:com.apple.LoginItems-Settings.extension".into(),
        "project" => "https://github.com/buildrlab/buildr-clean".into(),
        "rules-folder" => {
            let dir = env.data.join("rules");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            dir.into_os_string()
        }
        _ => return Err("Unknown place".into()),
    };
    let program = match env.os {
        Os::Mac => "/usr/bin/open",
        Os::Windows => "explorer",
        Os::Linux => "xdg-open",
    };
    start(program, &[&target])
}

fn main() {
    // The system's scheduler starts the app in these two ways. Neither opens a window.
    let asked = |job: schedule::Job| std::env::args().any(|a| a == job.flag);
    let quiet = asked(schedule::CLEAN) || asked(schedule::WATCH);
    let message = if asked(schedule::CLEAN) {
        api::scheduled_clean(&Env::real())
    } else if asked(schedule::WATCH) {
        space::check(&Env::real())
    } else {
        None
    };
    if quiet && message.is_none() {
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![call, reveal, open_place])
        .setup(move |app| {
            if let Some((title, body)) = &message {
                #[cfg(target_os = "macos")]
                app.set_activation_policy(tauri::ActivationPolicy::Accessory); // no Dock icon
                app.notification().builder().title(title).body(body).show()?;
                // It is sent on another thread, so give it a moment before leaving.
                std::thread::sleep(std::time::Duration::from_secs(3));
                std::process::exit(0);
            }
            let window = app.config().app.windows.first().ok_or("no window is set up")?;
            tauri::WebviewWindowBuilder::from_config(app.handle(), window)?.build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the window could not open");
}
