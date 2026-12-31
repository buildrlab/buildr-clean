//! Tools for finding your own space hogs: big files, copies, old project folders and the disk map.

use crate::guard;
use crate::measure::{disk_bytes, in_cloud, link_info, modified, size, walk, Progress};
use crate::remove::{self, How, Report, Target};
use crate::settings::Settings;
use crate::{programs, Env, Os, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

#[derive(Clone, Debug, Serialize)]
pub struct FileRow {
    pub path: PathBuf,
    pub bytes: u64,
    pub modified: u64,
    pub kind: &'static str,
    /// Belongs to an app: shown, but not removable from here.
    pub app_data: bool,
    pub synced: bool,
}

fn kind(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "mp4" | "mov" | "mkv" | "avi" | "m4v" | "webm" | "wmv" => "Video",
        "jpg" | "jpeg" | "png" | "heic" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "tif" | "tiff" | "psd" | "gif" | "webp" => "Picture",
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "aiff" | "ogg" => "Sound",
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" => "Archive",
        "dmg" | "pkg" | "msi" | "exe" | "iso" | "ipsw" | "xip" | "deb" | "rpm" | "appimage" => "Installer or disc image",
        "gguf" | "safetensors" | "ckpt" | "pt" | "pth" | "onnx" | "ggml" => "AI model",
        "vmdk" | "vdi" | "vhd" | "vhdx" | "qcow2" | "utm" | "raw_disk" => "Virtual machine",
        "pdf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx" | "csv" | "key" | "pages" | "numbers" => "Document",
        "db" | "sqlite" | "sqlite3" | "vscdb" | "sql" | "bak" | "dump" => "Database or backup",
        _ => "Other",
    }
}

/// Folders nobody should pick files out of by hand.
pub(crate) fn sealed(env: &Env, path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    path.starts_with(&env.data)
        || name == ".buildr-clean-held"
        || name == ".git"
        || [".photoslibrary", ".musiclibrary", ".tvlibrary", ".app", ".fcpbundle", ".backupdb"].iter().any(|e| name.ends_with(e))
}

pub(crate) fn root_or_home(env: &Env, root: Option<PathBuf>) -> Result<PathBuf> {
    let root = root.unwrap_or_else(|| env.home.clone());
    if root.is_absolute() && root.is_dir() {
        Ok(root)
    } else {
        Err(format!("{} is not a folder", root.display()))
    }
}

pub fn large(env: &Env, root: Option<PathBuf>, at_least: u64, progress: &Progress) -> Result<Vec<FileRow>> {
    let settings = Settings::load(env);
    let rows = Mutex::new(vec![]);
    walk(&root_or_home(env, root)?, progress, &|d| !sealed(env, d) && !settings.exclusions.iter().any(|e| d.starts_with(e)), &|path, m| {
        let bytes = disk_bytes(m);
        if bytes >= at_least {
            let row = FileRow { path: path.into(), bytes, modified: modified(m), kind: kind(path), app_data: guard::is_app_data(env, path), synced: guard::is_synced(path) };
            rows.lock().unwrap().push(row);
        }
    });
    let mut rows = rows.into_inner().unwrap();
    rows.sort_by_key(|r| std::cmp::Reverse(r.bytes));
    rows.truncate(1000);
    Ok(rows)
}

/// Removes files a person picked by hand from a list or the map.
pub fn clean_files(env: &Env, paths: &[PathBuf], how: Option<How>, dry_run: bool) -> Report {
    let how = How::choose(&Settings::load(env), how, false);
    let (own, apps): (Vec<_>, Vec<_>) = paths.iter().partition(|p| !guard::is_app_data(env, p));
    let targets = own.into_iter().map(|p| target(p, how)).collect();
    let mut report = remove::run(env, "Files you picked", targets, dry_run);
    apps.iter().for_each(|p| report.problem(format!("{} belongs to an app. Remove it from inside that app", p.display())));
    report
}

fn target(path: &Path, how: How) -> Target {
    Target { path: path.into(), label: path.file_name().unwrap_or_default().to_string_lossy().into(), how, keep_dir: false }
}

