//! Programs that start by themselves when you sign in. They can be switched off and on again;
//! nothing is deleted.

use crate::{Env, Result};
use serde::Serialize;
#[cfg(any(target_os = "macos", test))]
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize)]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    pub command: String,
    pub enabled: bool,
    /// False when it takes an administrator to change it.
    pub changeable: bool,
    pub place: String,
}

#[cfg(any(target_os = "macos", test))]
fn read_agent(path: &Path) -> Option<(String, String)> {
    let d = plist::Value::from_file(path).ok()?.into_dictionary()?;
    let label = d.get("Label")?.as_string()?.to_string();
    let program = d.get("Program").and_then(|p| p.as_string()).map(String::from);
    let args = d.get("ProgramArguments").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|v| v.as_string()).collect::<Vec<_>>().join(" "));
    Some((label, args.or(program)?))
}

/// "com.example.updater" is what the file says. "example updater" is easier to read.
#[cfg(any(target_os = "macos", test))]
fn friendly(label: &str) -> String {
    let parts: Vec<&str> = label.split('.').filter(|p| !["com", "org", "net", "io", "app", "co", "dev", "agent"].contains(p)).collect();
    if parts.is_empty() {
        label.into()
    } else {
        parts.join(" ")
    }
}

#[cfg(target_os = "macos")]
fn domain() -> String {
    // SAFETY: getuid has no preconditions and cannot fail.
    format!("gui/{}", unsafe { libc::getuid() })
}

#[cfg(target_os = "macos")]
fn agents(env: &Env) -> Vec<(PathBuf, &'static str)> {
    [(env.home.join("Library/LaunchAgents"), "Just you"), (PathBuf::from("/Library/LaunchAgents"), "Everyone on this Mac")]
        .into_iter()
        .flat_map(|(dir, place)| std::fs::read_dir(dir).into_iter().flatten().flatten().map(move |e| (e.path(), place)))
        .filter(|(p, _)| p.extension().is_some_and(|e| e == "plist"))
        .collect()
}

#[cfg(target_os = "macos")]
pub fn list(env: &Env) -> Vec<StartupItem> {
    let out = std::process::Command::new("/bin/launchctl").args(["print-disabled", &domain()]).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let off = |label: &str| out.lines().any(|l| l.contains(&format!("\"{label}\"")) && (l.contains("=> disabled") || l.contains("=> true")));
    agents(env)
        .into_iter()
        .filter_map(|(p, place)| {
            let (label, command) = read_agent(&p)?;
            let ours = [crate::schedule::CLEAN.label, crate::schedule::WATCH.label].contains(&label.as_str());
            (!ours).then(|| StartupItem { name: friendly(&label), enabled: !off(&label), command, changeable: true, place: place.into(), id: label })
        })
        .collect()
}

#[cfg(target_os = "macos")]
pub fn set(env: &Env, id: &str, enabled: bool) -> Result<()> {
    if !list(env).iter().any(|i| i.id == id) {
        return Err("That item is no longer there".into());
    }
    let verb = if enabled { "enable" } else { "disable" };
    let out = std::process::Command::new("/bin/launchctl").args([verb, &format!("{}/{id}", domain())]).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(windows)]
mod registry {
    use super::*;
    use winreg::enums::*;
    use winreg::{RegKey, RegValue};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    pub fn list(_: &Env) -> Vec<StartupItem> {
        let mut out = vec![];
        for (hive, tag, place) in [(HKEY_CURRENT_USER, "u", "Just you"), (HKEY_LOCAL_MACHINE, "m", "Everyone on this PC")] {
            let root = RegKey::predef(hive);
            let Ok(run) = root.open_subkey(RUN) else { continue };
            let approved = root.open_subkey(APPROVED).ok();
            for name in run.enum_values().flatten().map(|(n, _)| n) {
                // Task Manager keeps the switch here. An odd first byte means off.
                let off = approved.as_ref().and_then(|a| a.get_raw_value(&name).ok()).is_some_and(|v| v.bytes.first().is_some_and(|b| b % 2 == 1));
                out.push(StartupItem {
                    id: format!("{tag}:{name}"),
                    command: run.get_value::<String, _>(&name).unwrap_or_default(),
                    enabled: !off,
                    changeable: tag == "u",
                    place: place.into(),
                    name,
                });
            }
        }
        out
    }

    pub fn set(env: &Env, id: &str, enabled: bool) -> Result<()> {
        if !list(env).iter().any(|i| i.id == id && i.changeable) {
            return Err("That item cannot be changed from here".into());
        }
        let name = id.trim_start_matches("u:");
        let mut bytes = vec![0u8; 12];
        bytes[0] = if enabled { 2 } else { 3 };
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(APPROVED).map_err(|e| e.to_string())?;
        key.set_raw_value(name, &RegValue { bytes: bytes.into(), vtype: REG_BINARY }).map_err(|e| e.to_string())
    }
}
#[cfg(windows)]
pub use registry::{list, set};

#[cfg(not(any(windows, target_os = "macos")))]
pub fn list(_: &Env) -> Vec<StartupItem> {
    vec![]
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn set(_: &Env, _: &str, _: bool) -> Result<()> {
    Err("Startup items are only available on Mac and Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_launch_agent() {
        let dir = tempfile::tempdir().unwrap();
        let file: PathBuf = dir.path().join("a.plist");
        std::fs::write(&file, r#"<?xml version="1.0"?><plist version="1.0"><dict><key>Label</key><string>com.example.updater</string><key>ProgramArguments</key><array><string>/bin/x</string><string>--quiet</string></array></dict></plist>"#).unwrap();
        assert_eq!(read_agent(&file), Some(("com.example.updater".into(), "/bin/x --quiet".into())));
        assert_eq!(friendly("com.example.updater"), "example updater");
    }
}
