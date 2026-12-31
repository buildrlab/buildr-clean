import { copyFileSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { seed } from "./seed.mjs";

// The screens drive the real engine here, on a throwaway home folder.
const home = process.env.BUILDR_CLEAN_DEV_HOME!;
const has = (path: string) => existsSync(join(home, path));

test.describe.configure({ mode: "serial" });
test.beforeAll(() => seed(home));

const problems: string[] = [];
test.beforeEach(({ page }) => {
  page.on("pageerror", (e) => problems.push(e.message));
  page.on("console", (m) => m.type() === "error" && problems.push(m.text()));
});
test.afterEach(() => expect(problems.splice(0)).toEqual([]));

const advanced = async (page: Page, tool: string) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Advanced" }).click();
  await page.getByRole("navigation", { name: "Tools" }).getByRole("button", { name: tool }).click();
};

test("easy mode clears the safe things and nothing else", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Find what I can clear" }).click();
  await expect(page.getByRole("heading", { name: /You can clear/ })).toBeVisible();
  await expect(page.getByRole("checkbox", { name: "Trash" })).not.toBeChecked();
  await page.getByRole("button", { name: /^AI tools/ }).click();
  await expect(page.getByText("Old Claude Code versions")).toBeVisible();
  await page.getByRole("button", { name: /^Clear \d/ }).click();
  await expect(page.getByRole("heading", { name: /You got back/ })).toBeVisible();
  expect(has(".cache/google-chrome/Default/Cache/data")).toBe(false);
  expect(has(".local/share/claude/versions/2.1.1")).toBe(false);
  for (const kept of ["Documents/scans.zip", ".config/google-chrome/Default/History", ".local/share/claude/versions/2.1.3", ".local/share/Trash/files/old-holiday.zip", ".claude/projects/-code-shop/3f0c.jsonl", ".npm/_cacache/content"]) {
    expect(has(kept), kept).toBe(true);
  }
});

test("advanced clean holds sessions, and undo brings them back", async ({ page }) => {
  await advanced(page, "Clean");
  const session = page.getByRole("checkbox", { name: "Claude Code sessions older than 30 days" });
  await expect(session).not.toBeChecked();
  await session.check();
  await page.getByRole("button", { name: /^Clean \d/ }).click();
  await expect(page.getByRole("dialog")).toContainText("You cannot resume or rewind those sessions");
  await page.getByRole("dialog").getByRole("button", { name: /^Remove/ }).click();
  await expect(page.getByRole("heading", { name: "Done" })).toBeVisible();
  expect(has(".claude/projects/-code-shop/3f0c.jsonl")).toBe(false);
  expect(has(".claude/projects/-code-shop/memory/MEMORY.md")).toBe(true);
  await page.getByRole("dialog").getByRole("button", { name: "Close" }).last().click();
  await page.getByRole("button", { name: /History and undo/ }).click();
  await page.getByRole("button", { name: /^Put (all )?back$/ }).click();
  await expect(page.getByRole("status")).toContainText("Put back");
  expect(has(".claude/projects/-code-shop/3f0c.jsonl")).toBe(true);
});

test("a plan ticks enough to reach the goal and nothing personal", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Easy", exact: true }).click();
  await page.getByRole("spinbutton", { name: "I need" }).fill("5000");
  await page.getByRole("button", { name: "Show me how" }).click();
  await expect(page.getByRole("heading", { name: /^Only .* of 5.0 TB can go/ })).toBeVisible();
  await expect(page.getByRole("checkbox", { name: "Claude Code sessions older than 30 days" })).not.toBeChecked();
  await expect(page.getByRole("checkbox", { name: "Trash" })).not.toBeChecked();
  await expect(page.getByRole("checkbox", { checked: true }).first()).toBeVisible();
});

test("a Mac shows files from removed apps", async ({ page }) => {
  // The engine only looks for these on a Mac, so its answers are stood in for here.
  await page.route("/rpc", async (route) => {
    const { name } = route.request().postDataJSON();
    if (name === "orphans") return route.fulfill({ json: [{ id: "com.gone.app", bytes: 5e8, newest: 1.7e9, paths: ["/Users/sam/Library/Caches/com.gone.app"] }] });
    const response = await route.fetch();
    return name === "start" ? route.fulfill({ json: { ...(await response.json()), os: "mac" } }) : route.fulfill({ response });
  });
  await advanced(page, "Uninstall apps");
  await page.getByRole("button", { name: "Find leftovers" }).click();
  await page.getByRole("checkbox", { name: "com.gone.app" }).check();
  await page.getByRole("button", { name: /^Remove 500/ }).click();
  await expect(page.getByRole("dialog")).toContainText("files from 1 removed app");
});

