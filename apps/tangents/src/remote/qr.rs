//! A QR Code encoder (ISO/IEC 18004), as small as the phone link needs: byte mode, error
//! correction level M (about 15% of the code can be lost), versions 1 to 10 (up to 213 bytes;
//! the link is about 50). No crate in the tree encodes QR codes.
//!
//! The steps are the standard's: the bits (mode, count, data, terminator, padding), Reed-Solomon
//! error correction per block over GF(256) and the blocks interleaved, the function patterns
//! (finders, separators, timing, alignment, the dark module, format and version information),
//! the codewords placed in the zigzag, and of the eight masks the one with the lowest penalty.

/// Level M per version 1…10: error correction codewords per block, then (blocks, data codewords
/// each) for the first group and the second.
const M_BLOCKS: [(usize, (usize, usize), (usize, usize)); 10] = [
    (10, (1, 16), (0, 0)),
    (16, (1, 28), (0, 0)),
    (26, (1, 44), (0, 0)),
    (18, (2, 32), (0, 0)),
    (24, (2, 43), (0, 0)),
    (16, (4, 27), (0, 0)),
    (18, (4, 31), (0, 0)),
    (22, (2, 38), (2, 39)),
    (22, (3, 36), (2, 37)),
    (26, (4, 43), (1, 44)),
];

/// Alignment pattern centres per version 1…10.
const ALIGN: [&[usize]; 10] = [&[], &[6, 18], &[6, 22], &[6, 26], &[6, 30], &[6, 34], &[6, 22, 38], &[6, 24, 42], &[6, 26, 46], &[6, 28, 50]];

/// Level M's two format bits.
const LEVEL_M: u32 = 0b00;

/// An encoded code: `size`×`size` modules, dark true, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrCode {
    pub version: usize,
    pub size: usize,
    pub mask: u8,
    modules: Vec<bool>,
    function: Vec<bool>,
}

impl QrCode {
    /// The smallest code holding `data`; none past version 10.
    pub fn encode(data: &[u8]) -> Option<QrCode> {
        let version = (1..=10).find(|&v| capacity(v) >= data.len())?;
        let codewords = codewords(data, version);
        let mut best: Option<(u32, QrCode)> = None;
        for mask in 0..8 {
            let mut q = QrCode::blank(version);
            q.draw_function_patterns();
            q.draw_codewords(&codewords);
            q.apply_mask(mask);
            q.draw_format(mask);
            let p = q.penalty();
            if best.as_ref().is_none_or(|b| p < b.0) {
                best = Some((p, q));
            }
        }
        best.map(|b| b.1)
    }

    /// Whether the module at column `x`, row `y` is dark (outside: light).
    pub fn get(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.modules[y * self.size + x]
    }

    fn blank(version: usize) -> QrCode {
        let size = version * 4 + 17;
        QrCode { version, size, mask: 0, modules: vec![false; size * size], function: vec![false; size * size] }
    }

    fn set_function(&mut self, x: usize, y: usize, dark: bool) {
        let i = y * self.size + x;
        self.modules[i] = dark;
        self.function[i] = true;
    }

