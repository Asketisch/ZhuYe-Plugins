//! 行级 unified diff：Myers 线性空间算法求最小行差异，再按上下文折叠成 hunk。
//!
//! 输出的是标准 unified diff：`---` / `+++` 头、`@@ -a,b +c,d @@` 与 ` ` / `-` / `+` 前缀的行，
//! 新建文件以 `/dev/null` 为原文、删除文件以 `/dev/null` 为现状，可被 `patch-apply` 原样应用。

/// 单个区间超过这个总行数就不再整体求最小差异，改用「两侧都唯一的行」做锚点切分。
const MAX_DIFF_LINES: usize = 4_000;
/// 求中间蛇时最多探索的步数；超过就把这个区间整体当作替换，保证最坏情况下的耗时有限。
const MAX_DIFF_STEPS: isize = 1_500;
/// 锚点切分的总次数上限：防止「每轮只找到一个锚点」的病态输入把耗时拖成平方级。
const MAX_ANCHOR_PASSES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Keep,
    Remove,
    Add,
}

/// 把文本切成行（去掉行尾换行）；空文本为 0 行，`\r` 保留在行内以保证逐字节往返。
pub fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

/// 头部含 NUL 字节即视为二进制。
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(8 * 1024)].contains(&0)
}

/// Myers 的中间蛇：返回一段匹配 `(起点 x, y, 终点 x, y)`；在 `MAX_DIFF_STEPS` 步内找不到时返回 `None`。
///
/// 对角线只在盒子 `[-m, n]` 内行走，每一步的 x 都钳制到该对角线的合法范围：
/// 不钳制时全不同输入会把路径推到盒子外，`a_hi - x` 这类换算就会下溢。
#[allow(clippy::too_many_arguments)]
fn middle_snake(
    a: &[&str],
    b: &[&str],
    a_lo: usize,
    a_hi: usize,
    b_lo: usize,
    b_hi: usize,
) -> Option<(usize, usize, usize, usize)> {
    let (n, m) = ((a_hi - a_lo) as isize, (b_hi - b_lo) as isize);
    let delta = n - m;
    let odd = delta.rem_euclid(2) == 1;
    let span = n.abs().max(m.abs()).max(MAX_DIFF_STEPS);
    let idx = |k: isize| (k + span + 2) as usize;
    let mut vf = vec![0isize; (2 * span + 5) as usize];
    let mut vb = vec![0isize; (2 * span + 5) as usize];
    // 某一步要处理的对角线 [lo, hi]：限制在盒子内，并对齐到与 d 相同的奇偶
    let diagonals = |d: isize| {
        let mut lo = (-d).max(-m);
        if (lo + d).rem_euclid(2) != 0 {
            lo += 1;
        }
        (lo, d.min(n))
    };
    for d in 0..=MAX_DIFF_STEPS {
        let (lo, hi) = diagonals(d);
        let mut k = lo;
        while k <= hi {
            // 只能沿 b 下移（左下越界）时取 k+1，否则取两条前驱里走得更远的那条
            let mut x =
                if k == -d || k == -m || (k != d && k != n && vf[idx(k - 1)] < vf[idx(k + 1)]) {
                    vf[idx(k + 1)]
                } else {
                    vf[idx(k - 1)] + 1
                };
            x = x.clamp(k.max(0), n.min(m + k));
            let mut y = x - k;
            let (x0, y0) = (x, y);
            while x < n && y < m && a[a_lo + x as usize] == b[b_lo + y as usize] {
                x += 1;
                y += 1;
            }
            vf[idx(k)] = x;
            // delta 为奇数：与上一步（d-1）的反向路径重叠即找到中间蛇；反向对角线是 delta - k
            if odd && (delta - k).abs() < d && x + vb[idx(delta - k)] >= n {
                return Some((
                    a_lo + x0 as usize,
                    b_lo + y0 as usize,
                    a_lo + x as usize,
                    b_lo + y as usize,
                ));
            }
            k += 2;
        }
        let (lo, hi) = diagonals(d);
        let mut k = lo;
        while k <= hi {
            let mut x =
                if k == -d || k == -m || (k != d && k != n && vb[idx(k - 1)] < vb[idx(k + 1)]) {
                    vb[idx(k + 1)]
                } else {
                    vb[idx(k - 1)] + 1
                };
            x = x.clamp(k.max(0), n.min(m + k));
            let mut y = x - k;
            let (x0, y0) = (x, y);
            while x < n && y < m && a[a_hi - 1 - x as usize] == b[b_hi - 1 - y as usize] {
                x += 1;
                y += 1;
            }
            vb[idx(k)] = x;
            // delta 为偶数：与本步的正向路径重叠即找到中间蛇；正向对角线同样是 delta - k
            if !odd && (delta - k).abs() <= d && x + vf[idx(delta - k)] >= n {
                return Some((
                    a_hi - x as usize,
                    b_hi - y as usize,
                    a_hi - x0 as usize,
                    b_hi - y0 as usize,
                ));
            }
            k += 2;
        }
    }
    None
}

