//! AI models and the tools around them.
//!
//! Model stores cannot be cleaned by file name. Ollama and Hugging Face share files between
//! models, so each store is read the way its own tool reads it.

use crate::env::{now, read_json};
use crate::finder::same_content;
use crate::measure::{disk_bytes, link_info, modified, size, walk, Progress};
use crate::remove::{self, How, Report, Target};
use crate::settings::Settings;
use crate::{guard, Env, Os, Result};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MB: u64 = 1 << 20;
const WEIGHTS: [&str; 10] = ["gguf", "safetensors", "ckpt", "pt", "pth", "onnx", "bin", "ggml", "mlpackage", "task"];

#[derive(Clone, Debug, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub tool: String,
    /// "model", "dataset" or "leftover"
    pub kind: String,
    /// What removing just this one gives back.
    pub bytes: u64,
    /// Its full size, including files it shares with other models.
    pub total: u64,
    pub modified: u64,
    pub path: PathBuf,
    pub notes: Vec<String>,
    /// The same weights, kept by another tool.
    pub twin: Option<String>,
    /// More than this computer's memory can comfortably run.
    pub too_big: bool,
    #[serde(skip)]
    remove: Vec<PathBuf>,
    #[serde(skip)]
    weights: Vec<Weight>,
}

#[derive(Clone, Debug)]
struct Weight {
    path: PathBuf,
    len: u64,
    sha256: Option<String>,
}

/// One AI tool and everything it keeps on this computer.
#[derive(Clone, Debug, Serialize)]
pub struct Tool {
    pub name: String,
    pub kind: String,
    pub bytes: u64,
    pub files: u64,
    pub path: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct Overview {
    pub tools: Vec<Tool>,
    pub models: Vec<Model>,
    pub memory: u64,
}

fn model(tool: &str, id: String, name: String, path: PathBuf) -> Model {
    Model {
        id,
        name,
        tool: tool.into(),
        kind: "model".into(),
        bytes: 0,
        total: 0,
        modified: 0,
        path,
        notes: vec![],
        twin: None,
        too_big: false,
        remove: vec![],
        weights: vec![],
    }
}

pub fn overview(env: &Env, progress: &Progress) -> Overview {
    let memory = sysinfo::System::new_with_specifics(sysinfo::RefreshKind::nothing().with_memory(sysinfo::MemoryRefreshKind::everything())).map(|s| s.total_memory()).unwrap_or(0);
    Overview { tools: tools(env, progress), models: models(env, progress, memory), memory }
}

pub fn models(env: &Env, progress: &Progress, memory: u64) -> Vec<Model> {
    let mut all = ollama(env, &HashSet::new());
    all.extend(huggingface(env, progress));
    all.extend(lm_studio(env, progress));
    all.extend(loose(env, progress));
    for m in &mut all {
        let runs_whole = ["Ollama", "LM Studio", "GPT4All", "Jan"].contains(&m.tool.as_str()) && m.kind == "model";
        m.too_big = runs_whole && memory > 0 && m.total > memory / 10 * 8;
    }
    find_twins(&mut all);
    all.sort_by_key(|m| std::cmp::Reverse(m.bytes));
    all
}

/// Removes models by id. The stores are read again first, so an id that no longer matches
/// anything is reported rather than guessed at.
pub fn remove_models(env: &Env, ids: &[String], how: Option<How>, dry_run: bool) -> Report {
    let how = How::choose(&Settings::load(env), how, false);
    let picked: HashSet<String> = ids.iter().cloned().collect();
    // Ollama models removed together also release the files only they share.
    let mut found = ollama(env, &picked);
    let progress = Progress::default();
    found.extend(huggingface(env, &progress));
    found.extend(lm_studio(env, &progress));
    found.extend(loose(env, &progress));
    let mut missing = picked.clone();
    let mut seen = HashSet::new();
    let mut targets = vec![];
    for m in found.into_iter().filter(|m| picked.contains(&m.id)) {
        missing.remove(&m.id);
        for path in m.remove {
            if seen.insert(path.clone()) {
                targets.push(Target { path, label: format!("{} ({})", m.name, m.tool), how, keep_dir: false });
            }
        }
    }
    let mut report = remove::run(env, "AI models", targets, dry_run);
    missing.iter().for_each(|id| report.problem(format!("{id} is no longer there")));
    report
}

// ---- Ollama -------------------------------------------------------------------------------

/// Reads Ollama's manifests. Models listed in `leaving` do not count as users of a shared file.
fn ollama(env: &Env, leaving: &HashSet<String>) -> Vec<Model> {
    let root = env.ollama_models();
    let blobs = root.join("blobs");
    let manifests = root.join("manifests");
    let Ok(listing) = std::fs::read_dir(&blobs) else { return vec![] };

    let files = Mutex::new(vec![]);
    walk(&manifests, &Progress::default(), &|_| true, &|p, m| files.lock().unwrap().push((p.to_path_buf(), modified(m))));

    struct Entry {
        id: String,
        name: String,
        path: PathBuf,
        time: u64,
        digests: Vec<(String, u64, bool)>,
    }
    let mut entries = vec![];
    let mut unreadable = false;
    for (path, time) in files.into_inner().unwrap() {
        if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
            continue; // .DS_Store
        }
        let Some(digests) = read_json(&path).as_ref().and_then(ollama_digests) else {
            unreadable = true;
            continue;
        };
        let parts: Vec<String> = path.strip_prefix(&manifests).unwrap_or(&path).iter().map(|c| c.to_string_lossy().into()).collect();
        let short = parts.join("/").replace("registry.ollama.ai/library/", "").replace("registry.ollama.ai/", "");
        let name = match short.rsplit_once('/') {
            Some((model, tag)) => format!("{model}:{tag}"),
            None => short,
        };
        entries.push(Entry { id: format!("ollama:{}", parts.join("/")), name, path, time, digests });
    }

