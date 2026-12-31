//! End-to-end tests of the engine against a throwaway home folder.

use buildr_clean_core::measure::Progress;
use buildr_clean_core::remove::{self, How, Target};
use buildr_clean_core::rules::{self, Pick, Safety};
use buildr_clean_core::settings::Settings;
use buildr_clean_core::{advice, ai, api, apps, docker, finder, guard, histories, moves, report, space, updates, worktrees, Env, Os};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

struct Home {
    _dir: tempfile::TempDir,
    env: Env,
}

fn native() -> Os {
    if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Mac
    } else {
        Os::Linux
    }
}

fn home_for(os: Os) -> Home {
    let dir = tempfile::tempdir().unwrap();
    // The real path, because /var is a link on macOS and Windows may hand out short names.
    let home = guard::tidy(dir.path().canonicalize().unwrap()).join("sam");
    fs::create_dir_all(&home).unwrap();
    // Its own temporary folder too. Without this, a cleaning test on Linux would clear the real /tmp.
    let vars = HashMap::from([("TMPDIR".into(), home.join("tmp").to_string_lossy().to_string())]);
    Home { env: Env::new(os, home, vars), _dir: dir }
}

fn home() -> Home {
    home_for(native())
}

impl Home {
    fn path(&self, p: &str) -> PathBuf {
        self.env.home.join(p)
    }
    fn file(&self, p: &str, bytes: usize) -> PathBuf {
        self.write(p, &vec![7u8; bytes])
    }
    fn write(&self, p: &str, content: &[u8]) -> PathBuf {
        let path = self.path(p);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }
    fn age(&self, p: &Path, days: u64) {
        let f = fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(days * 86400)).unwrap();
    }
    fn scan(&self, id: &str) -> Option<rules::Found> {
        rules::scan(&self.env, &Progress::default(), Some(&HashSet::from([id.to_string()]))).pop()
    }
    fn clean(&self, id: &str, how: Option<How>) -> remove::Report {
        rules::clean(&self.env, &[Pick { id: id.into(), paths: None }], how, false, "Test")
    }
    fn npm(&self) -> &'static str {
        if self.env.os == Os::Windows { "AppData/Local/npm-cache/_cacache" } else { ".npm/_cacache" }
    }
}

fn target(path: PathBuf, how: How) -> Target {
    Target { path, label: "Test".into(), how, keep_dir: false }
}

// ---- Rules --------------------------------------------------------------------------------

#[test]
fn built_in_rules_are_sound() {
    let h = home();
    let (all, problems) = rules::load(&h.env);
    assert!(problems.is_empty());
    let ids: HashSet<_> = all.iter().map(|r| &r.id).collect();
    assert_eq!(ids.len(), all.len(), "ids must be unique");
    for r in &all {
        assert!(!r.what.is_empty() && !r.after.is_empty(), "{} must explain itself", r.id);
        assert!(["system", "browsers", "apps", "privacy", "personal", "ai", "developer"].contains(&r.group.as_str()), "{}: {}", r.id, r.group);
        assert!(r.is_trash() || !(r.mac.is_empty() && r.windows.is_empty() && r.linux.is_empty()), "{} looks nowhere", r.id);
        if ["privacy", "personal"].contains(&r.group.as_str()) {
            assert!(r.safety != Safety::Safe, "{} is about someone's own things", r.id);
        }
    }
}

/// Makes a file for every pattern of every rule, on a fake Mac, PC and Linux home, and checks
/// that the scanner may offer it. This catches a rule that the guard would refuse, and typos.
#[test]
fn every_rule_finds_what_it_describes() {
    for os in [Os::Mac, Os::Windows, Os::Linux] {
        let h = home_for(os);
        for rule in rules::load(&h.env).0 {
            for pattern in rule.patterns(os) {
                if pattern.starts_with("{temp}") || pattern.starts_with("{windir}") {
                    continue; // outside the home folder
                }
                let (base, rest) = h.env.split(pattern).unwrap_or_else(|| panic!("{}: {pattern}", rule.id));
                let sample = base.join(rest.replace('*', "sample").replace('?', "a"));
                fs::create_dir_all(sample.parent().unwrap()).unwrap();
                if !sample.exists() {
                    fs::write(&sample, "x").unwrap();
                }
                assert!(h.env.expand(pattern).contains(&sample), "{}: {pattern} does not match {}", rule.id, sample.display());
                guard::check(&h.env, &sample).unwrap_or_else(|e| panic!("{} can never clean: {e}", rule.id));
            }
        }
    }
}

#[test]
fn broad_or_escaping_rules_are_refused() {
    let rule = |path: &str, extra: &str| format!("[[rule]]\nid='x'\nname='x'\ngroup='apps'\nsafety='check'\nwhat='x'\nafter='x'\nmac=['{path}']\n{extra}");
    assert!(rules::parse(&rule("~/Foo/*", "")).is_ok());
    for bad in ["~/*", "/etc/*", "~/Foo/../../x", "~/**/x", "Foo", "~//x"] {
        assert!(rules::parse(&rule(bad, "")).is_err(), "{bad} should be refused");
    }
    assert!(rules::parse(&rule("~/Foo/*", "easy=true")).is_err(), "easy needs safe");
    assert!(rules::parse(&rule("~/Foo/*", "typo=1")).is_err(), "unknown fields are typos");
}

#[test]
fn own_rules_load_and_never_join_easy_mode() {
    let h = home();
    let text = "[[rule]]\nid='mine'\nname='Mine'\ngroup='apps'\nsafety='safe'\neasy=true\nwhat='x'\nafter='x'\nmac=['~/Mine/*']\nwindows=['~/Mine/*']\nlinux=['~/Mine/*']\n";
    fs::create_dir_all(h.env.data.join("rules")).unwrap();
    fs::write(h.env.data.join("rules/mine.toml"), text).unwrap();
    fs::write(h.env.data.join("rules/broken.toml"), "nonsense").unwrap();
    h.file("Mine/a", 9000);
    let (all, problems) = rules::load(&h.env);
    assert!(!all.iter().find(|r| r.id == "custom/mine").unwrap().easy);
    assert_eq!(problems.len(), 1);
    assert!(h.scan("custom/mine").is_some());
}

