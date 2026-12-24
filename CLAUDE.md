# buildr-clean

Disk cleaner for Mac and Windows. Rust engine (`crates/core`), command line (`crates/cli`), Tauri window (`src-tauri`), React screens (`src`). Read CONTRIBUTING.md for commands and docs/SAFETY.md for the design.

- All removal goes through `remove::run`, which calls `guard::check`. Never call `std::fs::remove_*` elsewhere for user files.
- Never run `clean --yes` against a real home folder while testing. Set `HOME` to a throwaway folder (`e2e/seed.mjs` fills one).
- The engine re-checks everything the caller sends. Do not trust paths from the screens.
- Code for macOS and Windows is behind `cfg`, so a Linux build does not check it. CI does.
- App text is plain English for non-technical people.
