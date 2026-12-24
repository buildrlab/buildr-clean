//! Finding and running other programs, such as git and Homebrew.

use crate::measure::Progress;
use crate::{Env, Os, Result};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Looks in `places` first, then in PATH. An app opened from the Dock gets a very short PATH, so
/// the usual places have to be named.
pub fn find(env: &Env, name: &str, places: &[PathBuf]) -> Option<PathBuf> {
    let path = env.vars.iter().find(|(k, _)| k.eq_ignore_ascii_case("PATH")).map(|(_, v)| v.as_str()).unwrap_or("");
    places
        .iter()
        .cloned()
        .chain(std::env::split_paths(path))
        // Apple's stand-ins in /usr/bin open an installer when the real tool is missing.
        .filter(|d| d.is_absolute() && !(env.os == Os::Mac && d == Path::new("/usr/bin")))
        .map(|d| d.join(name))
        // Not is_file, because winget is a special kind of link that cannot be read.
        .find(|p| p.symlink_metadata().is_ok_and(|m| !m.is_dir()))
}

pub fn git(env: &Env) -> Option<PathBuf> {
    match env.os {
        Os::Windows => find(env, "git.exe", &["C:\\Program Files\\Git\\cmd".into(), env.local().join("Programs\\Git\\cmd")]),
        _ => find(
            env,
            "git",
            &["/opt/homebrew/bin", "/usr/local/bin", "/Library/Developer/CommandLineTools/usr/bin", "/Applications/Xcode.app/Contents/Developer/usr/bin"].map(PathBuf::from),
        ),
    }
}

/// A command with no window and no way to stop and ask a question.
pub fn quiet(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    // Its neighbours too: npm needs the node next to it.
    if let Some(dir) = program.parent() {
        let rest = std::env::var_os("PATH").unwrap_or_default();
        if let Ok(path) = std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&rest))) {
            c.env("PATH", path);
        }
    }
    c
}

pub struct Output {
    pub ok: bool,
    pub text: String,
    pub error: String,
}

/// Runs a command to the end, unless the person presses Stop or it takes longer than `limit`.
pub fn run(mut command: Command, progress: &Progress, limit: Duration) -> Result<Output> {
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    // Read both at once, because a full pipe would make the program wait for ever.
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = vec![];
            pipe.map(|mut p| p.read_to_end(&mut bytes));
            String::from_utf8_lossy(&bytes).to_string()
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if progress.stopped() || start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if progress.stopped() { "Stopped" } else { "It took too long to answer" }.into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Ok(Output { ok: status.success(), text: out.join().unwrap_or_default(), error: err.join().unwrap_or_default() })
}