// ---- Duplicates ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct Copies {
    pub bytes: u64,
    pub files: Vec<FileRow>,
}

/// Files with exactly the same content. The first of each group is the suggested one to keep.
pub fn duplicates(env: &Env, root: Option<PathBuf>, at_least: u64, progress: &Progress) -> Result<Vec<Copies>> {
    let settings = Settings::load(env);
    let by_len: Mutex<HashMap<u64, Vec<FileRow>>> = Mutex::default();
    let links: Mutex<HashSet<(u64, u64)>> = Mutex::default();
    // Code projects hold copies on purpose, so they are left out.
    let enter = |d: &Path| !sealed(env, d) && !guard::is_app_data(env, d) && !d.join(".git").exists() && !settings.exclusions.iter().any(|e| d.starts_with(e));
    walk(&root_or_home(env, root)?, progress, &enter, &|path, m| {
        // Reading a cloud placeholder would download it.
        if m.len() < at_least.max(1) || in_cloud(m) || guard::is_app_data(env, path) {
            return;
        }
        // Two names for one file are not two copies.
        if link_info(m).is_some_and(|(id, names)| names > 1 && !links.lock().unwrap().insert(id)) {
            return;
        }
        let row = FileRow { path: path.into(), bytes: disk_bytes(m), modified: modified(m), kind: kind(path), app_data: false, synced: guard::is_synced(path) };
        by_len.lock().unwrap().entry(m.len()).or_default().push(row);
    });
    let groups: Vec<_> = by_len.into_inner().unwrap().into_iter().filter(|(_, g)| g.len() > 1).collect();
    let mut out: Vec<Copies> = groups
        .into_par_iter()
        .flat_map_iter(|(len, rows)| {
            // A cheap look at a few places first, then the whole file for those that still match.
            split(rows, |r| digest(&r.path, len > 4 << 20, progress))
                .into_iter()
                .flat_map(|g| if len > 4 << 20 { split(g, |r| digest(&r.path, false, progress)) } else { vec![g] })
                .collect::<Vec<_>>()
        })
        .map(|mut files| {
            files.sort_by_key(|f| (is_copy_name(&f.path), in_downloads(&f.path), f.modified, f.path.clone()));
            Copies { bytes: files[1..].iter().map(|f| f.bytes).sum(), files }
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.bytes));
    out.truncate(500);
    Ok(out)
}

fn split(rows: Vec<FileRow>, key: impl Fn(&FileRow) -> Option<blake3::Hash>) -> Vec<Vec<FileRow>> {
    let mut groups: BTreeMap<[u8; 32], Vec<FileRow>> = BTreeMap::new();
    for r in rows {
        if let Some(k) = key(&r) {
            groups.entry(*k.as_bytes()).or_default().push(r);
        }
    }
    groups.into_values().filter(|g| g.len() > 1).collect()
}

fn is_copy_name(p: &Path) -> bool {
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    stem.contains(" copy") || stem.contains(" - copy") || stem.starts_with("copy of") || (stem.ends_with(')') && stem.contains(" ("))
}

fn in_downloads(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str() == "Downloads" || c.as_os_str() == "Desktop")
}

/// Hashes a file: all of it, or with `sample` three pieces of 1 MB.
pub(crate) fn digest(path: &Path, sample: bool, progress: &Progress) -> Option<blake3::Hash> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    if sample && len > 3 << 20 {
        for at in [0, len / 2, len - (1 << 20)] {
            file.seek(SeekFrom::Start(at)).ok()?;
            file.read_exact(&mut buf).ok()?;
            hasher.update(&buf);
        }
        return Some(hasher.finalize());
    }
    loop {
        if progress.stopped() {
            return None;
        }
        match file.read(&mut buf).ok()? {
            0 => return Some(hasher.finalize()),
            n => hasher.update(&buf[..n]),
        };
    }
}

pub fn same_content(a: &Path, b: &Path, sample: bool) -> bool {
    let len = |p: &Path| p.metadata().map(|m| m.len()).ok();
    let p = Progress::default();
    len(a).is_some() && len(a) == len(b) && digest(a, sample, &p).is_some_and(|x| Some(x) == digest(b, sample, &p))
}

