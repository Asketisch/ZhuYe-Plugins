//! 轻量结构化 Shell 命令解析器。
//!
//! 相比脆弱的整串子串/正则匹配，本模块：
//! 1. 按引号与转义感知的方式拆分 `&&` / `||` / `;` / `|` / `&` / 换行；
//! 2. 提取 `$(...)` 与反引号命令替换并递归解析（深度上限 8，超限标记 `obfuscated`）；
//! 3. 剥离前缀环境变量赋值与包装器（`sudo`、`env`、`command`、`nohup`、`nice`、`timeout`、`xargs`）；
//! 4. 递归解包 `sh -c` / `bash -c` / `zsh -c` / `dash -c` / `cmd /c` / `powershell -Command`。

/// 解析后的单条原子命令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommand {
    /// 剥离包装器后的参数数组（`argv[0]` 为实际程序名基名或原始名）。
    pub argv: Vec<String>,
    /// 该子句原始文本（供诊断展示）。
    pub raw: String,
    /// 剥离的包装器链表（例如 `["sudo", "sh -c"]`）。
    pub wrappers: Vec<String>,
    /// 嵌套深度（0 表示顶层）。
    pub depth: usize,
    /// 是否包含需要 `strict` 模式关注的动态构造（如 `eval`）。
    pub obfuscated: bool,
}

/// 递归解析整段 shell 命令文本，返回所有原子命令。
pub fn parse_shell_commands(input: &str) -> Vec<ParsedCommand> {
    let mut out = Vec::new();
    collect_commands(input, &[], 0, &mut out);
    out
}

const MAX_PARSE_DEPTH: usize = 8;

fn collect_commands(input: &str, wrappers: &[String], depth: usize, out: &mut Vec<ParsedCommand>) {
    if input.trim().is_empty() {
        return;
    }
    if depth > MAX_PARSE_DEPTH {
        out.push(ParsedCommand {
            argv: vec!["<truncated>".to_string()],
            raw: input.trim().chars().take(120).collect(),
            wrappers: wrappers.to_vec(),
            depth,
            obfuscated: true,
        });
        return;
    }
    // 1. 提取命令替换 $(...) 与反引号 `...`
    for sub in extract_command_substitutions(input) {
        let mut next_wrappers = wrappers.to_vec();
        next_wrappers.push("$(...)".to_string());
        collect_commands(&sub, &next_wrappers, depth + 1, out);
    }
    // 2. 拆分顶层命令链
    for clause in split_clauses(input) {
        let trimmed = clause.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let tokens = tokenize_shell(trimmed);
        if tokens.is_empty() {
            continue;
        }
        unwrap_and_push(&tokens, trimmed, wrappers, depth, out);
    }
}

