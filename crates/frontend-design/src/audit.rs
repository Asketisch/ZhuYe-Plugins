//! 文件收集与审计编排：读文件、解析样式与标记、跑规则、裁剪输出。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::Serialize;
use serde_json::{Value, json};
use zhuye_plugin_mcp::{opt_bool, opt_str, opt_u64};

use crate::a11y::audit_markup;
use crate::color::{contrast_ratio, fix_for_contrast, parse_color};
use crate::config::DesignConfig;
use crate::css;
use crate::markup::{self, Markup};
use crate::plan::{self, DesignPlan};
use crate::rules::{self, Finding, GROUPS, Source, collect_sites};
use crate::tokens::{self, TokenSheet};

const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_LINE_BYTES: usize = 100 * 1024;
const MAX_SKIPPED: usize = 50;
const DEFAULT_MAX_FINDINGS: u64 = 100;
/// 留给发现列表的字节预算（按美化输出后的体积计），其余字段远小于这个数。
const FINDINGS_BUDGET: usize = 88 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    /// 标记文件；`top_level_text` 为真时标签之外的文字也算界面文案。
    Markup {
        top_level_text: bool,
    },
    Style,
    /// 图片、字体、音视频这类二进制资源。
    Asset,
}

fn classify(path: &Path) -> Option<Kind> {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)?;
    Some(match ext.as_str() {
        "html" | "htm" | "xhtml" | "vue" | "svelte" | "astro" => Kind::Markup {
            top_level_text: true,
        },
        "jsx" | "tsx" => Kind::Markup {
            top_level_text: false,
        },
        "css" | "scss" | "less" | "pcss" | "postcss" => Kind::Style,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "ico" | "bmp" | "woff" | "woff2"
        | "ttf" | "otf" | "eot" | "mp4" | "webm" | "mp3" | "wav" | "pdf" | "zip" => Kind::Asset,
        _ => return None,
    })
}

/// 排除规则：Glob 匹配文件；以 `/**` 结尾且前缀不含通配符的规则同时用来整目录剪枝。
struct Exclusion {
    files: GlobSet,
    dirs: Vec<String>,
}

impl Exclusion {
    fn parse(patterns: &[String]) -> Self {
        let mut builder = GlobSetBuilder::new();
        let mut dirs = Vec::new();
        for pattern in patterns {
            let pattern = pattern.trim();
            if pattern.is_empty() {
                continue;
            }
            if let Some(literal) = pattern
                .strip_suffix("/**")
                .filter(|literal| !literal.contains(['*', '?', '{', '[', '!']))
            {
                dirs.push(literal.trim_start_matches("./").to_string());
            }
            let anchored = if pattern.starts_with("**/") {
                pattern.to_string()
            } else {
                format!("**/{pattern}")
            };
            // 写错的 Glob 直接跳过：排除规则失效只会多审一些文件，不该让整个调用失败
            if let Ok(glob) = Glob::new(&anchored) {
                builder.add(glob);
            }
        }
        Self {
            files: builder.build().unwrap_or_default(),
            dirs,
        }
    }

    fn prunes(&self, dir: &str) -> bool {
        self.dirs
            .iter()
            .any(|literal| dir == literal || dir.ends_with(&format!("/{literal}")))
    }

