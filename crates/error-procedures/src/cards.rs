//! 内置 20 张高频开发排障经验卡与基于文件 frontmatter 的自定义经验卡仓库。

use std::path::{Path, PathBuf};

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::atomic_write_bytes;

use crate::config::ProceduresConfig;

/// 单张排障经验卡（平铺 Markdown + 简单键值 frontmatter，零额外 YAML 依赖）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcedureCard {
    pub id: String,
    /// 适用工具名通配（`*` 表示任意工具，否则大小写不敏感匹配）。
    pub tool: String,
    /// 正则或子串匹配模式。
    pub pattern: String,
    /// 1 行极简注入提示（控制在低 Token 预算内）。
    pub hint: String,
    /// 详细说明与排查步骤（供 `proc_search` / `proc_list` 查看）。
    pub detail: String,
    /// 来源：`builtin` / `global` / `project`。
    pub source: String,
    pub tags: Vec<String>,
    pub hits: u64,
    pub helpful: u64,
    pub updated_at: String,
}

/// 20 张内置高频排障经验卡。
pub fn builtin_cards() -> Vec<ProcedureCard> {
    let items: &[(&str, &str, &str, &str, &[&str])] = &[
        (
            "rust-locked-cargo",
            "bash",
            r"(?i)cannot update the lock file|--locked",
            "Cargo.lock 过期导致 `--locked` 失败：先跑一次 `cargo check` 更新锁文件并检查依赖改动，再重跑 `--locked`。",
            &["rust", "cargo"],
        ),
        (
            "rust-regex-backref",
            "bash",
            r"(?i)backreferences are not supported|invalid-regex",
            "Rust `regex` crate 不支持反向引用 `\\1`：拆分为分标签正则表或改用简单扫描器。",
            &["rust", "regex"],
        ),
        (
            "rust-borrow-conflict",
            "bash",
            r"(?i)error\[E0502\]|cannot borrow .* as immutable because it is also borrowed as mutable",
            "先拷贝所需标量字段到局部变量释放 `&mut` 借用，再调用需要 `&` 引用的方法。",
            &["rust", "borrow"],
        ),
        (
            "rust-missing-target",
            "bash",
            r"(?i)can't find crate for `std`.*target|target .* may not be installed",
            "交叉目标未安装：执行 `rustup target add <triple>`（CI 中放入 `dtolnay/rust-toolchain` 的 `targets` 而非 `components`）。",
            &["rust", "wasm", "ci"],
        ),
        (
            "git-non-ff",
            "bash",
            r"(?i)non-fast-forward|fetch first|failed to push some refs",
            "远端分支已有新提交：先 `git fetch` 并 `git pull --rebase`（避免盲目 `--force`）。",
            &["git", "push"],
        ),
        (
            "git-detached-head",
            "bash",
            r"(?i)detached HEAD",
            "处于游离 HEAD 状态：先确认 commit SHA，必要时 `git switch -c <branch>` 创建分支保存工作。",
            &["git"],
        ),
        (
            "git-merge-conflict",
            "bash",
            r"(?i)CONFLICT \(content\)|fix conflicts and then commit",
            "先运行 `git status` 逐文件查看冲突标记 `<<<<<<<`，合并后运行受影响测试再 `git add`。",
            &["git", "merge"],
        ),
        (
            "node-eresolve",
            "bash",
            r"(?i)ERESOLVE unable to resolve dependency tree|peer dep",
            "npm peer 依赖冲突：先核对主包版本兼容性，切勿默认盲加 `--force`，必要时评估 `--legacy-peer-deps` 或锁定版本。",
            &["npm", "node"],
        ),
        (
            "node-command-not-found",
            "bash",
            r"(?i)(vite|tsc|eslint|vitest|jest): command not found",
            "使用 `npx <tool>` 或检查 `node_modules/.bin` 是否已执行依赖安装。",
            &["node", "npm"],
        ),
        (
            "py-module-not-found",
            "bash",
            r"(?i)ModuleNotFoundError: No module named",
            "检查是否激活了正确的虚拟环境（`.venv/bin/python` / `uv run`），不要向系统 Python 盲装包。",
            &["python", "venv"],
        ),
        (
            "docker-daemon-down",
            "bash",
            r"(?i)Cannot connect to the Docker daemon|docker\.sock",
            "Docker 引擎未启动：提示用户启动 Docker Desktop/daemon，勿反复重试构建。",
            &["docker"],
        ),
        (
            "port-in-use",
            "bash",
            r"(?i)EADDRINUSE|Address already in use|port .* already allocated",
            "端口被占用：先用 `lsof -i :<port>`（或 Windows `netstat -ano`）定位 PID 或改用动态端口 0。",
            &["network", "server"],
        ),
        (
            "sqlite-locked",
            "*",
            r"(?i)database is locked|SQLITE_BUSY",
            "SQLite 并发锁冲突：启用 `journal_mode=WAL` 与 `busy_timeout(5000)`，并缩短写事务范围。",
            &["sqlite", "db"],
        ),
        (
            "tls-cert-error",
            "*",
            r"(?i)certificate verify failed|invalid peer certificate|CERT_HAS_EXPIRED|unable to get local issuer",
            "TLS 证书校验失败：检查系统时间、证书过期时间与企业根 CA，禁止永久关闭校验。",
            &["tls", "https"],
        ),
        (
            "http-429-rate-limit",
            "*",
            r"(?i)\b429\b|Too Many Requests|rate limit",
            "触发限流：遵守 `Retry-After` 响应头并使用指数退避，减少并发重试。",
            &["http", "api"],
        ),
        (
            "http-401-auth",
            "*",
            r"(?i)\b401\b|Unauthorized|invalid.*token|expired.*token",
            "鉴权失败：检查凭据/令牌是否过期或环境变量名是否正确，切勿在日志中打印明文 Secret。",
            &["auth", "api"],
        ),
        (
            "fs-eacces-macos",
            "*",
            r"(?i)Operation not permitted|Screen Recording|Accessibility|TCC",
            "macOS 隐私权限受限：引导用户在「系统设置 → 隐私与安全性」为对应宿主应用授权后重试。",
            &["macos", "permission"],
        ),
        (
            "fs-enoent",
            "*",
            r"(?i)No such file or directory|ENOENT|cannot find the path",
            "路径不存在：先核对工作区绝对路径（Desktop MCP 进程 cwd 可能不在仓库内）并确认大小写与父目录。",
            &["fs", "path"],
        ),
        (
            "hook-matcher-regex",
            "*",
            r"(?i)wildcard_match|matcher .* regex",
            "ZhuYe `hooks.json` matcher 仅支持 `*`/`?` 通配符，不支持 `|`/`()` 正则；请拆分为多条精确 matcher。",
            &["zhuye", "hooks"],
        ),
        (
            "xml-entity-trim",
            "*",
            r"(?i)Event::GeneralRef|quick-xml",
            "`quick-xml` 0.41 将 `&amp;` 等实体拆为 `Event::GeneralRef`；开启 `trim_text(true)` 会误吞实体两侧空格。",
            &["rust", "xml"],
        ),
    ];
    items
        .iter()
        .map(|(id, tool, pattern, hint, tags)| ProcedureCard {
            id: (*id).to_string(),
            tool: (*tool).to_string(),
            pattern: (*pattern).to_string(),
            hint: (*hint).to_string(),
            detail: (*hint).to_string(),
            source: "builtin".to_string(),
            tags: tags.iter().map(|t| (*t).to_string()).collect(),
            hits: 0,
            helpful: 0,
            updated_at: String::new(),
        })
        .collect()
}

