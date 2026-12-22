# prompt-snippets

Tier 1 WASM desktop plugin for **ZhuYe-Desktop**: curated engineering prompt library, category filtering, one-click composer prefill, and status-bar usage counter.

## Capabilities & Permissions

- Views: `snippets-dock` (Dock), `snippets-sidebar` (Sidebar)
- Commands (`⌘K`): `open-snippets`, `prefill-review`, `prefill-debug`, `prefill-tests`
- Permissions: `ui_contribute`, `storage_kv`, `agent_submit` (used only for `agent_prefill_composer`, never auto-submits turns)
- Customization: add personal templates via the `custom_snippets` JSON config field while interactive `UiNode::Input` support is pending in the host.

## Build

```bash
bash scripts/build_plugin.sh --plugin prompt-snippets --package
```