    fn excludes(&self, file: &str) -> bool {
        self.files.is_match(file)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Skipped {
    pub path: String,
    pub reason: &'static str,
}

struct Collected {
    files: Vec<(PathBuf, Kind)>,
    skipped: Vec<Skipped>,
    skipped_more: usize,
    /// 因为达到 `max_files` 而没有继续收集。
    full: bool,
}

fn push_skipped(skipped: &mut Vec<Skipped>, more: &mut usize, path: &str, reason: &'static str) {
    if skipped.len() < MAX_SKIPPED {
        skipped.push(Skipped {
            path: clip_path(path),
            reason,
        });
    } else {
        *more += 1;
    }
}

/// 收集要审计的文件：目录会递归展开，显式给出的单个文件不看排除规则。
fn collect(
    workspace: &Path,
    raw_paths: &[String],
    cfg: &DesignConfig,
) -> Result<Collected, String> {
    let exclusion = Exclusion::parse(&cfg.exclude_patterns());
    let mut collected = Collected {
        files: Vec::new(),
        skipped: Vec::new(),
        skipped_more: 0,
        full: false,
    };
    let root = canonical_root(workspace);
    for raw in raw_paths {
        let path = resolve_in(&root, raw)?;
        if !path.exists() {
            return Err(format!("路径不存在: {raw}"));
        }
        if path.is_dir() {
            walk(
                &path,
                workspace,
                &exclusion,
                cfg.max_files as usize,
                &mut collected,
            )?;
            continue;
        }
        match classify(&path) {
            Some(kind @ (Kind::Markup { .. } | Kind::Style)) => collected.files.push((path, kind)),
            Some(Kind::Asset) => push_skipped(
                &mut collected.skipped,
                &mut collected.skipped_more,
                &rel_path(workspace, &path),
                "二进制资源，不做界面审计",
            ),
            None => {
                return Err(format!(
                    "不支持的文件类型: {raw}（只审计 html / vue / svelte / astro / jsx / tsx 与 css / scss / less）"
                ));
            }
        }
    }
    collected.files.sort_by(|a, b| a.0.cmp(&b.0));
    collected.files.dedup_by(|a, b| a.0 == b.0);
    collected.skipped.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(collected)
}

fn walk(
    dir: &Path,
    workspace: &Path,
    exclusion: &Exclusion,
    limit: usize,
    out: &mut Collected,
) -> Result<(), String> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("读取目录 {} 失败: {e}", dir.display()))?;
    let mut children: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    children.sort();
    for child in children {
        // 不跟随符号链接，避免在链接环里打转
        let is_dir = std::fs::symlink_metadata(&child).is_ok_and(|meta| meta.is_dir());
        let rel = rel_path(workspace, &child);
        if is_dir {
            if !exclusion.prunes(&rel) {
                walk(&child, workspace, exclusion, limit, out)?;
            }
            continue;
        }
        // 压缩产物没有可读的结构：点名说明，而不是悄悄跳过
        if is_minified(&child) {
            push_skipped(
                &mut out.skipped,
                &mut out.skipped_more,
                &rel,
                "压缩产物（*.min.*），请审计源码",
            );
            continue;
        }
        match classify(&child) {
            Some(kind @ (Kind::Markup { .. } | Kind::Style)) => {
                if out.files.len() >= limit {
                    out.full = true;
                    return Ok(());
                }
                // 被排除规则命中的源文件静默忽略（例如用户自己配置忽略 generated/）
                if !exclusion.excludes(&rel) {
                    out.files.push((child, kind));
                }
            }
            Some(Kind::Asset) => push_skipped(
                &mut out.skipped,
                &mut out.skipped_more,
                &rel,
                "二进制资源，不做界面审计",
            ),
            None => {}
        }
    }
    Ok(())
}

fn is_minified(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.contains(".min."))
}

struct Loaded {
    rel: String,
    kind: Kind,
    content: String,
}

fn load_all(
    files: &[(PathBuf, Kind)],
    workspace: &Path,
    skipped: &mut Vec<Skipped>,
    more: &mut usize,
) -> Vec<Loaded> {
    let mut loaded = Vec::new();
    for (path, kind) in files {
        let rel = rel_path(workspace, path);
        let mut skip = |reason: &'static str| push_skipped(skipped, more, &rel, reason);
        let Ok(bytes) = std::fs::read(path) else {
            skip("读取失败");
            continue;
        };
        if bytes.len() > MAX_FILE_BYTES {
            skip("文件超过 1 MiB");
            continue;
        }
        if bytes[..bytes.len().min(8192)].contains(&0) {
            skip("二进制文件");
            continue;
        }
        let Ok(content) = String::from_utf8(bytes) else {
            skip("不是 UTF-8 文本");
            continue;
        };
        if content.split('\n').any(|line| line.len() > MAX_LINE_BYTES) {
            skip("单行超过 100 KiB，疑似生成物或压缩产物");
            continue;
        }
        loaded.push(Loaded {
            rel,
            kind: *kind,
            content,
        });
    }
    loaded
}

