//! 零依赖纯 Rust QR Code 编码器（ISO/IEC 18004，Byte 模式，纠错等级 M，Version 1..=10）。
//!
//! 支持最大 213 UTF-8 字节载荷（完整覆盖 Tailscale MagicDNS / IP URL 及可选 Token），
//! 供 Desktop GPUI 原生网格绘制与 Sidecar `/mobile/api/qr.svg` 共享单一真源。

/// 编码完成的二维二维码矩阵（`true` 为深色模块，`false` 为浅色模块）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    pub version: u8,
    pub size: usize,
    /// 行优先展开的模块数组，长度严格为 `size * size`。
    pub modules: Vec<bool>,
}

impl QrMatrix {
    #[inline]
    pub fn get(&self, row: usize, col: usize) -> bool {
        self.modules[row * self.size + col]
    }

    /// 渲染为水平游程合并的轻量 SVG 字符串（零内联脚本，自带纯白静区背景）。
    pub fn to_svg(&self, quiet_zone: usize) -> String {
        let total = self.size + quiet_zone * 2;
        let mut path = String::with_capacity(self.size * self.size);
        for r in 0..self.size {
            let mut c = 0;
            while c < self.size {
                if self.get(r, c) {
                    let start = c;
                    while c < self.size && self.get(r, c) {
                        c += 1;
                    }
                    let len = c - start;
                    path.push_str(&format!(
                        "M{},{}h{}v1h-{}z",
                        start + quiet_zone,
                        r + quiet_zone,
                        len,
                        len
                    ));
                } else {
                    c += 1;
                }
            }
        }
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {total} {total}" shape-rendering="crispEdges"><rect width="{total}" height="{total}" fill="#ffffff"/><path d="{path}" fill="#111111"/></svg>"##
        )
    }
}

struct VersionSpec {
    version: u8,
    data_cw: usize,
    ec_per_block: usize,
    g1_blocks: usize,
    g1_data: usize,
    g2_blocks: usize,
    g2_data: usize,
    align: &'static [usize],
}

/// 纠错等级 M（约 15% 容错）的 Version 1..=10 参数表（ISO/IEC 18004 Table 9 & Annex E）。
const SPECS: &[VersionSpec] = &[
    VersionSpec {
        version: 1,
        data_cw: 16,
        ec_per_block: 10,
        g1_blocks: 1,
        g1_data: 16,
        g2_blocks: 0,
        g2_data: 0,
        align: &[],
    },
    VersionSpec {
        version: 2,
        data_cw: 28,
        ec_per_block: 16,
        g1_blocks: 1,
        g1_data: 28,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 18],
    },
    VersionSpec {
        version: 3,
        data_cw: 44,
        ec_per_block: 26,
        g1_blocks: 1,
        g1_data: 44,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 22],
    },
    VersionSpec {
        version: 4,
        data_cw: 64,
        ec_per_block: 18,
        g1_blocks: 2,
        g1_data: 32,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 26],
    },
    VersionSpec {
        version: 5,
        data_cw: 86,
        ec_per_block: 24,
        g1_blocks: 2,
        g1_data: 43,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 30],
    },
    VersionSpec {
        version: 6,
        data_cw: 108,
        ec_per_block: 16,
        g1_blocks: 4,
        g1_data: 27,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 34],
    },
    VersionSpec {
        version: 7,
        data_cw: 124,
        ec_per_block: 18,
        g1_blocks: 4,
        g1_data: 31,
        g2_blocks: 0,
        g2_data: 0,
        align: &[6, 22, 38],
    },
    VersionSpec {
        version: 8,
        data_cw: 154,
        ec_per_block: 22,
        g1_blocks: 2,
        g1_data: 38,
        g2_blocks: 2,
        g2_data: 39,
        align: &[6, 24, 42],
    },
    VersionSpec {
        version: 9,
        data_cw: 182,
        ec_per_block: 22,
        g1_blocks: 3,
        g1_data: 36,
        g2_blocks: 2,
        g2_data: 37,
        align: &[6, 26, 46],
    },
    VersionSpec {
        version: 10,
        data_cw: 216,
        ec_per_block: 26,
        g1_blocks: 4,
        g1_data: 43,
        g2_blocks: 1,
        g2_data: 44,
        align: &[6, 28, 50],
    },
];

