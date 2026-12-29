//! The outdoor maps. Each paints a sky, a distance that drifts as the camera climbs, and one big
//! face behind the route.

use crate::draw::*;
use crate::map::{Gym, DESERT, JUNGLE, SNOW, WILD_X};
use macroquad::prelude::*;

/// Half the width of the face at its foot.
const HALF: f32 = 4.3;

pub fn draw(art: &Art, cam: &Cam, g: &Gym, t: f32) {
    match g.map {
        SNOW => snow(cam, g.rock, t),
        DESERT => desert(cam, g.rock, t),
        JUNGLE => jungle(cam, g.rock, t),
        _ => tower(cam, g.rock, t),
    }
    // Landing pad and grade sign.
    cam.boxed(WILD_X - 2.6, -0.24, 5.2, 0.24, 0.08, hex(0x3C6FD1));
    cam.rect(WILD_X - 2.5, -0.07, 5.0, 0.05, hex(0x6C9BF2));
    let x = WILD_X - 3.25;
    cam.inked(&[vec2(x, 0.0), vec2(x, 0.9)], 0.09, hex(0x9A6238));
    cam.boxed(x - 0.42, 0.75, 0.84, 0.5, 0.08, CREAM);
    let p = cam.to(vec2(x, 1.0));
    art.text(&format!("V{}", g.routes[0].grade), p.x, p.y, 0.36 * cam.k, 0.5, INK, None);
}

fn blend(a: Color, b: Color, k: f32) -> Color {
    Color::new(a.r + (b.r - a.r) * k, a.g + (b.g - a.g) * k, a.b + (b.b - a.b) * k, 1.0)
}

fn sky(cam: &Cam, top: Color, bottom: Color) {
    let r = cam.rect;
    const N: usize = 14;
    for i in 0..N {
        let y = r.y + r.h * i as f32 / N as f32;
        draw_rectangle(r.x, y, r.w, r.h / N as f32 + 1.0, blend(top, bottom, i as f32 / (N - 1) as f32));
    }
}

/// Where something far away appears: `f` is 0 for things beside the wall, 1 for the moon.
fn far(cam: &Cam, x: f32, y: f32, f: f32) -> Vec2 {
    vec2(x + (cam.x - WILD_X) * f, y + cam.y * f)
}

fn tri(cam: &Cam, a: Vec2, b: Vec2, c: Vec2, color: Color) {
    draw_triangle(cam.to(a), cam.to(b), cam.to(c), color);
}

/// Outlined triangle standing on its base.
fn spike(cam: &Cam, foot: Vec2, half: f32, high: f32, c: Color) {
    let l = 0.04;
    let ink = |x: f32, y: f32| foot + vec2(x, y);
    tri(cam, ink(-half - l * 2.0, -l), ink(half + l * 2.0, -l), ink(0.0, high + l * 2.5), INK);
    tri(cam, foot - vec2(half, 0.0), foot + vec2(half, 0.0), foot + vec2(0.0, high), c);
}

fn peak(cam: &Cam, foot: Vec2, half: f32, high: f32, c: Color, cap: Color) {
    let top = foot + vec2(0.0, high);
    tri(cam, foot - vec2(half, 0.0), foot + vec2(half, 0.0), top, c);
    tri(cam, foot, foot + vec2(half, 0.0), top, shade(c, 0.93));
    let k = 0.3;
    let (l, r) = (top + vec2(-half * k, -high * k), top + vec2(half * k, -high * k));
    tri(cam, l, r, top, cap);
    for i in 0..3 {
        let a = l + (r - l) * (i as f32 / 3.0);
        let b = l + (r - l) * ((i + 1) as f32 / 3.0);
        tri(cam, a, b, (a + b) * 0.5 - vec2(0.0, high * 0.09), cap);
    }
}

/// Ground from the horizon line down, right across the view.
fn ground(cam: &Cam, top: Color, body: Color) {
    let half = cam.rect.w / cam.k * 0.5 + 0.1;
    let x = cam.x - half;
    cam.rect(x, -9.0, half * 2.0, 9.0, body);
    cam.rect(x, -0.3, half * 2.0, 0.3, top);
    cam.rect(x, -0.02, half * 2.0, 0.05, INK);
}

