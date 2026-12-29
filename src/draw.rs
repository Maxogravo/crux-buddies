//! Cartoon rendering: flat colours, fat ink outlines, everything built from simple shapes.

use crate::map::{Gym, Hold, Kind, Route, DESERT, GYM, JUNGLE, PANEL_W, ROUTES, SNOW, WALL_H, WALL_L, WALL_R};
use crate::net::View;
use crate::profile::{Look, HAIRS};
use crate::sim::{joints, length, Mode, CHEER_COOLDOWN, LF};
use macroquad::prelude::*;

pub const fn hex(c: u32) -> Color {
    Color::new(
        ((c >> 16) & 255) as f32 / 255.0,
        ((c >> 8) & 255) as f32 / 255.0,
        (c & 255) as f32 / 255.0,
        1.0,
    )
}

pub const INK: Color = hex(0x2B2340);
pub const CREAM: Color = hex(0xFFF6E0);
pub const ROUTE_COLORS: [Color; ROUTES] = [
    hex(0xFFD23F), hex(0x54C75A), hex(0x3FA7FF), hex(0xFF8A3D), hex(0xFF4F6D), hex(0xA35BFF), hex(0xF4F4FA),
    hex(0x2FD6C6), hex(0xFF8FD0), hex(0xA8E04A), hex(0x3B5BD9), hex(0x57496B),
];
/// Shared by shirts, trousers and shoes.
pub const CLOTHES: [Color; 10] = [
    hex(0xFF5D5D), hex(0x4DA3FF), hex(0x58C96B), hex(0xFFC23D), hex(0xB56BFF),
    hex(0xFF8FC7), hex(0x2FC9C0), hex(0xFF9447), hex(0xF4F0E6), hex(0x6B6480),
];
pub const SKINS: [Color; 6] =
    [hex(0xFBDCC0), hex(0xF6C9A0), hex(0xE3A877), hex(0xC58A5C), hex(0xA96F48), hex(0x7A4B32)];
pub const HAIR: [Color; 10] = [
    hex(0x2A2030), hex(0x5B3A29), hex(0x9A5B34), hex(0xD9772F), hex(0xF0C75E),
    hex(0xD8D4DE), hex(0xFF7FBF), hex(0x5FB8FF), hex(0x67D67A), hex(0xA777FF),
];

/// Colour of a route's holds; outdoors, whatever stands out from the rock.
pub fn route_color(g: &Gym, route: usize) -> Color {
    match g.map {
        GYM => ROUTE_COLORS[route % ROUTES],
        SNOW => hex(0xFF5A3D),
        DESERT => hex(0x25C9C0),
        JUNGLE => hex(0xFF5FB0),
        _ => hex(0xFF5470),
    }
}

fn pick(table: &[Color], i: u8) -> Color {
    table[i as usize % table.len()]
}

/// Name-tag colour: the climber's shirt.
pub fn tag_color(look: &Look) -> Color {
    pick(&CLOTHES, look.shirt)
}

pub fn shade(c: Color, k: f32) -> Color {
    Color::new((c.r * k).min(1.0), (c.g * k).min(1.0), (c.b * k).min(1.0), c.a)
}

pub fn alpha(c: Color, a: f32) -> Color {
    Color::new(c.r, c.g, c.b, a)
}

/// Cheap repeatable noise in 0..1.
pub fn hash(n: usize) -> f32 {
    let x = (n as u32).wrapping_mul(2654435761) ^ 0x9E37;
    let x = (x ^ (x >> 15)).wrapping_mul(2246822519);
    ((x ^ (x >> 13)) & 0xFFFF) as f32 / 65535.0
}

#[derive(Clone)]
pub struct Art {
    pub font: Font,
}

impl Art {
    pub fn width(&self, s: &str, size: f32) -> f32 {
        measure_text(s, Some(&self.font), size.round().max(6.0) as u16, 1.0).width
    }

    /// Text centred vertically on `y`. `align`: 0 = left, 0.5 = centre, 1 = right.
    pub fn text(&self, s: &str, x: f32, y: f32, size: f32, align: f32, color: Color, outline: Option<Color>) {
        let size = size.round().max(6.0);
        let x = x - self.width(s, size) * align;
        let y = y + size * 0.35;
        let put = |dx: f32, dy: f32, color: Color| {
            let p = TextParams { font: Some(&self.font), font_size: size as u16, color, ..Default::default() };
            draw_text_ex(s, x + dx, y + dy, p);
        };
        if let Some(o) = outline {
            let r = (size * 0.075).max(1.5);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                put(a.cos() * r, a.sin() * r, o);
            }
            put(0.0, r * 1.7, o);
        }
        put(0.0, 0.0, color);
    }
}

