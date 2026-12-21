//! JSX / HTML / Vue / Svelte / Astro 的标签扫描：宽容地读出元素、属性、可访问文本与 `<style>` 块。
//!
//! 只做单遍扫描，不构建语法树：目标是稳定地给出「哪个元素在第几行、有哪些属性、渲染出的文字大概是什么」。

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
/// 内容按原样文本处理的元素，里面的 `<` 不当作标签。
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "noscript"];

#[derive(Debug, Clone, Copy)]
pub struct Attr<'a> {
    /// 属性名，原样保留（包括 JSX 的 `onClick`、Vue 的 `:href` / `v-bind:href`）。
    pub name: &'a str,
    /// 引号或花括号里的值；布尔属性为 `None`。
    pub value: Option<&'a str>,
}

impl<'a> Attr<'a> {
    /// 去掉 Vue 绑定前缀后的属性名，让 `:href` 与 `v-bind:href` 和 `href` 等价。
    fn base_name(&self) -> &str {
        let name = self.name.trim();
        name.strip_prefix("v-bind:")
            .or_else(|| name.strip_prefix(':'))
            .unwrap_or(name)
    }
}

#[derive(Debug, Clone)]
pub struct Element<'a> {
    /// 标签名，原样保留；比较时忽略大小写。
    pub name: &'a str,
    pub attrs: Vec<Attr<'a>>,
    /// 开始标签所在行（从 1 开始）。
    pub line: usize,
    /// 渲染出的文字（折叠空白、去掉 `{…}` 表达式与 `aria-hidden` 子树）。
    pub text: String,
    /// 文字里有 `{…}` 这类运行时才知道内容的表达式。
    pub dynamic: bool,
    pub parent: Option<usize>,
    /// 自身或祖先带 `aria-hidden="true"` / `hidden` / `display: none`。
    pub hidden: bool,
}

impl<'a> Element<'a> {
    pub fn is(&self, tag: &str) -> bool {
        self.name.eq_ignore_ascii_case(tag)
    }

    /// 属性值（已去空白）；布尔属性给出 `Some("")`，缺失给出 `None`。
    pub fn attr(&self, name: &str) -> Option<&'a str> {
        self.attrs
            .iter()
            .find(|attr| attr.base_name().eq_ignore_ascii_case(name))
            .map(|attr| attr.value.map_or("", |value| value.trim()))
    }

    pub fn role_is(&self, role: &str) -> bool {
        self.attr("role").is_some_and(|value| {
            value
                .split_whitespace()
                .any(|r| r.eq_ignore_ascii_case(role))
        })
    }
}

