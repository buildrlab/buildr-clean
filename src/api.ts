import { invoke, isTauri } from "@tauri-apps/api/core";

export type Safety = "safe" | "check" | "careful";
export type How = "delete" | "hold";
export type Every = "never" | "week" | "month";

export interface Item { path: string; bytes: number; files: number; newest: number }
export interface Found {
  id: string; name: string; group: string; safety: Safety; easy: boolean; what: string; after: string;
  tip: string | null; kind: string | null; manager: string | null; items: Item[]; bytes: number; files: number; open_app: string | null;
}
export interface Model {
  id: string; name: string; tool: string; kind: string; bytes: number; total: number; modified: number;
  path: string; notes: string[]; twin: string | null; too_big: boolean;
}
export interface Tool { name: string; kind: string; bytes: number; files: number; path: string }
export interface AiOverview { tools: Tool[]; models: Model[]; memory: number }
export interface Advice { id: string; title: string; why: string; bytes: number; page: Page | null; command: string | null; warn: string | null }
export interface Growth { name: string; grew: number; since: number }
export interface Disk { name: string; mount: string; total: number; free: number; main: boolean }
export interface Scan { found: Found[]; ai: AiOverview; advice: Advice[]; growth: Growth[]; disks: Disk[] }
export interface Report {
  id: string; time: number; title: string; dry_run: boolean; freed: number; held: number; files: number;
  items: { label: string; bytes: number; files: number; held: boolean }[];
  problems: string[]; problem_count: number; free_before: number; free_after: number;
}
export interface Plan { ids: string[]; bytes: number; short: number }
export interface Worktree {
  path: string; project: string; branch: string; agent: string | null; bytes: number; files: number; used: number;
  /** Why it must stay. Null means everything in it is saved elsewhere. */
  keep: string | null;
  ignored: string[];
}
export interface GitHistory { path: string; bytes: number; loose: number; command: string | null }
export interface Update { name: string; from: string; to: string; pinned: boolean; command: string | null }
export interface Manager { name: string; updates: Update[]; all: string; note: string | null; problem: string | null }
export interface Orphan { id: string; bytes: number; newest: number; paths: string[] }
export interface Settings {
  mode: "easy" | "advanced"; theme: "system" | "light" | "dark"; hold_days: number; warn_below_gb: number;
  removal: "auto" | "hold" | "delete"; exclusions: string[]; welcomed: boolean;
}
export interface Start {
  version: string; os: "mac" | "windows" | "linux"; home: string; data: string; disks: Disk[]; settings: Settings;
  held: number; full_access: boolean | null; schedule: Every; rule_problems: string[]; purged: number;
}
export interface FileRow { path: string; bytes: number; modified: number; kind: string; app_data: boolean; synced: boolean }
export interface Copies { bytes: number; files: FileRow[] }
export interface Artifact { path: string; project: string; kind: string; rebuild: string; bytes: number; files: number; touched: number;
  /** Why it must stay. */
  keep: string | null;
  /** Something to know first. */
  caution: string | null;
}
export interface Node { name: string; path: string; bytes: number; files: number; dir: boolean; children: Node[] }
export interface App {
  id: string; name: string; version: string; publisher: string; bytes: number; path: string;
  leftovers: { path: string; bytes: number }[]; removable: boolean;
}
export interface StartupItem { id: string; name: string; command: string; enabled: boolean; changeable: boolean; place: string }
export interface HeldRun { id: string; time: number; until: number; bytes: number; items: { path: string; label: string; bytes: number }[] }
export interface History { runs: Report[]; held: HeldRun[] }

export type Page =
  | "overview" | "clean" | "ai" | "map" | "large" | "duplicates" | "projects" | "worktrees" | "updates" | "apps" | "startup" | "history" | "settings";

/** Runs one engine command. Errors are sentences that can be shown as they are. */
export async function call<T>(name: string, args: object = {}): Promise<T> {
  if (isTauri()) return invoke<T>("call", { name, args }).catch((e) => { throw new Error(String(e)); });
  const res = await fetch("/rpc", { method: "POST", headers: { "x-buildr-clean": "dev" }, body: JSON.stringify({ name, args }) });
  const text = await res.text();
  if (!res.ok) throw new Error(text);
  return JSON.parse(text);
}

/** Shows a file in Finder or Explorer. */
export const reveal = (path: string) => (isTauri() ? invoke("reveal", { path }) : Promise.resolve());

/** Opens one of a fixed set of places outside the app. */
export const openPlace = (place: "full-disk-access" | "login-items" | "project" | "rules-folder") =>
  isTauri() ? invoke("open_place", { place }) : Promise.resolve();

export async function pickFolder(title?: string): Promise<string | null> {
  if (!isTauri()) return window.prompt("Folder");
  const { open } = await import("@tauri-apps/plugin-dialog");
  return open({ directory: true, title });
}
