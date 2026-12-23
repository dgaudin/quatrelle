// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What the sample's chats share, made here in code: two pictures of the studio's short film (a fox
//! and its lantern on a roof at dusk, and the poster's square version), a hummed tune, and a list of
//! shots. Nobody's work but Quatrelle's own.

use super::super::png_of;

type Rgb = [f32; 3];

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let of = |x: f32, y: f32| x + (y - x) * t;
    let ([a0, a1, a2], [b0, b1, b2]) = (a, b);
    [of(a0, b0), of(a1, b1), of(a2, b2)]
}

/// A number between 0 and 1 that `n` always gives.
fn chance(n: i32) -> f32 {
    let mut x = (n as u32).wrapping_mul(0x9E37_79B9) ^ 0x5DEE_CE66;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    (x % 10_000) as f32 / 10_000.0
}

fn in_ellipse(p: (f32, f32), c: (f32, f32), r: (f32, f32), turned: f32) -> bool {
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    let (s, k) = turned.sin_cos();
    let (x, y) = (dx * k + dy * s, dy * k - dx * s);
    (x / r.0).powi(2) + (y / r.1).powi(2) <= 1.0
}

fn in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let side = |a: (f32, f32), b: (f32, f32)| (p.0 - b.0) * (a.1 - b.1) - (a.0 - b.0) * (p.1 - b.1);
    let (x, y, z) = (side(a, b), side(b, c), side(c, a));
    (x >= 0.0 && y >= 0.0 && z >= 0.0) || (x <= 0.0 && y <= 0.0 && z <= 0.0)
}

/// How far `p` is from `c`, in units of `r`.
fn far(p: (f32, f32), c: (f32, f32), r: f32) -> f32 {
    ((p.0 - c.0).powi(2) + (p.1 - c.1).powi(2)).sqrt() / r
}

const FUR: Rgb = [208.0, 104.0, 52.0];
const DARK_FUR: Rgb = [92.0, 44.0, 40.0];
const CREAM: Rgb = [246.0, 226.0, 200.0];
const INK: Rgb = [36.0, 24.0, 34.0];
const FLAME: Rgb = [255.0, 214.0, 120.0];

/// The fox, sitting and looking at the lantern on its left: its colour at `p`, in its own frame (its
/// paws at (0, 0), one unit high); none outside it.
fn fox(p: (f32, f32)) -> Option<Rgb> {
    // Its ears, their dark insides, its head and its muzzle.
    let ear = |x: f32| in_triangle(p, (x - 0.075, -0.80), (x + 0.075, -0.80), (x - 0.01, -1.02));
    let inner = |x: f32| in_triangle(p, (x - 0.035, -0.81), (x + 0.035, -0.81), (x - 0.008, -0.93));
    let muzzle = in_triangle(p, (-0.12, -0.78), (-0.07, -0.60), (-0.37, -0.625));
    let head = in_ellipse(p, (-0.03, -0.70), (0.165, 0.145), 0.0);
    if in_ellipse(p, (-0.355, -0.632), (0.022, 0.018), 0.0) || in_ellipse(p, (-0.115, -0.725), (0.018, 0.024), 0.2) {
        return Some(INK);
    }
    if inner(-0.105) || inner(0.075) {
        return Some(DARK_FUR);
    }
    if muzzle || head {
        let cheek = p.1 > -0.665 + 0.25 * (p.0 + 0.1).max(0.0);
        return Some(if cheek { CREAM } else { FUR });
    }
    if ear(-0.105) || ear(0.075) {
        return Some(FUR);
    }
    // Its chest, its legs, its back.
    if in_ellipse(p, (-0.10, -0.42), (0.085, 0.20), 0.12) {
        return Some(CREAM);
    }
    let leg = (p.0 + 0.115).abs() < 0.045 && (-0.34..=0.0).contains(&p.1);
    if leg {
        return Some(if p.1 > -0.11 { DARK_FUR } else { FUR });
    }
    if in_ellipse(p, (0.03, -0.36), (0.19, 0.34), -0.18) || in_ellipse(p, (0.09, -0.15), (0.20, 0.155), 0.0) {
        return Some(FUR);
    }
    // Its tail around it, with a light tip.
    if in_ellipse(p, (0.36, -0.13), (0.24, 0.105), -0.42) {
        return Some(if p.0 > 0.47 { CREAM } else { FUR });
    }
    None
}

