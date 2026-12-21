//! 规则目录与「发现」结构，以及样式层面的规则：文字对比度、模板化信号、与设计计划的对照。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;

use crate::color::{Rgba, color_distance, contrast_ratio, extract_colors, parse_color};
use crate::css;
use crate::markup::Markup;
use crate::plan::DesignPlan;

/// 一条规则的静态说明。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Rule {
    pub id: &'static str,
    pub group: &'static str,
    pub severity: &'static str,
    pub summary: &'static str,
}

/// 规则分组；`design_audit` 的 `groups` 参数只认这些值。
pub const GROUPS: &[&str] = &["a11y", "contrast", "tells", "tokens", "plan"];

macro_rules! rule {
    ($const:ident, $group:literal, $severity:literal, $id:literal, $summary:literal) => {
        pub const $const: Rule = Rule {
            id: $id,
            group: $group,
            severity: $severity,
            summary: $summary,
        };
    };
}

rule!(IMG_ALT, "a11y", "error", "img-alt", "`<img>` 没有写 `alt`");
rule!(
    BUTTON_NAME,
    "a11y",
    "error",
    "button-name",
    "按钮没有可读名字（图标按钮缺 `aria-label`）"
);
rule!(
    INPUT_LABEL,
    "a11y",
    "error",
    "input-label",
    "表单控件没有关联的标签"
);
rule!(LINK_NAME, "a11y", "error", "link-name", "链接没有可读名字");
rule!(
    BLANK_WITHOUT_REL,
    "a11y",
    "warn",
    "blank-without-rel",
    "新窗口链接没有 `rel=\"noopener\"`"
);
rule!(
    FOCUS_OUTLINE,
    "a11y",
    "error",
    "focus-outline",
    "去掉了 `:focus` 轮廓却没有替代的焦点样式"
);
rule!(
    REDUCED_MOTION,
    "a11y",
    "warn",
    "reduced-motion",
    "有动效但没有响应 `prefers-reduced-motion`"
);
rule!(
    POSITIVE_TABINDEX,
    "a11y",
    "warn",
    "positive-tabindex",
    "`tabindex` 大于 0，打乱键盘焦点顺序"
);
rule!(
    HTML_LANG,
    "a11y",
    "error",
    "html-lang",
    "`<html>` 没有写 `lang`"
);
rule!(
    VIEWPORT_META,
    "a11y",
    "warn",
    "viewport-meta",
    "页面没有 `<meta name=\"viewport\">`"
);
rule!(
    HEADING_ORDER,
    "a11y",
    "warn",
    "heading-order",
    "标题层级跳级"
);
rule!(
    CONTRAST,
    "contrast",
    "warn",
    "contrast",
    "文字色与背景色的对比度低于 WCAG AA"
);
rule!(
    CREAM_TERRACOTTA,
    "tells",
    "info",
    "cream-terracotta",
    "暖米白配陶土橙的模板化配色"
);
rule!(
    TINTED_BLACK,
    "tells",
    "info",
    "tinted-black",
    "文字用「带一点灰的黑」而不是纯黑"
);
rule!(
    ALL_CAPS_EYEBROW,
    "tells",
    "info",
    "all-caps-eyebrow",
    "全大写小字加宽字距的小标题"
);
rule!(
    MIDDLE_DOT_META,
    "tells",
    "info",
    "middle-dot-meta",
    "用间隔点串联的元信息文案"
);
rule!(
    ARROW_CTA,
    "tells",
    "info",
    "arrow-cta",
    "以箭头结尾的号召性用语"
);
rule!(
    CARD_KIT,
    "tells",
    "info",
    "card-kit",
    "一组卡片共用同一套圆角与阴影"
);
rule!(
    GRADIENT_WASH,
    "tells",
    "info",
    "gradient-wash",
    "多处渐变背景"
);
rule!(EMOJI_ICON, "tells", "info", "emoji-icon", "用 emoji 当图标");
rule!(
    DEFAULT_BLUE,
    "tells",
    "info",
    "default-blue",
    "默认的 Tailwind 蓝作主色"
);
rule!(
    OFF_SCALE_SPACING,
    "tokens",
    "info",
    "off-scale-spacing",
    "间距值不在 4px 网格上"
);
rule!(
    NEAR_DUPLICATE_COLORS,
    "tokens",
    "warn",
    "near-duplicate-colors",
    "肉眼分不出差别的重复颜色"
);
rule!(
    TYPE_SCALE_EXPLOSION,
    "tokens",
    "warn",
    "type-scale-explosion",
    "字号种数超过 8 种"
);
rule!(
    FONT_COUNT,
    "tokens",
    "warn",
    "font-count",
    "具名字体超过 3 个"
);
rule!(
    RADIUS_ZOO,
    "tokens",
    "info",
    "radius-zoo",
    "圆角种数超过 6 种"
);
rule!(
    OFF_PALETTE,
    "plan",
    "warn",
    "off-palette",
    "用了设计计划调色板以外的颜色"
);
rule!(
    OFF_TYPE,
    "plan",
    "info",
    "off-type",
    "用了设计计划以外的字体"
);

