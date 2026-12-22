# focus-companion

Tier 1 WASM focus timer companion for **ZhuYe-Desktop**: Pomodoro presets (25m / 50m / 5m / 15m), live status-bar countdown chip, `TimerTick`-driven progression, local notifications, and native session stats chart.

## Capabilities & Permissions

- Views: `focus-dock` (Dock), `focus-sidebar` (Sidebar)
- Commands (`⌘K`): `open-focus`, `start-focus-25`, `start-break-5`, `complete-session`, `reset-timer`
- Permissions: `ui_contribute`, `storage_kv`, `notifications` (all low-risk; no network or workspace access)

## Build

```bash
bash scripts/build_plugin.sh --plugin focus-companion --package
```
