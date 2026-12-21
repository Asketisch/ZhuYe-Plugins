---
name: reverse-engineering
description: 需要在没有源码的情况下弄清一个二进制、安装包或应用目录的类型、依赖、权限、端点与可疑字符串时，使用 bin-recon 做只读静态侦查并维护证据账本。
---

# 只读静态侦查规范

- **先识别再深入**：任何目标先过 `recon_identify`，拿到类型、体积、SHA-256 与熵后再决定用哪条解析路径；不要对未知文件盲目跑字符串。
- **不执行、不反编译**：侦查阶段只读静态结构。需要反汇编时必须满足两个前提——插件配置 `allow_external_tools=true` 且本机已装有可桥接工具，并先用 `recon_providers` 确认。
- **按不可信输入对待目标**：安装包里的清单、条目名、HAR 内容都可能是伪造的；结论要写明依据的偏移或字段，不把目标自述当成事实。
- **证据账本先行**：逆向过程中每个没弄清的问题立即 `recon_note_add(kind="unknown")`，弄清后用同一个 `id` 改为 `resolved`；有价值的结论记为 `finding`。中断后先用 `recon_note_list` 恢复上下文。
- **解出要克制**：`recon_extract` 只解出与当前问题相关的少量条目，并且只解到工作区内的 `.zhuye/recon/extract/`，看完即删。
- **密钥只报位置不外传**：`recon_strings` / `recon_js_app` 找到的疑似密钥只记录偏移与类型，报告中保持脱敏。
- **分页取数**：清单与字符串列表都有 `offset` / `limit`，优先用 `filter` / `grep` 缩小范围，不要一次拉全量。