/// 「两侧都只出现一次的行」按顺序取最长递增链，作为大块差异的锚点（patience diff）。
fn anchor_pairs(
    a: &[&str],
    b: &[&str],
    a_lo: usize,
    a_hi: usize,
    b_lo: usize,
    b_hi: usize,
) -> Vec<(usize, usize)> {
    use std::collections::HashMap;
    // 行 → (a 中次数, b 中次数, a 中位置, b 中位置)
    let mut seen: HashMap<&str, (u32, u32, usize, usize)> = HashMap::new();
    for (i, line) in a[a_lo..a_hi].iter().enumerate() {
        let entry = seen.entry(line).or_insert((0, 0, 0, 0));
        entry.0 += 1;
        entry.2 = a_lo + i;
    }
    for (j, line) in b[b_lo..b_hi].iter().enumerate() {
        if let Some(entry) = seen.get_mut(line) {
            entry.1 += 1;
            entry.3 = b_lo + j;
        }
    }
    let mut anchors: Vec<(usize, usize)> = seen
        .values()
        .filter(|(ca, cb, _, _)| *ca == 1 && *cb == 1)
        .map(|(_, _, i, j)| (*i, *j))
        .collect();
    anchors.sort_unstable();
    // 最长严格递增子序列（按 b 的位置）：tails[k] 是长度 k+1 的链的末尾锚点
    let mut tails: Vec<usize> = Vec::new();
    let mut prev: Vec<usize> = vec![usize::MAX; anchors.len()];
    for (idx, &(_, jb)) in anchors.iter().enumerate() {
        let pos = tails.partition_point(|&t| anchors[t].1 < jb);
        if pos > 0 {
            prev[idx] = tails[pos - 1];
        }
        if pos == tails.len() {
            tails.push(idx);
        } else {
            tails[pos] = idx;
        }
    }
    let mut out = Vec::new();
    let mut cur = tails.last().copied();
    while let Some(i) = cur {
        out.push(anchors[i]);
        cur = (prev[i] != usize::MAX).then_some(prev[i]);
    }
    out.reverse();
    out
}