#[derive(Debug, Deserialize)]
pub struct KeepOne {
    pub keep: PathBuf,
    pub remove: Vec<PathBuf>,
}

/// Removes copies. The kept file must still be there, and each copy is compared with it once more.
pub fn clean_duplicates(env: &Env, groups: &[KeepOne], how: Option<How>, dry_run: bool) -> Report {
    let how = How::choose(&Settings::load(env), how, false);
    let mut targets = vec![];
    let mut problems = vec![];
    let removing: HashSet<&PathBuf> = groups.iter().flat_map(|g| &g.remove).collect();
    for g in groups {
        let keep = g.keep.canonicalize();
        if removing.contains(&g.keep) || g.keep.is_symlink() || keep.is_err() {
            problems.push(format!("{} could not be kept, so its copies were left alone", g.keep.display()));
            continue;
        }
        for copy in &g.remove {
            let same_place = copy.canonicalize().ok() == keep.as_ref().ok().cloned();
            if same_place || guard::is_app_data(env, copy) || !same_content(&g.keep, copy, false) {
                problems.push(format!("{} is not an exact copy any more, so it was left alone", copy.display()));
            } else {
                targets.push(target(copy, how));
            }
        }
    }
    let mut report = remove::run(env, "Duplicate files", targets, dry_run);
    problems.into_iter().for_each(|p| report.problem(p));
    report
}

// ---- Developer projects -------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct Artifact {
    pub path: PathBuf,
    pub project: PathBuf,
    pub kind: &'static str,
    pub rebuild: &'static str,
    pub bytes: u64,
    pub files: u64,
    /// When the project's own files last changed.
    pub touched: u64,
    /// Why it must stay, when a build could not make all of it again.
    pub keep: Option<String>,
    /// Something to know first. Never ticked together with the rest.
    pub caution: Option<String>,
}