#[test]
fn cleaning_a_cache_empties_it_and_keeps_the_folder() {
    let h = home();
    let dir = h.npm();
    h.file(&format!("{dir}/a/b"), 100_000);
    let keep = h.file("Documents/letter.txt", 10);
    let found = h.scan("npm-cache").unwrap();
    assert!(found.bytes >= 100_000);
    let r = h.clean("npm-cache", None);
    assert_eq!((r.freed >= 100_000, r.held, r.problem_count), (true, 0, 0), "{:?}", r.problems);
    assert!(h.path(dir).is_dir() && !h.path(dir).join("a").exists() && keep.exists());
    assert_eq!(remove::history(&h.env).len(), 1);
}

#[test]
fn a_preview_changes_nothing() {
    let h = home();
    let f = h.file(&format!("{}/a", h.npm()), 5000);
    let r = rules::clean(&h.env, &[Pick { id: "npm-cache".into(), paths: None }], None, true, "Preview");
    assert!(r.freed > 0 && f.exists() && remove::history(&h.env).is_empty());
}

#[test]
fn only_ticked_paths_that_the_rule_finds_are_cleaned() {
    let h = home();
    let (a, b) = (h.file("Downloads/a.crdownload", 9000), h.file("Downloads/b.crdownload", 9000));
    let other = h.file("Documents/thesis.txt", 9000);
    [&a, &b].iter().for_each(|p| h.age(p, 30));
    let pick = Pick { id: "unfinished-downloads".into(), paths: Some(vec![a.clone(), other.clone()]) };
    rules::clean(&h.env, &[pick], Some(How::Delete), false, "Test");
    assert!(!a.exists() && b.exists() && other.exists());
}

#[test]
fn recent_files_are_left_alone() {
    let h = home();
    let old = h.file("Downloads/old.part", 9000);
    let new = h.file("Downloads/new.part", 9000);
    h.age(&old, 30);
    let found = h.scan("unfinished-downloads").unwrap();
    assert_eq!(found.items.iter().map(|i| &i.path).collect::<Vec<_>>(), [&old]);
    assert!(new.exists());
}

#[test]
fn installers_are_found_however_they_are_written() {
    let h = home_for(Os::Windows);
    let f = h.file("Downloads/ChromeSetup.exe", 9000);
    h.age(&f, 60);
    assert_eq!(h.scan("old-installers").unwrap().items.len(), 1);
}

#[test]
fn exclusions_win_over_everything() {
    let h = home();
    let f = h.file(&format!("{}/deep/a", h.npm()), 5000);
    Settings { exclusions: vec![h.path(h.npm()).join("deep")], ..Default::default() }.save(&h.env).unwrap();
    assert!(h.scan("npm-cache").is_none());
    let r = remove::run(&h.env, "Test", vec![target(f.clone(), How::Delete)], false);
    assert!(f.exists() && r.problem_count == 1);
}

#[cfg(unix)]
#[test]
fn links_are_never_followed() {
    use std::os::unix::fs::symlink;
    let h = home();
    let mine = h.file("Documents/photos/one.jpg", 9000);
    // The cache folder itself is a link.
    fs::create_dir_all(h.path(".npm")).unwrap();
    symlink(h.path("Documents/photos"), h.path(".npm/_cacache")).unwrap();
    assert!(h.scan("npm-cache").is_none());
    // A link inside a cache folder.
    fs::remove_file(h.path(".npm/_cacache")).unwrap();
    h.file(".npm/_cacache/real", 9000);
    symlink(h.path("Documents/photos"), h.path(".npm/_cacache/link")).unwrap();
    h.clean("npm-cache", None);
    assert!(mine.exists() && !h.path(".npm/_cacache/link").is_symlink());
    // A picked file reached through a link that leads somewhere protected.
    let key = h.file(".ssh/id_rsa", 10);
    symlink(h.path(".ssh"), h.path("innocent")).unwrap();
    assert!(guard::check(&h.env, &h.path("innocent/id_rsa")).is_err() && key.exists());
}

#[test]
fn shared_files_are_not_counted_as_space() {
    let h = home();
    let store = h.file("store/pkg", 1_000_000);
    fs::create_dir_all(h.path("app/node_modules")).unwrap();
    fs::hard_link(&store, h.path("app/node_modules/pkg")).unwrap();
    let p = Progress::default();
    assert_eq!(buildr_clean_core::measure::size(&h.path("app/node_modules"), &p).bytes, 0);
    assert!(buildr_clean_core::measure::size(&h.env.home, &p).bytes >= 1_000_000);
}

// ---- Guard --------------------------------------------------------------------------------

#[test]
fn the_guard_refuses_what_matters() {
    for os in [Os::Mac, Os::Windows, Os::Linux] {
        let h = home_for(os);
        let refused = [
            ".ssh/id_ed25519", ".aws/credentials", ".claude.json", ".claude/settings.json", ".claude/.credentials.json", ".claude/skills/x/SKILL.md",
            ".claude/projects/p/memory/MEMORY.md", ".codex/auth.json", ".gitconfig", "code/app/.git/config", "Library/Keychains/login.keychain-db",
            "Library/Mobile Documents/com~apple~CloudDocs/a", "Pictures/Photos Library.photoslibrary/originals/1.heic", ".cache/huggingface/token",
            "Documents/x", "Downloads/x", "Desktop/x", ".ollama/x",
        ];
        for p in refused {
            let f = h.file(p, 5);
            // The last few stand for "the folder itself".
            let check = if p.ends_with("/x") { f.parent().unwrap().to_path_buf() } else { f };
            assert!(guard::check(&h.env, &check).is_err(), "{os:?} should refuse {}", check.display());
        }
        for folder in [".claude", ".claude/projects", ".claude/projects/p", ".codex", ".ssh", "code/app/.git", "Library"] {
            assert!(guard::check(&h.env, &h.path(folder)).is_err(), "{os:?} should refuse {folder}");
        }
        assert!(guard::check(&h.env, &h.env.home).is_err());
        assert!(guard::check(&h.env, h.env.home.parent().unwrap()).is_err());
        assert!(guard::check(&h.env, Path::new("relative")).is_err());
        assert!(guard::check(&h.env, &h.path("Documents/../.ssh")).is_err());
        assert!(guard::check(&h.env, &h.file("Documents/big.zip", 5)).is_ok());
        assert!(guard::check(&h.env, &h.file(".claude/projects/p/abc.jsonl", 5)).is_ok());
    }
}

#[test]
fn the_guard_ignores_letter_case_where_the_system_does() {
    // On a case-sensitive disk this simulates the check; the names never reach the disk layer.
    let h = home_for(Os::Mac);
    assert!(guard::check(&h.env, &h.file(".SSH/id_rsa", 5)).is_err());
}

