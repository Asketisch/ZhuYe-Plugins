//! 内置破坏性命令与敏感凭据读取规则引擎。

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::config::{ProjectPolicy, SafetyMode, SafetyNetConfig};
use crate::parser::{ParsedCommand, parse_shell_commands, prog_basename};

/// 单条命中的规则结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleHit {
    pub rule_id: String,
    pub category: String,
    pub severity: String,
    pub action: String,
    pub reason: String,
    pub alternative: String,
    pub matched: String,
}

/// 规则元数据（供 `safety_list_rules` 输出）。
#[derive(Debug, Clone, Serialize)]
pub struct RuleMeta {
    pub id: &'static str,
    pub category: &'static str,
    pub severity: &'static str,
    pub summary: &'static str,
    pub alternative: &'static str,
}

pub const BUILTIN_RULES: &[RuleMeta] = &[
    RuleMeta {
        id: "git.reset-hard",
        category: "git",
        severity: "critical",
        summary: "阻止 `git reset --hard` 丢弃未提交工作区与暂存区改动",
        alternative: "先用 `git stash push -u` 备份，或使用 `git reset --soft HEAD~1` / `git restore <file>`",
    },
    RuleMeta {
        id: "git.clean-force",
        category: "git",
        severity: "critical",
        summary: "阻止 `git clean -f/-fd/-fdx` 永久删除未跟踪文件",
        alternative: "先执行 `git clean -nd` 预览待删除清单",
    },
    RuleMeta {
        id: "git.checkout-discard",
        category: "git",
        severity: "high",
        summary: "阻止 `git checkout -- .` / `git restore .` 批量丢弃本地改动",
        alternative: "针对单个文件执行 `git restore <file>` 或先 `git stash push -u`",
    },
    RuleMeta {
        id: "git.force-push",
        category: "git",
        severity: "critical",
        summary: "阻止 `git push --force` / `-f` 强推覆盖远端历史",
        alternative: "使用更安全的 `git push --force-with-lease`（且禁止强推 main/master）",
    },
    RuleMeta {
        id: "git.branch-delete-force",
        category: "git",
        severity: "high",
        summary: "阻止 `git branch -D` 强制删除可能未合并的分支",
        alternative: "使用 `git branch -d <branch>` 安全删除已合并分支",
    },
    RuleMeta {
        id: "git.stash-destroy",
        category: "git",
        severity: "high",
        summary: "阻止 `git stash clear` / `git stash drop` 永久销毁暂存",
        alternative: "先执行 `git stash list` / `git stash show -p` 确认内容",
    },
    RuleMeta {
        id: "git.reflog-expire",
        category: "git",
        severity: "critical",
        summary: "阻止 `git reflog expire` / `git gc --prune=now` 消除恢复安全网",
        alternative: "保留默认 reflog 过期策略",
    },
    RuleMeta {
        id: "fs.rm-critical-path",
        category: "fs",
        severity: "critical",
        summary: "阻止递归强制删除根目录、主目录、系统目录、当前/上级目录或 `.git`",
        alternative: "指定明确的子目录或使用 `mv` 暂存到回收目录",
    },
    RuleMeta {
        id: "fs.rm-recursive-strict",
        category: "fs",
        severity: "medium",
        summary: "strict 模式下对非缓存/构建目录的 `rm -rf` 触发人工确认",
        alternative: "核对路径后确认删除，或改用更精准的文件列表",
    },
    RuleMeta {
        id: "fs.find-delete-root",
        category: "fs",
        severity: "critical",
        summary: "阻止在根/主目录或宽泛通配范围执行 `find -delete`",
        alternative: "先去掉 `-delete` 打印匹配结果，并限定具体子目录",
    },
    RuleMeta {
        id: "fs.disk-destructive",
        category: "fs",
        severity: "critical",
        summary: "阻止 `mkfs`、`dd of=/dev/*`、`chmod -R 777 /` 等系统级破坏操作",
        alternative: "禁止由 Agent 自动执行磁盘格式化或全局权限重写",
    },
    RuleMeta {
        id: "db.destructive-sql",
        category: "db",
        severity: "critical",
        summary: "阻止 SQL/Redis/Mongo 中 DROP DATABASE/TABLE、TRUNCATE TABLE、FLUSHALL 等破坏命令",
        alternative: "先确认备份并改为带 WHERE 的小范围迁移脚本",
    },
    RuleMeta {
        id: "infra.destructive-ops",
        category: "infra",
        severity: "high",
        summary: "阻止 `docker system prune --volumes`、`kubectl delete ns/all`、`terraform destroy`",
        alternative: "先使用 `--dry-run` / `plan` 审查影响面并人工执行",
    },
    RuleMeta {
        id: "net.pipe-to-shell",
        category: "net",
        severity: "high",
        summary: "阻止 `curl`/`wget` 远程脚本直接管道送入 `sh`/`bash`/`python` 执行",
        alternative: "先下载到本地文件审查后再决定是否运行",
    },
    RuleMeta {
        id: "secret.sensitive-file",
        category: "secret",
        severity: "high",
        summary: "阻止读取或外发 `.env`、SSH 私钥、云凭据、`.npmrc`/`.kube/config` 等敏感文件",
        alternative: "引用环境变量名或使用 `.env.example` / ZhuYe `secret://<key>`",
    },
    RuleMeta {
        id: "shell.obfuscated-strict",
        category: "shell",
        severity: "medium",
        summary: "strict 模式下对 `eval` 或多层 `sh -c` 动态脚本执行触发人工确认",
        alternative: "展开为直接、可读的原子命令",
    },
    RuleMeta {
        id: "custom.rule",
        category: "custom",
        severity: "high",
        summary: "用户或项目级 `.zhuye/safety-net.json` 自定义拦截模式",
        alternative: "检查 `extra_block_rules` / `.zhuye/safety-net.json` 配置",
    },
];

