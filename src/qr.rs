/// Self-contained QR Code encoder (ISO/IEC 18004, Byte mode, Error Correction Level L, Versions 1–10).
#[derive(Debug, Clone)]
pub struct QrMatrix {
    pub size: usize,
    pub modules: Vec<bool>,
}

impl QrMatrix {
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.modules
            .get(y * self.size + x)
            .copied()
            .unwrap_or(false)
    }
}

// Version capacity (byte mode, EC level L) and EC parameters:
// (version, data_codewords, ec_codewords_per_block, blocks_g1, data_g1, blocks_g2, data_g2, align_positions)
struct VersionSpec {
    ver: usize,
    data_cw: usize,
    ec_cw: usize,
    b1: usize,
    d1: usize,
    b2: usize,
    d2: usize,
    align: &'static [usize],
}

const SPECS: &[VersionSpec] = &[
    VersionSpec {
        ver: 1,
        data_cw: 19,
        ec_cw: 7,
        b1: 1,
        d1: 19,
        b2: 0,
        d2: 0,
        align: &[],
    },
    VersionSpec {
        ver: 2,
        data_cw: 34,
        ec_cw: 10,
        b1: 1,
        d1: 34,
        b2: 0,
        d2: 0,
        align: &[6, 18],
    },
    VersionSpec {
        ver: 3,
        data_cw: 55,
        ec_cw: 15,
        b1: 1,
        d1: 55,
        b2: 0,
        d2: 0,
        align: &[6, 22],
    },
    VersionSpec {
        ver: 4,
        data_cw: 80,
        ec_cw: 20,
        b1: 1,
        d1: 80,
        b2: 0,
        d2: 0,
        align: &[6, 26],
    },
    VersionSpec {
        ver: 5,
        data_cw: 108,
        ec_cw: 26,
        b1: 1,
        d1: 108,
        b2: 0,
        d2: 0,
        align: &[6, 30],
    },
    VersionSpec {
        ver: 6,
        data_cw: 136,
        ec_cw: 18,
        b1: 2,
        d1: 68,
        b2: 0,
        d2: 0,
        align: &[6, 34],
    },
    VersionSpec {
        ver: 7,
        data_cw: 156,
        ec_cw: 20,
        b1: 2,
        d1: 78,
        b2: 0,
        d2: 0,
        align: &[6, 22, 38],
    },
    VersionSpec {
        ver: 8,
        data_cw: 194,
        ec_cw: 24,
        b1: 2,
        d1: 97,
        b2: 0,
        d2: 0,
        align: &[6, 24, 42],
    },
    VersionSpec {
        ver: 9,
        data_cw: 232,
        ec_cw: 30,
        b1: 2,
        d1: 116,
        b2: 0,
        d2: 0,
        align: &[6, 26, 46],
    },
    VersionSpec {
        ver: 10,
        data_cw: 274,
        ec_cw: 18,
        b1: 2,
        d1: 68,
        b2: 2,
        d2: 69,
        align: &[6, 28, 50],
    },
];

