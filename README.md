<p align="center"><img src="brand/icon.svg" width="96" alt=""></p>
<h1 align="center">buildr-clean</h1>
<p align="center">Find and clear what is filling your Mac or Windows PC.<br>Free, open source, and nothing ever leaves your computer.</p>

![Easy mode showing how much can be cleared](docs/screenshots/easy-2.png)

buildr-clean explains every item in plain words before you clear it, lets you undo, and knows what AI models and coding agents leave on your disk.

> **This is an early version (0.1).** On every change, GitHub installs it on a real Mac and a real Windows machine, opens it and runs a scan, and tests cleaning and undo there on throwaway folders. Nobody has used it day to day yet, so look through the list before you clear anything you care about. To look without changing anything, run the command line without `--yes`.

## Two modes

**Easy** has one button. It ticks only things that are made again by themselves, such as browser caches and old logs. Documents, chats, history and passwords are never part of it.

**Advanced** opens the full set of tools:

| Tool | What it does |
| --- | --- |
| Clean | 162 kinds of clutter, each marked *Safe*, *Worth a check* or *Yours to decide*, down to the exact files. Say "I need 20 GB" and it plans the gentlest way there |
| AI storage | Every model and agent on your computer, with advice (see below) |
| Disk map | A picture of your disk where bigger boxes take more space |
| Large files | The biggest files, by age and kind. Remove them, or move them to another disk: the original goes only after its copy has been read back and matches |
| Duplicates | Files with identical content. One copy is always kept |
| Code and packages | The shared folders of npm, Maven, Cargo, pip, Go, NuGet and over 30 others, and `node_modules`, `target` and other folders a build makes again |
| Worktrees | Project copies left behind by coding agents, and which of them hold unsaved work |
| App updates | Apps with a newer version in Homebrew, Chocolatey, winget or npm, with the command to update them |
| Uninstall apps | On a Mac, the app and the files it would leave behind, plus files from apps you already removed. On Windows, the app's own uninstaller |
| Startup items | Switch off programs that start by themselves |
| History and undo | Everything you cleared, and what can still be put back, all together or one at a time |

Two things can run while the app is closed, if you switch them on: a regular clean of the safe items, and a warning when free space drops below the amount you choose or your disk could be full within two weeks.

## AI storage

![The AI storage page](docs/screenshots/ai-storage.png)

Local models and coding agents can quietly take more space than everything else. buildr-clean reads each tool's own storage format, so it can:

- list models from Ollama, LM Studio, Hugging Face, GPT4All, Jan, ComfyUI and others, with the space you would really get back
- spot the same model stored by two tools
- flag models too big for your computer's memory
- find what stopped downloads and removed models left behind
- clear old sessions, logs and unused versions from Claude Code, Codex, Cursor, Windsurf, Gemini CLI and VS Code, without touching settings, sign-ins or project memory

Ollama models share files. buildr-clean removes a shared file only when the last model using it goes.

## Made for how people build software now

![Worktrees left by coding agents](docs/screenshots/worktrees.png)

- **Languages:** JavaScript, TypeScript, Python, Java, Kotlin, Scala, Clojure, Go, Rust, C, C++, C#, F#, Swift, Objective-C, Dart, PHP, Ruby, Elixir, Erlang, Haskell, OCaml, Elm, PureScript, Gleam, Zig, Nim, Crystal, D, Julia, R, Perl, Lua, Lisp and Solidity, plus Unity, Unreal and Godot projects. One missing? [Adding a rule](docs/RULES.md) takes a few lines.
- **Worktrees:** buildr-clean asks git about each one. It refuses to remove a worktree with uncommitted changes, commits that are not pushed or merged, a lock, or any use in the last day.
- **Maven:** libraries you built yourself sit next to downloaded ones in `.m2`, and may exist nowhere else. Only the downloaded ones are cleared.
- **Project folders:** one stays when files in it are saved in Git, or when it holds Terraform state. A Python environment with no list of its packages is pointed out and never ticked for you.
- **Docker:** asks Docker how much is build cache, unused images and unused volumes, and gives you the command that fits. Volumes are only mentioned, because they can hold databases.
- **Git histories:** finds projects with a lot of loose Git history and gives you the command that tidies it. buildr-clean never changes a Git history itself.
- **Old versions:** Node.js, Python, Java, Ruby, Rust and Flutter versions are listed one by one, and never ticked for you.

## Install

Installers will be on the [releases page](https://github.com/buildrlab/buildr-clean/releases) once the first version is published. Until they are signed, macOS and Windows warn that the developer is unknown. You can also [build it yourself](CONTRIBUTING.md).

On a Mac, allow **Full Disk Access** in System Settings, Privacy & Security, if you want Safari and the Trash included. Everything else works without it.

## Command line

```sh
buildr-clean scan                      # what can be cleared
buildr-clean clean                     # preview the safe items
buildr-clean clean --yes               # clear them
buildr-clean clean npm-cache --yes     # clear one thing
buildr-clean free 20                   # plan the gentlest way to free 20 GB
buildr-clean ai                        # models and AI tools
buildr-clean duplicates ~/Pictures
buildr-clean worktrees                 # which ones are safe to remove
buildr-clean updates                   # what Homebrew, winget and others can update
buildr-clean projects ~/code --untouched 90 --yes    # build folders of projects idle for 90 days
buildr-clean report ~/Desktop          # one page that says what is using the disk
buildr-clean undo <id>                 # put a cleanup back, or name the files you want
```

Nothing is removed without `--yes`. Add `--json` for scripts.

## How it keeps your files safe

- Every removal passes [one guard](crates/core/src/guard.rs) that refuses keys, passwords, photo libraries, iCloud Drive, agent settings, Git history, system folders and your main folders, whatever a rule says.
- Links are never followed.
- Anything you might miss is held for 7 days and can be put back. You can change this.
- Apps that are open are left alone.
- There is no network code in the engine, no account and no tracking. App updates asks your own package managers, which go online, and only when you press the button.

The details, and the known limits, are in [docs/SAFETY.md](docs/SAFETY.md).

## What we leave out on purpose

- **Registry cleaning.** [Microsoft does not support it](https://support.microsoft.com/kb/2563254). It frees almost nothing and can break Windows.
- **Driver updates.** Windows Update and your computer's maker are safer sources.
- **Secure wiping of single files.** Modern SSDs write to a new place each time, so overwriting a file does not reliably erase it. Use FileVault or BitLocker instead.
- **Memory boosters.** Free memory is not faster memory.

## Teach it about another app

Rules are short text files, so you can add an app without writing code. See [docs/RULES.md](docs/RULES.md). New rules are very welcome.

## Licence

[MIT](LICENSE). Made by [BuildrLab](https://github.com/buildrlab). Not connected with CCleaner or any app named here.
