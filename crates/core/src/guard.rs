//! The last line of defence. Nothing is removed unless [`check`] says yes.
//!
//! This is a list of things we refuse whatever a rule, a custom rule, the screen or the command
//! line asks for. It is checked against the path as written and against where it really leads.

use crate::{Env, Os, Result};
use std::path::{Component, Path, PathBuf};

/// Refused themselves, but things inside them are allowed.
const KEEP_FOLDER: &[&str] = &[
    "Desktop", "Documents", "Downloads", "Pictures", "Music", "Movies", "Videos", "Public", "Applications", "OneDrive", "Dropbox",
    "Library", "Library/Caches", "Library/Application Support", "Library/Preferences", "Library/Containers",
    "Library/Group Containers", "Library/Logs", "Library/Developer", "Library/Developer/Xcode", "Library/LaunchAgents",
    "AppData", "AppData/Local", "AppData/LocalLow", "AppData/Roaming", "AppData/Local/Temp",
    ".config", ".cache", ".local", ".local/share", ".local/bin", ".cargo", ".npm", ".ollama", ".lmstudio", ".gemini", ".cursor",
];

/// Refused, along with everything inside them.
const NEVER: &[&str] = &[
    ".ssh", ".gnupg", ".aws", ".azure", ".kube", ".config/gcloud", ".config/gh", ".password-store", ".docker/config.json", ".gitconfig",
    ".netrc", ".npmrc", ".pypirc", ".cargo/credentials.toml", ".cargo/bin", ".ollama/id_ed25519", ".cache/huggingface/token",
    ".gemini/oauth_creds.json", ".gemini/settings.json", ".gemini/GEMINI.md", ".cursor/mcp.json", ".claude.json",
    "Library/Keychains", "Library/Mobile Documents", "Library/CloudStorage", "Library/Mail", "Library/Messages", "Library/Photos",
    "Library/Calendars", "Library/Accounts", "Library/Cookies/HSTS.plist",
    "AppData/Roaming/Microsoft/Credentials", "AppData/Roaming/Microsoft/Protect", "AppData/Local/Microsoft/Credentials",
    "AppData/Local/Packages", "ntuser.dat",
];

const NEVER_CLAUDE: &[&str] = &[
    ".credentials.json", ".claude.json", "settings.json", "settings.local.json", "CLAUDE.md", "plugins", "skills", "agents", "commands",
    "hooks", "rules", "workflows", "output-styles", "agent-memory", "jobs", "daemon", "keybindings.json",
];

const NEVER_CODEX: &[&str] = &["auth.json", "config.toml", "AGENTS.md", "memories", "prompts", "skills", "rules"];

const SYSTEM_UNIX: &[&str] = &[
    "/System", "/Library", "/usr", "/bin", "/sbin", "/etc", "/dev", "/opt", "/var", "/private", "/cores", "/boot", "/lib", "/lib64",
    "/proc", "/sys", "/run", "/root", "/nix", "/snap",
];

/// Libraries that look like one file or folder but hold thousands of irreplaceable ones.
const NEVER_INSIDE: &[&str] = &[".photoslibrary", ".musiclibrary", ".tvlibrary", ".aplibrary", ".fcpbundle", ".imovielibrary", ".sparsebundle", ".backupdb"];

pub fn check(env: &Env, path: &Path) -> Result<()> {
    let shown = path.display();
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return Err(format!("{shown} is not a full path"));
    }
    let meta = path.symlink_metadata().map_err(|e| format!("{shown}: {}", plain(&e)))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{shown} is a link to somewhere else"));
    }
    let real = path.canonicalize().map(tidy).map_err(|e| format!("{shown}: {}", plain(&e)))?;
    let homes = [env.home.clone(), env.home.canonicalize().map(tidy).unwrap_or_else(|_| env.home.clone())];
    for p in [path, real.as_path()] {
        for home in &homes {
            if let Some(why) = refuse(env, home, p) {
                return Err(format!("{shown} is protected: {why}"));
            }
        }
    }
    Ok(())
}

