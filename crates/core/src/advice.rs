//! Plain advice about what is using space, and what to do about it.
//!
//! Some of the biggest space users should be shrunk by their own tool, not deleted by us. For
//! those the advice shows the command and leaves running it to the person.

use crate::ai::Overview;
use crate::env::{now, read_json};
use crate::measure::{size, Progress};
use crate::remove::Disk;
use crate::rules::{Found, Safety};
use crate::settings::write;
use crate::{docker, programs, space, Env, Os};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, Serialize)]
pub struct Advice {
    pub id: String,
    pub title: String,
    pub why: String,
    pub bytes: u64,
    /// A page in the app that deals with it.
    pub page: Option<String>,
    /// A command to copy and run yourself.
    pub command: Option<String>,
    pub warn: Option<String>,
}

fn gb(bytes: u64) -> String {
    let g = bytes as f64 / 1e9;
    if g >= 1.0 {
        format!("{g:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

const GB: u64 = 1_000_000_000;

pub fn advise(env: &Env, found: &[Found], ai: &Overview, disks: &[Disk], progress: &Progress) -> Vec<Advice> {
    let mut out = vec![];
    let mut add = |id: &str, title: String, why: &str, bytes: u64, page: Option<&str>, command: Option<&str>, warn: Option<&str>| {
        out.push(Advice { id: id.into(), title, why: why.into(), bytes, page: page.map(Into::into), command: command.map(Into::into), warn: warn.map(Into::into) })
    };

    // Models
    let twins: u64 = ai.models.iter().filter(|m| m.twin.is_some()).map(|m| m.bytes).sum::<u64>() / 2;
    if twins > 0 {
        add("ai-twins", format!("The same AI models are stored twice, using {}", gb(twins)), "Two tools each keep their own copy of the same weights. Keep the one in the tool you use most.", twins, Some("ai"), None, None);
    }
    let big: Vec<_> = ai.models.iter().filter(|m| m.too_big).collect();
    if !big.is_empty() {
        let bytes = big.iter().map(|m| m.bytes).sum();
        let title = if big.len() == 1 { format!("{} is probably too big for this computer", big[0].name) } else { format!("{} AI models are probably too big for this computer", big.len()) };
        add("ai-too-big", title, &format!("This computer has {} of memory. Models larger than about 80% of that run very slowly or not at all, unless you have a large separate graphics card.", gb(ai.memory)), bytes, Some("ai"), None, None);
    }
    let old: Vec<_> = ai.models.iter().filter(|m| m.kind == "model" && !m.too_big && m.modified > 0 && m.modified + 90 * 86400 < now()).collect();
    let bytes: u64 = old.iter().map(|m| m.bytes).sum();
    if bytes > 2 * GB {
        add("ai-old-models", format!("{} of AI models were downloaded over three months ago", gb(bytes)), "Newer small models are often better than older large ones. Check whether you still use these.", bytes, Some("ai"), None, Some("Tools do not record when a model was last used, so this goes by download date."));
    }
    if let Some(left) = ai.models.iter().find(|m| m.kind == "leftover" && m.bytes > GB / 10) {
        add("ollama-leftovers", format!("Ollama has {} of files no model uses", gb(left.bytes)), "They come from downloads that stopped and models that were removed.", left.bytes, Some("ai"), None, None);
    }

    // Agents
    let days = read_json(&env.claude().join("settings.json")).and_then(|v| v.get("cleanupPeriodDays")?.as_u64()).unwrap_or(30);
    let transcripts = found.iter().find(|f| f.rule.id == "claude-code-transcripts").map(|f| f.bytes).unwrap_or(0);
    if days > 60 && transcripts > GB / 2 {
        add("claude-retention", format!("Claude Code is set to keep sessions for {days} days"), "Sessions hold everything its tools printed, so they add up. A lower cleanupPeriodDays in ~/.claude/settings.json keeps this small by itself.", transcripts, Some("clean"), None, Some("Old sessions can no longer be resumed."));
    }

    // Things with their own tools
    let measured = |paths: &[PathBuf]| paths.iter().filter(|p| p.exists()).map(|p| size(p, progress).bytes).sum::<u64>();
    let (home, local) = (&env.home, env.local());
    let images = match env.os {
        Os::Mac => vec![home.join("Library/Containers/com.docker.docker/Data/vms")],
        Os::Windows => vec![local.join("Docker/wsl")],
        Os::Linux => vec![],
    };
    let bytes = measured(&images);
    if bytes > 5 * GB {
        let note = match env.os {
            Os::Windows => "Unused images download again when needed. Your volumes are kept. Windows keeps Docker's own disk file at its old size until you compact it.",
            _ => "Unused images download again when needed. Your volumes are kept.",
        };
        match docker::usage(env, progress) {
            Some(u) if u.build_cache > u.unused && u.build_cache > GB => {
                let why = format!("Docker uses {} in all. The build cache only makes the next build quicker. Another {} is in images and containers nothing uses.", gb(bytes), gb(u.unused));
                add("docker", format!("Docker's build cache holds {}", gb(u.build_cache)), &why, u.build_cache, None, Some("docker builder prune"), Some(note));
            }
            Some(u) => {
                let mut why = format!("Docker says {} of it is in images and stopped containers nothing uses, and {} is build cache. This clears both.", gb(u.unused), gb(u.build_cache));
                if u.volumes > GB {
                    why += &format!(" Another {} is in volumes nothing uses. Those can hold databases, so look through them yourself with docker volume ls.", gb(u.volumes));
                }
                add("docker", format!("Docker is using {}", gb(bytes)), &why, u.unused + u.build_cache, None, Some("docker system prune -a"), Some(note));
            }
            None => add("docker", format!("Docker is using {}", gb(bytes)), "This removes stopped containers, build cache and images no container uses. Start Docker and scan again to see how much of each there is.", bytes, None, Some("docker system prune -a"), Some(note)),
        }
    }
    if env.os == Os::Mac {
        let bytes = measured(&[home.join("Library/Developer/CoreSimulator/Devices")]);
        if bytes > 5 * GB {
            add("simulators", format!("iOS Simulators are using {}", gb(bytes)), "This removes simulators for iOS versions that Xcode no longer has.", bytes, None, Some("xcrun simctl delete unavailable"), None);
        }
    }
    // Only ask the real system, never while testing with a pretend one.
    if env.os == Os::Mac && cfg!(target_os = "macos") {
        let mut c = programs::quiet(Path::new("/usr/bin/tmutil"));
        c.args(["listlocalsnapshots", "/"]);
        let count = programs::run(c, progress, Duration::from_secs(20)).map(|o| o.text.matches("com.apple.TimeMachine.").count()).unwrap_or(0);
        if count > 0 {
            add("snapshots", format!("Time Machine keeps {count} {} on this Mac", if count == 1 { "snapshot" } else { "snapshots" }), "They hold on to files you delete, usually for about a day, so freed space may not show straight away. macOS removes them by itself. To do it now, open Disk Utility, choose View, Show APFS Snapshots, and delete them there.", 0, None, None, Some("You can no longer go back to those hours in Time Machine without your backup disk."));
        }
    }
    if env.os == Os::Windows {
        let top = |name: &str| env.windir().parent().map(|p| p.join(name));
        if let Some(p) = top("Windows.old").filter(|p| p.exists()) {
            add("windows-old", "Your previous version of Windows is still here".into(), "Windows keeps it so you can go back after an upgrade. Open Settings, System, Storage, Temporary files, and tick Previous Windows installation.", size(&p, progress).bytes, None, Some("start ms-settings:storagesense"), Some("You cannot go back to the older version afterwards."));
        }
        if let Some(m) = top("hiberfil.sys").and_then(|p| p.metadata().ok()).filter(|m| m.len() > 4 * GB) {
            add("hibernation", format!("Hibernation reserves {}", gb(m.len())), "If you never use Hibernate, turning it off gives this back. Run the command as administrator.", m.len(), None, Some("powercfg /hibernate off"), Some("Fast startup is turned off too. To undo it, run the same command with on."));
        }
    }
    if let Some(f) = found.iter().find(|f| f.rule.id == "ios-backups" && f.bytes > 5 * GB) {
        add("ios-backups", format!("{} phone and tablet backups use {}", f.items.len(), gb(f.bytes)), "If your devices back up to iCloud, older ones here may not be needed.", f.bytes, Some("clean"), None, Some("Check that a recent backup exists somewhere else first."));
    }

    if let Some(d) = disks.iter().find(|d| d.main) {
        if let Some(days) = space::days_left(&space::record(env, d.free)) {
            add(
                "filling-up",
                format!("At this pace your disk is full in about {}", space::in_words(days)),
                "This looks at how your free space changed over the last month. What grew, on this page, shows where it went.",
                0,
                Some("map"),
                None,
                None,
            );
        }
    }
    if let Some(d) = disks.iter().find(|d| d.main && d.total > 0 && d.free * 10 < d.total) {
        add("low-disk", format!("Only {} is free", gb(d.free)), "Computers slow down and updates fail when the disk is nearly full. Aim for at least 10% free. Large files is the quickest place to look.", 0, Some("large"), None, None);
    }
    out.sort_by_key(|a| (!["low-disk", "filling-up"].contains(&a.id.as_str()), std::cmp::Reverse(a.bytes)));
    out
}

// ---- A plan for a goal --------------------------------------------------------------------

/// The parts of a scan result that a plan needs, so the screen can plan without scanning again.
#[derive(Clone, Debug, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub safety: Safety,
    pub group: String,
    pub kind: Option<String>,
    pub bytes: u64,
    pub open_app: Option<String>,
}

impl From<&Found> for Candidate {
    fn from(f: &Found) -> Self {
        Candidate { id: f.rule.id.clone(), safety: f.rule.safety, group: f.rule.group.clone(), kind: f.rule.kind.clone(), bytes: f.bytes, open_app: f.open_app.clone() }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    /// Rule ids, gentlest first.
    pub ids: Vec<String>,
    pub bytes: u64,
    /// How far it falls short of the goal.
    pub short: u64,
}

/// The gentlest way to free `goal` bytes: safe things first, then as few of the "worth a check"
/// ones as will do. Someone's own data is never part of a plan, even when that means falling short.
/// Nor is the Trash, which holds their files and cannot be undone.
pub fn plan(found: &[Candidate], goal: u64) -> Plan {
    let of = |s: Safety| {
        let mut list: Vec<&Candidate> = found.iter().filter(|f| f.safety == s && f.open_app.is_none() && f.group != "personal" && f.kind.as_deref() != Some("trash") && f.bytes > 0).collect();
        list.sort_by_key(|f| std::cmp::Reverse(f.bytes));
        list
    };
    let mut picked: Vec<&Candidate> = vec![];
    let mut bytes = 0;
    for f in of(Safety::Safe).into_iter().chain(of(Safety::Check)) {
        if bytes >= goal {
            break;
        }
        bytes += f.bytes;
        picked.push(f);
    }
    // The last one added may have made earlier, less gentle ones unnecessary.
    for i in (0..picked.len()).rev() {
        if picked[i].safety == Safety::Check && bytes - picked[i].bytes >= goal {
            bytes -= picked.remove(i).bytes;
        }
    }
    Plan { ids: picked.iter().map(|f| f.id.clone()).collect(), bytes, short: goal.saturating_sub(bytes) }
}

// ---- What grew ----------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Snapshot {
    time: u64,
    sizes: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Growth {
    pub name: String,
    pub grew: u64,
    pub since: u64,
}

/// Remembers today's sizes, and says what grew most since the last scan at least a day ago.
pub fn growth(env: &Env, found: &[Found], ai: &Overview) -> Vec<Growth> {
    let file = env.data.join("sizes.json");
    let mut all: Vec<Snapshot> = read_json(&file).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let mut sizes: BTreeMap<String, u64> = ai.tools.iter().map(|t| (t.name.clone(), t.bytes)).collect();
    sizes.extend(found.iter().filter(|f| f.rule.group != "ai").map(|f| (f.rule.name.clone(), f.bytes)));
    let time = now();
    let before = all.iter().rev().find(|s| s.time + 86400 <= time).cloned();
    if all.last().is_some_and(|s| s.time + 86400 > time) && before.is_some() {
        all.pop(); // one a day is plenty
    }
    all.push(Snapshot { time, sizes: sizes.clone() });
    let extra = all.len().saturating_sub(90);
    all.drain(..extra);
    let _ = write(&file, &serde_json::to_vec(&all).unwrap_or_default());
    let Some(before) = before else { return vec![] };
    let mut out: Vec<Growth> = sizes
        .into_iter()
        .filter_map(|(name, bytes)| {
            let grew = bytes.saturating_sub(*before.sizes.get(&name)?);
            (grew > GB / 4).then_some(Growth { name, grew, since: before.time })
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.grew));
    out.truncate(5);
    out
}