pub fn round_rect(r: Rect, rad: f32, c: Color) {
    let rad = rad.min(r.w * 0.5).min(r.h * 0.5);
    draw_rectangle(r.x + rad, r.y, r.w - 2.0 * rad, r.h, c);
    draw_rectangle(r.x, r.y + rad, rad, r.h - 2.0 * rad, c);
    draw_rectangle(r.x + r.w - rad, r.y + rad, rad, r.h - 2.0 * rad, c);
    for (x, y) in [
        (r.x + rad, r.y + rad),
        (r.x + r.w - rad, r.y + rad),
        (r.x + rad, r.y + r.h - rad),
        (r.x + r.w - rad, r.y + r.h - rad),
    ] {
        draw_circle(x, y, rad, c);
    }
}

/// Outlined, rounded sticker-like panel.
pub fn panel(r: Rect, rad: f32, line: f32, fill: Color) {
    round_rect(Rect::new(r.x - line, r.y - line, r.w + 2.0 * line, r.h + 2.6 * line), rad + line, INK);
    round_rect(r, rad, fill);
}

/// Maps world metres (y up) to a rectangle of the screen (y down).
#[derive(Clone, Copy)]
pub struct Cam {
    pub rect: Rect,
    /// World point the view is centred on (x) and lifted by (y).
    pub x: f32,
    pub y: f32,
    pub k: f32,
}

pub const FLOOR_SHOWN: f32 = 1.3;

impl Cam {
    /// Follows `focus`, staying inside the map. `zoom` above 1 is closer.
    pub fn new(rect: Rect, focus: Vec2, zoom: f32, g: &Gym) -> Self {
        let k = (rect.h / 7.3).min(rect.w / 4.2) * zoom;
        let half = rect.w / k * 0.5;
        let x = if half * 2.0 >= g.width { g.width * 0.5 } else { focus.x.clamp(half, g.width - half) };
        let highest = (g.height + FLOOR_SHOWN - rect.h / k).max(0.0);
        Cam { rect, x, y: (focus.y + FLOOR_SHOWN - rect.h / k * 0.52).clamp(0.0, highest), k }
    }
    pub fn to(&self, p: Vec2) -> Vec2 {
        vec2(
            self.rect.x + self.rect.w * 0.5 + (p.x - self.x) * self.k,
            self.rect.y + self.rect.h - (p.y - self.y + FLOOR_SHOWN) * self.k,
        )
    }
    pub fn from(&self, s: Vec2) -> Vec2 {
        vec2(
            (s.x - self.rect.x - self.rect.w * 0.5) / self.k + self.x,
            (self.rect.y + self.rect.h - s.y) / self.k - FLOOR_SHOWN + self.y,
        )
    }
    pub fn sees(&self, x: f32, margin: f32) -> bool {
        (x - self.x).abs() < self.rect.w / self.k * 0.5 + margin
    }
    /// Filled rectangle from its left, bottom, width and height in metres.
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let p = self.to(vec2(x, y + h));
        draw_rectangle(p.x, p.y, w * self.k, h * self.k, c);
    }
    pub fn boxed(&self, x: f32, y: f32, w: f32, h: f32, rad: f32, c: Color) {
        let p = self.to(vec2(x, y + h));
        let r = Rect::new(p.x, p.y, w * self.k, h * self.k);
        let l = 0.03 * self.k;
        round_rect(Rect::new(r.x - l, r.y - l, r.w + 2.0 * l, r.h + 2.0 * l), rad * self.k + l, INK);
        round_rect(r, rad * self.k, c);
    }
    pub fn dot(&self, p: Vec2, r: f32, c: Color) {
        let s = self.to(p);
        draw_circle(s.x, s.y, r * self.k, c);
    }
    pub fn ball(&self, p: Vec2, r: f32, c: Color) {
        self.dot(p, r + 0.025, INK);
        self.dot(p, r, c);
    }
    /// Rounded tube through the points.
    pub fn tube(&self, pts: &[Vec2], w: f32, c: Color) {
        for q in pts.windows(2) {
            let (a, b) = (self.to(q[0]), self.to(q[1]));
            draw_line(a.x, a.y, b.x, b.y, w * self.k, c);
        }
        for p in pts {
            self.dot(*p, w * 0.5, c);
        }
    }
    pub fn inked(&self, pts: &[Vec2], w: f32, c: Color) {
        self.tube(pts, w + 0.05, INK);
        self.tube(pts, w, c);
    }
    /// Convex blob around `c`, scaled by `grow`.
    pub fn blob(&self, c: Vec2, pts: &[Vec2], grow: f32, color: Color) {
        let o = self.to(c);
        let at = |p: Vec2| {
            let d = p + p.normalize_or_zero() * grow;
            vec2(o.x + d.x * self.k, o.y - d.y * self.k)
        };
        for i in 0..pts.len() {
            draw_triangle(o, at(pts[i]), at(pts[(i + 1) % pts.len()]), color);
        }
    }
}

// ---------------------------------------------------------------- the gym

