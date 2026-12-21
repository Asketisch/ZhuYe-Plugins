//! 含糊回答的判定：剔除口头上的含糊词，再去掉标点与空白，剩下的实质内容太少就不算回答。
//!
//! 这样「不确定要不要给客服开权限；先只给买家」能过，而「随便」「TBD」「up to you」过不了——
//! 判的是回答里有没有决定，而不是有没有出现某个词。

/// 口头上的含糊说法；英文比较时不分大小写。
const VAGUE_PHRASES: &[&str] = &[
    // 中文
    "随便",
    "都可以",
    "都行",
    "无所谓",
    "不重要",
    "你决定",
    "你看着办",
    "你来定",
    "看着办",
    "不太确定",
    "不确定",
    "不好说",
    "难说",
    "说不准",
    "看情况",
    "到时候再说",
    "到时再说",
    "再说吧",
    "再说",
    "以后再说",
    "之后再定",
    "先这样",
    "按默认",
    "用默认",
    "默认就行",
    "待定",
    "不急",
    "再问问",
    "再确认一下",
    // 英文
    "whatever",
    "up to you",
    "either is fine",
    "either way",
    "i don't care",
    "don't care",
    "dont care",
    "not sure",
    "unsure",
    "maybe later",
    "maybe",
    "you decide",
    "you choose",
    "as you like",
    "no preference",
    "doesn't matter",
    "does not matter",
    "never mind",
    "let's see",
    "we'll see",
    "default is fine",
    "use default",
    "tbd",
    "todo",
];

/// 回答是否算含糊：有效内容（字母、数字、汉字）少于 `min_chars` 个。
pub fn is_vague(text: &str, min_chars: usize) -> bool {
    let mut rest = text.to_lowercase();
    for phrase in VAGUE_PHRASES {
        if rest.contains(phrase) {
            rest = rest.replace(phrase, "");
        }
    }
    rest.chars().filter(|ch| ch.is_alphanumeric()).count() < min_chars
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decision_wrapped_in_a_hedge_is_not_vague() {
        assert!(!is_vague(
            "不确定要不要加开关，先按最常见的情况做：不加开关，上线后看指标再决定",
            8
        ));
        assert!(!is_vague(
            "whatever, use Postgres because ops already runs it in prod",
            8
        ));
        assert!(!is_vague("超时时间不重要，重要的是不要重复付款", 8));
    }

    #[test]
    fn bare_hedges_are_vague() {
        for text in [
            "随便，你决定",
            "TBD",
            "Maybe later",
            "都行，都可以",
            "not sure",
            "todo",
        ] {
            assert!(is_vague(text, 8), "{text}");
        }
    }

    #[test]
    fn the_threshold_is_configurable() {
        assert!(is_vague("按默认配置执行", 8));
        assert!(!is_vague("按默认配置执行", 4));
    }
}
