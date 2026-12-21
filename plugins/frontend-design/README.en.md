# frontend-design — Frontend Design (frontend-design / ui-taste style)

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by the widely installed `anthropics/frontend-design`, `ui-taste` and `web-design-guidelines`: **before** writing any markup, turn the design intent into a plan the tools can compare against; **after** writing it, `design_audit` mechanically checks the implementation for accessibility defects, text contrast, generic "AI look" signals and runaway design tokens. Every rule is deterministic static analysis — no model calls, no network. Pure Rust, no language runtime required.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `frontend-design-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_frontend_design_plugin.sh
zhuye plugin install plugins/frontend-design --scope user
zhuye plugin enable frontend-design@inline
```

## What It Does

- **Design plan**: `design_plan` stores the palette, type, principles and a self-review under the workspace's `.zhuye/design/plans/<id>.json`. Palette roles are paired by name — text and background tokens that share a key are contrast-checked automatically. The self-review needs both "where this most likely turns generic" and "what you changed because of it"; only then does the plan move from draft to reviewed.
- **UI audit**: `design_audit` runs 28 rules in five groups over HTML / JSX / Vue / Svelte / Astro and CSS / SCSS / LESS (including `<style>` blocks and inline `style`):
  - `a11y` (missing `alt`, buttons / links without a readable name, unlabeled form controls, `target="_blank"` without `rel`, removed focus outline with no replacement, motion that ignores `prefers-reduced-motion`, positive `tabindex`, missing `lang` and viewport, skipped heading levels)
  - `contrast` (text and background in the same rule, plus custom properties paired by name; `var()` is followed through its definition; below 3.0 is an error, below 4.5 a warning)
  - `tells` (cream with terracotta, tinted black, default Tailwind blue, all-caps eyebrows, middle-dot meta text, arrow CTAs, cards sharing one radius and shadow, gradients everywhere, emoji as icons — all info: "looks like a template", not "wrong")
  - `tokens` (spacing off the 4px grid, near-duplicate colors, more than 8 font sizes, more than 3 named families, more than 6 radii)
  - `plan` (colors outside the planned palette, families outside the planned type; without `plan` the most recently updated plan is used)
- **Contrast math**: `design_contrast` returns the WCAG ratio with AA / AAA verdicts (normal and large text) and the nearest passing color when a pair fails.
- **Token sheet**: `design_tokens` merges spellings of the same color (`#333`, `#333333`, `rgb(51,51,51)` are one color with three spellings) and lists spacing, radii, font sizes, families and the runaway signals.
- **Bounded output**: findings are limited by both `max_findings` (up to 500) and a byte budget of about 88 KiB, with `truncated` set when anything was cut; at most 50 skipped files are listed and the rest are counted in `skipped_more`.

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `design_rules` | Yes | Rule catalog: id, group, severity and a one-line summary |
| `design_contrast` | Yes | WCAG contrast for pairs of text / background colors with AA / AAA verdicts and a passing fix |
| `design_tokens` | Yes | Colors, spacing, radii, font sizes, families and runaway signals; every list is capped |
| `design_audit` | Yes | Audit UI code for accessibility, contrast, template signals and token drift, optionally against a design plan |
| `design_plan` | Write | Save / get / list / delete design plans; only writes inside the workspace's `.zhuye/design/plans/` |

## Known Limitations

- **Static analysis only**: it cannot see the rendered page and does not parse CSS-in-JS objects, Tailwind utilities or styles computed at runtime; cascade and inheritance are not evaluated, so contrast is only checked within one rule or between tokens paired by name.
- **Accessibility checks are approximations**: a child component that renders text is invisible here, so `<button><Icon /></button>` is reported as unnamed — confirm the component really renders no text before acting.
- **`tells` are heuristics**: a deliberate cream-and-terracotta brand palette is flagged all the same; treat them as "confirm this is intentional", not as defects.
- **Semi-transparent colors are flattened onto white** before comparing.
- **The audit falls back to the most recently updated plan**: a stale plan makes new pages be judged against an old palette; pass `plan` explicitly or delete the old plan.
- **Only listed file types are audited**: `html` / `htm` / `xhtml` / `vue` / `svelte` / `astro`, `jsx` / `tsx`, `css` / `scss` / `less` / `pcss` / `postcss`; plain `.js` / `.ts` are skipped.
- **Paths matched by `exclude_globs` and minified bundles are not audited**: a rule ending in `/**` skips the whole directory; `*.min.*` files and binary assets such as images and fonts are listed in `skipped`.