/// 元素之外或元素之内的直接文本，用于文案层面的检查。
#[derive(Debug, Clone)]
pub struct TextNode {
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Markup<'a> {
    pub elements: Vec<Element<'a>>,
    pub texts: Vec<TextNode>,
    /// `<style>` 块：`(内容在源码里的字节偏移, 内容)`。
    pub styles: Vec<(usize, &'a str)>,
}

/// 解析标记文本。JSX / TSX 里标签之外的文字是代码而不是界面文案，所以 `top_level_text` 只对
/// HTML 与单文件组件打开。
pub fn parse_markup<'a>(src: &'a str, top_level_text: bool) -> Markup<'a> {
    let bytes = src.as_bytes();
    let newlines: Vec<usize> = bytes
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'\n')
        .map(|(at, _)| at)
        .collect();
    let line_of = |pos: usize| newlines.partition_point(|&at| at < pos) + 1;

    let mut markup = Markup::default();
    let mut stack: Vec<usize> = Vec::new();
    let mut text_start = 0usize;
    let mut i = 0usize;

    // 先把标签之前的文字交给当前打开的元素，调用方随后把 text_start 挪到标签之后
    macro_rules! flush {
        ($end:expr) => {
            flush_text(
                &mut markup,
                &stack,
                &src[text_start..$end],
                line_of(text_start),
                top_level_text,
            )
        };
    }

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let after = bytes.get(i + 1).copied();
        if bytes[i..].starts_with(b"<!--") {
            flush!(i);
            i = find_str(src, i + 4, "-->").map_or(bytes.len(), |at| at + 3);
            text_start = i;
        } else if matches!(after, Some(b'!') | Some(b'?')) {
            flush!(i);
            i = src[i..].find('>').map_or(bytes.len(), |at| i + at + 1);
            text_start = i;
        } else if after == Some(b'/')
            && bytes
                .get(i + 2)
                .is_some_and(|byte| byte.is_ascii_alphabetic())
        {
            flush!(i);
            let name_end = i + 2 + tag_name_len(&bytes[i + 2..]);
            let name = &src[i + 2..name_end];
            // 弹出到最近的同名元素；多余的闭合标签忽略
            if let Some(at) = stack.iter().rposition(|&idx| markup.elements[idx].is(name)) {
                stack.truncate(at);
            }
            i = src[name_end..]
                .find('>')
                .map_or(bytes.len(), |at| name_end + at + 1);
            text_start = i;
        } else if after.is_some_and(|byte| byte.is_ascii_alphabetic()) {
            flush!(i);
            let line = line_of(i);
            let (name, attrs, self_closing, end) = parse_tag(src, i);
            let parent_hidden = stack.last().is_some_and(|&idx| markup.elements[idx].hidden);
            let hidden = parent_hidden || is_hidden(&attrs);
            let index = markup.elements.len();
            // 图片的 alt 就是它的可访问文字，也是包裹它的链接 / 按钮的名字
            let alt = attrs
                .iter()
                .find(|attr| attr.base_name().eq_ignore_ascii_case("alt"))
                .and_then(|attr| attr.value)
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            markup.elements.push(Element {
                name,
                attrs,
                line,
                text: String::new(),
                dynamic: false,
                parent: stack.last().copied(),
                hidden,
            });
            i = end;
            text_start = i;
            if name.eq_ignore_ascii_case("img") && !hidden && !alt.is_empty() {
                for &idx in &stack {
                    append_text(&mut markup.elements[idx], &alt, false);
                }
            }
            if !self_closing && !VOID.iter().any(|void| name.eq_ignore_ascii_case(void)) {
                if RAW_TEXT.iter().any(|raw| name.eq_ignore_ascii_case(raw)) {
                    let close = find_closing(src, i, name).unwrap_or(bytes.len());
                    if name.eq_ignore_ascii_case("style") {
                        markup.styles.push((i, &src[i..close]));
                    }
                    i = src[close..]
                        .find('>')
                        .map_or(bytes.len(), |at| close + at + 1);
                    text_start = i;
                } else {
                    stack.push(index);
                }
            }
        } else {
            // 字面量 `<`（比较运算、泛型、Fragment）
            i += 1;
        }
    }
    flush!(bytes.len());
    markup
}

fn tag_name_len(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|byte| !byte.is_ascii_whitespace() && **byte != b'>' && **byte != b'/')
        .count()
}

/// 解析一个开始标签，返回 `(标签名, 属性, 是否自闭合, 标签之后的偏移)`。
fn parse_tag<'a>(src: &'a str, start: usize) -> (&'a str, Vec<Attr<'a>>, bool, usize) {
    let bytes = src.as_bytes();
    let name_len = tag_name_len(&bytes[start + 1..]);
    let name = &src[start + 1..start + 1 + name_len];
    let mut attrs = Vec::new();
    let mut self_closing = false;
    let mut i = start + 1 + name_len;
    loop {
        while bytes.get(i).is_some_and(|byte| byte.is_ascii_whitespace()) {
            i += 1;
        }
        match bytes.get(i) {
            None | Some(b'>') => {
                return (name, attrs, self_closing, i.saturating_add(1));
            }
            Some(b'/') if bytes.get(i + 1) == Some(&b'>') => {
                self_closing = true;
                i += 2;
                return (name, attrs, self_closing, i);
            }
            Some(b'/') => i += 1,
            Some(_) => {
                let (attr, next) = parse_attr(src, i);
                // 畸形标签里可能出现读不出名字的片段：照样前进，保证一定能走到标签末尾
                i = next.max(i + 1);
                if !attr.name.is_empty() {
                    attrs.push(attr);
                }
            }
        }
    }
}

fn parse_attr<'a>(src: &'a str, start: usize) -> (Attr<'a>, usize) {
    let bytes = src.as_bytes();
    // JSX 展开属性 {...props} 整段当作属性名
    if bytes[start] == b'{' {
        let end = skip_braces(src, start);
        return (
            Attr {
                name: &src[start..end],
                value: None,
            },
            end,
        );
    }
    let mut i = start;
    while bytes.get(i).is_some_and(|byte| {
        !byte.is_ascii_whitespace() && !matches!(byte, b'=' | b'>' | b'/' | b'{' | b'"' | b'\'')
    }) {
        i += 1;
    }
    let name = &src[start..i];
    while bytes.get(i).is_some_and(|byte| byte.is_ascii_whitespace()) {
        i += 1;
    }
    if bytes.get(i) != Some(&b'=') {
        return (Attr { name, value: None }, i);
    }
    i += 1;
    while bytes.get(i).is_some_and(|byte| byte.is_ascii_whitespace()) {
        i += 1;
    }
    match bytes.get(i) {
        Some(quote @ (b'"' | b'\'')) => {
            let value_start = i + 1;
            let mut j = value_start;
            while j < bytes.len() && !(bytes[j] == *quote && bytes[j - 1] != b'\\') {
                j += 1;
            }
            (
                Attr {
                    name,
                    value: Some(&src[value_start..j]),
                },
                (j + 1).min(bytes.len()),
            )
        }
        Some(b'{') => {
            let end = skip_braces(src, i);
            let value = &src[i + 1..end.saturating_sub(1)];
            (
                Attr {
                    name,
                    value: Some(value.trim()),
                },
                end,
            )
        }
        _ => {
            let value_start = i;
            while bytes
                .get(i)
                .is_some_and(|byte| !byte.is_ascii_whitespace() && *byte != b'>')
            {
                i += 1;
            }
            (
                Attr {
                    name,
                    value: Some(&src[value_start..i]),
                },
                i,
            )
        }
    }
}

