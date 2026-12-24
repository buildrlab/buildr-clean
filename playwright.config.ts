import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";

// One throwaway home folder for the run, shared with the workers through the environment.
process.env.BUILDR_CLEAN_DEV_HOME ??= mkdtempSync(join(tmpdir(), "buildr-clean-"));

export default defineConfig({
  testDir: "e2e",
  workers: 1,
  use: { baseURL: "http://localhost:1420", viewport: { width: 1120, height: 780 } },
  webServer: { command: "npm run dev", url: "http://localhost:1420", env: { BUILDR_CLEAN_DEV_HOME: process.env.BUILDR_CLEAN_DEV_HOME } },
});