/// 加载全部生效经验卡（项目级 > 全局级 > 内置，同 ID 后者被前者覆写）。
pub fn load_all_cards(cfg: &ProceduresConfig, workspace: Option<&Path>) -> Vec<ProcedureCard> {
    let mut cards: Vec<ProcedureCard> = if cfg.include_builtins {
        builtin_cards()
    } else {
        Vec::new()
    };
    let global_dir = cfg.resolved_global_dir();
    merge_dir_cards(&mut cards, &global_dir, "global");
    if let Some(ws) = workspace {
        merge_dir_cards(&mut cards, &ws.join(".zhuye").join("procedures"), "project");
    }
    cards
}

fn merge_dir_cards(cards: &mut Vec<ProcedureCard>, dir: &Path, source: &str) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("md"))
        .collect();
    paths.sort();
    for path in paths {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let fallback_id = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(card) = parse_card_md(&raw, &fallback_id, source) {
            if let Some(existing) = cards.iter_mut().find(|c| c.id == card.id) {
                *existing = card;
            } else {
                cards.push(card);
            }
        }
    }
}

/// 解析极简 frontmatter Markdown 经验卡。
pub fn parse_card_md(raw: &str, fallback_id: &str, source: &str) -> Option<ProcedureCard> {
    let trimmed = raw.trim_start();
    let (header, body) = {
        let rest = trimmed.strip_prefix("---")?;
        let rest = rest.trim_start_matches(['\r', '\n']);
        let end = rest.find("\n---")?;
        (&rest[..end], rest[end + 4..].trim())
    };

    let mut id = fallback_id.to_string();
    let mut tool = "*".to_string();
    let mut pattern = String::new();
    let mut hint = String::new();
    let mut tags = Vec::new();
    let mut hits = 0u64;
    let mut helpful = 0u64;
    let mut updated_at = String::new();

    for line in header.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let raw_val = v.trim();
        let val = if key == "pattern" {
            raw_val
        } else {
            raw_val.trim_matches('"').trim_matches('\'')
        };
        match key.as_str() {
            "id" if !val.is_empty() => id = val.to_string(),
            "tool" if !val.is_empty() => tool = val.to_string(),
            "pattern" => pattern = val.to_string(),
            "hint" => hint = val.to_string(),
            "tags" => {
                tags = val
                    .trim_matches(['[', ']'])
                    .split(',')
                    .map(|s| s.trim().trim_matches(['"', '\'']))
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "hits" => hits = val.parse().unwrap_or(0),
            "helpful" => helpful = val.parse().unwrap_or(0),
            "updated_at" => updated_at = val.to_string(),
            _ => {}
        }
    }

    if id.is_empty() || pattern.is_empty() {
        return None;
    }
    if hint.is_empty() {
        hint = body.lines().next().unwrap_or("").trim().to_string();
    }
    if hint.is_empty() {
        return None;
    }

    Some(ProcedureCard {
        id,
        tool,
        pattern,
        hint,
        detail: if body.is_empty() {
            String::new()
        } else {
            body.to_string()
        },
        source: source.to_string(),
        tags,
        hits,
        helpful,
        updated_at,
    })
}

