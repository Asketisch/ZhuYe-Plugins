//! 颜色解析与 WCAG 对比度计算。

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// CSS 颜色关键字（小写）。
const NAMED: &[(&str, [u8; 3])] = &[
    ("aliceblue", [0xf0, 0xf8, 0xff]),
    ("antiquewhite", [0xfa, 0xeb, 0xd7]),
    ("aqua", [0x00, 0xff, 0xff]),
    ("aquamarine", [0x7f, 0xff, 0xd4]),
    ("azure", [0xf0, 0xff, 0xff]),
    ("beige", [0xf5, 0xf5, 0xdc]),
    ("bisque", [0xff, 0xe4, 0xc4]),
    ("black", [0x00, 0x00, 0x00]),
    ("blanchedalmond", [0xff, 0xeb, 0xcd]),
    ("blue", [0x00, 0x00, 0xff]),
    ("blueviolet", [0x8a, 0x2b, 0xe2]),
    ("brown", [0xa5, 0x2a, 0x2a]),
    ("burlywood", [0xde, 0xb8, 0x87]),
    ("cadetblue", [0x5f, 0x9e, 0xa0]),
    ("chartreuse", [0x7f, 0xff, 0x00]),
    ("chocolate", [0xd2, 0x69, 0x1e]),
    ("coral", [0xff, 0x7f, 0x50]),
    ("cornflowerblue", [0x64, 0x95, 0xed]),
    ("cornsilk", [0xff, 0xf8, 0xdc]),
    ("crimson", [0xdc, 0x14, 0x3c]),
    ("cyan", [0x00, 0xff, 0xff]),
    ("darkblue", [0x00, 0x00, 0x8b]),
    ("darkcyan", [0x00, 0x8b, 0x8b]),
    ("darkgoldenrod", [0xb8, 0x86, 0x0b]),
    ("darkgray", [0xa9, 0xa9, 0xa9]),
    ("darkgreen", [0x00, 0x64, 0x00]),
    ("darkgrey", [0xa9, 0xa9, 0xa9]),
    ("darkkhaki", [0xbd, 0xb7, 0x6b]),
    ("darkmagenta", [0x8b, 0x00, 0x8b]),
    ("darkolivegreen", [0x55, 0x6b, 0x2f]),
    ("darkorange", [0xff, 0x8c, 0x00]),
    ("darkorchid", [0x99, 0x32, 0xcc]),
    ("darkred", [0x8b, 0x00, 0x00]),
    ("darksalmon", [0xe9, 0x96, 0x7a]),
    ("darkseagreen", [0x8f, 0xbc, 0x8f]),
    ("darkslateblue", [0x48, 0x3d, 0x8b]),
    ("darkslategray", [0x2f, 0x4f, 0x4f]),
    ("darkslategrey", [0x2f, 0x4f, 0x4f]),
    ("darkturquoise", [0x00, 0xce, 0xd1]),
    ("darkviolet", [0x94, 0x00, 0xd3]),
    ("deeppink", [0xff, 0x14, 0x93]),
    ("deepskyblue", [0x00, 0xbf, 0xff]),
    ("dimgray", [0x69, 0x69, 0x69]),
    ("dimgrey", [0x69, 0x69, 0x69]),
    ("dodgerblue", [0x1e, 0x90, 0xff]),
    ("firebrick", [0xb2, 0x22, 0x22]),
    ("floralwhite", [0xff, 0xfa, 0xf0]),
    ("forestgreen", [0x22, 0x8b, 0x22]),
    ("fuchsia", [0xff, 0x00, 0xff]),
    ("gainsboro", [0xdc, 0xdc, 0xdc]),
    ("ghostwhite", [0xf8, 0xf8, 0xff]),
    ("gold", [0xff, 0xd7, 0x00]),
    ("goldenrod", [0xda, 0xa5, 0x20]),
    ("gray", [0x80, 0x80, 0x80]),
    ("green", [0x00, 0x80, 0x00]),
    ("greenyellow", [0xad, 0xff, 0x2f]),
    ("grey", [0x80, 0x80, 0x80]),
    ("honeydew", [0xf0, 0xff, 0xf0]),
    ("hotpink", [0xff, 0x69, 0xb4]),
    ("indianred", [0xcd, 0x5c, 0x5c]),
    ("indigo", [0x4b, 0x00, 0x82]),
    ("ivory", [0xff, 0xff, 0xf0]),
    ("khaki", [0xf0, 0xe6, 0x8c]),
    ("lavender", [0xe6, 0xe6, 0xfa]),
    ("lavenderblush", [0xff, 0xf0, 0xf5]),
    ("lawngreen", [0x7c, 0xfc, 0x00]),
    ("lemonchiffon", [0xff, 0xfa, 0xcd]),
    ("lightblue", [0xad, 0xd8, 0xe6]),
    ("lightcoral", [0xf0, 0x80, 0x80]),
    ("lightcyan", [0xe0, 0xff, 0xff]),
    ("lightgoldenrodyellow", [0xfa, 0xfa, 0xd2]),
    ("lightgray", [0xd3, 0xd3, 0xd3]),
    ("lightgreen", [0x90, 0xee, 0x90]),
    ("lightgrey", [0xd3, 0xd3, 0xd3]),
    ("lightpink", [0xff, 0xb6, 0xc1]),
    ("lightsalmon", [0xff, 0xa0, 0x7a]),
    ("lightseagreen", [0x20, 0xb2, 0xaa]),
    ("lightskyblue", [0x87, 0xce, 0xfa]),
    ("lightslategray", [0x77, 0x88, 0x99]),
    ("lightslategrey", [0x77, 0x88, 0x99]),
    ("lightsteelblue", [0xb0, 0xc4, 0xde]),
    ("lightyellow", [0xff, 0xff, 0xe0]),
    ("lime", [0x00, 0xff, 0x00]),
    ("limegreen", [0x32, 0xcd, 0x32]),
    ("linen", [0xfa, 0xf0, 0xe6]),
    ("magenta", [0xff, 0x00, 0xff]),
    ("maroon", [0x80, 0x00, 0x00]),
    ("mediumaquamarine", [0x66, 0xcd, 0xaa]),
    ("mediumblue", [0x00, 0x00, 0xcd]),
    ("mediumorchid", [0xba, 0x55, 0xd3]),
    ("mediumpurple", [0x93, 0x70, 0xdb]),
    ("mediumseagreen", [0x3c, 0xb3, 0x71]),
    ("mediumslateblue", [0x7b, 0x68, 0xee]),
    ("mediumspringgreen", [0x00, 0xfa, 0x9a]),
    ("mediumturquoise", [0x48, 0xd1, 0xcc]),
    ("mediumvioletred", [0xc7, 0x15, 0x85]),
    ("midnightblue", [0x19, 0x19, 0x70]),
    ("mintcream", [0xf5, 0xff, 0xfa]),
    ("mistyrose", [0xff, 0xe4, 0xe1]),
    ("moccasin", [0xff, 0xe4, 0xb5]),
    ("navajowhite", [0xff, 0xde, 0xad]),
    ("navy", [0x00, 0x00, 0x80]),
    ("oldlace", [0xfd, 0xf5, 0xe6]),
    ("olive", [0x80, 0x80, 0x00]),
    ("olivedrab", [0x6b, 0x8e, 0x23]),
    ("orange", [0xff, 0xa5, 0x00]),
    ("orangered", [0xff, 0x45, 0x00]),
    ("orchid", [0xda, 0x70, 0xd6]),
    ("palegoldenrod", [0xee, 0xe8, 0xaa]),
    ("palegreen", [0x98, 0xfb, 0x98]),
    ("paleturquoise", [0xaf, 0xee, 0xee]),
    ("palevioletred", [0xdb, 0x70, 0x93]),
    ("papayawhip", [0xff, 0xef, 0xd5]),
    ("peachpuff", [0xff, 0xda, 0xb9]),
    ("peru", [0xcd, 0x85, 0x3f]),
    ("pink", [0xff, 0xc0, 0xcb]),
    ("plum", [0xdd, 0xa0, 0xdd]),
    ("powderblue", [0xb0, 0xe0, 0xe6]),
    ("purple", [0x80, 0x00, 0x80]),
    ("rebeccapurple", [0x66, 0x33, 0x99]),
    ("red", [0xff, 0x00, 0x00]),
    ("rosybrown", [0xbc, 0x8f, 0x8f]),
    ("royalblue", [0x41, 0x69, 0xe1]),
    ("saddlebrown", [0x8b, 0x45, 0x13]),
    ("salmon", [0xfa, 0x80, 0x72]),
    ("sandybrown", [0xf4, 0xa4, 0x60]),
    ("seagreen", [0x2e, 0x8b, 0x57]),
    ("seashell", [0xff, 0xf5, 0xee]),
    ("sienna", [0xa0, 0x52, 0x2d]),
    ("silver", [0xc0, 0xc0, 0xc0]),
    ("skyblue", [0x87, 0xce, 0xeb]),
    ("slateblue", [0x6a, 0x5a, 0xcd]),
    ("slategray", [0x70, 0x80, 0x90]),
    ("slategrey", [0x70, 0x80, 0x90]),
    ("snow", [0xff, 0xff, 0xfa]),
    ("springgreen", [0x00, 0xff, 0x7f]),
    ("steelblue", [0x46, 0x82, 0xb4]),
    ("tan", [0xd2, 0xb4, 0x8c]),
    ("teal", [0x00, 0x80, 0x80]),
    ("thistle", [0xd8, 0xbf, 0xd8]),
    ("tomato", [0xff, 0x63, 0x47]),
    ("turquoise", [0x40, 0xe0, 0xd0]),
    ("violet", [0xee, 0x82, 0xee]),
    ("wheat", [0xf5, 0xde, 0xb3]),
    ("white", [0xff, 0xff, 0xff]),
    ("whitesmoke", [0xf5, 0xf5, 0xf5]),
    ("yellow", [0xff, 0xff, 0x00]),
    ("yellowgreen", [0x9a, 0xcd, 0x32]),
];