/// The lantern: its colour at `p`, in its own frame (the middle of its glass at (0, 0), one unit
/// high); none outside it.
fn lantern(p: (f32, f32)) -> Option<Rgb> {
    let (x, y) = (p.0.abs(), p.1);
    let glass = x < 0.20 && y.abs() < 0.26;
    let bars = glass && (x > 0.165 || x < 0.012);
    let caps = (x < 0.25 && (0.26..0.33).contains(&y)) || in_triangle(p, (-0.27, -0.25), (0.27, -0.25), (0.0, -0.46));
    let ring = (0.045..0.075).contains(&far(p, (0.0, -0.50), 1.0));
    if bars || caps || ring {
        return Some(INK);
    }
    glass.then(|| mix(FLAME, [255.0, 250.0, 226.0], 1.0 - far(p, (0.0, 0.06), 0.26)))
}

/// A row of buildings against the sky: whether `p` is in one, and whether that is a lit window.
fn town(p: (f32, f32), wide: f32, low: f32, tall: f32, salt: i32, lit: f32) -> Option<bool> {
    let n = (p.0 / wide).floor() as i32;
    let top = low - tall * (0.25 + 0.75 * chance(n * 31 + salt));
    if p.1 < top {
        return None;
    }
    let (row, column) = (((p.1 - top) / 0.034).floor(), (p.0 / wide).fract() * 5.0);
    let window = (0.35..0.75).contains(&((p.1 - top) / 0.034).fract()) && (0.30..0.72).contains(&column.fract()) && (0.5..4.5).contains(&column);
    Some(window && row >= 1.0 && chance(n * 977 + row as i32 * 57 + column as i32 * 13 + salt) < lit)
}

/// `colour` in the light of a lantern at `at`, that reaches `reach`.
fn lit_by(colour: Rgb, p: (f32, f32), at: (f32, f32), reach: f32) -> Rgb {
    let near = (-far(p, at, reach).powi(2)).exp();
    let [r, g, b] = colour;
    [r + 190.0 * near, g + 118.0 * near, b + 34.0 * near]
}