pub fn scene(art: &Art, cam: &Cam, g: &Gym, t: f32) {
    if g.map != GYM {
        return crate::scenery::draw(art, cam, g, t);
    }
    let r = cam.rect;
    draw_rectangle(r.x, r.y, r.w, r.h, hex(0x7ED0D6));
    // Back wall stripe and rafters.
    cam.rect(0.0, 0.0, g.width, 1.1, hex(0x5CB8C4));
    cam.rect(0.0, 5.45, g.width, 9.0, hex(0x4A9DB0));
    for i in 0..=(g.width / 2.0) as usize {
        let x = i as f32 * 2.0;
        if cam.sees(x, 2.5) {
            cam.tube(&[vec2(x, 5.5), vec2(x + 1.0, 6.3), vec2(x + 2.0, 5.5)], 0.07, hex(0x3C8396));
        }
    }
    cam.rect(0.0, 5.42, g.width, 0.1, INK);

    lobby(art, cam, t);
    corner(art, cam, t);
    for (i, route) in g.routes.iter().enumerate() {
        if cam.sees(route.center, PANEL_W * 0.5 + 0.2) {
            wall_panel(art, cam, route, i);
        }
    }
    cam.rect(WALL_L - 0.05, 0.0, 0.1, WALL_H, INK);
    cam.rect(WALL_R - 0.05, 0.0, 0.1, WALL_H, INK);

    // Crash mats.
    cam.rect(0.0, -9.0, g.width, 9.0, hex(0x3C6FD1));
    cam.rect(0.0, -0.12, g.width, 0.12, hex(0x6C9BF2));
    cam.rect(0.0, -0.02, g.width, 0.05, INK);
    cam.rect(0.0, -0.5, g.width, 0.05, INK);
    cam.rect(0.0, -9.0, g.width, 8.5, hex(0x7A5A49));
    for i in 0..=(g.width / 2.0) as usize {
        let x = i as f32 * 2.0;
        if cam.sees(x, 0.2) {
            cam.rect(x - 0.02, -0.48, 0.04, 0.46, INK);
        }
    }
    cam.rect(-9.0, -9.0, 9.0, 30.0, INK);
    cam.rect(g.width, -9.0, 9.0, 30.0, INK);
}

fn window(cam: &Cam, x: f32, t: f32) {
    cam.boxed(x, 2.7, 1.7, 1.9, 0.12, hex(0xBDEBFF));
    let drift = (t * 0.03 + x).sin() * 0.25;
    for (dx, dy, s) in [(0.55, 0.9, 0.16), (0.78, 1.0, 0.22), (1.02, 0.9, 0.17)] {
        cam.dot(vec2(x + dx + drift, 2.7 + dy), s, WHITE);
    }
    cam.rect(x + 0.82, 2.7, 0.06, 1.9, INK);
    cam.rect(x, 3.6, 1.7, 0.06, INK);
}

fn plant(cam: &Cam, x: f32, t: f32) {
    for i in 0..5 {
        let a = 0.5 + i as f32 * 0.53 + (t * 1.1 + i as f32).sin() * 0.03;
        let tip = vec2(x + a.cos() * 0.42, 0.5 + a.sin() * 0.62);
        cam.inked(&[vec2(x, 0.45), tip], 0.12, hex(if i % 2 == 0 { 0x3FAE5A } else { 0x5CCB70 }));
    }
    cam.boxed(x - 0.2, 0.02, 0.4, 0.42, 0.06, hex(0xE07A4B));
}

fn lobby(art: &Art, cam: &Cam, t: f32) {
    if !cam.sees(1.5, 1.8) {
        return;
    }
    window(cam, 0.65, t);
    plant(cam, 0.38, t);
    cam.boxed(1.0, 0.02, 1.7, 0.85, 0.06, hex(0xC98B57));
    cam.boxed(0.92, 0.82, 1.86, 0.12, 0.05, hex(0xF0C48A));
    let c = cam.to(vec2(1.85, 0.42));
    art.text("CHALK IN!", c.x, c.y, 0.2 * cam.k, 0.5, CREAM, Some(INK));
    // Tip jar of chalk balls.
    cam.boxed(2.3, 0.95, 0.26, 0.3, 0.05, hex(0xDFF6FF));
    cam.dot(vec2(2.38, 1.03), 0.05, WHITE);
    cam.dot(vec2(2.48, 1.04), 0.05, WHITE);
}

fn corner(art: &Art, cam: &Cam, t: f32) {
    if !cam.sees(WALL_R + 1.5, 1.8) {
        return;
    }
    window(cam, WALL_R + 0.65, t);
    plant(cam, WALL_R + 2.6, t);
    cam.inked(&[vec2(WALL_R + 0.6, 0.05), vec2(WALL_R + 0.6, 0.4)], 0.09, hex(0x8D6BD1));
    cam.inked(&[vec2(WALL_R + 1.9, 0.05), vec2(WALL_R + 1.9, 0.4)], 0.09, hex(0x8D6BD1));
    cam.boxed(WALL_R + 0.35, 0.42, 1.8, 0.14, 0.05, hex(0xF0C48A));
    cam.boxed(WALL_R + 0.9, 1.35, 1.2, 0.8, 0.08, CREAM);
    for (i, s) in ["NO DABS", "BRUSH HOLDS", "HAVE FUN"].iter().enumerate() {
        let p = cam.to(vec2(WALL_R + 1.5, 1.96 - i as f32 * 0.22));
        art.text(s, p.x, p.y, 0.14 * cam.k, 0.5, INK, None);
    }
}