pub static RULES: &[Rule] = &[
    IMG_ALT,
    BUTTON_NAME,
    INPUT_LABEL,
    LINK_NAME,
    BLANK_WITHOUT_REL,
    FOCUS_OUTLINE,
    REDUCED_MOTION,
    POSITIVE_TABINDEX,
    HTML_LANG,
    VIEWPORT_META,
    HEADING_ORDER,
    CONTRAST,
    CREAM_TERRACOTTA,
    TINTED_BLACK,
    ALL_CAPS_EYEBROW,
    MIDDLE_DOT_META,
    ARROW_CTA,
    CARD_KIT,
    GRADIENT_WASH,
    EMOJI_ICON,
    DEFAULT_BLUE,
    OFF_SCALE_SPACING,
    NEAR_DUPLICATE_COLORS,
    TYPE_SCALE_EXPLOSION,
    FONT_COUNT,
    RADIUS_ZOO,
    OFF_PALETTE,
    OFF_TYPE,
];

pub fn rule_catalog() -> &'static [Rule] {
    RULES
}

/// 一条审计发现。
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub rule: &'static str,
    pub group: &'static str,
    pub severity: &'static str,
    pub path: String,
    pub line: usize,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
}

impl Finding {
    pub fn at(rule: &'static Rule, path: &str, line: usize, message: impl Into<String>) -> Self {
        Self {
            rule: rule.id,
            group: rule.group,
            severity: rule.severity,
            path: path.to_string(),
            line,
            message: message.into(),
            hint: None,
            ratio: None,
            foreground: None,
            background: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// 同一条规则在不同情况下严重级别不同（例如对比度按倍率分级）。
    pub fn with_severity(mut self, severity: &'static str) -> Self {
        self.severity = severity;
        self
    }

    pub fn with_contrast(mut self, ratio: f64, foreground: Rgba, background: Rgba) -> Self {
        self.ratio = Some((ratio * 100.0).round() / 100.0);
        self.foreground = Some(foreground.hex());
        self.background = Some(background.hex());
        self
    }
}

/// 一个读进来的文件：解析后的样式规则与标记结构。
pub struct Source<'a> {
    /// 相对工作区的路径。
    pub path: String,
    pub css: Vec<css::Rule>,
    pub markup: Markup<'a>,
}

/// 一处颜色字面量：在哪个文件哪一行、属于哪条属性、写的是什么。
#[derive(Debug, Clone)]
pub struct ColorSite<'a> {
    pub path: &'a str,
    pub line: usize,
    pub property: String,
    pub raw: &'a str,
    pub color: Rgba,
    /// 整条属性的值只有这一个颜色（不是渐变或阴影里的一个色标）。
    pub solid: bool,
}

/// 这些属性的值里出现十六进制样子的片段也不是颜色。
const NON_COLOR_PROPS: &[&str] = &[
    "content",
    "font-family",
    "src",
    "animation",
    "animation-name",
    "grid-template-areas",
    "will-change",
];