#[test]
fn system_folders_are_refused() {
    let env = Env::real();
    let list: &[&str] = if cfg!(windows) { &["C:\\Windows", "C:\\Windows\\System32", "C:\\Program Files", "C:\\Users"] } else { &["/", "/usr", "/usr/bin", "/etc/hosts", "/bin"] };
    for p in list {
        assert!(guard::check(&env, Path::new(p)).is_err(), "{p}");
    }
}

#[test]
fn a_strange_temp_folder_is_not_trusted() {
    let vars = HashMap::from([("TMPDIR".to_string(), "/Users/sam".to_string())]);
    assert_eq!(Env::new(Os::Mac, "/Users/sam".into(), vars).temp(), None);
}

// ---- Holding and undo ---------------------------------------------------------------------

#[test]
fn held_files_can_be_put_back() {
    let h = home();
    let f = h.write("Documents/plan.txt", b"plan");
    let dir = h.file("Documents/old/a/b.txt", 9000);
    let r = remove::run(&h.env, "Test", vec![target(f.clone(), How::Hold), target(h.path("Documents/old"), How::Hold)], false);
    assert!(!f.exists() && !dir.exists() && r.freed == 0 && r.held >= 9000, "{:?}", r.problems);
    assert_eq!(remove::held(&h.env)[0].items.len(), 2);
    let back = remove::restore(&h.env, &r.id, None).unwrap();
    assert_eq!((back.restored, back.problems.len()), (2, 0));
    assert_eq!(fs::read(&f).unwrap(), b"plan");
    assert!(dir.exists() && remove::held(&h.env).is_empty());
}

#[test]
fn undo_never_overwrites_a_newer_file() {
    let h = home();
    let f = h.write("Documents/plan.txt", b"old");
    let r = remove::run(&h.env, "Test", vec![target(f.clone(), How::Hold)], false);
    fs::write(&f, b"new").unwrap();
    let back = remove::restore(&h.env, &r.id, None).unwrap();
    assert_eq!((back.restored, back.problems.len()), (0, 1));
    assert_eq!(fs::read(&f).unwrap(), b"new");
    assert_eq!(remove::held(&h.env).len(), 1, "the old one is still held");
}

#[test]
fn held_files_go_when_their_time_is_up() {
    let h = home();
    remove::run(&h.env, "Test", vec![target(h.file("Documents/a", 9000), How::Hold)], false);
    Settings { hold_days: 0, ..Default::default() }.save(&h.env).unwrap();
    assert_eq!(remove::purge_expired(&h.env), 0, "a shorter setting does not break the promise made earlier");
    remove::run(&h.env, "Test", vec![target(h.file("Documents/b", 9000), How::Hold)], false);
    assert!(remove::purge_expired(&h.env) >= 9000);
    assert_eq!(remove::held(&h.env).len(), 1);
}

#[test]
fn a_tampered_undo_list_cannot_delete_other_files() {
    let h = home();
    let mine = h.file("Documents/mine", 10);
    fs::create_dir_all(h.env.data.join("held")).unwrap();
    let line = serde_json::json!({ "from": "/x", "to": mine, "bytes": 1, "label": "x" });
    fs::write(h.env.data.join("held/1-1-1.jsonl"), line.to_string()).unwrap();
    let _ = remove::purge(&h.env, "1-1-1");
    assert!(mine.exists());
    assert!(remove::purge(&h.env, "../../x").is_err());
}

// ---- AI -----------------------------------------------------------------------------------

fn ollama(h: &Home, name: &str, layers: &[(&str, usize)]) {
    let mut list = vec![];
    for (i, (c, size)) in layers.iter().enumerate() {
        let digest = c.repeat(64);
        let blob = format!(".ollama/models/blobs/sha256-{digest}");
        if !h.path(&blob).exists() {
            h.file(&blob, *size);
        }
        let kind = if i == 0 { "application/vnd.ollama.image.model" } else { "application/vnd.ollama.image.license" };
        list.push(serde_json::json!({ "mediaType": kind, "digest": format!("sha256:{digest}"), "size": size }));
    }
    h.write(&format!(".ollama/models/manifests/registry.ollama.ai/library/{name}"), serde_json::json!({ "layers": list }).to_string().as_bytes());
}

fn models(h: &Home) -> Vec<ai::Model> {
    ai::models(&h.env, &Progress::default(), 16 << 30)
}

#[test]
fn ollama_models_that_share_files_stay_whole() {
    let h = home();
    ollama(&h, "llama/8b", &[("a", 500_000), ("c", 200_000)]);
    ollama(&h, "llama/tuned", &[("b", 300_000), ("c", 200_000)]);
    let list = models(&h);
    let m = list.iter().find(|m| m.name == "llama:8b").unwrap();
    assert!(m.bytes >= 500_000 && m.bytes < 600_000 && m.total >= 700_000, "{m:?}");
    let r = ai::remove_models(&h.env, std::slice::from_ref(&m.id), Some(How::Delete), false);
    assert_eq!(r.problem_count, 0, "{:?}", r.problems);
    let blob = |c: &str| h.path(&format!(".ollama/models/blobs/sha256-{}", c.repeat(64)));
    assert!(!blob("a").exists() && blob("b").exists() && blob("c").exists());
    // The last user goes, and so does the shared file.
    let id = models(&h)[0].id.clone();
    ai::remove_models(&h.env, &[id], Some(How::Hold), false);
    assert!(!blob("b").exists() && !blob("c").exists() && models(&h).is_empty());
    // And undo brings the whole model back.
    let run = remove::held(&h.env)[0].id.clone();
    remove::restore(&h.env, &run, None).unwrap();
    assert_eq!(models(&h).len(), 1);
}

#[test]
fn an_unreadable_ollama_manifest_protects_every_file() {
    let h = home();
    ollama(&h, "a/1", &[("a", 500_000)]);
    h.write(".ollama/models/manifests/registry.ollama.ai/library/b/1", b"{ broken");
    let orphan = h.file(&format!(".ollama/models/blobs/sha256-{}", "d".repeat(64)), 9000);
    h.age(&orphan, 9);
    let list = models(&h);
    assert_eq!(list.len(), 1, "no leftovers are offered");
    ai::remove_models(&h.env, &[list[0].id.clone()], Some(How::Delete), false);
    assert!(h.path(&format!(".ollama/models/blobs/sha256-{}", "a".repeat(64))).exists());
}