fn wall_panel(art: &Art, cam: &Cam, r: &Route, i: usize) {
    let x = r.center - PANEL_W * 0.5;
    let steep = ((r.steep - 0.7) / 0.82).min(1.35);
    let ply = Color::new(0.97 - steep * 0.13, 0.86 - steep * 0.16, 0.66 - steep * 0.09, 1.0);
    cam.rect(x, 0.0, PANEL_W, WALL_H, ply);
    // Big painted facets give each angle its own look.
    let tri = |a: Vec2, b: Vec2, c: Vec2, k: f32| {
        draw_triangle(cam.to(vec2(x, 0.0) + a), cam.to(vec2(x, 0.0) + b), cam.to(vec2(x, 0.0) + c), shade(ply, k))
    };
    let peak = 0.8 + hash(i + 40) * 2.4;
    tri(vec2(0.0, 0.0), vec2(PANEL_W, 0.0), vec2(peak, 2.0 + steep), 1.0 - 0.05 - steep * 0.05);
    tri(vec2(0.0, WALL_H), vec2(PANEL_W, WALL_H), vec2(PANEL_W - peak, WALL_H - 1.6), 1.05);
    if steep > 0.5 {
        // Overhangs throw a shadow across the bottom.
        for s in 0..4 {
            cam.rect(x, 0.0, PANEL_W, 0.45 + s as f32 * 0.35, alpha(INK, 0.035 + steep * 0.02));
        }
    }
    for gx in 0..9 {
        for gy in 0..10 {
            let p = cam.to(vec2(x + 0.25 + gx as f32 * 0.44, 0.3 + gy as f32 * 0.46));
            draw_poly(p.x, p.y, 6, 0.018 * cam.k, 0.0, shade(ply, 0.72));
        }
    }
    cam.rect(x - 0.015, 0.0, 0.03, WALL_H, shade(ply, 0.55));
    cam.rect(x, 2.35, PANEL_W, 0.02, shade(ply, 0.7));
    cam.rect(x, WALL_H - 0.03, PANEL_W, 0.08, INK);

    let c = ROUTE_COLORS[i];
    cam.boxed(r.center - 1.25, WALL_H + 0.16, 2.5, 0.44, 0.12, c);
    let p = cam.to(vec2(r.center, WALL_H + 0.38));
    art.text(&format!("V{}  {}", r.grade, r.name), p.x, p.y, 0.25 * cam.k, 0.5, WHITE, Some(INK));
    let p = cam.to(vec2(r.center, 0.17));
    art.text(r.wall, p.x, p.y, 0.15 * cam.k, 0.5, alpha(INK, 0.45), None);
}

fn hold_shape(id: usize, kind: Kind) -> Vec<Vec2> {
    let (n, w, h, rough) = match kind {
        Kind::Jug => (9, 0.17, 0.115, 0.14),
        Kind::Edge => (7, 0.16, 0.065, 0.10),
        Kind::Pinch => (8, 0.075, 0.16, 0.12),
        Kind::Sloper => (12, 0.20, 0.15, 0.03),
        Kind::Crimp => (6, 0.10, 0.045, 0.15),
        Kind::Foot => (6, 0.06, 0.045, 0.15),
    };
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            let k = 1.0 - rough + hash(id * 31 + i) * rough * 2.0;
            vec2(a.cos() * w, a.sin() * h) * k
        })
        .collect()
}

