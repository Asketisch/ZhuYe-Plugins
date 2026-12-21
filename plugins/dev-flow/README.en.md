# dev-flow — Dev Flow (grill-me / handoff style)

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by the widely installed `grill-me`, `grill-with-docs` and `handoff`: **before** writing any code, turn the requirements interview into a **ledger** — the dimensions each task type must cover, every question and answer recorded, vague answers rejected, quotes pinned to their source — and only produce the brief once the interview is complete; **before** the context runs out, generate a handoff from progress notes that carry evidence. Every rule is deterministic — no model calls, no network. Pure Rust, no language runtime required.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `dev-flow-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_dev_flow_plugin.sh
zhuye plugin install plugins/dev-flow --scope user
zhuye plugin enable dev-flow@inline
```

## What It Does

- **An interview checklist per task type**: `flow_start` returns the dimensions a `kind` must cover with the first question for each — 11 for `feature` (who uses it, entry point, inputs and outputs, edge cases, permissions, data, failure, observability, rollout, non-goals), 7 for `bugfix`, 6 for `refactor`, 5 for `spike`.
- **A ledger**: every question and answer goes through `flow_record` into the workspace's `.zhuye/flow/<id>.json`. A question that was asked but not answered is recorded as `open` and blocks readiness until it is answered by `question_id`; revised answers are kept in a history. After a long conversation is compacted, `flow_status` still knows what was asked and what is still pending.
- **Vague answers are rejected**: "whatever", "either is fine", "TBD", "up to you" do not pass — the test is how much substance is left after the hedges are removed, so "not sure about admin access yet; buyers only for now" does pass. When a decision really cannot be made yet, defer it with `assumption` + `reason`; the assumption lands in the brief.
- **Quotes are pinned**: an answer with `"sources": ["docs/spec.md:12"]` stores that line's text in the ledger; the file must exist inside the workspace and really have that line.
- **A readiness gate**: `flow_brief` produces the brief (goal, decisions with sources, assumptions, open questions, coverage) only once every dimension has been touched and no blocking question is left unanswered; otherwise it refuses and lists what is missing.
- **Progress notes with evidence**: a `done` note in `flow_note` must carry evidence — a command that exited 0, or a `path:line` pointing at real code. Work that was done but not verified can only be a `progress` note.
- **A handoff document**: `flow_handoff` assembles the goal, verified completions, work in progress, blockers, decisions and assumptions, next steps and open questions from the ledger, and reports what the handoff itself is missing (for example no recorded next step).
- **Bounded output**: lists in the status view and the brief show at most 200 entries and count the rest.

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `flow_start` | Write | Open a topic and get its dimension checklist with the first question for each |
| `flow_record` | Write | Record a question: a new one, an answer to an existing one, or a deferral with a default assumption |
| `flow_status` | Yes | Interview state (covered dimensions, unanswered blocking questions, assumptions); without a topic it lists every topic |
| `flow_brief` | Yes | The requirements brief; produced only when the interview is complete unless asked otherwise |
| `flow_note` | Write | Progress notes: `context` / `progress` / `done` / `blocked` / `decision` / `next` |
| `flow_handoff` | Yes | The handoff document and the list of problems with the handoff itself |

## Known Limitations

- **It records and validates; it does not judge requirements**: no model is involved and it never decides for the user. Q&A must be recorded one by one with `flow_record`; the plugin does not extract it from the conversation.
- **The vagueness test is a heuristic**: a phrase list in Chinese and English plus the count of substantive characters left; a long answer that misses the point is not caught.
- **Evidence and sources are only checked for existence**: the file exists, the line exists, the exit code is 0. Whether a quote really supports the conclusion, or a command really covers what was claimed, is beyond the plugin.
- **Readiness looks at two things only**: every dimension touched, every blocking question answered. Open non-blocking questions and deferred assumptions do not block readiness but are listed in the brief and the handoff.
- **Ledgers live per workspace**: one JSON file per topic, each save an atomic write with fsync, on the order of tens of milliseconds per call.