fn build_sources(loaded: &[Loaded]) -> Vec<Source<'_>> {
    loaded
        .iter()
        .map(|file| {
            let mut css_rules = Vec::new();
            let markup = match file.kind {
                Kind::Style => {
                    css_rules = css::parse_css(&file.content);
                    Markup::default()
                }
                Kind::Markup { top_level_text } => {
                    let markup = markup::parse_markup(&file.content, top_level_text);
                    for (offset, block) in &markup.styles {
                        let base = file.content[..*offset]
                            .bytes()
                            .filter(|&byte| byte == b'\n')
                            .count();
                        css_rules.extend(css::parse_css_at(block, base));
                    }
                    // 内联 style 也算样式：行号取元素所在行
                    for element in &markup.elements {
                        if let Some(style) = element.attr("style") {
                            let declarations = css::parse_inline_style(style, element.line);
                            if !declarations.is_empty() {
                                css_rules.push(css::Rule {
                                    selector: format!("<{} style>", element.name),
                                    line: element.line,
                                    parents: Vec::new(),
                                    declarations,
                                });
                            }
                        }
                    }
                    markup
                }
                Kind::Asset => Markup::default(),
            };
            Source {
                path: file.rel.clone(),
                css: css_rules,
                markup,
            }
        })
        .collect()
}

/// 收集并读完的一棵源码树；解析结果由调用方用 `build_sources` 从 `loaded` 借出来。
struct Tree {
    loaded: Vec<Loaded>,
    skipped: Vec<Skipped>,
    skipped_more: usize,
    full: bool,
}

/// 读取一棵源码树：收集、读盘、解析，供审计与令牌盘点共用。
fn read_tree(workspace: &Path, cfg: &DesignConfig, args: &Value) -> Result<Tree, String> {
    let raw_paths = str_array(args, "paths")?.ok_or_else(|| "缺少必需参数 `paths`".to_string())?;
    if raw_paths.is_empty() {
        return Err("`paths` 不能为空".to_string());
    }
    let collected = collect(workspace, &raw_paths, cfg)?;
    let mut skipped = collected.skipped;
    let mut more = collected.skipped_more;
    let loaded = load_all(&collected.files, workspace, &mut skipped, &mut more);
    Ok(Tree {
        loaded,
        skipped,
        skipped_more: more,
        full: collected.full,
    })
}

pub fn audit_tool(workspace: &Path, cfg: &DesignConfig, args: &Value) -> Result<Value, String> {
    let groups = Groups::parse(args)?;
    let max_findings = opt_u64(args, "max_findings", DEFAULT_MAX_FINDINGS).clamp(1, 500) as usize;
    // 没指定计划时对照最近更新的一份，这样「先存计划再写代码」的流程不必每次重复传 id
    let plan = match opt_str(args, "plan") {
        Some(id) => Some(plan::load(workspace, id)?),
        None => plan::newest(workspace),
    };
    let tree = read_tree(workspace, cfg, args)?;
    let sources = build_sources(&tree.loaded);
    let sites = collect_sites(&sources);

    let mut findings = Vec::new();
    if groups.a11y {
        for source in &sources {
            audit_markup(&source.path, &source.markup, &mut findings);
        }
        rules::audit_css_a11y(&sources, &mut findings);
    }
    if groups.contrast {
        rules::audit_contrast(&sources, &sites, &mut findings);
    }
    if groups.tells {
        rules::audit_tells(&sources, &sites, &mut findings);
    }
    if groups.tokens {
        tokens::build_sheet(&sources, &sites).push_findings(&mut findings);
    }
    if let Some(plan) = &plan
        && groups.plan
    {
        rules::audit_plan(&sources, &sites, plan, &mut findings);
    }
    Ok(summarize(
        sources.len(),
        findings,
        max_findings,
        tree.skipped,
        tree.skipped_more,
        tree.full,
        plan.as_ref(),
    ))
}

