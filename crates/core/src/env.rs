//! Where things live on this computer. Everything takes an [`Env`], so tests can use a fake home.

use serde::Serialize;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

#[derive(Clone, Debug)]
pub struct Env {
    pub os: Os,
    pub home: PathBuf,
    /// Our own folder: settings, history and held files.
    pub data: PathBuf,
    pub vars: HashMap<String, String>,
}

impl Env {
    pub fn real() -> Self {
        let os = if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        };
        let vars: HashMap<String, String> = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        Self::new(os, std::env::home_dir().unwrap_or_default(), vars)
    }

    pub fn new(os: Os, home: PathBuf, vars: HashMap<String, String>) -> Self {
        let mut env = Env { os, home, data: PathBuf::new(), vars };
        env.data = env.var_path("BUILDR_CLEAN_DATA").unwrap_or_else(|| {
            match os {
                Os::Mac => env.home.join("Library/Application Support"),
                Os::Windows => env.local(),
                Os::Linux => env.home.join(".local/share"),
            }
            .join("buildr-clean")
        });
        env
    }

    fn var_path(&self, name: &str) -> Option<PathBuf> {
        self.vars.get(name).map(PathBuf::from).filter(|p| p.is_absolute() && p.components().count() > 1)
    }

    pub fn local(&self) -> PathBuf {
        self.var_path("LOCALAPPDATA").unwrap_or_else(|| self.home.join("AppData/Local"))
    }

    pub fn roaming(&self) -> PathBuf {
        self.var_path("APPDATA").unwrap_or_else(|| self.home.join("AppData/Roaming"))
    }

    pub fn windir(&self) -> PathBuf {
        self.var_path("SystemRoot").or_else(|| self.var_path("windir")).unwrap_or_else(|| PathBuf::from("C:\\Windows"))
    }

    pub fn claude(&self) -> PathBuf {
        self.var_path("CLAUDE_CONFIG_DIR").unwrap_or_else(|| self.home.join(".claude"))
    }

    pub fn codex(&self) -> PathBuf {
        self.var_path("CODEX_HOME").unwrap_or_else(|| self.home.join(".codex"))
    }

    pub fn huggingface(&self) -> PathBuf {
        self.var_path("HF_HOME").unwrap_or_else(|| self.home.join(".cache/huggingface"))
    }

    pub fn huggingface_hub(&self) -> PathBuf {
        self.var_path("HF_HUB_CACHE").unwrap_or_else(|| self.huggingface().join("hub"))
    }

    pub fn ollama_models(&self) -> PathBuf {
        self.var_path("OLLAMA_MODELS").unwrap_or_else(|| self.home.join(".ollama/models"))
    }

    /// Where desktop apps keep their data.
    pub fn app_data(&self) -> PathBuf {
        match self.os {
            Os::Mac => self.home.join("Library/Application Support"),
            Os::Windows => self.roaming(),
            Os::Linux => self.home.join(".config"),
        }
    }

    /// The temporary folder, but only when it really looks like one. A TMPDIR that points at,
    /// say, the home folder must never turn "clear temporary files" into "clear my files".
    pub fn temp(&self) -> Option<PathBuf> {
        match self.os {
            Os::Mac => self
                .var_path("TMPDIR")
                .filter(|p| p.starts_with("/var/folders") || p.starts_with("/private/var/folders"))
                .filter(|p| p.components().count() >= 6),
            Os::Windows => {
                let default = self.local().join("Temp");
                Some(self.var_path("TEMP").filter(|p| p.ends_with("Temp") && p.starts_with(&self.home)).unwrap_or(default))
            }
            Os::Linux => Some(self.var_path("TMPDIR").filter(|p| p.ends_with("tmp")).unwrap_or_else(|| "/tmp".into())),
        }
    }

    fn token(&self, name: &str) -> Option<PathBuf> {
        Some(match name {
            "~" => self.home.clone(),
            "temp" => self.temp()?,
            "local" => self.local(),
            "roaming" => self.roaming(),
            "windir" => self.windir(),
            "claude" => self.claude(),
            "codex" => self.codex(),
            "hf" => self.huggingface(),
            _ => return None,
        })
    }

    /// Splits `{local}/Foo/*` into the real folder behind `{local}` and the pattern `Foo/*`.
    pub fn split<'a>(&self, pattern: &'a str) -> Option<(PathBuf, &'a str)> {
        if let Some(rest) = pattern.strip_prefix("~/") {
            return Some((self.token("~")?, rest));
        }
        let (name, rest) = pattern.strip_prefix('{')?.split_once("}/")?;
        Some((self.token(name)?, rest))
    }

    /// Everything on disk that matches a rule pattern. Never looks through links below the base.
    pub fn expand(&self, pattern: &str) -> Vec<PathBuf> {
        let Some((base, rest)) = self.split(pattern) else { return vec![] };
        let full = format!("{}/{}", glob::Pattern::escape(&base.to_string_lossy()), rest);
        let Ok(found) = glob::glob_with(&full, self.match_options()) else { return vec![] };
        found.flatten().filter(|p| !has_link_below(&base, p)).collect()
    }

    /// Mac and Windows disks treat "Setup.exe" and "setup.exe" as the same name.
    fn match_options(&self) -> glob::MatchOptions {
        glob::MatchOptions { case_sensitive: self.os == Os::Linux, require_literal_separator: true, require_literal_leading_dot: false }
    }

    pub fn matches(&self, pattern: &str, path: &Path) -> bool {
        self.split(pattern)
            .and_then(|(base, rest)| glob::Pattern::new(&format!("{}/{}", glob::Pattern::escape(&base.to_string_lossy()), rest)).ok())
            .is_some_and(|p| p.matches_path_with(path, self.match_options()))
    }
}

/// True when `path`, or any folder between it and `base`, is a link. Following one could lead
/// a cleanup somewhere the rule never meant.
pub fn has_link_below(base: &Path, path: &Path) -> bool {
    let Ok(rest) = path.strip_prefix(base) else { return true };
    let mut at = base.to_path_buf();
    for part in rest.components() {
        if !matches!(part, Component::Normal(_)) {
            return true;
        }
        at.push(part);
        if at.symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(true) {
            return true;
        }
    }
    false
}

pub fn now() -> u64 {
    secs(std::time::SystemTime::now())
}

pub fn secs(t: std::time::SystemTime) -> u64 {
    t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}
