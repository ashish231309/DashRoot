//! Small, dependency-free QR encoder for the short-lived phone-share URLs.
//!
//! Version 9-L carries up to 230 UTF-8 bytes. The URLs we generate are shorter than 100 bytes.

const VERSION: usize = 9;
const SIZE: usize = 17 + VERSION * 4;
const DATA_CODEWORDS: usize = 232;
const ECC_CODEWORDS_PER_BLOCK: usize = 30;
const BLOCK_DATA: usize = 116;

pub fn encode(text: &str) -> Option<Vec<Vec<bool>>> {
    let bytes = text.as_bytes();
    if bytes.len() > 230 { return None; }
    let data = make_data(bytes)?;
    let words = add_ecc(&data);
    let mut matrix = vec![vec![false; SIZE]; SIZE];
    let mut reserved = vec![vec![false; SIZE]; SIZE];
    draw_finder(&mut matrix, &mut reserved, 0, 0);
    draw_finder(&mut matrix, &mut reserved, SIZE - 7, 0);
    draw_finder(&mut matrix, &mut reserved, 0, SIZE - 7);
    for i in 8..SIZE - 8 {
        set(&mut matrix, &mut reserved, 6, i, i % 2 == 0);
        set(&mut matrix, &mut reserved, i, 6, i % 2 == 0);
    }
    for y in [6, 26, 46] {
        for x in [6, 26, 46] {
            // The three corners occupied by finder patterns are omitted. Alignment patterns at
            // (6, 26) and (26, 6) intentionally replace part of a timing line.
            if (x == 6 && y == 6) || (x == 46 && y == 6) || (x == 6 && y == 46) { continue; }
            draw_alignment(&mut matrix, &mut reserved, x, y);
        }
    }
    draw_version(&mut matrix, &mut reserved);
    reserve_format(&mut reserved);
    place_data(&mut matrix, &reserved, &words);
    // Fixed mask 0: (x + y) % 2 == 0. The format information below identifies it.
    for y in 0..SIZE {
        for x in 0..SIZE {
            if !reserved[y][x] && (x + y) % 2 == 0 { matrix[y][x] = !matrix[y][x]; }
        }
    }
    draw_format(&mut matrix, &mut reserved);
    Some(matrix)
}

fn make_data(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > 230 { return None; }
    let mut bits = Vec::with_capacity(DATA_CODEWORDS * 8);
    push_bits(&mut bits, 0b0100, 4); // byte mode
    push_bits(&mut bits, bytes.len() as u32, 8);
    for &b in bytes { push_bits(&mut bits, u32::from(b), 8); }
    let capacity = DATA_CODEWORDS * 8;
    for _ in 0..4.min(capacity - bits.len()) { bits.push(false); }
    while bits.len() % 8 != 0 { bits.push(false); }
    let mut out = Vec::with_capacity(DATA_CODEWORDS);
    for chunk in bits.chunks_exact(8) {
        out.push(chunk.iter().fold(0u8, |v, bit| (v << 1) | u8::from(*bit)));
    }
    let mut pad = 0xEC;
    while out.len() < DATA_CODEWORDS {
        out.push(pad);
        pad ^= 0xEC ^ 0x11;
    }
    Some(out)
}

fn push_bits(out: &mut Vec<bool>, value: u32, count: usize) {
    for i in (0..count).rev() { out.push((value >> i) & 1 != 0); }
}

fn add_ecc(data: &[u8]) -> Vec<u8> {
    let blocks = [&data[..BLOCK_DATA], &data[BLOCK_DATA..]];
    let ecc = blocks.map(|block| reed_solomon(block, ECC_CODEWORDS_PER_BLOCK));
    let mut out = Vec::with_capacity((BLOCK_DATA + ECC_CODEWORDS_PER_BLOCK) * 2);
    for i in 0..BLOCK_DATA { out.extend(blocks.iter().map(|b| b[i])); }
    for i in 0..ECC_CODEWORDS_PER_BLOCK { out.extend(ecc.iter().map(|b| b[i])); }
    out
}

fn reed_solomon(data: &[u8], degree: usize) -> Vec<u8> {
    let mut divisor = vec![0u8; degree];
    divisor[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            divisor[j] = gf_mul(divisor[j], root);
            if j + 1 < degree { divisor[j] ^= divisor[j + 1]; }
        }
        root = gf_mul(root, 2);
    }
    let mut result = vec![0u8; degree];
    for &b in data {
        let factor = b ^ result[0];
        result.rotate_left(1);
        result[degree - 1] = 0;
        for (r, &d) in result.iter_mut().zip(&divisor) { *r ^= gf_mul(d, factor); }
    }
    result
}

fn gf_mul(mut x: u8, mut y: u8) -> u8 {
    let mut z = 0;
    for _ in 0..8 {
        if y & 1 != 0 { z ^= x; }
        let high = x & 0x80;
        x <<= 1;
        if high != 0 { x ^= 0x1D; }
        y >>= 1;
    }
    z
}