pub fn encode_qr(text: &str) -> Option<QrMatrix> {
    let bytes = text.as_bytes();
    let spec = SPECS.iter().find(|s| {
        let cc_bits = if s.ver <= 9 { 8 } else { 16 };
        let needed_bits = 4 + cc_bits + bytes.len() * 8;
        needed_bits <= s.data_cw * 8
    })?;

    // Build bit stream
    let mut bits = Vec::with_capacity(spec.data_cw * 8);
    push_bits(&mut bits, 0b0100, 4); // Byte mode
    let cc_bits = if spec.ver <= 9 { 8 } else { 16 };
    push_bits(&mut bits, bytes.len() as u32, cc_bits);
    for &b in bytes {
        push_bits(&mut bits, b as u32, 8);
    }
    let cap_bits = spec.data_cw * 8;
    let term = (cap_bits - bits.len()).min(4);
    push_bits(&mut bits, 0, term);
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut data_cw: Vec<u8> = bits
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| c.iter().fold(0u8, |acc, &b| (acc << 1) | (b as u8)))
        .collect();
    let mut pad_toggle = true;
    while data_cw.len() < spec.data_cw {
        data_cw.push(if pad_toggle { 0xEC } else { 0x11 });
        pad_toggle = !pad_toggle;
    }

    // Split into blocks and compute Reed-Solomon EC codewords
    let gen_poly = rs_generator(spec.ec_cw);
    let mut data_blocks: Vec<&[u8]> = Vec::new();
    let mut ec_blocks: Vec<Vec<u8>> = Vec::new();
    let mut off = 0usize;
    for _ in 0..spec.b1 {
        let blk = &data_cw[off..off + spec.d1];
        ec_blocks.push(rs_remainder(blk, &gen_poly));
        data_blocks.push(blk);
        off += spec.d1;
    }
    for _ in 0..spec.b2 {
        let blk = &data_cw[off..off + spec.d2];
        ec_blocks.push(rs_remainder(blk, &gen_poly));
        data_blocks.push(blk);
        off += spec.d2;
    }

    // Interleave data and EC codewords
    let max_d = spec.d1.max(spec.d2);
    let mut final_cw = Vec::with_capacity(spec.data_cw + (spec.b1 + spec.b2) * spec.ec_cw);
    for i in 0..max_d {
        for blk in &data_blocks {
            if i < blk.len() {
                final_cw.push(blk[i]);
            }
        }
    }
    for i in 0..spec.ec_cw {
        for ec in &ec_blocks {
            final_cw.push(ec[i]);
        }
    }

    let size = spec.ver * 4 + 17;
    let mut base = vec![false; size * size];
    let mut is_func = vec![false; size * size];

    // Place finder patterns + separators
    for (fx, fy) in [(0usize, 0usize), (size - 7, 0), (0, size - 7)] {
        for dy in 0..7 {
            for dx in 0..7 {
                let on = dx == 0
                    || dx == 6
                    || dy == 0
                    || dy == 6
                    || (2..=4).contains(&dx) && (2..=4).contains(&dy);
                set_func(&mut base, &mut is_func, size, fx + dx, fy + dy, on);
            }
        }
    }
    // Separators around finders
    for i in 0..8 {
        if i < size {
            set_func(&mut base, &mut is_func, size, 7, i, false);
            set_func(&mut base, &mut is_func, size, i, 7, false);
            set_func(&mut base, &mut is_func, size, size - 8, i, false);
            set_func(&mut base, &mut is_func, size, size - 1 - i, 7, false);
            set_func(&mut base, &mut is_func, size, i, size - 8, false);
            set_func(&mut base, &mut is_func, size, 7, size - 1 - i, false);
        }
    }
    // Timing patterns
    for i in 8..size - 8 {
        let on = i.is_multiple_of(2);
        set_func(&mut base, &mut is_func, size, i, 6, on);
        set_func(&mut base, &mut is_func, size, 6, i, on);
    }
    // Alignment patterns
    for &ay in spec.align {
        for &ax in spec.align {
            if is_func[ay * size + ax] {
                continue;
            }
            for dy in -2isize..=2 {
                for dx in -2isize..=2 {
                    let on = dx.abs() == 2 || dy.abs() == 2 || (dx == 0 && dy == 0);
                    set_func(
                        &mut base,
                        &mut is_func,
                        size,
                        (ax as isize + dx) as usize,
                        (ay as isize + dy) as usize,
                        on,
                    );
                }
            }
        }
    }
    // Dark module + reserve format info (and version info for ver >= 7)
    set_func(&mut base, &mut is_func, size, 8, size - 8, true);
    for i in 0..9 {
        if !is_func[8 * size + i] {
            is_func[8 * size + i] = true;
        }
        if !is_func[i * size + 8] {
            is_func[i * size + 8] = true;
        }
    }
    for i in 0..8 {
        is_func[8 * size + (size - 1 - i)] = true;
        if i < 7 {
            is_func[(size - 1 - i) * size + 8] = true;
        }
    }
    if spec.ver >= 7 {
        let vbits = version_info_bits(spec.ver);
        for i in 0..18 {
            let on = ((vbits >> i) & 1) != 0;
            let a = size - 11 + (i % 3);
            let b = i / 3;
            set_func(&mut base, &mut is_func, size, a, b, on);
            set_func(&mut base, &mut is_func, size, b, a, on);
        }
    }

    // Place data bits in zig-zag order
    let mut bit_idx = 0usize;
    let total_bits = final_cw.len() * 8;
    let mut x = size as isize - 1;
    let mut upward = true;
    while x > 0 {
        if x == 6 {
            x -= 1;
        }
        for step in 0..size {
            let y = if upward { size - 1 - step } else { step };
            for dx in [0isize, -1] {
                let cx = (x + dx) as usize;
                let idx = y * size + cx;
                if !is_func[idx] {
                    let bit = if bit_idx < total_bits {
                        let b = (final_cw[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1;
                        bit_idx += 1;
                        b != 0
                    } else {
                        false
                    };
                    base[idx] = bit;
                }
            }
        }
        x -= 2;
        upward = !upward;
    }

    // Evaluate all 8 masks and pick lowest penalty
    let mut best_modules = base.clone();
    let mut best_score = u32::MAX;
    for mask in 0..8u8 {
        let mut cand = base.clone();
        for y in 0..size {
            for x in 0..size {
                if !is_func[y * size + x] && mask_bit(mask, x, y) {
                    cand[y * size + x] = !cand[y * size + x];
                }
            }
        }
        apply_format_info(&mut cand, size, mask);
        let score = penalty_score(&cand, size);
        if score < best_score {
            best_score = score;
            best_modules = cand;
        }
    }

    Some(QrMatrix {
        size,
        modules: best_modules,
    })
}

fn push_bits(out: &mut Vec<bool>, val: u32, count: usize) {
    for i in (0..count).rev() {
        out.push(((val >> i) & 1) != 0);
    }
}

fn set_func(base: &mut [bool], is_func: &mut [bool], size: usize, x: usize, y: usize, val: bool) {
    let idx = y * size + x;
    base[idx] = val;
    is_func[idx] = true;
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut res = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            res ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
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
        for (i, &c) in poly.iter().enumerate() {
            next[i] ^= c;
            next[i + 1] ^= gf_mul(c, root);
        }
        poly = next;
        root = gf_mul(root, 2);
    }
    poly
}

