//! The maps: an indoor practice gym with twelve fixed problems (V1-V12), and outdoor walls that
//! each carry one freshly generated route (see `setter.rs`).
//! World units are metres, x grows right and y grows UP from the mats.

use macroquad::prelude::{vec2, Vec2};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

pub const WALL_L: f32 = 3.0;
pub const WALL_R: f32 = WALL_L + PANEL_W * ROUTES as f32;
pub const WALL_H: f32 = 4.7;
pub const PANEL_W: f32 = 4.0;
/// Problems in the practice gym, and the most any map can have.
pub const ROUTES: usize = 12;
pub const MAX_GRADE: u8 = 12;

pub const GYM: usize = 0;
pub const SNOW: usize = 1;
pub const DESERT: usize = 2;
/// 3 is the skyscraper.
pub const JUNGLE: usize = 4;
/// Every map on the selection screen: name and blurb. All but the gym ask for a grade.
pub const MAPS: [(&str, &str); 5] = [
    ("PRACTICE GYM", "TWELVE INDOOR PROBLEMS, V1 TO V12"),
    ("SNOWY MOUNTAIN", "AN ICY FACE HIGH ABOVE THE PINES"),
    ("DESERT CANYON", "RED SANDSTONE UNDER A HOT SUN"),
    ("SKYSCRAPER", "UP THE GLASS, FAR ABOVE THE TRAFFIC"),
    ("JUNGLE WATERFALL", "MOSSY ROCK BESIDE THE SPRAY"),
];

/// How long an outdoor climb can be: name and height of the top hold.
pub const LENGTHS: [(&str, f32); 4] = [("SHORT", 6.0), ("MEDIUM", 9.3), ("LONG", 15.0), ("EPIC", 22.0)];

/// Outdoor maps: width, and where the route goes.
pub const WILD_W: f32 = 24.0;
pub const WILD_X: f32 = 12.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Kind {
    Jug,
    Edge,
    Pinch,
    Sloper,
    Crimp,
    /// Tiny chip: feet only.
    Foot,
}

