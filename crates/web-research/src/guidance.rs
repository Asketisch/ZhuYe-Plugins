//! 离线现代 Web 平台标准指南库（灵感源自 `pi.dev` 下载榜 #2 `modern-web-guidance`）。

use serde::Serialize;

/// 单条现代 Web 平台最佳实践指南。
#[derive(Debug, Clone, Serialize)]
pub struct GuidanceEntry {
    pub id: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub baseline: &'static str,
    pub keywords: &'static [&'static str],
    pub avoid_legacy: &'static str,
    pub summary: &'static str,
    pub snippet: &'static str,
}

pub const WEB_GUIDES: &[GuidanceEntry] = &[
    GuidanceEntry {
        id: "css-container-queries",
        category: "css-layout",
        title: "使用 CSS Container Queries 替代组件级 media query",
        baseline: "Widely Available",
        keywords: &[
            "css",
            "layout",
            "responsive",
            "container",
            "query",
            "cqi",
            "card",
        ],
        avoid_legacy: "避免为可复用组件硬编码全局 `@media (max-width: ...)` 或 ResizeObserver。",
        summary: "让组件根据父容器宽度而非整个视口尺寸自适应布局。",
        snippet: ".card-host { container-type: inline-size; }\n@container (min-width: 32rem) { .card { grid-template-columns: 1fr 2fr; } }",
    },
    GuidanceEntry {
        id: "css-has-selector",
        category: "css-layout",
        title: "使用 `:has()` 父级/关联选择器减少状态 JS",
        baseline: "Widely Available",
        keywords: &["css", "has", "parent", "selector", "state", "form"],
        avoid_legacy: "避免仅为了给父容器切换 `.has-error` / `.is-checked` 而编写监听 JS。",
        summary: "基于后代状态直接声明父元素或兄弟元素样式。",
        snippet: ".field:has(:user-invalid) { border-color: oklch(0.6 0.22 25); }\n.card:has(> img) { display: grid; }",
    },
    GuidanceEntry {
        id: "css-subgrid",
        category: "css-layout",
        title: "使用 CSS Subgrid 对齐嵌套网格轨道",
        baseline: "Widely Available",
        keywords: &["css", "grid", "subgrid", "layout", "align", "cards"],
        avoid_legacy: "避免硬编码固定高度或复制父级列宽模板。",
        summary: "让子元素继承父 Grid 的行/列轨道，完美对齐多张卡片的标题、正文与按钮行。",
        snippet: ".grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 1rem; }\n.card { display: grid; grid-row: span 3; grid-template-rows: subgrid; }",
    },
    GuidanceEntry {
        id: "css-anchor-positioning",
        category: "css-layout",
        title: "使用 CSS Anchor Positioning 定位浮层与气泡",
        baseline: "Newly Available",
        keywords: &[
            "css", "anchor", "tooltip", "popover", "dropdown", "floating",
        ],
        avoid_legacy: "避免简单 tooltip/菜单一律引入重型 JS 定位库。",
        summary: "声明式将浮层锚定至触发元素，并内置视口翻转回退。",
        snippet: ".btn { anchor-name: --menu-btn; }\n.menu { position: fixed; position-anchor: --menu-btn; top: anchor(bottom); left: anchor(left); position-try-fallbacks: flip-block; }",
    },
    GuidanceEntry {
        id: "css-color-oklch",
        category: "css-visual",
        title: "使用 `oklch()`、`color-mix()` 与 `light-dark()`",
        baseline: "Widely / Newly Available",
        keywords: &[
            "css",
            "color",
            "oklch",
            "theme",
            "dark",
            "color-mix",
            "light-dark",
        ],
        avoid_legacy: "避免手写多套散落的 HSL/RGB 悬停色阶与重复的 prefers-color-scheme 覆盖。",
        summary: "感知均匀色彩空间配合 `color-scheme` 自动切换浅/深色令牌。",
        snippet: ":root { color-scheme: light dark; --accent: light-dark(oklch(0.55 0.2 260), oklch(0.75 0.16 260)); }\n.btn:hover { background: color-mix(in oklch, var(--accent), white 12%); }",
    },
    GuidanceEntry {
        id: "css-text-wrap",
        category: "css-visual",
        title: "使用 `text-wrap: balance` 与 `pretty` 优化排版",
        baseline: "Widely / Newly Available",
        keywords: &[
            "css",
            "typography",
            "text-wrap",
            "balance",
            "pretty",
            "heading",
        ],
        avoid_legacy: "避免在标题中手工插 `<br>` 或 JS 计算换行。",
        summary: "消除孤字与失衡折行，提升标题与长段落可读性。",
        snippet: "h1, h2 { text-wrap: balance; }\np { text-wrap: pretty; }",
    },
    GuidanceEntry {
        id: "css-starting-style",
        category: "ui-motion",
        title: "使用 `@starting-style` 实现顶层元素入/退场动画",
        baseline: "Newly Available",
        keywords: &[
            "css",
            "animation",
            "dialog",
            "popover",
            "starting-style",
            "transition",
            "backdrop",
        ],
        avoid_legacy: "避免靠 `setTimeout` + `requestAnimationFrame` 双帧 hack 给 `display:none` 或 dialog 加动画。",
        summary: "原生支持 `dialog`、`popover` 与 `display` 离散属性平滑过渡。",
        snippet: "dialog { opacity: 0; transition: opacity .2s, display .2s allow-discrete, overlay .2s allow-discrete; }\ndialog[open] { opacity: 1; }\n@starting-style { dialog[open] { opacity: 0; } }",
    },
    GuidanceEntry {
        id: "ui-popover-api",
        category: "ui-components",
        title: "使用原生 Popover API 构建菜单与轻提示",
        baseline: "Widely Available",
        keywords: &[
            "html",
            "popover",
            "menu",
            "tooltip",
            "dropdown",
            "top-layer",
            "dismiss",
        ],
        avoid_legacy: "避免手写 `z-index: 99999` 与全局 click-outside 监听器。",
        summary: "自带 top-layer 渲染、ESC 关闭、轻点击外部收起与无障碍关联。",
        snippet: "<button popovertarget=\"ctx-menu\">操作</button>\n<div id=\"ctx-menu\" popover><ul><li>复制</li></ul></div>",
    },
    GuidanceEntry {
        id: "ui-dialog-element",
        category: "ui-components",
        title: "使用原生 `<dialog>` 模态框与 `showModal()`",
        baseline: "Widely Available",
        keywords: &["html", "dialog", "modal", "backdrop", "focus-trap", "a11y"],
        avoid_legacy: "避免 div 堆叠自造 modal 并手动维护焦点锁与滚动穿透。",
        summary: "浏览器原生提供焦点捕获、背景 `inert`、`::backdrop` 与 Escape 关闭。",
        snippet: "<dialog id=\"confirm\"><form method=\"dialog\"><p>确认？</p><button value=\"ok\">确定</button></form></dialog>",
    },
    GuidanceEntry {
        id: "ui-details-accordion",
        category: "ui-components",
        title: "使用原生 `<details name=\"...\">` 实现互斥手风琴",
        baseline: "Newly Available",
        keywords: &[
            "html",
            "details",
            "summary",
            "accordion",
            "disclosure",
            "zero-js",
        ],
        avoid_legacy: "避免为简单折叠面板引入 JS 状态机。",
        summary: "相同 `name` 属性的 `<details>` 自动互斥展开并原生支持键盘操作。",
        snippet: "<details name=\"faq\" open><summary>问题 1</summary><p>答案 1</p></details>\n<details name=\"faq\"><summary>问题 2</summary><p>答案 2</p></details>",
    },
    GuidanceEntry {
        id: "ui-view-transitions",
        category: "ui-motion",
        title: "使用 View Transitions API 做状态与页面过渡",
        baseline: "Newly Available",
        keywords: &["view-transition", "animation", "spa", "navigation", "mpa"],
        avoid_legacy: "避免复杂双 DOM 副本交叉淡入实现。",
        summary: "用几行代码把状态切换或跨页导航升级为流畅共享元素过渡。",
        snippet: "if (document.startViewTransition) { document.startViewTransition(() => updateDOM()); } else { updateDOM(); }",
    },
    GuidanceEntry {
        id: "forms-user-invalid",
        category: "forms",
        title: "使用 `:user-invalid` / `:user-valid` 做友好表单校验",
        baseline: "Widely Available",
        keywords: &["css", "form", "validation", "user-invalid", "ux", "input"],
        avoid_legacy: "避免页面刚加载就把必填空输入框用 `:invalid` 标红。",
        summary: "仅在用户交互后触发错误态高亮，配合原生 HTML 约束属性零 JS 起步。",
        snippet: "input:user-invalid { border-color: oklch(0.58 0.22 25); }\ninput:user-valid { border-color: oklch(0.6 0.17 150); }",
    },
    GuidanceEntry {
        id: "perf-inp-scheduler",
        category: "performance",
        title: "使用 `scheduler.yield()` 拆解长任务优化 INP",
        baseline: "Progressive Enhancement",
        keywords: &[
            "performance",
            "inp",
            "scheduler",
            "yield",
            "long-task",
            "responsiveness",
        ],
        avoid_legacy: "避免连续同步处理上万条数据阻塞主线程输入响应，或滥用 `setTimeout(0)` 丢失优先级。",
        summary: "在重计算循环中主动让出主线程让浏览器优先绘制用户输入。",
        snippet: "if (globalThis.scheduler?.yield) { await scheduler.yield(); } else { await new Promise(r => setTimeout(r, 0)); }",
    },
    GuidanceEntry {
        id: "perf-content-visibility",
        category: "performance",
        title: "使用 `content-visibility: auto` 延迟渲染视口外区块",
        baseline: "Widely Available",
        keywords: &[
            "performance",
            "rendering",
            "content-visibility",
            "long-list",
            "css",
        ],
        avoid_legacy: "避免对超长静态文档或日志列表一次性全量 layout/paint。",
        summary: "跳过屏外重型区块布局与绘制，配合 `contain-intrinsic-size` 稳定滚动条。",
        snippet: ".section { content-visibility: auto; contain-intrinsic-size: auto 480px; }",
    },
    GuidanceEntry {
        id: "js-fetch-abort-streams",
        category: "javascript",
        title: "使用 `AbortSignal.timeout()` 与 `AbortSignal.any()`",
        baseline: "Widely Available",
        keywords: &[
            "javascript",
            "fetch",
            "abort",
            "timeout",
            "cancel",
            "streams",
        ],
        avoid_legacy: "避免每次手写 `setTimeout(() => controller.abort(), ...)` 并忘记 `clearTimeout`。",
        summary: "组合用户取消信号与超时信号，防止悬挂请求与内存泄漏。",
        snippet: "const res = await fetch(url, { signal: AbortSignal.any([userCtrl.signal, AbortSignal.timeout(10_000)]) });",
    },
    GuidanceEntry {
        id: "js-modern-collections",
        category: "javascript",
        title: "使用 `Object.groupBy`、`toSorted` 与 `Promise.withResolvers`",
        baseline: "Widely / Newly Available",
        keywords: &[
            "javascript",
            "es2024",
            "groupby",
            "tosorted",
            "immutable",
            "promise",
        ],
        avoid_legacy: "避免为了 groupBy 或不修改原数组排序引入 lodash 或 `[...arr].sort()`。",
        summary: "原生标准 API 更简洁、可读且避免意外原地变异 bug。",
        snippet: "const byStatus = Object.groupBy(tasks, t => t.status);\nconst ordered = tasks.toSorted((a, b) => a.rank - b.rank);",
    },
    GuidanceEntry {
        id: "a11y-focus-inert",
        category: "accessibility",
        title: "无障碍必配：`inert`、`:focus-visible` 与减弱动态偏好",
        baseline: "Widely Available",
        keywords: &[
            "a11y",
            "accessibility",
            "inert",
            "focus-visible",
            "reduced-motion",
            "keyboard",
        ],
        avoid_legacy: "避免 `outline: none` 吞掉键盘焦点，或用 `pointer-events: none` 替代 `inert`。",
        summary: "确保键盘用户、读屏器与前庭敏感用户均获得一致可操作体验。",
        snippet: ":focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }\n@media (prefers-reduced-motion: reduce) { * { animation-duration: 0.01ms !important; transition-duration: 0.01ms !important; } }",
    },
    GuidanceEntry {
        id: "security-csp-headers",
        category: "security",
        title: "现代 Web 安全基线：严格 CSP Nonce 与外链隔离",
        baseline: "Best Practice",
        keywords: &[
            "security",
            "csp",
            "xss",
            "trusted-types",
            "samesite",
            "sri",
            "headers",
        ],
        avoid_legacy: "避免在 CSP 中放开 `'unsafe-inline'` / `'unsafe-eval'` 或用 `innerHTML` 拼接不可信文本。",
        summary: "最小权限内容安全策略叠加安全 Cookie 与文本节点渲染，阻断常见 XSS。",
        snippet: "Content-Security-Policy: default-src 'self'; script-src 'nonce-<random>' 'strict-dynamic'; object-src 'none'; base-uri 'none';",
    },
];

