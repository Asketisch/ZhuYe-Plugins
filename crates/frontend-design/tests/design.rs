//! `frontend-design` 的集成测试：颜色数学、可访问性与模板化信号审计、设计令牌、设计计划与对比度工具。

use std::path::PathBuf;

use serde_json::{Value, json};
use tempfile::TempDir;
use zhuye_frontend_design::color::{Rgba, contrast_ratio, fix_for_contrast, parse_color};
use zhuye_frontend_design::config::DesignConfig;
use zhuye_frontend_design::{dispatch_tool_at, rule_catalog, tools_json};

fn new_ws() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn put(ws: &TempDir, rel: &str, body: impl AsRef<[u8]>) -> PathBuf {
    let path = ws.path().join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, body).unwrap();
    path
}

fn text(v: &Value) -> String {
    v["content"][0]["text"].as_str().unwrap().to_string()
}

fn call(ws: &TempDir, name: &str, args: Value) -> Value {
    let v = dispatch_tool_at(name, &args, &DesignConfig::default(), ws.path());
    assert_ne!(v["isError"], true, "{name} => {}", text(&v));
    serde_json::from_str(&text(&v)).unwrap()
}

fn fails(ws: &TempDir, name: &str, args: Value) -> String {
    let v = dispatch_tool_at(name, &args, &DesignConfig::default(), ws.path());
    assert_eq!(
        v["isError"],
        true,
        "{name} unexpectedly succeeded: {}",
        text(&v)
    );
    text(&v)
}

fn audit(ws: &TempDir, paths: &[&str]) -> Value {
    call(ws, "design_audit", json!({ "paths": paths }))
}

/// 某个文件里某条规则命中的行号（升序）。
fn lines_in(res: &Value, path: &str, rule: &str) -> Vec<u64> {
    let mut lines: Vec<u64> = res["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["rule"] == rule && f["path"] == path)
        .map(|f| f["line"].as_u64().unwrap())
        .collect();
    lines.sort_unstable();
    lines
}

fn lines_of(res: &Value, rule: &str) -> Vec<u64> {
    let mut lines: Vec<u64> = res["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["rule"] == rule)
        .map(|f| f["line"].as_u64().unwrap())
        .collect();
    lines.sort_unstable();
    lines
}

fn rgba(raw: &str) -> Rgba {
    parse_color(raw).unwrap()
}

fn flag_ids(res: &Value) -> Vec<&str> {
    res["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect()
}

// ───────── 工具与规则目录 ─────────

#[test]
fn tool_catalog_has_five_prefixed_tools() {
    let tools = tools_json()["tools"].as_array().unwrap().clone();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "design_rules",
            "design_contrast",
            "design_tokens",
            "design_audit",
            "design_plan"
        ]
    );
    let readonly: Vec<&str> = tools
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        readonly,
        [
            "design_rules",
            "design_contrast",
            "design_tokens",
            "design_audit"
        ]
    );
    assert!(
        tools
            .iter()
            .all(|t| t["annotations"]["destructiveHint"] == false)
    );
}

#[test]
fn rule_catalog_is_consistent() {
    let rules = rule_catalog();
    let ids: Vec<&str> = rules.iter().map(|r| r.id).collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "rule ids must be unique");
    for rule in rules {
        assert!(
            ["a11y", "contrast", "tells", "tokens", "plan"].contains(&rule.group),
            "{}",
            rule.id
        );
        assert!(
            ["error", "warn", "info"].contains(&rule.severity),
            "{}",
            rule.id
        );
        assert!(!rule.summary.is_empty(), "{}", rule.id);
    }
    for expected in [
        "img-alt",
        "button-name",
        "input-label",
        "link-name",
        "blank-without-rel",
        "focus-outline",
        "reduced-motion",
        "positive-tabindex",
        "html-lang",
        "viewport-meta",
        "heading-order",
        "contrast",
        "cream-terracotta",
        "tinted-black",
        "all-caps-eyebrow",
        "middle-dot-meta",
        "arrow-cta",
        "card-kit",
        "gradient-wash",
        "emoji-icon",
        "default-blue",
        "off-scale-spacing",
        "near-duplicate-colors",
        "type-scale-explosion",
        "font-count",
        "radius-zoo",
        "off-palette",
        "off-type",
    ] {
        assert!(ids.contains(&expected), "missing rule {expected}");
    }
}

