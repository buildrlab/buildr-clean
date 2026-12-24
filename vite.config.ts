import { execFile } from "node:child_process";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

/**
 * Lets the screens run in a normal browser against the real engine, for development and tests.
 * Set BUILDR_CLEAN_DEV_HOME to a throwaway folder first: the engine then treats that as home.
 * This exists only in the development server and is never part of the app.
 */
function engineBridge(): Plugin {
  return {
    name: "engine-bridge",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use("/rpc", (req, res) => {
        const home = process.env.BUILDR_CLEAN_DEV_HOME;
        // Browsers cannot send this header to another site without asking, so other pages cannot reach it.
        if (!home || req.headers["x-buildr-clean"] !== "dev") {
          res.statusCode = 403;
          return res.end("Set BUILDR_CLEAN_DEV_HOME to use the engine in a browser");
        }
        let body = "";
        req.on("data", (c) => (body += c));
        req.on("end", () => {
          const { name, args } = JSON.parse(body);
          const env = { ...process.env, HOME: home, USERPROFILE: home, CLAUDE_CONFIG_DIR: "", LOCALAPPDATA: "", APPDATA: "", TEMP: "", TMPDIR: `${home}/tmp` };
          execFile("target/debug/buildr-clean", ["rpc", name, JSON.stringify(args)], { env, maxBuffer: 1 << 28 }, (error, out, err) => {
            res.statusCode = error ? 500 : 200;
            res.end(error ? err.trim() || error.message : out);
          });
        });
      });
    },
  };
}

export default defineConfig({
  plugins: [react(), engineBridge()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/crates/**", "**/target/**"] } },
  build: { target: ["es2022", "safari15"], chunkSizeWarningLimit: 900 },
  test: { include: ["src/**/*.test.ts"] },
} as Parameters<typeof defineConfig>[0]);