fn draw_hold(art: &Art, cam: &Cam, g: &Gym, id: usize, h: &Hold, glow: f32) {
    let c = route_color(g, h.route as usize);
    let pts = hold_shape(id, h.kind);
    if glow > 0.0 {
        cam.blob(h.pos, &pts, 0.07 + glow * 0.05, alpha(WHITE, 0.9));
    }
    cam.blob(h.pos - vec2(0.015, 0.05), &pts, 0.03, alpha(INK, 0.25));
    cam.blob(h.pos, &pts, 0.028, INK);
    cam.blob(h.pos, &pts, 0.0, shade(c, 0.8));
    let top: Vec<Vec2> = pts.iter().map(|p| *p * vec2(0.82, 0.68)).collect();
    cam.blob(h.pos + vec2(0.0, 0.018), &top, 0.0, c);
    match h.kind {
        // A dark lip shows the pocket you can sink your fingers into.
        Kind::Jug => cam.tube(&[h.pos + vec2(-0.075, 0.035), h.pos + vec2(0.075, 0.035)], 0.045, shade(c, 0.5)),
        Kind::Sloper => cam.tube(&[h.pos + vec2(-0.09, 0.075), h.pos + vec2(-0.02, 0.1)], 0.03, alpha(WHITE, 0.8)),
        Kind::Edge | Kind::Crimp => {
            let w = if h.kind == Kind::Edge { 0.09 } else { 0.05 };
            cam.tube(&[h.pos + vec2(-w, 0.022), h.pos + vec2(w, 0.022)], 0.018, alpha(WHITE, 0.75))
        }
        Kind::Pinch => cam.tube(&[h.pos + vec2(-0.02, 0.07), h.pos + vec2(-0.02, -0.05)], 0.02, alpha(WHITE, 0.7)),
        Kind::Foot => {}
    }
    if h.kind != Kind::Foot {
        cam.dot(h.pos - vec2(0.0, 0.02), 0.013, INK);
    }
    // One START tag is shared by the pair of start holds.
    let first = g.routes[h.route as usize].first;
    if id == first || h.top {
        let (word, w) = if h.top { ("TOP", 0.32) } else { ("START", 0.42) };
        let tag = if h.top {
            h.pos + vec2(0.0, 0.22)
        } else {
            let other = g.holds[first + 1].pos;
            vec2((h.pos.x + other.x) * 0.5, h.pos.y.min(other.y) - 0.31)
        };
        cam.boxed(tag.x - w * 0.5, tag.y, w, 0.15, 0.03, CREAM);
        let p = cam.to(tag + vec2(0.0, 0.075));
        art.text(word, p.x, p.y, 0.125 * cam.k, 0.5, INK, None);
    }
}

/// `lit`: the hold a local player is about to grab. `starts`: route whose start holds pulse.
pub fn holds(art: &Art, cam: &Cam, g: &Gym, lit: Option<usize>, starts: Option<usize>, t: f32) {
    for (id, h) in g.holds.iter().enumerate() {
        if cam.sees(h.pos.x, 0.4) {
            let pulse = 0.5 + 0.5 * (t * 6.0).sin();
            let glow = if lit == Some(id) {
                1.0
            } else if h.start && starts == Some(h.route as usize) {
                0.2 + pulse * 0.8
            } else {
                0.0
            };
            draw_hold(art, cam, g, id, h, glow);
        }
    }
}

// ---------------------------------------------------------------- climbers

/// Middle joint of a two-bone limb, bent towards `prefer`.
fn bend(a: Vec2, b: Vec2, len: f32, prefer: Vec2) -> Vec2 {
    let d = b - a;
    let mid = (a + b) * 0.5;
    let out = (len * len * 0.25 - d.length_squared() * 0.25).max(0.0).sqrt();
    let n = d.perp().normalize_or_zero();
    mid + if n.dot(prefer) >= 0.0 { n } else { -n } * out
}