/// Left and right edges of a rock face at height step `i` of `steps`.
fn edges(seed: usize, i: usize, steps: usize) -> (f32, f32) {
    let taper = i as f32 / steps as f32;
    let rough = |n: usize| hash(seed + i * 7 + n) * 0.55;
    (WILD_X - HALF + taper + rough(0), WILD_X + HALF - taper - rough(1))
}

/// A big faceted face. `color` gives the tint of each height step.
fn rock(cam: &Cam, high: f32, seed: usize, color: impl Fn(usize) -> Color) {
    let steps = (high / 0.76).round() as usize;
    let dy = high / steps as f32;
    for i in 0..steps {
        let ((a, b), (c, d)) = (edges(seed, i, steps), edges(seed, i + 1, steps));
        let (y, z) = (i as f32 * dy, (i + 1) as f32 * dy);
        let l = 0.06;
        tri(cam, vec2(a - l, y), vec2(b + l, y), vec2(c - l, z), INK);
        tri(cam, vec2(b + l, y), vec2(c - l, z), vec2(d + l, z), INK);
    }
    for i in 0..steps {
        let ((a, b), (c, d)) = (edges(seed, i, steps), edges(seed, i + 1, steps));
        let (y, z) = (i as f32 * dy, (i + 1) as f32 * dy + 0.01);
        let base = color(i);
        // Break each step into uneven facets.
        let n = 5;
        let along = |a: f32, b: f32, j: usize, s: usize| {
            let wob = if j == 0 || j == n { 0.0 } else { (hash(seed + s * 41 + j) - 0.5) * 0.12 };
            a + (b - a) * (j as f32 / n as f32 + wob)
        };
        for j in 0..n {
            let (p, q) = (vec2(along(a, b, j, i), y), vec2(along(a, b, j + 1, i), y));
            let (r, s) = (vec2(along(c, d, j, i + 1), z), vec2(along(c, d, j + 1, i + 1), z));
            let tone = |m: usize| 0.95 + hash(seed + i * 97 + j * 13 + m) * 0.09;
            tri(cam, p, q, r, shade(base, tone(0)));
            tri(cam, q, r, s, shade(base, tone(1)));
        }
    }
    // A few cracks.
    for i in 0..(high * 0.85) as usize {
        let p = vec2(WILD_X + (hash(seed + i + 300) - 0.5) * 6.0, 0.8 + hash(seed + i + 400) * (high - 2.0));
        let q = p + vec2(hash(i + seed) * 0.5 - 0.25, 0.35);
        cam.tube(&[p, q, q + vec2(0.15, 0.3)], 0.025, shade(color(4), 0.72));
    }
}

fn pine(cam: &Cam, x: f32, size: f32) {
    if !cam.sees(x, 1.5) {
        return;
    }
    cam.inked(&[vec2(x, 0.0), vec2(x, 0.5 * size)], 0.16 * size, hex(0x7A4E34));
    for i in 0..3 {
        let k = i as f32;
        let foot = vec2(x, (0.4 + k * 0.55) * size);
        let (half, high) = ((0.78 - k * 0.17) * size, 0.95 * size);
        spike(cam, foot, half, high, hex([0x2F7D6B, 0x378C74, 0x419A7E][i]));
        tri(cam, foot + vec2(-half * 0.42, high * 0.58), foot + vec2(half * 0.42, high * 0.58), foot + vec2(0.0, high), WHITE);
    }
}