/// The film's roof at dusk, `wide` for one unit high: the colour at `p`.
fn roof_at_dusk(p: (f32, f32)) -> Rgb {
    const LANTERN: (f32, f32) = (0.80, 0.60);
    let (x, y) = p;
    let sky = if y < 0.42 {
        mix([24.0, 30.0, 72.0], [96.0, 66.0, 128.0], y / 0.42)
    } else {
        mix([96.0, 66.0, 128.0], [248.0, 158.0, 98.0], (y - 0.42) / 0.30)
    };
    let mut c = sky;
    // Stars where the sky is dark, and the moon in its halo.
    let cell = ((x * 26.0).floor(), (y * 26.0).floor());
    let star = (cell.0 as i32) * 131 + (cell.1 as i32) * 17;
    let at = ((cell.0 + 0.2 + 0.6 * chance(star + 5)) / 26.0, (cell.1 + 0.2 + 0.6 * chance(star + 9)) / 26.0);
    if chance(star) < 0.16 && y < 0.40 {
        c = mix(c, [255.0, 250.0, 232.0], (1.0 - far(p, at, 0.0042)).max(0.0) * (1.0 - y / 0.42));
    }
    let moon = far(p, (0.30, 0.22), 0.075);
    c = mix(c, [252.0, 236.0, 206.0], (0.34 * (-(moon - 1.0).max(0.0) * 1.1).exp()).min(1.0));
    if moon < 1.0 {
        c = mix([252.0, 240.0, 214.0], [232.0, 208.0, 184.0], if far(p, (0.27, 0.20), 0.022) < 1.0 { 0.8 } else { moon * 0.4 });
    }
    // The town, in two rows, the nearer darker.
    if let Some(window) = town(p, 0.105, 0.74, 0.20, 3, 0.20) {
        c = if window { [250.0, 196.0, 120.0] } else { mix([112.0, 74.0, 122.0], [168.0, 100.0, 112.0], (y - 0.5) / 0.25) };
    }
    if let Some(window) = town((x + 0.06, y), 0.150, 0.86, 0.26, 11, 0.26) {
        c = if window { [255.0, 206.0, 122.0] } else { mix([58.0, 44.0, 84.0], [82.0, 54.0, 88.0], (y - 0.55) / 0.3) };
    }
    // The roof: rows of tiles going down to the left, a chimney with an arm for the lantern.
    let ridge = 0.80 - 0.030 * (x - 0.4);
    if y > ridge {
        let down = y - ridge;
        let row = (down / 0.047).floor();
        let along = x / 0.082 + 0.5 * (row % 2.0);
        let scallop = down - row * 0.047 > 0.034 + 0.012 * ((along.fract() - 0.5) * std::f32::consts::PI).cos();
        let base = mix([74.0, 46.0, 76.0], [44.0, 30.0, 58.0], down / 0.22);
        let shade = 0.88 + 0.24 * chance(along.floor() as i32 * 7 + row as i32 * 101);
        c = base.map(|v| v * if scallop || along.fract() < 0.03 { 0.55 } else { shade });
        c = lit_by(c, p, (LANTERN.0 + 0.02, ridge), 0.24);
    }
    let brick = (0.545..0.665).contains(&x) && (0.50..=ridge + 0.02).contains(&y);
    let cap = (0.530..0.680).contains(&x) && (0.475..0.50).contains(&y);
    if brick || cap {
        let row = (y / 0.026).floor();
        let joint = (y / 0.026).fract() < 0.14 || (x / 0.05 + 0.5 * (row % 2.0)).fract() < 0.07;
        c = if cap || joint { [48.0, 32.0, 50.0] } else { [98.0, 58.0, 70.0] };
        c = lit_by(c, p, LANTERN, 0.15);
    }
    let arm = (0.66..0.803).contains(&x) && (0.532..0.542).contains(&y);
    if arm {
        c = INK;
    }
    // The fox, then the lantern and its light over it all.
    if let Some(of) = fox(((x - 1.16) / 0.40, (y - ridge - 0.012) / 0.40)) {
        let turned = ((1.30 - x) / 0.34).clamp(0.0, 1.0);
        c = of.map(|v| v * (0.52 + 0.55 * turned));
    }
    let glow = far(p, LANTERN, 0.20);
    let halo = 0.62 * (-glow * glow * 1.6).exp() + 0.20 * (-glow * 0.9).exp();
    c = mix(c, [255.0, 200.0, 112.0], halo);
    if let Some(of) = lantern(((x - LANTERN.0) / 0.135, (y - LANTERN.1) / 0.135)) {
        c = of;
    }
    c
}

/// The poster's square version: the fox and its lantern before a great moon.
fn square_poster(p: (f32, f32)) -> Rgb {
    let (x, y) = p;
    let paper = 0.96 + 0.05 * chance((x * 400.0) as i32 * 7 + (y * 400.0) as i32 * 4001);
    let mut c = mix([16.0, 62.0, 78.0], [24.0, 104.0, 108.0], y);
    let moon = far(p, (0.53, 0.45), 0.335);
    if moon < 1.0 {
        c = mix([252.0, 222.0, 168.0], [244.0, 190.0, 122.0], y * 1.1);
    } else if moon < 1.09 && ((moon - 1.0) / 0.09).fract() > 0.45 {
        c = [236.0, 190.0, 130.0];
    }
    let hill = 0.80 + 0.035 * (x * 3.4 + 0.6).sin();
    if y > hill {
        c = mix([20.0, 40.0, 58.0], [12.0, 26.0, 40.0], (y - hill) / 0.2);
    }
    if let Some(of) = fox(((x - 0.60) / 0.47, (y - hill - 0.012) / 0.47)) {
        c = of;
    }
    const LANTERN: (f32, f32) = (0.275, 0.735);
    let glow = far(p, LANTERN, 0.15);
    c = mix(c, [255.0, 214.0, 130.0], 0.5 * (-glow * glow * 1.4).exp());
    if let Some(of) = lantern(((x - LANTERN.0) / 0.165, (y - LANTERN.1) / 0.165)) {
        c = of;
    }
    // A frame, and a band kept for the title.
    let edge = x.min(y).min(1.0 - x).min(1.0 - y);
    if (0.028..0.034).contains(&edge) {
        c = [240.0, 214.0, 172.0];
    }
    c.map(|v| v * paper)
}