#[test]
fn ollama_leftovers_are_found_once_they_are_old() {
    let h = home();
    ollama(&h, "a/1", &[("a", 9000)]);
    let old = h.file(&format!(".ollama/models/blobs/sha256-{}", "d".repeat(64)), 50_000);
    let part = h.file(&format!(".ollama/models/blobs/sha256-{}-partial-0", "e".repeat(64)), 50_000);
    h.age(&old, 9);
    let left = models(&h).into_iter().find(|m| m.kind == "leftover").unwrap();
    assert!(left.bytes >= 50_000 && left.bytes < 100_000);
    ai::remove_models(&h.env, &[left.id], None, false);
    assert!(!old.exists() && part.exists());
}

#[test]
fn hugging_face_and_lm_studio_models_are_listed() {
    let h = home();
    h.file(&format!(".cache/huggingface/hub/models--org--tiny/blobs/{}", "a".repeat(64)), 200_000);
    h.file(".lmstudio/models/maker/tiny-GGUF/tiny.gguf", 11 << 20);
    h.file(".lmstudio/models/maker/notes/readme.md", 100);
    let list = models(&h);
    let names: Vec<_> = list.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["maker/tiny-GGUF", "org/tiny"]);
    ai::remove_models(&h.env, &["hf:models--org--tiny".into()], Some(How::Delete), false);
    assert_eq!(models(&h).len(), 1);
}

#[test]
fn the_same_model_in_two_tools_is_spotted() {
    let h = home();
    h.file(".lmstudio/models/maker/m/m.gguf", 51 << 20);
    h.file("ComfyUI/models/checkpoints/m.gguf", 51 << 20);
    let mut other = vec![7u8; 51 << 20];
    other[0] = 1;
    h.write("ComfyUI/models/checkpoints/different.gguf", &other);
    let list = models(&h);
    assert_eq!(list.iter().filter(|m| m.twin.is_some()).count(), 2);
}

#[test]
fn models_too_big_for_memory_are_flagged() {
    let h = home();
    ollama(&h, "big/70b", &[("a", 5_000_000)]);
    assert!(ai::models(&h.env, &Progress::default(), 4_000_000)[0].too_big);
    assert!(!ai::models(&h.env, &Progress::default(), 16 << 30)[0].too_big);
}

#[cfg(unix)]
#[test]
fn the_agent_version_in_use_is_kept() {
    let h = home_for(if cfg!(target_os = "macos") { Os::Mac } else { Os::Linux });
    for (v, days) in [("1.0", 30), ("1.1", 20), ("1.2", 10), ("1.3", 1)] {
        let f = h.file(&format!(".local/share/claude/versions/{v}"), 9000);
        h.age(&f, days);
    }
    assert!(h.scan("claude-code-versions").is_none(), "without the launcher we cannot tell");
    fs::create_dir_all(h.path(".local/bin")).unwrap();
    std::os::unix::fs::symlink(h.path(".local/share/claude/versions/1.1"), h.path(".local/bin/claude")).unwrap();
    let names: HashSet<_> = h.scan("claude-code-versions").unwrap().items.iter().map(|i| i.path.file_name().unwrap().to_string_lossy().to_string()).collect();
    assert_eq!(names, HashSet::from(["1.0".into(), "1.2".into()]));
}

#[test]
fn old_agent_sessions_go_but_memory_stays() {
    let h = home();
    let old = h.file(".claude/projects/-code-app/old.jsonl", 9000);
    let new = h.file(".claude/projects/-code-app/new.jsonl", 9000);
    let memory = h.file(".claude/projects/-code-app/memory/MEMORY.md", 9000);
    h.age(&old, 60);
    h.age(&memory, 60);
    let r = h.clean("claude-code-transcripts", None);
    assert!(!old.exists() && new.exists() && memory.exists());
    assert!(r.held > 0 && r.freed == 0, "sessions are held, not deleted");
}

// ---- Finder -------------------------------------------------------------------------------

#[test]
fn copies_are_found_and_one_is_always_kept() {
    let h = home();
    let mut content = vec![1u8; 2 << 20];
    content[99] = 9;
    let a = h.write("Documents/film.mov", &content);
    let b = h.write("Downloads/film (1).mov", &content);
    content[1 << 20] = 5;
    let c = h.write("Documents/other.mov", &content);
    let groups = finder::duplicates(&h.env, None, 1 << 20, &Progress::default()).unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].files.iter().map(|f| &f.path).collect::<Vec<_>>(), [&a, &b], "the original is the one to keep");
    // Asking to remove every copy, or something that is not a copy, removes nothing.
    let ask = |keep: &PathBuf, remove: Vec<PathBuf>| finder::clean_duplicates(&h.env, &[finder::KeepOne { keep: keep.clone(), remove }], None, false);
    ask(&a, vec![a.clone(), b.clone()]);
    ask(&a, vec![c.clone()]);
    ask(&h.path("gone"), vec![b.clone()]);
    assert!(a.exists() && b.exists() && c.exists());
    ask(&a, vec![b.clone()]);
    assert!(a.exists() && !b.exists());
}

#[test]
fn large_copies_that_differ_in_the_middle_are_not_copies() {
    let h = home();
    let mut content = vec![1u8; 8 << 20];
    h.write("Documents/a.bin", &content);
    content[2 << 20] = 2;
    h.write("Documents/b.bin", &content);
    assert!(finder::duplicates(&h.env, None, 1 << 20, &Progress::default()).unwrap().is_empty());
}

#[test]
fn big_files_are_listed_but_app_files_are_not_removable() {
    let h = home();
    let mine = h.file("Movies/a.mov", 2 << 20);
    let theirs = h.file("Library/Containers/x/disk.img", 3 << 20);
    let rows = finder::large(&h.env, None, 1 << 20, &Progress::default()).unwrap();
    assert_eq!(rows.iter().map(|r| r.app_data).collect::<Vec<_>>(), [true, false]);
    let r = finder::clean_files(&h.env, &[mine.clone(), theirs.clone()], None, false);
    assert!(!mine.exists() && theirs.exists() && r.problem_count == 1);
}

#[test]
fn project_folders_need_proof() {
    let h = home();
    h.file("code/app/package.json", 10);
    let real = h.file("code/app/node_modules/x/index.js", 9000);
    let not = h.file("Documents/target/plan.txt", 9000);
    let rows = finder::projects(&h.env, None, &Progress::default()).unwrap();
    assert_eq!(rows.len(), 1);
    let r = finder::clean_projects(&h.env, &[rows[0].path.clone(), h.path("Documents/target")], Some(How::Delete), false);
    assert!(!real.exists() && not.exists() && r.problem_count == 1);
}