pub fn climber(cam: &Cam, v: &View, t: f32) {
    let (mut s, h) = (Vec2::from(v.s), Vec2::from(v.h));
    if !cam.sees(s.x, 1.5) {
        return;
    }
    let shirt = pick(&CLOTHES, v.look.shirt);
    let skin = pick(&SKINS, v.look.skin);
    let hair = pick(&HAIR, v.look.hair_color);
    let pants = shade(pick(&CLOTHES, v.look.pants), 0.6);
    let shoes = pick(&CLOTHES, v.look.shoes);
    let mut limb = v.limb.map(Vec2::from);
    let on_wall = matches!(v.mode, Mode::Climb | Mode::Aim | Mode::Leap | Mode::Topped);

    // Tired arms shake.
    if v.mode == Mode::Climb && v.grip < 0.35 {
        let a = (0.35 - v.grip) * 0.06;
        s += vec2((t * 47.0).sin(), (t * 39.0).cos()) * a;
        for (i, l) in limb.iter_mut().enumerate().take(2) {
            *l += vec2((t * 53.0 + i as f32).sin(), (t * 61.0).cos()) * a * 0.6;
        }
    } else if v.mode == Mode::Climb {
        s.y += (t * 2.2).sin() * 0.008;
    }
    let up = (s - h).normalize_or(vec2(0.0, 1.0));
    let right = vec2(up.y, -up.x);
    let j = joints(s, h);
    if !on_wall {
        let p = cam.to(vec2(h.x, -0.06));
        draw_ellipse(p.x, p.y, 0.3 * cam.k, 0.05 * cam.k, 0.0, alpha(INK, 0.35));
    }

    for i in 2..4 {
        let dir = if i == LF { -1.0 } else { 1.0 };
        let face = if v.facing_right { 1.0 } else { -1.0 };
        let prefer = if v.mode == Mode::Walk { vec2(face, 0.0) } else { vec2(dir, 0.5) };
        let knee = bend(j[i], limb[i], length(i), prefer);
        cam.inked(&[j[i], knee, limb[i]], 0.135, pants);
        let toe = if v.mode == Mode::Walk { vec2(face * 0.10, 0.0) } else { vec2(dir * 0.05, 0.05) };
        cam.inked(&[limb[i] - toe * 0.3, limb[i] + toe], 0.10, shoes);
    }

    // Torso, harness-free belt and chalk bag.
    cam.inked(&[h + up * 0.02, s - up * 0.02], 0.31, shirt);
    cam.tube(&[h - right * 0.12, h + right * 0.12], 0.10, pants);
    cam.tube(&[h + up * 0.2 - right * 0.12, h + up * 0.2 + right * 0.12], 0.05, alpha(WHITE, 0.75));
    cam.inked(&[h - right * 0.17 - up * 0.02, h - right * 0.17 - up * 0.07], 0.10, hex(0xFFF1C9));

    // Head: always turned to the camera, because faces are funnier.
    let head = s + up * 0.27;
    let look = match v.active {
        Some(l) => (limb[l as usize] - head).normalize_or_zero(),
        None if on_wall => vec2(0.0, 0.6),
        None => vec2(if v.facing_right { 0.8 } else { -0.8 }, 0.0),
    };
    hair_behind(cam, v.look.hair, head, up, right, hair);
    cam.inked(&[s, head], 0.10, skin);
    cam.ball(head, 0.195, skin);
    let front = head + look * 0.035;
    beard(cam, v.look.extra, front, up, right, hair);
    hairdo(cam, v.look.hair, head, up, right, hair, shirt);
    face(cam, v, front, up, right, look, t);
    extras(cam, v.look.extra, head, front, up, right, hair, shirt);

    for i in 0..2 {
        let dir = if i == 0 { -1.0 } else { 1.0 };
        let elbow = bend(j[i], limb[i], length(i), vec2(dir, -0.6));
        cam.inked(&[j[i], elbow, limb[i]], 0.095, skin);
        cam.inked(&[j[i], j[i] + (elbow - j[i]) * 0.45], 0.125, shirt);
        cam.ball(limb[i], 0.068, skin);
        cam.dot(limb[i] + vec2(-0.015, 0.02), 0.03, alpha(WHITE, 0.55)); // chalk
    }

    if v.mode == Mode::Dazed {
        for i in 0..3 {
            let a = t * 5.0 + i as f32 * 2.1;
            star(cam, head + vec2(a.cos() * 0.3, 0.26 + a.sin() * 0.07), 0.07, hex(0xFFE14D));
        }
    }
    if v.mode == Mode::Climb && v.grip < 0.35 {
        for i in 0..2 {
            let k = (t * 1.6 + i as f32 * 0.5).fract();
            let x = if i == 0 { -1.0 } else { 1.0 };
            cam.dot(head + vec2(x * (0.2 + k * 0.12), 0.12 - k * 0.2), 0.03, alpha(hex(0x7FD8FF), 1.0 - k));
        }
    }
}

/// Hair that falls behind the head.
fn hair_behind(cam: &Cam, style: u8, head: Vec2, up: Vec2, right: Vec2, hair: Color) {
    let at = |x: f32, y: f32| head + right * x + up * y;
    if style as usize % HAIRS.len() == 4 {
        for x in [-0.16, 0.16] {
            cam.inked(&[at(x * 0.8, 0.10), at(x * 1.25, -0.10), at(x * 1.2, -0.30)], 0.13, hair);
        }
    }
}

fn beard(cam: &Cam, extra: u8, c: Vec2, up: Vec2, right: Vec2, hair: Color) {
    if extra % 7 == 3 {
        let at = |x: f32, y: f32| c + right * x + up * y;
        let pts = [at(-0.15, -0.04), at(-0.11, -0.13), at(0.0, -0.18), at(0.11, -0.13), at(0.15, -0.04)];
        cam.inked(&pts, 0.08, hair);
        cam.tube(&[at(-0.09, -0.11), at(0.09, -0.11)], 0.11, hair);
    }
}

fn extras(cam: &Cam, extra: u8, head: Vec2, c: Vec2, up: Vec2, right: Vec2, hair: Color, shirt: Color) {
    let at = |x: f32, y: f32| c + right * x + up * y;
    match extra % 7 {
        1 => {
            for x in [-0.075, 0.075] {
                let p = cam.to(at(x, 0.02));
                draw_circle_lines(p.x, p.y, 0.072 * cam.k, (0.022 * cam.k).max(1.5), INK);
            }
            cam.tube(&[at(-0.15, 0.03), at(-0.19, 0.04)], 0.02, INK);
            cam.tube(&[at(0.15, 0.03), at(0.19, 0.04)], 0.02, INK);
        }
        2 => {
            cam.tube(&[at(-0.18, 0.04), at(0.18, 0.04)], 0.03, INK);
            for x in [-0.075, 0.075] {
                cam.tube(&[at(x - 0.022, 0.015), at(x + 0.022, 0.015)], 0.105, INK);
                cam.tube(&[at(x - 0.03, 0.035), at(x - 0.01, 0.035)], 0.018, alpha(WHITE, 0.7));
            }
        }
        4 => {
            cam.inked(&[at(-0.085, -0.075), at(0.0, -0.05), at(0.085, -0.075)], 0.03, hair);
        }
        5 => {
            for (x, y) in [(-0.13, -0.05), (-0.10, -0.075), (-0.145, -0.085), (0.13, -0.05), (0.10, -0.075), (0.145, -0.085)] {
                cam.dot(at(x, y), 0.011, hex(0xB8623A));
            }
        }
        6 => {
            let at = |x: f32, y: f32| head + right * x + up * y;
            cam.inked(&[at(-0.165, 0.10), at(0.165, 0.10)], 0.045, shade(shirt, 0.8));
        }
        _ => {}
    }
}