fn flush_text(
    markup: &mut Markup<'_>,
    stack: &[usize],
    raw: &str,
    start_line: usize,
    top_level_text: bool,
) {
    if stack.last().is_some_and(|&idx| markup.elements[idx].hidden) {
        return;
    }
    let Some(first) = raw.char_indices().find(|(_, ch)| !ch.is_whitespace()) else {
        return;
    };
    let (text, dynamic) = normalize_text(raw);
    let in_element = !stack.is_empty();
    if !text.is_empty() && (in_element || top_level_text) {
        let line = start_line + raw[..first.0].bytes().filter(|&byte| byte == b'\n').count();
        markup.texts.push(TextNode {
            line,
            text: text.clone(),
        });
    }
    if in_element {
        for &idx in stack {
            append_text(&mut markup.elements[idx], &text, dynamic);
        }
    }
}

fn append_text(element: &mut Element<'_>, text: &str, dynamic: bool) {
    if !text.is_empty() {
        if !element.text.is_empty() {
            element.text.push(' ');
        }
        element.text.push_str(text);
    }
    element.dynamic |= dynamic;
}

/// 折叠空白、解码常见实体、去掉 `{…}` 表达式；返回 `(文本, 是否含运行时表达式)`。
fn normalize_text(raw: &str) -> (String, bool) {
    let bytes = raw.as_bytes();
    let mut out = String::new();
    let mut dynamic = false;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                let end = skip_braces(raw, i);
                let inner = raw[i + 1..end.saturating_sub(1)].trim();
                // Vue 的 {{ }}、Svelte 的 {#each} 块与 JSX 的 {/* */} 注释都在这里整体去掉
                dynamic |= !inner.is_empty() && !inner.starts_with(['/', '#']);
                i = end;
            }
            b'&' => {
                // 实体最长 10 个字节左右；按字符前进，避免切在多字节字符中间
                let mut entity_end = None;
                for (offset, ch) in raw[i..]
                    .char_indices()
                    .take_while(|(offset, _)| *offset <= 10)
                {
                    if ch == ';' {
                        entity_end = Some(i + offset + 1);
                        break;
                    }
                }
                if let Some(end) = entity_end
                    && let Some(decoded) = decode_entity(&raw[i..end])
                {
                    push_char(&mut out, &decoded);
                    i = end;
                } else {
                    push_char(&mut out, "&");
                    i += 1;
                }
            }
            _ if bytes[i].is_ascii_whitespace() => {
                push_char(&mut out, " ");
                i += 1;
            }
            _ => {
                let ch = raw[i..].chars().next().unwrap_or('<');
                push_char(&mut out, &ch.to_string());
                i += ch.len_utf8();
            }
        }
    }
    (out.trim().to_string(), dynamic)
}

fn push_char(out: &mut String, ch: &str) {
    if ch == " " && out.ends_with(' ') {
        return;
    }
    out.push_str(ch);
}

fn decode_entity(entity: &str) -> Option<String> {
    let name = entity.strip_prefix('&')?.strip_suffix(';')?;
    if name.is_empty() {
        return None;
    }
    let decoded = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "middot" => "·",
        "bull" => "•",
        "rarr" => "→",
        "larr" => "←",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        other => {
            let code = other
                .strip_prefix("#x")
                .or_else(|| other.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| other.strip_prefix('#').and_then(|dec| dec.parse().ok()))?;
            return char::from_u32(code).map(|ch| ch.to_string());
        }
    };
    Some(decoded.to_string())
}