#[test]
fn the_map_adds_up() {
    let h = home();
    h.file("a/b/c/d/e/f/deep", 3 << 20);
    h.file("a/top", 2 << 20);
    h.file("small", 10);
    let map = finder::map(&h.env, None, &Progress::default()).unwrap();
    assert!(map.bytes >= 5 << 20);
    assert_eq!(map.files, 3);
    assert_eq!(map.children[0].name, "a");
    assert_eq!(map.bytes, map.children.iter().map(|c| c.bytes).sum::<u64>());
}

// ---- Apps, advice and the API -------------------------------------------------------------

#[test]
fn uninstalling_a_mac_app_takes_only_its_own_files() {
    let h = home_for(Os::Mac);
    let plist = |id: &str| format!(r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>{id}</string></dict></plist>"#);
    h.write("Applications/Foo.app/Contents/Info.plist", plist("com.example.foo").as_bytes());
    h.write("Applications/Mail.app/Contents/Info.plist", plist("com.apple.mail").as_bytes());
    h.write("Applications/Bad.app/Contents/Info.plist", plist("../..").as_bytes());
    let own = h.file("Library/Caches/com.example.foo/x", 9000);
    let near = h.file("Library/Caches/com.example.foobar/x", 9000);
    let list = apps::mac(&h.env, &[h.path("Applications")], &Progress::default());
    assert_eq!(list.len(), 1);
    let r = apps::uninstall_mac(&h.env, &list[0], true, false);
    assert_eq!(r.problem_count, 0, "{:?}", r.problems);
    assert!(!h.path("Applications/Foo.app").exists() && !own.exists() && near.exists());
}

#[test]
fn growth_compares_with_an_earlier_day() {
    let h = home();
    let mut ai = ai::Overview { tools: vec![ai::Tool { name: "Ollama".into(), kind: "models".into(), bytes: 1 << 30, files: 1, path: "x".into() }], models: vec![], memory: 0 };
    assert!(advice::growth(&h.env, &[], &ai).is_empty());
    let file = h.env.data.join("sizes.json");
    let text = fs::read_to_string(&file).unwrap();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v[0]["time"] = (now - 3 * 86400).into();
    fs::write(&file, v.to_string()).unwrap();
    ai.tools[0].bytes = 5 << 30;
    let g = advice::growth(&h.env, &[], &ai);
    assert_eq!((g.len(), g[0].grew), (1, 4 << 30));
    assert_eq!(advice::growth(&h.env, &[], &ai).len(), 1, "a second scan the same day says the same");
}

#[test]
fn the_api_answers() {
    let h = home();
    h.file(&format!("{}/a", h.npm()), 50_000);
    let call = |c: &str, a: serde_json::Value| api::call(&h.env, c, a);
    let start = call("start", serde_json::json!({})).unwrap();
    assert!(start["disks"].as_array().unwrap().iter().any(|d| d["main"] == true), "the main disk is known: {start}");
    let scan = call("scan", serde_json::json!({})).unwrap();
    assert!(scan["found"].as_array().unwrap().iter().any(|f| f["id"] == "npm-cache"));
    let r = call("clean", serde_json::json!({ "picks": [{ "id": "npm-cache" }], "dry_run": true })).unwrap();
    assert!(r["freed"].as_u64().unwrap() > 0);
    for c in ["ai", "large", "duplicates", "projects", "map", "apps", "startup", "history"] {
        call(c, serde_json::json!({})).unwrap_or_else(|e| panic!("{c}: {e}"));
    }
    assert!(call("format_disk", serde_json::Value::Null).is_err());
}

#[test]
fn a_plan_uses_the_gentlest_things_that_reach_the_goal() {
    let found = |id: &str, safety, group: &str, bytes| {
        advice::Candidate { id: id.into(), safety, group: group.into(), kind: (id == "trash").then(|| "trash".into()), bytes, open_app: None }
    };
    let mut all = vec![
        found("safe", Safety::Safe, "apps", 10),
        found("small", Safety::Check, "developer", 5),
        found("medium", Safety::Check, "developer", 30),
        found("mine", Safety::Careful, "personal", 1000),
        found("trash", Safety::Check, "system", 1000),
        found("downloads", Safety::Check, "personal", 1000),
    ];
    let plan = |all: &[advice::Candidate], goal| {
        let p = advice::plan(all, goal);
        (p.ids.join(" "), p.bytes, p.short)
    };
    assert_eq!(plan(&all, 8), ("safe".into(), 10, 0));
    assert_eq!(plan(&all, 40), ("safe medium".into(), 40, 0));
    assert_eq!(plan(&all, 100), ("safe medium small".into(), 45, 55), "never your own files");
    all[0].open_app = Some("X".into());
    assert_eq!(plan(&all, 8).0, "medium");
}

#[test]
fn files_of_removed_apps_are_found_with_care() {
    let h = home_for(Os::Mac);
    for p in ["Caches/com.gone.app/x", "HTTPStorages/com.gone.app/x", "Caches/com.kept.updater/x", "Caches/com.apple.thing/x", "Caches/Homebrew/x", "Caches/com.recent.app/x"] {
        let f = h.file(&format!("Library/{p}"), 9000);
        if !p.contains("recent") {
            h.age(&f, 200);
        }
    }
    let look = |installed: &[String]| apps::orphans_beside(&h.env, installed, &Progress::default());
    assert!(look(&[]).is_empty(), "no list of apps, no guesses");
    let found = look(&["com.kept.app".into()]);
    assert_eq!(found.iter().map(|o| (o.id.as_str(), o.paths.len())).collect::<Vec<_>>(), [("com.gone.app", 2)]);
    let r = apps::remove_orphans(&h.env, found, &["com.gone.app".into(), "com.apple.thing".into()], None, false);
    assert!(r.held > 0 && !h.path("Library/Caches/com.gone.app").exists() && h.path("Library/Caches/com.apple.thing/x").exists());
}

#[test]
fn nothing_on_a_mac_is_counted_twice() {
    let all = rules::load(&home_for(Os::Mac).env).0;
    let rest = all.iter().find(|r| r.id == "mac-app-caches").unwrap();
    for r in all.iter().filter(|r| r.id != rest.id) {
        for name in r.mac.iter().filter_map(|p| p.strip_prefix("~/Library/Caches/")?.split('/').next()) {
            let covered = rest.exclude.iter().any(|x| glob::Pattern::new(x).unwrap().matches(&format!("~/Library/Caches/{name}")));
            assert!(covered, "{}: add {name} to the exclude list of mac-app-caches", r.id);
        }
    }
}

// ---- Package managers and worktrees --------------------------------------------------------

#[test]
fn maven_libraries_built_here_are_kept() {
    let h = home();
    let lib = |path: &str, note: Option<&str>| {
        let jar = h.file(&format!(".m2/repository/{path}/lib.jar"), 9000);
        if let Some(n) = note {
            h.write(&format!(".m2/repository/{path}/_remote.repositories"), n.as_bytes());
        }
        jar
    };
    let far = lib("org/far/1.0", Some("#NOTE\nlib.jar>central=\n"));
    let near = lib("org/near/1.0", Some("lib.jar>=\n"));
    let both = lib("org/both/1.0", Some("lib.jar>central=\nlib.jar>=\n"));
    let unknown = lib("org/unknown/1.0", None);
    let gradle = lib("org/gradle/1.0", Some("lib.jar>central=\n"));
    h.write(".m2/repository/org/gradle/maven-metadata-local.xml", b"<metadata/>");
    h.write(".m2/settings.xml", b"<settings/>");
    let r = h.clean("maven-repository", Some(How::Delete));
    assert!(r.freed > 0 && !far.exists());
    for kept in [near, both, unknown, gradle, h.path(".m2/settings.xml")] {
        assert!(kept.exists(), "{}", kept.display());
    }
}

#[cfg(unix)]
#[test]
fn read_only_go_modules_can_be_removed() {
    use std::os::unix::fs::PermissionsExt;
    let h = home();
    h.file("go/pkg/mod/example.com/lib@v1.0.0/lib.go", 9000);
    fs::set_permissions(h.path("go/pkg/mod/example.com/lib@v1.0.0"), fs::Permissions::from_mode(0o555)).unwrap();
    let r = h.clean("go-modules", Some(How::Delete));
    assert_eq!((r.problem_count, h.path("go/pkg/mod").exists()), (0, false));
}

#[test]
fn build_folders_of_many_languages_need_proof() {
    let h = home();
    let cases = [
        ("elixir", "mix.exs", "deps/x"), ("haskell", "stack.yaml", ".stack-work/x"), ("zig", "build.zig", ".zig-cache/x"), ("php", "composer.json", "vendor/composer/installed.json"),
        ("ruby", "Gemfile", "vendor/bundle/x"), ("fsharp", "app.fsproj", "obj/x"), ("swift", "Package.swift", ".build/x"), ("scala", "build.sbt", "target/x"),
        ("ocaml", "dune-project", "_build/x"), ("godot", "project.godot", ".godot/x"), ("cpp", "CMakeLists.txt", "build/CMakeCache.txt"),
    ];
    for (name, proof, made) in cases {
        h.file(&format!("code/{name}/{made}"), 9000);
        assert!(finder::projects(&h.env, Some(h.path("code").join(name)), &Progress::default()).unwrap().is_empty(), "{name} without {proof}");
        h.write(&format!("code/{name}/{proof}"), b"x");
        assert_eq!(finder::projects(&h.env, Some(h.path("code").join(name)), &Progress::default()).unwrap().len(), 1, "{name}");
    }
}

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=Sam", "-c", "user.email=sam@example.com", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
    assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
}

