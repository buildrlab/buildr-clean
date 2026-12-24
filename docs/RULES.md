# Writing rules

A rule describes one kind of clutter. The built-in ones are in [`crates/core/rules`](../crates/core/rules). For your own computer, put a `.toml` file in the rules folder (Settings, Open the rules folder).

```toml
[[rule]]
id = "example-cache"
name = "Example cache"
group = "apps"
safety = "safe"
easy = true
apps = ["Example", "example"]
what = "Copies of pictures the app has already shown you."
after = "The app downloads them again."
mac = ["~/Library/Application Support/Example/Cache"]
windows = ["{roaming}/Example/Cache"]
linux = ["~/.config/Example/Cache"]
```

| Field | Meaning |
| --- | --- |
| `id` | A short, unique name with dashes. Your own rules get `custom/` in front |
| `group` | `system`, `browsers`, `apps`, `ai`, `developer`, `privacy` or `personal` |
| `safety` | `safe`: made again by itself, nobody would miss it. `check`: costs time or a download. `careful`: someone's own data that cannot be made again |
| `easy` | Include it in the one-button clean. Only for `safe` rules, and ignored in your own rules |
| `what`, `after` | What it is, and what happens when it goes. Write for someone who is not technical |
| `mac`, `windows`, `linux` | Where to look |
| `apps` | Programs that must be closed first |
| `min_age_days` | Skip anything that changed more recently |
| `exclude` | Matches to leave alone |
| `keep_linked` | Links to the version in use. Nothing is offered if none exist |
| `manager` | The package manager whose shared folder this is, such as `npm`. It is then listed under Code and packages |
| `tip` | One extra line of advice |

## Paths

Every path starts with `~/` or one of these folders, and always uses `/`:

| Start | Folder |
| --- | --- |
| `{local}` `{roaming}` `{windir}` | `%LOCALAPPDATA%`, `%APPDATA%`, `%SystemRoot%` |
| `{temp}` | The temporary folder |
| `{claude}` `{codex}` `{hf}` | Claude Code, Codex and Hugging Face folders, wherever they were moved to |

`*` matches any name and `?` any one character, within one folder. `**` and `..` are not allowed, and neither is a rule that covers the whole home folder.

For a safe rule, a path without a final `*` empties the folder and keeps it. Otherwise each match is removed whole.

## Before you share one

1. Run `buildr-clean check-rules your-file.toml`.
2. Run `buildr-clean scan`, then preview with `buildr-clean clean <id>`.
3. Clear it, open the app and check that nothing is missing.
4. Say in the pull request where you learned what the folder holds.

When in doubt, choose the more careful `safety`.