    fn draw_function_patterns(&mut self) {
        let size = self.size;
        for i in 0..size {
            self.set_function(6, i, i % 2 == 0);
            self.set_function(i, 6, i % 2 == 0);
        }
        for (x, y) in [(3, 3), (size - 4, 3), (3, size - 4)] {
            self.draw_finder(x, y);
        }
        let align = ALIGN[self.version - 1];
        let last = align.len().saturating_sub(1);
        for (i, &ax) in align.iter().enumerate() {
            for (j, &ay) in align.iter().enumerate() {
                // Not over the finders.
                if (i == 0 && j == 0) || (i == 0 && j == last) || (i == last && j == 0) {
                    continue;
                }
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        let dark = dx.abs().max(dy.abs()) != 1;
                        self.set_function((ax as i32 + dx) as usize, (ay as i32 + dy) as usize, dark);
                    }
                }
            }
        }
        // Reserved for the format (drawn for real with the mask), the version.
        self.draw_format(0);
        self.draw_version();
    }

    /// A finder centred on (`cx`, `cy`) with its separator, clipped to the code.
    fn draw_finder(&mut self, cx: usize, cy: usize) {
        for dy in -4i32..=4 {
            for dx in -4i32..=4 {
                let (x, y) = (cx as i32 + dx, cy as i32 + dy);
                if x < 0 || y < 0 || x >= self.size as i32 || y >= self.size as i32 {
                    continue;
                }
                let d = dx.abs().max(dy.abs());
                self.set_function(x as usize, y as usize, d != 2 && d != 4);
            }
        }
    }

    fn draw_format(&mut self, mask: u8) {
        let bits = format_bits(LEVEL_M, mask);
        let bit = |i: u32| (bits >> i) & 1 != 0;
        let size = self.size;
        for i in 0..=5 {
            self.set_function(8, i, bit(i as u32));
        }
        self.set_function(8, 7, bit(6));
        self.set_function(8, 8, bit(7));
        self.set_function(7, 8, bit(8));
        for i in 9..15 {
            self.set_function(14 - i, 8, bit(i as u32));
        }
        for i in 0..8 {
            self.set_function(size - 1 - i, 8, bit(i as u32));
        }
        for i in 8..15 {
            self.set_function(8, size - 15 + i, bit(i as u32));
        }
        self.set_function(8, size - 8, true);
    }

    fn draw_version(&mut self) {
        if self.version < 7 {
            return;
        }
        let bits = version_bits(self.version as u32);
        for i in 0..18 {
            let dark = (bits >> i) & 1 != 0;
            let (a, b) = (self.size - 11 + i % 3, i / 3);
            self.set_function(a, b, dark);
            self.set_function(b, a, dark);
        }
    }

    fn draw_codewords(&mut self, data: &[u8]) {
        let size = self.size;
        let mut i = 0usize;
        let mut right = size as i32 - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..size {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let upward = (right + 1) & 2 == 0;
                    let y = if upward { size - 1 - vert } else { vert };
                    if !self.function[y * size + x] && i < data.len() * 8 {
                        self.modules[y * size + x] = (data[i >> 3] >> (7 - (i & 7))) & 1 != 0;
                        i += 1;
                    }
                }
            }
            right -= 2;
        }
    }

    fn apply_mask(&mut self, mask: u8) {
        self.mask = mask;
        for y in 0..self.size {
            for x in 0..self.size {
                if !self.function[y * self.size + x] && masked(mask, x, y) {
                    self.modules[y * self.size + x] ^= true;
                }
            }
        }
    }

    /// The standard's penalty (lower reads better): runs, boxes, finder look-alikes, balance.
    fn penalty(&self) -> u32 {
        let n = self.size;
        let mut p = 0u32;
        let line = |k: usize, row: bool| -> Vec<bool> { (0..n).map(|i| if row { self.get(i, k) } else { self.get(k, i) }).collect() };
        for k in 0..n {
            for row in [true, false] {
                let l = line(k, row);
                let mut run = 1;
                for i in 1..=n {
                    if i < n && l[i] == l[i - 1] {
                        run += 1;
                    } else {
                        if run >= 5 {
                            p += 3 + (run - 5) as u32;
                        }
                        run = 1;
                    }
                }
                let pat = [true, false, true, true, true, false, true];
                for i in 0..n.saturating_sub(6) {
                    if l[i..i + 7] == pat {
                        let before = i >= 4 && l[i - 4..i].iter().all(|d| !d);
                        let after = i + 11 <= n && l[i + 7..i + 11].iter().all(|d| !d);
                        if before || after {
                            p += 40;
                        }
                    }
                }
            }
        }
        for y in 0..n - 1 {
            for x in 0..n - 1 {
                let c = self.get(x, y);
                if c == self.get(x + 1, y) && c == self.get(x, y + 1) && c == self.get(x + 1, y + 1) {
                    p += 3;
                }
            }
        }
        let dark = self.modules.iter().filter(|d| **d).count();
        let total = n * n;
        // How many 5% steps the dark share is away from half.
        let k = (dark * 20).abs_diff(total * 10).div_ceil(total).saturating_sub(1);
        p + 10 * k as u32
    }
}

/// Whether mask `mask` flips the module at (`x`, `y`).
fn masked(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (x + y).is_multiple_of(3),
        4 => (x / 3 + y / 2).is_multiple_of(2),
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3).is_multiple_of(2),
        _ => ((x + y) % 2 + x * y % 3).is_multiple_of(2),
    }
}

/// The 15 format bits for a level and mask, BCH-protected and masked with 0x5412.
pub fn format_bits(level: u32, mask: u8) -> u32 {
    let data = level << 3 | u32::from(mask);
    let mut rem = data;
    for _ in 0..10 {
        rem = (rem << 1) ^ ((rem >> 9) * 0x537);
    }
    (data << 10 | rem) ^ 0x5412
}

/// The 18 version bits (versions 7 and up).
pub fn version_bits(version: u32) -> u32 {
    let mut rem = version;
    for _ in 0..12 {
        rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
    }
    version << 12 | rem
}

/// Data codewords of a version at level M.
fn data_codewords(version: usize) -> usize {
    let (_, (b1, d1), (b2, d2)) = M_BLOCKS[version - 1];
    b1 * d1 + b2 * d2
}

/// Bytes a version holds in byte mode at level M.
pub fn capacity(version: usize) -> usize {
    let count_bits = if version < 10 { 8 } else { 16 };
    (data_codewords(version) * 8 - 4 - count_bits) / 8
}

