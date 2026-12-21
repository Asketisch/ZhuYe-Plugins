//! 设计令牌盘点：颜色、间距、圆角、字号、字体，以及它们开始失控的信号。

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::color::{Rgba, color_distance};
use crate::css::split_top_level;
use crate::rules::{
    ColorSite, FONT_COUNT, Finding, NEAR_DUPLICATE_COLORS, OFF_SCALE_SPACING, RADIUS_ZOO, Rule,
    Source, TYPE_SCALE_EXPLOSION, families, is_generic_family,
};

const MAX_COLORS: usize = 200;
const MAX_NEAR_DUPLICATES: usize = 50;
/// 参与近似色比较的颜色数上限（按使用次数取前这么多）。
const NEAR_DUPLICATE_POOL: usize = 400;
const MAX_VALUES: usize = 100;
/// RGB 空间里距离不超过这么多就算「肉眼分不出差别」。
const NEAR_DISTANCE: f64 = 3.0;
const MAX_TYPE_SIZES: usize = 8;
const MAX_NAMED_FAMILIES: usize = 3;
const MAX_RADIUS_VALUES: usize = 6;

/// 出问题的第一处位置：`(相对路径, 行号)`。
type Site = (String, usize);

#[derive(Debug, Clone, Serialize)]
pub struct ColorUse {
    /// `#rrggbb` 小写形式。
    pub hex: String,
    pub rgb: [u8; 3],
    /// 出现次数。
    pub uses: usize,
    /// 有多少种不同的写法（`#333`、`#333333`、`rgb(51,51,51)` 算三种）。
    pub spellings: usize,
    pub examples: Vec<String>,
    pub path: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct NearDuplicate {
    pub a: String,
    pub b: String,
    pub distance: f64,
}

/// 一类尺寸的全部取值。
#[derive(Debug, Clone, Serialize)]
pub struct Scale {
    pub values: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off_scale: Vec<String>,
}

/// 令牌层面的失控信号。
#[derive(Debug, Clone, Serialize)]
pub struct Flag {
    #[serde(skip)]
    rule: &'static Rule,
    pub id: &'static str,
    pub message: String,
    pub count: usize,
    pub path: String,
    pub line: usize,
}

#[derive(Debug, Serialize)]
pub struct TokenSheet {
    pub files_scanned: usize,
    pub colors: Vec<ColorUse>,
    pub near_duplicates: Vec<NearDuplicate>,
    pub spacing: Scale,
    pub radius: Scale,
    pub font_sizes: Scale,
    pub font_families: Vec<String>,
    pub flags: Vec<Flag>,
    /// 超出清单上限被省略的条数。
    pub omitted: BTreeMap<&'static str, usize>,
}

#[derive(Clone)]
struct ColorBuilder {
    color: Rgba,
    uses: usize,
    spellings: BTreeSet<String>,
    examples: Vec<String>,
    path: String,
    line: usize,
}

pub fn build_sheet(sources: &[Source<'_>], sites: &[ColorSite<'_>]) -> TokenSheet {
    let mut colors: BTreeMap<String, ColorBuilder> = BTreeMap::new();
    for site in sites {
        let builder = colors
            .entry(site.color.hex())
            .or_insert_with(|| ColorBuilder {
                color: site.color,
                uses: 0,
                spellings: BTreeSet::new(),
                examples: Vec::new(),
                path: site.path.to_string(),
                line: site.line,
            });
        builder.uses += 1;
        if builder.spellings.insert(site.raw.to_string()) && builder.examples.len() < 3 {
            builder.examples.push(site.raw.to_string());
        }
    }
    let mut all: Vec<ColorBuilder> = colors.into_values().collect();
    all.sort_by(|a, b| {
        b.uses
            .cmp(&a.uses)
            .then_with(|| a.color.hex().cmp(&b.color.hex()))
    });
    let (near_duplicates, near_omitted) = near_duplicates(&all);
    let color_omitted = all.len().saturating_sub(MAX_COLORS);
    let color_list: Vec<ColorUse> = all
        .iter()
        .take(MAX_COLORS)
        .map(|builder| ColorUse {
            hex: builder.color.hex(),
            rgb: [builder.color.r, builder.color.g, builder.color.b],
            uses: builder.uses,
            spellings: builder.spellings.len(),
            examples: builder.examples.clone(),
            path: builder.path.clone(),
            line: builder.line,
        })
        .collect();

    let mut spacing = BTreeSet::new();
    let mut spacing_off = BTreeSet::new();
    let mut first_off_spacing: Option<Site> = None;
    let mut radius = BTreeSet::new();
    let mut first_radius: Option<Site> = None;
    let mut font_sizes = BTreeSet::new();
    let mut first_font_size: Option<Site> = None;
    let mut font_families = BTreeSet::new();
    let mut named_families = BTreeSet::new();
    let mut first_font_family: Option<Site> = None;

    for source in sources {
        for rule in &source.css {
            for declaration in &rule.declarations {
                let at = || (source.path.clone(), declaration.line);
                let tokens =
                    || split_top_level(&declaration.value, |byte| byte.is_ascii_whitespace());
                if is_spacing_prop(&declaration.property) {
                    for token in tokens() {
                        if !is_grid_length(token) {
                            continue;
                        }
                        spacing.insert(token.to_string());
                        if off_grid(token) {
                            spacing_off.insert(token.to_string());
                            first_off_spacing.get_or_insert_with(at);
                        }
                    }
                } else if is_radius_prop(&declaration.property) {
                    first_radius.get_or_insert_with(at);
                    for token in tokens() {
                        if is_grid_length(token) {
                            radius.insert(token.to_string());
                        }
                    }
                } else if declaration.is("font-size") {
                    first_font_size.get_or_insert_with(at);
                    font_sizes.insert(declaration.value.trim().to_string());
                } else if declaration.is("font-family") {
                    first_font_family.get_or_insert_with(at);
                    for family in families(&declaration.value) {
                        if is_generic_family(&family) {
                            font_families.insert(family);
                        } else {
                            font_families.insert(family.clone());
                            named_families.insert(family);
                        }
                    }
                }
            }
        }
    }

    let mut omitted: BTreeMap<&'static str, usize> =
        BTreeMap::from([("colors", color_omitted), ("near_duplicates", near_omitted)]);
    let mut cap = |name: &'static str, values: &BTreeSet<String>| -> Vec<String> {
        let mut list: Vec<String> = values.iter().cloned().collect();
        let dropped = list.len().saturating_sub(MAX_VALUES);
        list.truncate(MAX_VALUES);
        if dropped > 0 {
            omitted.insert(name, dropped);
        }
        list
    };
    let (spacing_values, radius_values, font_size_values, font_family_values) = (
        cap("spacing", &spacing),
        cap("radius", &radius),
        cap("font_sizes", &font_sizes),
        cap("font_families", &font_families),
    );

