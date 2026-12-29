//! Plans and climbs routes through the real controls. Proves every problem can be sent,
//! and powers `--demo`.

use crate::map::{Gym, Kind};
use crate::sim::*;
use macroquad::prelude::{vec2, Vec2};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

pub type Move = (usize, u8);
const FLOOR: u8 = 255;

fn anchors(g: &Gym, route: usize, st: [u8; 4]) -> [Anchor; 4] {
    let mid = g.start_x(&g.routes[route]);
    std::array::from_fn(|i| match st[i] {
        FLOOR => Anchor::Ground(mid + if i == LF { -0.17 } else { 0.17 }),
        id => Anchor::Hold(id),
    })
}

/// Least tiring sequence of moves from the start holds to matching the top.
/// `time` is how long each move takes the climber in seconds. `haste` favours getting higher over
/// finding the very easiest way: 0 is a perfect plan, 1 is many times quicker to work out.
pub fn plan(g: &Gym, route: usize, time: f32, haste: f32) -> Option<Vec<Move>> {
    let r = &g.routes[route];
    let top = (r.first + r.count - 1) as u8;
    let start = [r.first as u8, r.first as u8 + 1, FLOOR, FLOOR];
    let height = |id: u8| if id == FLOOR { 0.0 } else { g.holds[id as usize].pos.y };
    let to_go = |st: &[u8; 4]| (st.iter().map(|id| height(top) - height(*id)).sum::<f32>() * haste * 30_000.0) as u32;
    let mut best: HashMap<[u8; 4], u32> = HashMap::from([(start, 0)]);
    let mut from: HashMap<[u8; 4], ([u8; 4], Move)> = HashMap::new();
    let mut heap = BinaryHeap::from([Reverse((to_go(&start), 0u32, start))]);
    while let Some(Reverse((_, cost, st))) = heap.pop() {
        if best[&st] < cost {
            continue;
        }
        if st[LH] == top && st[RH] == top {
            let mut path = vec![];
            let mut cur = st;
            while let Some((prev, mv)) = from.get(&cur) {
                path.push(*mv);
                cur = *prev;
            }
            path.reverse();
            return Some(path);
        }
        let an = anchors(g, route, st);
        for limb in 0..4 {
            let mut held = an.map(Some);
            held[limb] = None;
            let planted: [Option<Vec2>; 4] = std::array::from_fn(|i| held[i].and_then(|a| anchor_point(g, i, a)));
            for id in r.ids() {
                let hold = &g.holds[id];
                if id as u8 == st[limb] || (limb < 2 && hold.kind == Kind::Foot) {
                    continue;
                }
                let target = hold_point(limb, hold);
                // Cheap reject before running the solver.
                if planted.iter().flatten().any(|p| p.distance(target) > ARM + LEG + TORSO + 0.4) {
                    continue;
                }
                let (s, h) = solve(&planted, Some((limb, target)));
                let j = joints(s, h);
                let ok = (0..4).all(|i| match planted[i] {
                    Some(p) => p.distance(j[i]) < length(i) + 0.03,
                    None => target.distance(j[i]) < length(i) - 0.01,
                }) && (LF..4).all(|i| match planted[i] {
                    Some(p) => p.y < j[i].y + HIGH_STEP + 0.03,
                    None => target.y < j[i].y + HIGH_STEP - 0.01,
                });
                let mut all = planted;
                all[limb] = Some(target);
                if !ok || !holdable(all) {
                    continue;
                }
                let rate = drain_rate(g, route, &held, s, false).max(0.0);
                let c = cost + ((rate + 0.004) * time * 1e5) as u32 + 1;
                let mut next = st;
                next[limb] = id as u8;
                if best.get(&next).is_none_or(|b| c < *b) {
                    best.insert(next, c);
                    from.insert(next, (st, (limb, id as u8)));
                    heap.push(Reverse((c + to_go(&next), c, next)));
                }
            }
        }
    }
    None
}

/// Feeds a plan into a player's `Controls`, a move at a time.
pub struct Bot<'a> {
    gym: &'a Gym,
    pub moves: Vec<Move>,
    pub next: usize,
    wait: f32,
    pub pause: f32,
    aim: Vec2,
}

impl<'a> Bot<'a> {
    pub fn new(gym: &'a Gym, moves: Vec<Move>, pause: f32) -> Self {
        Bot { gym, moves, next: 0, wait: pause, pause, aim: vec2(0.0, 0.0) }
    }