/// 按关键词检索现代 Web 最佳实践指南。
pub fn search_guides(
    query: &str,
    category: Option<&str>,
    limit: usize,
) -> Vec<&'static GuidanceEntry> {
    let q_terms: Vec<String> = query
        .split_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let cat_filter = category.map(|s| s.trim().to_ascii_lowercase());

    let mut scored: Vec<(usize, &'static GuidanceEntry)> = Vec::new();
    for g in WEB_GUIDES {
        if let Some(ref c) = cat_filter
            && !c.is_empty()
            && g.category != c
        {
            continue;
        }
        if q_terms.is_empty() {
            scored.push((1, g));
            continue;
        }
        let hay = format!(
            "{} {} {} {}",
            g.id,
            g.title,
            g.summary,
            g.keywords.join(" ")
        )
        .to_ascii_lowercase();
        let mut score = 0usize;
        for t in &q_terms {
            if g.id.contains(t.as_str()) {
                score += 5;
            }
            if g.keywords.iter().any(|k| k.contains(t.as_str())) {
                score += 3;
            }
            if hay.contains(t.as_str()) {
                score += 1;
            }
        }
        if score > 0 {
            scored.push((score, g));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(b.1.id)));
    scored
        .into_iter()
        .take(limit.clamp(1, 20))
        .map(|(_, g)| g)
        .collect()
}

/// 按 ID 获取单条指南详情。
pub fn get_guide(id: &str) -> Option<&'static GuidanceEntry> {
    let needle = id.trim().to_ascii_lowercase();
    WEB_GUIDES.iter().find(|g| g.id == needle)
}
