//! The route setter: makes up a new outdoor route for a grade. Every candidate is climbed by the
//! bot through the real rules, so a route that can't be sent never reaches a player, and the
//! grade is judged by how much grip that climb costs.

use crate::bot::{plan, Bot};
use crate::map::{wild, Gym, Kind, LENGTHS, MAX_GRADE};
use crate::sim::{Controls, Mode, World, DT};
use macroquad::prelude::{vec2, Vec2};

/// Sendable candidates to choose between.
const CHOICES: usize = 4;
/// Sketches to try before taking the best so far.
const PATIENCE: usize = 12;

type Holds = Vec<(f32, f32, Kind)>;

struct Rng(u32);

impl Rng {
    /// 0..1
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
}

/// Holds for one attempt at a route. `t` is the difficulty, 0 to 1.
fn sketch(rng: &mut Rng, t: f32, top: f32) -> Holds {
    let mix = |a: f32, b: f32| a + (b - a) * t;
    // Harder routes use meaner rocks, with some variety at every grade.
    let kind = |rng: &mut Rng| match (t * 3.7 + rng.range(-0.9, 0.9)).round() as i32 {
        i32::MIN..=0 => Kind::Jug,
        1 => Kind::Edge,
        2 => Kind::Pinch,
        3 => Kind::Sloper,
        _ => Kind::Crimp,
    };
    let start = if t < 0.3 { Kind::Jug } else { Kind::Edge };
    let mut line = rng.range(-0.8, 0.8);
    let mut out: Holds = vec![
        (line - 0.21, 1.42, start),
        (line + 0.21, 1.42, start),
        (line - rng.range(0.2, 0.4), rng.range(0.42, 0.55), Kind::Foot),
        (line + rng.range(0.2, 0.4), rng.range(0.55, 0.72), Kind::Foot),
    ];
    let mut y = 1.42;
    let mut side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
    let free = |out: &Holds, p: Vec2| out.iter().all(|h| vec2(h.0, h.1).distance(p) > 0.27);
    loop {
        y += mix(0.36, 0.50) * rng.range(0.85, 1.15);
        if y > top - 0.3 {
            break;
        }
        // The line wanders up the wall, more so when it's hard.
        line = (line + rng.range(-1.0, 1.0) * mix(0.18, 0.42)).clamp(-1.5, 1.5);
        let p = vec2(line + side * mix(0.26, 0.34) * rng.range(0.7, 1.2), y);
        if free(&out, p) {
            out.push((p.x, p.y, kind(rng)));
        }
        if rng.unit() < mix(0.75, 0.55) {
            let p = vec2(line - side * rng.range(0.1, 0.4), y - rng.range(0.05, 0.3));
            if free(&out, p) {
                out.push((p.x, p.y, Kind::Foot));
            }
        }
        if rng.unit() < 0.88 {
            side = -side;
        }
    }
    out.push((line, top, Kind::Jug));
    out
}

/// Climbs route 0 with the bot. Returns the grip it cost, or None if the bot couldn't send it
/// or only scraped up.
fn test_climb(g: &Gym, pause: f32) -> Option<f32> {
    let mut bot = Bot::new(g, plan(g, 0, pause + 0.5, 1.0)?, pause);
    let mut w = World::new(g);
    w.join(Default::default(), Controls::default());
    w.players[0].s.x = g.start_x(&g.routes[0]);
    for _ in 0..60 {
        w.step();
    }
    w.players[0].input.act = 1;
    w.step();
    let (mut spent, mut before, mut rising) = (0.0, 1.0, false);
    for _ in 0..(600.0 / DT) as usize {
        let p = &mut w.players[0];
        let limbs = p.limb;
        // Tired? Stay put for as long as this stance is winning grip back, as a person would.
        let recovering = p.active.is_none() && p.input.limb.is_none() && p.grip < 0.5 && rising;
        if !recovering {
            bot.drive(&mut p.input, &limbs, DT);
        }
        w.step();
        let p = &w.players[0];
        match p.mode {
            Mode::Climb if p.grip > 0.1 && p.misses == 0 => {}
            Mode::Topped => return Some(spent),
            _ => return None,
        }
        spent += (before - p.grip).max(0.0);
        rising = p.grip > before;
        before = p.grip;
    }
    None
}

/// The grip a medium climb of each grade should cost the bot.
const COST: [f32; MAX_GRADE as usize + 1] = [0.26, 0.33, 0.43, 0.57, 0.73, 0.88, 1.05, 1.22, 1.39, 1.55, 1.70, 1.83, 1.95];

/// What a climb of this grade and length should cost: the same per metre at any length.
fn target(grade: u8, length: usize) -> f32 {
    let climb = |l: usize| LENGTHS[l].1 - 1.42; // from the start holds
    COST[grade as usize] * climb(length) / climb(1)
}

/// Sets a route on an outdoor map. `length` indexes `LENGTHS`.
pub fn set(map: usize, grade: u8, length: usize, seed: u32) -> Gym {
    let (grade, length) = (grade.min(MAX_GRADE), length.min(LENGTHS.len() - 1));
    let mut rng = Rng(seed | 1);
    let mut t = grade as f32 / MAX_GRADE as f32;
    let mut best: Option<(f32, Holds)> = None;
    let mut sends = 0;
    let mut tries = 0;
    // Settle for fewer choices rather than keep people waiting.
    while sends < CHOICES && (sends == 0 || tries < PATIENCE) {
        tries += 1;
        let holds = sketch(&mut rng, t, LENGTHS[length].1);
        let g = wild(map, grade, &holds).expect("sketches stay on the wall");
        if let Some(cost) = test_climb(&g, 0.8) {
            sends += 1;
            let off = (cost - target(grade, length)).abs();
            if best.as_ref().is_none_or(|b| off < b.0) {
                best = Some((off, holds));
            }
        } else {
            t *= 0.995; // ease off, so this always ends
        }
    }
    wild(map, grade, &best.expect("at least one send").1).expect("checked above")
}

/// A quick, unproven route for the menu's preview.
pub fn preview(map: usize, grade: u8, length: usize) -> Gym {
    let holds = sketch(&mut Rng(0x5EED + grade as u32 * 977), grade as f32 / MAX_GRADE as f32, LENGTHS[length].1);
    wild(map, grade, &holds).expect("sketches stay on the wall")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every grade on offer can be sent, and costs about what its grade says.
    #[test]
    fn set_routes_are_sendable_and_match_their_grade() {
        std::thread::scope(|sc| {
            for part in 0..4 {
                sc.spawn(move || {
                    for grade in (0..=MAX_GRADE).filter(|g| g % 4 == part) {
                        for (length, seed) in [(0, 1), (1, 2_000_000_011), (2, 3), (3, 4)] {
                            let t0 = std::time::Instant::now();
                            let g = set(1 + seed as usize % 4, grade, length, seed);
                            let took = t0.elapsed();
                            let cost = test_climb(&g, 0.8).expect("sendable");
                            println!("V{grade} {}: {cost:.2} of {:.2}, set in {took:?}, {} holds", LENGTHS[length].0, target(grade, length), g.holds.len());
                            let off = |g: &u8| (target(*g, length) - cost).abs();
                            let near = (0..=MAX_GRADE).min_by(|a, b| off(a).total_cmp(&off(b))).unwrap();
                            assert!(near.abs_diff(grade) <= 1, "V{grade} climbs like V{near}");
                        }
                    }
                });
            }
        });
    }

    #[test]
    fn routes_differ_from_game_to_game() {
        assert_ne!(set(1, 3, 1, 10).wild_holds(), set(1, 3, 1, 20).wild_holds());
    }
}