static COLOR_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(#[0-9a-f]{8}\b|#[0-9a-f]{6}\b|#[0-9a-f]{3,4}\b|(?:rgba?|hsla?)\([^()]*\))")
        .expect("color token regex")
});

static URL_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)url\(\s*(?:"[^"]*"|'[^']*'|[^)]*)\)"#).expect("url token regex")
});

/// 一个 RGBA 颜色；透明度在 `0.0..=1.0` 之间。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f64,
}

impl Rgba {
    pub const fn opaque(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    /// WCAG 相对亮度（不含透明度）。
    pub fn relative_luminance(self) -> f64 {
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// `#rrggbb` 小写形式。
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// `#rrggbbaa` 小写形式，用于比较写法不同但视觉相同的值。
    pub fn hex8(self) -> String {
        let alpha = (self.a.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("{}{alpha:02x}", self.hex())
    }
}

fn linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// 解析 CSS 颜色字面量：十六进制、`rgb()` / `rgba()`、`hsl()` / `hsla()`、关键字与 `transparent`。
///
/// `var(...)`、`inherit`、`currentColor` 这类依赖上下文的值返回 `None`。
pub fn parse_color(raw: &str) -> Option<Rgba> {
    let raw = raw.trim().trim_end_matches(';').trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    if lower == "transparent" {
        return Some(Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 0.0,
        });
    }
    if let Some([r, g, b]) = NAMED
        .iter()
        .find(|(name, _)| *name == lower)
        .map(|(_, rgb)| rgb)
    {
        return Some(Rgba::opaque(*r, *g, *b));
    }
    parse_hex(&lower).or_else(|| parse_functional(&lower))
}

/// 提取一个值里的全部颜色字面量，返回 `(字节区间, 颜色)`；`url(...)` 里的内容不计。
pub fn extract_colors(value: &str) -> Vec<(std::ops::Range<usize>, Rgba)> {
    if !value.contains(['#', '(']) {
        return Vec::new();
    }
    let mut masked = value.as_bytes().to_vec();
    for found in URL_TOKEN.find_iter(value) {
        for byte in &mut masked[found.start()..found.end()] {
            *byte = b' ';
        }
    }
    let Ok(masked) = String::from_utf8(masked) else {
        return Vec::new();
    };
    COLOR_TOKEN
        .find_iter(&masked)
        .filter_map(|found| {
            let raw = &masked[found.start()..found.end()];
            parse_color(raw).map(|color| (found.start()..found.end(), color))
        })
        .collect()
}

/// WCAG 对比度，范围 `1.0..=21.0`。半透明色先压到白底上再比较。
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f64 {
    let la = flatten(a).relative_luminance();
    let lb = flatten(b).relative_luminance();
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// RGB 空间里的欧氏距离，用来判断两个颜色是否「看着一样」。
pub fn color_distance(a: Rgba, b: Rgba) -> f64 {
    let sq = |x: u8, y: u8| f64::from(x.abs_diff(y)).powi(2);
    (sq(a.r, b.r) + sq(a.g, b.g) + sq(a.b, b.b)).sqrt()
}

/// 找一个与 `fg` 同色相方向、在 `bg` 上达到 `target` 对比度的最近颜色；
/// 背景全透明或怎么调都够不着时返回 `None`。
pub fn fix_for_contrast(fg: Rgba, bg: Rgba, target: f64) -> Option<Rgba> {
    if bg.a == 0.0 {
        return None;
    }
    let (fg, bg) = (flatten(fg), flatten(bg));
    if contrast_ratio(fg, bg) >= target {
        return Some(fg);
    }
    let lighter = search_toward(fg, Rgba::opaque(255, 255, 255), bg, target);
    let darker = search_toward(fg, Rgba::opaque(0, 0, 0), bg, target);
    // 两个方向都能达标时取改动更小的那个
    match (lighter, darker) {
        (Some((c, steps_l)), Some((d, steps_d))) => Some(if steps_l <= steps_d { c } else { d }),
        (Some((c, _)), None) | (None, Some((c, _))) => Some(c),
        (None, None) => None,
    }
}

/// 半透明色压到白底上（页面的底色绝大多数是白）。
fn flatten(color: Rgba) -> Rgba {
    if color.a >= 1.0 {
        return color;
    }
    let alpha = color.a.clamp(0.0, 1.0);
    let over = |channel: u8| (f64::from(channel) * alpha + 255.0 * (1.0 - alpha)).round() as u8;
    Rgba::opaque(over(color.r), over(color.g), over(color.b))
}

fn search_toward(from: Rgba, to: Rgba, bg: Rgba, target: f64) -> Option<(Rgba, u32)> {
    (1..=255).find_map(|steps| {
        let mixed = mix(from, to, f64::from(steps) / 255.0);
        (contrast_ratio(mixed, bg) >= target).then_some((mixed, steps))
    })
}

fn mix(from: Rgba, to: Rgba, t: f64) -> Rgba {
    let channel = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8;
    Rgba::opaque(
        channel(from.r, to.r),
        channel(from.g, to.g),
        channel(from.b, to.b),
    )
}

fn parse_hex(lower: &str) -> Option<Rgba> {
    let body = lower.strip_prefix('#')?;
    if !body.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let pair = |at: usize| u8::from_str_radix(&body[at..at + 2], 16).ok();
    // `#f` → 0xff
    let single = |at: usize| {
        body.as_bytes()
            .get(at)
            .copied()
            .and_then(|digit| (digit as char).to_digit(16))
            .map(|value| value as u8 * 17)
    };
    Some(match body.len() {
        3 => Rgba::opaque(single(0)?, single(1)?, single(2)?),
        4 => Rgba {
            r: single(0)?,
            g: single(1)?,
            b: single(2)?,
            a: f64::from(single(3)?) / 255.0,
        },
        6 => Rgba::opaque(pair(0)?, pair(2)?, pair(4)?),
        8 => Rgba {
            r: pair(0)?,
            g: pair(2)?,
            b: pair(4)?,
            a: f64::from(pair(6)?) / 255.0,
        },
        _ => return None,
    })
}

fn parse_functional(lower: &str) -> Option<Rgba> {
    let open = lower.find('(')?;
    let (name, rest) = (lower[..open].trim(), lower[open + 1..].strip_suffix(')')?);
    let comma_form = rest.contains(',');
    let (body, slash_alpha) = match rest.split_once('/') {
        Some((body, alpha)) if !comma_form => (body, Some(parse_alpha(alpha.trim())?)),
        _ => (rest, None),
    };
    let mut parts: Vec<&str> = if comma_form {
        body.split(',').map(str::trim).collect()
    } else {
        body.split_whitespace().collect()
    };
    // 逗号形式把透明度当第 4 个分量
    let alpha = if comma_form && parts.len() == 4 {
        parse_alpha(parts.pop()?)?
    } else {
        slash_alpha.unwrap_or(1.0)
    };
    let parts = parts.as_slice();
    match name {
        "rgb" | "rgba" if parts.len() == 3 => Some(Rgba {
            r: parse_channel(parts[0])?,
            g: parse_channel(parts[1])?,
            b: parse_channel(parts[2])?,
            a: alpha,
        }),
        "hsl" | "hsla" if parts.len() == 3 => {
            let (r, g, b) = hsl_to_rgb(
                parse_hue(parts[0])?,
                parse_percent(parts[1])?,
                parse_percent(parts[2])?,
            );
            Some(Rgba { r, g, b, a: alpha })
        }
        _ => None,
    }
}

fn parse_channel(part: &str) -> Option<u8> {
    let (number, scale) = match part.strip_suffix('%') {
        Some(number) => (number.trim().parse::<f64>().ok()?, 2.55),
        None => (part.trim().parse::<f64>().ok()?, 1.0),
    };
    Some((number * scale).round().clamp(0.0, 255.0) as u8)
}

fn parse_percent(part: &str) -> Option<f64> {
    let number = part.trim().trim_end_matches('%').parse::<f64>().ok()?;
    Some(number.clamp(0.0, 100.0))
}

fn parse_alpha(part: &str) -> Option<f64> {
    let number = match part.strip_suffix('%') {
        Some(number) => number.trim().parse::<f64>().ok()? / 100.0,
        None => part.trim().parse::<f64>().ok()?,
    };
    Some(number.clamp(0.0, 1.0))
}

fn parse_hue(part: &str) -> Option<f64> {
    let part = part.trim();
    let (number, full_circle) = match part.strip_suffix("deg") {
        Some(number) => (number.trim().parse::<f64>().ok()?, 360.0),
        _ if part.ends_with("grad") => (part[..part.len() - 4].trim().parse().ok()?, 400.0),
        _ if part.ends_with("rad") => (
            part[..part.len() - 3].trim().parse().ok()?,
            std::f64::consts::TAU,
        ),
        _ if part.ends_with("turn") => (part[..part.len() - 4].trim().parse().ok()?, 1.0),
        _ => (part.parse::<f64>().ok()?, 360.0),
    };
    Some(number * 360.0 / full_circle)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let (s, l) = (s / 100.0, l / 100.0);
    if s == 0.0 {
        let gray = (l * 255.0).round() as u8;
        return (gray, gray, gray);
    }
    let h = h.rem_euclid(360.0) / 360.0;
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    (
        hue_to_rgb(p, q, h + 1.0 / 3.0),
        hue_to_rgb(p, q, h),
        hue_to_rgb(p, q, h - 1.0 / 3.0),
    )
}

fn hue_to_rgb(p: f64, q: f64, hue: f64) -> u8 {
    let mut hue = hue;
    if hue < 0.0 {
        hue += 1.0;
    } else if hue > 1.0 {
        hue -= 1.0;
    }
    let value = if hue < 1.0 / 6.0 {
        p + (q - p) * 6.0 * hue
    } else if hue < 0.5 {
        q
    } else if hue < 2.0 / 3.0 {
        p + (q - p) * (2.0 / 3.0 - hue) * 6.0
    } else {
        p
    };
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba(raw: &str) -> Rgba {
        parse_color(raw).unwrap_or_else(|| panic!("{raw} 不是颜色"))
    }

    #[test]
    fn extracts_every_literal_but_ignores_urls() {
        let value = "linear-gradient(180deg, #fff, rgb(1 2 3)) url(\"data:image/svg+xml,%23abc\") no-repeat";
        let found = extract_colors(value);
        let hexes: Vec<String> = found.iter().map(|(_, color)| color.hex()).collect();
        assert_eq!(hexes, ["#ffffff", "#010203"]);
        assert_eq!(&value[found[0].0.clone()], "#fff");
    }

    #[test]
    fn alpha_forms_agree_on_the_same_color() {
        assert_eq!(rgba("#808080").hex8(), "#808080ff");
        assert_eq!(rgba("rgba(0,0,0,.1)").hex8(), "#0000001a");
        assert_eq!(rgba("#ff000080").hex8(), "#ff000080");
        assert_eq!(rgba("rgb(0 0 0 / 10%)").hex8(), "#0000001a");
    }

    #[test]
    fn hue_units_and_css_clamping() {
        assert_eq!(rgba("hsl(0.5turn, 100%, 50%)"), rgba("#00ffff"));
        assert_eq!(rgba("rgb(300, -20, 0)"), rgba("#ff0000"));
        assert_eq!(rgba("hsl(0,0%,100%)"), rgba("#ffffff"));
    }
}