#[test]
fn only_worktrees_with_nothing_to_lose_can_go() {
    let mut h = home();
    // The real PATH, so that git is found.
    h.env.vars.insert("PATH".into(), std::env::var("PATH").unwrap());
    let app = h.path("code/app");
    h.write("code/app/a.txt", b"one");
    h.write("code/app/.gitignore", b".env\nnode_modules\n.claude/worktrees\n");
    h.write("code/app/package.json", b"{}");
    git(&app, &["init", "-q", "-b", "main"]);
    git(&app, &["add", "."]);
    git(&app, &["commit", "-qm", "first"]);
    let tree = |name: &str| h.path("code/app/.claude/worktrees").join(name);
    for name in ["clean", "changed", "new-file", "commit", "detached", "locked", "today"] {
        git(&app, &["worktree", "add", "-q", "-b", &format!("worktree-{name}"), tree(name).to_str().unwrap()]);
    }
    fs::write(tree("clean").join(".env"), "KEY=1").unwrap();
    fs::create_dir(tree("clean").join("node_modules")).unwrap();
    fs::write(tree("clean").join("node_modules/x.js"), [7u8; 9000]).unwrap();
    fs::write(tree("changed").join("a.txt"), "two!").unwrap();
    fs::write(tree("new-file").join("b.txt"), "mine").unwrap();
    for name in ["commit", "detached"] {
        if name == "detached" {
            git(&tree(name), &["checkout", "-q", "--detach"]);
        }
        fs::write(tree(name).join("c.txt"), "work").unwrap();
        git(&tree(name), &["add", "."]);
        git(&tree(name), &["commit", "-qm", "work"]);
    }
    git(&app, &["worktree", "lock", tree("locked").to_str().unwrap()]);
    // Everything but one was last used long ago.
    fn age_all(dir: &Path) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() {
                age_all(&e.path());
            } else if let Ok(f) = fs::OpenOptions::new().write(true).open(e.path()) {
                f.set_modified(SystemTime::now() - Duration::from_secs(9 * 86400)).unwrap();
            }
        }
    }
    for name in ["clean", "changed", "new-file", "commit", "detached", "locked"] {
        age_all(&tree(name));
        age_all(&app.join(".git/worktrees").join(name));
    }
    let found = worktrees::list(&h.env, None, &Progress::default()).unwrap();
    let why: HashMap<String, Option<String>> = found.iter().map(|w| (w.path.file_name().unwrap().to_string_lossy().to_string(), w.keep.clone())).collect();
    assert_eq!(found.len(), 7, "{why:?}");
    assert_eq!(why["clean"], None);
    for (name, part) in [("changed", "1 change is not committed"), ("new-file", "not committed"), ("commit", "1 commit is not pushed"), ("detached", "1 commit is not pushed"), ("locked", "Locked"), ("today", "last day")] {
        assert!(why[name].as_deref().unwrap().contains(part), "{name}: {why:?}");
    }
    let clean = &found[0];
    assert_eq!((clean.agent, clean.project.as_str(), clean.ignored.clone()), (Some("Claude Code"), "app", vec![".env".to_string()]));

    // Asking for all of them, and for the project itself, removes just the one.
    let mut all: Vec<PathBuf> = found.iter().map(|w| w.path.clone()).collect();
    all.push(app.clone());
    let r = worktrees::clean(&h.env, &all, Some(How::Hold), false);
    assert_eq!((r.items.len(), r.problem_count), (1, 7), "{:?}", r.problems);
    assert!(!tree("clean").exists() && tree("changed").join("a.txt").exists() && app.join(".git").exists());
    assert_eq!(remove::restore(&h.env, &r.id, None).unwrap().restored, 1);
    git(&tree("clean"), &["status"]);

    // Without the project there is nobody to ask, so it stays.
    fs::rename(app.join(".git"), app.join("gone")).unwrap();
    assert_eq!(worktrees::clean(&h.env, &[tree("clean")], None, false).items.len(), 0);
}