// ───────── 颜色 ─────────

#[test]
fn parse_color_accepts_hex_rgb_hsl_and_named_forms() {
    let white = rgba("#ffffff");
    for raw in [
        "#fff",
        "#FFF",
        "rgb(255,255,255)",
        "rgb(255 255 255)",
        "white",
        "hsl(0, 0%, 100%)",
        "hsl(0deg 0% 100%)",
    ] {
        assert_eq!(parse_color(raw), Some(white), "{raw}");
    }
    assert_eq!(rgba("#c96442"), rgba("rgb(201, 100, 66)"));
    assert_eq!(rgba("hsl(120, 100%, 50%)"), rgba("#00ff00"));
    assert!((rgba("#ff000080").a - 0.5).abs() < 0.01);
}

#[test]
fn parse_color_rejects_non_colors() {
    for raw in [
        "",
        "not-a-color",
        "var(--ink)",
        "#12",
        "rgb(a, b, c)",
        "inherit",
        "currentColor",
    ] {
        assert_eq!(parse_color(raw), None, "{raw}");
    }
    let clear = rgba("transparent");
    assert_eq!((clear.r, clear.g, clear.b, clear.a), (0, 0, 0, 0.0));
}

#[test]
fn contrast_ratio_matches_wcag_reference_values() {
    let (black, white) = (rgba("#000000"), rgba("#ffffff"));
    assert!((contrast_ratio(black, white) - 21.0).abs() < 0.01);
    assert!((contrast_ratio(white, white) - 1.0).abs() < 0.001);
    assert!((contrast_ratio(rgba("#767676"), white) - 4.54).abs() < 0.02);
    assert!((contrast_ratio(rgba("#777777"), white) - 4.48).abs() < 0.02);
}

#[test]
fn fix_for_contrast_darkens_text_until_it_passes() {
    let (fg, bg) = (rgba("#777777"), rgba("#ffffff"));
    let fixed = fix_for_contrast(fg, bg, 4.5).unwrap();
    assert!(contrast_ratio(fixed, bg) >= 4.5);
    assert!(fixed.relative_luminance() < fg.relative_luminance());
}

#[test]
fn fix_for_contrast_lightens_text_on_dark_backgrounds() {
    let (fg, bg) = (rgba("#555555"), rgba("#111111"));
    let fixed = fix_for_contrast(fg, bg, 4.5).unwrap();
    assert!(contrast_ratio(fixed, bg) >= 4.5);
    assert!(fixed.relative_luminance() > fg.relative_luminance());
}

#[test]
fn fix_for_contrast_gives_up_on_transparent_or_unreachable_targets() {
    assert_eq!(
        fix_for_contrast(rgba("#777777"), rgba("transparent"), 4.5),
        None
    );
    assert_eq!(
        fix_for_contrast(rgba("#777777"), rgba("#ffffff"), 22.0),
        None
    );
}

// ───────── 审计 ─────────

