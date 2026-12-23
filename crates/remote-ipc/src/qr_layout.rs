//! QR Code 矩阵功能图案排布、数据填位、掩码评估与格式信息编码（拆分自 `qr.rs` 守 ≤ 500 行预算）。

use super::qr::VersionSpec;

fn set_fn(grid: &mut [bool], res: &mut [bool], size: usize, r: usize, c: usize, dark: bool) {
    let idx = r * size + c;
    grid[idx] = dark;
    res[idx] = true;
}

fn place_finder(grid: &mut [bool], res: &mut [bool], size: usize, top: usize, left: usize) {
    for dr in -1i32..=7 {
        for dc in -1i32..=7 {
            let (r, c) = (top as i32 + dr, left as i32 + dc);
            if r < 0 || c < 0 || r >= size as i32 || c >= size as i32 {
                continue;
            }
            let dark = (0..=6).contains(&dr)
                && (0..=6).contains(&dc)
                && (dr == 0
                    || dr == 6
                    || dc == 0
                    || dc == 6
                    || ((2..=4).contains(&dr) && (2..=4).contains(&dc)));
            set_fn(grid, res, size, r as usize, c as usize, dark);
        }
    }
}

fn place_alignment(grid: &mut [bool], res: &mut [bool], size: usize, cr: usize, cc: usize) {
    for dr in -2i32..=2 {
        for dc in -2i32..=2 {
            let dark = dr.abs().max(dc.abs()) != 1;
            set_fn(
                grid,
                res,
                size,
                (cr as i32 + dr) as usize,
                (cc as i32 + dc) as usize,
                dark,
            );
        }
    }
}

fn bch_encode(val: u32, degree: usize, poly: u32) -> u32 {
    let mut rem = val << degree;
    while rem != 0 && (31 - rem.leading_zeros() as usize) >= degree {
        let shift = (31 - rem.leading_zeros() as usize) - degree;
        rem ^= poly << shift;
    }
    (val << degree) | rem
}

pub(super) fn place_function_patterns(
    grid: &mut [bool],
    res: &mut [bool],
    size: usize,
    spec: &VersionSpec,
) {
    place_finder(grid, res, size, 0, 0);
    place_finder(grid, res, size, 0, size - 7);
    place_finder(grid, res, size, size - 7, 0);
    for i in 8..size - 8 {
        let dark = (i % 2) == 0;
        if !res[6 * size + i] {
            set_fn(grid, res, size, 6, i, dark);
        }
        if !res[i * size + 6] {
            set_fn(grid, res, size, i, 6, dark);
        }
    }
    for &r in spec.align {
        for &c in spec.align {
            if !res[r * size + c] {
                place_alignment(grid, res, size, r, c);
            }
        }
    }
    for i in 0..9 {
        if i != 6 {
            res[8 * size + i] = true;
            res[i * size + 8] = true;
        }
    }
    for i in 0..8 {
        res[8 * size + (size - 1 - i)] = true;
        res[(size - 1 - i) * size + 8] = true;
    }
    set_fn(grid, res, size, 4 * spec.version as usize + 9, 8, true);
    if spec.version >= 7 {
        let bits = bch_encode(spec.version as u32, 12, 0x1F25);
        for i in 0..18 {
            let dark = ((bits >> i) & 1) != 0;
            let (a, b) = (size - 11 + (i % 3), i / 3);
            set_fn(grid, res, size, b, a, dark);
            set_fn(grid, res, size, a, b, dark);
        }
    }
}

pub(super) fn place_data_bits(grid: &mut [bool], res: &[bool], size: usize, cw: &[u8]) {
    let mut bit_idx = 0usize;
    let total_bits = cw.len() * 8;
    let mut col = size as i32 - 1;
    let mut upward = true;
    while col > 0 {
        if col == 6 {
            col -= 1;
        }
        for step in 0..size {
            let r = if upward { size - 1 - step } else { step };
            for dc in 0..2 {
                let idx = r * size + (col - dc) as usize;
                if !res[idx] && bit_idx < total_bits {
                    grid[idx] = ((cw[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0;
                    bit_idx += 1;
                }
            }
        }
        col -= 2;
        upward = !upward;
    }
}

pub(super) fn apply_mask(grid: &mut [bool], res: &[bool], size: usize, mask: u8) {
    for r in 0..size {
        for c in 0..size {
            if res[r * size + c] {
                continue;
            }
            let flip = match mask {
                0 => (r + c) % 2 == 0,
                1 => r % 2 == 0,
                2 => c % 3 == 0,
                3 => (r + c) % 3 == 0,
                4 => (r / 2 + c / 3) % 2 == 0,
                5 => (r * c) % 2 + (r * c) % 3 == 0,
                6 => ((r * c) % 2 + (r * c) % 3) % 2 == 0,
                _ => ((r + c) % 2 + (r * c) % 3) % 2 == 0,
            };
            if flip {
                grid[r * size + c] = !grid[r * size + c];
            }
        }
    }
}

pub(super) fn write_format_bits(grid: &mut [bool], size: usize, mask: u8) {
    // 纠错等级 M 的 2-bit 指示位为 `00`。
    let raw = bch_encode(mask as u32, 10, 0x537) ^ 0x5412;
    let bit = |i: usize| ((raw >> i) & 1) != 0;
    for i in 0..6 {
        grid[8 * size + i] = bit(14 - i);
    }
    grid[8 * size + 7] = bit(8);
    grid[8 * size + 8] = bit(7);
    grid[7 * size + 8] = bit(6);
    for i in 0..6 {
        grid[(5 - i) * size + 8] = bit(5 - i);
    }
    // 右上副本 (8, size-1..=size-8) = bit 0..=7；左下副本 (size-1..=size-7, 8) = bit 14..=8。
    for i in 0..8 {
        grid[8 * size + (size - 1 - i)] = bit(i);
    }
    for i in 0..7 {
        grid[(size - 1 - i) * size + 8] = bit(14 - i);
    }
}

pub(super) fn penalty_score(grid: &[bool], size: usize) -> u32 {
    let mut score = 0u32;
    for r in 0..size {
        let mut run = 1u32;
        for c in 1..size {
            if grid[r * size + c] == grid[r * size + c - 1] {
                run += 1;
            } else {
                if run >= 5 {
                    score += run - 2;
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += run - 2;
        }
    }
    for c in 0..size {
        let mut run = 1u32;
        for r in 1..size {
            if grid[r * size + c] == grid[(r - 1) * size + c] {
                run += 1;
            } else {
                if run >= 5 {
                    score += run - 2;
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += run - 2;
        }
    }
    for r in 0..size - 1 {
        for c in 0..size - 1 {
            let v = grid[r * size + c];
            if grid[r * size + c + 1] == v
                && grid[(r + 1) * size + c] == v
                && grid[(r + 1) * size + c + 1] == v
            {
                score += 3;
            }
        }
    }
    let dark = grid.iter().filter(|&&m| m).count() as i32;
    let pct = (dark * 100) / (size * size) as i32;
    score + ((pct - 50).unsigned_abs() / 5) * 10
}