fn summarize(
    files_scanned: usize,
    mut findings: Vec<Finding>,
    max_findings: usize,
    skipped: Vec<Skipped>,
    skipped_more: usize,
    full: bool,
    plan: Option<&DesignPlan>,
) -> Value {
    // 同一位置同一句话只报一次（同规则的不同来源可能重复命中）
    findings.sort_by(|a, b| {
        (&a.rule, &a.path, a.line, &a.message).cmp(&(&b.rule, &b.path, b.line, &b.message))
    });
    findings.dedup_by(|a, b| {
        a.rule == b.rule && a.path == b.path && a.line == b.line && a.message == b.message
    });

    let mut by_rule: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut counts: BTreeMap<&'static str, usize> =
        BTreeMap::from([("error", 0), ("warn", 0), ("info", 0)]);
    for finding in &findings {
        *by_rule.entry(finding.rule).or_default() += 1;
        *counts.entry(finding.severity).or_default() += 1;
    }
    // 严重的排前面，其次按位置，方便逐文件处理
    findings.sort_by(|a, b| {
        severity_rank(a.severity)
            .cmp(&severity_rank(b.severity))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.rule.cmp(b.rule))
    });
    let total = findings.len();
    let (shown, truncated) = clip_findings(findings, max_findings);

    let mut out = json!({
        "files_scanned": files_scanned,
        "skipped": skipped,
        "counts": counts,
        "by_rule": by_rule,
        "total_findings": total,
        "truncated": truncated,
        "findings": shown,
    });
    out["plan_status"] = json!(plan.map_or("none", DesignPlan::status_name));
    if let Some(plan) = plan {
        out["plan_id"] = json!(plan.id);
    }
    if skipped_more > 0 {
        out["skipped_more"] = json!(skipped_more);
    }
    if full {
        out["files_limited"] = json!(true);
    }
    out
}

/// 条数与字节双重上限：单条发现再宽，整份输出也不会逼近 MCP 的 128 KiB 截断线。
fn clip_findings(findings: Vec<Finding>, max_findings: usize) -> (Vec<Finding>, bool) {
    let mut used = 0usize;
    let mut kept = Vec::new();
    for finding in findings {
        let size = serde_json::to_string_pretty(&finding).map_or(512, |text| text.len() + 2);
        if kept.len() >= max_findings || used + size > FINDINGS_BUDGET {
            return (kept, true);
        }
        used += size;
        kept.push(finding);
    }
    (kept, false)
}

fn severity_rank(severity: &str) -> u8 {
    match severity {
        "error" => 0,
        "warn" => 1,
        _ => 2,
    }
}

/// 令牌清单只读：各列表都有条数上限，整份输出不会逼近截断线，所以不提供写文件入口，
/// 这样它的只读标注才是真的。
pub fn tokens_tool(workspace: &Path, cfg: &DesignConfig, args: &Value) -> Result<Value, String> {
    let tree = read_tree(workspace, cfg, args)?;
    let sources = build_sources(&tree.loaded);
    let sites = collect_sites(&sources);
    let sheet = build_sheet(&sources, &sites);
    serde_json::to_value(&sheet).map_err(|e| format!("序列化令牌清单失败: {e}"))
}

pub fn contrast_tool(args: &Value) -> Result<Value, String> {
    let large = opt_bool(args, "large", false);
    let target = if large { 3.0 } else { 4.5 };
    let pairs = args
        .get("pairs")
        .and_then(Value::as_array)
        .ok_or_else(|| "缺少必需参数 `pairs`（[[文字色, 背景色], ...]）".to_string())?;
    if pairs.is_empty() {
        return Err("`pairs` 不能为空".to_string());
    }
    let mut results = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let Some(pair) = pair.as_array().filter(|pair| pair.len() == 2) else {
            return Err("`pairs` 的每一项都要是 [文字色, 背景色]".to_string());
        };
        let text = pair[0].as_str().unwrap_or_default().trim();
        let background = pair[1].as_str().unwrap_or_default().trim();
        let foreground =
            parse_color(text).ok_or_else(|| format!("`pairs` 里的文字色无法识别: {text}"))?;
        let backdrop = parse_color(background)
            .ok_or_else(|| format!("`pairs` 里的背景色无法识别: {background}"))?;
        let ratio = contrast_ratio(foreground, backdrop);
        let fix = (ratio < target)
            .then(|| fix_for_contrast(foreground, backdrop, target))
            .flatten()
            .map(|color| color.hex());
        results.push(json!({
            "foreground": foreground.hex(),
            "background": backdrop.hex(),
            "ratio": (ratio * 100.0).round() / 100.0,
            "aa_normal": ratio >= 4.5,
            "aa_large": ratio >= 3.0,
            "aaa_normal": ratio >= 7.0,
            "aaa_large": ratio >= 4.5,
            "fix": fix,
        }));
    }
    Ok(json!({ "large": large, "results": results }))
}