/// Says what kind of rebuildable folder this is. A name alone is never enough: there has to be a
/// file next to it, or inside it, that proves what made it.
pub fn artifact_kind(path: &Path) -> Option<(&'static str, &'static str)> {
    let name = path.file_name()?.to_str()?;
    let beside = |names: &[&str]| names.iter().any(|f| path.with_file_name(f).exists());
    let has = |f: &str| path.join(f).exists();
    let beside_ext = |all: &[&str]| {
        std::fs::read_dir(path.parent().unwrap_or(path)).into_iter().flatten().flatten().any(|e| e.path().extension().is_some_and(|x| all.iter().any(|a| x == *a)))
    };
    let gradle = || beside(&["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"]);
    let cmake = || has("CMakeCache.txt") && beside(&["CMakeLists.txt"]);
    Some(match name {
        // JavaScript and the web
        "node_modules" if beside(&["package.json"]) => ("JavaScript packages", "npm install"),
        ".next" if beside(&["package.json"]) => ("Next.js build", "npm run build"),
        ".nuxt" | ".output" | ".svelte-kit" | ".turbo" | ".parcel-cache" | ".angular" | ".astro" | ".docusaurus" | ".expo" | ".vite" | ".wxt" if beside(&["package.json"]) => {
            ("Web build cache", "npm run build")
        }
        ".nx" if beside(&["nx.json"]) => ("Nx cache", "nx build"),
        "bower_components" if beside(&["bower.json"]) => ("Bower packages", "bower install"),
        "elm-stuff" if beside(&["elm.json"]) => ("Elm build", "elm make"),
        // Python
        ".venv" | "venv" | "env" | ".env" if has("pyvenv.cfg") => ("Python environment", "python -m venv, then reinstall packages"),
        ".tox" | ".nox" if beside(&["pyproject.toml", "setup.py", "tox.ini", "noxfile.py"]) => ("Python test environments", "tox"),
        ".mypy_cache" | ".ruff_cache" | ".pytest_cache" if has("CACHEDIR.TAG") => ("Python check results", "run the check again"),
        ".pixi" if beside(&["pixi.toml", "pyproject.toml"]) => ("Pixi environment", "pixi install"),
        "__pypackages__" if beside(&["pyproject.toml"]) => ("Python packages", "pdm install"),
        // Rust, C, C++, Zig, D
        "target" if beside(&["Cargo.toml"]) => ("Rust build", "cargo build"),
        "build" | "out" if cmake() => ("CMake build", "cmake -B build"),
        n if (n.starts_with("cmake-build-") || n.starts_with("build-")) && cmake() => ("CMake build", "cmake -B build"),
        ".zig-cache" | "zig-cache" | "zig-out" if beside(&["build.zig"]) => ("Zig build", "zig build"),
        ".dub" if beside(&["dub.json", "dub.sdl"]) => ("D build", "dub build"),
        // Java, Kotlin, Scala, Clojure
        "target" if beside(&["pom.xml"]) => ("Maven build", "mvn package"),
        "target" if beside(&["build.sbt"]) => ("Scala build", "sbt compile"),
        "target" if beside(&["project.clj"]) => ("Clojure build", "lein compile"),
        ".bloop" | ".metals" if beside(&["build.sbt", "build.sc", "build.mill"]) => ("Scala editor files", "opens again with your editor"),
        ".cpcache" if beside(&["deps.edn"]) => ("Clojure cache", "clj"),
        "build" | ".gradle" | ".kotlin" if gradle() => ("Gradle build", "gradle build"),
        // Apple
        "Pods" if beside(&["Podfile"]) => ("CocoaPods libraries", "pod install"),
        ".build" if beside(&["Package.swift"]) => ("Swift build", "swift build"),
        "Carthage" if beside(&["Cartfile"]) => ("Carthage libraries", "carthage bootstrap"),
        "DerivedData" if beside_ext(&["xcodeproj", "xcworkspace"]) => ("Xcode build", "build in Xcode"),
        // .NET, Dart, PHP, Ruby
        "bin" | "obj" if beside_ext(&["csproj", "fsproj", "vbproj"]) => (".NET build", "dotnet build"),
        ".dart_tool" | "build" if beside(&["pubspec.yaml"]) => ("Flutter build", "flutter build"),
        "vendor" if has("composer/installed.json") && beside(&["composer.json"]) => ("PHP packages", "composer install"),
        "bundle" if path.parent().is_some_and(|p| p.ends_with("vendor") && p.with_file_name("Gemfile").exists()) => ("Ruby gems", "bundle install"),
        // Elixir, Erlang, Haskell, OCaml, Gleam, PureScript, Crystal, R
        "_build" | "deps" if beside(&["mix.exs"]) => ("Elixir build", "mix deps.get, then mix compile"),
        "_build" if beside(&["rebar.config"]) => ("Erlang build", "rebar3 compile"),
        "_build" if beside(&["dune-project"]) => ("OCaml build", "dune build"),
        "_opam" if has(".opam-switch") => ("OCaml packages", "opam install ."),
        ".stack-work" if beside(&["stack.yaml", "package.yaml"]) || beside_ext(&["cabal"]) => ("Haskell build", "stack build"),
        "dist-newstyle" if beside(&["cabal.project"]) || beside_ext(&["cabal"]) => ("Haskell build", "cabal build"),
        "build" if beside(&["gleam.toml"]) => ("Gleam build", "gleam build"),
        ".spago" | "output" if beside(&["spago.yaml", "spago.dhall"]) => ("PureScript build", "spago build"),
        "lib" if beside(&["shard.yml"]) && has(".shards.info") => ("Crystal packages", "shards install"),
        // Games
        "Library" | "Temp" if beside(&["ProjectSettings"]) && beside(&["Assets"]) => ("Unity cache", "open the project in Unity"),
        ".godot" if beside(&["project.godot"]) => ("Godot cache", "open the project in Godot"),
        "Intermediate" | "DerivedDataCache" if beside_ext(&["uproject"]) => ("Unreal build", "open the project in Unreal"),
        // Cloud and blockchain
        ".terraform" if beside_ext(&["tf"]) => ("Terraform providers", "terraform init"),
        ".terragrunt-cache" if beside(&["terragrunt.hcl", "terragrunt.hcl.json", "terragrunt.stack.hcl", "root.hcl"]) => ("Terragrunt downloads", "terragrunt init"),
        ".aws-sam" if beside(&["template.yaml", "template.yml"]) => ("AWS SAM build", "sam build"),
        "cdk.out" if beside(&["cdk.json"]) => ("AWS CDK output", "cdk synth"),
        ".serverless" if beside(&["serverless.yml", "serverless.ts", "serverless.json"]) => ("Serverless package", "serverless package"),
        "artifacts" | "cache" if beside(&["hardhat.config.js", "hardhat.config.ts"]) => ("Hardhat build", "npx hardhat compile"),
        "out" | "cache" if beside(&["foundry.toml"]) => ("Foundry build", "forge build"),
        _ => return None,
    })
}