/// 求两段文本的匹配行对（升序）。用显式栈代替递归，避免大文件把线程栈打穿。
fn matched_pairs(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut stack = vec![(0usize, a.len(), 0usize, b.len())];
    let mut anchor_passes = MAX_ANCHOR_PASSES;
    while let Some((mut a_lo, mut a_hi, mut b_lo, mut b_hi)) = stack.pop() {
        while a_lo < a_hi && b_lo < b_hi && a[a_lo] == b[b_lo] {
            out.push((a_lo, b_lo));
            a_lo += 1;
            b_lo += 1;
        }
        while a_hi > a_lo && b_hi > b_lo && a[a_hi - 1] == b[b_hi - 1] {
            a_hi -= 1;
            b_hi -= 1;
            out.push((a_hi, b_hi));
        }
        if a_lo == a_hi || b_lo == b_hi {
            continue;
        }
        let mut seeds = Vec::new();
        // 空的中间蛇没有匹配行，但它仍是一个有效的切分点：两侧各自继续求解
        let mut empty_split = None;
        if a_hi - a_lo + b_hi - b_lo <= MAX_DIFF_LINES {
            if let Some((sx, sy, ex, ey)) = middle_snake(a, b, a_lo, a_hi, b_lo, b_hi) {
                seeds = (sx..ex).zip(sy..ey).collect();
                if ex == sx && (sx, sy) != (a_lo, b_lo) && (sx, sy) != (a_hi, b_hi) {
                    empty_split = Some((sx, sy));
                }
            }
        } else if anchor_passes > 0 {
            // 超大输入：用两侧都唯一的行做锚点（patience diff），把差异切成小段再细求
            anchor_passes -= 1;
            seeds = anchor_pairs(a, b, a_lo, a_hi, b_lo, b_hi);
        }
        // 只接受真正相等且两侧都严格递增的行对，保证编辑脚本自洽
        seeds.sort_unstable();
        let mut kept: Vec<(usize, usize)> = Vec::with_capacity(seeds.len());
        for (i, j) in seeds {
            if a[i] == b[j] && kept.last().is_none_or(|&(pi, pj)| i > pi && j > pj) {
                kept.push((i, j));
            }
        }
        if kept.is_empty() {
            if let Some((sx, sy)) = empty_split {
                stack.push((sx, a_hi, sy, b_hi));
                stack.push((a_lo, sx, b_lo, sy));
            }
            continue;
        }
        let (mut pa, mut pb) = (a_lo, b_lo);
        for (i, j) in kept {
            if i > pa && j > pb {
                stack.push((pa, i, pb, j));
            }
            out.push((i, j));
            pa = i + 1;
            pb = j + 1;
        }
        if a_hi > pa && b_hi > pb {
            stack.push((pa, a_hi, pb, b_hi));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// 行级编辑脚本：`Keep` / `Remove` 带原文行号，`Add` 带新文行号。
pub fn line_ops(old: &str, new: &str) -> Vec<(Op, usize)> {
    let (a, b) = (split_lines(old), split_lines(new));
    let mut ops = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0usize, 0usize);
    for (mi, mj) in matched_pairs(&a, &b) {
        while i < mi {
            ops.push((Op::Remove, i));
            i += 1;
        }
        while j < mj {
            ops.push((Op::Add, j));
            j += 1;
        }
        ops.push((Op::Keep, i));
        i += 1;
        j += 1;
    }
    while i < a.len() {
        ops.push((Op::Remove, i));
        i += 1;
    }
    while j < b.len() {
        ops.push((Op::Add, j));
        j += 1;
    }
    ops
}

/// 生成 unified diff 正文（不含 `---` / `+++` 头），返回 `(文本, 新增行数, 删除行数)`。
pub fn hunks(old: &str, new: &str, context: usize) -> (String, usize, usize) {
    let (a, b) = (split_lines(old), split_lines(new));
    let ops = line_ops(old, new);
    let (added, removed) = (
        ops.iter().filter(|(op, _)| *op == Op::Add).count(),
        ops.iter().filter(|(op, _)| *op == Op::Remove).count(),
    );
    // 每个操作之前的旧行 / 新行位置（0 基）
    let mut old_at = Vec::with_capacity(ops.len());
    let mut new_at = Vec::with_capacity(ops.len());
    let (mut oi, mut ni) = (0usize, 0usize);
    for (op, _) in &ops {
        old_at.push(oi);
        new_at.push(ni);
        match op {
            Op::Keep => {
                oi += 1;
                ni += 1;
            }
            Op::Remove => oi += 1,
            Op::Add => ni += 1,
        }
    }
    let context = context.min(20);
    // 相邻的改动段只有重叠或首尾相接才合并：中间隔着未改动行时，上下文为 0 应拆成两个 hunk
    let mut ranges: Vec<(usize, usize)> = Vec::new(); // [start, end) in ops
    for (idx, (op, _)) in ops.iter().enumerate() {
        if *op == Op::Keep {
            continue;
        }
        let start = idx.saturating_sub(context);
        let end = (idx + context + 1).min(ops.len());
        match ranges.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => ranges.push((start, end)),
        }
    }
    let old_open = !old.is_empty() && !old.ends_with('\n');
    let new_open = !new.is_empty() && !new.ends_with('\n');
    let mut out = String::new();
    for (start, end) in ranges {
        let old_count = ops[start..end]
            .iter()
            .filter(|(op, _)| *op != Op::Add)
            .count();
        let new_count = ops[start..end]
            .iter()
            .filter(|(op, _)| *op != Op::Remove)
            .count();
        let pos = |count: usize, at: usize| -> String {
            // 计数为 0 时，起始行号指向 hunk 之前的那一行
            let start = if count == 0 { at } else { at + 1 };
            if count == 1 {
                start.to_string()
            } else {
                format!("{start},{count}")
            }
        };
        out.push_str(&format!(
            "@@ -{} +{} @@\n",
            pos(old_count, old_at[start]),
            pos(new_count, new_at[start])
        ));
        for &(op, line) in &ops[start..end] {
            let (prefix, text, from_old, from_new) = match op {
                Op::Keep => (' ', a[line], true, true),
                Op::Remove => ('-', a[line], true, false),
                Op::Add => ('+', b[line], false, true),
            };
            out.push(prefix);
            out.push_str(text);
            out.push('\n');
            let ends_old = from_old && old_open && line == a.len() - 1;
            let ends_new = from_new && new_open && line == b.len() - 1;
            if ends_old || ends_new {
                out.push_str("\\ No newline at end of file\n");
            }
        }
    }
    (out, added, removed)
}

/// 完整的 unified diff（含文件头）；没有差异时为空串。
pub fn unified(old: &str, new: &str, context: usize, old_label: &str, new_label: &str) -> String {
    let (body, _, _) = hunks(old, new, context);
    if body.is_empty() {
        return String::new();
    }
    format!("--- {old_label}\n+++ {new_label}\n{body}")
}