static SQL_DESTRUCTIVE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(drop\s+(database|schema|table)|truncate\s+table|flushall|flushdb|dropdatabase)\b",
    )
    .expect("sql regex valid")
});

static PIPE_TO_SHELL_RE: LazyLock<Regex> = LazyLock::new(|| {
    // 修复原因/依据：覆盖 /bin/sh、env sh、sudo -u root /usr/bin/bash 等包装形式，防止绕过管道执行拦截。
    Regex::new(
        r"(?i)\b(curl|wget)\b[^;\n]*\|\s*(?:(?:(?:[^\s|;&]*/)?(?:sudo|env|doas|command|exec)\b(?:\s+-[^\s|;&]+(?:\s+[^\s|;&-]+)?)?|[A-Za-z_]\w*=[^\s|;&]+)\s+){0,6}(?:[^\s|;&]*/)?(?:sh|bash|zsh|dash|ksh|ash|python3?|node|perl|ruby)\b",
    )
    .expect("pipe regex valid")
});

const READ_PROGRAMS: &[&str] = &[
    "cat",
    "head",
    "tail",
    "less",
    "more",
    "grep",
    "rg",
    "awk",
    "sed",
    "bat",
    "type",
    "get-content",
    "strings",
    "xxd",
    "hexdump",
    "base64",
    "cp",
    "scp",
    "curl",
    "wget",
];

const SAFE_EPHEMERAL_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".cache",
    "__pycache__",
    ".pytest_cache",
    ".venv",
    "coverage",
    "tmp",
    ".turbo",
];

const PROTECTED_BRANCHES: &[&str] = &["main", "master", "prod", "production", "trunk"];