/// Why a build could not make this folder again, whatever its name says.
fn reason_to_keep(path: &Path, git: Option<&Path>, progress: &Progress) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    // Without a remote backend, Terragrunt's working copies hold the only record of what was deployed.
    if name == ".terragrunt-cache" {
        let state = AtomicBool::new(false);
        // The one inside .terraform only says where the real state is.
        walk(path, progress, &|d| !d.ends_with(".terraform"), &|p, _| {
            let n = p.file_name().unwrap_or_default().to_string_lossy();
            if n.ends_with(".tfstate") || n.ends_with(".tfstate.backup") {
                state.store(true, Relaxed);
            }
        });
        if state.into_inner() || progress.stopped() {
            return Some("It holds Terraform state, which may be the only record of what you deployed".into());
        }
    }
    let tracked = programs::ask_git(git?, path.parent()?, &["--literal-pathspecs", "ls-files", "--", name], progress).ok()?;
    (!tracked.trim().is_empty()).then(|| "Files in it are saved in Git as part of the project".into())
}

fn caution(path: &Path) -> Option<String> {
    let lists = ["pyproject.toml", "setup.py", "setup.cfg", "Pipfile", "environment.yml", "environment.yaml", "uv.lock", "poetry.lock"];
    let listed = || {
        let names = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect::<Vec<_>>();
        let project = path.parent().unwrap_or(path);
        names(project).iter().any(|n| lists.contains(&n.as_str()) || (n.contains("requirements") && (n.ends_with(".txt") || project.join(n).is_dir())))
    };
    (path.join("pyvenv.cfg").exists() && !listed()).then(|| "There is no list of its packages beside it, so you would have to remember them".into())
}

pub fn projects(env: &Env, root: Option<PathBuf>, progress: &Progress) -> Result<Vec<Artifact>> {
    let settings = Settings::load(env);
    let found = Mutex::new(vec![]);
    walk(
        &root_or_home(env, root)?,
        progress,
        &|dir| {
            if let Some((kind, rebuild)) = artifact_kind(dir) {
                if !settings.excludes(dir) {
                    found.lock().unwrap().push((dir.to_path_buf(), kind, rebuild));
                }
                return false;
            }
            let hidden = dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            let system = dir.parent() == Some(&env.home) && dir.file_name().is_some_and(|n| n == "Library" || n == "AppData" || n == "go");
            !hidden && !system && !sealed(env, dir)
        },
        &|_, _| {},
    );
    let git = programs::git(env);
    let mut out: Vec<Artifact> = found
        .into_inner()
        .unwrap()
        .into_par_iter()
        .map(|(path, kind, rebuild)| {
            let project = path.parent().unwrap_or(&path).to_path_buf();
            let touched = std::fs::read_dir(&project).into_iter().flatten().flatten().filter(|e| e.path() != path).filter_map(|e| e.metadata().ok()).map(|m| modified(&m)).max().unwrap_or(0);
            let s = size(&path, progress);
            let (keep, caution) = (reason_to_keep(&path, git.as_deref(), progress), caution(&path));
            Artifact { path, project, kind, rebuild, bytes: s.bytes, files: s.files, touched, keep, caution }
        })
        .filter(|a| a.files > 0)
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    Ok(out)
}