fn refuse(env: &Env, home: &Path, path: &Path) -> Option<&'static str> {
    let fold = |p: &Path| if env.os == Os::Linux { p.to_path_buf() } else { PathBuf::from(p.to_string_lossy().to_lowercase()) };
    let p = fold(path);
    let same = |other: &Path| p == fold(other);
    let inside = |other: &Path| p.starts_with(fold(other));
    let holds = |other: &Path| fold(other).starts_with(&p);

    if path.components().filter(|c| matches!(c, Component::Normal(_))).count() < 2 {
        return Some("it is too close to the top of the disk");
    }
    if holds(home) {
        return Some("your home folder is inside it");
    }
    if holds(&env.data) || inside(&env.data) {
        return Some("it belongs to buildr-clean");
    }
    for name in path.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()) {
        if NEVER_INSIDE.iter().any(|end| name.ends_with(end)) {
            return Some("it is a photo, media or backup library");
        }
        if name == ".git" {
            return Some("it is the history of a code project");
        }
        if name == "$recycle.bin" || name == "system volume information" {
            return Some("it belongs to the system");
        }
    }
    let list = |root: &Path, names: &[&str]| names.iter().any(|n| inside(&root.join(n)) || holds(&root.join(n)));
    if list(home, NEVER) || list(&env.claude(), NEVER_CLAUDE) || list(&env.codex(), NEVER_CODEX) {
        return Some("it holds passwords, settings or synced files");
    }
    // Claude Code keeps what it learned about each project next to that project's transcripts.
    if let Ok(rest) = p.strip_prefix(fold(&env.claude().join("projects"))) {
        let mut parts = rest.components();
        let project = parts.next();
        let inner = parts.next();
        if inner.is_some_and(|c| c.as_os_str() == "memory") || (project.is_some() && inner.is_none() && path.join("memory").exists()) || project.is_none() {
            return Some("it holds Claude Code's memory of a project");
        }
    }
    if KEEP_FOLDER.iter().any(|n| same(&home.join(n))) {
        return Some("it is one of your main folders");
    }
    if inside(home) {
        // OneDrive can hold the real Desktop, Documents and Pictures folders.
        let rest: Vec<String> = path.components().skip(home.components().count()).map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
        if rest.first().is_some_and(|f| f.starts_with("onedrive")) && rest.len() <= 2 && path.is_dir() {
            return Some("it is one of your main folders");
        }
        return None;
    }

    // Outside the home folder.
    if let Some(temp) = env.temp() {
        let temp_real = temp.canonicalize().map(tidy).unwrap_or_else(|_| temp.clone());
        if (inside(&temp) && !same(&temp)) || (inside(&temp_real) && !same(&temp_real)) {
            return None;
        }
    }
    if env.os == Os::Windows {
        let win = env.windir();
        for ok in ["Temp", "SoftwareDistribution/Download", "Minidump", "LiveKernelReports"] {
            if inside(&win.join(ok)) && !same(&win.join(ok)) {
                return None;
            }
        }
        if same(&win.join("MEMORY.DMP")) {
            return None;
        }
        let first = path.components().find(|c| matches!(c, Component::Normal(_))).map(|c| c.as_os_str().to_string_lossy().to_lowercase());
        let system = ["windows", "windows.old", "program files", "program files (x86)", "programdata", "recovery", "boot", "users", "perflogs", "$windows.~bt"];
        if inside(&win) || first.is_some_and(|f| system.contains(&f.as_str())) {
            return Some("it belongs to Windows, an app or another user");
        }
    } else if SYSTEM_UNIX.iter().any(|s| inside(Path::new(s))) || inside(Path::new("/Users")) || inside(Path::new("/home")) {
        return Some("it belongs to the system or another user");
    }
    None
}

/// Files that belong to an app rather than to you. The file tools list them, but will not remove them.
pub fn is_app_data(env: &Env, path: &Path) -> bool {
    let Ok(rest) = path.strip_prefix(&env.home) else { return path.components().any(|c| c.as_os_str().to_string_lossy().ends_with(".app")) };
    rest.components().any(|c| {
        let n = c.as_os_str().to_string_lossy();
        n.starts_with('.') || n.ends_with(".app") || n == "node_modules"
    }) || rest.starts_with("Library")
        || rest.starts_with("AppData")
}

/// Deleting one of these on this computer also deletes it from the cloud and other devices.
pub fn is_synced(path: &Path) -> bool {
    path.components().any(|c| {
        let n = c.as_os_str().to_string_lossy();
        ["OneDrive", "Dropbox", "Google Drive", "GoogleDrive", "iCloudDrive", "CloudStorage", "Mobile Documents"].iter().any(|s| n.starts_with(s))
    })
}

/// Windows spells real paths as `\\?\C:\...`, which would not compare equal to `C:\...`.
pub fn tidy(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

/// An I/O error in words that help.
pub fn plain(e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => "it is no longer there".into(),
        PermissionDenied if cfg!(target_os = "macos") => "macOS did not allow it. Full Disk Access may help".into(),
        PermissionDenied => "it is in use, or needs administrator rights".into(),
        _ => match e.raw_os_error() {
            Some(32) | Some(33) if cfg!(windows) => "an app has it open".into(),
            _ => e.to_string(),
        },
    }
}