impl Kind {
    /// How tiring the hold is for a hand.
    pub fn effort(self) -> f32 {
        match self {
            Kind::Jug => 0.30,
            Kind::Edge => 0.60,
            Kind::Pinch => 0.80,
            Kind::Sloper => 0.85,
            Kind::Crimp => 1.10,
            Kind::Foot => 2.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Hold {
    pub pos: Vec2,
    pub kind: Kind,
    pub route: u8,
    pub start: bool,
    pub top: bool,
}

#[derive(Debug)]
pub struct Route {
    pub grade: u8,
    pub name: &'static str,
    pub wall: &'static str,
    /// Drain multiplier from the wall angle.
    pub steep: f32,
    pub center: f32,
    pub first: usize,
    pub count: usize,
}

impl Route {
    pub fn ids(&self) -> std::ops::Range<usize> {
        self.first..self.first + self.count
    }
}

#[derive(Debug)]
pub struct Gym {
    /// Index into `MAPS`.
    pub map: usize,
    pub width: f32,
    /// How high the wall reaches.
    pub rock: f32,
    /// How high the camera may look.
    pub height: f32,
    /// Where climbers walk in.
    pub spawn: f32,
    pub routes: Vec<Route>,
    pub holds: Vec<Hold>,
}

impl Gym {
    /// Adds a route. The first two holds are the left/right start, the last is the top.
    fn add(&mut self, grade: u8, name: &'static str, wall: &'static str, steep: f32, center: f32, holds: &[(f32, f32, Kind)]) {
        let route = self.routes.len() as u8;
        self.routes.push(Route { grade, name, wall, steep, center, first: self.holds.len(), count: holds.len() });
        for (i, &(dx, y, kind)) in holds.iter().enumerate() {
            self.holds.push(Hold { pos: vec2(center + dx, y), kind, route, start: i < 2, top: i + 1 == holds.len() });
        }
    }

    /// The route whose start holds are within arm's reach of someone standing at `x`.
    pub fn route_near(&self, x: f32) -> Option<usize> {
        self.routes.iter().position(|r| (self.start_x(r) - x).abs() < 0.9)
    }

    /// Midway between a route's start holds.
    pub fn start_x(&self, r: &Route) -> f32 {
        (self.holds[r.first].pos.x + self.holds[r.first + 1].pos.x) * 0.5
    }

    /// Holds of an outdoor route, relative to its centre line.
    pub fn wild_holds(&self) -> Vec<(f32, f32, Kind)> {
        if self.map == GYM {
            return vec![];
        }
        self.holds.iter().map(|h| (h.pos.x - WILD_X, h.pos.y, h.kind)).collect()
    }
}

/// How much an outdoor wall of this grade tires the arms.
pub fn steepness(grade: u8) -> f32 {
    0.62 + 1.1 * grade as f32 / MAX_GRADE as f32
}

/// An outdoor map carrying these holds. None if they make no sense (they may come off the network).
pub fn wild(map: usize, grade: u8, holds: &[(f32, f32, Kind)]) -> Option<Gym> {
    let sane = |h: &(f32, f32, Kind)| h.0.abs() < 4.0 && h.1 > 0.0 && h.1 < 25.0;
    if map == GYM || map >= MAPS.len() || grade > MAX_GRADE || !(3..=120).contains(&holds.len()) || !holds.iter().all(sane) {
        return None;
    }
    let rock = holds.last()?.1 + 1.3;
    let mut g = Gym { map, width: WILD_W, rock, height: rock + 2.0, spawn: 8.4, routes: vec![], holds: vec![] };
    g.add(grade, MAPS[map].0, "", steepness(grade), WILD_X, holds);
    Some(g)
}

use Kind::*;
/// (name, wall, steepness, holds). The first two holds are the left/right start, the last is the top.
type Raw = (&'static str, &'static str, f32, &'static [(f32, f32, Kind)]);

const RAW: [Raw; ROUTES] = [
    ("BABY STEPS", "SLAB", 0.70, &[
        (-0.22, 1.40, Jug), (0.22, 1.40, Jug),
        (-0.35, 0.40, Foot), (0.32, 0.55, Foot), (-0.28, 0.92, Foot),
        (-0.36, 1.85, Jug), (0.36, 2.12, Jug), (-0.32, 2.50, Jug), (0.34, 2.82, Jug),
        (-0.28, 3.20, Jug), (0.30, 3.55, Jug),
        (0.0, 3.98, Jug),
    ]),
    ("SIDE QUEST", "SLAB", 0.80, &[
        (-1.00, 1.42, Jug), (-0.62, 1.42, Jug),
        (-1.05, 0.45, Foot), (-0.55, 0.62, Foot), (-0.10, 0.95, Foot),
        (-0.25, 1.80, Edge), (0.20, 2.08, Jug), (-0.35, 1.30, Foot),
        (0.70, 2.42, Edge), (0.30, 2.75, Edge), (0.62, 1.62, Foot),
        (0.95, 3.10, Jug), (0.45, 3.45, Edge),
        (0.85, 4.02, Jug),
    ]),
    ("PINCH ME", "VERTICAL", 0.92, &[
        (-0.20, 1.42, Edge), (0.25, 1.42, Edge),
        (-0.45, 0.50, Foot), (0.42, 0.62, Foot), (0.0, 1.02, Foot),
        (-0.52, 1.98, Pinch), (0.30, 2.30, Pinch), (0.62, 1.50, Foot),
        (-0.40, 2.75, Jug), (0.42, 3.05, Pinch), (-0.72, 2.25, Foot),
        (-0.30, 3.50, Pinch),
        (0.22, 4.05, Jug),
    ]),
    ("SLOPEY JOE", "VERTICAL", 1.02, &[
        (0.45, 1.42, Edge), (0.85, 1.48, Edge),
        (0.35, 0.50, Foot), (0.95, 0.70, Foot),
        (0.10, 1.95, Sloper), (0.62, 2.35, Pinch), (0.25, 1.12, Foot),
        (-0.22, 2.60, Sloper), (0.05, 3.00, Edge), (-0.45, 1.75, Foot),
        (-0.72, 3.15, Sloper), (0.42, 1.80, Foot), (-0.30, 3.62, Pinch),
        (-0.70, 4.08, Jug),
    ]),
    ("CRIMP REAPER", "OVERHANG", 1.27, &[
        (-0.75, 1.45, Edge), (-0.35, 1.45, Edge),
        (-0.95, 0.55, Foot), (-0.25, 0.62, Foot),
        (-0.62, 2.08, Crimp), (0.10, 2.22, Crimp), (-0.45, 1.15, Foot),
        (-0.15, 2.82, Edge), (0.30, 1.55, Foot),
        (0.62, 2.95, Crimp), (0.20, 3.45, Crimp), (0.75, 2.05, Foot),
        (0.90, 3.60, Pinch),
        (0.55, 4.12, Jug),
    ]),
    ("THE NOODLE", "OVERHANG", 1.40, &[
        (0.70, 1.45, Crimp), (1.05, 1.52, Edge),
        (0.60, 0.55, Foot), (1.15, 0.75, Foot),
        (0.35, 2.10, Sloper), (0.95, 2.32, Crimp), (0.55, 1.28, Foot),
        (0.20, 2.85, Pinch), (-0.45, 2.55, Crimp), (0.0, 1.75, Foot),
        (-0.40, 3.25, Sloper), (-1.00, 3.12, Crimp), (-0.60, 2.0, Foot),
        (-0.75, 3.75, Crimp),
        (-0.25, 4.18, Jug),
    ]),
    ("GRAVITY'S BILL", "ROOF-ISH", 1.52, &[
        (-1.05, 1.48, Crimp), (-0.68, 1.48, Crimp),
        (-1.15, 0.62, Foot), (-0.50, 0.75, Foot),
        (-0.95, 2.15, Crimp), (-0.22, 2.12, Sloper), (-0.62, 1.35, Foot),
        (-0.38, 2.78, Crimp), (0.38, 2.62, Pinch), (0.12, 1.72, Foot),
        (0.15, 3.28, Crimp), (0.95, 3.02, Crimp), (0.62, 2.08, Foot),
        (0.72, 3.68, Sloper),
        (0.20, 4.22, Jug),
    ]),
    ("BUTTER DISH", "ROOF-ISH", 1.80, &[
        (-0.44, 1.42, Edge), (-0.02, 1.42, Edge),
        (-0.52, 0.44, Foot), (0.12, 0.72, Foot), (-0.36, 1.99, Crimp), (0.21, 1.71, Foot),
        (0.50, 2.50, Crimp), (0.02, 3.11, Crimp), (0.52, 2.99, Foot), (0.30, 3.70, Crimp),
        (-0.03, 4.22, Jug),
    ]),
    ("PAPER CUTS", "ROOF", 1.90, &[
        (-0.46, 1.42, Edge), (-0.04, 1.42, Edge),
        (-0.47, 0.52, Foot), (0.02, 0.63, Foot), (0.55, 1.99, Crimp), (-0.19, 2.57, Crimp),
        (0.29, 2.51, Foot), (0.25, 3.04, Crimp), (-0.55, 3.63, Crimp), (-0.29, 4.22, Jug),
    ]),
    ("BAD WI-FI", "ROOF", 2.00, &[
        (-0.39, 1.42, Edge), (0.03, 1.42, Edge),
        (-0.41, 0.52, Foot), (0.05, 0.65, Foot), (-0.73, 1.91, Crimp), (0.31, 2.41, Crimp),
        (-0.27, 2.87, Crimp), (0.32, 2.78, Foot), (0.67, 3.33, Crimp), (0.14, 3.12, Foot),
        (0.46, 3.85, Crimp), (0.73, 4.22, Jug),
    ]),
    ("TOENAIL TANGO", "ROOF", 2.10, &[
        (-0.28, 1.42, Edge), (0.14, 1.42, Edge),
        (-0.40, 0.53, Foot), (0.14, 0.59, Foot), (0.40, 1.96, Crimp), (0.02, 1.83, Foot),
        (-0.41, 2.51, Crimp), (0.32, 2.30, Foot), (0.41, 2.99, Crimp), (-0.28, 2.82, Foot),
        (0.38, 3.57, Crimp), (-0.05, 4.22, Jug),
    ]),
    ("THE LAST SNACK", "UPSIDE DOWN", 2.15, &[
        (-0.51, 1.42, Edge), (-0.09, 1.42, Edge),
        (-0.58, 0.54, Foot), (0.03, 0.59, Foot), (-0.57, 1.93, Crimp), (0.58, 2.52, Crimp),
        (0.40, 3.10, Crimp), (-0.37, 3.03, Foot), (-0.14, 3.63, Crimp), (0.51, 3.39, Foot),
        (0.26, 4.22, Jug),
    ]),
];

/// The practice gym.
pub fn practice() -> &'static Gym {
    static GYM_MAP: OnceLock<Gym> = OnceLock::new();
    GYM_MAP.get_or_init(|| {
        let mut g = Gym { map: GYM, width: WALL_R + 3.0, rock: WALL_H, height: 6.0, spawn: 1.0, routes: vec![], holds: vec![] };
        for (i, (name, wall, steep, raw)) in RAW.iter().enumerate() {
            g.add(i as u8 + 1, name, wall, *steep, WALL_L + PANEL_W * (i as f32 + 0.5), raw);
        }
        g
    })
}