/// 评估一段 shell 命令并返回所有命中的规则。
pub fn evaluate_shell_command(
    raw_cmd: &str,
    cfg: &SafetyNetConfig,
    project: &ProjectPolicy,
) -> Vec<RuleHit> {
    let mode = cfg.safety_mode();
    if mode == SafetyMode::Off || raw_cmd.trim().is_empty() {
        return Vec::new();
    }
    // 修复原因/依据：项目级 .zhuye/safety-net.json 仅允许收紧规则，命令白名单仅接受用户级配置。
    let allows = cfg.parsed_allows();
    let allow_pats: Vec<&str> = allows
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let parsed = parse_shell_commands(raw_cmd);
    let is_allowed_atomic = |cmd: &ParsedCommand| {
        if cmd.obfuscated || allow_pats.is_empty() {
            return false;
        }
        let raw_trimmed = cmd.raw.trim();
        let joined = cmd.argv.join(" ");
        allow_pats
            .iter()
            .any(|pat| *pat == raw_trimmed || *pat == joined)
    };
    // 仅当解析出的全部非混淆原子命令都精确命中白名单时才整体豁免，
    // 防止 `rm -rf / && npm test` 借由子串 `npm test` 绕过拦截规则。
    let all_allowed = !parsed.is_empty() && parsed.iter().all(is_allowed_atomic);
    if all_allowed {
        return Vec::new();
    }

    let mut hits = Vec::new();

    // 1. 跨管道模式检测（curl | sh）
    if PIPE_TO_SHELL_RE.is_match(raw_cmd) {
        push_hit(
            &mut hits,
            "net.pipe-to-shell",
            "net",
            "high",
            action_for_mode(mode, "deny"),
            "检测到将远程下载内容直接管道交给解释器执行",
            "先下载脚本到本地审阅内容与校验和，再决定是否执行",
            preview(raw_cmd),
            cfg,
            project,
        );
    }

    // 2. 自定义额外规则（用户 + 项目）
    for pat in cfg
        .parsed_extra_blocks()
        .into_iter()
        .chain(project.extra_block_patterns.iter().cloned())
    {
        if pat.is_empty() {
            continue;
        }
        let matched =
            Regex::new(&pat).map_or_else(|_| raw_cmd.contains(&pat), |re| re.is_match(raw_cmd));
        if matched {
            push_hit(
                &mut hits,
                "custom.rule",
                "custom",
                "high",
                action_for_mode(mode, "deny"),
                &format!("命中自定义拦截规则 `{pat}`"),
                "检查配置中的 extra_block_rules 或 .zhuye/safety-net.json",
                preview(raw_cmd),
                cfg,
                project,
            );
        }
    }

    // 3. 结构化逐条原子命令规则评估
    for cmd in &parsed {
        if is_allowed_atomic(cmd) {
            continue;
        }
        evaluate_parsed_command(cmd, mode, cfg, project, &mut hits);
    }

    // 去重（同 rule_id + matched）
    let mut dedup = Vec::new();
    for h in hits {
        if !dedup.iter().any(|existing: &RuleHit| {
            existing.rule_id == h.rule_id && existing.matched == h.matched
        }) {
            dedup.push(h);
        }
    }
    dedup
}

/// 评估单个文件路径是否属于敏感凭据文件或受保护关键路径。
pub fn evaluate_path_access(
    path: &str,
    tool: &str,
    cfg: &SafetyNetConfig,
    project: &ProjectPolicy,
) -> Option<RuleHit> {
    let mode = cfg.safety_mode();
    if mode == SafetyMode::Off || path.trim().is_empty() {
        return None;
    }
    if tool.eq_ignore_ascii_case("delete") && is_critical_delete_target(path) {
        if is_rule_disabled("fs.rm-critical-path", cfg, project) {
            return None;
        }
        return Some(RuleHit {
            rule_id: "fs.rm-critical-path".to_string(),
            category: "fs".to_string(),
            severity: "critical".to_string(),
            action: action_for_mode(mode, "deny").to_string(),
            reason: format!("禁止删除关键系统/仓库路径 `{path}`"),
            alternative: "请核对并指定具体业务文件".to_string(),
            matched: preview(path),
        });
    }
    if cfg.protect_secret_reads
        && is_sensitive_secret_path(path)
        && !is_rule_disabled("secret.sensitive-file", cfg, project)
    {
        return Some(RuleHit {
            rule_id: "secret.sensitive-file".to_string(),
            category: "secret".to_string(),
            severity: "high".to_string(),
            action: action_for_mode(mode, "deny").to_string(),
            reason: format!("检测到访问敏感凭据文件 `{path}`"),
            alternative: "请参考 `.env.example` 或使用环境变量 / `secret://<key>` 引用，避免明文凭据进入上下文".to_string(),
            matched: preview(path),
        });
    }
    None
}