test("worktrees with unsaved work cannot be removed", async ({ page }) => {
  await advanced(page, "Worktrees");
  await expect(page.getByRole("checkbox", { name: /new-checkout/ })).toBeDisabled();
  await expect(page.getByText("1 change is not committed")).toBeVisible();
  await page.getByRole("checkbox", { name: /fix-cart/ }).check();
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText(".env");
  await page.getByRole("dialog").getByRole("button", { name: /^Remove/ }).click();
  await expect(page.getByRole("heading", { name: "Done" })).toBeVisible();
  expect(has("code/shop/.claude/worktrees/fix-cart")).toBe(false);
  await page.getByRole("dialog").getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Put back" })).toBeVisible();
  expect(has("code/shop/.claude/worktrees/fix-cart/.env")).toBe(true);
});

test("a loose Git history comes with the command that tidies it", async ({ page }) => {
  await advanced(page, "Code and packages");
  await expect(page.getByRole("heading", { name: /^Git histories to tidy/ })).toBeVisible();
  await expect(page.getByText(/^git -C ".*website" gc$/)).toBeVisible();
});

test("large files move to another disk", async ({ page }) => {
  const disk = mkdtempSync("/dev/shm/buildr-clean-");
  page.on("dialog", (d) => d.accept(disk)); // stands in for the folder picker
  await advanced(page, "Large files");
  await page.getByRole("combobox", { name: "At least" }).selectOption("50");
  const film = page.getByRole("checkbox", { name: /wedding-final\.mov$/ }).first();
  const path = (await film.getAttribute("aria-label"))!;
  await film.check();
  await page.getByRole("button", { name: "Move to another disk" }).click();
  await expect(page.getByRole("heading", { name: "Moved 1 file" })).toBeVisible();
  expect(existsSync(path)).toBe(false);
  expect(readdirSync(disk)).toEqual(["wedding-final.mov"]);
  copyFileSync(join(disk, "wedding-final.mov"), path); // the next tests use it
  rmSync(disk, { recursive: true });
});

test("a report is saved in Downloads", async ({ page }) => {
  await advanced(page, "Overview");
  await page.getByRole("button", { name: "Save a report" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Saved in your Downloads folder" })).toBeVisible();
  const name = readdirSync(join(home, "Downloads")).find((f) => f.startsWith("Disk report"))!;
  await page.goto("about:blank");
  await page.setContent(readFileSync(join(home, "Downloads", name), "utf8"));
  await expect(page.getByRole("heading", { name: "What could be cleared" })).toBeVisible();
});

test("AI storage lists models, spots a copy and removes one", async ({ page }) => {
  await advanced(page, "AI storage");
  await expect(page.getByText("llama3.3:70b")).toBeVisible();
  await expect(page.getByText(/Same file as/)).toHaveCount(2);
  await page.getByRole("checkbox", { name: "Files no Ollama model uses" }).check();
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await page.getByText("Delete now").click();
  await page.getByRole("dialog").getByRole("button", { name: /^Delete/ }).click();
  await expect(page.getByRole("heading", { name: "Done" })).toBeVisible();
  expect(has(`.ollama/models/blobs/sha256-${"c".repeat(64)}-partial`)).toBe(false);
  expect(has(`.ollama/models/blobs/sha256-${"a".repeat(64)}`)).toBe(true);
});

test("duplicates never offers to remove the last copy", async ({ page }) => {
  await advanced(page, "Duplicates");
  await page.getByRole("button", { name: "Find duplicates" }).click();
  const first = page.locator(".copies").filter({ hasText: "scans" });
  await expect(first.getByRole("checkbox")).toHaveCount(2);
  await first.getByRole("checkbox").first().check();
  await expect(first.getByRole("checkbox").last()).toBeDisabled();
});

test("every tool opens without errors", async ({ page }) => {
  await advanced(page, "Overview");
  await expect(page.getByRole("heading", { name: "What you could clear" })).toBeVisible();
  const tools = page.getByRole("navigation", { name: "Tools" });
  for (const [tool, text] of [["Disk map", "Home"], ["Large files", "wedding-final.mov"], ["Code and packages", "node_modules"], ["Worktrees", "fix-cart"], ["App updates", "Check for updates"], ["Uninstall apps", "No apps found"], ["Startup items", "Nothing starts by itself"], ["Settings", "Never touch these"]]) {
    await tools.getByRole("button", { name: tool }).click();
    await expect(page.locator("main").getByText(text).first()).toBeVisible();
  }
  await page.getByRole("button", { name: "Easy", exact: true }).click();
  await expect(page.getByRole("heading", { name: /You can clear|tidy|Tick what/ })).toBeVisible();
});
