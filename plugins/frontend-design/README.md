# frontend-design —— 对标 frontend-design / ui-taste / web-design-guidelines 的界面设计插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标高下载量的 `anthropics/frontend-design`、`ui-taste` 与 `web-design-guidelines`：动手之前先把设计意图存成**可对照的设计计划**，写完之后用 `design_audit` 机械地核对实现——可访问性缺陷、文字对比度、模板化「AI 味」信号与设计令牌失控。规则全部是确定性的静态分析，不调用模型、不联网。纯 Rust，不依赖任何语言运行时。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `frontend-design-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/frontend-design-v0.1.0/zhuye-plugin-frontend-design-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_frontend_design_plugin.sh
zhuye plugin install plugins/frontend-design --scope user
zhuye plugin enable frontend-design@inline
```

## 它做什么

- **设计计划**：`design_plan` 把调色板、字体、原则与自审存到工作区的 `.zhuye/design/plans/<id>.json`。调色板按角色命名，文字色与底色成对命名时会被自动配对检查对比度。自审必须写齐「最可能怎么落俗」与「为此改了什么」两段，计划才从 draft 变成 reviewed。
- **界面审计**：`design_audit` 对 HTML / JSX / Vue / Svelte / Astro 与 CSS / SCSS / LESS（含 `<style>` 块与内联 `style`）跑 28 条规则，分五组：
  - `a11y`（缺 `alt`、按钮 / 链接没有可读名字、表单控件没有标签、新窗口链接缺 `rel`、去掉焦点轮廓却没有替代、动效不响应 `prefers-reduced-motion`、正的 `tabindex`、缺 `lang` 与 viewport、标题跳级）
  - `contrast`（同一规则里的文字色与底色，以及按命名配对的自定义属性；`var()` 顺着定义解析；低于 3.0 记 error，低于 4.5 记 warn）
  - `tells`（暖米白配陶土橙、带灰的黑、默认 Tailwind 蓝、全大写小标题、间隔点元信息、箭头号召语、同套圆角阴影的卡片、多处渐变、emoji 当图标——全部是 info，提示「像模板」而不是「有错」）
  - `tokens`（间距不在 4px 网格、肉眼分不出差别的重复颜色、字号超过 8 种、具名字体超过 3 个、圆角超过 6 种）
  - `plan`（用了计划调色板以外的颜色、计划以外的字体；不指定 `plan` 时对照最近更新的一份）
- **对比度计算**：`design_contrast` 按 WCAG 给出倍率与 AA / AAA 判定（正文与大字号），不达标时给一个最接近的达标色。
- **令牌盘点**：`design_tokens` 把同一颜色的不同写法合并成一项（`#333`、`#333333`、`rgb(51,51,51)` 算一种写法三处），列出间距、圆角、字号、字体与失控信号。
- **有界输出**：发现列表同时受 `max_findings`（最多 500）与约 88 KiB 的字节预算约束，超出时 `truncated` 为 true；被跳过的文件最多列 50 个，其余计入 `skipped_more`。

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `design_rules` | 是 | 规则目录：id、分组、严重级别与一句话说明 |
| `design_contrast` | 是 | 成对计算文字色 / 背景色的 WCAG 对比度，判定 AA / AAA 并给出达标色 |
| `design_tokens` | 是 | 盘点颜色、间距、圆角、字号、字体与失控信号；各列表有条数上限 |
| `design_audit` | 是 | 审计界面代码：可访问性、对比度、模板化信号、令牌失控，并可对照设计计划 |
| `design_plan` | 写 | 保存 / 读取 / 列出 / 删除设计计划；只写工作区内的 `.zhuye/design/plans/` |

## 已知限制

- **只做静态分析**：读不到渲染结果，也不解析 CSS-in-JS 对象、Tailwind 工具类与运行时才算出来的样式；层叠与继承不参与计算，对比度只看同一条规则里或按命名配对的颜色。
- **可访问性检查是近似**：会渲染文字的子组件看不出来，所以 `<button><Icon /></button>` 会被报成没有可读名字——确认组件确实不渲染文字后再处理。
- **`tells` 是启发式提示**：一套有意为之的米白配陶土橙品牌色同样会被点名；把它们当作「请确认是有意的」，而不是缺陷清单。
- **半透明色按白底折算**：`rgba` 的透明度会先压到白色背景上再比较。
- **审计会自动对照最近更新的计划**：项目里留着旧计划时，新页面会被旧调色板衡量；显式传 `plan` 或删掉旧计划。
- **只审指定类型**：`html` / `htm` / `xhtml` / `vue` / `svelte` / `astro`、`jsx` / `tsx`、`css` / `scss` / `less` / `pcss` / `postcss`；普通 `.js` / `.ts` 不审。
- **`exclude_globs` 命中的路径与压缩产物不审**：以 `/**` 结尾的规则会整个目录跳过；`*.min.*` 与图片、字体等二进制资源会列在 `skipped` 里。