    let blob = |digest: &str| blobs.join(format!("sha256-{digest}"));
    let bytes = |digest: &str| blob(digest).metadata().map(|m| disk_bytes(&m)).unwrap_or(0);
    let mut users: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
    for e in &entries {
        for (d, _, _) in &e.digests {
            users.entry(d).or_default().insert(&e.id);
        }
    }
    let mut out = vec![];
    for e in &entries {
        let mut m = model("Ollama", e.id.clone(), e.name.clone(), e.path.clone());
        m.modified = e.time;
        m.remove.push(e.path.clone());
        let unique: HashSet<&str> = e.digests.iter().map(|(d, _, _)| d.as_str()).collect();
        for d in unique {
            m.total += bytes(d);
            // If any manifest could not be read we cannot know who else needs a file, so it stays.
            let free = !unreadable && users[d].iter().all(|u| *u == e.id || leaving.contains(*u));
            if free && blob(d).exists() {
                m.bytes += bytes(d);
                m.remove.push(blob(d));
            }
        }
        for (d, len, weights) in &e.digests {
            if *weights {
                m.weights.push(Weight { path: blob(d), len: *len, sha256: Some(d.clone()) });
            }
        }
        if m.total > m.bytes + MB {
            m.notes.push("Shares files with another Ollama model, so removing it alone frees less.".into());
        }
        out.push(m);
    }

    if !unreadable {
        let mut left = model("Ollama", "ollama-leftovers".into(), "Files no Ollama model uses".into(), blobs.clone());
        left.kind = "leftover".into();
        left.notes.push("Pieces of stopped downloads and of models that were removed.".into());
        for entry in listing.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(m) = entry.metadata() else { continue };
            let Some(digest) = name.strip_prefix("sha256-") else { continue };
            // A download that is still running is younger than this.
            if m.is_file() && !users.contains_key(digest) && modified(&m) + 86400 < now() {
                left.bytes += disk_bytes(&m);
                left.modified = left.modified.max(modified(&m));
                left.remove.push(entry.path());
            }
        }
        left.total = left.bytes;
        if left.bytes > 0 {
            out.push(left);
        }
    }
    out
}

