# desktop-locales

面向 **ZhuYe-Desktop** 的 Tier 0 社区多语言包（零代码执行、运行时覆盖、无侵入主包体积）。

## 包含语言（3 套）

| BCP-47 代码 | 显示名称 | 说明 |
|---|---|---|
| `zh-TW` | 繁體中文 | 覆盖 `common.*` / `nav.*` / `settings.*` / `sidebar.*` / `dock.*` / `palette.*` 真实 UI 键 |
| `ja` | 日本語 | 同上高频界面键 |
| `ko` | 한국어 | 同上高频界面键 |

## 权限与安全

- 仅申请最低风险权限 `locale_overlay`。
- 不包含任何可执行二进制或 WASM 组件。