    let near_count = near_duplicates.len() + near_omitted;
    let first_site = |hex: &str| {
        all.iter()
            .find(|builder| builder.color.hex() == hex)
            .map(|builder| (builder.path.clone(), builder.line))
    };
    // 按 id 的字母序压入，输出顺序因此稳定
    let mut flags = Vec::new();
    if named_families.len() > MAX_NAMED_FAMILIES
        && let Some((path, line)) = first_font_family
    {
        flags.push(flag(
            &FONT_COUNT,
            format!(
                "用了 {} 个具名字体，超过 {MAX_NAMED_FAMILIES} 个",
                named_families.len()
            ),
            named_families.len(),
            path,
            line,
        ));
    }
    if near_count > 0
        && let Some((path, line)) = near_duplicates.first().and_then(|pair| first_site(&pair.a))
    {
        flags.push(flag(
            &NEAR_DUPLICATE_COLORS,
            format!("{near_count} 对颜色肉眼几乎分不出差别，多半是同一个令牌被重复定义"),
            near_count,
            path,
            line,
        ));
    }
    if let Some((path, line)) = first_off_spacing {
        flags.push(flag(
            &OFF_SCALE_SPACING,
            format!(
                "{} 个间距值不在 4px 网格上：{}",
                spacing_off.len(),
                preview(&spacing_off)
            ),
            spacing_off.len(),
            path,
            line,
        ));
    }
    if radius.len() > MAX_RADIUS_VALUES
        && let Some((path, line)) = first_radius
    {
        flags.push(flag(
            &RADIUS_ZOO,
            format!("圆角有 {} 种，超过 {MAX_RADIUS_VALUES} 种", radius.len()),
            radius.len(),
            path,
            line,
        ));
    }
    if font_sizes.len() > MAX_TYPE_SIZES
        && let Some((path, line)) = first_font_size
    {
        flags.push(flag(
            &TYPE_SCALE_EXPLOSION,
            format!(
                "字号有 {} 种，超过 {MAX_TYPE_SIZES} 种，说明没有在用字阶",
                font_sizes.len()
            ),
            font_sizes.len(),
            path,
            line,
        ));
    }