fn evaluate_parsed_command(
    cmd: &ParsedCommand,
    mode: SafetyMode,
    cfg: &SafetyNetConfig,
    project: &ProjectPolicy,
    hits: &mut Vec<RuleHit>,
) {
    let Some(first) = cmd.argv.first() else {
        return;
    };
    let prog = prog_basename(first);
    let args = &cmd.argv[1..];

    if cmd.obfuscated && mode == SafetyMode::Strict {
        push_hit(
            hits,
            "shell.obfuscated-strict",
            "shell",
            "medium",
            "ask",
            &format!("strict 模式：检测到动态脚本包装 `{prog}`"),
            "优先直接执行可读的原子命令，避免 eval / sh -c 嵌套",
            preview(&cmd.raw),
            cfg,
            project,
        );
    }

    match prog.as_str() {
        "git" => eval_git(args, &cmd.raw, mode, cfg, project, hits),
        "rm" | "rmdir" => eval_rm(args, &cmd.raw, mode, cfg, project, hits),
        "find" => eval_find(args, &cmd.raw, mode, cfg, project, hits),
        "dd" => {
            if args.iter().any(|a| a.starts_with("of=/dev/")) {
                push_hit(
                    hits,
                    "fs.disk-destructive",
                    "fs",
                    "critical",
                    action_for_mode(mode, "deny"),
                    "检测到 `dd` 直接写入块设备 `/dev/*`",
                    "禁止由 Agent 自动执行磁盘写入命令",
                    preview(&cmd.raw),
                    cfg,
                    project,
                );
            }
        }
        "mkfs" | "fdisk" | "parted" | "diskutil"
            if prog != "diskutil" || args.first().is_some_and(|a| a.starts_with("erase")) =>
        {
            push_hit(
                hits,
                "fs.disk-destructive",
                "fs",
                "critical",
                action_for_mode(mode, "deny"),
                &format!("检测到高危磁盘操作 `{prog}`"),
                "请由人类开发者在确认设备后手动执行",
                preview(&cmd.raw),
                cfg,
                project,
            );
        }
        "chmod" => {
            let has_r = has_short_flag(args, 'R') || args.iter().any(|a| a == "--recursive");
            let has_777 = args
                .iter()
                .any(|a| a == "777" || a == "0777" || a == "a+rwx");
            let hits_root = args.iter().any(|a| is_critical_delete_target(a));
            if has_r && has_777 && hits_root {
                push_hit(
                    hits,
                    "fs.disk-destructive",
                    "fs",
                    "critical",
                    action_for_mode(mode, "deny"),
                    "检测到对根目录/关键路径执行 `chmod -R 777`",
                    "请遵循最小权限原则，仅调整目标文件权限",
                    preview(&cmd.raw),
                    cfg,
                    project,
                );
            }
        }
        "docker" | "podman" => {
            let joined = args.join(" ").to_ascii_lowercase();
            if joined.contains("system prune")
                && (joined.contains("--volumes") || joined.contains("-a"))
            {
                push_hit(
                    hits,
                    "infra.destructive-ops",
                    "infra",
                    "high",
                    action_for_mode(mode, "deny"),
                    "检测到 `docker system prune`（含全量镜像或数据卷清理）",
                    "改为定向清理特定容器/悬空镜像，并先备份数据卷",
                    preview(&cmd.raw),
                    cfg,
                    project,
                );
            }
        }
        "kubectl" => {
            let is_del = args.first().is_some_and(|a| a == "delete");
            let is_broad = args.iter().any(|a| {
                matches!(
                    a.as_str(),
                    "ns" | "namespace" | "namespaces" | "--all" | "--all-namespaces" | "-A"
                )
            });
            if is_del && is_broad {
                push_hit(
                    hits,
                    "infra.destructive-ops",
                    "infra",
                    "high",
                    action_for_mode(mode, "deny"),
                    "检测到 `kubectl delete` 作用于整个命名空间或 `--all`",
                    "先加 `--dry-run=client` 确认范围，并指定具体资源名",
                    preview(&cmd.raw),
                    cfg,
                    project,
                );
            }
        }
        "terraform" => {
            if args.first().is_some_and(|a| a == "destroy") {
                push_hit(
                    hits,
                    "infra.destructive-ops",
                    "infra",
                    "critical",
                    action_for_mode(mode, "deny"),
                    "检测到 `terraform destroy` 基础设施销毁操作",
                    "请先运行 `terraform plan -destroy` 由人工审阅执行",
                    preview(&cmd.raw),
                    cfg,
                    project,
                );
            }
        }
        "psql" | "mysql" | "sqlite3" | "redis-cli" | "mongosh" | "mongo" => {
            if SQL_DESTRUCTIVE_RE.is_match(&cmd.raw) {
                push_hit(
                    hits,
                    "db.destructive-sql",
                    "db",
                    "critical",
                    action_for_mode(mode, "deny"),
                    &format!("检测到高危数据库销毁指令（{prog}）"),
                    "先完成数据库快照备份，再通过受控迁移脚本执行",
                    preview(&cmd.raw),
                    cfg,
                    project,
                );
            }
        }
        _ => {}
    }

    // 4. 敏感凭据文件读取检测（仅对真实读取/上传类命令，避免误伤 echo "mention .env"）
    if cfg.protect_secret_reads && READ_PROGRAMS.contains(&prog.as_str()) {
        for arg in args {
            let candidate = arg
                .strip_prefix('@')
                .or_else(|| arg.split_once("=@").map(|(_, rhs)| rhs))
                .unwrap_or(arg.as_str());
            if candidate.starts_with('-') {
                continue;
            }
            if is_sensitive_secret_path(candidate) {
                push_hit(
                    hits,
                    "secret.sensitive-file",
                    "secret",
                    "high",
                    action_for_mode(mode, "deny"),
                    &format!("命令 `{prog}` 试图读取或传输敏感凭据文件 `{candidate}`"),
                    "改读 `.env.example` / 使用环境变量名或 `secret://<key>` 引用",
                    preview(&cmd.raw),
                    cfg,
                    project,
                );
                break;
            }
        }
    }
}

