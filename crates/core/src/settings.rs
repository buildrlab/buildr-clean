use crate::env::read_json;
use crate::{Env, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "easy" or "advanced"
    pub mode: String,
    /// "system", "light" or "dark"
    pub theme: String,
    /// Days a held file can still be put back.
    pub hold_days: u64,
    /// "auto" deletes what is safe and holds the rest, "hold" holds everything, "delete" deletes everything.
    pub removal: String,
    /// Warn when less than this is free. 0 is off, which is the default: it adds a daily task to the system.
    pub warn_below_gb: u64,
    pub exclusions: Vec<PathBuf>,
    pub welcomed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { mode: "easy".into(), theme: "system".into(), hold_days: 7, removal: "auto".into(), warn_below_gb: 0, exclusions: vec![], welcomed: false }
    }
}

impl Settings {
    pub fn load(env: &Env) -> Self {
        read_json(&env.data.join("settings.json")).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    pub fn save(&self, env: &Env) -> Result<()> {
        write(&env.data.join("settings.json"), &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }

    /// True when the person asked us to leave this path, or something inside it, alone.
    pub fn excludes(&self, path: &Path) -> bool {
        self.exclusions.iter().any(|e| path.starts_with(e) || e.starts_with(path))
    }
}

/// Writes to a temporary name first, so a crash can never leave half a file.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let part = path.with_extension("part");
    std::fs::create_dir_all(path.parent().unwrap_or(path))
        .and_then(|_| std::fs::write(&part, bytes))
        .and_then(|_| std::fs::rename(&part, path))
        .map_err(|e| format!("Could not save {}: {e}", path.display()))
}