pub fn clean_projects(env: &Env, paths: &[PathBuf], how: Option<How>, dry_run: bool) -> Report {
    let how = How::choose(&Settings::load(env), how, false);
    let (good, bad): (Vec<_>, Vec<_>) = paths.iter().partition(|p| p.is_dir() && artifact_kind(p).is_some());
    let git = programs::git(env);
    let checked: Vec<_> = good.into_par_iter().map(|p| (p, reason_to_keep(p, git.as_deref(), &Progress::default()))).collect();
    let (kept, good): (Vec<_>, Vec<_>) = checked.into_iter().partition(|(_, why)| why.is_some());
    let targets = good
        .into_iter()
        .map(|(p, _)| {
            let project = p.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy();
            Target { path: p.clone(), label: format!("{} in {project}", p.file_name().unwrap_or_default().to_string_lossy()), how, keep_dir: false }
        })
        .collect();
    let mut report = remove::run(env, "Project folders", targets, dry_run);
    kept.iter().for_each(|(p, why)| report.problem(format!("{} was left alone. {}", p.display(), why.as_deref().unwrap_or_default())));
    bad.iter().for_each(|p| report.problem(format!("{} is not a folder a build can make again", p.display())));
    report
}

// ---- Disk map -----------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct Node {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
    pub dir: bool,
    pub children: Vec<Node>,
}

const MAP_DEPTH: usize = 4;
const MAP_WIDTH: usize = 40;

/// A tree of what is inside a folder, a few levels deep and with small things added together.
pub fn map(env: &Env, root: Option<PathBuf>, progress: &Progress) -> Result<Node> {
    let root = root_or_home(env, root)?;
    let m = root.metadata().map_err(|e| guard::plain(&e))?;
    let seen = Mutex::default();
    Ok(node(env, &root, &m, MAP_DEPTH, &seen, progress))
}

fn node(env: &Env, path: &Path, m: &std::fs::Metadata, depth: usize, seen: &Mutex<HashSet<(u64, u64)>>, progress: &Progress) -> Node {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string());
    let mut out = Node { name, path: path.into(), bytes: 0, files: 0, dir: true, children: vec![] };
    // The same storage appears again here on a Mac.
    if progress.stopped() || (env.os == Os::Mac && path == Path::new("/System/Volumes")) {
        return out;
    }
    let mut dirs = vec![];
    let (mut small, mut small_files) = (0, 0);
    for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            if same_disk(m, &meta) {
                dirs.push((e.path(), meta));
            }
        } else if meta.is_file() {
            if link_info(&meta).is_some_and(|(id, names)| names > 1 && !seen.lock().unwrap().insert(id)) {
                continue;
            }
            let bytes = disk_bytes(&meta);
            progress.files.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            progress.bytes.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
            if depth > 0 && bytes > 1 << 20 {
                out.children.push(Node { name: e.file_name().to_string_lossy().into(), path: e.path(), bytes, files: 1, dir: false, children: vec![] });
            } else {
                small += bytes;
                small_files += 1;
            }
        }
    }
    let inner: Vec<Node> = dirs.par_iter().map(|(p, meta)| node(env, p, meta, depth.saturating_sub(1), seen, progress)).collect();
    if depth > 0 {
        out.children.extend(inner.into_iter().filter(|n| n.files > 0));
        out.children.sort_by_key(|n| std::cmp::Reverse(n.bytes));
        for n in out.children.split_off(out.children.len().min(MAP_WIDTH)) {
            small += n.bytes;
            small_files += n.files;
        }
    } else {
        small += inner.iter().map(|n| n.bytes).sum::<u64>();
        small_files += inner.iter().map(|n| n.files).sum::<u64>();
    }
    out.bytes = small + out.children.iter().map(|n| n.bytes).sum::<u64>();
    out.files = small_files + out.children.iter().map(|n| n.files).sum::<u64>();
    if depth > 0 && small_files > 0 {
        out.children.push(Node { name: format!("{small_files} smaller files"), path: PathBuf::new(), bytes: small, files: small_files, dir: false, children: vec![] });
    }
    out
}

#[cfg(unix)]
fn same_disk(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev()
}

#[cfg(windows)]
fn same_disk(_: &std::fs::Metadata, _: &std::fs::Metadata) -> bool {
    true
}