fn snow(cam: &Cam, high: f32, t: f32) {
    sky(cam, hex(0x6FB4E8), hex(0xE3F4FF));
    for (x, w, h) in [(1.0, 5.0, 6.2), (8.0, 6.0, 7.6), (15.5, 5.5, 6.6), (22.0, 6.0, 8.0)] {
        peak(cam, far(cam, x, 0.0, 0.85), w, h, hex(0xA9C6E6), WHITE);
    }
    for (x, w, h) in [(-1.0, 4.5, 4.0), (5.0, 4.0, 3.4), (18.5, 4.5, 4.2), (25.0, 4.0, 3.5)] {
        peak(cam, far(cam, x, 0.0, 0.55), w, h, hex(0x7FA3CE), hex(0xF4FAFF));
    }
    for (x, s) in [(1.2, 1.5), (3.0, 1.1), (4.8, 1.7), (6.4, 1.0), (17.6, 1.2), (19.3, 1.8), (21.2, 1.2), (22.8, 1.5)] {
        pine(cam, x, s);
    }
    rock(cam, high, 11, |i| if i % 5 == 3 { hex(0x9FB4CC) } else { hex(0x8C9FBC) });
    // Ice, snowy ledges and the summit.
    for i in 0..((high - 1.8) / 1.25) as usize {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let p = vec2(WILD_X + side * (2.5 + hash(i + 60) * 0.7), 1.2 + i as f32 * 1.25);
        cam.inked(&[p - vec2(0.4, 0.0), p, p + vec2(0.45, 0.04)], 0.13, WHITE);
        for j in 0..3 {
            let q = p + vec2(j as f32 * 0.27 - 0.28, -0.05);
            tri(cam, q - vec2(0.06, 0.0), q + vec2(0.06, 0.0), q - vec2(0.0, 0.22 + hash(i * 3 + j) * 0.22), hex(0xD5F1FF));
        }
    }
    let y = high;
    let ridge: Vec<Vec2> = (0..=8).map(|i| vec2(WILD_X - 3.2 + i as f32 * 0.8, y + (i as f32 * 0.39).sin() * 0.55)).collect();
    cam.inked(&ridge, 0.62, WHITE);
    cam.rect(WILD_X - 2.6, y - 0.1, 5.2, 0.45, WHITE); // no sky under the arch
    cam.inked(&[vec2(WILD_X, y + 0.7), vec2(WILD_X, y + 1.7)], 0.06, hex(0x9A6238));
    let wave = (t * 4.0).sin() * 0.06;
    tri(cam, vec2(WILD_X + 0.05, y + 1.7), vec2(WILD_X + 0.05, y + 1.25), vec2(WILD_X + 0.75, y + 1.48 + wave), hex(0xFF5D5D));
    ground(cam, WHITE, hex(0xC9E2F5));
    // Snowfall, in front of the rock but not in the climber's way.
    let r = cam.rect;
    for i in 0..70 {
        let speed = 0.05 + hash(i + 900) * 0.07;
        let fall = (hash(i) + t * speed + cam.y * 0.08).fract();
        let x = (hash(i + 500) + (t * 0.5 + i as f32).sin() * 0.012 + 1.0).fract();
        draw_circle(r.x + x * r.w, r.y + fall * r.h, (0.018 + hash(i + 70) * 0.025) * cam.k, alpha(WHITE, 0.8));
    }
}

fn cactus(cam: &Cam, x: f32, s: f32) {
    if !cam.sees(x, 1.0) {
        return;
    }
    let c = hex(0x4FA35F);
    cam.inked(&[vec2(x, 0.55 * s), vec2(x - 0.38 * s, 0.6 * s), vec2(x - 0.38 * s, 1.0 * s)], 0.19 * s, c);
    cam.inked(&[vec2(x, 0.8 * s), vec2(x + 0.38 * s, 0.85 * s), vec2(x + 0.38 * s, 1.3 * s)], 0.19 * s, c);
    cam.inked(&[vec2(x, 0.0), vec2(x, 1.7 * s)], 0.3 * s, c);
    cam.tube(&[vec2(x - 0.05 * s, 0.2), vec2(x - 0.05 * s, 1.6 * s)], 0.03, shade(c, 1.25));
}