/// 从 `at` 处的 `{` 跳到配对的 `}` 之后；花括号里的字符串与模板字面量不会被误判。
fn skip_braces(src: &str, at: usize) -> usize {
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = at;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(active) = quote {
            if byte == b'\\' {
                i += 2;
                continue;
            }
            if byte == active {
                quote = None;
            }
        } else {
            match byte {
                b'"' | b'\'' | b'`' => quote = Some(byte),
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && i > at {
                        return i + 1;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    bytes.len()
}

fn is_hidden(attrs: &[Attr<'_>]) -> bool {
    let get = |name: &str| {
        attrs
            .iter()
            .find(|attr| attr.base_name().eq_ignore_ascii_case(name))
            .and_then(|attr| attr.value)
            .map(str::trim)
    };
    let aria_hidden =
        get("aria-hidden").is_some_and(|value| value.eq_ignore_ascii_case("true") || value == "1");
    let display_none = get("style").is_some_and(|style| {
        let compact: String = style
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        compact.contains("display:none")
    });
    aria_hidden
        || display_none
        || attrs
            .iter()
            .any(|attr| attr.name.trim().eq_ignore_ascii_case("hidden"))
}

fn find_str(haystack: &str, from: usize, needle: &str) -> Option<usize> {
    haystack[from..].find(needle).map(|at| from + at)
}

fn find_closing(src: &str, from: usize, name: &str) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut i = from;
    while let Some(at) = find_str(src, i, "<") {
        let after_slash = at + 2;
        if bytes.get(at + 1) == Some(&b'/')
            && bytes
                .get(after_slash..after_slash + name.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(name.as_bytes()))
        {
            return Some(at);
        }
        i = at + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn void_self_closing_and_raw_text_elements() {
        let src = "<html lang=\"zh\">\n<style>.a{color:red}</style>\n<img src=\"a\">\n<br>\n<Foo /><div>hi</div>\n</html>";
        let markup = parse_markup(src, true);
        let names: Vec<&str> = markup.elements.iter().map(|element| element.name).collect();
        assert_eq!(names, ["html", "style", "img", "br", "Foo", "div"]);
        assert_eq!(markup.styles.len(), 1);
        assert_eq!(markup.styles[0].0, src.find(".a{color:red}").unwrap());
        assert_eq!(markup.elements[5].text, "hi");
        assert_eq!(markup.elements[5].parent, Some(0));
    }

    #[test]
    fn braces_quotes_and_spread_attributes_survive() {
        let src = "<a href={`/x/${id}?a=1`} target=\"_blank\" {...rest} aria-label={t(\"a>b\")} onClick={() => go(1 > 0)}>x</a>";
        let markup = parse_markup(src, false);
        let link = &markup.elements[0];
        assert_eq!(link.attr("target"), Some("_blank"));
        assert!(link.attr("aria-label").unwrap().starts_with("t("));
        assert!(link.attrs.iter().any(|attr| attr.name.starts_with("{...")));
        assert_eq!(link.text, "x");
    }

    #[test]
    fn hidden_subtrees_and_dynamic_text() {
        let src = "<button><span aria-hidden=\"true\">×</span> Close</button><b>a &amp; b</b><i>{{ item.title }}</i>";
        let markup = parse_markup(src, false);
        assert_eq!(markup.elements[0].text, "Close");
        assert_eq!(markup.elements[2].text, "a & b");
        assert!(!markup.elements[2].dynamic);
        assert!(markup.elements[3].dynamic);
        assert_eq!(markup.elements[3].text, "");
        let image = parse_markup("<a href=\"/x\"><img alt=\"Home\"></a>", true);
        assert_eq!(image.elements[0].text, "Home");
        let broken = parse_markup("<div \"oops> text", true);
        assert_eq!(broken.elements.len(), 1);
        assert_eq!(broken.texts[0].text, "text");
    }

    #[test]
    fn vue_bindings_match_plain_attributes() {
        let src =
            "<input :aria-label=\"label\" v-bind:id=\"id\" disabled><a :href=\"url\">{{ x }}</a>";
        let markup = parse_markup(src, true);
        assert_eq!(markup.elements[0].attr("aria-label"), Some("label"));
        assert_eq!(markup.elements[0].attr("id"), Some("id"));
        assert_eq!(markup.elements[0].attr("disabled"), Some(""));
        assert_eq!(markup.elements[1].attr("href"), Some("url"));
    }

    #[test]
    fn entities_are_decoded_for_text_checks() {
        assert_eq!(decode_entity("&rarr;").as_deref(), Some("→"));
        assert_eq!(decode_entity("&#x2192;").as_deref(), Some("→"));
        assert_eq!(decode_entity("&#8212;").as_deref(), Some("—"));
        assert_eq!(decode_entity("&amp;"), Some("&".to_string()));
        assert_eq!(decode_entity("&nope;"), None);
    }
}