pub fn collect_sites<'a>(sources: &'a [Source<'a>]) -> Vec<ColorSite<'a>> {
    let mut sites = Vec::new();
    for source in sources {
        for rule in &source.css {
            for declaration in &rule.declarations {
                if NON_COLOR_PROPS.contains(&declaration.property.as_str()) {
                    continue;
                }
                let solid = declaration.colors.len() == 1 && declaration.solid.is_some();
                for (range, color) in &declaration.colors {
                    sites.push(ColorSite {
                        path: source.path.as_str(),
                        line: declaration.line,
                        property: declaration.property.clone(),
                        raw: &declaration.value[range.clone()],
                        color: *color,
                        solid,
                    });
                }
            }
        }
    }
    sites
}

/// 自定义属性表（后定义的生效），用来把 `var(--x)` 解析成实际颜色。
pub struct Vars<'a> {
    values: HashMap<&'a str, &'a str>,
}

impl<'a> Vars<'a> {
    pub fn build(sources: &'a [Source<'a>]) -> Self {
        let mut values = HashMap::new();
        for source in sources {
            for rule in &source.css {
                for declaration in &rule.declarations {
                    if let Some(name) = custom_prop_name(&declaration.property) {
                        values.insert(name, declaration.value.as_str());
                    }
                }
            }
        }
        Self { values }
    }

    /// 把一个值解析成颜色；`var(--x)` 顺着定义表找下去，最多嵌套 `depth` 层。
    pub fn resolve(&self, value: &str, depth: u8) -> Option<Rgba> {
        if let Some(color) = parse_color(value) {
            return Some(color);
        }
        if depth == 0 {
            return None;
        }
        let inner = value.strip_prefix("var(")?.strip_suffix(')')?.trim();
        let (name, fallback) = match inner.find(',') {
            Some(at) => (inner[..at].trim(), Some(inner[at + 1..].trim())),
            None => (inner, None),
        };
        if let Some(defined) = self.values.get(name)
            && let Some(color) = self.resolve(defined, depth - 1)
        {
            return Some(color);
        }
        fallback.and_then(|value| self.resolve(value, depth - 1))
    }
}