fn desert(cam: &Cam, high: f32, t: f32) {
    sky(cam, hex(0x5CB7D9), hex(0xFFDFA0));
    let sun = far(cam, 6.2, 4.6, 0.95);
    cam.dot(sun, 1.05 + (t * 1.5).sin() * 0.03, alpha(WHITE, 0.35));
    cam.dot(sun, 0.8, hex(0xFFF2B8));
    for (f, y, c) in [(0.8, 3.0, 0xE9A36B_u32), (0.5, 1.9, 0xD98452)] {
        for (i, x) in [-1.0f32, 4.0, 9.5, 16.0, 21.0, 26.0].iter().enumerate() {
            let n = i + (f * 10.0) as usize;
            let (w, h) = (1.0 + hash(n) * 1.3, y + hash(n + 9) * 1.4);
            let p = far(cam, x + f * 2.0, 0.0, f);
            cam.rect(p.x - w, p.y, w * 2.0, h, hex(c));
            cam.rect(p.x - w, p.y + h - 0.25, w * 2.0, 0.25, shade(hex(c), 1.08));
            cam.rect(p.x - w, p.y + h * 0.55, w * 2.0, 0.12, shade(hex(c), 0.92));
            for side in [-1.0, 1.0] {
                let foot = p + vec2(side * w, 0.0);
                tri(cam, foot, foot + vec2(side * 0.9, 0.0), foot + vec2(0.0, h * 0.6), hex(c));
            }
        }
    }
    for (x, s) in [(1.5, 1.2), (4.2, 0.8), (6.3, 1.05), (18.0, 1.3), (20.4, 0.85), (22.6, 1.1)] {
        cactus(cam, x, s);
    }
    let bands = [0xC8613A_u32, 0xD9764A, 0xE08A58, 0xCB6A42, 0xB85734];
    rock(cam, high, 23, |i| hex(bands[i * 3 % 5]));
    // Flat cap rock.
    cam.boxed(WILD_X - 3.6, high - 0.05, 7.2, 0.5, 0.12, hex(0xE9A067));
    cam.boxed(WILD_X - 3.0, high + 0.45, 5.4, 0.35, 0.1, hex(0xD9764A));
    ground(cam, hex(0xF0C27B), hex(0xDDA45E));
    for i in 0..12 {
        let x = i as f32 * 2.1 + hash(i) * 1.2;
        cam.tube(&[vec2(x, -0.6 - hash(i + 5) * 0.4), vec2(x + 0.6, -0.62 - hash(i + 5) * 0.4)], 0.04, hex(0xC98F4C));
    }
    // A tumbleweed bounces by.
    let x = (t * 1.3) % 34.0 - 5.0;
    let p = vec2(x, 0.28 + (t * 4.0).sin().abs() * 0.3);
    for i in 0..5 {
        let a = i as f32 * 0.63 - t * 4.0;
        let d = vec2(a.cos(), a.sin()) * 0.25;
        cam.tube(&[p - d, p + d.perp() * 0.5, p + d], 0.035, hex(0x9A6B3B));
    }
}