fn sanitize_fm_field(raw: &str) -> String {
    raw.trim().replace(['\r', '\n'], " ")
}

/// 将经验卡序列化为 Markdown 文件写入目标目录。
pub fn save_card(dir: &Path, card: &ProcedureCard) -> Result<PathBuf, String> {
    let clean_id = sanitize_id(&card.id)?;
    let path = dir.join(format!("{clean_id}.md"));
    let updated = Utc::now().to_rfc3339();
    // 修复原因/依据：剔除所有 frontmatter 字段中的 \r/\n，防止经 tool/pattern/tags 注入伪造元数据键。
    let clean_tags: Vec<String> = card.tags.iter().map(|t| sanitize_fm_field(t)).collect();
    let content = format!(
        "---\nid: {clean_id}\ntool: {}\npattern: {}\nhint: {}\ntags: {}\nhits: {}\nhelpful: {}\nupdated_at: {updated}\n---\n\n{}\n",
        sanitize_fm_field(&card.tool),
        sanitize_fm_field(&card.pattern),
        sanitize_fm_field(&card.hint),
        clean_tags.join(", "),
        card.hits,
        card.helpful,
        if card.detail.trim().is_empty() {
            card.hint.trim()
        } else {
            card.detail.trim()
        }
    );
    atomic_write_bytes(&path, content.as_bytes())?;
    Ok(path)
}

/// 根据工具名与错误文本匹配经验卡（返回前 `max_hints` 张）。
pub fn match_cards(
    cards: &[ProcedureCard],
    tool: &str,
    error_text: &str,
    max_hints: usize,
) -> Vec<ProcedureCard> {
    if error_text.trim().is_empty() {
        return Vec::new();
    }
    let tool_low = tool.trim().to_ascii_lowercase();
    let mut matched: Vec<ProcedureCard> = Vec::new();
    for card in cards {
        let ct = card.tool.trim().to_ascii_lowercase();
        let tool_ok = ct == "*" || ct.is_empty() || ct == tool_low || tool_low.is_empty();
        if !tool_ok {
            continue;
        }
        let is_hit = Regex::new(&card.pattern).map_or_else(
            |_| {
                error_text
                    .to_ascii_lowercase()
                    .contains(&card.pattern.to_ascii_lowercase())
            },
            |re| re.is_match(error_text),
        );
        if is_hit {
            matched.push(card.clone());
        }
    }
    // 优先项目级经验卡，其次全局，其次内置；同级按 helpful 降序
    matched.sort_by(|a, b| {
        source_rank(&b.source)
            .cmp(&source_rank(&a.source))
            .then_with(|| b.helpful.cmp(&a.helpful))
            .then_with(|| b.hits.cmp(&a.hits))
    });
    matched.truncate(max_hints.max(1));
    matched
}

fn source_rank(s: &str) -> u8 {
    match s {
        "project" => 3,
        "global" => 2,
        _ => 1,
    }
}

pub fn sanitize_id(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "无效经验卡 id `{raw}`：仅允许小写字母、数字、`-` 与 `_`"
        ));
    }
    Ok(s)
}