/// `groups` 参数：缺省时全部规则都跑。
struct Groups {
    a11y: bool,
    contrast: bool,
    tells: bool,
    tokens: bool,
    plan: bool,
}

impl Groups {
    fn parse(args: &Value) -> Result<Self, String> {
        let all = Self {
            a11y: true,
            contrast: true,
            tells: true,
            tokens: true,
            plan: true,
        };
        let Some(raw) = args.get("groups").filter(|value| !value.is_null()) else {
            return Ok(all);
        };
        let Some(items) = raw.as_array() else {
            return Err("`groups` 必须是字符串数组".to_string());
        };
        let mut groups = Self {
            a11y: false,
            contrast: false,
            tells: false,
            tokens: false,
            plan: false,
        };
        for item in items {
            match item.as_str().map(str::trim) {
                Some("a11y") => groups.a11y = true,
                Some("contrast") => groups.contrast = true,
                Some("tells") => groups.tells = true,
                Some("tokens") => groups.tokens = true,
                Some("plan") => groups.plan = true,
                Some(other) => {
                    return Err(format!(
                        "`groups` 里有未知的规则分组: {other}（可用 {}）",
                        GROUPS.join(" / ")
                    ));
                }
                None => return Err("`groups` 必须是字符串数组".to_string()),
            }
        }
        Ok(groups)
    }
}

/// 字符串数组参数；也接受单个字符串。缺省时返回 `None`，类型不对时报错。
fn str_array(args: &Value, key: &str) -> Result<Option<Vec<String>>, String> {
    let items = match args.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(items)) => items,
        Some(Value::String(single)) => return Ok(Some(vec![single.trim().to_string()])),
        Some(_) => return Err(format!("`{key}` 必须是字符串数组")),
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item.as_str().map(str::trim) {
            Some("") => {}
            Some(text) => out.push(text.to_string()),
            None => return Err(format!("`{key}` 必须是字符串数组")),
        }
    }
    Ok(Some(out))
}

/// 规范化后的工作区根；拿不到时原样返回。
fn canonical_root(workspace: &Path) -> PathBuf {
    workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf())
}

/// 把用户给的路径解析成工作区内的绝对路径。目标还不存在时，取最近一级存在的祖先做规范化，
/// 再把剩下的部分接回去比较，所以「准备新建的输出文件」不会被符号链接环境误判成越界。
fn resolve_in(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("路径不能为空".to_string());
    }
    let absolute = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        root.join(raw)
    };
    let mut ancestor = absolute.as_path();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !ancestor.exists() {
        match (ancestor.parent(), ancestor.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_os_string());
                ancestor = parent;
            }
            _ => break,
        }
    }
    let mut normalized = ancestor
        .canonicalize()
        .map_err(|e| format!("无法规范化路径 {}: {e}", absolute.display()))?;
    for part in tail.into_iter().rev() {
        // 尚不存在的部分里不该再有 `..`：有就按词法抵消，结果仍然必须落在根目录之内
        if part == ".." {
            normalized.pop();
        } else if part != "." {
            normalized.push(part);
        }
    }
    if !normalized.starts_with(root) {
        return Err(format!(
            "安全限制：路径 {raw} 超出当前工作区 {}",
            root.display()
        ));
    }
    Ok(absolute)
}

/// 相对工作区的路径，统一用 `/` 分隔；实在相对不了就原样返回。
fn rel_path(base: &Path, path: &Path) -> String {
    let slash = |path: &Path| path.to_string_lossy().replace('\\', "/");
    if let Ok(relative) = path.strip_prefix(base) {
        return slash(relative);
    }
    if let (Ok(base), Ok(path)) = (base.canonicalize(), path.canonicalize())
        && let Ok(relative) = path.strip_prefix(&base)
    {
        return slash(relative);
    }
    slash(path)
}

fn clip_path(path: &str) -> String {
    path.chars().take(200).collect()
}

fn build_sheet(sources: &[Source<'_>], sites: &[rules::ColorSite<'_>]) -> TokenSheet {
    tokens::build_sheet(sources, sites)
}
