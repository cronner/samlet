//! Programikonet, tegnet i kode (ingen billedfiler eller dekodere).
//! En mørk blød firkant med fire farvede felter: YouTube, Twitch, WhatsApp og Gmail/Kalender.

/// RGBA-pixels for et `size`×`size` ikon. Hårde kanter; `smooth` tegner det større og
/// gennemsnittet ned, så kanterne bliver bløde.
pub fn rgba(size: usize) -> (Vec<u8>, u32, u32) {
    let k = 64.0 / size as f32; // arbejd i 64-enheders designkoordinater
    let mut px = vec![0u8; size * size * 4];
    let top = [0x1fu32, 0x2au32, 0x46u32];
    let bottom = [0x0bu32, 0x11u32, 0x20u32];
    // de fire felter: (x0, y0, x1, y1, farve øverst, farve nederst)
    let tiles: [(f32, f32, f32, f32, [u32; 3], [u32; 3]); 4] = [
        (12.0, 12.0, 30.0, 30.0, [0xff, 0x6a, 0x5e], [0xe8, 0x17, 0x3a]),
        (34.0, 12.0, 52.0, 30.0, [0xb3, 0x85, 0xff], [0x7b, 0x2f, 0xf7]),
        (12.0, 34.0, 30.0, 52.0, [0x4a, 0xe8, 0x9a], [0x16, 0xa3, 0x4a]),
        (34.0, 34.0, 52.0, 52.0, [0x6c, 0xa8, 0xff], [0x25, 0x63, 0xeb]),
    ];
    for y in 0..size {
        for x in 0..size {
            let p = ((x as f32 + 0.5) * k, (y as f32 + 0.5) * k);
            let r = 15.0f32;
            let dx = (4.0 + r - p.0).max(p.0 - (60.0 - r)).max(0.0);
            let dy = (4.0 + r - p.1).max(p.1 - (60.0 - r)).max(0.0);
            let in_body = p.0 >= 4.0 && p.0 <= 60.0 && p.1 >= 4.0 && p.1 <= 60.0 && (dx * dx + dy * dy).sqrt() <= r;
            if !in_body {
                continue;
            }
            let t = ((p.1 - 4.0) / 56.0).clamp(0.0, 1.0);
            let mut c = [0u32; 3];
            for i in 0..3 {
                c[i] = (top[i] as f32 + (bottom[i] as f32 - top[i] as f32) * t).round() as u32;
            }
            for &(x0, y0, x1, y1, ca, cb) in &tiles {
                let (cx, cy, tr) = (x0 + 6.0, y0 + 6.0, 6.0f32);
                let _ = tr;
                if p.0 >= x0 && p.0 <= x1 && p.1 >= y0 && p.1 <= y1 {
                    let rr = 5.0f32;
                    let ddx = (x0 + rr - p.0).max(p.0 - (x1 - rr)).max(0.0);
                    let ddy = (y0 + rr - p.1).max(p.1 - (y1 - rr)).max(0.0);
                    if (ddx * ddx + ddy * ddy).sqrt() <= rr {
                        let tt = ((p.1 - y0) / (y1 - y0)).clamp(0.0, 1.0);
                        for i in 0..3 {
                            c[i] = (ca[i] as f32 + (cb[i] as f32 - ca[i] as f32) * tt).round() as u32;
                        }
                        let _ = (cx, cy);
                    }
                }
            }
            let i = (y * size + x) * 4;
            px[i] = c[0] as u8;
            px[i + 1] = c[1] as u8;
            px[i + 2] = c[2] as u8;
            px[i + 3] = 255;
        }
    }
    (px, size as u32, size as u32)
}

/// Ikonet tegnet 4× større og gennemsnittet ned, så kanterne bliver bløde.
pub fn smooth(size: usize) -> Vec<u8> {
    let k = 4;
    let (big, _, _) = rgba(size * k);
    downsample(&big, size, k)
}

/// Ikonet med et rødt mærke i øverste højre hjørne og antallet af ulæste i hvidt.
/// `count` = 0 giver det almindelige ikon; over 99 står der "99+".
pub fn badged(size: usize, count: usize) -> Vec<u8> {
    if count == 0 {
        return smooth(size);
    }
    let k = 4;
    let big = size * k;
    let (mut px, _, _) = rgba(big);
    let s = big as f32 / 64.0; // pixels pr. designenhed
    let (cx, cy, cr) = (44.5f32, 17.5f32, 16.5f32);
    let label: Vec<char> = if count > 99 { "99+".chars().collect() } else { count.to_string().chars().collect() };
    let n = label.len();
    let cell = match n {
        1 => 4.2,
        2 => 3.0,
        _ => 2.3,
    };
    let w = (3 * n + (n - 1)) as f32 * cell;
    let h = 5.0 * cell;
    let (x0, y0) = (cx - w / 2.0, cy - h / 2.0);
    for y in 0..big {
        for x in 0..big {
            let p = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
            if ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt() > cr {
                continue;
            }
            let mut col = [0xf0u8, 0x2d, 0x3a, 255];
            if p.0 >= x0 && p.0 < x0 + w && p.1 >= y0 && p.1 < y0 + h {
                let ci = (((p.0 - x0) / (cell * 4.0)) as usize).min(n - 1);
                let col_i = ((((p.0 - x0) - ci as f32 * cell * 4.0) / cell) as usize).min(2);
                let row_i = (((p.1 - y0) / cell) as usize).min(4);
                if digit(label[ci])[row_i] & (1 << (2 - col_i)) != 0 {
                    col = [255, 255, 255, 255];
                }
            }
            let i = (y * big + x) * 4;
            px[i..i + 4].copy_from_slice(&col);
        }
    }
    downsample(&px, size, k)
}

/// 3×5-punktskrift til tallene og "+" på mærket (bit 2 = venstre kolonne).
fn digit(c: char) -> [u8; 5] {
    match c {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        '+' => [0b000, 0b010, 0b111, 0b010, 0b000],
        _ => [0; 5],
    }
}

/// Gennemsnit af `k`×`k` pixels ned til `size`×`size` (farve vægtet med alpha).
fn downsample(big: &[u8], size: usize, k: usize) -> Vec<u8> {
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0u32; 4];
            for dy in 0..k {
                for dx in 0..k {
                    let i = ((y * k + dy) * size * k + x * k + dx) * 4;
                    let a = big[i + 3] as u32;
                    for c in 0..3 {
                        acc[c] += big[i + c] as u32 * a;
                    }
                    acc[3] += a;
                }
            }
            let o = (y * size + x) * 4;
            if acc[3] > 0 {
                for c in 0..3 {
                    out[o + c] = (acc[c] / acc[3]) as u8;
                }
                out[o + 3] = (acc[3] / (k * k) as u32) as u8;
            }
        }
    }
    out
}

// ------------------------------------------------------------------ lille PNG-koder

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// Uncompressed ("stored" deflate) RGBA PNG.
pub fn png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w * 4 + 1) as usize * h as usize);
    for row in rgba.chunks_exact(w as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, c) in chunks.iter().enumerate() {
        z.push((i + 1 == chunks.len()) as u8);
        let n = c.len() as u16;
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(!n).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut ihdr = vec![];
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc() {
        assert_eq!(super::crc32(b"IEND"), 0xae42_6082);
    }

    #[test]
    fn icon_has_pixels() {
        let (rgba, w, h) = super::rgba(16);
        assert_eq!((w, h), (16, 16));
        assert!(rgba.chunks(4).any(|p| p[3] == 255));
        assert!(rgba.chunks(4).any(|p| p[3] == 0));
    }
}
