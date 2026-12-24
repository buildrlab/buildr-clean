import { existsSync } from "node:fs";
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
  await page.getByRole("button", { name: "Put back" }).click();
  await expect(page.getByRole("status")).toContainText("Put back");
  expect(has(".claude/projects/-code-shop/3f0c.jsonl")).toBe(true);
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
  for (const [tool, text] of [["Disk map", "Home"], ["Large files", "wedding-final.mov"], ["Code projects", "node_modules"], ["Uninstall apps", "No apps found"], ["Startup items", "Nothing starts by itself"], ["Settings", "Never touch these"]]) {
    await tools.getByRole("button", { name: tool }).click();
    await expect(page.locator("main").getByText(text).first()).toBeVisible();
  }
  await page.getByRole("button", { name: "Easy", exact: true }).click();
  await expect(page.getByRole("heading", { name: /You can clear|tidy|Tick what/ })).toBeVisible();
});
