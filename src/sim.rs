//! Authoritative game rules. Pure logic: no rendering, no sockets.

use crate::map::{Gym, Hold, Kind, ROUTES};
use crate::profile::Profile;
use macroquad::prelude::{vec2, Vec2};
use serde::{Deserialize, Serialize};

pub const DT: f32 = 1.0 / 60.0;
pub const MAX_PLAYERS: usize = 8;

pub const ARM: f32 = 0.74;
pub const LEG: f32 = 0.90;
pub const TORSO: f32 = 0.46;
const SHOULDER: f32 = 0.17;
const HIP: f32 = 0.11;
const SNAP: f32 = 0.24;
const TOLERANCE: f32 = 0.05;
/// How far above the hips a foot can go.
pub const HIGH_STEP: f32 = 0.22;
const LIMB_SPEED: f32 = 4.0;
const WALK_SPEED: f32 = 2.7;
const JUMP_SPEED: f32 = 3.7;
const GRAVITY: f32 = 11.0;
const DRAIN: f32 = 0.13;
pub const CHEER_COOLDOWN: f32 = 6.0;
const CHEER_RANGE: f32 = 4.0;
const CHEER_BOOST: f32 = 0.15;
const TOP_HOLD_TIME: f32 = 0.5;

/// Each dab of chalk adds this much grip, up to `MAX_DABS`, and it all wears off together.
pub const DAB: f32 = 0.08;
pub const MAX_DABS: u8 = 3;
pub const CHALK_TIME: f32 = 60.0;
const CHALK_COOLDOWN: f32 = 0.8;

/// How fast time runs for a climber who is aiming a leap or in the air.
const SLOW: f32 = 0.28;
const LEAP_SPEED: f32 = 5.6;
/// Pull back this far for full power.
pub const LEAP_PULL: f32 = 1.5;
/// Falling faster than this, a leap has missed.
const LEAP_OVER: f32 = -5.5;

/// Limb indices: hands first so `i < 2` means "hand"; even = left, odd = right.
pub const LH: usize = 0;
pub const RH: usize = 1;
pub const LF: usize = 2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Anchor {
    Ground(f32),
    Hold(u8),
    /// Dangling, after a leap.
    Air,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Mode {
    Walk,
    Climb,
    /// On the wall in slow motion, aiming a leap.
    Aim,
    /// Flying, with every limb free.
    Leap,
    Fall,
    Dazed,
    Topped,
}

/// One local player's controls. Buttons are press counters, so a lost packet never loses a press.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Controls {
    pub walk: f32,
    pub limb: Option<u8>,
    pub aim: [f32; 2],
    pub act: u8,
    pub drop: u8,
    pub cheer: u8,
}

pub struct Player<'a> {
    pub gym: &'a Gym,
    pub id: u8,
    pub profile: Profile,
    pub input: Controls,
    seen: (u8, u8, u8),
    pub mode: Mode,
    pub s: Vec2,
    pub h: Vec2,
    pub limb: [Vec2; 4],
    pub anchor: [Anchor; 4],
    pub active: Option<usize>,
    pub grip: f32,
    pub route: usize,
    pub timer: f32,
    pub clock: f32,
    pub walk_phase: f32,
    pub facing: f32,
    vel: Vec2,
    /// Height of a jump off the mats.
    air: f32,
    pub attempts: [u8; ROUTES],
    /// One bit per route.
    pub sent: u16,
    pub flashed: u16,
    pub cheer_cd: f32,
    // Event counters: clients play an effect whenever one changes.
    pub grabs: u8,
    pub misses: u8,
    pub falls: u8,
    pub tops: u8,
    pub cheers: u8,
    pub leaps: u8,
    pub chalks: u8,
    /// Dabs of chalk on the hands, and how long they last.
    pub dabs: u8,
    pub chalk_left: f32,
    chalk_cd: f32,
}

pub struct World<'a> {
    pub gym: &'a Gym,
    pub players: Vec<Player<'a>>,
    /// Best time per route for the whole crew; 0 = not sent yet.
    pub board: [f32; ROUTES],
}

fn side(i: usize) -> f32 {
    if i % 2 == 0 { -1.0 } else { 1.0 }
}

pub fn joints(s: Vec2, h: Vec2) -> [Vec2; 4] {
    let up = (s - h).normalize_or_zero();
    let right = vec2(up.y, -up.x);
    [s - right * SHOULDER, s + right * SHOULDER, h - right * HIP, h + right * HIP]
}

pub fn length(limb: usize) -> f32 {
    if limb < 2 { ARM } else { LEG }
}

/// Where a limb sits on a hold (left and right sit slightly apart so they can share one).
pub fn hold_point(limb: usize, hold: &Hold) -> Vec2 {
    hold.pos + vec2(side(limb) * 0.05, if limb < 2 { 0.0 } else { 0.05 })
}

/// Where an anchor pins a limb; None if it dangles.
pub fn anchor_point(g: &Gym, limb: usize, a: Anchor) -> Option<Vec2> {
    match a {
        Anchor::Ground(x) => Some(vec2(x, 0.05)),
        Anchor::Hold(id) => Some(hold_point(limb, &g.holds[id as usize])),
        Anchor::Air => None,
    }
}