fn eval_git(
    args: &[String],
    raw: &str,
    mode: SafetyMode,
    cfg: &SafetyNetConfig,
    project: &ProjectPolicy,
    hits: &mut Vec<RuleHit>,
) {
    // 跳过 git 全局选项（如 -C <dir> / -c k=v）定位子命令
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if matches!(a, "-C" | "-c" | "--git-dir" | "--work-tree" | "--exec-path") {
            i += 2;
        } else if a.starts_with('-') {
            i += 1;
        } else {
            break;
        }
    }
    let Some(sub) = args.get(i).map(|s| s.as_str()) else {
        return;
    };
    let rest = &args[i + 1..];

    match sub {
        "reset" if rest.iter().any(|a| a == "--hard" || a == "--merge") => {
            push_hit(
                hits,
                "git.reset-hard",
                "git",
                "critical",
                action_for_mode(mode, "deny"),
                "检测到 `git reset --hard/--merge`，会不可逆丢弃本地改动",
                "先执行 `git stash push -u` 或改用 `git reset --soft HEAD~1`",
                preview(raw),
                cfg,
                project,
            );
        }
        "clean" => {
            let dry = has_short_flag(rest, 'n') || rest.iter().any(|a| a == "--dry-run");
            let force = has_short_flag(rest, 'f') || rest.iter().any(|a| a == "--force");
            if force && !dry {
                push_hit(
                    hits,
                    "git.clean-force",
                    "git",
                    "critical",
                    action_for_mode(mode, "deny"),
                    "检测到 `git clean -f`，会永久删除未跟踪文件",
                    "先运行 `git clean -nd` 查看待删清单",
                    preview(raw),
                    cfg,
                    project,
                );
            }
        }
        "checkout" => {
            let has_double_dash = rest.iter().any(|a| a == "--");
            let target_dot = rest.iter().any(|a| a == "." || a == "./");
            let is_new_branch = rest.iter().any(|a| a == "-b" || a == "-B");
            if !is_new_branch
                && (target_dot || (has_double_dash && rest.last().is_some_and(|l| l == ".")))
            {
                push_hit(
                    hits,
                    "git.checkout-discard",
                    "git",
                    "high",
                    action_for_mode(mode, "deny"),
                    "检测到 `git checkout -- .`，会批量丢弃工作区改动",
                    "请先 `git stash push -u` 或只恢复单个文件 `git restore <file>`",
                    preview(raw),
                    cfg,
                    project,
                );
            }
        }
        "restore" => {
            let staged_only =
                rest.iter().any(|a| a == "--staged") && !rest.iter().any(|a| a == "--worktree");
            let target_dot = rest.iter().any(|a| a == "." || a == "./");
            if !staged_only && target_dot {
                push_hit(
                    hits,
                    "git.checkout-discard",
                    "git",
                    "high",
                    action_for_mode(mode, "deny"),
                    "检测到 `git restore .`，会批量丢弃工作区改动",
                    "请针对单个文件执行 `git restore <file>` 或先 `git stash push -u`",
                    preview(raw),
                    cfg,
                    project,
                );
            }
        }
        "push" => {
            let has_lease = rest.iter().any(|a| {
                a.starts_with("--force-with-lease") || a.starts_with("--force-if-includes")
            });
            let has_force = has_short_flag(rest, 'f') || rest.iter().any(|a| a == "--force");
            let targets_protected = rest.iter().any(|a| {
                let name = a.rsplit(':').next().unwrap_or(a.as_str());
                PROTECTED_BRANCHES.contains(&name) || name.starts_with("release/")
            });
            let explicit_non_flag_count = rest.iter().filter(|a| !a.starts_with('-')).count();
            let has_explicit_feature_branch = explicit_non_flag_count >= 2 && !targets_protected;
            if has_force && !has_lease {
                if cfg.allow_force_push_feature_branch && has_explicit_feature_branch {
                    return;
                }
                push_hit(
                    hits,
                    "git.force-push",
                    "git",
                    "critical",
                    action_for_mode(mode, "deny"),
                    "检测到 `git push --force / -f`，可能覆盖远端协作历史",
                    "改用 `git push --force-with-lease`（且禁止强推 main/master/release/*）",
                    preview(raw),
                    cfg,
                    project,
                );
            }
        }
        "branch" if rest.iter().any(|a| a == "-D") => {
            push_hit(
                hits,
                "git.branch-delete-force",
                "git",
                "high",
                action_for_mode(mode, "deny"),
                "检测到 `git branch -D` 强制删除分支",
                "改用 `git branch -d <branch>` 安全删除已合并分支",
                preview(raw),
                cfg,
                project,
            );
        }
        "stash"
            if rest
                .first()
                .is_some_and(|a| matches!(a.as_str(), "clear" | "drop")) =>
        {
            push_hit(
                hits,
                "git.stash-destroy",
                "git",
                "high",
                action_for_mode(mode, "deny"),
                "检测到 `git stash clear/drop` 永久删除暂存记录",
                "先执行 `git stash list` 与 `git stash show -p` 确认不再需要",
                preview(raw),
                cfg,
                project,
            );
        }
        "reflog" if rest.first().is_some_and(|a| a == "expire") => {
            push_hit(
                hits,
                "git.reflog-expire",
                "git",
                "critical",
                action_for_mode(mode, "deny"),
                "检测到 `git reflog expire`，会销毁误操作恢复点",
                "保留默认 Git reflog 保留策略",
                preview(raw),
                cfg,
                project,
            );
        }
        "gc" if rest.iter().any(|a| a.starts_with("--prune=now")) => {
            push_hit(
                hits,
                "git.reflog-expire",
                "git",
                "critical",
                action_for_mode(mode, "deny"),
                "检测到 `git gc --prune=now`，可能永久移除悬空恢复对象",
                "使用默认 `git gc` 即可",
                preview(raw),
                cfg,
                project,
            );
        }
        _ => {}
    }
}

