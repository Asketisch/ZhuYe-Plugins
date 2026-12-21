//! 基于标记结构的规则：可访问性缺陷与文案层面的模板化信号。

use crate::markup::{Element, Markup};
use crate::rules::{
    BLANK_WITHOUT_REL, BUTTON_NAME, Finding, HEADING_ORDER, HTML_LANG, IMG_ALT, INPUT_LABEL,
    LINK_NAME, POSITIVE_TABINDEX, VIEWPORT_META,
};

pub fn audit_markup(path: &str, markup: &Markup<'_>, findings: &mut Vec<Finding>) {
    let label_for: Vec<&str> = markup
        .elements
        .iter()
        .filter(|element| element.is("label"))
        .filter_map(|element| element.attr("for"))
        .filter(|target| !target.is_empty())
        .collect();
    let has_viewport = markup.elements.iter().any(|element| {
        element.is("meta")
            && element
                .attr("name")
                .is_some_and(|name| name.eq_ignore_ascii_case("viewport"))
    });
    let mut previous_heading = 0u8;

    for element in &markup.elements {
        if element.is("html") {
            if element.attr("lang").is_none_or(|lang| lang.is_empty()) {
                findings.push(
                    Finding::at(
                        &HTML_LANG,
                        path,
                        element.line,
                        "<html> 没有写 lang，读屏软件会按系统默认语言朗读",
                    )
                    .with_hint("写上页面的主要语言，例如 <html lang=\"zh-CN\">"),
                );
            }
            if !has_viewport {
                findings.push(
                    Finding::at(
                        &VIEWPORT_META,
                        path,
                        element.line,
                        "页面没有 <meta name=\"viewport\">，手机上会按桌面宽度排版",
                    )
                    .with_hint("在 <head> 里加上 <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"),
                );
            }
        }
        // 对辅助技术不可见的元素不需要可访问名字
        if element.hidden {
            continue;
        }

        if element.is("img")
            && element.attr("alt").is_none()
            && !element.role_is("presentation")
            && !element.role_is("none")
        {
            findings.push(
                Finding::at(&IMG_ALT, path, element.line, "<img> 没有写 alt")
                    .with_hint("装饰性图片写 alt=\"\"；有内容的图片写一句替代文字"),
            );
        }

        if let Some(tabindex) = element.attr("tabindex")
            && tabindex.trim().parse::<i64>().is_ok_and(|value| value > 0)
        {
            findings.push(
                Finding::at(
                    &POSITIVE_TABINDEX,
                    path,
                    element.line,
                    format!("tabindex=\"{tabindex}\" 会打乱键盘焦点顺序"),
                )
                .with_hint("需要进 Tab 序列写 0，只需要脚本聚焦写 -1"),
            );
        }

        let is_link = element.is("a") && element.attr("href").is_some();
        if is_link {
            if element
                .attr("target")
                .is_some_and(|target| target.trim().eq_ignore_ascii_case("_blank"))
                && !rel_protects(element)
            {
                findings.push(
                    Finding::at(
                        &BLANK_WITHOUT_REL,
                        path,
                        element.line,
                        "target=\"_blank\" 的链接没有写 rel=\"noopener\"",
                    )
                    .with_hint("新窗口打开的链接要加 rel=\"noopener\"（React 里 noreferrer 也算）"),
                );
            }
            if !has_name(element) {
                findings.push(
                    Finding::at(
                        &LINK_NAME,
                        path,
                        element.line,
                        "链接没有可读名字：既没有文字，也没有 aria-label",
                    )
                    .with_hint("文字链接写出去向；图标链接写 aria-label"),
                );
            }
        }

        let is_button = element.is("button") || element.role_is("button");
        if is_button && !has_name(element) {
            findings.push(
                Finding::at(
                    &BUTTON_NAME,
                    path,
                    element.line,
                    "<button> 没有可读名字：既没有文字，也没有 aria-label",
                )
                .with_hint("图标按钮写 aria-label；如果子组件会渲染文字，这里可以忽略"),
            );
        }

        if needs_label(element) && !has_label(element, &markup.elements, &label_for) {
            findings.push(
                Finding::at(&INPUT_LABEL, path, element.line, "表单控件没有关联的标签").with_hint(
                    "用 <label for> 包住或指向它，或写 aria-label；placeholder 不算标签",
                ),
            );
        }

        if let Some(level) = heading_level(element) {
            if previous_heading > 0 && level > previous_heading + 1 {
                findings.push(
                    Finding::at(
                        &HEADING_ORDER,
                        path,
                        element.line,
                        format!("标题从 h{previous_heading} 直接跳到 h{level}"),
                    )
                    .with_hint("标题层级是页面的目录，不要为了字号跳级"),
                );
            }
            previous_heading = level;
        }
    }
}

fn has_name(element: &Element<'_>) -> bool {
    !element.text.is_empty()
        || element.dynamic
        || ["aria-label", "aria-labelledby", "title"]
            .iter()
            .any(|attribute| {
                element
                    .attr(attribute)
                    .is_some_and(|value| !value.is_empty())
            })
}

fn needs_label(element: &Element<'_>) -> bool {
    if element.is("select") || element.is("textarea") {
        return true;
    }
    element.is("input")
        && element.attr("type").is_none_or(|kind| {
            !matches!(
                kind.to_ascii_lowercase().as_str(),
                "hidden" | "submit" | "reset" | "button"
            )
        })
}

fn has_label(element: &Element<'_>, elements: &[Element<'_>], label_for: &[&str]) -> bool {
    if ["aria-label", "aria-labelledby", "title"]
        .iter()
        .any(|attribute| {
            element
                .attr(attribute)
                .is_some_and(|value| !value.is_empty())
        })
    {
        return true;
    }
    if element.attr("id").is_some_and(|id| label_for.contains(&id)) {
        return true;
    }
    let mut ancestor = element.parent;
    while let Some(at) = ancestor
        && at < elements.len()
    {
        if elements[at].is("label") {
            return true;
        }
        ancestor = elements[at].parent;
    }
    false
}

fn rel_protects(element: &Element<'_>) -> bool {
    element.attr("rel").is_some_and(|rel| {
        rel.split_whitespace().any(|token| {
            token.eq_ignore_ascii_case("noopener") || token.eq_ignore_ascii_case("noreferrer")
        })
    })
}

fn heading_level(element: &Element<'_>) -> Option<u8> {
    let name = element.name.as_bytes();
    match name {
        [b'h' | b'H', level @ b'1'..=b'6'] => Some(level - b'0'),
        _ => None,
    }
}