fn set(matrix: &mut [Vec<bool>], reserved: &mut [Vec<bool>], x: usize, y: usize, black: bool) {
    if x < SIZE && y < SIZE {
        matrix[y][x] = black;
        reserved[y][x] = true;
    }
}

fn draw_finder(matrix: &mut [Vec<bool>], reserved: &mut [Vec<bool>], x0: usize, y0: usize) {
    for dy in -1i32..=7 {
        for dx in -1i32..=7 {
            let x = x0 as i32 + dx;
            let y = y0 as i32 + dy;
            if x < 0 || y < 0 || x >= SIZE as i32 || y >= SIZE as i32 { continue; }
            let inside = (0..=6).contains(&dx) && (0..=6).contains(&dy);
            let black = inside && (dx == 0 || dx == 6 || dy == 0 || dy == 6 || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
            set(matrix, reserved, x as usize, y as usize, black);
        }
    }
}

fn draw_alignment(matrix: &mut [Vec<bool>], reserved: &mut [Vec<bool>], cx: usize, cy: usize) {
    for dy in -2i32..=2 {
        for dx in -2i32..=2 {
            let black = dx.abs() == 2 || dy.abs() == 2 || (dx == 0 && dy == 0);
            set(matrix, reserved, (cx as i32 + dx) as usize, (cy as i32 + dy) as usize, black);
        }
    }
}

fn draw_version(matrix: &mut [Vec<bool>], reserved: &mut [Vec<bool>]) {
    // Versions 7+ carry an 18-bit BCH version marker in mirrored 3x6 blocks.
    let mut rem = VERSION as u16;
    for _ in 0..12 { rem = (rem << 1) ^ if rem & 0x800 != 0 { 0x1F25 } else { 0 }; }
    let bits = ((VERSION as u16) << 12) | rem;
    for i in 0..18 {
        let y = i / 3;
        let x = i % 3 + SIZE - 11;
        let bit = (bits >> i) & 1 != 0;
        set(matrix, reserved, x, y, bit);
        set(matrix, reserved, y, x, bit);
    }
}

fn reserve_format(reserved: &mut [Vec<bool>]) {
    for (x, y) in format_positions_a().into_iter().chain(format_positions_b()) { reserved[y][x] = true; }
    reserved[SIZE - 8][8] = true; // fixed dark module
}

fn draw_format(matrix: &mut [Vec<bool>], reserved: &mut [Vec<bool>]) {
    // Error correction level L (01), mask 0; BCH polynomial 0x537, then the QR mask 0x5412.
    let data = 0b01000u16;
    let mut rem = data;
    for _ in 0..10 { rem = (rem << 1) ^ if rem & 0x200 != 0 { 0x537 } else { 0 }; }
    let bits = ((data << 10) | rem) ^ 0x5412;
    for (i, (x, y)) in format_positions_a().into_iter().enumerate() {
        set(matrix, reserved, x, y, (bits >> i) & 1 != 0);
    }
    for (i, (x, y)) in format_positions_b().into_iter().enumerate() {
        set(matrix, reserved, x, y, (bits >> i) & 1 != 0);
    }
    set(matrix, reserved, 8, SIZE - 8, true);
}

fn format_positions_a() -> [(usize, usize); 15] {
    [(8,0),(8,1),(8,2),(8,3),(8,4),(8,5),(8,7),(8,8),(7,8),(5,8),(4,8),(3,8),(2,8),(1,8),(0,8)]
}
fn format_positions_b() -> [(usize, usize); 15] {
    [(SIZE-1,8),(SIZE-2,8),(SIZE-3,8),(SIZE-4,8),(SIZE-5,8),(SIZE-6,8),(SIZE-7,8),(SIZE-8,8),(8,SIZE-7),(8,SIZE-6),(8,SIZE-5),(8,SIZE-4),(8,SIZE-3),(8,SIZE-2),(8,SIZE-1)]
}

fn place_data(matrix: &mut [Vec<bool>], reserved: &[Vec<bool>], words: &[u8]) {
    let mut bit = 0usize;
    let mut right = SIZE as i32 - 1;
    let mut upward = true;
    while right >= 1 {
        if right == 6 { right -= 1; }
        for step in 0..SIZE {
            let y = if upward { SIZE - 1 - step } else { step };
            for dx in 0..2 {
                let x = (right - dx) as usize;
                if reserved[y][x] { continue; }
                let value = words.get(bit / 8).is_some_and(|b| (b >> (7 - bit % 8)) & 1 != 0);
                matrix[y][x] = value;
                bit += 1;
            }
        }
        upward = !upward;
        right -= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_a_local_share_url_into_a_v9_qr_matrix() {
        let qr = encode("https://192.168.1.24:49152/0123456789abcdef0123456789abcdef0123456789abcdef/").unwrap();
        assert_eq!(qr.len(), 53);
        assert!(qr.iter().all(|row| row.len() == 53));
        assert!(qr[0][0] && qr[0][6] && qr[6][0] && qr[6][6]);
        assert!(!qr[1][1]);
    }

    #[test]
    fn rejects_overlong_urls_instead_of_emitting_an_invalid_code() {
        assert!(encode(&"x".repeat(231)).is_none());
    }
}