/// Take-off velocity for a leap aimed at `aim`, and its power from 0 to 1.
pub fn leap_velocity(s: Vec2, aim: Vec2) -> (Vec2, f32) {
    let d = aim - s;
    let power = (d.length() / LEAP_PULL).clamp(0.35, 1.0);
    (d.normalize_or(vec2(0.0, 1.0)) * LEAP_SPEED * power, power)
}

/// Grip a leap costs.
pub fn leap_cost(power: f32) -> f32 {
    0.08 + 0.14 * power
}

/// A point on a leap's path, `t` seconds after take-off.
pub fn leap_path(s: Vec2, v: Vec2, t: f32) -> Vec2 {
    s + v * t - vec2(0.0, GRAVITY * 0.5 * t * t)
}

/// The hold that an aim point locks on to, if any.
pub fn snap_hold(g: &Gym, route: usize, limb: usize, aim: Vec2) -> Option<usize> {
    g.routes[route]
        .ids()
        .filter(|&i| limb >= 2 || g.holds[i].kind != Kind::Foot)
        .map(|i| (i, g.holds[i].pos.distance(aim)))
        .filter(|(_, d)| *d < SNAP)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Finds a body position that satisfies every planted limb, leaning towards `reach`.
/// It depends only on the pose, never on history, so the same move always works.
pub fn solve(planted: &[Option<Vec2>; 4], reach: Option<(usize, Vec2)>) -> (Vec2, Vec2) {
    let mean = |r: std::ops::Range<usize>| {
        let pts: Vec<Vec2> = planted[r].iter().flatten().copied().collect();
        (!pts.is_empty()).then(|| pts.iter().copied().sum::<Vec2>() / pts.len() as f32)
    };
    let hands = mean(0..2);
    let feet = mean(2..4);
    let top = hands.unwrap_or_else(|| feet.unwrap_or(Vec2::ZERO) + vec2(0.0, 1.8));
    let low = feet.unwrap_or(top - vec2(0.0, 1.8));
    let mut s = vec2(top.x * 0.65 + low.x * 0.35, top.y - 0.42);
    let mut h = vec2(top.x * 0.4 + low.x * 0.6, s.y - TORSO);

    for it in 0..60 {
        if it < 45 {
            if let Some((limb, target)) = reach {
                let d = target - joints(s, h)[limb];
                let over = d.length() - length(limb) * 0.93;
                if over > 0.0 {
                    let pull = d.normalize_or_zero() * over * 0.5;
                    if limb < 2 { s += pull } else { h += pull }
                }
                if limb >= 2 {
                    h.y += (target.y - HIGH_STEP * 0.8 - joints(s, h)[limb].y).max(0.0);
                }
            }
        }
        for (i, p) in planted.iter().enumerate() {
            if let Some(p) = p {
                let d = *p - joints(s, h)[i];
                let over = d.length() - length(i);
                if over > 0.0 {
                    let pull = d.normalize_or_zero() * over;
                    if i < 2 { s += pull } else { h += pull }
                }
                if i >= 2 {
                    h.y += (p.y - HIGH_STEP - joints(s, h)[i].y).max(0.0);
                }
            }
        }
        // Keep the torso upright-ish and the right length.
        let lift = 0.6 * TORSO - (s.y - h.y);
        if lift > 0.0 {
            s.y += lift * 0.5;
            h.y -= lift * 0.5;
        }
        let mid = (s + h) * 0.5;
        let up = (s - h).normalize_or(vec2(0.0, 1.0)) * TORSO * 0.5;
        s = mid + up;
        h = mid - up;
        let sunk = 0.35 - h.y;
        if sunk > 0.0 {
            h.y += sunk;
            s.y += sunk;
        }
    }
    (s, h)
}

/// Can a body actually hang from all of these points at once? None = dangling.
pub fn holdable(points: [Option<Vec2>; 4]) -> bool {
    let (s, h) = solve(&points, None);
    let j = joints(s, h);
    (0..4).all(|i| points[i].is_none_or(|p| p.distance(j[i]) < length(i) + TOLERANCE))
        && (LF..4).all(|i| points[i].is_none_or(|p| p.y < j[i].y + HIGH_STEP + TOLERANCE))
}

/// Weight is over the feet, so the legs can take it.
pub fn steady(h: Vec2, left_foot: Vec2, right_foot: Vec2) -> bool {
    let (a, b) = (left_foot.x.min(right_foot.x), left_foot.x.max(right_foot.x));
    h.x > a - 0.2 && h.x < b + 0.2
}

/// Grip lost per second (negative = recovering). `held` leaves out the moving limb; `resting`
/// means nothing is moving and the climber is steady on both feet.
pub fn drain_rate(g: &Gym, route: usize, held: &[Option<Anchor>; 4], s: Vec2, resting: bool) -> f32 {
    let grounded = held[2..].iter().any(|a| matches!(a, Some(Anchor::Ground(_))));
    if grounded {
        return -0.25;
    }
    let feet = held[2..].iter().flatten().count();
    let mut effort = 0.0;
    let mut n = 0;
    for a in held[..2].iter().flatten() {
        if let Anchor::Hold(id) = a {
            let h = &g.holds[*id as usize];
            effort += h.kind.effort();
            if h.kind == Kind::Sloper {
                // Slopers only work with your weight underneath them.
                effort += (s.x - h.pos.x).abs().min(0.6);
            }
            n += 1;
        }
    }
    // Resting works on any rock: quick on jugs, slow on crimps.
    if resting && n == 2 {
        return -(0.15 - 0.045 * effort).max(0.04);
    }
    let hands = if n == 1 { effort * 1.4 } else { effort / 2.0 };
    hands * [1.0, 0.68, 0.45][feet] * g.routes[route].steep * DRAIN
}

fn approach(p: Vec2, target: Vec2, max: f32) -> Vec2 {
    let d = target - p;
    if d.length() <= max { target } else { p + d.normalize_or_zero() * max }
}

impl<'a> Player<'a> {
    pub fn new(gym: &'a Gym, id: u8, profile: Profile, input: Controls) -> Self {
        let mut p = Player {
            gym,
            id,
            profile,
            seen: (input.act, input.drop, input.cheer),
            input,
            mode: Mode::Walk,
            s: vec2(gym.spawn + id as f32 * 0.35, 1.30),
            h: Vec2::ZERO,
            limb: [Vec2::ZERO; 4],
            anchor: [Anchor::Ground(0.0); 4],
            active: None,
            grip: 1.0,
            route: 0,
            timer: 0.0,
            clock: 0.0,
            walk_phase: 0.0,
            facing: 1.0,
            vel: Vec2::ZERO,
            air: 0.0,
            attempts: [0; ROUTES],
            sent: 0,
            flashed: 0,
            cheer_cd: 0.0,
            grabs: 0,
            misses: 0,
            falls: 0,
            tops: 0,
            cheers: 0,
            leaps: 0,
            chalks: 0,
            dabs: 0,
            chalk_left: 0.0,
            chalk_cd: 0.0,
        };
        p.pose_standing(0.0, 1.0);
        p
    }

    /// Anchors currently bearing weight.
    pub fn held(&self) -> [Option<Anchor>; 4] {
        std::array::from_fn(|i| (self.active != Some(i) && self.anchor[i] != Anchor::Air).then_some(self.anchor[i]))
    }

    /// A full grip bar: chalk makes it a little bigger.
    pub fn max_grip(&self) -> f32 {
        1.0 + self.dabs as f32 * DAB
    }

    /// Another dab adds grip until the hands can hold no more; after that it only lasts longer.
    fn chalk_up(&mut self) {
        self.chalk_cd = CHALK_COOLDOWN;
        self.chalk_left = CHALK_TIME;
        self.chalks = self.chalks.wrapping_add(1);
        if self.dabs < MAX_DABS {
            self.dabs += 1;
            self.grip += DAB;
        }
    }

    fn pose_standing(&mut self, speed: f32, blend: f32) {
        let x = self.s.x;
        let swing = self.walk_phase.sin() * speed.min(1.0);
        let bob = (self.walk_phase * 2.0).cos().abs() * 0.03 * speed.min(1.0);
        let (s, h) = (vec2(x, 1.38 + bob), vec2(x, 0.92 + bob));
        let lift = |v: f32| v.max(0.0) * 0.14 * speed.min(1.0);
        let cos = self.walk_phase.cos();
        let mut limb = [
            vec2(x - 0.27 - swing * 0.22, 0.82),
            vec2(x + 0.27 + swing * 0.22, 0.82),
            vec2(x - 0.13 + swing * 0.28, 0.05 + lift(cos)),
            vec2(x + 0.13 - swing * 0.28, 0.05 + lift(-cos)),
        ];
        if self.cheer_cd > CHEER_COOLDOWN - 1.2 {
            let wave = (self.cheer_cd * 18.0).sin() * 0.1;
            limb[0] = vec2(x - 0.36 + wave, 1.93);
            limb[1] = vec2(x + 0.36 + wave, 1.93);
        }
        let mut air = vec2(0.0, self.air);
        if self.air > 0.0 {
            // Tuck the feet and throw the arms up.
            limb[LF].y += 0.12;
            limb[3].y += 0.12;
            limb[LH] = vec2(x - 0.42, 1.55);
            limb[RH] = vec2(x + 0.42, 1.55);
        } else {
            air.y = 0.0;
        }
        self.s = vec2(x, self.s.y + (s.y + air.y - self.s.y) * blend);
        self.h += (h + air - self.h) * blend;
        for i in 0..4 {
            self.limb[i] += (limb[i] + air - self.limb[i]) * blend;
        }
    }

    fn start_climb(&mut self, route: usize) {
        let (first, mid) = (self.gym.routes[route].first, self.gym.start_x(&self.gym.routes[route]));
        self.mode = Mode::Climb;
        self.route = route;
        self.grip = self.max_grip();
        self.clock = 0.0;
        self.timer = 0.0;
        self.active = None;
        self.air = 0.0;
        self.vel = Vec2::ZERO;
        self.attempts[route] = self.attempts[route].saturating_add(1);
        self.anchor = [
            Anchor::Hold(first as u8),
            Anchor::Hold(first as u8 + 1),
            Anchor::Ground(mid - 0.17),
            Anchor::Ground(mid + 0.17),
        ];
        self.grabs = self.grabs.wrapping_add(1);
    }

    fn fall(&mut self, slipped: bool) {
        self.mode = Mode::Fall;
        self.active = None;
        self.vel = vec2(0.0, if slipped { 0.0 } else { 0.6 });
        if slipped {
            self.falls = self.falls.wrapping_add(1);
        }
    }

    /// Lets go of the mouse/button: connect to a rock, or swing back to the last one.
    fn release(&mut self, limb: usize) {
        let aim = Vec2::from(self.input.aim);
        let joint = joints(self.s, self.h)[limb];
        let mut got = None;
        // Judge the rock the limb is actually touching, not just where the cursor went.
        for point in [aim, self.limb[limb]] {
            if let Some(id) = snap_hold(self.gym, self.route, limb, point) {
                let at = hold_point(limb, &self.gym.holds[id]);
                if at.distance(self.limb[limb]) < 0.12 && at.distance(joint) < length(limb) + TOLERANCE {
                    got = Some(Anchor::Hold(id as u8));
                    break;
                }
            }
        }
        if got.is_none() && limb >= 2 && self.mode == Mode::Climb && self.limb[limb].y < 0.14 {
            got = Some(Anchor::Ground(self.limb[limb].x));
        }
        // Touching it isn't enough: the whole body has to be able to hang there.
        got = got.filter(|a| {
            let mut all = self.anchor;
            all[limb] = *a;
            holdable(std::array::from_fn(|i| anchor_point(self.gym, i, all[i])))
        });
        match got {
            Some(a) => {
                if a != self.anchor[limb] {
                    self.grabs = self.grabs.wrapping_add(1);
                }
                self.anchor[limb] = a;
                self.mode = Mode::Climb; // a caught leap
            }
            None => {
                self.misses = self.misses.wrapping_add(1);
                self.grip -= 0.03;
            }
        }
    }

    /// The limb being moved heads for its aim point, locking on to a rock near it.
    fn reach_target(&self, limb: usize) -> Vec2 {
        let aim = Vec2::from(self.input.aim);
        match snap_hold(self.gym, self.route, limb, aim) {
            Some(id) => hold_point(limb, &self.gym.holds[id]),
            None => vec2(aim.x, aim.y.max(0.05)),
        }
    }

    fn step_climb(&mut self) {
        // After a leap one hand may be all that's on: it can't let go until the other has a rock.
        let other_hand = |l: usize| l >= 2 || self.anchor[1 - l] != Anchor::Air;
        let wanted = self.input.limb.map(|l| l as usize).filter(|l| *l < 4 && other_hand(*l));
        if wanted != self.active {
            if let Some(old) = self.active.take() {
                self.release(old);
            }
            self.active = wanted;
        }
        let reach = self.active.map(|limb| (limb, self.reach_target(limb)));
        let held = self.held();
        let planted: [Option<Vec2>; 4] = std::array::from_fn(|i| held[i].and_then(|a| anchor_point(self.gym, i, a)));
        let (s, h) = solve(&planted, reach);
        let ease = 1.0 - (-9.0 * DT).exp();
        self.s = approach(self.s, self.s + (s - self.s) * ease, 3.5 * DT);
        self.h = approach(self.h, self.h + (h - self.h) * ease, 3.5 * DT);

        let j = joints(self.s, self.h);
        for i in 0..4 {
            if let Some(p) = planted[i] {
                // Chalking: the right hand dips to the bag and back.
                let dip = i == RH && self.active.is_none() && self.chalk_cd > CHALK_COOLDOWN * 0.45;
                self.limb[i] = approach(self.limb[i], if dip { self.h + vec2(0.1, 0.05) } else { p }, 6.0 * DT);
            } else if self.active != Some(i) {
                let sway = (self.clock * 5.0 + i as f32).sin() * 0.05;
                let hang = vec2(side(i) * 0.1 + sway, if i < 2 { -0.55 } else { -0.8 });
                self.limb[i] = approach(self.limb[i], j[i] + hang, LIMB_SPEED * DT);
            } else if let Some((_, target)) = reach {
                let mut arm = (target - j[i]).clamp_length_max(length(i));
                if i >= 2 {
                    arm.y = arm.y.min(HIGH_STEP);
                }
                self.limb[i] = approach(self.limb[i], j[i] + arm, LIMB_SPEED * DT);
                self.limb[i] = j[i] + (self.limb[i] - j[i]).clamp_length_max(length(i));
            }
        }

        self.clock += DT;
        // Aiming a leap is no rest, but time crawls.
        let aiming = self.mode == Mode::Aim;
        let feet = [LF, 3].map(|i| anchor_point(self.gym, i, self.anchor[i]));
        let resting = !aiming && self.active.is_none() && matches!(feet, [Some(a), Some(b)] if steady(self.h, a, b));
        let time = if aiming { DT * SLOW } else { DT };
        self.grip = (self.grip - drain_rate(self.gym, self.route, &held, self.s, resting) * time).min(self.max_grip());
        if self.grip <= 0.0 {
            self.grip = 0.0;
            self.fall(true);
            return;
        }

        let r = &self.gym.routes[self.route];
        let top = Anchor::Hold((r.first + r.count - 1) as u8);
        if self.active.is_none() && self.anchor[LH] == top && self.anchor[RH] == top {
            self.timer += DT;
            if self.timer >= TOP_HOLD_TIME {
                self.mode = Mode::Topped;
                self.timer = 2.4;
                self.tops = self.tops.wrapping_add(1);
                self.sent |= 1 << self.route;
                if self.attempts[self.route] == 1 {
                    self.flashed |= 1 << self.route;
                }
            }
        } else {
            self.timer = 0.0;
        }
    }

    /// Slow motion. The body waits while the aim is lined up; a second press sends it.
    fn step_aim(&mut self, go: bool, cancel: bool) {
        self.input.limb = None;
        self.step_climb();
        if self.mode != Mode::Aim {
            return;
        }
        if cancel {
            self.mode = Mode::Climb;
        } else if go {
            let (vel, power) = leap_velocity(self.s, self.input.aim.into());
            self.grip -= leap_cost(power);
            if self.grip <= 0.0 {
                self.grip = 0.0;
                self.fall(true);
                return;
            }
            self.mode = Mode::Leap;
            self.vel = vel;
            self.anchor = [Anchor::Air; 4];
            self.timer = 0.0;
            self.leaps = self.leaps.wrapping_add(1);
        }
    }

    /// Flying: the body falls in slow motion while a hand moves at full speed.
    fn step_leap(&mut self) {
        self.clock += DT;
        let wanted = self.input.limb.map(|l| l as usize).filter(|l| *l < 2);
        if wanted != self.active {
            if let Some(old) = self.active.take() {
                self.release(old);
                if self.mode != Mode::Leap {
                    self.vel = Vec2::ZERO;
                    return;
                }
            }
            self.active = wanted;
        }
        let dt = DT * SLOW;
        self.vel.y -= GRAVITY * dt;
        let d = self.vel * dt;
        self.s += d;
        self.h += d;
        self.s.x = self.s.x.clamp(0.5, self.gym.width - 0.5);
        self.h += (self.s - vec2(self.vel.x * 0.03, TORSO) - self.h).clamp_length_max(0.6 * DT);
        self.h = self.s + (self.h - self.s).normalize_or(vec2(0.0, -1.0)) * TORSO;
        let j = joints(self.s, self.h);
        for i in 0..4 {
            let target = if self.active == Some(i) {
                self.reach_target(i)
            } else if i < 2 {
                j[i] + vec2(side(i) * 0.25, 0.5)
            } else {
                j[i] + vec2(side(i) * 0.15 - self.vel.x * 0.05, -0.7)
            };
            let arm = (target - j[i]).clamp_length_max(length(i));
            self.limb[i] = approach(self.limb[i] + d, j[i] + arm, LIMB_SPEED * DT);
            self.limb[i] = j[i] + (self.limb[i] - j[i]).clamp_length_max(length(i));
        }
        if self.vel.y < LEAP_OVER || self.h.y < 0.5 {
            let vel = self.vel;
            self.fall(true);
            self.vel = vel;
        }
    }

    fn step(&mut self) {
        let now = (self.input.act, self.input.drop, self.input.cheer);
        let act = now.0 != self.seen.0;
        let drop = now.1 != self.seen.1;
        let cheer = now.2 != self.seen.2;
        self.seen = now;
        self.cheer_cd = (self.cheer_cd - DT).max(0.0);
        self.chalk_cd = (self.chalk_cd - DT).max(0.0);
        self.chalk_left = (self.chalk_left - DT).max(0.0);
        if self.chalk_left == 0.0 && self.dabs > 0 {
            self.dabs = 0;
            self.grip = self.grip.min(1.0);
        }
        let free = self.mode == Mode::Walk || (self.mode == Mode::Climb && self.active.is_none());
        if cheer && free && self.chalk_cd == 0.0 {
            self.chalk_up();
        }
        if cheer && self.cheer_cd == 0.0 && self.mode == Mode::Walk {
            self.cheer_cd = CHEER_COOLDOWN;
            self.cheers = self.cheers.wrapping_add(1);
        }

        match self.mode {
            Mode::Walk => {
                let w = self.input.walk.clamp(-1.0, 1.0);
                self.s.x = (self.s.x + w * WALK_SPEED * DT).clamp(0.5, self.gym.width - 0.5);
                if w.abs() > 0.05 {
                    self.facing = w.signum();
                    self.walk_phase = (self.walk_phase + w.abs() * 11.0 * DT) % std::f32::consts::TAU;
                }
                if self.air > 0.0 || self.vel.y > 0.0 {
                    self.vel.y -= GRAVITY * DT;
                    self.air += self.vel.y * DT;
                    if self.air <= 0.0 {
                        self.air = 0.0;
                        self.vel = Vec2::ZERO;
                    }
                }
                self.pose_standing(w.abs(), if self.air > 0.0 { 0.55 } else { 0.3 });
                self.grip = (self.grip + 0.4 * DT).min(self.max_grip());
                if act {
                    if let Some(r) = self.gym.route_near(self.s.x) {
                        self.start_climb(r);
                    } else if self.air == 0.0 {
                        self.vel = vec2(0.0, JUMP_SPEED);
                    }
                }
            }
            Mode::Climb => {
                self.step_climb();
                if self.mode != Mode::Climb {
                } else if drop {
                    self.fall(false);
                } else if act {
                    // Any limb in the air goes back to its rock first.
                    self.active = None;
                    self.mode = Mode::Aim;
                }
            }
            Mode::Aim => self.step_aim(act, drop),
            Mode::Leap => {
                self.step_leap();
                if drop && self.mode == Mode::Leap {
                    self.fall(false);
                }
            }
            Mode::Topped => {
                self.timer -= DT;
                // Hang from one hand and wave with the other.
                let j = joints(self.s, self.h);
                let wave = (self.timer * 14.0).sin();
                self.limb[RH] = approach(self.limb[RH], j[1] + vec2(0.35 + wave * 0.18, 0.55), 5.0 * DT);
                if self.timer <= 0.0 || drop {
                    self.fall(false);
                }
            }
            Mode::Fall => {
                self.vel.y -= GRAVITY * DT;
                let d = self.vel * DT;
                self.s += d;
                self.h += d;
                let j = joints(self.s, self.h);
                let t = self.s.y * 9.0;
                for i in 0..4 {
                    let flail = if i < 2 {
                        vec2(side(i) * 0.5, 0.35 + (t + i as f32).sin() * 0.15)
                    } else {
                        vec2(side(i) * 0.3, -0.55 + (t + i as f32 * 2.0).sin() * 0.12)
                    };
                    self.limb[i] += (j[i] + flail - self.limb[i]) * 0.25;
                    self.limb[i].y = self.limb[i].y.max(0.05);
                }
                if self.h.y <= 0.24 {
                    self.mode = Mode::Dazed;
                    self.timer = 0.9;
                }
            }
            Mode::Dazed => {
                self.timer -= DT;
                let x = self.s.x.clamp(0.5, self.gym.width - 0.5);
                self.s += (vec2(x, 0.68) - self.s) * 0.3;
                self.h += (vec2(x, 0.24) - self.h) * 0.3;
                let sit = [vec2(x - 0.36, 0.08), vec2(x + 0.36, 0.08), vec2(x - 0.42, 0.1), vec2(x + 0.42, 0.1)];
                for i in 0..4 {
                    self.limb[i] += (sit[i] - self.limb[i]) * 0.3;
                }
                if self.timer <= 0.0 {
                    self.vel = Vec2::ZERO;
                    self.mode = Mode::Walk;
                }
            }
        }
    }
}

impl<'a> World<'a> {
    pub fn new(gym: &'a Gym) -> Self {
        World { gym, players: vec![], board: [0.0; ROUTES] }
    }

    /// Adds a player and returns their id, or None when the gym is full.
    pub fn join(&mut self, profile: Profile, input: Controls) -> Option<u8> {
        let id = (0..MAX_PLAYERS as u8).find(|id| self.players.iter().all(|p| p.id != *id))?;
        self.players.push(Player::new(self.gym, id, profile, input));
        Some(id)
    }

    pub fn step(&mut self) {
        let mut cheers = vec![];
        for p in &mut self.players {
            let (tops, shouts) = (p.tops, p.cheers);
            p.step();
            if p.tops != tops {
                let best = &mut self.board[p.route];
                if *best == 0.0 || p.clock < *best {
                    *best = p.clock;
                }
            }
            if p.cheers != shouts {
                cheers.push((p.id, p.s.x));
            }
        }
        for (id, x) in cheers {
            for p in &mut self.players {
                if p.id != id && matches!(p.mode, Mode::Climb | Mode::Aim) && (p.s.x - x).abs() < CHEER_RANGE {
                    p.grip = (p.grip + CHEER_BOOST).min(p.max_grip());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::practice as gym;

    fn run(w: &mut World, secs: f32) {
        for _ in 0..(secs / DT) as usize {
            w.step();
        }
    }

    /// A player standing under `route`, who then grabs the start holds.
    fn starting(route: usize) -> World<'static> {
        let mut w = World::new(gym());
        w.join("A".into(), Controls::default());
        w.players[0].s.x = gym().holds[gym().routes[route].first].pos.x + 0.2;
        run(&mut w, 1.0);
        w.players[0].input.act += 1;
        run(&mut w, 0.5);
        assert_eq!(w.players[0].mode, Mode::Climb);
        w
    }

    #[test]
    fn walking_starts_and_letting_go_lands_on_the_mat() {
        let mut w = starting(0);
        w.players[0].input.drop += 1;
        run(&mut w, 3.0);
        let p = &w.players[0];
        assert_eq!((p.mode, p.falls, p.attempts[0], p.sent), (Mode::Walk, 0, 1, 0));
        // Nothing to grab in the lobby.
        w.players[0].input.walk = -1.0;
        run(&mut w, 5.0);
        w.players[0].input.walk = 0.0;
        w.players[0].input.act += 1;
        run(&mut w, 0.5);
        assert_eq!(w.players[0].mode, Mode::Walk);
        assert!(w.players[0].s.x >= 0.49);
    }

    #[test]
    fn jumping_works_away_from_the_start_holds() {
        let mut w = World::new(gym());
        w.join("A".into(), Controls::default());
        run(&mut w, 0.5);
        let floor = w.players[0].h.y;
        w.players[0].input.act += 1;
        let mut peak: f32 = 0.0;
        for i in 0..90 {
            if i == 15 {
                w.players[0].input.act += 1; // no double jump
            }
            w.step();
            peak = peak.max(w.players[0].h.y - floor);
        }
        let p = &w.players[0];
        assert!((0.45..0.75).contains(&peak), "peak {peak}");
        assert!((p.h.y - floor).abs() < 0.01 && p.mode == Mode::Walk);
    }

    #[test]
    fn a_miss_swings_back_to_the_last_rock() {
        let mut w = starting(0);
        let before = w.players[0].anchor;
        w.players[0].input.limb = Some(RH as u8);
        w.players[0].input.aim = (w.players[0].s + vec2(0.9, 0.3)).into();
        run(&mut w, 0.6);
        assert_eq!(w.players[0].active, Some(RH));
        w.players[0].input.limb = None;
        run(&mut w, 0.6);
        let p = &w.players[0];
        assert_eq!((p.anchor, p.misses, p.mode), (before, 1, Mode::Climb));
        assert!(p.limb[RH].distance(anchor_point(gym(), RH, before[RH]).unwrap()) < 0.02);
    }

    #[test]
    fn only_one_limb_is_ever_off_the_wall() {
        let mut w = starting(0);
        for limb in [0u8, 1, 2, 3, 0, 3] {
            w.players[0].input.limb = Some(limb);
            w.players[0].input.aim = [20.0, 20.0];
            run(&mut w, 0.2);
            assert_eq!(w.players[0].held().iter().filter(|h| h.is_none()).count(), 1);
            assert_eq!(w.players[0].active, Some(limb as usize));
        }
    }

    #[test]
    fn chalk_adds_a_little_grip_up_to_a_limit_and_wears_off() {
        let mut w = starting(0);
        for n in 1..=5u8 {
            w.players[0].input.cheer += 1;
            run(&mut w, 1.0);
            assert_eq!(w.players[0].dabs, n.min(MAX_DABS));
            assert!(w.players[0].grip <= w.players[0].max_grip());
        }
        let p = &w.players[0];
        assert!((p.grip - 1.24).abs() < 0.001 && p.mode == Mode::Climb && p.cheers == 0);
        run(&mut w, CHALK_TIME - 2.0);
        assert_eq!(w.players[0].dabs, MAX_DABS);
        run(&mut w, 2.0);
        assert_eq!((w.players[0].dabs, w.players[0].grip), (0, 1.0));
    }

    /// Aims a leap from the start of V1; returns the world just after take-off.
    fn leaping(up: Vec2) -> World<'static> {
        let mut w = starting(0);
        w.players[0].input.act += 1;
        run(&mut w, 0.5);
        assert_eq!(w.players[0].mode, Mode::Aim);
        w.players[0].input.aim = (w.players[0].s + up).into();
        w.players[0].input.act += 1;
        w.step();
        assert_eq!((w.players[0].mode, w.players[0].leaps), (Mode::Leap, 1));
        w
    }

    #[test]
    fn a_leap_costs_grip_and_a_dragged_hand_catches_a_far_rock() {
        let mut w = leaping(vec2(0.0, 1.5));
        assert!(w.players[0].grip < 0.8);
        // Well out of reach from the start holds.
        let id = gym().routes[0].first + 8;
        let hold = &gym().holds[id];
        assert!(hold.pos.y > 2.8);
        let mut flight = 0.0;
        while w.players[0].limb[RH].distance(hold_point(RH, hold)) > 0.02 {
            w.players[0].input.limb = Some(RH as u8);
            w.players[0].input.aim = hold.pos.into();
            w.step();
            flight += DT;
            assert_eq!(w.players[0].mode, Mode::Leap, "after {flight}");
        }
        w.players[0].input.limb = None;
        run(&mut w, 0.5);
        let p = &w.players[0];
        assert_eq!((p.mode, p.anchor[RH], p.anchor[LH]), (Mode::Climb, Anchor::Hold(id as u8), Anchor::Air));
        // The only hand on can't let go, but the feet and other hand can find rocks again.
        w.players[0].input.limb = Some(RH as u8);
        run(&mut w, 0.2);
        assert_eq!(w.players[0].active, None);
        w.players[0].input.limb = None;
        for (limb, rock) in [(LH, 7), (LF, 5), (3, 6)] {
            w.players[0].input.limb = Some(limb as u8);
            w.players[0].input.aim = gym().holds[rock].pos.into();
            run(&mut w, 0.8);
            w.players[0].input.limb = None;
            run(&mut w, 0.4);
            assert_eq!(w.players[0].anchor[limb], Anchor::Hold(rock as u8));
        }
        assert_eq!(w.players[0].mode, Mode::Climb);
    }

    #[test]
    fn a_missed_leap_falls_and_a_cancelled_one_is_free() {
        let mut w = leaping(vec2(1.0, 1.0));
        run(&mut w, 1.0);
        assert_eq!(w.players[0].mode, Mode::Leap); // plenty of time to grab
        run(&mut w, 6.0);
        assert_eq!((w.players[0].mode, w.players[0].falls), (Mode::Walk, 1));

        let mut w = starting(0);
        w.players[0].input.act += 1;
        run(&mut w, 0.2);
        w.players[0].input.drop += 1;
        run(&mut w, 0.2);
        assert_eq!((w.players[0].mode, w.players[0].leaps, w.players[0].grip), (Mode::Climb, 0, 1.0));
    }

    #[test]
    fn hands_ignore_foot_chips_and_other_colours() {
        let g = gym();
        for (i, h) in g.holds.iter().enumerate() {
            let route = h.route as usize;
            assert_eq!(snap_hold(g, route, LF, h.pos), Some(i));
            assert_eq!(snap_hold(g, route, LH, h.pos) == Some(i), h.kind != Kind::Foot);
            assert_eq!(snap_hold(g, (route + 1) % ROUTES, LF, h.pos), None);
        }
    }

    #[test]
    fn tired_climbers_fall_and_cheering_helps() {
        let mut w = starting(6);
        w.join("B".into(), Controls::default());
        let x = w.players[0].s.x;
        w.players[1].s.x = x + 1.0;
        w.players[0].grip = 0.5;
        w.players[1].input.cheer += 1;
        w.step();
        assert!(w.players[0].grip > 0.6 && w.players[1].grip == 1.0 + DAB);
        let grip = w.players[0].grip;
        w.players[1].input.cheer += 1; // still catching breath
        w.step();
        assert!((w.players[0].grip - grip).abs() < 0.02);
        w.players[0].grip = 0.0;
        // Hang off the ground so there is no rest.
        let r = &gym().routes[6];
        w.players[0].anchor[LF] = Anchor::Hold(r.first as u8 + 2);
        w.players[0].anchor[3] = Anchor::Hold(r.first as u8 + 3);
        w.players[0].input.limb = Some(RH as u8); // reaching, so not resting
        run(&mut w, 0.1);
        assert_eq!((w.players[0].mode, w.players[0].falls), (Mode::Fall, 1));
    }

    #[test]
    fn standing_steady_on_two_feet_wins_grip_back_on_every_route() {
        for route in 0..ROUTES {
            let mut w = starting(route);
            let first = gym().routes[route].first as u8;
            let p = &mut w.players[0];
            p.anchor[LF] = Anchor::Hold(first + 2);
            p.anchor[3] = Anchor::Hold(first + 3);
            run(&mut w, 0.5);
            w.players[0].grip = 0.3;
            run(&mut w, 4.0);
            let rested = w.players[0].grip;
            assert!(rested > 0.42, "V{}: {rested}", route + 1);
            // Lifting a hand stops the rest.
            w.players[0].input.limb = Some(RH as u8);
            w.players[0].input.aim = w.players[0].limb[RH].into();
            run(&mut w, 1.0);
            assert!(w.players[0].grip < rested, "V{}", route + 1);
        }
        assert!(!steady(vec2(1.0, 1.0), vec2(0.0, 0.0), vec2(0.5, 0.0)));
    }

    /// Hours of button mashing: positions stay sane and planted limbs never detach.
    #[test]
    fn mashing_never_breaks_the_body() {
        let mut seed = 7u32;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        let mut worst: f32 = 0.0;
        for route in 0..ROUTES {
            for _ in 0..12 {
                let mut w = starting(route);
                for _ in 0..60 {
                    let p = &mut w.players[0];
                    p.grip = 1.0;
                    if p.mode != Mode::Climb {
                        break;
                    }
                    p.input.limb = (rnd() < 0.9).then(|| (rnd() * 4.0) as u8 % 4);
                    // Mostly aim at real rocks so the climber gets off the ground.
                    let r = &gym().routes[route];
                    let hold = &gym().holds[r.first + (rnd() * r.count as f32) as usize % r.count];
                    p.input.aim = (hold.pos + vec2(rnd() - 0.5, rnd() - 0.5) * 0.3).into();
                    run(&mut w, 0.2 + rnd() * 0.6);
                    w.players[0].input.limb = None;
                    run(&mut w, 0.5);
                    let p = &w.players[0];
                    assert!(p.s.is_finite() && p.h.is_finite());
                    if p.mode == Mode::Climb {
                        let j = joints(p.s, p.h);
                        for i in 0..4 {
                            worst = worst.max(j[i].distance(p.limb[i]) - length(i));
                        }
                    }
                }
            }
        }
        assert!(worst < 0.15, "a limb stretched {worst} m too far");
    }
}