/// `--ink` → `ink`，`$primary` → `primary`；普通属性返回 `None`。
pub fn custom_prop_name(property: &str) -> Option<&str> {
    property
        .strip_prefix("--")
        .or_else(|| property.strip_prefix('$').filter(|name| !name.is_empty()))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum TokenRole {
    Text,
    Background,
    Other,
}

const TEXT_WORDS: &[&str] = &[
    "ink",
    "text",
    "fg",
    "foreground",
    "font",
    "label",
    "caption",
];
const BG_WORDS: &[&str] = &[
    "paper",
    "bg",
    "background",
    "surface",
    "base",
    "canvas",
    "backdrop",
];

/// 按命名惯例判断一个自定义属性是「文字色」还是「底色」，并给出它们配对用的键：
/// 去掉角色词之后剩下的部分相同，就算一对（`--text` / `--bg`，`--text-muted` / `--bg-muted`）。
fn token_role(name: &str) -> (TokenRole, String) {
    let normalized = name.to_ascii_lowercase().replace('_', "-");
    let segments: Vec<&str> = normalized
        .split('-')
        .filter(|segment| !segment.is_empty())
        .collect();
    // `--on-accent`、`--on-surface` 这类写法：后面那段就是它压在哪个底色上
    if segments.first() == Some(&"on") && segments.len() >= 2 {
        return (TokenRole::Text, segments[1..].join("-"));
    }
    let is_text = segments.iter().any(|segment| TEXT_WORDS.contains(segment));
    let is_bg = segments.iter().any(|segment| BG_WORDS.contains(segment));
    let (role, words) = match (is_text, is_bg) {
        (true, false) => (TokenRole::Text, TEXT_WORDS),
        (false, true) => (TokenRole::Background, BG_WORDS),
        _ => return (TokenRole::Other, normalized),
    };
    let key = segments
        .iter()
        .filter(|segment| !words.contains(segment))
        .copied()
        .collect::<Vec<_>>()
        .join("-");
    (role, key)
}

/// 文字对比度：同一规则里的 `color` 与 `background`，以及按命名配对的自定义属性。
pub fn audit_contrast(
    sources: &[Source<'_>],
    sites: &[ColorSite<'_>],
    findings: &mut Vec<Finding>,
) {
    let vars = Vars::build(sources);
    let mut reported = BTreeSet::new();
    for source in sources {
        for rule in &source.css {
            let Some(text) = rule.get("color") else {
                continue;
            };
            let Some(foreground) = vars.resolve(&text.value, 4) else {
                continue;
            };
            let Some(background) = rule
                .get("background-color")
                .or_else(|| rule.get("background"))
                .and_then(|declaration| vars.resolve(&declaration.value, 4))
            else {
                continue;
            };
            report_contrast(
                &source.path,
                text.line,
                foreground,
                background,
                &mut reported,
                findings,
            );
        }
    }

    let mut groups: BTreeMap<String, Vec<(usize, TokenRole)>> = BTreeMap::new();
    for (index, site) in sites.iter().enumerate() {
        if !site.solid {
            continue;
        }
        let Some(name) = custom_prop_name(&site.property) else {
            continue;
        };
        let (role, key) = token_role(name);
        groups.entry(key).or_default().push((index, role));
    }
    for entries in groups.into_values() {
        for &(text, role) in &entries {
            if role != TokenRole::Text {
                continue;
            }
            let siblings = |wanted: TokenRole| -> Vec<usize> {
                entries
                    .iter()
                    .filter(|&&(other, sibling)| other != text && sibling == wanted)
                    .map(|&(other, _)| other)
                    .collect()
            };
            // 先找写成「底色」的同键属性；没有的话，任何同键的非文字属性都可能是它的底色
            // （`--on-accent` 配 `--accent`）
            let mut backgrounds = siblings(TokenRole::Background);
            if backgrounds.is_empty() {
                backgrounds = siblings(TokenRole::Other);
            }
            for background in backgrounds {
                report_contrast(
                    sites[text].path,
                    sites[text].line,
                    sites[text].color,
                    sites[background].color,
                    &mut reported,
                    findings,
                );
            }
        }
    }
}

fn report_contrast(
    path: &str,
    line: usize,
    foreground: Rgba,
    background: Rgba,
    reported: &mut BTreeSet<(String, usize, String, String)>,
    findings: &mut Vec<Finding>,
) {
    let ratio = contrast_ratio(foreground, background);
    if ratio >= 4.5
        || !reported.insert((path.to_string(), line, foreground.hex(), background.hex()))
    {
        return;
    }
    let (severity, level) = if ratio < 3.0 {
        ("error", "连大字号要求的 3.0 都不到")
    } else {
        ("warn", "正文要求的 4.5 不达标")
    };
    findings.push(
        Finding::at(
            &CONTRAST,
            path,
            line,
            format!(
                "文字色 {} 在背景 {} 上的对比度是 {ratio:.2}，{level}",
                foreground.hex(),
                background.hex()
            ),
        )
        .with_severity(severity)
        .with_hint("把这对颜色交给 design_contrast 可以直接拿到达标的近似色")
        .with_contrast(ratio, foreground, background),
    );
}

/// 样式层面的可访问性：去掉的焦点轮廓要有替代，动效要响应「减弱动态效果」。
pub fn audit_css_a11y(sources: &[Source<'_>], findings: &mut Vec<Finding>) {
    let mut removed: Vec<(&str, usize)> = Vec::new();
    let mut replaced = false;
    let mut reduced_motion = false;
    let mut first_motion: Option<(&str, usize)> = None;
    for source in sources {
        for rule in &source.css {
            let selector = rule.selector.to_ascii_lowercase();
            // `:focus:not(:focus-visible) { outline: none }` 是只对鼠标用户去掉轮廓的推荐写法，不算缺陷
            let focus = selector.contains(":focus") && !selector.contains(":not(:focus-visible)");
            if rule.parents.iter().any(|parent| {
                parent
                    .to_ascii_lowercase()
                    .contains("prefers-reduced-motion")
            }) {
                reduced_motion = true;
            }
            for declaration in &rule.declarations {
                if focus && declaration.is("outline") && is_none(&declaration.value) {
                    removed.push((source.path.as_str(), declaration.line));
                }
                let gives_focus_style = declaration.is("outline") || declaration.is("box-shadow");
                if focus && gives_focus_style && !is_none(&declaration.value) {
                    replaced = true;
                }
                let motion = matches!(
                    declaration.property.as_str(),
                    "transition" | "animation" | "scroll-behavior"
                ) || declaration.property.starts_with("transition-")
                    || declaration.property.starts_with("animation-");
                if motion && !is_none(&declaration.value) {
                    first_motion = first_motion.or(Some((source.path.as_str(), declaration.line)));
                }
            }
        }
    }
    if !replaced {
        for (path, line) in removed {
            findings.push(
                Finding::at(
                    &FOCUS_OUTLINE,
                    path,
                    line,
                    "去掉了 :focus 的轮廓，但没有任何规则给键盘焦点补上可见样式",
                )
                .with_hint("用 :focus-visible 写一个明确的焦点样式（outline 或 box-shadow）"),
            );
        }
    }
    if let Some((path, line)) = first_motion
        && !reduced_motion
    {
        findings.push(
            Finding::at(
                &REDUCED_MOTION,
                path,
                line,
                "页面有过渡 / 动画，但没有响应 prefers-reduced-motion",
            )
            .with_hint("加一段 @media (prefers-reduced-motion: reduce) 把动效关掉或缩短"),
        );
    }
}

/// 模板化信号：样式层面的写法，以及配色层面的「一眼眼熟」组合。
pub fn audit_tells(sources: &[Source<'_>], sites: &[ColorSite<'_>], findings: &mut Vec<Finding>) {
    audit_markup_tells(sources, findings);
    audit_css_tells(sources, findings);
    audit_color_tells(sites, findings);
}

/// 常见的「文字 →」式箭头。
const ARROWS: &[&str] = &["→", "›", "»", "⟶", "->", "=>"];

/// 标记层面的模板化信号：箭头号召语、emoji 当图标、间隔点元信息。
fn audit_markup_tells(sources: &[Source<'_>], findings: &mut Vec<Finding>) {
    for source in sources {
        let elements = &source.markup.elements;
        for element in elements {
            let is_link = element.is("a") && element.attr("href").is_some();
            let is_button = element.is("button") || element.role_is("button");
            let is_heading = is_heading(element);
            if element.hidden || !(is_link || is_button || is_heading) {
                continue;
            }
            if (is_link || is_button)
                && ARROWS
                    .iter()
                    .any(|arrow| element.text.trim_end().ends_with(arrow))
            {
                findings.push(
                    Finding::at(
                        &ARROW_CTA,
                        &source.path,
                        element.line,
                        "以箭头结尾的号召性用语（「Get started →」）",
                    )
                    .with_hint("按钮文字直接说要做什么，箭头交给图标的位置"),
                );
            }
            if starts_with_emoji(&element.text) {
                findings.push(
                    Finding::at(
                        &EMOJI_ICON,
                        &source.path,
                        element.line,
                        format!("用 emoji 开头当图标：{}", clip(&element.text)),
                    )
                    .with_hint("图标用同一套图标库，emoji 在不同系统上长得不一样"),
                );
            }
        }
        for text in &source.markup.texts {
            if text.text.chars().count() <= 60 && text.text.matches(['·', '•']).count() >= 2 {
                findings.push(
                    Finding::at(
                        &MIDDLE_DOT_META,
                        &source.path,
                        text.line,
                        format!("用间隔点串联的元信息文案：{}", clip(&text.text)),
                    )
                    .with_hint("元信息分开写或用真正的分隔符"),
                );
            }
        }
    }
}

fn is_heading(element: &crate::markup::Element<'_>) -> bool {
    matches!(element.name.as_bytes(), [b'h' | b'H', b'1'..=b'6'])
}

fn starts_with_emoji(text: &str) -> bool {
    text.chars().next().is_some_and(
        |first| matches!(first as u32, 0x1F300..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF),
    )
}

fn clip(text: &str) -> String {
    text.chars().take(40).collect()
}

fn audit_css_tells(sources: &[Source<'_>], findings: &mut Vec<Finding>) {
    let mut eyebrow: Option<(&str, usize)> = None;
    let mut eyebrow_count = 0usize;
    // 同一套「圆角 + 阴影」出现在多少条规则里
    let mut kits: BTreeMap<(String, String), (usize, &str, usize)> = BTreeMap::new();
    let mut gradients: Vec<(&str, usize)> = Vec::new();
    for source in sources {
        for rule in &source.css {
            if rule
                .get("text-transform")
                .is_some_and(|declaration| declaration.value.eq_ignore_ascii_case("uppercase"))
            {
                let small = rule
                    .get("font-size")
                    .and_then(|declaration| font_size_px(&declaration.value))
                    .is_some_and(|px| px <= 13.0);
                let spaced = rule
                    .get("letter-spacing")
                    .and_then(|declaration| spacing_em(&declaration.value))
                    .is_some_and(|em| em >= 0.04);
                if small || spaced {
                    eyebrow_count += 1;
                    eyebrow = eyebrow.or(Some((source.path.as_str(), rule.line)));
                }
            }
            if let (Some(radius), Some(shadow)) =
                (rule.get("border-radius"), rule.get("box-shadow"))
                && !is_none(&shadow.value)
            {
                let kit = kits
                    .entry((canonical(&radius.value), canonical(&shadow.value)))
                    .or_insert((0, source.path.as_str(), rule.line));
                kit.0 += 1;
            }
            if let Some(background) = rule
                .get("background")
                .or_else(|| rule.get("background-image"))
                && background.value.contains("gradient(")
            {
                gradients.push((source.path.as_str(), background.line));
            }
        }
    }
    if let Some((path, line)) = eyebrow
        && eyebrow_count >= 2
    {
        findings.push(
            Finding::at(
                &ALL_CAPS_EYEBROW,
                path,
                line,
                format!("{eyebrow_count} 条规则用「全大写 + 小字号或加宽字距」做小标题，是最常见的模板化写法之一"),
            )
            .with_hint("小标题保留正常大小写，用字重或颜色拉开层级"),
        );
    }
    for (count, path, line) in kits.into_values() {
        if count >= 3 {
            findings.push(
                Finding::at(
                    &CARD_KIT,
                    path,
                    line,
                    format!("{count} 条规则共用同一套圆角与阴影，整页都会长成同一种卡片"),
                )
                .with_hint("按层级区分表面：只有浮层才需要阴影，分组用间距或分隔线"),
            );
        }
    }
    if let Some(&(path, line)) = gradients.first()
        && gradients.len() >= 2
    {
        findings.push(
            Finding::at(
                &GRADIENT_WASH,
                path,
                line,
                format!("{} 处渐变背景；渐变一多页面就像同一个模板", gradients.len()),
            )
            .with_hint("大面积用纯色，渐变只留一处做重点"),
        );
    }
}

const TERRACOTTA: [Rgba; 3] = [
    Rgba::opaque(0xd9, 0x77, 0x57),
    Rgba::opaque(0xc9, 0x64, 0x42),
    Rgba::opaque(0xcc, 0x78, 0x5c),
];
const DEFAULT_BLUES: [Rgba; 2] = [
    Rgba::opaque(0x3b, 0x82, 0xf6),
    Rgba::opaque(0x25, 0x63, 0xeb),
];

fn near(color: Rgba, centers: &[Rgba], radius: f64) -> bool {
    centers
        .iter()
        .any(|center| color_distance(color, *center) <= radius)
}

fn is_cream(color: Rgba) -> bool {
    (232..=252).contains(&color.r)
        && color.r > color.g
        && color.g > color.b
        && (8..=30).contains(&(color.r - color.b))
}

fn is_tinted_black(color: Rgba) -> bool {
    let spread = u8::max(color.r, color.g.max(color.b)) - u8::min(color.r, color.g.min(color.b));
    let luminance = color.relative_luminance();
    (0.002..=0.02).contains(&luminance) && spread <= 14
}

/// 属性名里的某一段命中关键词（`--color-bg-muted` 里有 `bg`）。
fn name_has(property: &str, words: &[&str]) -> bool {
    property
        .split(['-', '_'])
        .any(|segment| words.contains(&segment))
}

fn is_background_prop(property: &str) -> bool {
    matches!(property, "background" | "background-color")
        || (custom_prop_name(property).is_some() && name_has(property, BG_WORDS))
}

fn is_text_prop(property: &str) -> bool {
    property == "color" || (custom_prop_name(property).is_some() && name_has(property, TEXT_WORDS))
}

fn is_accent_prop(property: &str) -> bool {
    if custom_prop_name(property).is_some() {
        return name_has(
            property,
            &[
                "primary", "accent", "brand", "link", "blue", "cta", "action",
            ],
        );
    }
    matches!(
        property,
        "color" | "border-color" | "fill" | "stroke" | "outline-color" | "accent-color"
    )
}

fn audit_color_tells(sites: &[ColorSite<'_>], findings: &mut Vec<Finding>) {
    let cream = sites
        .iter()
        .find(|site| is_background_prop(&site.property) && is_cream(site.color));
    let terracotta = sites
        .iter()
        .find(|site| near(site.color, &TERRACOTTA, 18.0));
    if let Some(cream) = cream
        && let Some(terracotta) = terracotta
    {
        findings.push(
            Finding::at(
                &CREAM_TERRACOTTA,
                cream.path,
                cream.line,
                format!(
                    "暖米白 {} 配陶土橙 {} 是当下最容易被一眼认出的模板化配色",
                    cream.color.hex(),
                    terracotta.color.hex()
                ),
            )
            .with_hint("从产品自己的材质里取色，别从上一个模板里取"),
        );
    }

    let mut seen = BTreeSet::new();
    for site in sites {
        let hex = site.color.hex();
        if is_text_prop(&site.property)
            && is_tinted_black(site.color)
            && seen.insert(format!("ink:{hex}"))
        {
            findings.push(
                Finding::at(
                    &TINTED_BLACK,
                    site.path,
                    site.line,
                    format!("文字色 {hex} 是「带一点灰的黑」；想避开纯黑时最常见的顺手写法就是它"),
                )
                .with_hint("要么用真正的纯黑，要么明确选一个有色彩倾向的深色"),
            );
        }
        if is_accent_prop(&site.property)
            && near(site.color, &DEFAULT_BLUES, 24.0)
            && seen.insert(format!("blue:{hex}"))
        {
            findings.push(
                Finding::at(
                    &DEFAULT_BLUE,
                    site.path,
                    site.line,
                    format!("{} 落在 Tailwind 默认蓝附近，看上去就像没定过品牌色", hex),
                )
                .with_hint("从品牌里取一个主色，或至少把这个蓝调到别人没用过的位置"),
            );
        }
    }
}

/// 实现与设计计划的对照：调色板里没有的颜色、计划外的字体。
pub fn audit_plan(
    sources: &[Source<'_>],
    sites: &[ColorSite<'_>],
    plan: &DesignPlan,
    findings: &mut Vec<Finding>,
) {
    let palette = plan.palette_colors();
    for site in sites {
        if !site.solid || !is_paint_prop(&site.property) {
            continue;
        }
        if palette
            .iter()
            .all(|planned| color_distance(*planned, site.color) > 8.0)
        {
            findings.push(
                Finding::at(
                    &OFF_PALETTE,
                    site.path,
                    site.line,
                    format!(
                        "颜色 {} 不在设计计划 `{}` 的调色板里",
                        site.color.hex(),
                        plan.id
                    ),
                )
                .with_hint("要么把它加进计划并说明用途，要么换成调色板里最近的一个"),
            );
        }
    }

    let planned = plan.planned_families();
    for source in sources {
        for rule in &source.css {
            let fonts = rule
                .declarations
                .iter()
                .filter(|declaration| declaration.is("font-family"));
            for declaration in fonts {
                for family in families(&declaration.value) {
                    let planned_already = planned
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(&family));
                    if is_generic_family(&family) || planned_already {
                        continue;
                    }
                    findings.push(
                        Finding::at(
                            &OFF_TYPE,
                            &source.path,
                            declaration.line,
                            format!("字体 {family} 不在设计计划 `{}` 里", plan.id),
                        )
                        .with_hint("字体是气质的主要来源；临时换字体等于换了一套设计"),
                    );
                }
            }
        }
    }
}

fn is_paint_prop(property: &str) -> bool {
    custom_prop_name(property).is_some()
        || matches!(
            property,
            "color"
                | "background"
                | "background-color"
                | "fill"
                | "stroke"
                | "outline-color"
                | "accent-color"
        )
        || (property.starts_with("border-") && property.ends_with("-color"))
}

/// `font-family` 的值拆成一个个字体名（去掉引号）。
pub fn families(value: &str) -> Vec<String> {
    css::split_top_level(value, |byte| byte == b',')
        .iter()
        .map(|family| family.trim().trim_matches(['"', '\'']).trim())
        .filter(|family| !family.is_empty())
        .map(str::to_string)
        .collect()
}

const GENERIC_FAMILIES: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "inherit",
    "initial",
    "unset",
];

pub fn is_generic_family(family: &str) -> bool {
    family.starts_with("var(") || GENERIC_FAMILIES.contains(&family.to_ascii_lowercase().as_str())
}

/// 把一个值归一成可比较的形式：去掉空白与大小写差异，颜色统一写成 `#rrggbbaa`。
pub fn canonical(value: &str) -> String {
    let colors = extract_colors(value);
    if colors.is_empty() {
        return squash(value);
    }
    let mut out = String::new();
    let mut last = 0usize;
    for (range, color) in &colors {
        out.push_str(&squash(&value[last..range.start]));
        out.push_str(&color.hex8());
        last = range.end;
    }
    out.push_str(&squash(&value[last..]));
    out
}

fn squash(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("")
        .to_ascii_lowercase()
}

fn is_none(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "none" | "initial" | "unset"
    )
}

/// 带单位的长度的折算：`units` 里靠前的单位优先（`rem` 要排在 `em` 前面）。
fn scaled(value: &str, units: &[(&str, f64)]) -> Option<f64> {
    let value = value.trim();
    units
        .iter()
        .find_map(|(unit, scale)| value.strip_suffix(unit).map(|number| (number, *scale)))
        .and_then(|(number, scale)| {
            number
                .trim()
                .parse::<f64>()
                .ok()
                .map(|number| number * scale)
        })
}

/// `font-size` 折算成像素；只认 px / rem / em / pt。
pub fn font_size_px(value: &str) -> Option<f64> {
    scaled(
        value,
        &[("px", 1.0), ("rem", 16.0), ("em", 16.0), ("pt", 4.0 / 3.0)],
    )
}

/// `letter-spacing` 折算成 em；只认 px / rem / em。
fn spacing_em(value: &str) -> Option<f64> {
    scaled(value, &[("px", 1.0 / 16.0), ("rem", 1.0), ("em", 1.0)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(name: &str) -> (TokenRole, String) {
        token_role(name)
    }

    #[test]
    fn token_names_pair_text_with_its_background() {
        assert_eq!(role("ink"), (TokenRole::Text, "".into()));
        assert_eq!(role("paper"), (TokenRole::Background, "".into()));
        assert_eq!(role("on-accent"), (TokenRole::Text, "accent".into()));
        assert_eq!(role("accent"), (TokenRole::Other, "accent".into()));
        assert_eq!(
            role("color-text-muted"),
            (TokenRole::Text, "color-muted".into())
        );
        assert_eq!(
            role("color-bg-muted"),
            (TokenRole::Background, "color-muted".into())
        );
    }

    #[test]
    fn canonical_values_match_across_spellings() {
        assert_eq!(
            canonical("0 1px 3px rgba(0,0,0,.1)"),
            canonical("0  1px 3px RGBA(0, 0, 0, 0.1)")
        );
        assert_ne!(canonical("12px"), canonical("16px"));
    }

    #[test]
    fn length_helpers() {
        assert_eq!(font_size_px(".75rem"), Some(12.0));
        assert_eq!(font_size_px("large"), None);
        assert_eq!(spacing_em(".12em"), Some(0.12));
        assert_eq!(
            families("\"Roboto Mono\", Inter, sans-serif"),
            ["Roboto Mono", "Inter", "sans-serif"]
        );
    }
}