/// The files a manifest names: (sha256, length, holds the weights).
fn ollama_digests(v: &serde_json::Value) -> Option<Vec<(String, u64, bool)>> {
    let layers = v.get("layers")?.as_array()?;
    let config = v.get("config").filter(|c| c.get("digest").is_some());
    layers
        .iter()
        .chain(config)
        .map(|l| {
            let digest = l.get("digest")?.as_str()?.strip_prefix("sha256:")?;
            // It becomes part of a path, so it must be exactly a hash.
            (digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit())).then_some(())?;
            let kind = l.get("mediaType").and_then(|m| m.as_str()).unwrap_or("");
            Some((digest.to_string(), l.get("size").and_then(|s| s.as_u64()).unwrap_or(0), kind.ends_with("image.model")))
        })
        .collect()
}

// ---- Hugging Face -------------------------------------------------------------------------

fn huggingface(env: &Env, progress: &Progress) -> Vec<Model> {
    let hub = env.huggingface_hub();
    let dirs: Vec<PathBuf> = std::fs::read_dir(&hub).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir() && !p.is_symlink()).collect();
    dirs.into_par_iter()
        .filter_map(|dir| {
            let folder = dir.file_name()?.to_string_lossy().to_string();
            let (kind, name) = folder.split_once("--")?;
            let kind = match kind {
                "models" => "model",
                "datasets" => "dataset",
                "spaces" => "space",
                _ => return None,
            };
            let mut m = model("Hugging Face", format!("hf:{folder}"), name.replace("--", "/"), dir.clone());
            m.kind = kind.into();
            let s = size(&dir, progress);
            (m.bytes, m.total, m.modified) = (s.bytes, s.bytes, s.newest);
            let mut partial = 0;
            for blob in std::fs::read_dir(dir.join("blobs")).into_iter().flatten().flatten() {
                let name = blob.file_name().to_string_lossy().to_string();
                let Ok(meta) = blob.metadata() else { continue };
                if name.ends_with(".incomplete") {
                    partial += disk_bytes(&meta);
                } else if meta.len() > 50 * MB && name.len() == 64 {
                    m.weights.push(Weight { path: blob.path(), len: meta.len(), sha256: Some(name) });
                }
            }
            if partial > MB {
                m.notes.push("Part of this is a download that never finished.".into());
            }
            m.remove.push(dir);
            (m.bytes > 0).then_some(m)
        })
        .collect()
}

// ---- LM Studio ----------------------------------------------------------------------------

fn lm_studio(env: &Env, progress: &Progress) -> Vec<Model> {
    let mut roots = vec![env.home.join(".lmstudio/models"), env.home.join(".cache/lm-studio/models")];
    let chosen = read_json(&env.home.join(".lmstudio/settings.json")).and_then(|v| Some(PathBuf::from(v.get("downloadsFolder")?.as_str()?)));
    if let Some(dir) = chosen.filter(|d| d.is_absolute() && !roots.contains(d)) {
        roots.push(dir);
    }
    let folders = |p: &Path| -> Vec<PathBuf> { std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir() && !p.is_symlink()).collect() };
    let mut out = vec![];
    for dir in roots.iter().flat_map(|r| folders(r)).flat_map(|publisher| folders(&publisher)) {
        let weights = weight_files(&dir, progress, 10 * MB);
        if weights.is_empty() {
            continue; // Not a model folder. The person can choose any folder, so do not assume.
        }
        let name = format!("{}/{}", dir.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy(), dir.file_name().unwrap_or_default().to_string_lossy());
        let mut m = model("LM Studio", format!("lmstudio:{}", dir.display()), name, dir.clone());
        let s = size(&dir, progress);
        (m.bytes, m.total, m.modified) = (s.bytes, s.bytes, s.newest);
        m.weights = weights;
        m.remove.push(dir);
        out.push(m);
    }
    out
}