#[test]
fn audit_flags_accessibility_defects_in_static_html() {
    let ws = new_ws();
    put(
        &ws,
        "index.html",
        "<!doctype html>\n<html>\n<head><title>x</title></head>\n<body>\n  <img src=\"a.png\">\n  \
         <img src=\"b.png\" alt=\"b\">\n  <a href=\"https://example.com\" target=\"_blank\">docs</a>\n  \
         <a href=\"/next\" aria-label=\"Next\"></a>\n  <a href=\"/empty\"></a>\n  \
         <button aria-label=\"Close\"></button>\n  <button></button>\n  <button>Save</button>\n  \
         <input type=\"text\">\n  <input type=\"text\" aria-label=\"Search\">\n  \
         <div tabindex=\"2\">x</div>\n  <h1>Title</h1>\n  <h3>Skipped</h3>\n</body>\n</html>\n",
    );
    let res = audit(&ws, &["index.html"]);
    assert_eq!(res["files_scanned"], 1, "{res}");
    assert_eq!(lines_of(&res, "img-alt"), [5]);
    assert_eq!(lines_of(&res, "blank-without-rel"), [7]);
    assert_eq!(lines_of(&res, "link-name"), [9]);
    assert_eq!(lines_of(&res, "button-name"), [11]);
    assert_eq!(lines_of(&res, "input-label"), [13]);
    assert_eq!(lines_of(&res, "positive-tabindex"), [15]);
    assert_eq!(lines_of(&res, "html-lang"), [2]);
    assert_eq!(lines_of(&res, "viewport-meta"), [2]);
    assert_eq!(lines_of(&res, "heading-order"), [17]);
    let finding = res["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["rule"] == "img-alt")
        .unwrap();
    assert_eq!(
        (
            finding["severity"].as_str(),
            finding["group"].as_str(),
            finding["path"].as_str()
        ),
        (Some("error"), Some("a11y"), Some("index.html"))
    );
    assert!(res["counts"]["error"].as_u64().unwrap() >= 2);
}

#[test]
fn audit_understands_jsx_attributes_and_text() {
    let ws = new_ws();
    put(
        &ws,
        "Card.tsx",
        "export function Card() {\n  return (\n    <article>\n      <img src={logo} alt=\"Logo\" />\n      \
         <img src={icon} />\n      <a href={url} target=\"_blank\" rel=\"noreferrer\">{title}</a>\n      \
         <a href={url} target=\"_blank\">{title} →</a>\n      \
         <button type=\"button\"><span aria-hidden=\"true\">×</span> Close</button>\n      \
         <button onClick={open}><PlusIcon /></button>\n    </article>\n  );\n}\n",
    );
    let res = audit(&ws, &["Card.tsx"]);
    assert_eq!(lines_of(&res, "img-alt"), [5], "{res}");
    assert_eq!(lines_of(&res, "blank-without-rel"), [7]);
    assert_eq!(lines_of(&res, "arrow-cta"), [7]);
    assert_eq!(lines_of(&res, "button-name"), [9]);
}

#[test]
fn audit_computes_contrast_for_token_pairs_and_same_rule_colors() {
    let ws = new_ws();
    put(
        &ws,
        "theme.css",
        ":root {\n  --ink: #777777;\n  --paper: #ffffff;\n  --muted: #767676;\n  --accent: #c96442;\n  \
         --on-accent: #ffffff;\n}\n.body { color: #999999; background-color: #ffffff; }\n",
    );
    let res = audit(&ws, &["theme.css"]);
    // --ink 对 --paper 只有 4.48，--on-accent 对 --accent 是 3.90，.body 里的 #999 只有 2.85；
    // --muted 对 --paper 有 4.54，达标所以不报
    assert_eq!(lines_of(&res, "contrast"), [2, 6, 8], "{res}");
    let findings = res["findings"].as_array().unwrap();
    let ink = findings
        .iter()
        .find(|f| f["rule"] == "contrast" && f["line"] == 2)
        .unwrap();
    assert_eq!(ink["severity"], "warn");
    assert!(
        (ink["ratio"].as_f64().unwrap() - 4.48).abs() < 0.02,
        "{ink}"
    );
    let body = findings
        .iter()
        .find(|f| f["rule"] == "contrast" && f["line"] == 8)
        .unwrap();
    assert_eq!(body["severity"], "error");
}

#[test]
fn audit_requires_a_visible_focus_style_and_reduced_motion() {
    let ws = new_ws();
    put(
        &ws,
        "a.css",
        "a:focus { outline: none; }\n.btn { transition: transform .2s ease; }\n",
    );
    let res = audit(&ws, &["a.css"]);
    assert_eq!(lines_of(&res, "focus-outline"), [1], "{res}");
    assert_eq!(lines_of(&res, "reduced-motion"), [2]);

    put(
        &ws,
        "b.css",
        "a:focus { outline: none; }\n@media (prefers-reduced-motion: reduce) {\n  \
         * { animation: none !important; transition: none !important; }\n}\n\
         .btn:focus-visible { outline: 2px solid #000; }\n",
    );
    let ok = audit(&ws, &["b.css"]);
    assert!(lines_of(&ok, "focus-outline").is_empty(), "{ok}");
    assert!(lines_of(&ok, "reduced-motion").is_empty(), "{ok}");
}

#[test]
fn audit_reports_the_generic_ai_look() {
    let ws = new_ws();
    put(
        &ws,
        "styles.css",
        ":root {\n  --bg: #f4f1ea;\n  --accent: #d97757;\n  --ink: #111111;\n  --blue: #3b82f6;\n}\n\
         .eyebrow {\n  text-transform: uppercase;\n  letter-spacing: .12em;\n  font-size: 12px;\n}\n\
         .eyebrow-2 {\n  text-transform: uppercase;\n  letter-spacing: .1em;\n}\n\
         .card-a { border-radius: 12px; box-shadow: 0 1px 3px rgba(0,0,0,.1); background: linear-gradient(180deg, #fff, #f4f1ea); }\n\
         .card-b { border-radius: 12px; box-shadow: 0 1px 3px rgba(0, 0, 0, 0.1); background: radial-gradient(circle, #fff, #eee); }\n\
         .card-c { border-radius: 12px; box-shadow: 0 1px 3px rgba(0,0,0,0.1); }\n",
    );
    put(
        &ws,
        "landing.html",
        "<p class=\"eyebrow\">OUR MISSION</p>\n<p>Design · Build · Ship</p>\n\
         <a href=\"/start\">Get started →</a>\n<h2>🚀 Launch</h2>\n",
    );
    let res = audit(&ws, &["styles.css", "landing.html"]);
    for rule in [
        "cream-terracotta",
        "tinted-black",
        "default-blue",
        "all-caps-eyebrow",
        "card-kit",
        "gradient-wash",
    ] {
        assert!(
            !lines_in(&res, "styles.css", rule).is_empty(),
            "expected {rule}: {res}"
        );
    }
    assert_eq!(lines_in(&res, "landing.html", "middle-dot-meta"), [2]);
    assert_eq!(lines_in(&res, "landing.html", "arrow-cta"), [3]);
    assert_eq!(lines_in(&res, "landing.html", "emoji-icon"), [4]);
    assert!(lines_in(&res, "landing.html", "card-kit").is_empty());
}

#[test]
fn audit_checks_the_implementation_against_a_saved_plan() {
    let ws = new_ws();
    call(
        &ws,
        "design_plan",
        json!({
            "action": "save",
            "id": "harbor",
            "brief": "为渔港拍卖行做的行情看板",
            "palette": { "ink": "#1b1b1b", "paper": "#f6f3ec", "sea": "#0b6e6e" },
            "type": { "display": "Fraunces", "body": "Inter" },
            "self_review": {
                "generic_risk": "海蓝色容易变成又一张 SaaS 仪表盘",
                "changes": "把强调色从蓝移到墨绿，标题改用衬线"
            }
        }),
    );
    put(
        &ws,
        "site.css",
        ":root {\n  --ink: #1b1b1b;\n  --paper: #f6f3ec;\n  --sea: #0b6e6e;\n  --stray: #d97757;\n}\n\
         h1 { font-family: \"Fraunces\", serif; }\np { font-family: Inter, \"Roboto\", sans-serif; }\n",
    );
    let res = call(
        &ws,
        "design_audit",
        json!({ "paths": ["site.css"], "plan": "harbor" }),
    );
    assert_eq!(res["plan_status"], "reviewed", "{res}");
    assert_eq!(lines_in(&res, "site.css", "off-palette"), [5], "{res}");
    assert_eq!(lines_in(&res, "site.css", "off-type"), [8]);
}

// ───────── 设计令牌 ─────────

#[test]
fn tokens_summarise_the_token_sheet() {
    let ws = new_ws();
    put(
        &ws,
        "ui.css",
        ".a { color: #333; border-color: #333333; padding: 13px 16px; margin: 0.5rem; }\n\
         .b { background: rgb(51, 51, 51); border-radius: 12px; font-size: 14px; font-family: Inter, sans-serif; }\n\
         .c { font-size: 15px; font-family: \"Roboto Mono\", monospace; border-radius: 2rem; }\n",
    );
    let res = call(&ws, "design_tokens", json!({ "paths": ["ui.css"] }));
    let colors = res["colors"].as_array().unwrap();
    assert_eq!(colors.len(), 1, "{res}");
    assert_eq!(
        (
            colors[0]["hex"].as_str(),
            colors[0]["spellings"].as_u64(),
            colors[0]["uses"].as_u64(),
        ),
        (Some("#333333"), Some(3), Some(3))
    );
    assert_eq!(res["spacing"]["values"], json!(["0.5rem", "13px", "16px"]));
    assert_eq!(res["spacing"]["off_scale"], json!(["13px"]));
    assert_eq!(res["radius"]["values"], json!(["12px", "2rem"]));
    assert_eq!(res["font_sizes"]["values"], json!(["14px", "15px"]));
    assert_eq!(
        res["font_families"],
        json!(["Inter", "Roboto Mono", "monospace", "sans-serif"])
    );
    assert_eq!(flag_ids(&res), ["off-scale-spacing"], "{res}");

    // 令牌清单是纯只读工具：不提供写文件入口，只读标注才可信
    let tools = tools_json()["tools"].as_array().unwrap().clone();
    let tokens = tools.iter().find(|t| t["name"] == "design_tokens").unwrap();
    assert!(
        tokens["inputSchema"]["properties"]
            .get("output_path")
            .is_none(),
        "{tokens}"
    );
}

#[test]
fn tokens_flag_near_duplicates_and_runaway_scales() {
    let ws = new_ws();
    let mut css = String::from(".a { color: #f4f1ea; }\n.b { color: #f5f2eb; }\n");
    for i in 0..10 {
        css.push_str(&format!(
            ".s{i} {{ font-size: {}px; border-radius: {}px; }}\n",
            11 + i,
            i
        ));
    }
    for family in ["Alpha", "Beta", "Gamma", "Delta"] {
        css.push_str(&format!(".f-{family} {{ font-family: {family}; }}\n"));
    }
    put(&ws, "big.css", css);
    let res = call(&ws, "design_tokens", json!({ "paths": ["big.css"] }));
    let pairs: Vec<Value> = res["near_duplicates"].as_array().unwrap().clone();
    assert_eq!(
        (pairs.len(), pairs[0]["a"].as_str(), pairs[0]["b"].as_str(),),
        (1, Some("#f4f1ea"), Some("#f5f2eb")),
        "{res}"
    );
    assert_eq!(
        flag_ids(&res),
        [
            "font-count",
            "near-duplicate-colors",
            "radius-zoo",
            "type-scale-explosion"
        ],
        "{res}"
    );
}

// ───────── 对比度工具 ─────────

#[test]
fn contrast_tool_reports_wcag_levels_and_a_fix() {
    let ws = new_ws();
    let res = call(
        &ws,
        "design_contrast",
        json!({ "pairs": [["#777777", "#ffffff"], ["#ffffff", "#0b6e6e"]] }),
    );
    let results = res["results"].as_array().unwrap();
    assert!(
        (results[0]["ratio"].as_f64().unwrap() - 4.48).abs() < 0.02,
        "{res}"
    );
    assert_eq!(
        (
            results[0]["aa_normal"].clone(),
            results[0]["aa_large"].clone(),
            results[0]["fix"].is_null()
        ),
        (json!(false), json!(true), false)
    );
    assert_eq!(results[1]["aa_normal"], true, "{res}");
    assert!(results[1]["fix"].is_null());
    let bad = fails(
        &ws,
        "design_contrast",
        json!({ "pairs": [["#777777", "not-a-color"]] }),
    );
    assert!(bad.contains("not-a-color"), "{bad}");
    assert!(fails(&ws, "design_contrast", json!({})).contains("pairs"));
}

// ───────── 设计计划 ─────────

#[test]
fn design_plan_round_trips_and_validates() {
    let ws = new_ws();
    let saved = call(
        &ws,
        "design_plan",
        json!({
            "action": "save",
            "id": "harbor",
            "brief": "渔港行情看板",
            "palette": { "sea": "#0b6e6e" },
            "principles": ["一个主角"]
        }),
    );
    assert_eq!(saved["status"], "draft");
    assert!(ws.path().join(".zhuye/design/plans/harbor.json").is_file());
    let got = call(
        &ws,
        "design_plan",
        json!({ "action": "get", "id": "harbor" }),
    );
    assert_eq!(got["plan"]["palette"]["sea"], "#0b6e6e");
    assert_eq!(got["plan"]["principles"], json!(["一个主角"]));

    let auto = call(
        &ws,
        "design_plan",
        json!({ "action": "save", "brief": "自动编号" }),
    );
    assert_eq!(auto["id"], "plan-001");
    let listed = call(&ws, "design_plan", json!({ "action": "list" }));
    let ids: Vec<&str> = listed["plans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["harbor", "plan-001"]);
    assert_eq!(
        call(
            &ws,
            "design_plan",
            json!({ "action": "delete", "id": "harbor" })
        )["deleted"],
        "harbor"
    );
    assert_eq!(
        call(&ws, "design_plan", json!({ "action": "list" }))["plans"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    assert!(
        fails(
            &ws,
            "design_plan",
            json!({ "action": "get", "id": "ghost" })
        )
        .contains("ghost")
    );
    assert!(fails(&ws, "design_plan", json!({ "action": "nuke" })).contains("action"));
    assert!(
        fails(
            &ws,
            "design_plan",
            json!({ "action": "save", "id": "../x", "brief": "b" })
        )
        .contains("id")
    );
    assert!(fails(&ws, "design_plan", json!({ "action": "save", "brief": "" })).contains("brief"));
    let bad_color = fails(
        &ws,
        "design_plan",
        json!({ "action": "save", "brief": "b", "palette": { "sea": "bluish" } }),
    );
    assert!(bad_color.contains("bluish"), "{bad_color}");
}

#[test]
fn a_reviewed_plan_requires_a_real_self_review() {
    let ws = new_ws();
    let err = fails(
        &ws,
        "design_plan",
        json!({
            "action": "save",
            "brief": "b",
            "self_review": { "generic_risk": "", "changes": "改了字体" }
        }),
    );
    assert!(err.contains("自审"), "{err}");
}

// ───────── 路径、参数与输出边界 ─────────

#[test]
fn tools_confine_paths_and_validate_arguments() {
    let ws = new_ws();
    let outside = tempfile::tempdir().unwrap();
    let ext = outside.path().join("x.html");
    std::fs::write(&ext, "<img src=\"a\">\n").unwrap();
    let err = fails(
        &ws,
        "design_audit",
        json!({ "paths": [ext.to_string_lossy()] }),
    );
    assert!(err.contains("工作区"), "{err}");
    let up = fails(&ws, "design_audit", json!({ "paths": ["../x.html"] }));
    assert!(up.contains("工作区"), "{up}");
    assert!(fails(&ws, "design_audit", json!({})).contains("paths"));
    assert!(
        fails(
            &ws,
            "design_audit",
            json!({ "paths": ["a.css"], "groups": ["vibes"] })
        )
        .contains("groups")
    );
    assert!(
        fails(
            &ws,
            "design_audit",
            json!({ "paths": ["a.css"], "plan": "ghost" })
        )
        .contains("ghost")
    );
    assert!(
        fails(&ws, "design_audit", json!({ "paths": ["missing.css"] })).contains("missing.css")
    );
    assert!(fails(&ws, "design_nope", json!({})).contains("design_nope"));
}

#[test]
fn audit_walks_directories_and_skips_generated_files() {
    let ws = new_ws();
    put(
        &ws,
        "src/A.tsx",
        "export const A = () => <img src={a} />;\n",
    );
    put(&ws, "node_modules/pkg/index.js", "const x = 1;\n");
    // dist/ 整个目录被排除规则剪掉，根本不会走到文件；放在普通目录里的压缩产物才会被点名
    put(
        &ws,
        "public/vendor/bundle.min.js",
        format!("const a=\"{}\";\n", "x".repeat(200_000)),
    );
    put(&ws, "assets/logo.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00");
    put(&ws, "notes.txt", "not front end\n");
    put(&ws, "node_modules/x.css", ".a { outline: none; }\n");
    let res = audit(&ws, &["."]);
    assert_eq!(res["files_scanned"], 1, "{res}");
    let skipped: Vec<&str> = res["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        skipped,
        ["assets/logo.png", "public/vendor/bundle.min.js"],
        "{res}"
    );
    assert_eq!(lines_in(&res, "src/A.tsx", "img-alt"), [1]);
}

#[test]
fn group_filters_only_run_their_own_rules() {
    let ws = new_ws();
    put(
        &ws,
        "styles.css",
        "a:focus { outline: none; }\n.card { transition: all .2s; }\n\
         .eyebrow { text-transform: uppercase; letter-spacing: .1em; }\n\
         .x { padding: 13px; color: #777777; background: #ffffff; }\n",
    );
    put(
        &ws,
        "index.html",
        "<html><body>\n<img src=\"a\">\n<a href=\"/x\">Go →</a>\n<p>a · b · c</p>\n<h2>🚀 go</h2>\n</body></html>\n",
    );
    for (group, rule) in [
        ("a11y", "img-alt"),
        ("contrast", "contrast"),
        ("tells", "arrow-cta"),
        ("tokens", "off-scale-spacing"),
    ] {
        let res = call(
            &ws,
            "design_audit",
            json!({ "paths": ["."], "groups": [group] }),
        );
        let leaked: Vec<&str> = res["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| finding["group"].as_str().unwrap())
            .filter(|found| *found != group)
            .collect();
        assert!(leaked.is_empty(), "{group} 分组泄漏了别的分组: {leaked:?}");
        assert!(
            !lines_of(&res, rule).is_empty(),
            "{group} should report {rule}: {res}"
        );
    }
    let everything = audit(&ws, &["."]);
    for rule in [
        "img-alt",
        "contrast",
        "arrow-cta",
        "middle-dot-meta",
        "emoji-icon",
        "off-scale-spacing",
    ] {
        assert!(
            !lines_of(&everything, rule).is_empty(),
            "full audit should report {rule}"
        );
    }
}

#[test]
fn audit_output_is_bounded() {
    let ws = new_ws();
    for i in 0..60 {
        put(&ws, &format!("p{i}.html"), "<img src=\"a\">\n");
    }
    let res = call(
        &ws,
        "design_audit",
        json!({ "paths": ["."], "max_findings": 20 }),
    );
    assert_eq!(res["findings"].as_array().unwrap().len(), 20);
    assert_eq!(res["truncated"], true, "{res}");
    assert_eq!(res["by_rule"]["img-alt"], 60);
    assert_eq!(res["counts"]["error"], 60);
}

#[test]
fn audit_findings_respect_a_byte_budget() {
    let ws = new_ws();
    for i in 0..600 {
        put(&ws, &format!("p{i}.html"), "<img src=\"a\">\n");
    }
    let raw = dispatch_tool_at(
        "design_audit",
        &json!({ "paths": ["."], "max_findings": 500 }),
        &DesignConfig::default(),
        ws.path(),
    );
    let text = text(&raw);
    assert!(!text.contains("输出已截断"), "JSON 本身必须保持可解析");
    assert!(text.len() < 128 * 1024, "{} 字节", text.len());
    let res: Value = serde_json::from_str(&text).unwrap();
    let shown = res["findings"].as_array().unwrap().len();
    assert!((100..500).contains(&shown), "{shown}");
    assert_eq!(res["truncated"], true, "{res}");
    assert_eq!(res["by_rule"]["img-alt"], 600);
    assert_eq!(res["counts"]["error"], 600);
}

#[test]
fn token_lists_are_capped() {
    let ws = new_ws();
    let mut css = String::new();
    for i in 0..250 {
        css.push_str(&format!(".c{i} {{ color: #{i:06x}; }}\n"));
    }
    put(&ws, "many.css", css);
    let res = call(&ws, "design_tokens", json!({ "paths": ["many.css"] }));
    assert_eq!(res["colors"].as_array().unwrap().len(), 200);
    assert_eq!(res["omitted"]["colors"], 50, "{res}");
    assert!(res["near_duplicates"].as_array().unwrap().len() <= 50);
}