/// 将任意 UTF-8 字符串编码为 QR Code 矩阵（Byte 模式 / EC-M）。
pub fn encode_qr(text: &str) -> Result<QrMatrix, String> {
    let bytes = text.as_bytes();
    let spec = SPECS
        .iter()
        .find(|s| {
            let count_bits = if s.version <= 9 { 8 } else { 16 };
            4 + count_bits + bytes.len() * 8 <= s.data_cw * 8
        })
        .ok_or_else(|| format!("二维码载荷超出上限（{} > 213 字节）", bytes.len()))?;

    let data_cw = encode_data_codewords(bytes, spec);
    let final_cw = interleave_with_ec(&data_cw, spec);
    let size = (spec.version as usize) * 4 + 17;

    let mut base = vec![false; size * size];
    let mut reserved = vec![false; size * size];
    place_function_patterns(&mut base, &mut reserved, size, spec);
    place_data_bits(&mut base, &reserved, size, &final_cw);

    let mut best_score = u32::MAX;
    let mut best_modules = Vec::new();
    for mask in 0..8u8 {
        let mut candidate = base.clone();
        apply_mask(&mut candidate, &reserved, size, mask);
        write_format_bits(&mut candidate, size, mask);
        let score = penalty_score(&candidate, size);
        if score < best_score {
            best_score = score;
            best_modules = candidate;
        }
    }
    Ok(QrMatrix {
        version: spec.version,
        size,
        modules: best_modules,
    })
}

fn push_bits(buf: &mut Vec<bool>, val: u32, count: usize) {
    for i in (0..count).rev() {
        buf.push(((val >> i) & 1) != 0);
    }
}

fn encode_data_codewords(bytes: &[u8], spec: &VersionSpec) -> Vec<u8> {
    let mut bits = Vec::with_capacity(spec.data_cw * 8);
    // Byte 模式指示符 `0100` + 长度字段（V1..9 为 8 位，V10 为 16 位）。
    push_bits(&mut bits, 0b0100, 4);
    let count_bits = if spec.version <= 9 { 8 } else { 16 };
    push_bits(&mut bits, bytes.len() as u32, count_bits);
    for &b in bytes {
        push_bits(&mut bits, b as u32, 8);
    }
    let term = (spec.data_cw * 8 - bits.len()).min(4);
    push_bits(&mut bits, 0, term);
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let mut cw = Vec::with_capacity(spec.data_cw);
    for chunk in bits.chunks(8) {
        let mut b = 0u8;
        for &bit in chunk {
            b = (b << 1) | u8::from(bit);
        }
        cw.push(b);
    }
    let mut pad_toggle = false;
    while cw.len() < spec.data_cw {
        cw.push(if pad_toggle { 0x11 } else { 0xEC });
        pad_toggle = !pad_toggle;
    }
    cw
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut res = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            res ^= a;
        }
        let hi = (a & 0x80) != 0;
        a <<= 1;
        if hi {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    res
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut poly = vec![1u8];
    let mut root = 1u8;
    for _ in 0..degree {
        let mut next = vec![0u8; poly.len() + 1];
        for (i, &coef) in poly.iter().enumerate() {
            next[i] ^= coef;
            next[i + 1] ^= gf_mul(coef, root);
        }
        poly = next;
        root = gf_mul(root, 2);
    }
    poly
}

fn rs_remainder(data: &[u8], ec_len: usize) -> Vec<u8> {
    let poly = rs_generator(ec_len);
    let mut rem = vec![0u8; ec_len];
    for &b in data {
        let factor = b ^ rem[0];
        rem.copy_within(1.., 0);
        rem[ec_len - 1] = 0;
        for (i, slot) in rem.iter_mut().enumerate() {
            *slot ^= gf_mul(poly[i + 1], factor);
        }
    }
    rem
}