fn rs_remainder(data: &[u8], gen_poly: &[u8]) -> Vec<u8> {
    let deg = gen_poly.len() - 1;
    let mut rem = vec![0u8; deg];
    for &b in data {
        let factor = b ^ rem[0];
        rem.copy_within(1.., 0);
        rem[deg - 1] = 0;
        for i in 0..deg {
            rem[i] ^= gf_mul(gen_poly[i + 1], factor);
        }
    }
    rem
}

fn mask_bit(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => ((y / 2) + (x / 3)).is_multiple_of(2),
        5 => ((x * y) % 2) + ((x * y) % 3) == 0,
        6 => (((x * y) % 2) + ((x * y) % 3)).is_multiple_of(2),
        _ => (((x + y) % 2) + ((x * y) % 3)).is_multiple_of(2),
    }
}

fn apply_format_info(grid: &mut [bool], size: usize, mask: u8) {
    // EC level L = 01
    let data = (0b01u32 << 3) | (mask as u32);
    let mut rem = data << 10;
    let poly = 0b101_0011_0111u32;
    for i in (10..=14).rev() {
        if ((rem >> i) & 1) != 0 {
            rem ^= poly << (i - 10);
        }
    }
    let bits = ((data << 10) | rem) ^ 0b101_0100_0001_0010u32;
    for i in 0..=5 {
        grid[8 * size + i] = ((bits >> i) & 1) != 0;
    }
    grid[8 * size + 7] = ((bits >> 6) & 1) != 0;
    grid[8 * size + 8] = ((bits >> 7) & 1) != 0;
    grid[7 * size + 8] = ((bits >> 8) & 1) != 0;
    for i in 9..15 {
        grid[(14 - i) * size + 8] = ((bits >> i) & 1) != 0;
    }
    for i in 0..8 {
        grid[(size - 1 - i) * size + 8] = ((bits >> i) & 1) != 0;
    }
    for i in 8..15 {
        grid[8 * size + (size - 15 + i)] = ((bits >> i) & 1) != 0;
    }
}

fn version_info_bits(ver: usize) -> u32 {
    let mut rem = (ver as u32) << 12;
    let poly = 0b1_1111_0010_0101u32;
    for i in (12..=17).rev() {
        if ((rem >> i) & 1) != 0 {
            rem ^= poly << (i - 12);
        }
    }
    ((ver as u32) << 12) | rem
}

fn penalty_score(grid: &[bool], size: usize) -> u32 {
    let mut score = 0u32;
    for y in 0..size {
        let mut run = 1u32;
        for x in 1..size {
            if grid[y * size + x] == grid[y * size + x - 1] {
                run += 1;
            } else {
                if run >= 5 {
                    score += 3 + (run - 5);
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += 3 + (run - 5);
        }
    }
    for x in 0..size {
        let mut run = 1u32;
        for y in 1..size {
            if grid[y * size + x] == grid[(y - 1) * size + x] {
                run += 1;
            } else {
                if run >= 5 {
                    score += 3 + (run - 5);
                }
                run = 1;
            }
        }
        if run >= 5 {
            score += 3 + (run - 5);
        }
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_url_to_valid_qr_matrix() {
        let qr = encode_qr("https://luqis.live/kite").expect("QR encoding should succeed");
        assert_eq!(qr.size, 25); // Version 2 (25x25)
        // Top-left finder corner must be dark
        assert!(qr.get(0, 0));
        assert!(qr.get(6, 0));
        assert!(!qr.get(1, 1));
    }
}