fn hairdo(cam: &Cam, style: u8, head: Vec2, up: Vec2, right: Vec2, hair: Color, shirt: Color) {
    let at = |x: f32, y: f32| head + right * x + up * y;
    match style as usize % HAIRS.len() {
        0 => {
            // Beanie with a bobble.
            cam.inked(&[at(-0.12, 0.13), at(0.12, 0.13)], 0.12, shade(shirt, 0.75));
            cam.tube(&[at(-0.15, 0.08), at(0.15, 0.08)], 0.05, CREAM);
            cam.ball(at(0.0, 0.23), 0.05, CREAM);
        }
        1 => {
            for i in 0..5 {
                let a = 0.5 + i as f32 * 0.54;
                cam.ball(at(a.cos() * 0.18, a.sin() * 0.17 + 0.03), 0.075, hair);
            }
        }
        2 => {
            cam.inked(&[at(0.12, 0.17), at(0.27, 0.12), at(0.30, -0.06)], 0.08, hair);
            cam.inked(&[at(-0.13, 0.12), at(0.0, 0.17), at(0.13, 0.12)], 0.09, hair);
        }
        4 => cam.inked(&[at(-0.15, 0.07), at(-0.08, 0.16), at(0.08, 0.16), at(0.15, 0.07)], 0.09, hair),
        5 => {
            for i in 0..5 {
                let a = 0.9 + i as f32 * 0.34;
                cam.inked(&[at(a.cos() * 0.15, a.sin() * 0.16), at(a.cos() * 0.24, a.sin() * 0.31)], 0.07, hair);
            }
        }
        6 => {
            cam.ball(at(0.0, 0.25), 0.085, hair);
            cam.inked(&[at(-0.14, 0.09), at(-0.07, 0.16), at(0.07, 0.16), at(0.14, 0.09)], 0.08, hair);
        }
        7 => {
            cam.inked(&[at(-0.13, 0.12), at(-0.06, 0.18), at(0.06, 0.18), at(0.13, 0.12)], 0.12, shirt);
            cam.inked(&[at(-0.19, 0.075), at(0.19, 0.075)], 0.03, shade(shirt, 0.7));
            for x in [-0.07, 0.0, 0.07] {
                cam.tube(&[at(x, 0.16), at(x, 0.20)], 0.022, INK);
            }
        }
        8 => cam.dot(at(-0.07, 0.12), 0.03, alpha(WHITE, 0.45)),
        _ => {
            for i in 0..5 {
                let x = -0.14 + i as f32 * 0.07;
                cam.inked(&[at(x, 0.13), at(x * 1.25, 0.26 - x.abs() * 0.4)], 0.05, hair);
            }
        }
    }
}

fn face(cam: &Cam, v: &View, c: Vec2, up: Vec2, right: Vec2, look: Vec2, t: f32) {
    let at = |x: f32, y: f32| c + right * x + up * y;
    let blink = (t * 0.9 + v.id as f32 * 1.7).fract() < 0.04;
    for x in [-0.07, 0.07] {
        if v.mode == Mode::Dazed {
            cam.tube(&[at(x - 0.03, 0.05), at(x + 0.03, -0.01)], 0.022, INK);
            cam.tube(&[at(x - 0.03, -0.01), at(x + 0.03, 0.05)], 0.022, INK);
        } else if blink {
            cam.tube(&[at(x - 0.035, 0.02), at(x + 0.035, 0.02)], 0.02, INK);
        } else {
            let wide = if v.mode == Mode::Fall { 0.066 } else { 0.054 };
            cam.dot(at(x, 0.02), wide + 0.012, INK);
            cam.dot(at(x, 0.02), wide, WHITE);
            cam.dot(at(x, 0.02) + look * 0.024, 0.026, INK);
        }
    }
    let smile = |w: f32, d: f32| {
        let pts: Vec<Vec2> = (0..5)
            .map(|i| {
                let k = i as f32 / 2.0 - 1.0;
                at(k * w, -0.085 - (1.0 - k * k) * d)
            })
            .collect();
        cam.tube(&pts, 0.022, INK);
    };
    let cheering = v.cheer_cd > CHEER_COOLDOWN - 1.2;
    match v.mode {
        Mode::Fall => cam.dot(at(0.0, -0.10), 0.05, INK),
        Mode::Topped => {
            cam.dot(at(0.0, -0.09), 0.055, INK);
            cam.dot(at(0.0, -0.112), 0.032, hex(0xFF6B7F));
        }
        _ if cheering => cam.dot(at(0.0, -0.09), 0.05, INK),
        Mode::Dazed => smile(0.05, -0.02),
        Mode::Climb if v.grip < 0.35 => {
            // Gritted teeth.
            cam.tube(&[at(-0.05, -0.095), at(0.05, -0.095)], 0.06, INK);
            cam.tube(&[at(-0.05, -0.095), at(0.05, -0.095)], 0.034, WHITE);
            cam.tube(&[at(0.0, -0.08), at(0.0, -0.11)], 0.01, INK);
        }
        Mode::Leap => cam.dot(at(0.0, -0.10), 0.04, INK),
        Mode::Climb if v.grip < 0.65 => smile(0.045, 0.0),
        _ => smile(0.06, 0.035),
    }
}