/// The final codeword sequence: data bits, blocks with their error correction, interleaved.
fn codewords(data: &[u8], version: usize) -> Vec<u8> {
    let mut bits: Vec<bool> = Vec::new();
    let mut push = |v: u32, n: u32| (0..n).rev().for_each(|i| bits.push((v >> i) & 1 != 0));
    push(0b0100, 4);
    push(data.len() as u32, if version < 10 { 8 } else { 16 });
    for &b in data {
        push(u32::from(b), 8);
    }
    let cap = data_codewords(version) * 8;
    let term = (cap - bits.len()).min(4);
    bits.extend(std::iter::repeat_n(false, term));
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut bytes: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0u8, |a, b| a << 1 | u8::from(*b))).collect();
    for pad in [0xEC, 0x11].iter().cycle() {
        if bytes.len() >= cap / 8 {
            break;
        }
        bytes.push(*pad);
    }
    let (ec, (b1, d1), (b2, d2)) = M_BLOCKS[version - 1];
    let divisor = rs_divisor(ec);
    let mut blocks: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut at = 0;
    for len in std::iter::repeat_n(d1, b1).chain(std::iter::repeat_n(d2, b2)) {
        let d = bytes[at..at + len].to_vec();
        at += len;
        let e = rs_remainder(&d, &divisor);
        blocks.push((d, e));
    }
    let mut out = Vec::new();
    for i in 0..d1.max(d2) {
        out.extend(blocks.iter().filter_map(|b| b.0.get(i)));
    }
    for i in 0..ec {
        out.extend(blocks.iter().filter_map(|b| b.1.get(i)));
    }
    out
}

/// Multiplication in GF(2⁸) modulo x⁸ + x⁴ + x³ + x² + 1.
fn gf_mul(x: u8, y: u8) -> u8 {
    let mut z: u32 = 0;
    for i in (0..8).rev() {
        z = (z << 1) ^ ((z >> 7) * 0x11D);
        z ^= ((u32::from(y) >> i) & 1) * u32::from(x);
    }
    z as u8
}

/// The generator polynomial of `degree` (its coefficients, highest first, the leading 1 left out).
pub fn rs_divisor(degree: usize) -> Vec<u8> {
    let mut result = vec![0u8; degree];
    if let Some(last) = result.last_mut() {
        *last = 1;
    }
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            result[j] = gf_mul(result[j], root);
            if j + 1 < degree {
                result[j] ^= result[j + 1];
            }
        }
        root = gf_mul(root, 0x02);
    }
    result
}