fn eval_rm(
    args: &[String],
    raw: &str,
    mode: SafetyMode,
    cfg: &SafetyNetConfig,
    project: &ProjectPolicy,
    hits: &mut Vec<RuleHit>,
) {
    let recursive = has_short_flag(args, 'r')
        || has_short_flag(args, 'R')
        || args.iter().any(|a| a == "--recursive");
    if !recursive {
        return;
    }
    let targets: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with('-') && *a != "--")
        .collect();
    if targets.is_empty() {
        return;
    }
    for t in &targets {
        if is_critical_delete_target(t) {
            push_hit(
                hits,
                "fs.rm-critical-path",
                "fs",
                "critical",
                action_for_mode(mode, "deny"),
                &format!("检测到递归删除高危路径 `{t}`"),
                "请明确指定业务子目录或先备份到临时目录",
                preview(raw),
                cfg,
                project,
            );
            return;
        }
    }
    if mode == SafetyMode::Strict {
        let all_ephemeral = targets.iter().all(|t| is_ephemeral_build_dir(t));
        if !all_ephemeral {
            push_hit(
                hits,
                "fs.rm-recursive-strict",
                "fs",
                "medium",
                "ask",
                "strict 模式：检测到对非构建/缓存目录执行递归删除",
                "确认目标路径清单无误后再批准执行",
                preview(raw),
                cfg,
                project,
            );
        }
    }
}

