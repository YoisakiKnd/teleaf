//! Byte-mode QR versions 1–6, level L. Only version 6 needs two RS blocks.
fn multiply(mut a: u8, mut b: u8) -> u8 {
    let mut result = 0;
    while b != 0 {
        if b & 1 != 0 {
            result ^= a
        }
        a = (a << 1) ^ if a & 128 != 0 { 0x1d } else { 0 };
        b >>= 1;
    }
    result
}
fn parity(data: &[u8], n: usize) -> Vec<u8> {
    let mut generator = vec![0; n];
    generator[n - 1] = 1;
    let mut root = 1;
    for _ in 0..n {
        for i in 0..n {
            generator[i] =
                multiply(generator[i], root) ^ generator.get(i + 1).copied().unwrap_or(0);
        }
        root = multiply(root, 2);
    }
    let mut remainder = vec![0; n];
    for &b in data {
        let factor = b ^ remainder[0];
        remainder.rotate_left(1);
        remainder[n - 1] = 0;
        for (r, &g) in remainder.iter_mut().zip(&generator) {
            *r ^= multiply(g, factor)
        }
    }
    remainder
}
fn codewords(bytes: &[u8], capacity: usize, ecc: usize, blocks: usize) -> Vec<u8> {
    // Four mode bits, eight length bits, byte data, four zero terminator bits.
    let mut data = vec![0x40 | (bytes.len() as u8 >> 4)];
    let mut tail = (bytes.len() as u8) << 4;
    for &b in bytes {
        data.push(tail | (b >> 4));
        tail = b << 4;
    }
    data.push(tail);
    data.extend([0xec, 0x11].into_iter().cycle().take(capacity - data.len()));
    let size = capacity / blocks;
    let groups: Vec<_> = data
        .chunks_exact(size)
        .map(|d| {
            let mut group = d.to_vec();
            group.extend(parity(d, ecc));
            group
        })
        .collect();
    (0..size + ecc)
        .flat_map(|i| groups.iter().map(move |g| g[i]))
        .collect()
}
fn matrix(bytes: &[u8]) -> Option<Vec<Vec<bool>>> {
    let v = [19, 34, 55, 80, 108, 136]
        .iter()
        .position(|&cap| bytes.len() + 2 <= cap)?;
    let words = codewords(
        bytes,
        [19, 34, 55, 80, 108, 136][v],
        [7, 10, 15, 20, 26, 18][v],
        if v == 5 { 2 } else { 1 },
    );
    let n = 21 + 4 * v;
    let mut cells = vec![vec![None; n]; n];
    for (i, cell) in cells[6].iter_mut().enumerate() {
        *cell = Some(i % 2 == 0);
    }
    for (i, row) in cells.iter_mut().enumerate() {
        row[6] = Some(i % 2 == 0);
    }
    for (cx, cy) in [(3, 3), (n - 4, 3), (3, n - 4)] {
        for (y, row) in cells.iter_mut().enumerate() {
            for (x, cell) in row.iter_mut().enumerate() {
                let d = x.abs_diff(cx).max(y.abs_diff(cy));
                if d <= 4 {
                    *cell = Some(d != 2 && d != 4)
                }
            }
        }
    }
    if v != 0 {
        for (y, row) in cells[n - 9..n - 4].iter_mut().enumerate() {
            for (x, cell) in row[n - 9..n - 4].iter_mut().enumerate() {
                *cell = Some(y.abs_diff(2).max(x.abs_diff(2)) != 1)
            }
        }
    }
    // BCH format word for level L and mask 0, least significant bit first.
    let bit = |i: usize| Some(0x77c4 & (1 << i) != 0);
    for (i, row) in cells.iter_mut().take(6).enumerate() {
        row[8] = bit(i)
    }
    cells[7][8] = bit(6);
    cells[8][8] = bit(7);
    cells[8][7] = bit(8);
    for i in 9..15 {
        cells[8][14 - i] = bit(i)
    }
    for i in 0..8 {
        cells[8][n - 1 - i] = bit(i)
    }
    for i in 8..15 {
        cells[n - 15 + i][8] = bit(i)
    }
    cells[n - 8][8] = Some(true);
    let mut pos = 0;
    let mut right = n - 1;
    let mut up = true;
    while right > 0 {
        if right == 6 {
            right -= 1
        }
        for i in 0..n {
            let y = if up { n - 1 - i } else { i };
            for x in [right, right - 1] {
                if cells[y][x].is_none() {
                    let b = words.get(pos / 8).copied().unwrap_or(0);
                    cells[y][x] = Some((b & (128 >> (pos % 8)) != 0) ^ ((x + y) % 2 == 0));
                    pos += 1;
                }
            }
        }
        up = !up;
        right = right.saturating_sub(2);
    }
    debug_assert_eq!(pos / 8, words.len());
    Some(
        cells
            .into_iter()
            .map(|row| row.into_iter().map(Option::unwrap).collect())
            .collect(),
    )
}
/// Two square modules per terminal cell, including a four-module white margin.
pub fn rows(link: &str) -> Option<Vec<String>> {
    let qr = matrix(link.as_bytes())?;
    let n = qr.len() + 8;
    let dark = |x: usize, y: usize| x >= 4 && y >= 4 && x < n - 4 && y < n - 4 && qr[y - 4][x - 4];
    Some(
        (0..n)
            .step_by(2)
            .map(|y| {
                (0..n)
                    .map(|x| match (dark(x, y), dark(x, y + 1)) {
                        (true, true) => '█',
                        (true, false) => '▀',
                        (false, true) => '▄',
                        _ => ' ',
                    })
                    .collect()
            })
            .collect(),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capacity_and_quiet_zone() {
        for (v, len) in [17, 32, 53, 78, 106, 134].into_iter().enumerate() {
            let image = rows(&"a".repeat(len)).unwrap();
            assert_eq!(image.len(), 15 + v * 2);
            assert_eq!(image[0].len(), 29 + 4 * v);
            assert!(
                image
                    .iter()
                    .all(|r| r.starts_with("    ") && r.ends_with("    "))
            );
            assert!(image[2].starts_with("    █▀▀▀▀▀█"));
        }
        assert!(rows(&"x".repeat(135)).is_none())
    }
}
