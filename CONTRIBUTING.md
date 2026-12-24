# Contributing

Thank you for helping. The easiest way to start is a [rule for an app you use](docs/RULES.md).

## Build it

You need [Rust](https://rustup.rs), [Node.js 22](https://nodejs.org) or newer, and Tauri's [system requirements](https://v2.tauri.app/start/prerequisites/).

```sh
npm install
npm run app          # the desktop app, with live reload
npm run app:build    # an installer in target/release/bundle
cargo run -p buildr-clean-cli -- scan
```

## Where things are

| Folder | What it holds |
| --- | --- |
| `crates/core` | The engine: rules, scanning, the guard, removal, AI stores |
| `crates/cli` | The command line |
| `src-tauri` | The window. Thin on purpose |
| `src` | The screens, in React |
| `e2e` | Tests that drive the screens against the real engine |

`crates/core/src/api.rs` lists every command the screens can call.

## Test it

```sh
cargo test && cargo clippy --all-targets -- -D warnings
npm run check && npm test
cargo build -p buildr-clean-cli && npx playwright install chromium && npm run e2e
```

Tests use throwaway home folders. To try the screens in a browser with sample clutter:

```sh
mkdir /tmp/sam && node e2e/seed.mjs /tmp/sam    # Linux only, needs fallocate
BUILDR_CLEAN_DEV_HOME=/tmp/sam npm run dev
```

## Ground rules

- Anything that removes files goes through `remove::run`. No exceptions.
- A change to `guard.rs` or `remove.rs` needs a test.
- Text in the app is for people who are not technical. Say what happens, in short sentences.
- The engine makes no network requests.

## Release

Set the version in `Cargo.toml`, `package.json` and `src-tauri/tauri.conf.json`, then push a tag such as `v0.1.0`. The release workflow builds the installers into a draft release.