    pub fn drive(&mut self, input: &mut Controls, limbs: &[Vec2; 4], dt: f32) {
        self.wait -= dt;
        if self.wait > 0.0 || self.next >= self.moves.len() {
            input.limb = None;
            return;
        }
        let (limb, id) = self.moves[self.next];
        let hold = &self.gym.holds[id as usize];
        if input.limb.is_none() {
            self.aim = limbs[limb];
        }
        input.limb = Some(limb as u8);
        let d = hold.pos - self.aim;
        self.aim += d.clamp_length_max(2.5 * dt);
        input.aim = self.aim.into();
        if limbs[limb].distance(hold_point(limb, hold)) < 0.05 {
            input.limb = None;
            self.next += 1;
            self.wait = self.pause;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{practice as gym, ROUTES};

    /// Climbs a route; returns (sent, total grip spent, lowest grip).
    fn climb(route: usize, pause: f32) -> (bool, f32, f32) {
        let moves = plan(gym(), route, pause + 0.5, 0.0).unwrap_or_else(|| panic!("V{} has no solution", route + 1));
        let g = gym();
        let mut w = World::new(gym());
        w.join("bot".into(), Controls::default());
        w.players[0].s.x = g.holds[g.routes[route].first].pos.x + 0.2;
        for _ in 0..60 {
            w.step(); // let the body catch up with the teleport
        }
        w.players[0].input.act = 1;
        w.step();
        assert_eq!(w.players[0].mode, Mode::Climb);
        let mut bot = Bot::new(gym(), moves, pause);
        let mut low: f32 = 1.0;
        let (mut stances, mut rests) = (0, 0);
        let mut before: f32 = 1.0;
        let mut spent = 0.0;
        for _ in 0..60 * 120 {
            let p = &mut w.players[0];
            let limbs = p.limb;
            bot.drive(&mut p.input, &limbs, DT);
            w.step();
            let p = &w.players[0];
            low = low.min(p.grip);
            match p.mode {
                Mode::Climb => {
                    // No planted limb may visibly stretch once the body has settled.
                    if p.active.is_none() && bot.wait < 0.05 {
                        let off_ground = p.anchor[LF..].iter().all(|a| matches!(a, Anchor::Hold(_)));
                        stances += off_ground as i32;
                        rests += (off_ground && (p.grip > before || p.grip == 1.0)) as i32;
                        let j = joints(p.s, p.h);
                        for i in 0..4 {
                            let foot = anchor_point(g, i, p.anchor[i]).unwrap().y;
                            assert!(i < 2 || foot < j[i].y + HIGH_STEP + 0.09, "foot above hips");
                            let d = j[i].distance(anchor_point(g, i, p.anchor[i]).unwrap());
                            assert!(d < length(i) + 0.09, "V{} limb {i} stretched to {d}", route + 1);
                        }
                    }
                }
                Mode::Topped => {
                    assert_eq!(p.misses, 0);
                    println!("V{} rests in {rests} of {stances} stances", route + 1);
                    assert!(rests * 3 >= stances * 2, "V{} has too few places to rest", route + 1);
                    assert!(w.board[route] > 0.0 && p.sent == 1 << route && p.flashed == 1 << route);
                    return (true, spent, low);
                }
                _ => return (false, spent, low),
            }
            spent += (before - p.grip).max(0.0);
            before = p.grip;
        }
        (false, spent, low)
    }

    /// Every grade is sendable at an unhurried pace, and each one is harder than the last.
    #[test]
    fn every_route_is_climbable_and_grades_get_harder() {
        let res: Vec<_> = std::thread::scope(|sc| {
            let hs: Vec<_> = (0..ROUTES).map(|r| sc.spawn(move || (climb(r, 0.35), climb(r, 1.0)))).collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for (r, x) in res.iter().enumerate() {
            println!("V{}: quick {:?}  relaxed {:?}", r + 1, x.0, x.1);
        }
        for (r, x) in res.iter().enumerate() {
            assert!(x.0 .0 && x.1 .0, "V{} not sent", r + 1);
            if r > 0 {
                assert!(x.1 .1 > res[r - 1].1 .1, "V{} is not harder than V{}", r + 1, r);
            }
        }
    }
}