#[test]
fn package_managers_are_understood() {
    let line = |u: &[updates::Update]| u.iter().map(|u| format!("{} {}>{} {}", u.name, u.from, u.to, u.command.as_deref().unwrap_or("-"))).collect::<Vec<_>>();
    let brew = r#"{"formulae":[{"name":"wget","installed_versions":["1.24","1.25"],"current_version":"1.26","pinned":false},{"name":"node","installed_versions":["22"],"current_version":"26","pinned":true}],
        "casks":[{"name":"firefox","installed_versions":["140"],"current_version":"141"},{"name":"x; rm -rf ~","installed_versions":"1","current_version":"2"}]}"#;
    assert_eq!(line(&updates::read_brew(brew).unwrap()), ["firefox 140>141 brew upgrade --cask firefox", "x; rm -rf ~ 1>2 -", "wget 1.25>1.26 brew upgrade wget", "node 22>26 -"]);
    assert!(updates::read_brew("Error: broken").is_err());
    assert_eq!(line(&updates::read_choco("Chocolatey v2.4\r\ngit|2.50|2.51|false\r\nsame|1|1|false\r\n").unwrap()), ["git 2.50>2.51 choco upgrade git -y"]);
    let winget = "\r   - \r   \\ \rName            Id              Version Available\r\n--------------------------------------------------\r\nMozilla Firefox Mozilla.Firefox 140.0   141.0\r\nGit             Git.Git         2.50    2.51\r\n2 upgrades available.\r\n";
    assert_eq!(line(&updates::read_winget(winget).unwrap()), ["Mozilla Firefox 140.0>141.0 winget upgrade --id Mozilla.Firefox --exact", "Git 2.50>2.51 winget upgrade --id Git.Git --exact"]);
    assert!(updates::read_winget("No installed package found matching input criteria.").unwrap().is_empty());
    let npm = r#"{"@anthropic-ai/claude-code":{"current":"2.1.0","wanted":"2.1.0","latest":"2.2.0"},"same":{"current":"v1.28.1","latest":"1.28.1"}}"#;
    assert_eq!(line(&updates::read_npm(npm).unwrap()), ["@anthropic-ai/claude-code 2.1.0>2.2.0 npm install -g @anthropic-ai/claude-code@latest"]);
    assert!(updates::read_npm("").unwrap().is_empty());
}

#[test]
fn it_says_when_the_disk_will_be_full() {
    let points = |days: &[u64], per_day: i64| -> Vec<space::Point> {
        days.iter().map(|d| space::Point { time: 2_000_000_000 + d * 86400, free: (100_000_000_000 - per_day * *d as i64) as u64 }).collect()
    };
    let gb = 1_000_000_000;
    assert_eq!(space::days_left(&points(&[0, 2, 4, 6, 10], 5 * gb)), Some(10));
    assert_eq!(space::days_left(&points(&[0, 2, 4, 6, 10], 0)), None, "steady");
    assert_eq!(space::days_left(&points(&[0, 2, 4, 6, 10], -gb)), None, "getting emptier");
    assert_eq!(space::days_left(&points(&[0, 1, 2, 3, 4], 5 * gb)), None, "too early to tell");
    assert_eq!(space::days_left(&points(&[0, 10], 5 * gb)), None, "too few");
    assert_eq!(space::days_left(&[]), None);
}

#[test]
fn space_warnings_are_opt_in_and_rare() {
    let h = home();
    assert!(space::warning(&h.env, 0, None).is_none(), "off until asked for");
    Settings { warn_below_gb: 25, ..Default::default() }.save(&h.env).unwrap();
    assert!(space::warning(&h.env, 30_000_000_000, None).is_none());
    assert!(space::warning(&h.env, 8_000_000_000, None).unwrap().0.contains("8.0 GB"));
    assert!(space::warning(&h.env, 7_000_000_000, None).is_none(), "said already");
}

#[test]
fn loose_git_history_is_found_and_left_alone() {
    let mut h = home();
    h.env.vars.insert("PATH".into(), std::env::var("PATH").unwrap());
    let app = h.path("code/my app");
    // Random enough that git cannot squeeze it.
    let noise: Vec<u8> = (0..300_000u64).map(|i| (i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 29) as u8 ^ ((i * i) >> 7) as u8).collect();
    h.write("code/my app/noise.bin", &noise);
    git(&app, &["init", "-q"]);
    git(&app, &["add", "."]);
    let found = histories::list(&h.env, None, 1000, &Progress::default()).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].loose > 1000 && found[0].command.as_deref().unwrap().ends_with("my app\" gc"));
    assert!(histories::list(&h.env, None, 1 << 30, &Progress::default()).unwrap().is_empty());
}

/// A folder on another disk: the one CI names, or shared memory on Linux.
fn other_disk() -> Option<tempfile::TempDir> {
    let place = std::env::var("BUILDR_CLEAN_OTHER_DISK").ok().or_else(|| cfg!(target_os = "linux").then(|| "/dev/shm".into()))?;
    tempfile::tempdir_in(place).ok()
}

#[test]
fn moving_to_another_disk_keeps_the_file_whole() {
    let Some(disk) = other_disk() else { return };
    let h = home();
    let content: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    let film = h.write("Movies/film.mov", &content);
    h.age(&film, 400);
    let when = film.metadata().unwrap().modified().unwrap();
    fs::write(disk.path().join("film.mov"), "another film").unwrap();
    let kept = h.file("Movies/kept.mov", 1000);
    Settings { exclusions: vec![kept.clone()], ..Default::default() }.save(&h.env).unwrap();
    let app = h.file("Movies/Thing.app/data", 1000);

    let r = moves::move_files(&h.env, &[film.clone(), kept.clone(), app.clone()], disk.path(), &Progress::default()).unwrap();
    assert_eq!((r.files, r.problem_count), (1, 2), "{:?}", r.problems);
    assert!(!film.exists() && kept.exists() && app.exists());
    let moved = disk.path().join("film (2).mov");
    assert_eq!(fs::read(&moved).unwrap(), content);
    let gap = moved.metadata().unwrap().modified().unwrap().duration_since(when).unwrap_or_else(|e| e.duration());
    assert!(gap < Duration::from_secs(3), "the date is kept");
    assert_eq!(fs::read(disk.path().join("film.mov")).unwrap(), b"another film");
    assert_eq!(fs::read_dir(disk.path()).unwrap().count(), 2, "nothing half finished is left");
}

