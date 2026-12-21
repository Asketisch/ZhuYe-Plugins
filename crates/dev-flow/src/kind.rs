//! 任务类型与各自的访谈维度：每个维度配一个可以直接问出口的问题。
//!
//! 模型做需求时最常见的偷懒是问两三个问题就开工。这里把「该问什么」按任务类型列成清单，
//! 台账据此判断哪些维度还没碰过。

pub const KINDS: &[&str] = &["bugfix", "feature", "refactor", "spike"];

#[derive(Debug, Clone, Copy)]
pub struct Dimension {
    pub id: &'static str,
    pub question: &'static str,
}

const fn dim(id: &'static str, question: &'static str) -> Dimension {
    Dimension { id, question }
}

const FEATURE: &[Dimension] = &[
    dim("users", "这个功能主要给谁用？他们是在什么情况下需要它的？"),
    dim("trigger", "用户从哪里进入这个功能？什么情况下会被触发？"),
    dim("inputs", "需要用户提供什么？每一项缺省时用什么值？"),
    dim("outputs", "成功之后用户看到什么？处理过程中又看到什么？"),
    dim(
        "edge",
        "空数据、超大数据、重复点击、并发操作时分别应该怎样？",
    ),
    dim("permissions", "谁可以使用、谁不可以？产生的数据归谁所有？"),
    dim("data", "新增或改动了哪些存储？已有的旧数据怎么处理？"),
    dim("failure", "中途失败了用户看到什么？怎么回滚或恢复？"),
    dim("observability", "上线之后靠什么判断它是否正常？"),
    dim("rollout", "需要开关或灰度吗？要兼容哪些旧版本？"),
    dim("non_goals", "这次明确不做什么？"),
];

const BUGFIX: &[Dimension] = &[
    dim("repro", "最小复现步骤是什么？在哪个环境、多高的频率出现？"),
    dim("expected", "期望的行为和实际的行为分别是什么？"),
    dim("impact", "影响了谁、有多严重？有没有临时绕过的办法？"),
    dim("cause", "根因在哪一层？支撑这个判断的证据是什么？"),
    dim("scope", "只修这一个症状，还是把同类的入口一起处理？"),
    dim("regression", "用什么测试证明修好了、而且以后不会再犯？"),
    dim("data", "已经产生的错误数据要不要一并修正？"),
];

const REFACTOR: &[Dimension] = &[
    dim("goal", "为什么现在重构？怎样算重构完成？"),
    dim("invariants", "哪些对外行为必须保持不变？"),
    dim("scope", "改哪些模块？明确不碰哪些？"),
    dim("evidence", "靠什么证明行为没有变？"),
    dim("rollout", "能否分步合入？每一步都能独立回滚吗？"),
    dim("risk", "最容易出问题的地方在哪里？"),
];

const SPIKE: &[Dimension] = &[
    dim("question", "这次要回答的到底是哪个问题？"),
    dim("method", "打算怎么做验证？用什么数据或环境？"),
    dim("criteria", "什么样的结果算通过，什么算不通过？"),
    dim("output", "结论以什么形式沉淀下来、交给谁？"),
    dim("limit", "时间盒是多久？到点没有结论怎么办？"),
];

pub fn dimensions(kind: &str) -> Option<&'static [Dimension]> {
    match kind {
        "feature" => Some(FEATURE),
        "bugfix" => Some(BUGFIX),
        "refactor" => Some(REFACTOR),
        "spike" => Some(SPIKE),
        _ => None,
    }
}

pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        "feature" => "新功能",
        "bugfix" => "缺陷修复",
        "refactor" => "重构",
        "spike" => "调研验证",
        _ => "未知类型",
    }
}