fn star(cam: &Cam, p: Vec2, r: f32, c: Color) {
    for (grow, col) in [(1.5, INK), (1.0, c)] {
        let pts: Vec<Vec2> = (0..10)
            .map(|i| {
                let a = i as f32 * std::f32::consts::PI / 5.0 + std::f32::consts::FRAC_PI_2;
                vec2(a.cos(), a.sin()) * r * grow * if i % 2 == 0 { 1.0 } else { 0.5 }
            })
            .collect();
        cam.blob(p, &pts, 0.0, col);
    }
}

// ---------------------------------------------------------------- effects

struct Bit {
    pos: Vec2,
    vel: Vec2,
    age: f32,
    life: f32,
    size: f32,
    color: Color,
    confetti: bool,
}

struct Shout {
    pos: Vec2,
    text: String,
    age: f32,
}

#[derive(Default)]
pub struct Fx {
    bits: Vec<Bit>,
    shouts: Vec<Shout>,
}

impl Fx {
    pub fn chalk(&mut self, pos: Vec2, n: usize) {
        for _ in 0..n {
            let a = rand::gen_range(0.0, std::f32::consts::TAU);
            self.bits.push(Bit {
                pos,
                vel: vec2(a.cos(), a.sin()) * rand::gen_range(0.2, 0.9),
                age: 0.0,
                life: rand::gen_range(0.3, 0.6),
                size: rand::gen_range(0.03, 0.07),
                color: WHITE,
                confetti: false,
            });
        }
    }

    pub fn confetti(&mut self, pos: Vec2) {
        for i in 0..70 {
            self.bits.push(Bit {
                pos,
                vel: vec2(rand::gen_range(-2.4, 2.4), rand::gen_range(0.5, 4.5)),
                age: 0.0,
                life: rand::gen_range(1.4, 2.6),
                size: rand::gen_range(0.05, 0.09),
                color: ROUTE_COLORS[i % ROUTES],
                confetti: true,
            });
        }
    }

    pub fn shout(&mut self, pos: Vec2, text: impl Into<String>) {
        self.shouts.push(Shout { pos, text: text.into(), age: 0.0 });
    }

    pub fn update(&mut self, dt: f32) {
        for b in &mut self.bits {
            b.age += dt;
            if b.confetti {
                b.vel.y -= 5.0 * dt;
                b.vel *= 1.0 - (1.6 * dt).min(1.0);
            } else {
                b.vel *= 1.0 - (4.0 * dt).min(1.0);
            }
            b.pos += b.vel * dt;
            b.pos.y = b.pos.y.max(0.03);
        }
        self.bits.retain(|b| b.age < b.life);
        for s in &mut self.shouts {
            s.age += dt;
            s.pos.y += 0.35 * dt;
        }
        self.shouts.retain(|s| s.age < 1.5);
    }

    pub fn draw(&self, art: &Art, cam: &Cam) {
        for b in &self.bits {
            if !cam.sees(b.pos.x, 0.2) {
                continue;
            }
            let k = b.age / b.life;
            if b.confetti {
                let p = cam.to(b.pos);
                let (w, h) = (b.size * cam.k, b.size * cam.k * (0.3 + 0.7 * (b.age * 11.0 + b.size * 90.0).sin().abs()));
                draw_rectangle(p.x - w * 0.5 - 1.0, p.y - h * 0.5 - 1.0, w + 2.0, h + 2.0, INK);
                draw_rectangle(p.x - w * 0.5, p.y - h * 0.5, w, h, b.color);
            } else {
                cam.dot(b.pos, b.size * (1.0 + k), alpha(b.color, 0.8 * (1.0 - k)));
            }
        }
        for s in &self.shouts {
            if cam.sees(s.pos.x, 0.8) {
                let p = cam.to(s.pos);
                let pop = (s.age * 8.0).min(1.0);
                art.text(&s.text, p.x, p.y, 0.26 * cam.k * pop, 0.5, WHITE, Some(INK));
            }
        }
    }
}
