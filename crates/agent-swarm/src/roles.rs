//! 角色库与简报提示：把角色职责、任务、上下文和交付约定拼成一份可直接交给子代理的完整提示。
//!
//! 提示里写死「只写报告文件」的隔离规则：子代理的产出只能通过报告回流，主线程只读合并摘要。

use serde_json::json;
use std::fmt::Write;

/// 一个子代理角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Role {
    pub name: &'static str,
    pub title: &'static str,
    pub charter: &'static str,
    /// 只读角色不得修改任何文件；实现者只允许改动任务明确要求的文件。
    pub read_only: bool,
}

pub const ROLES: [Role; 6] = [
    Role {
        name: "scout",
        title: "侦察员",
        charter: "只读快速摸清结构、入口、依赖与风险点，回答「在哪里、大致是什么」，不逐行深挖。",
        read_only: true,
    },
    Role {
        name: "reviewer",
        title: "评审员",
        charter: "按严重度输出结构化 findings：每条带 path、行号、问题描述与证据；只报告问题，不改动代码。",
        read_only: true,
    },
    Role {
        name: "researcher",
        title: "研究员",
        charter: "给出带来源的结论：每条结论标注出处（文件:行号、命令输出或外部资料），区分事实与推断。",
        read_only: true,
    },
    Role {
        name: "oracle",
        title: "核验官",
        charter: "不信任任何自述：重跑命令、复读文件，用退出码与行号证明每条结论。",
        read_only: true,
    },
    Role {
        name: "implementer",
        title: "实现者",
        charter: "在任务明确的窄范围内实现，改动之外不碰任何文件；完成后报告改动清单与自测结果。",
        read_only: false,
    },
    Role {
        name: "advisor",
        title: "顾问",
        charter: "只给建议不改文件：给出方案、取舍与风险，按优先级排序。",
        read_only: true,
    },
];

pub fn find(name: &str) -> Option<&'static Role> {
    ROLES.iter().find(|r| r.name == name)
}

pub fn role_list() -> String {
    ROLES.iter().map(|r| r.name).collect::<Vec<_>>().join(" / ")
}

/// 简报的输入部分。
pub struct BriefSpec<'a> {
    pub pattern: &'a str,
    pub title: &'a str,
    pub instructions: &'a str,
    pub context: &'a str,
    pub files: &'a [String],
    pub report_path: &'a str,
}

/// 生成完整提示。
pub fn build_prompt(role: &Role, spec: &BriefSpec<'_>) -> String {
    let scope = if role.read_only {
        "只做分析，不要修改任何文件。"
    } else {
        "只修改任务明确要求的文件，任务范围之外的任何文件都不要动。"
    };
    let contract = json!({
        "status": "done | partial | blocked",
        "title": "一句话结论",
        "findings": [{
            "severity": "critical | high | medium | low | info",
            "title": "问题标题",
            "path": "相对工作区的路径",
            "line": 0,
            "description": "说明",
            "evidence": "依据"
        }],
        "claims": [{
            "claim": "一条可复核的结论",
            "command": "得出它所跑的命令",
            "exit_code": 0,
            "file": "或：支撑它的文件",
            "line": 0
        }],
        "summary": "整体小结"
    });
    let mut p = String::new();
    let _ = writeln!(
        p,
        "# 子代理任务：{}\n\n你是「{}」（`{}`），在一次 `{}` 协作里独立工作。\n{}\n",
        spec.title, role.title, role.name, spec.pattern, role.charter
    );
    p.push_str("## 任务\n");
    p.push_str(spec.instructions.trim());
    p.push_str("\n\n## 已知上下文\n");
    p.push_str(if spec.context.trim().is_empty() {
        "（无）"
    } else {
        spec.context.trim()
    });
    p.push_str("\n\n## 关注文件\n");
    if spec.files.is_empty() {
        p.push_str("（未指定，自行确定范围）\n");
    } else {
        for f in spec.files {
            let _ = writeln!(p, "- {f}");
        }
    }
    let _ = writeln!(
        p,
        "\n## 交付约定（必须遵守）\n\
         1. {scope}\n\
         2. 唯一允许写入的是报告文件：`{}`（JSON）。\n\
         3. 报告结构：{}\n\
         4. 每条结论都要带可复核的证据：命令 + 退出码，或文件:行号。\n\
         5. 做不到就如实写 status=partial 或 blocked，不要编造结论或证据。",
        spec.report_path,
        serde_json::to_string(&contract).unwrap_or_default()
    );
    p
}
