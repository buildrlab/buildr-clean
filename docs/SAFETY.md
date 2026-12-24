# How buildr-clean keeps your files safe

## One way out

Everything is removed by [`remove.rs`](../crates/core/src/remove.rs), and it asks [`guard.rs`](../crates/core/src/guard.rs) first. The guard checks the path as written and the place it really leads to. It refuses:

- your home folder, your main folders, and anything that contains them
- SSH, cloud and Git credentials, keychains, mail, messages and calendars
- iCloud Drive and other cloud storage folders in your Library, because deleting there deletes everywhere
- photo, music, video and backup libraries
- `.git` folders
- settings, sign-ins, plugins, skills and memory of Claude Code and Codex
- system folders, installed programs and other people's files, except named temporary folders
- anything on your own "never touch" list

The window and the command line send names and paths, but the engine looks everything up again before it acts. A path is cleaned only if its rule still finds it, a duplicate only if it is still identical to the copy being kept, and a project folder only if a file beside it proves a build can make it again.

## Holding

What rebuilds itself is deleted. Everything else is *held*: moved to a private folder on the same disk, which is instant. You can put it back until the time is up (7 days unless you change it). Then it is deleted the next time the app opens. Held files still use space until then, and the app says so. The date is fixed when a file is held, so a shorter setting later never cuts it short.

Emptying the Trash or Recycle Bin always deletes.

## Worktrees

A git worktree can hold the only copy of some work, so the engine asks git before it offers one, and again just before removing it. It keeps a worktree when there are changes or new files that are not committed, commits that are on no remote and not in the main checkout, a lock, an unfinished merge or rebase, submodules, or any use in the last day. It also keeps one when git is missing or the project is gone, because then nobody can check. Files that git ignores, such as `.env`, are named before you confirm.

Git runs read-only for this, with the project's own hooks and file watcher switched off.

## Known limits

- Files from removed Mac apps are found by the id in their name. An app that lives outside the Applications folders looks removed, so only caches and logs untouched for 90 days are listed, nothing starts ticked, and they are held unless you choose otherwise.
- **Sizes on a Mac can be too high.** APFS lets files share storage, and there is no cheap way to tell. Time Machine snapshots can also keep deleted files for up to a day.
- **Hard links are not detected on Windows,** so pnpm folders can look bigger than the space they give back.
- **An app opened during a cleanup** may notice missing cache files. We check for open apps just before cleaning, not throughout.
- **Synced folders** (OneDrive, Dropbox, Google Drive) sync deletions to your other devices. The app warns you when a file you pick is in one.
- **Some Windows items need administrator rights.** Without them they are skipped and reported.
- **App Store apps** belong to the system on a Mac, so Finder has to remove them.

## If something goes wrong

Open History and undo first. Then please [open an issue](https://github.com/buildrlab/buildr-clean/issues). Losing something that should have been kept is the most serious kind of bug here.