#[test]
fn moving_leaves_the_original_when_it_cannot_finish() {
    let h = home();
    let film = h.file("Movies/film.mov", 2_000_000);
    fs::create_dir_all(h.path("Elsewhere")).unwrap();
    let r = moves::move_files(&h.env, std::slice::from_ref(&film), &h.path("Elsewhere"), &Progress::default()).unwrap();
    assert!(film.exists() && r.freed == 0 && r.problems[0].contains("already on that disk"));
    assert!(moves::move_files(&h.env, std::slice::from_ref(&film), &h.path("Missing"), &Progress::default()).is_err());
    let Some(disk) = other_disk() else { return };
    let stopped = Progress::default();
    stopped.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    moves::move_files(&h.env, std::slice::from_ref(&film), disk.path(), &stopped).unwrap();
    assert!(film.exists() && fs::read_dir(disk.path()).unwrap().count() == 0);
}

#[test]
fn one_thing_can_be_put_back_by_itself() {
    let h = home();
    let (a, b) = (h.file("Documents/a.txt", 5000), h.file("Documents/b.txt", 5000));
    let r = remove::run(&h.env, "Test", vec![target(a.clone(), How::Hold), target(b.clone(), How::Hold)], false);
    assert_eq!(remove::restore(&h.env, &r.id, Some(std::slice::from_ref(&a))).unwrap().restored, 1);
    assert!(a.exists() && !b.exists());
    assert_eq!(remove::held(&h.env)[0].items.len(), 1);
    assert_eq!(remove::restore(&h.env, &r.id, Some(std::slice::from_ref(&b))).unwrap().restored, 1);
    assert!(b.exists() && remove::held(&h.env).is_empty());
}

#[test]
fn project_folders_that_hold_the_only_copy_stay() {
    let mut h = home();
    h.env.vars.insert("PATH".into(), std::env::var("PATH").unwrap());
    // Terragrunt: a pointer to a remote backend is fine, real state is not.
    for unit in ["remote", "local"] {
        h.write(&format!("infra/{unit}/terragrunt.hcl"), b"");
        h.write(&format!("infra/{unit}/.terragrunt-cache/a/b/.terraform/terraform.tfstate"), b"{}");
    }
    h.write("infra/local/.terragrunt-cache/a/b/terraform.tfstate", b"{}");
    // PHP packages saved in git
    h.write("site/composer.json", b"{}");
    h.write("site/vendor/composer/installed.json", b"{}");
    git(&h.path("site"), &["init", "-q"]);
    // Python environments with and without a list of packages
    for p in ["listed", "bare"] {
        h.write(&format!("{p}/.venv/pyvenv.cfg"), b"x");
    }
    h.write("listed/requirements-dev.txt", b"");

    let look = || finder::projects(&h.env, None, &Progress::default()).unwrap();
    let find = |p: &str| look().into_iter().find(|a| a.path == h.path(p)).unwrap();
    assert!(find("infra/remote/.terragrunt-cache").keep.is_none());
    assert!(find("infra/local/.terragrunt-cache").keep.unwrap().contains("Terraform state"));
    assert!(find("site/vendor").keep.is_none(), "not added to git yet");
    git(&h.path("site"), &["add", "."]);
    assert!(find("site/vendor").keep.unwrap().contains("saved in Git"));
    assert!(find("listed/.venv").caution.is_none() && find("bare/.venv").caution.is_some());

    let all: Vec<PathBuf> = ["infra/remote/.terragrunt-cache", "infra/local/.terragrunt-cache", "site/vendor"].map(|p| h.path(p)).to_vec();
    let r = finder::clean_projects(&h.env, &all, Some(How::Delete), false);
    assert_eq!(r.problem_count, 2, "{:?}", r.problems);
    assert!(!all[0].exists() && all[1].exists() && all[2].exists());
}

#[test]
fn docker_says_what_it_can_give_back() {
    let text = r#"{"Active":"2","Reclaimable":"11.63GB (70%)","Size":"16.43GB","TotalCount":"5","Type":"Images"}
{"Active":"1","Reclaimable":"212B (100%)","Size":"212B","TotalCount":"2","Type":"Containers"}
{"Active":"1","Reclaimable":"36kB (50%)","Size":"72kB","TotalCount":"2","Type":"Local Volumes"}
{"Active":"0","Reclaimable":"2.5GB","Size":"2.5GB","TotalCount":"9","Type":"Build Cache"}"#;
    assert_eq!(docker::read(text).unwrap(), docker::Usage { build_cache: 2_500_000_000, unused: 11_630_000_212, volumes: 36_000 });
    assert!(docker::read("Cannot connect to the Docker daemon").is_none());
}

#[test]
fn a_report_is_safe_to_open_and_never_overwrites() {
    let h = home();
    // Windows does not allow these characters in names.
    let name = if cfg!(windows) { "a&b.mov" } else { "<script>a&b.mov" };
    let f = h.file(&format!("Movies/{name}"), 1000);
    fs::OpenOptions::new().write(true).open(&f).unwrap().set_len(1000).unwrap();
    let large = finder::large(&h.env, None, 1, &Progress::default()).unwrap();
    let ai = ai::Overview { tools: vec![], models: vec![], memory: 0 };
    let page = report::html(&h.env, &report::Parts { disks: &[], found: &[], ai: &ai, advice: &[], large: &large });
    assert!(page.contains("a&amp;b.mov") && page.contains("~/Movies") || cfg!(windows));
    assert!(!page.contains("<script") && !page.contains("http:") && !page.contains("https:"));
    let first = report::save(&h.env.home, &page).unwrap();
    let second = report::save(&h.env.home, "again").unwrap();
    assert!(first != second && fs::read_to_string(first).unwrap() == page);
}

#[test]
fn a_regular_clean_also_finishes_old_ones() {
    let h = home();
    let f = h.file("Documents/a.txt", 5000);
    Settings { hold_days: 0, ..Default::default() }.save(&h.env).unwrap();
    remove::run(&h.env, "Test", vec![target(f, How::Hold)], false);
    assert_eq!(remove::held(&h.env).len(), 1);
    api::scheduled_clean(&h.env);
    assert!(remove::held(&h.env).is_empty());
}