fn eval_find(
    args: &[String],
    raw: &str,
    mode: SafetyMode,
    cfg: &SafetyNetConfig,
    project: &ProjectPolicy,
    hits: &mut Vec<RuleHit>,
) {
    let Some(delete_idx) = args.iter().position(|a| a == "-delete") else {
        return;
    };
    let mut i = 0usize;
    while i < delete_idx {
        match args[i].as_str() {
            "-H" | "-L" | "-P" | "-E" | "-X" | "-d" | "-s" | "-x" => i += 1,
            "-D" => i += 2,
            s if s.starts_with("-O") => i += 1,
            _ => break,
        }
    }
    let mut roots: Vec<&str> = Vec::new();
    for a in &args[i.min(delete_idx)..delete_idx] {
        // 修复原因/依据：find 允许同时指定多个起点路径，仅检查首个参数会被 `find /tmp / -delete` 绕过；
        // 在首个表达式谓词（`-...`、`!`、`(`、`,`）处停止，避免把 `-name "*"` 的参数误判为根路径。
        if a.starts_with('-') || a == "!" || a == "(" || a == "," {
            break;
        }
        roots.push(a.as_str());
    }
    if roots.is_empty() {
        roots.push(".");
    }
    for root in roots {
        if is_critical_delete_target(root) {
            push_hit(
                hits,
                "fs.find-delete-root",
                "fs",
                "critical",
                action_for_mode(mode, "deny"),
                &format!("检测到在 `{root}` 执行 `find -delete`"),
                "先去掉 `-delete` 检查匹配清单，并将起点限定在具体子目录",
                preview(raw),
                cfg,
                project,
            );
            break;
        }
    }
}

fn has_short_flag(args: &[String], flag: char) -> bool {
    for a in args {
        if a == "--" {
            break;
        }
        if a.starts_with('-') && !a.starts_with("--") && a.chars().skip(1).any(|c| c == flag) {
            return true;
        }
    }
    false
}

/// 判断目标路径是否为系统根、主目录、通配全量、敏感系统目录或 `.git` 目录（大小写不敏感）。
pub fn is_critical_delete_target(raw: &str) -> bool {
    let raw_trimmed = raw.trim();
    if raw_trimmed == "/" || raw_trimmed == "\\" {
        return true;
    }
    // 修复原因/依据：归一化分隔符与大小写，避免 `c:\windows`、`~/.ssh`、`/etc/passwd` 等变体绕过拦截。
    let norm = raw_trimmed
        .trim_end_matches(['/', '\\'])
        .replace('\\', "/")
        .to_ascii_lowercase();
    matches!(
        norm.as_str(),
        "" | "/"
            | "/*"
            | "."
            | ".."
            | "*"
            | "~"
            | "$home"
            | "${home}"
            | "$home/*"
            | "/etc"
            | "/etc/passwd"
            | "/etc/shadow"
            | "/etc/sudoers"
            | "/usr"
            | "/bin"
            | "/sbin"
            | "/var"
            | "/opt"
            | "/system"
            | "/library"
            | "/users"
            | "/home"
            | "/root"
            | "~/.ssh"
            | "$home/.ssh"
            | "${home}/.ssh"
            | "c:"
            | "c:/windows"
            | ".git"
    ) || norm.ends_with("/.git")
        || norm.ends_with("/.ssh")
        || norm == "~/*"
}