fn unwrap_and_push(
    tokens: &[String],
    raw: &str,
    wrappers: &[String],
    depth: usize,
    out: &mut Vec<ParsedCommand>,
) {
    let mut idx = 0usize;
    let mut cur_wrappers = wrappers.to_vec();

    // 剥离前置环境变量赋值 FOO=bar（注意排除命令本身）
    while idx < tokens.len() && is_env_assignment(&tokens[idx]) {
        idx += 1;
    }
    if idx >= tokens.len() {
        return;
    }

    // 剥离常见命令包装器
    loop {
        if idx >= tokens.len() {
            return;
        }
        let prog = prog_basename(&tokens[idx]);
        match prog.as_str() {
            "sudo" | "doas" => {
                cur_wrappers.push(prog);
                idx += 1;
                while idx < tokens.len() {
                    let t = tokens[idx].as_str();
                    if t == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(t, "-u" | "-g" | "-C" | "-h" | "-p" | "-r" | "-t") {
                        idx += 2;
                    } else if t.starts_with('-') || is_env_assignment(t) {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "env" => {
                cur_wrappers.push(prog);
                idx += 1;
                while idx < tokens.len() {
                    let t = tokens[idx].as_str();
                    if t == "--" {
                        idx += 1;
                        break;
                    }
                    let split_arg = if t == "-S" || t == "--split-string" {
                        idx += 1;
                        tokens.get(idx).map(String::as_str)
                    } else if let Some(s) = t.strip_prefix("--split-string=") {
                        Some(s)
                    } else if let Some(s) = t.strip_prefix("-S")
                        && !s.is_empty()
                    {
                        Some(s)
                    } else {
                        None
                    };
                    if let Some(script) = split_arg {
                        // 修复原因/依据：env -S 会将字符串按 shell 风格拆分为实际命令与参数，
                        // 过去直接跳过会漏检 `env -S "rm -rf /"` 等绕过命令。
                        let mut w = cur_wrappers.clone();
                        w.push("env -S".to_string());
                        if depth >= MAX_PARSE_DEPTH {
                            out.push(ParsedCommand {
                                argv: vec!["<truncated>".to_string()],
                                raw: script.trim().chars().take(120).collect(),
                                wrappers: w,
                                depth: depth + 1,
                                obfuscated: true,
                            });
                            return;
                        }
                        collect_commands(script, &w, depth + 1, out);
                        let mut spliced = tokenize_shell(script);
                        spliced.extend(tokens[idx + 1..].iter().cloned());
                        if !spliced.is_empty() {
                            unwrap_and_push(&spliced, raw, &w, depth + 1, out);
                        }
                        return;
                    }
                    if matches!(t, "-u" | "-C") {
                        idx += 2;
                    } else if t.starts_with('-') || is_env_assignment(t) {
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "command" | "builtin" | "nohup" | "time" | "exec" => {
                cur_wrappers.push(prog);
                idx += 1;
                while idx < tokens.len() && tokens[idx].starts_with('-') {
                    if tokens[idx] == "--" {
                        idx += 1;
                        break;
                    }
                    idx += 1;
                }
            }
            "nice" | "ionice" => {
                cur_wrappers.push(prog);
                idx += 1;
                while idx < tokens.len() && tokens[idx].starts_with('-') {
                    if matches!(tokens[idx].as_str(), "-n" | "-c") {
                        idx += 2;
                    } else {
                        idx += 1;
                    }
                }
            }
            "timeout" => {
                cur_wrappers.push(prog);
                idx += 1;
                while idx < tokens.len() && tokens[idx].starts_with('-') {
                    if matches!(
                        tokens[idx].as_str(),
                        "-s" | "-k" | "--signal" | "--kill-after"
                    ) {
                        idx += 2;
                    } else {
                        idx += 1;
                    }
                }
                if idx < tokens.len() {
                    // 跳过时长参数（如 30s / 5）
                    idx += 1;
                }
            }
            "xargs" => {
                cur_wrappers.push(prog);
                idx += 1;
                while idx < tokens.len() && tokens[idx].starts_with('-') {
                    if matches!(
                        tokens[idx].as_str(),
                        "-I" | "-n" | "-P" | "-L" | "-d" | "-E" | "-s"
                    ) {
                        idx += 2;
                    } else {
                        idx += 1;
                    }
                }
            }
            _ => break,
        }
        while idx < tokens.len() && is_env_assignment(&tokens[idx]) {
            idx += 1;
        }
    }

    if idx >= tokens.len() {
        return;
    }

    let rest = &tokens[idx..];
    let head = prog_basename(&rest[0]);

    // 递归解包 sh -c / bash -c / zsh -c / eval
    if matches!(
        head.as_str(),
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "ash"
    ) {
        if let Some(script_idx) = find_dash_c_arg(rest) {
            if let Some(inner) = rest.get(script_idx) {
                let mut w = cur_wrappers.clone();
                w.push(format!("{head} -c"));
                collect_commands(inner, &w, depth + 1, out);
            }
            out.push(ParsedCommand {
                argv: rest.to_vec(),
                raw: raw.to_string(),
                wrappers: cur_wrappers,
                depth,
                obfuscated: true,
            });
            return;
        }
    }

    if head == "cmd" || head == "cmd.exe" {
        if let Some(pos) = rest[1..]
            .iter()
            .position(|a| a.eq_ignore_ascii_case("/c") || a.eq_ignore_ascii_case("/k"))
        {
            let inner = rest[pos + 2..].join(" ");
            if !inner.trim().is_empty() {
                let mut w = cur_wrappers.clone();
                w.push("cmd /c".to_string());
                collect_commands(&inner, &w, depth + 1, out);
            }
            return;
        }
    }

    if matches!(
        head.as_str(),
        "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe"
    ) {
        if let Some(pos) = rest[1..]
            .iter()
            .position(|a| a.eq_ignore_ascii_case("-c") || a.eq_ignore_ascii_case("-command"))
        {
            let inner = rest[pos + 2..].join(" ");
            if !inner.trim().is_empty() {
                let mut w = cur_wrappers.clone();
                w.push("pwsh -Command".to_string());
                collect_commands(&inner, &w, depth + 1, out);
            }
            return;
        }
    }

    if head == "eval" {
        let inner = rest[1..].join(" ");
        let mut w = cur_wrappers.clone();
        w.push("eval".to_string());
        collect_commands(&inner, &w, depth + 1, out);
        out.push(ParsedCommand {
            argv: rest.to_vec(),
            raw: raw.to_string(),
            wrappers: cur_wrappers,
            depth,
            obfuscated: true,
        });
        return;
    }

    out.push(ParsedCommand {
        argv: rest.to_vec(),
        raw: raw.to_string(),
        wrappers: cur_wrappers,
        depth,
        obfuscated: false,
    });
}

fn find_dash_c_arg(tokens: &[String]) -> Option<usize> {
    for (i, tok) in tokens.iter().enumerate().skip(1) {
        if tok == "--" {
            return None;
        }
        if tok == "-c" || (tok.starts_with('-') && !tok.starts_with("--") && tok.contains('c')) {
            return Some(i + 1);
        }
    }
    None
}

fn is_env_assignment(token: &str) -> bool {
    let Some((key, _)) = token.split_once('=') else {
        return false;
    };
    !key.is_empty()
        && key
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 取程序名小写基名（兼容 POSIX 与 Windows 路径）。
pub fn prog_basename(raw: &str) -> String {
    let trimmed = raw.trim();
    let base = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed)
        .to_ascii_lowercase();
    base.strip_suffix(".exe").unwrap_or(&base).to_string()
}

/// 按引号/转义感知拆分顶层 `&&`、`||`、`;`、`|`、`&` 与换行。
pub fn split_clauses(input: &str) -> Vec<String> {
    let mut clauses = Vec::new();
    let mut cur = String::new();
    let mut chars = input.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    while let Some(ch) = chars.next() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && !in_single {
            cur.push(ch);
            escaped = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            cur.push(ch);
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            cur.push(ch);
            continue;
        }
        if !in_single && !in_double {
            match ch {
                ';' | '\n' | '\r' => {
                    clauses.push(std::mem::take(&mut cur));
                    continue;
                }
                '&' => {
                    // 保留重定向 `>&2` / `2>&1` / `&>`
                    let prev_gt = cur.ends_with('>');
                    let next_gt = chars.peek() == Some(&'>');
                    if chars.peek() == Some(&'&') {
                        let _ = chars.next();
                        clauses.push(std::mem::take(&mut cur));
                        continue;
                    }
                    if !prev_gt && !next_gt {
                        clauses.push(std::mem::take(&mut cur));
                        continue;
                    }
                }
                '|' => {
                    if chars.peek() == Some(&'|') {
                        let _ = chars.next();
                    }
                    clauses.push(std::mem::take(&mut cur));
                    continue;
                }
                '(' | ')' | '{' | '}' => {
                    if !cur.trim().is_empty() {
                        clauses.push(std::mem::take(&mut cur));
                    }
                    continue;
                }
                _ => {}
            }
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        clauses.push(cur);
    }
    clauses
}

/// 引号与转义感知的 Shell 分词（移除包裹引号，保留内部内容）。
pub fn tokenize_shell(clause: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut has_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for ch in clause.chars() {
        if escaped {
            cur.push(ch);
            has_token = true;
            escaped = false;
            continue;
        }
        if ch == '\\' && !in_single {
            escaped = true;
            has_token = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            has_token = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            has_token = true;
            continue;
        }
        if ch.is_whitespace() && !in_single && !in_double {
            if has_token {
                tokens.push(std::mem::take(&mut cur));
                has_token = false;
            }
            continue;
        }
        cur.push(ch);
        has_token = true;
    }
    if has_token {
        tokens.push(cur);
    }
    tokens
}

/// 提取非单引号包裹的 `$(...)` 与反引号命令替换内容。
fn extract_command_substitutions(input: &str) -> Vec<String> {
    let mut subs = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && !in_single && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if !in_single && b == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'(' {
            let start = i + 2;
            let mut depth = 1usize;
            let mut j = start;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'\\' => {
                        j += 1;
                    }
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            if depth == 0 && j > start {
                subs.push(input[start..j - 1].to_string());
                i = j;
                continue;
            }
        }
        if !in_single && b == b'`' {
            let start = i + 1;
            if let Some(rel_end) = input[start..].find('`') {
                subs.push(input[start..start + rel_end].to_string());
                i = start + rel_end + 1;
                continue;
            }
        }
        i += 1;
    }
    subs
}