fn tower(cam: &Cam, high: f32, t: f32) {
    sky(cam, hex(0x2C2A5E), hex(0xF08A7D));
    let r = cam.rect;
    for i in 0..45 {
        let twinkle = 0.45 + 0.4 * (t * 2.0 + i as f32).sin();
        let p = vec2(r.x + hash(i + 7) * r.w, r.y + hash(i + 77) * r.h * 0.45);
        draw_circle(p.x, p.y, 0.018 * cam.k, alpha(WHITE, twinkle));
    }
    let moon = far(cam, 17.4, 4.7, 0.95);
    cam.dot(moon, 0.62, hex(0xFFF3C9));
    cam.dot(moon + vec2(0.2, 0.14), 0.12, hex(0xEBDCA6));
    cam.dot(moon + vec2(-0.2, -0.16), 0.17, hex(0xEBDCA6));
    // The city, spread out below.
    for (f, high, c) in [(0.85, 3.0, 0x7A4F86_u32), (0.6, 1.4, 0x4A3A6E)] {
        for i in 0..22 {
            let n = i + (f * 100.0) as usize;
            let p = far(cam, i as f32 * 1.6 - 5.0, -6.0, f);
            let (w, h) = (1.1 + hash(n) * 0.5, 6.0 + high * (0.35 + hash(n + 50) * 0.75));
            if !cam.sees(p.x + 0.7, 1.2) {
                continue;
            }
            cam.rect(p.x, p.y, w, h, hex(c));
            for wy in 0..9 {
                for wx in 0..3 {
                    if hash(n * 31 + wy * 3 + wx) > 0.55 {
                        let (x, y) = (p.x + 0.17 + wx as f32 * 0.33, p.y + h - 0.4 - wy as f32 * 0.42);
                        cam.rect(x, y, 0.15, 0.2, hex(0xFFD98A));
                    }
                }
            }
        }
    }
    // The tower: glass between concrete ribs.
    let (left, wide) = (WILD_X - HALF, HALF * 2.0);
    cam.rect(left - 0.06, 0.0, wide + 0.12, high + 0.1, INK);
    cam.rect(left, 0.0, wide, high, hex(0xB9B4CC));
    let (cols, rows) = (5, (high / 1.325).round() as usize);
    let (cw, ch) = (wide / cols as f32, high / rows as f32);
    for i in 0..cols {
        for j in 0..rows {
            let (x, y) = (left + i as f32 * cw + 0.13, j as f32 * ch + 0.24);
            let (w, h) = (cw - 0.26, ch - 0.34);
            let lit = hash(i * 17 + j * 5 + 3) > 0.8;
            let glass = if lit { hex(0xE3C48C) } else { blend(hex(0x5F7FB0), hex(0x7C9CCB), hash(i + j * 9)) };
            cam.rect(x - 0.035, y - 0.035, w + 0.07, h + 0.07, hex(0x57527A));
            cam.rect(x, y, w, h, glass);
            let shine = shade(glass, 1.1);
            tri(cam, vec2(x + w * 0.15, y), vec2(x + w * 0.5, y), vec2(x + w * 0.85, y + h), shine);
            tri(cam, vec2(x + w * 0.15, y), vec2(x + w * 0.5, y + h), vec2(x + w * 0.85, y + h), shine);
        }
    }
    for j in 0..=rows {
        cam.rect(left, j as f32 * ch - 0.02, wide, 0.03, hex(0x7B7596));
    }
    cam.boxed(left - 0.2, high, wide + 0.4, 0.42, 0.06, hex(0xD9D4E6));
    cam.inked(&[vec2(WILD_X + 2.4, high + 0.45), vec2(WILD_X + 2.4, high + 1.6)], 0.07, hex(0x8D88A8));
    let on = (t * 0.8).fract() < 0.5;
    cam.ball(vec2(WILD_X + 2.4, high + 1.7), 0.09, hex(if on { 0xFF4F4F } else { 0x8A3344 }));
    // Climbers set off from a roof terrace.
    ground(cam, hex(0xA9A3BF), hex(0x6D6788));
    for x in [2.0, 5.2, 18.2, 21.0] {
        cam.boxed(x, 0.03, 1.2, 0.75, 0.06, hex(0xCFCBDD));
        for i in 0..3 {
            cam.rect(x + 0.15, 0.18 + i as f32 * 0.19, 0.9, 0.06, hex(0x77718F));
        }
    }
    cam.inked(&[vec2(6.95, 0.0), vec2(6.95, 1.9)], 0.07, hex(0x4B4568));
    cam.dot(vec2(6.95, 2.0), 0.42, alpha(hex(0xFFE9A0), 0.25));
    cam.ball(vec2(6.95, 2.0), 0.16, hex(0xFFE9A0));
}

fn frond(cam: &Cam, root: Vec2, lean: f32, size: f32, c: Color) {
    let pts: Vec<Vec2> = (0..5)
        .map(|i| {
            let k = i as f32 / 4.0;
            root + vec2(lean * k, k * 1.5 - k * k * 0.9) * size
        })
        .collect();
    cam.inked(&pts, 0.15 * size, c);
}

