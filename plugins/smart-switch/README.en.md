# `smart-switch` (Smart Switch)

Smart-switch orchestrator for model-group quota exhaustion — a gated bundled plugin whose implementation lives in `crates/abilities/llm/src/smart_switch.rs` (upstream: [Asketisch/ZhuYe](https://github.com/Asketisch/ZhuYe)), enabled by default.

## What it does

For credentials declaring `[quota]` (`check_via = "kimi" / "zhipu" / "deepseek" …`) in config, it **periodically polls** (default 5 minutes) the provider's balance / plan API:

1. **Proactive cooldown**: exhausted credentials are immediately `mark_cooldown(QuotaExhausted)` — no need to wait for the next request to fail first; the rest of the pool / fallback chain takes over seamlessly.
2. **Recovery clears cooldown**: after a top-up or window reset (snapshot no longer exhausted), `clear_cooldown` runs automatically and the credential returns to rotation — previously a `QuotaExhausted` cooldown only expired by time, so top-ups never took effect.
3. **Group-level signal**: when every credential of a model group is cooling down, it emits `Routing { kind: group_drained }` so the host (GUI / TUI) can persistently migrate `[active].group` and flag the group list.

## What it does not do

Request-scoped exhaustion switching (error-body exhaustion classification → long cooldown → spec fallback) is a resident behavior of the `core` model call and is **not** gated by this plugin — disabling it only removes the **active polling** surface; passive switching keeps working.

## Configuration entry points

- Credential level: the `[quota]` sub-table of `[[model_group.credentials]]`
  (`window_secs` / `max_tokens` / `check_via`). For wallet-style providers
  (deepseek / moonshot / siliconflow / stepfun / openrouter / novita /
  zhipu_balance / aihubmix / newapi), set `window_secs = 86400` and
  `max_tokens = 0` (wallet detection uses the balance API; local window
  accounting does not participate).
- Plugin level: `zhuye plugin disable smart-switch@inline` or
  `[plugins].disabled_plugins = ["smart-switch"]` (requires a session restart).