/// `of` painted `w` by `h`, one unit being its height: each pixel the middle of nine points.
fn painted(w: u32, h: u32, of: fn((f32, f32)) -> Rgb) -> Vec<u8> {
    let unit = h.max(1) as f32;
    png_of(w, h, |px, py| {
        let mut sum = [0.0f32; 3];
        for k in 0..9u32 {
            let (dx, dy) = ((k % 3) as f32 / 3.0 + 1.0 / 6.0, (k / 3) as f32 / 3.0 + 1.0 / 6.0);
            let c = of(((px as f32 + dx) / unit, (py as f32 + dy) / unit));
            sum.iter_mut().zip(c).for_each(|(s, v)| *s += v.clamp(0.0, 255.0));
        }
        sum.map(|v| (v / 9.0).round() as u8)
    })
}

/// The size of [`rooftop_png`], for the message that shares it.
pub(super) const ROOFTOP: (u32, u32) = (800, 450);

/// The rooftop at dusk, as a PNG.
pub(super) fn rooftop_png() -> Vec<u8> {
    painted(ROOFTOP.0, ROOFTOP.1, roof_at_dusk)
}

/// The square poster, as a PNG of 480 pixels.
pub(super) fn poster_png() -> Vec<u8> {
    painted(480, 480, square_poster)
}

/// How many samples a second the tune has.
const RATE: u32 = 16_000;
/// The tune: each note's pitch (hertz; 0: a breath) and how long it lasts (seconds).
const TUNE: [(f32, f32); 15] = [
    (329.6, 0.45),
    (392.0, 0.45),
    (440.0, 0.90),
    (392.0, 0.45),
    (329.6, 0.45),
    (293.7, 0.90),
    (0.0, 0.25),
    (293.7, 0.45),
    (329.6, 0.45),
    (392.0, 0.90),
    (329.6, 0.45),
    (293.7, 0.45),
    (261.6, 1.30),
    (0.0, 0.20),
    (261.6, 0.60),
];

/// A tune for the film's ending, hummed: a WAV of a few seconds (16-bit, one channel).
pub(super) fn tune_wav() -> Vec<u8> {
    let mut sound: Vec<i16> = Vec::new();
    let mut phase = 0.0f32;
    for (pitch, lasts) in TUNE {
        let n = (lasts * RATE as f32) as u32;
        for i in 0..n {
            let (t, left) = (i as f32 / RATE as f32, (n - i) as f32 / RATE as f32);
            // A voice wavers once a note is held, and neither begins nor ends at once.
            let waver = 1.0 + 0.006 * (t * 5.2 * std::f32::consts::TAU).sin() * (t * 3.0).min(1.0);
            phase = (phase + pitch * waver / RATE as f32).fract();
            let turn = phase * std::f32::consts::TAU;
            let voice = turn.sin() + 0.34 * (2.0 * turn).sin() + 0.12 * (3.0 * turn).sin();
            let loud = if pitch > 0.0 { (t / 0.06).min(1.0) * (left / 0.09).min(1.0) } else { 0.0 };
            sound.push((voice * loud * 7_600.0) as i16);
        }
    }
    let bytes: Vec<u8> = sound.iter().flat_map(|s| s.to_le_bytes()).collect();
    let len = u32::try_from(bytes.len()).unwrap_or(0);
    let mut wav = Vec::with_capacity(bytes.len() + 44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(len + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&len.to_le_bytes());
    wav.extend_from_slice(&bytes);
    wav
}

/// The list of shots Sam shares, for a spreadsheet to open.
pub(super) const SHOTS: &str = "Shot,Scene,What,Seconds\r\n\
1,4,Wide: rooftop at dusk,6\r\n\
2,4,Close: fox ears twitch,3\r\n\
3,5,Insert: lantern flickers,2\r\n\
4,5,Cafe window in the rain,7\r\n\
5,6,The fox crosses the street,5\r\n\
6,7,The lantern goes out,4\r\n\
7,7,The fox looks back,8\r\n";