fn jungle(cam: &Cam, high: f32, t: f32) {
    sky(cam, hex(0x8FD9C4), hex(0xE6F7C1));
    for (f, y, c) in [(0.85, 4.2, 0x8CCFA0_u32), (0.6, 3.0, 0x5FB285), (0.35, 1.8, 0x3F9670)] {
        let n = (f * 100.0) as usize;
        let base = far(cam, 0.0, 0.0, f);
        cam.rect(base.x - 14.0, base.y - 6.0, 52.0, 6.0 + y, hex(c));
        for i in 0..30 {
            let x = base.x - 12.0 + i as f32 * 1.6;
            cam.dot(vec2(x, base.y + y + hash(n + i) * 0.7), 0.95 + hash(n + i + 40) * 0.5, hex(c));
        }
    }
    // Trees at the sides.
    for (x, h) in [(2.2, 6.5), (5.4, 5.2), (22.6, 6.8)] {
        if cam.sees(x, 2.5) {
            cam.inked(&[vec2(x, 0.0), vec2(x + 0.15, h * 0.5), vec2(x, h)], 0.36, hex(0x8A5E3C));
            for i in 0..7 {
                let a = i as f32 / 6.0 * std::f32::consts::PI;
                let sway = (t + i as f32).sin() * 0.05;
                let tip = vec2(x + a.cos() * 1.7, h + a.sin() * 0.8 - 0.25 + sway);
                cam.inked(&[vec2(x, h), vec2((x + tip.x) * 0.5, h + a.sin() * 0.7 + 0.25), tip], 0.22, hex(0x3FAE5A));
            }
        }
    }
    // The ledge the river pours over, then the face itself.
    cam.boxed(WILD_X + 2.0, 0.0, 8.0, high - 0.5, 0.3, hex(0x5E7466));
    rock(cam, high, 37, |i| if i % 4 == 1 { hex(0x7E8F74) } else { hex(0x8A9A86) });
    let (x, w, top) = (WILD_X + 4.35, 2.7, high - 0.25);
    cam.rect(x - 0.05, 0.0, w + 0.1, top, INK);
    cam.rect(x, 0.0, w, top, hex(0x6CC9E8));
    for i in 0..(high * 3.2) as usize {
        let len = 0.7 + hash(i + 20) * 1.3;
        let y = top - (hash(i) * top + t * (4.5 + hash(i + 80) * 2.0)) % top;
        let sx = x + 0.1 + hash(i + 120) * (w - 0.2);
        cam.rect(sx, y.min(top - len), 0.05 + hash(i + 9) * 0.07, len, alpha(WHITE, 0.6));
    }
    cam.inked(&[vec2(x - 0.1, top), vec2(x + w * 0.5, top + 0.12), vec2(x + w + 0.1, top)], 0.3, hex(0xBDEFFF));
    // Moss and vines, kept to the sides of the route.
    for i in 0..((high - 0.8) / 0.7) as usize {
        let side = if i % 2 == 0 { -1.0 } else { 1.0 };
        let p = vec2(WILD_X + side * (2.5 + hash(i + 31) * 0.8), 0.6 + i as f32 * 0.7);
        for j in 0..3 {
            cam.dot(p + vec2(j as f32 * 0.2 - 0.2, hash(i + j) * 0.1), 0.17, hex(0x5FAE4E));
        }
    }
    for (i, dx) in [-3.0f32, -2.4, 2.3, 2.9].iter().enumerate() {
        let long = 2.6 + hash(i + 3) * 3.5;
        let pts: Vec<Vec2> = (0..8)
            .map(|k| {
                let k = k as f32 / 7.0;
                vec2(WILD_X + dx + (t * 0.9 + i as f32 + k * 2.0).sin() * 0.12 * k, high - k * long)
            })
            .collect();
        cam.inked(&pts, 0.06, hex(0x3C8C45));
        for p in pts.iter().skip(1) {
            cam.dot(*p + vec2(0.08, 0.0), 0.08, hex(0x5CCB70));
        }
    }
    for i in 0..9 {
        let p = vec2(WILD_X - 3.4 + i as f32 * 0.85, high + 0.05);
        cam.ball(p, 0.42 + hash(i + 14) * 0.15, hex(0x4DB35B));
    }
    ground(cam, hex(0x6CBF55), hex(0x8A6242));
    // Plunge pool and spray.
    cam.boxed(x - 0.35, -0.3, w + 0.8, 0.3, 0.12, hex(0x6CC9E8));
    for i in 0..11 {
        let puff = (t * 2.5 + i as f32 * 1.7).sin() * 0.06;
        cam.dot(vec2(x - 0.1 + i as f32 * 0.29, 0.08 + puff), 0.24, alpha(WHITE, 0.85));
    }
    for i in 0..6 {
        let rise = (t * 0.25 + hash(i)).fract();
        cam.dot(vec2(x + hash(i + 6) * w, 0.2 + rise * 1.8), 0.3 + rise * 0.4, alpha(WHITE, 0.25 * (1.0 - rise)));
    }
    for (i, x) in [0.9f32, 3.6, 6.6, 20.6, 22.0].iter().enumerate() {
        for lean in [-0.75, -0.3, 0.3, 0.75] {
            let sway = (t * 1.2 + i as f32).sin() * 0.04;
            frond(cam, vec2(*x, 0.0), lean + sway, 0.95, hex(if lean.abs() < 0.5 { 0x5CCB70 } else { 0x3FAE5A }));
        }
    }
}