/// The error correction codewords of `data`.
pub fn rs_remainder(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut result = vec![0u8; divisor.len()];
    for &b in data {
        let factor = b ^ result.first().copied().unwrap_or(0);
        result.remove(0);
        result.push(0);
        for (r, d) in result.iter_mut().zip(divisor) {
            *r ^= gf_mul(*d, factor);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reed_solomon_gives_the_known_error_correction() {
        // "HELLO WORLD" as 1-M (alphanumeric mode), the worked example everyone checks against.
        let data = [32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17];
        assert_eq!(rs_remainder(&data, &rs_divisor(10)), [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
    }

    #[test]
    fn format_and_version_bits_are_the_standards() {
        assert_eq!(format_bits(0b00, 0), 0b101010000010010, "M, mask 0");
        assert_eq!(format_bits(0b01, 0), 0b111011111000100, "L, mask 0");
        assert_eq!(format_bits(0b01, 4), 0b110011000101111, "L, mask 4");
        assert_eq!(format_bits(0b00, 5), 0b100000011001110, "M, mask 5");
        assert_eq!(format_bits(0b00, 7), 0b100101010100000, "M, mask 7");
        assert_eq!(version_bits(7), 0b000111110010010100);
        assert_eq!(version_bits(10), 0b001010010011010011);
    }

    #[test]
    fn capacities_are_the_standards() {
        // Byte mode, level M.
        assert_eq!((1..=10).map(capacity).collect::<Vec<_>>(), [14, 26, 42, 62, 84, 106, 122, 152, 180, 213]);
        let totals: Vec<usize> = M_BLOCKS.iter().map(|(ec, (b1, d1), (b2, d2))| b1 * (d1 + ec) + b2 * (d2 + ec)).collect();
        assert_eq!(totals, [26, 44, 70, 100, 134, 172, 196, 242, 292, 346], "every module used");
    }

    /// Reads the code back: format bits (both copies), unmasks, walks the zigzag, de-interleaves
    /// and checks every block's error correction.
    fn read_back(q: &QrCode) -> Vec<u8> {
        let n = q.size;
        let mut f1 = 0u32;
        let mut f2 = 0u32;
        let mut first = Vec::new();
        for i in 0..=5 {
            first.push((8, i));
        }
        first.extend([(8, 7), (8, 8), (7, 8)]);
        for i in 9..15 {
            first.push((14 - i, 8));
        }
        let mut second = Vec::new();
        for i in 0..8 {
            second.push((n - 1 - i, 8));
        }
        for i in 8..15 {
            second.push((8, n - 15 + i));
        }
        for (i, (&(x1, y1), &(x2, y2))) in first.iter().zip(&second).enumerate() {
            f1 |= u32::from(q.get(x1, y1)) << i;
            f2 |= u32::from(q.get(x2, y2)) << i;
        }
        assert_eq!(f1, f2, "both format copies agree");
        assert_eq!(f1, format_bits(LEVEL_M, q.mask));
        assert!(q.get(8, n - 8), "the dark module");
        // Finders and timing.
        for (x, y) in [(0, 0), (n - 7, 0), (0, n - 7)] {
            assert!((0..7).all(|i| q.get(x + i, y) && q.get(x, y + i) && q.get(x + 6, y + i) && q.get(x + i, y + 6)));
            assert!(q.get(x + 3, y + 3) && !q.get(x + 1, y + 1));
        }
        assert!((8..n - 8).all(|i| q.get(i, 6) == (i % 2 == 0) && q.get(6, i) == (i % 2 == 0)));
        let mut blank = QrCode::blank(q.version);
        blank.draw_function_patterns();
        let mut bits = Vec::new();
        let mut right = n as i32 - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..n {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let y = if (right + 1) & 2 == 0 { n - 1 - vert } else { vert };
                    if !blank.function[y * n + x] {
                        bits.push(q.get(x, y) ^ masked(q.mask, x, y));
                    }
                }
            }
            right -= 2;
        }
        let bytes: Vec<u8> = bits.as_chunks::<8>().0.iter().map(|c| c.iter().fold(0u8, |a, b| a << 1 | u8::from(*b))).collect();
        let (ec, (b1, d1), (b2, d2)) = M_BLOCKS[q.version - 1];
        let lens: Vec<usize> = std::iter::repeat_n(d1, b1).chain(std::iter::repeat_n(d2, b2)).collect();
        let mut blocks: Vec<Vec<u8>> = vec![Vec::new(); lens.len()];
        let mut k = 0;
        for i in 0..d1.max(d2) {
            for (b, len) in blocks.iter_mut().zip(&lens) {
                if i < *len {
                    b.push(bytes[k]);
                    k += 1;
                }
            }
        }
        let mut ecs: Vec<Vec<u8>> = vec![Vec::new(); lens.len()];
        for _ in 0..ec {
            for e in ecs.iter_mut() {
                e.push(bytes[k]);
                k += 1;
            }
        }
        let div = rs_divisor(ec);
        for (b, e) in blocks.iter().zip(&ecs) {
            assert_eq!(&rs_remainder(b, &div), e, "a block's error correction");
        }
        let data: Vec<u8> = blocks.concat();
        // Byte mode, the count, the bytes.
        let bit = |i: usize| (data[i / 8] >> (7 - i % 8)) & 1;
        let read = |from: usize, n: usize| (from..from + n).fold(0usize, |a, i| a << 1 | usize::from(bit(i)));
        assert_eq!(read(0, 4), 0b0100);
        let cb = if q.version < 10 { 8 } else { 16 };
        let len = read(4, cb);
        (0..len).map(|i| read(4 + cb + 8 * i, 8) as u8).collect()
    }

    #[test]
    fn links_encode_and_read_back_at_every_size() {
        for s in [
            "http://192.168.1.23:49152/Ab3-_x9QzR2mK7pL0vWcYg".to_string(),
            "a".to_string(),
            "x".repeat(42),
            "y".repeat(43),
            "z".repeat(150),
            "w".repeat(213),
        ] {
            let q = QrCode::encode(s.as_bytes()).unwrap();
            assert_eq!(q.size, q.version * 4 + 17);
            assert_eq!(read_back(&q), s.as_bytes(), "version {}", q.version);
        }
        assert_eq!(QrCode::encode(b"http://192.168.1.23:49152/Ab3-_x9QzR2mK7pL0vWcYg").unwrap().version, 4, "a link with a 22-character token");
        assert!(QrCode::encode(&[b'v'; 214]).is_none());
        // Every mask is possible, and each reads back.
        for mask in 0..8 {
            let data = b"tangents";
            let cw = codewords(data, 1);
            let mut q = QrCode::blank(1);
            q.draw_function_patterns();
            q.draw_codewords(&cw);
            q.apply_mask(mask);
            q.draw_format(mask);
            assert_eq!(read_back(&q), data);
        }
    }
}