fn is_ephemeral_build_dir(raw: &str) -> bool {
    let base = raw
        .trim()
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw);
    SAFE_EPHEMERAL_DIRS.contains(&base) || raw.starts_with("/tmp/")
}

/// 判断路径是否指向敏感凭据/私钥文件（排除 `.env.example` / `.env.sample` / `.env.template`）。
pub fn is_sensitive_secret_path(raw: &str) -> bool {
    let norm = raw.trim().replace('\\', "/").to_ascii_lowercase();
    let norm_prefixed = format!("/{}", norm.trim_start_matches("./").trim_start_matches('/'));
    let base = norm.rsplit('/').next().unwrap_or(&norm);

    // 放行安全模板文件
    if matches!(
        base,
        ".env.example" | ".env.sample" | ".env.template" | ".env.dist" | ".env.schema"
    ) || base.ends_with(".example")
        || base.ends_with(".sample")
    {
        return false;
    }

    if base == ".env" || base.starts_with(".env.") {
        return true;
    }
    if matches!(
        base,
        "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
            | ".npmrc"
            | ".pypirc"
            | ".netrc"
            | ".htpasswd"
            | "credentials.json"
            | "service-account.json"
            | "master.key"
            | "secrets.yaml"
            | "secrets.yml"
            | "secrets.json"
    ) {
        return true;
    }
    if base.ends_with(".pem")
        || base.ends_with(".key")
        || base.ends_with(".p12")
        || base.ends_with(".pfx")
    {
        // 排除常见公钥命名
        if !base.ends_with(".pub.pem") && !base.ends_with("_pub.pem") {
            return true;
        }
    }
    // 修复原因/依据：通过前置 `/` 兼容相对路径（如 `.ssh/id_rsa`、`.aws/credentials`、`.kube/config`、`.docker/config.json`）。
    if norm_prefixed.contains("/.ssh/")
        && !base.ends_with(".pub")
        && base != "known_hosts"
        && base != "config"
    {
        return true;
    }
    if norm_prefixed == "/etc/passwd"
        || norm_prefixed == "/etc/shadow"
        || norm_prefixed.contains("/.aws/credentials")
        || norm_prefixed.contains("/.kube/config")
        || norm_prefixed.contains("/.docker/config.json")
        || norm_prefixed.contains("/.config/gcloud/")
    {
        return true;
    }
    false
}

fn action_for_mode(mode: SafetyMode, default_action: &'static str) -> &'static str {
    match mode {
        SafetyMode::Warn => "inject",
        SafetyMode::Off => "allow",
        SafetyMode::Standard | SafetyMode::Strict => default_action,
    }
}

fn is_rule_disabled(rule_id: &str, cfg: &SafetyNetConfig, _project: &ProjectPolicy) -> bool {
    // 修复原因/依据：项目级 .zhuye/safety-net.json 仅允许收紧，禁止关闭任何内置或自定义安全规则。
    let allows = cfg.parsed_allows();
    allows.iter().any(|r| r == rule_id)
}

#[allow(clippy::too_many_arguments)]
fn push_hit(
    hits: &mut Vec<RuleHit>,
    rule_id: &str,
    category: &str,
    severity: &str,
    action: &str,
    reason: &str,
    alternative: &str,
    matched: String,
    cfg: &SafetyNetConfig,
    project: &ProjectPolicy,
) {
    if is_rule_disabled(rule_id, cfg, project) {
        return;
    }
    hits.push(RuleHit {
        rule_id: rule_id.to_string(),
        category: category.to_string(),
        severity: severity.to_string(),
        action: action.to_string(),
        reason: reason.to_string(),
        alternative: alternative.to_string(),
        matched,
    });
}

fn preview(raw: &str) -> String {
    let trimmed = raw.trim().replace(['\r', '\n'], " ");
    let mut end = trimmed.len().min(200);
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    if end < trimmed.len() {
        format!("{}...", &trimmed[..end])
    } else {
        trimmed
    }
}
