# change-sandbox — Change Sandbox (pi-deltabox Style)

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by the widely installed `pi-deltabox`: **before** every `write` / `edit` / `delete` the target's existing bytes are shadowed, and every change in a session lands on a timeline. Diff, undo and patch export work without git; commit the current change set when you want to. Pure Rust, no language runtime required.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `change-sandbox-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_change_sandbox_plugin.sh
zhuye plugin install plugins/change-sandbox --scope user
zhuye plugin enable change-sandbox@inline
```

## What It Does

- **Shadow before the write**: a PreToolUse hook stores the file's current bytes under `.zhuye/shadow/<change-set>/objects/` (content-addressed; later edits in the same change set are not stored twice). The hook itself never denies, and a crash or timeout cannot block the write either: the host treats command hooks as fail-closed (a timeout or non-zero exit becomes a denial), so the hook keeps a 3-second shadowing budget, guards the shadowing logic against panics and records files beyond the budget as events only.
- **Per-session timeline**: each session writes into its own change set; `shadow_list` shows created / modified / deleted files with edit counts and first / last timestamps. After a commit or abandon, the session's next write opens a new change set.
- **git-free diff and undo**: `shadow_diff` produces a line-level unified diff against the shadow, `shadow_undo` restores with an atomic write (created files are deleted instead). A restored file leaves the timeline and is shadowed afresh from its content at the next change.
- **Patch export**: `shadow_export` emits a multi-file unified diff that `patch-apply` can replay as-is.
- **Commit only this change set**: `shadow_commit` calls git with fixed arguments and commits only the recorded paths, leaving the rest of the working tree alone.
- **Bounded storage**: files over `max_shadow_mb` (16 MiB by default) are recorded as events only; once a change set reaches `max_store_mb` (256 MiB by default) new files are recorded as events only; the 5 most recent change sets are kept.
- **Bounded output**: `shadow_diff` shows at most 500 characters per line and 400 lines by default; `shadow_list` pages within a byte budget; every list is capped at 200 entries with the rest counted in `omitted`.

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `shadow_status` | Yes | Current change set, file counts by kind, edit count, unshadowed files, storage used and git repository info |
| `shadow_list` | Yes | Files in the change set: created / modified / deleted, edit counts, first / last timestamps, restorable or not; paged by path — keep following `next_offset` while it is non-null |
| `shadow_diff` | Yes | Line-level unified diff against the shadow; `/dev/null` is the original for created files and the current side for deleted ones |
| `shadow_export` | Write | Export the whole change set as a multi-file unified diff patch that `patch-apply` or `git apply` replays as-is; use `output_path` for patches over 96 KiB |
| `shadow_undo` | Write (destructive) | Restore from the shadow; `path` for one file, `all=true` for the whole change set |
| `shadow_commit` | Write | Commit only the change set's files inside a git repository |
| `shadow_snapshot` | Write | Take an explicit restore point; `from_git=true` shadows the HEAD version in a git repository |
| `shadow_abandon` | Write (destructive) | Stop tracking and free the shadow objects; working-tree files stay as they are |

## Known Limitations

- **Changes made through `bash` are not shadowed automatically**: `sed -i`, `mv`, formatters and code generators bypass the file tools, so the hook never sees them. Call `shadow_snapshot(paths=[…])` first; in a git repository `from_git=true` shadows the HEAD version of files already changed.
- **The shadow is the version before the change set's first edit** (counted again from the next change after a restore), not the previous save; per-save history is not kept.
- **Files recorded as events only cannot be restored**: over `max_shadow_mb`, once `max_store_mb` is reached, or after `shadow_abandon` freed the objects. They are listed with a `skipped` reason.
- **A directory delete shadows at most 500 files, 64 MiB and 3 seconds per call**: the remaining files stay on the timeline but are marked as not restorable (with the reason).
- **A write blocked by another plugin still leaves an entry**: every plugin's PreToolUse hooks run, and this plugin cannot know whether `security-guard` or others denied the write. Such entries have an empty diff and are skipped by export and commit.
- **Binary files restore byte for byte but stay out of patches**: exported unified diffs only contain UTF-8 text files.
- **Paths matched by `exclude_globs` and files outside the workspace are not shadowed** (`workspace_only` is on by default).
