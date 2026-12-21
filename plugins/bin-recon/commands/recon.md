---
description: 对一个二进制、安装包或应用目录做只读静态侦查（识别类型 → 解析清单 → 提取字符串 → 记录证据）
---

使用 `bin-recon` 对目标交付物做无源码静态侦查。全程只读，不执行目标、不反编译：

1. 先调用 `recon_identify` 确认类型、体积、SHA-256、熵与内嵌签名；体积异常大或熵极高时优先怀疑加壳 / 加密负载。
2. 按类型选下一步：
   - 原生可执行文件（ELF / PE / Mach-O / WASM）→ `recon_native`（`detail` 取 `sections` / `imports` / `exports` / `needed` 等列表）
   - APK / IPA / JAR / ZIP / Electron ASAR → `recon_container`，再用 `recon_manifest` 读应用清单
   - JS / Electron 目录 → `recon_js_app`
   - HAR 抓包 → `recon_har`
3. 用 `recon_strings` 加 `grep` 定位端点、密钥、内部域名、调试开关；需要细看个别条目时用 `recon_extract` 解出到工作区沙箱。
4. 每遇到一个无法确认的点就调用 `recon_note_add`（`kind="unknown"`）记入证据账本；结论写成 `kind="finding"`，用 `id` 把未知项改为 `resolved`。
5. 只有插件配置 `allow_external_tools=true` 且本机装有工具时，才用 `recon_disasm` 反汇编一小段；先用 `recon_providers` 看哪些可用。
