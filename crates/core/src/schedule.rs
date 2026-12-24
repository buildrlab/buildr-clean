//! A regular clean of the safe items, run by the system's own scheduler.

use crate::{Env, Result};
use serde::{Deserialize, Serialize};
#[cfg(not(any(windows, target_os = "macos")))]
use std::path::Path;
#[cfg(any(windows, target_os = "macos"))]
use std::{path::Path, process::Command};

pub const LABEL: &str = "com.buildrlab.clean.schedule";
/// The argument that makes the app clean quietly and exit.
pub const FLAG: &str = "--scheduled-clean";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    Never,
    Week,
    Month,
}

#[cfg(target_os = "macos")]
fn file(env: &Env) -> std::path::PathBuf {
    env.home.join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
}

#[cfg(target_os = "macos")]
pub fn get(env: &Env) -> Every {
    let Some(d) = plist::Value::from_file(file(env)).ok().and_then(|v| v.into_dictionary()) else { return Every::Never };
    match d.get("StartCalendarInterval").and_then(|v| v.as_dictionary()) {
        Some(i) if i.contains_key("Weekday") => Every::Week,
        Some(_) => Every::Month,
        None => Every::Never,
    }
}

#[cfg(target_os = "macos")]
pub fn set(env: &Env, every: Every, exe: &Path) -> Result<()> {
    let path = file(env);
    // SAFETY: getuid has no preconditions and cannot fail.
    let domain = format!("gui/{}", unsafe { libc::getuid() });
    let _ = Command::new("/bin/launchctl").args(["bootout", &format!("{domain}/{LABEL}")]).output();
    if every == Every::Never {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let mut when = plist::Dictionary::new();
    when.insert(if every == Every::Week { "Weekday" } else { "Day" }.into(), 1.into());
    when.insert("Hour".into(), 12.into());
    when.insert("Minute".into(), 0.into());
    let mut d = plist::Dictionary::new();
    d.insert("Label".into(), LABEL.into());
    d.insert("ProgramArguments".into(), plist::Value::Array(vec![exe.to_string_lossy().to_string().into(), FLAG.into()]));
    d.insert("StartCalendarInterval".into(), when.into());
    d.insert("LowPriorityIO".into(), true.into());
    let mut bytes = vec![];
    plist::Value::Dictionary(d).to_writer_xml(&mut bytes).map_err(|e| e.to_string())?;
    crate::settings::write(&path, &bytes)?;
    let out = Command::new("/bin/launchctl").arg("bootstrap").arg(&domain).arg(&path).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("macOS did not accept the schedule: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

#[cfg(windows)]
fn schtasks(args: &[&str]) -> Result<String> {
    use std::os::windows::process::CommandExt;
    let out = Command::new("schtasks").args(args).creation_flags(0x0800_0000).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().into())
    }
}

#[cfg(windows)]
pub fn get(_: &Env) -> Every {
    // The XML form is the same in every language Windows speaks.
    match schtasks(&["/Query", "/TN", LABEL, "/XML"]) {
        Ok(xml) if xml.contains("ScheduleByMonth>") => Every::Month,
        Ok(_) => Every::Week,
        Err(_) => Every::Never,
    }
}

#[cfg(windows)]
pub fn set(env: &Env, every: Every, exe: &Path) -> Result<()> {
    let run = format!("\"{}\" {FLAG}", exe.display());
    match every {
        Every::Never if get(env) == Every::Never => Ok(()),
        Every::Never => schtasks(&["/Delete", "/F", "/TN", LABEL]).map(|_| ()),
        // No day is given, because day names are translated on some versions of Windows.
        Every::Week => schtasks(&["/Create", "/F", "/TN", LABEL, "/TR", &run, "/SC", "WEEKLY", "/ST", "12:00"]).map(|_| ()),
        Every::Month => schtasks(&["/Create", "/F", "/TN", LABEL, "/TR", &run, "/SC", "MONTHLY", "/D", "1", "/ST", "12:00"]).map(|_| ()),
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn get(_: &Env) -> Every {
    Every::Never
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn set(_: &Env, _: Every, _: &Path) -> Result<()> {
    Err("Schedules are only available on Mac and Windows".into())
}