// ---- Tools that keep plain model files ----------------------------------------------------

fn loose(env: &Env, progress: &Progress) -> Vec<Model> {
    let (home, data) = (&env.home, env.app_data());
    let gpt4all = match env.os {
        Os::Windows => env.local().join("nomic.ai/GPT4All"),
        Os::Mac => data.join("nomic.ai/GPT4All"),
        Os::Linux => home.join(".local/share/nomic.ai/GPT4All"),
    };
    let places = [
        ("GPT4All", gpt4all),
        ("Jan", data.join("Jan/data")),
        ("ComfyUI", home.join("ComfyUI/models")),
        ("ComfyUI", home.join("Documents/ComfyUI/models")),
        ("Stable Diffusion WebUI", home.join("stable-diffusion-webui/models")),
        ("InvokeAI", home.join("invokeai/models")),
        ("llama.cpp", if env.os == Os::Mac { home.join("Library/Caches/llama.cpp") } else if env.os == Os::Windows { env.local().join("llama.cpp") } else { home.join(".cache/llama.cpp") }),
    ];
    let mut out = vec![];
    for (tool, root) in places {
        for w in weight_files(&root, progress, 20 * MB) {
            let name = w.path.strip_prefix(&root).unwrap_or(&w.path).to_string_lossy().replace('\\', "/");
            let mut m = model(tool, format!("file:{}", w.path.display()), name, w.path.clone());
            let s = size(&w.path, progress);
            (m.bytes, m.total, m.modified) = (s.bytes, s.bytes, s.newest);
            m.remove.push(w.path.clone());
            m.weights.push(w);
            out.push(m);
        }
    }
    out
}

fn weight_files(root: &Path, progress: &Progress, at_least: u64) -> Vec<Weight> {
    let out = Mutex::new(vec![]);
    walk(root, progress, &|_| true, &|p, m| {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if m.len() >= at_least && WEIGHTS.contains(&ext.as_str()) {
            out.lock().unwrap().push(Weight { path: p.into(), len: m.len(), sha256: None });
        }
    });
    out.into_inner().unwrap()
}

/// Marks models whose main file is a copy of one that another tool also keeps.
fn find_twins(all: &mut [Model]) {
    let mut by_len: BTreeMap<u64, Vec<(usize, Weight)>> = BTreeMap::new();
    for (i, m) in all.iter().enumerate() {
        // The biggest file is enough to tell, and keeps this quick.
        if let Some(w) = m.weights.iter().max_by_key(|w| w.len).filter(|w| w.len > 50 * MB) {
            by_len.entry(w.len).or_default().push((i, w.clone()));
        }
    }
    for group in by_len.values().filter(|g| g.len() > 1) {
        for (n, (a, wa)) in group.iter().enumerate() {
            for (b, wb) in &group[n + 1..] {
                let same_file = wa.path.metadata().ok().and_then(|m| link_info(&m)).zip(wb.path.metadata().ok().and_then(|m| link_info(&m))).is_some_and(|(x, y)| x.0 == y.0);
                let same = match (&wa.sha256, &wb.sha256) {
                    (Some(x), Some(y)) => x == y,
                    _ => same_content(&wa.path, &wb.path, true),
                };
                if same && !same_file && all[*a].tool != all[*b].tool {
                    all[*a].twin = Some(format!("{} in {}", all[*b].name, all[*b].tool));
                    all[*b].twin = Some(format!("{} in {}", all[*a].name, all[*a].tool));
                }
            }
        }
    }
}

// ---- Tools --------------------------------------------------------------------------------