fn interleave_with_ec(data: &[u8], spec: &VersionSpec) -> Vec<u8> {
    let mut data_blocks = Vec::new();
    let mut ec_blocks = Vec::new();
    let mut off = 0;
    for (count, len) in [
        (spec.g1_blocks, spec.g1_data),
        (spec.g2_blocks, spec.g2_data),
    ] {
        for _ in 0..count {
            let blk = &data[off..off + len];
            data_blocks.push(blk);
            ec_blocks.push(rs_remainder(blk, spec.ec_per_block));
            off += len;
        }
    }
    let max_data = spec.g1_data.max(spec.g2_data);
    let total_blocks = spec.g1_blocks + spec.g2_blocks;
    let mut out = Vec::with_capacity(spec.data_cw + total_blocks * spec.ec_per_block);
    for i in 0..max_data {
        for blk in &data_blocks {
            if i < blk.len() {
                out.push(blk[i]);
            }
        }
    }
    for i in 0..spec.ec_per_block {
        for ec in &ec_blocks {
            out.push(ec[i]);
        }
    }
    out
}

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

fn place_function_patterns(grid: &mut [bool], res: &mut [bool], size: usize, spec: &VersionSpec) {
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

fn place_data_bits(grid: &mut [bool], res: &[bool], size: usize, cw: &[u8]) {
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

fn apply_mask(grid: &mut [bool], res: &[bool], size: usize, mask: u8) {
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

fn write_format_bits(grid: &mut [bool], size: usize, mask: u8) {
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

fn penalty_score(grid: &[bool], size: usize) -> u32 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_encodes_tailscale_url_with_valid_structure_and_svg() {
        let url = "http://macbook-pro.tail12345.ts.net:4732/";
        let mat = encode_qr(url).expect("encode url");
        assert!((2..=10).contains(&mat.version));
        assert_eq!(mat.modules.len(), mat.size * mat.size);
        for (tr, tc) in [(0, 0), (0, mat.size - 7), (mat.size - 7, 0)] {
            for dr in 2..=4 {
                for dc in 2..=4 {
                    assert!(mat.get(tr + dr, tc + dc));
                }
            }
            for i in 0..7 {
                assert!(mat.get(tr, tc + i) && mat.get(tr + 6, tc + i));
            }
        }
        for i in 8..mat.size - 8 {
            assert_eq!(mat.get(6, i), i % 2 == 0);
            assert_eq!(mat.get(i, 6), i % 2 == 0);
        }
        assert!(mat.get(4 * mat.version as usize + 9, 8));
        for i in 0..6 {
            assert_eq!(mat.get(8, i), mat.get(mat.size - 1 - i, 8));
            assert_eq!(mat.get(5 - i, 8), mat.get(8, mat.size - 6 + i));
        }
        assert_eq!(mat.get(8, 7), mat.get(mat.size - 7, 8));
        assert_eq!(mat.get(8, 8), mat.get(8, mat.size - 8));
        assert_eq!(mat.get(7, 8), mat.get(8, mat.size - 7));
        let svg = mat.to_svg(4);
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>") && !svg.contains("<script"));
    }

    #[test]
    fn rs_syndrome_is_zero_for_encoded_codewords() {
        let spec = &SPECS[2];
        let data = encode_data_codewords(b"https://zhuye.ts.net:4732/?token=abc123", spec);
        let ec = rs_remainder(&data, spec.ec_per_block);
        let mut full = data;
        full.extend_from_slice(&ec);
        let mut root = 1u8;
        for i in 0..spec.ec_per_block {
            let mut acc = 0u8;
            for &b in &full {
                acc = gf_mul(acc, root) ^ b;
            }
            assert_eq!(acc, 0, "syndrome[{i}] must be 0");
            root = gf_mul(root, 2);
        }
    }

    #[test]
    fn qr_rejects_oversized_payload_and_supports_version_10() {
        assert_eq!(encode_qr(&"a".repeat(213)).expect("v10").version, 10);
        assert!(encode_qr(&"a".repeat(214)).is_err());
    }
}