    TokenSheet {
        files_scanned: sources.len(),
        colors: color_list,
        near_duplicates,
        spacing: Scale {
            values: spacing_values,
            off_scale: spacing_off.iter().cloned().collect(),
        },
        radius: Scale {
            values: radius_values,
            off_scale: Vec::new(),
        },
        font_sizes: Scale {
            values: font_size_values,
            off_scale: Vec::new(),
        },
        font_families: font_family_values,
        flags,
        omitted,
    }
}

impl TokenSheet {
    /// 失控信号同时作为审计发现输出。
    pub fn push_findings(&self, findings: &mut Vec<Finding>) {
        for flag in &self.flags {
            findings.push(Finding::at(
                flag.rule,
                &flag.path,
                flag.line,
                flag.message.clone(),
            ));
        }
    }
}

fn flag(rule: &'static Rule, message: String, count: usize, path: String, line: usize) -> Flag {
    Flag {
        rule,
        id: rule.id,
        message,
        count,
        path,
        line,
    }
}

fn preview(values: &BTreeSet<String>) -> String {
    values
        .iter()
        .take(8)
        .cloned()
        .collect::<Vec<_>>()
        .join("、")
}

fn near_duplicates(colors: &[ColorBuilder]) -> (Vec<NearDuplicate>, usize) {
    let pool = &colors[..colors.len().min(NEAR_DUPLICATE_POOL)];
    let mut pairs: Vec<(String, String, f64)> = Vec::new();
    for i in 0..pool.len() {
        for j in i + 1..pool.len() {
            let distance = color_distance(pool[i].color, pool[j].color);
            if distance <= NEAR_DISTANCE {
                let (a, b) = (pool[i].color.hex(), pool[j].color.hex());
                let (a, b) = if a <= b { (a, b) } else { (b, a) };
                pairs.push((a, b, distance));
            }
        }
    }
    pairs.sort_by(|x, y| (&x.0, &x.1).cmp(&(&y.0, &y.1)));
    let omitted = pairs.len().saturating_sub(MAX_NEAR_DUPLICATES);
    let list = pairs
        .into_iter()
        .take(MAX_NEAR_DUPLICATES)
        .map(|(a, b, distance)| NearDuplicate {
            a,
            b,
            distance: (distance * 100.0).round() / 100.0,
        })
        .collect();
    (list, omitted)
}

fn is_spacing_prop(property: &str) -> bool {
    matches!(
        property,
        "gap" | "row-gap" | "column-gap" | "top" | "right" | "bottom" | "left" | "inset"
    ) || ["padding", "margin", "inset"]
        .iter()
        .any(|root| property == *root || property.starts_with(&format!("{root}-")))
}

fn is_radius_prop(property: &str) -> bool {
    property == "border-radius"
        || (property.starts_with("border-") && property.ends_with("-radius"))
}

/// 只认 `px` / `rem` 写的长度；`auto`、百分比、`calc()` 这些不参与网格判断。
fn is_grid_length(token: &str) -> bool {
    token
        .strip_suffix("px")
        .or_else(|| token.strip_suffix("rem"))
        .is_some_and(|number| number.parse::<f64>().is_ok())
}

/// 间距是否不在 4px 网格上（rem 按 16px 折算）。
fn off_grid(token: &str) -> bool {
    let Some(px) = to_px(token) else { return false };
    px != 0.0 && ((px - px.round()).abs() > 0.01 || px.round() % 4.0 != 0.0)
}

fn to_px(token: &str) -> Option<f64> {
    match token.strip_suffix("px") {
        Some(number) => number.trim().parse().ok(),
        None => token
            .strip_suffix("rem")
            .and_then(|number| number.trim().parse::<f64>().ok())
            .map(|number| number * 16.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_checks_only_plain_lengths() {
        assert!(is_grid_length("13px") && is_grid_length("0.5rem"));
        assert!(
            !is_grid_length("auto") && !is_grid_length("calc(1px + 2px)") && !is_grid_length("50%")
        );
        assert!(off_grid("13px") && off_grid("1.5px") && off_grid("0.3rem"));
        assert!(!off_grid("16px") && !off_grid("0.5rem") && !off_grid("0px"));
    }

    #[test]
    fn spacing_props_cover_shorthand_and_sides() {
        assert!(
            is_spacing_prop("padding")
                && is_spacing_prop("padding-inline-start")
                && is_spacing_prop("margin-top")
                && is_spacing_prop("gap")
        );
        assert!(!is_spacing_prop("line-height") && !is_spacing_prop("width"));
        assert!(is_radius_prop("border-radius") && is_radius_prop("border-top-left-radius"));
        assert!(!is_radius_prop("border-width"));
    }
}