fn tools(env: &Env, progress: &Progress) -> Vec<Tool> {
    let (home, data, local) = (&env.home, env.app_data(), env.local());
    let caches = if env.os == Os::Mac { home.join("Library/Caches") } else { home.join(".cache") };
    let h = |s: &str| home.join(s);
    let ollama = env.ollama_models();
    let list: Vec<(&str, &str, Vec<PathBuf>)> = vec![
        ("Claude Code", "agent", vec![env.claude(), h(".local/share/claude")]),
        ("Codex", "agent", vec![env.codex()]),
        ("Gemini CLI", "agent", vec![h(".gemini")]),
        ("GitHub Copilot CLI", "agent", vec![h(".copilot")]),
        ("Cursor Agent", "agent", vec![h(".local/share/cursor-agent")]),
        ("opencode", "agent", vec![h(".local/share/opencode"), h(".cache/opencode")]),
        ("Goose", "agent", vec![h(".local/share/goose"), h(".config/goose")]),
        ("Aider", "agent", vec![h(".aider")]),
        ("Cursor", "editor", vec![data.join("Cursor"), h(".cursor"), caches.join("Cursor")]),
        ("Windsurf", "editor", vec![data.join("Windsurf"), h(".windsurf"), h(".codeium")]),
        ("Antigravity", "editor", vec![h(".gemini/antigravity"), h(".gemini/antigravity-ide"), h(".gemini/antigravity-browser-profile"), data.join("Antigravity")]),
        ("Kiro", "editor", vec![h(".kiro"), data.join("Kiro")]),
        ("Continue", "editor", vec![h(".continue")]),
        ("Claude desktop", "app", vec![data.join("Claude"), local.join("AnthropicClaude")]),
        ("ChatGPT desktop", "app", vec![data.join("com.openai.chat"), data.join("ChatGPT")]),
        ("Ollama", "models", vec![h(".ollama"), ollama.clone()]),
        ("LM Studio", "models", vec![h(".lmstudio"), h(".cache/lm-studio"), data.join("LM Studio")]),
        ("Hugging Face", "models", vec![env.huggingface(), env.huggingface_hub()]),
        ("Docker models", "models", vec![h(".docker/models")]),
        ("GPT4All", "models", vec![data.join("nomic.ai"), if env.os == Os::Windows { local.join("nomic.ai") } else { h(".local/share/nomic.ai") }]),
        ("Jan", "models", vec![data.join("Jan")]),
        ("ComfyUI", "models", vec![h("ComfyUI"), h("Documents/ComfyUI")]),
        ("PyTorch", "models", vec![h(".cache/torch")]),
        ("Whisper", "models", vec![h(".cache/whisper")]),
    ];
    let mut tools: Vec<Tool> = list
        .into_par_iter()
        .filter_map(|(name, kind, paths)| {
            let mut roots: Vec<PathBuf> = vec![];
            for p in paths {
                if p.is_dir() && !roots.iter().any(|r| p.starts_with(r)) {
                    roots.push(p);
                }
            }
            let sizes: Vec<_> = roots.iter().map(|r| size(r, progress)).collect();
            let bytes = sizes.iter().map(|s| s.bytes).sum();
            (bytes > MB).then(|| Tool { name: name.into(), kind: kind.into(), bytes, files: sizes.iter().map(|s| s.files).sum(), path: roots[0].clone() })
        })
        .collect();
    tools.sort_by_key(|t| std::cmp::Reverse(t.bytes));
    tools
}

/// Folders inside one tool, largest first, so people can see what it is made of.
pub fn inside(env: &Env, path: &Path) -> Result<Vec<Tool>> {
    if !guard::is_app_data(env, path) && !path.starts_with(&env.home) {
        return Err("That folder is not part of your AI tools".into());
    }
    let mut out: Vec<Tool> = std::fs::read_dir(path)
        .map_err(|e| guard::plain(&e))?
        .flatten()
        .filter(|e| !e.path().is_symlink())
        .map(|e| {
            let s = size(&e.path(), &Progress::default());
            Tool { name: e.file_name().to_string_lossy().into(), kind: "part".into(), bytes: s.bytes, files: s.files, path: e.path() }
        })
        .collect();
    out.sort_by_key(|t| std::cmp::Reverse(t.bytes));
    out.truncate(12);
    Ok(out)
}
