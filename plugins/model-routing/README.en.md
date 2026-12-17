# `model-routing` Plugin

Bundled **automatic model routing** plugin, enabled by default (implementation lives in [Asketisch/ZhuYe `crates/integrations/model-routing`](https://github.com/Asketisch/ZhuYe/tree/main/crates/integrations/model-routing)).

## Capabilities

1. **Heuristic tiering with hysteresis (`TierRouter`)**: automatically moves between `cheap` / `standard` / `flagship` based on input complexity, tool requirements, and consecutive failures (default downgrade hysteresis `hysteresis = 2` protects prompt cache hits).
2. **Reasoning-effort mapping (`complexity`)**: configure per-`low`..`ultra` model selection via `[routing.main.complexity]` and `[plugins.config.model-routing.complexity]`.
3. **Cross-model fallbacks**: when the primary model's credential pool drains, walk the configured `fallbacks` chain and switch to the first usable model.
4. **Quota tracking & cooldown (`QuotaTracker`)**: accumulates usage per call, optionally polls provider quota APIs, and issues `CooldownCredential` on exhaustion to trigger cooldown switching and the `QuotaExhausted` event.
5. **`models.dev` background refresh**: refreshes the community model capability catalog on a 24h TTL; cancelled when the plugin unmounts.

## Configuration Example

Configure in `~/.zhuye/config.toml` (legacy `[routing.main]` fields keep working; explicit `[plugins.config.model-routing]` takes precedence):

```toml
[plugins.config.model-routing]
auto_tier = true
hysteresis = 2
fallbacks = ["anthropic/claude-sonnet-4", "openai/gpt-4o"]
quota_tracking = true
models_dev_refresh = true

[plugins.config.model-routing.tiers]
cheap = "openai/gpt-4o-mini"
standard = "openai/gpt-5"
flagship = "anthropic/claude-opus-4"

[plugins.config.model-routing.complexity]
low = "openai/gpt-4o-mini"
high = "anthropic/claude-opus-4"
```

## Enable / Disable

- Enabled by default. To turn off all automatic tiering, cross-model fallbacks, and `models.dev` refresh (back to a plain single-model core):

```bash
zhuye plugin disable model-routing@inline
```

or in `~/.zhuye/config.toml`:

```toml
[plugins]
disabled_plugins = ["model-routing"]
```
