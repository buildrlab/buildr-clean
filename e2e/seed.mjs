// Fills a throwaway home folder with believable clutter, for tests and screenshots.
// Usage: node e2e/seed.mjs <empty folder> [size multiplier]
import { execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

export function seed(home, scale = 1) {
  if (existsSync(home) && readdirSync(home).length) throw new Error(`${home} is not empty, so it will not be used`);
  const file = (path, mb, days = 0, text) => {
    const full = join(home, path);
    mkdirSync(dirname(full), { recursive: true });
    if (text !== undefined) writeFileSync(full, text);
    // Reserves real disk blocks without writing them.
    else if (mb * scale >= 1) execFileSync("fallocate", ["-l", `${Math.round(mb * scale * 1e6)}`, full]);
    else writeFileSync(full, Buffer.alloc(Math.max(4096, Math.round(mb * scale * 1e6))));
    const t = Date.now() / 1000 - days * 86400;
    utimesSync(full, t, t);
  };
  // Everyday caches
  file(".cache/google-chrome/Default/Cache/data", 42);
  file(".config/google-chrome/Default/History", 1.2);
  file(".config/Slack/Cache/data", 31);
  file(".config/discord/Code Cache/js", 12);
  file(".cache/thumbnails/large/a.png", 6);
  file(".local/share/Trash/files/old-holiday.zip", 24);
  file("Downloads/printer-driver.deb", 14, 90);
  file("Downloads/film.mkv.crdownload", 18, 20);
  // Developer
  file(".npm/_cacache/content", 38);
  file(".cargo/registry/cache/crates", 22);
  file(".cache/ms-playwright/chromium/chrome", 30);
  for (const [name, mb, days] of [["shop", 46, 200], ["website", 28, 3]]) {
    file(`code/${name}/package.json`, 0, days, "{}");
    file(`code/${name}/node_modules/lib/index.js`, mb, days);
  }
  file(".m2/repository/org/spring/lib/1.0/lib.jar", 34);
  file(".m2/repository/org/spring/lib/1.0/_remote.repositories", 0, 0, "lib.jar>central=\n");
  // A project with worktrees that agents left behind
  const shop = join(home, "code/shop");
  const git = (...args) => execFileSync("git", ["-C", shop, "-c", "user.name=Sam", "-c", "user.email=sam@example.com", "-c", "commit.gpgsign=false", ...args], { stdio: "pipe" });
  file("code/shop/.gitignore", 0, 0, "node_modules\n.env\n.claude/worktrees\n");
  git("init", "-q", "-b", "main");
  git("add", ".");
  git("commit", "-qm", "First version");
  const ageAll = (dir, t) => readdirSync(dir, { withFileTypes: true }).forEach((e) => (e.isDirectory() ? ageAll(join(dir, e.name), t) : utimesSync(join(dir, e.name), t, t)));
  for (const [name, mb, days] of [["fix-cart", 29, 24], ["new-checkout", 31, 12]]) {
    const path = `code/shop/.claude/worktrees/${name}`;
    git("worktree", "add", "-q", "-b", `worktree-${name}`, join(home, path));
    file(`${path}/node_modules/lib/index.js`, mb);
    if (name === "fix-cart") file(`${path}/.env`, 0, 0, "KEY=example");
    else file(`${path}/package.json`, 0, 0, '{ "name": "shop" }');
    for (const dir of [path, `code/shop/.git/worktrees/${name}`]) ageAll(join(home, dir), Date.now() / 1000 - days * 86400);
  }
  // Something large that was staged and then dropped, which git keeps as a loose piece
  writeFileSync(join(home, "code/website/video.bin"), randomBytes(52e6));
  const site = ["-C", join(home, "code/website")];
  execFileSync("git", [...site, "init", "-q"]);
  execFileSync("git", [...site, "-c", "core.looseCompression=0", "add", "video.bin"]);
  execFileSync("git", [...site, "rm", "-q", "--cached", "video.bin"]);
  rmSync(join(home, "code/website/video.bin"));
  // AI tools
  const ollama = (name, tag, char, mb, days) => {
    const digest = char.repeat(64);
    if (!existsSync(join(home, `.ollama/models/blobs/sha256-${digest}`))) file(`.ollama/models/blobs/sha256-${digest}`, mb, days);
    const size = Math.round(mb * scale * 1e6);
    file(`.ollama/models/manifests/registry.ollama.ai/library/${name}/${tag}`, 0, days, JSON.stringify({ layers: [{ mediaType: "application/vnd.ollama.image.model", digest: `sha256:${digest}`, size }] }));
  };
  ollama("llama3.3", "70b", "a", 560, 210);
  ollama("qwen3", "8b", "b", 52, 12);
  file(`.ollama/models/blobs/sha256-${"c".repeat(64)}-partial`, 33, 40);
  file(".lmstudio/models/lmstudio-community/gemma-3-12b-GGUF/gemma-3-12b-Q4_K_M.gguf", 74, 60);
  file(".config/Jan/data/llamacpp/models/gemma-3-12b-Q4_K_M/model.gguf", 74, 45);
  file(`.cache/huggingface/hub/models--openai--whisper-large-v3/blobs/${"d".repeat(64)}`, 31, 100);
  file(".claude/projects/-code-shop/3f0c.jsonl", 9, 70);
  file(".claude/projects/-code-shop/memory/MEMORY.md", 0, 70, "Keep me");
  file(".claude/debug/log.txt", 4, 20);
  for (const [v, days] of [["2.1.1", 60], ["2.1.2", 30], ["2.1.3", 1]]) file(`.local/share/claude/versions/${v}`, 21, days);
  mkdirSync(join(home, ".local/bin"), { recursive: true });
  symlinkSync(join(home, ".local/share/claude/versions/2.1.3"), join(home, ".local/bin/claude"));
  file(".codex/sessions/2026/08/02/rollout.jsonl", 8, 140);
  file(".config/Cursor/CachedData/x", 26);
  // Your own things
  file("Movies/wedding-final.mov", 240, 400);
  file("Documents/scans.zip", 23, 30);
  file("Downloads/scans (1).zip", 23, 20);
  file("Pictures/2024/beach.png", 9, 500);
}

if (process.argv[1]?.endsWith("seed.mjs")) seed(process.argv[2], Number(process.argv[3] ?? 1));
