//! What Docker itself says it could give back.

use crate::measure::Progress;
use crate::{programs, Env, Os};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// Layers kept to make the next build quicker.
    pub build_cache: u64,
    /// Images and stopped containers nothing uses.
    pub unused: u64,
    /// Volumes no container uses. They can hold databases, so they are only ever mentioned.
    pub volumes: u64,
}

/// None when Docker is missing, not running, or set to manage another computer.
pub fn usage(env: &Env, progress: &Progress) -> Option<Usage> {
    let docker = match env.os {
        Os::Windows => programs::find(env, "docker.exe", &["C:\\Program Files\\Docker\\Docker\\resources\\bin".into()]),
        _ => programs::find(env, "docker", &["/usr/local/bin".into(), "/opt/homebrew/bin".into(), env.home.join(".docker/bin")]),
    }?;
    let ask = |args: &[&str]| {
        let mut c = programs::quiet(&docker);
        c.args(args);
        programs::run(c, progress, Duration::from_secs(20)).ok().filter(|o| o.ok).map(|o| o.text)
    };
    if env.vars.contains_key("DOCKER_HOST") || !["default", "desktop-linux", "desktop-windows"].contains(&ask(&["context", "show"])?.trim()) {
        return None;
    }
    read(&ask(&["system", "df", "--format", "{{json .}}"])?)
}

/// Reads one line of JSON for each kind of thing.
pub fn read(text: &str) -> Option<Usage> {
    let mut out = Usage::default();
    let mut any = false;
    for v in text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()) {
        let Some(bytes) = v["Reclaimable"].as_str().and_then(bytes) else { continue };
        any = true;
        match v["Type"].as_str() {
            Some("Build Cache") => out.build_cache += bytes,
            Some("Images" | "Containers") => out.unused += bytes,
            Some("Local Volumes") => out.volumes += bytes,
            _ => {}
        }
    }
    any.then_some(out)
}

/// "11.63MB (70%)"
fn bytes(s: &str) -> Option<u64> {
    let s = s.split_whitespace().next()?;
    let at = s.find(|c: char| c.is_ascii_alphabetic())?;
    let unit = match s[at..].to_ascii_lowercase().as_str() {
        "b" => 1.0,
        "kb" => 1e3,
        "mb" => 1e6,
        "gb" => 1e9,
        "tb" => 1e12,
        _ => return None,
    };
    Some((s[..at].parse::<f64>().ok()? * unit) as u64)
}
