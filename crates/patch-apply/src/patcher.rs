//! 全有或全无（all-or-nothing）多文件 Unified Diff 解析与原子应用引擎。

use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};
use zhuye_plugin_mcp::{atomic_write_bytes, canonicalize_with_ancestor, strip_verbatim_prefix};

use crate::config::PatchConfig;

#[derive(Debug, Clone)]
pub struct FilePatch {
    pub old_path: String,
    pub new_path: String,
    pub hunks: Vec<Hunk>,
}

#[derive(Debug, Clone)]
pub struct Hunk {
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub lines: Vec<HunkLine>,
}

#[derive(Debug, Clone)]
pub enum HunkLine {
    Context(String),
    Remove(String),
    Add(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct FileApplyPlan {
    pub path: String,
    pub action: &'static str, // create | modify | delete
    pub added: usize,
    pub removed: usize,
    pub hunks: usize,
    pub fuzz_used: bool,
}

enum PlannedWrite {
    Write {
        abs: PathBuf,
        bytes: Vec<u8>,
        action: &'static str,
    },
    Delete {
        abs: PathBuf,
    },
}

/// 解析 unified diff 文本为多文件补丁结构。
pub fn parse_unified_diff(diff: &str) -> Result<Vec<FilePatch>, String> {
    let mut patches = Vec::new();
    let lines: Vec<&str> = diff.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        if let Some(old_raw) = lines[i].strip_prefix("--- ") {
            if i + 1 >= lines.len() || !lines[i + 1].starts_with("+++ ") {
                return Err(format!("第 {} 行 `---` 后缺少 `+++` 头", i + 1));
            }
            let new_raw = lines[i + 1].strip_prefix("+++ ").unwrap_or("");
            let old_path = clean_diff_path(old_raw);
            let new_path = clean_diff_path(new_raw);
            i += 2;
            let mut hunks = Vec::new();

            while i < lines.len() && lines[i].starts_with("@@ ") {
                let (old_start, old_count, new_start, new_count) = parse_hunk_header(lines[i])?;
                i += 1;
                let mut hlines = Vec::new();
                let mut old_seen = 0usize;
                let mut new_seen = 0usize;
                while i < lines.len() {
                    let l = lines[i];
                    let hunk_done = old_seen >= old_count && new_seen >= new_count;
                    // 修复原因/依据：hunk 未耗尽预期行数时，`--- ` 是删除以 `-- ` 开头的合法内容行（如 SQL 注释/YAML 分隔符），不得误判为新文件头。
                    if hunk_done
                        && (l.starts_with("@@ ")
                            || l.starts_with("diff --git ")
                            || l.starts_with("--- "))
                    {
                        break;
                    }
                    if let Some(rest) = l.strip_prefix('+') {
                        hlines.push(HunkLine::Add(rest.to_string()));
                        new_seen += 1;
                    } else if let Some(rest) = l.strip_prefix('-') {
                        hlines.push(HunkLine::Remove(rest.to_string()));
                        old_seen += 1;
                    } else if let Some(rest) = l.strip_prefix(' ') {
                        hlines.push(HunkLine::Context(rest.to_string()));
                        old_seen += 1;
                        new_seen += 1;
                    } else if l == "\\ No newline at end of file" {
                        // 忽略无尾换行标记
                    } else if l.is_empty() {
                        hlines.push(HunkLine::Context(String::new()));
                        old_seen += 1;
                        new_seen += 1;
                    } else {
                        break;
                    }
                    i += 1;
                }
                hunks.push(Hunk {
                    old_start,
                    old_count,
                    new_start,
                    new_count,
                    lines: hlines,
                });
            }
            if !hunks.is_empty() {
                patches.push(FilePatch {
                    old_path,
                    new_path,
                    hunks,
                });
            }
            continue;
        }
        i += 1;
    }

    if patches.is_empty() {
        return Err("未在输入中找到有效的 unified diff（`---`/`+++`/`@@`）".to_string());
    }
    Ok(patches)
}

/// 在工作区内校验并应用（或 dry-run 预览）多文件补丁——任一 hunk 冲突则全盘不落盘。
pub fn execute_patch(
    workspace: &Path,
    diff: &str,
    cfg: &PatchConfig,
    dry_run: bool,
) -> Result<Value, String> {
    if !dry_run && !cfg.allow_write {
        return Err("插件配置已关闭 allow_write，仅允许 dry_run / patch_preview".to_string());
    }
    let patches = parse_unified_diff(diff)?;
    let ws_canon = strip_verbatim_prefix(&canonicalize_with_ancestor(workspace)?);
    let mut plans = Vec::new();
    let mut summaries = Vec::new();
    // 维护同文件多段补丁的顺序内存视图，确保同文件多补丁按顺序叠加而非互相覆盖。
    let mut staged: std::collections::HashMap<PathBuf, Option<String>> =
        std::collections::HashMap::new();

    for fp in &patches {
        let is_create = fp.old_path == "/dev/null";
        let is_delete = fp.new_path == "/dev/null";
        let rel = if is_delete {
            &fp.old_path
        } else {
            &fp.new_path
        };
        let abs = resolve_confined(&ws_canon, rel)?;

        let added: usize = fp
            .hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .filter(|l| matches!(l, HunkLine::Add(_)))
            .count();
        let removed: usize = fp
            .hunks
            .iter()
            .flat_map(|h| h.lines.iter())
            .filter(|l| matches!(l, HunkLine::Remove(_)))
            .count();

        // 修复原因/依据：备份软链检查前移至 plan 阶段，确保触发拒绝时零文件被写入。
        if cfg.create_backup && !is_create {
            let bak = if is_delete {
                abs.with_file_name(format!(
                    "{}.bak",
                    abs.file_name().unwrap_or_default().to_string_lossy()
                ))
            } else {
                abs.with_extension(format!(
                    "{}bak",
                    abs.extension()
                        .map(|e| format!("{}.", e.to_string_lossy()))
                        .unwrap_or_default()
                ))
            };
            if let Ok(meta) = std::fs::symlink_metadata(&bak)
                && meta.file_type().is_symlink()
            {
                return Err(format!(
                    "安全限制：拒绝写入符号链接备份目标 `{}`",
                    bak.display()
                ));
            }
        }

        if is_delete {
            if !cfg.allow_delete {
                return Err(format!(
                    "安全门：补丁试图删除 `{rel}`，但 allow_delete=false"
                ));
            }
            let exists = match staged.get(&abs) {
                Some(v) => v.is_some(),
                None => abs.is_file(),
            };
            if !exists {
                return Err(format!("待删除文件不存在: `{rel}`"));
            }
            staged.insert(abs.clone(), None);
            summaries.push(FileApplyPlan {
                path: rel.clone(),
                action: "delete",
                added: 0,
                removed,
                hunks: fp.hunks.len(),
                fuzz_used: false,
            });
            plans.push(PlannedWrite::Delete { abs });
            continue;
        }

        if is_create {
            let exists = match staged.get(&abs) {
                Some(v) => v.is_some(),
                None => abs.exists(),
            };
            if exists {
                return Err(format!("新建文件冲突：`{rel}` 已存在"));
            }
            let mut created_lines = Vec::new();
            for h in &fp.hunks {
                for l in &h.lines {
                    if let HunkLine::Add(s) | HunkLine::Context(s) = l {
                        created_lines.push(s.clone());
                    }
                }
            }
            let mut body = created_lines.join("\n");
            if !body.is_empty() {
                body.push('\n');
            }
            staged.insert(abs.clone(), Some(body.clone()));
            summaries.push(FileApplyPlan {
                path: rel.clone(),
                action: "create",
                added,
                removed: 0,
                hunks: fp.hunks.len(),
                fuzz_used: false,
            });
            plans.push(PlannedWrite::Write {
                abs,
                bytes: body.into_bytes(),
                action: "create",
            });
            continue;
        }

        // 修改已有文件（优先基于同文件前一补丁的内存结果）
        let orig = match staged.get(&abs) {
            Some(Some(s)) => s.clone(),
            Some(None) => return Err(format!("文件 `{rel}` 已被前序补丁删除")),
            None => std::fs::read_to_string(&abs)
                .map_err(|e| format!("读取目标文件 `{rel}` 失败: {e}"))?,
        };
        let had_trailing_nl = orig.ends_with('\n');
        let mut content_lines: Vec<String> = orig.lines().map(str::to_string).collect();
        let mut offset: isize = 0;
        let mut fuzz_used = false;

        for (hidx, h) in fp.hunks.iter().enumerate() {
            let expected: Vec<&str> = h
                .lines
                .iter()
                .filter_map(|l| match l {
                    HunkLine::Context(s) | HunkLine::Remove(s) => Some(s.as_str()),
                    HunkLine::Add(_) => None,
                })
                .collect();
            let replacement: Vec<String> = h
                .lines
                .iter()
                .filter_map(|l| match l {
                    HunkLine::Context(s) | HunkLine::Add(s) => Some(s.clone()),
                    HunkLine::Remove(_) => None,
                })
                .collect();
            let hint_pos = (h.old_start.saturating_sub(1) as isize + offset).max(0) as usize;
            let Some((match_pos, was_fuzzy)) =
                find_hunk_position(&content_lines, &expected, hint_pos, cfg.fuzz_lines)
            else {
                return Err(format!(
                    "全量回滚：文件 `{rel}` 的第 {} 个 hunk（@@ -{},{}）上下文匹配失败，未写入任何文件",
                    hidx + 1,
                    h.old_start,
                    h.old_count
                ));
            };
            if was_fuzzy {
                fuzz_used = true;
            }
            let end_pos = match_pos + expected.len();
            content_lines.splice(match_pos..end_pos, replacement.clone());
            offset += replacement.len() as isize - expected.len() as isize;
        }

        let mut updated = content_lines.join("\n");
        if had_trailing_nl && !updated.is_empty() {
            updated.push('\n');
        }
        staged.insert(abs.clone(), Some(updated.clone()));
        summaries.push(FileApplyPlan {
            path: rel.clone(),
            action: "modify",
            added,
            removed,
            hunks: fp.hunks.len(),
            fuzz_used,
        });
        plans.push(PlannedWrite::Write {
            abs,
            bytes: updated.into_bytes(),
            action: "modify",
        });
    }

    if !dry_run {
        for plan in &plans {
            match plan {
                PlannedWrite::Write { abs, bytes, action } => {
                    if cfg.create_backup && *action == "modify" && abs.is_file() {
                        let bak = abs.with_extension(format!(
                            "{}bak",
                            abs.extension()
                                .map(|e| format!("{}.", e.to_string_lossy()))
                                .unwrap_or_default()
                        ));
                        write_backup_no_follow(abs, &bak)?;
                    }
                    atomic_write_bytes(abs, bytes)?;
                }
                PlannedWrite::Delete { abs } => {
                    if cfg.create_backup && abs.is_file() {
                        let bak = abs.with_file_name(format!(
                            "{}.bak",
                            abs.file_name().unwrap_or_default().to_string_lossy()
                        ));
                        write_backup_no_follow(abs, &bak)?;
                    }
                    std::fs::remove_file(abs)
                        .map_err(|e| format!("删除 {} 失败: {e}", abs.display()))?;
                }
            }
        }
    }

    Ok(json!({
        "dry_run": dry_run,
        "all_or_nothing": true,
        "file_count": summaries.len(),
        "files": summaries,
    }))
}

fn find_hunk_position(
    lines: &[String],
    expected: &[&str],
    hint: usize,
    fuzz: usize,
) -> Option<(usize, bool)> {
    if expected.is_empty() {
        return Some((hint.min(lines.len()), false));
    }
    if expected.len() > lines.len() {
        return None;
    }
    let exact_at = |pos: usize| -> bool {
        pos + expected.len() <= lines.len()
            && expected
                .iter()
                .enumerate()
                .all(|(k, e)| lines[pos + k].as_str() == *e)
    };
    let trim_at = |pos: usize| -> bool {
        pos + expected.len() <= lines.len()
            && expected
                .iter()
                .enumerate()
                .all(|(k, e)| lines[pos + k].trim_end() == e.trim_end())
    };
    if exact_at(hint) {
        return Some((hint, false));
    }
    let max_start = lines.len() - expected.len();
    for delta in 1..=fuzz {
        if hint >= delta && exact_at(hint - delta) {
            return Some((hint - delta, true));
        }
        if hint + delta <= max_start && exact_at(hint + delta) {
            return Some((hint + delta, true));
        }
    }
    for delta in 0..=fuzz {
        if hint >= delta && trim_at(hint - delta) {
            return Some((hint - delta, true));
        }
        if delta > 0 && hint + delta <= max_start && trim_at(hint + delta) {
            return Some((hint + delta, true));
        }
    }
    None
}

fn parse_hunk_header(line: &str) -> Result<(usize, usize, usize, usize), String> {
    let inner = line
        .strip_prefix("@@ ")
        .and_then(|s| s.split(" @@").next())
        .ok_or_else(|| format!("非法 hunk 头: `{line}`"))?;
    let mut parts = inner.split_whitespace();
    let old_part = parts
        .next()
        .and_then(|s| s.strip_prefix('-'))
        .unwrap_or("1,0");
    let new_part = parts
        .next()
        .and_then(|s| s.strip_prefix('+'))
        .unwrap_or("1,0");
    let parse_pair = |p: &str| -> (usize, usize) {
        if let Some((a, b)) = p.split_once(',') {
            (a.parse().unwrap_or(1), b.parse().unwrap_or(0))
        } else {
            (p.parse().unwrap_or(1), 1)
        }
    };
    let (os, oc) = parse_pair(old_part);
    let (ns, nc) = parse_pair(new_part);
    Ok((os, oc, ns, nc))
}

fn clean_diff_path(raw: &str) -> String {
    let tok = raw.split('\t').next().unwrap_or(raw).trim();
    if tok == "/dev/null" {
        return tok.to_string();
    }
    tok.strip_prefix("a/")
        .or_else(|| tok.strip_prefix("b/"))
        .unwrap_or(tok)
        .to_string()
}

fn write_backup_no_follow(src: &Path, bak: &Path) -> Result<(), String> {
    // 修复原因/依据：拒绝覆盖符号链接备份目标，并用 create_new 临时文件 + rename 原子替换防 TOCTOU。
    if let Ok(meta) = std::fs::symlink_metadata(bak)
        && meta.file_type().is_symlink()
    {
        return Err(format!(
            "安全限制：拒绝写入符号链接备份目标 `{}`",
            bak.display()
        ));
    }
    let data =
        std::fs::read(src).map_err(|e| format!("读取备份源文件 `{}` 失败: {e}", src.display()))?;
    atomic_write_bytes(bak, &data)
}

fn resolve_confined(ws_canon: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel_path = Path::new(rel);
    if rel.is_empty()
        || rel.contains('\0')
        || rel.contains('\\')
        || rel_path.is_absolute()
        || rel_path.components().any(|c| {
            matches!(
                c,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
    {
        return Err(format!("安全限制：补丁路径不得越出工作区: `{rel}`"));
    }
    let joined = strip_verbatim_prefix(&canonicalize_with_ancestor(&ws_canon.join(rel_path))?);
    if !joined.starts_with(ws_canon) {
        return Err(format!("安全限制：补丁路径 `{rel}` 解析后超出工作区"));
    }
    Ok(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_confined_rejects_absolute_backslash_prefix_and_dangling_symlink() {
        let ws = tempfile::TempDir::new().unwrap();
        let ws_canon = strip_verbatim_prefix(&canonicalize_with_ancestor(ws.path()).unwrap());
        assert!(resolve_confined(&ws_canon, "/etc/passwd").is_err());
        assert!(resolve_confined(&ws_canon, r"sub\file.txt").is_err());
        assert!(resolve_confined(&ws_canon, "../escape.txt").is_err());
        assert!(resolve_confined(&ws_canon, "sub/../ok.txt").is_err());

        #[cfg(unix)]
        {
            let outside = tempfile::TempDir::new().unwrap();
            let dangling = ws_canon.join("dangling.txt");
            std::os::unix::fs::symlink(outside.path().join("nope.txt"), &dangling).unwrap();
            assert!(resolve_confined(&ws_canon, "dangling.txt").is_err());

            let target = ws_canon.join("a.txt");
            std::fs::write(&target, b"hello").unwrap();
            let bak = ws_canon.join("a.txt.bak");
            let ext_secret = outside.path().join("secret.txt");
            std::fs::write(&ext_secret, b"orig").unwrap();
            std::os::unix::fs::symlink(&ext_secret, &bak).unwrap();
            assert!(write_backup_no_follow(&target, &bak).is_err());
            assert_eq!(std::fs::read(&ext_secret).unwrap(), b"orig");
        }
    }

    #[test]
    fn handles_triple_dash_removal_multi_patch_same_file_and_plan_time_symlink_check() {
        let ws = tempfile::TempDir::new().unwrap();
        let cfg = PatchConfig {
            allow_write: true,
            allow_delete: true,
            create_backup: true,
            fuzz_lines: 0,
        };
        std::fs::write(ws.path().join("doc.sql"), "-- old\nSELECT 1;\n").unwrap();
        let diff_dash = "\
--- a/doc.sql
+++ b/doc.sql
@@ -1,2 +1,2 @@
--- old
+-- new
 SELECT 1;
";
        execute_patch(ws.path(), diff_dash, &cfg, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(ws.path().join("doc.sql")).unwrap(),
            "-- new\nSELECT 1;\n"
        );

        // 同一文件两段补丁顺序叠加
        let multi = "\
--- a/doc.sql
+++ b/doc.sql
@@ -1,2 +1,2 @@
--- new
+-- step1
 SELECT 1;
--- a/doc.sql
+++ b/doc.sql
@@ -1,2 +1,2 @@
--- step1
+-- step2
 SELECT 1;
";
        execute_patch(ws.path(), multi, &cfg, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(ws.path().join("doc.sql")).unwrap(),
            "-- step2\nSELECT 1;\n"
        );

        // plan 阶段即拦截软链备份，不修改同批其它文件
        #[cfg(unix)]
        {
            let outside = tempfile::TempDir::new().unwrap();
            let ext = outside.path().join("ext.txt");
            std::fs::write(&ext, b"safe").unwrap();
            std::fs::write(ws.path().join("first.txt"), "a\n").unwrap();
            std::fs::write(ws.path().join("second.txt"), "b\n").unwrap();
            let _ = std::fs::remove_file(ws.path().join("second.txt.bak"));
            std::os::unix::fs::symlink(&ext, ws.path().join("second.txt.bak")).unwrap();
            let batch = "\
--- a/first.txt
+++ b/first.txt
@@ -1,1 +1,1 @@
-a
+changed
--- a/second.txt
+++ b/second.txt
@@ -1,1 +1,1 @@
-b
+changed
";
            assert!(execute_patch(ws.path(), batch, &cfg, false).is_err());
            assert_eq!(
                std::fs::read_to_string(ws.path().join("first.txt")).unwrap(),
                "a\n",
                "软链备份拒绝必须在 plan 阶段触发，不得提前写入 first.txt"
            );
        }
    }
}
