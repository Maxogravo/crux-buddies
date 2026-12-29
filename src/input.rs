//! Turns keyboards, the mouse/touchscreen and gamepads into `Controls`.

use crate::bot::{plan, Bot};
use crate::draw::{Cam, FLOOR_SHOWN};
use crate::map::Gym;
use crate::net::View;
use crate::sim::{joints, Controls, Mode, LEAP_PULL};
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs};
use macroquad::prelude::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Device {
    /// Mouse or touch, with the left side of the keyboard.
    Mouse,
    /// Right side of the keyboard only.
    Keys,
    Pad(GamepadId),
    Demo,
}

impl Device {
    pub fn limb_keys(self) -> [&'static str; 4] {
        match self {
            Device::Mouse => ["Q", "E", "A", "D"],
            Device::Keys => ["U", "I", "J", "K"],
            Device::Pad(_) => ["LB", "RB", "LT", "RT"],
            Device::Demo => [""; 4],
        }
    }
    /// Key labels for climb, let go, cheer.
    pub fn action_keys(self) -> [&'static str; 3] {
        match self {
            Device::Mouse => ["SPACE", "S", "C"],
            Device::Keys => ["ENTER", "L", "O"],
            Device::Pad(_) => ["A", "B", "Y"],
            Device::Demo => [""; 3],
        }
    }
    pub fn aim_name(self) -> &'static str {
        match self {
            Device::Mouse => "MOUSE",
            Device::Keys => "ARROWS",
            _ => "LEFT STICK",
        }
    }
}

/// Gamepads plus the buttons pressed this frame.
pub struct Pads {
    gilrs: Option<Gilrs>,
    pub pressed: Vec<(GamepadId, Button)>,
    released: Vec<(GamepadId, Button)>,
}

impl Pads {
    pub fn new() -> Self {
        Pads { gilrs: Gilrs::new().ok(), pressed: vec![], released: vec![] }
    }

    pub fn update(&mut self) {
        self.pressed.clear();
        self.released.clear();
        if let Some(g) = &mut self.gilrs {
            while let Some(e) = g.next_event() {
                match e.event {
                    EventType::ButtonPressed(b, _) => self.pressed.push((e.id, b)),
                    EventType::ButtonReleased(b, _) => self.released.push((e.id, b)),
                    _ => {}
                }
            }
        }
    }

    fn hit(&self, id: GamepadId, b: Button) -> bool {
        self.pressed.contains(&(id, b))
    }

    fn held(&self, id: GamepadId, b: Button) -> bool {
        self.gilrs.as_ref().and_then(|g| g.connected_gamepad(id)).is_some_and(|p| p.is_pressed(b))
    }

    fn zoom(&self, id: GamepadId) -> f32 {
        let v = self.gilrs.as_ref().and_then(|g| g.connected_gamepad(id)).map_or(0.0, |p| p.value(Axis::RightStickY));
        if v.abs() < 0.25 { 0.0 } else { v }
    }

    fn stick(&self, id: GamepadId) -> Vec2 {
        let Some(p) = self.gilrs.as_ref().and_then(|g| g.connected_gamepad(id)) else { return Vec2::ZERO };
        let mut v = vec2(p.value(Axis::LeftStickX), p.value(Axis::LeftStickY));
        if v.length() < 0.2 {
            v = Vec2::ZERO;
        }
        let d = |b| p.is_pressed(b) as i32 as f32;
        v += vec2(d(Button::DPadRight) - d(Button::DPadLeft), d(Button::DPadUp) - d(Button::DPadDown));
        v.clamp_length_max(1.0)
    }
}

/// One person on this computer.
pub struct Local {
    pub slot: u8,
    pub device: Device,
    pub ctl: Controls,
    /// What this player's camera follows.
    pub focus: Vec2,
    pub zoom: f32,
    drag: Option<u8>,
    /// Limb lifted with a key: (limb, pointer position and time when lifted).
    lifted: Option<(u8, Vec2, f64)>,
    walking: bool,
    /// Aiming a leap: where the pointer was and when it began.
    winding: Option<(Vec2, f64)>,
    /// The mouse button went down while aiming a leap.
    pulling: bool,
    demo: Demo,
}

#[derive(Default)]
struct Demo {
    route: usize,
    bot: Option<Bot<'static>>,
    wait: f32,
}

/// Clicks on the on-screen action buttons.
#[derive(Default, Clone, Copy)]
pub struct Taps {
    pub act: bool,
    pub drop: bool,
    pub cheer: bool,
    /// The pointer is over a button, so it isn't aiming at the wall.
    pub busy: bool,
}

/// Closest zoom, for lining up small rocks.
const ZOOM_IN: f32 = 1.8;

fn key(k: KeyCode) -> f32 {
    is_key_down(k) as i32 as f32
}

impl Local {
    pub fn new(slot: u8, device: Device) -> Self {
        let demo = Demo { route: slot as usize * 2, wait: slot as f32 * 0.7, ..Default::default() };
        Local { slot, device, ctl: Controls::default(), focus: vec2(1.5, 0.0), zoom: 1.0, drag: None, lifted: None, walking: false, winding: None, pulling: false, demo }
    }

    /// + and - zoom for anyone on the keyboard; gamepads use the right stick.
    pub fn update_zoom(&mut self, g: &Gym, pads: &Pads, dt: f32) {
        // Farthest out shows the whole wall.
        let out = (7.3 / (g.height + FLOOR_SHOWN)).min(0.5);
        let way = match self.device {
            Device::Pad(id) => pads.zoom(id),
            _ => {
                let any = |keys: [KeyCode; 2]| keys.into_iter().any(is_key_down) as i32 as f32;
                any([KeyCode::Equal, KeyCode::KpAdd]) - any([KeyCode::Minus, KeyCode::KpSubtract])
            }
        };
        self.zoom = (self.zoom * (way * 1.3 * dt).exp()).clamp(out, ZOOM_IN);
    }

    /// `solo_keyboard`: nobody uses the right-hand keys, so arrows also walk the mouse player.
    pub fn update(&mut self, g: &'static Gym, v: &View, cam: &Cam, pads: &Pads, taps: Taps, solo_keyboard: bool, dt: f32) {
        let climbing = matches!(v.mode, Mode::Climb | Mode::Leap);
        let (mut act, mut drop, mut cheer) = (taps.act, taps.drop, taps.cheer);
        let mut walk;
        let held: [bool; 4];
        let mut stick = Vec2::ZERO;
        match self.device {
            Device::Mouse => {
                walk = key(KeyCode::D) - key(KeyCode::A);
                if solo_keyboard {
                    walk += key(KeyCode::Right) - key(KeyCode::Left);
                }
                act |= is_key_pressed(KeyCode::Space);
                drop |= is_key_pressed(KeyCode::S);
                cheer |= is_key_pressed(KeyCode::C);
                held = [false; 4]; // see `lift_with_keys`
                if climbing {
                    self.lift_with_keys(taps);
                }
                walk += self.pointer(g, v, cam, taps, climbing, &mut act);
            }
            Device::Keys => {
                stick = vec2(key(KeyCode::Right) - key(KeyCode::Left), key(KeyCode::Up) - key(KeyCode::Down));
                stick = stick.clamp_length_max(1.0);
                walk = stick.x;
                act |= is_key_pressed(KeyCode::Enter);
                drop |= is_key_pressed(KeyCode::L);
                cheer |= is_key_pressed(KeyCode::O);
                held = [KeyCode::U, KeyCode::I, KeyCode::J, KeyCode::K].map(is_key_down);
            }
            Device::Pad(id) => {
                stick = pads.stick(id);
                walk = stick.x;
                act |= pads.hit(id, Button::South);
                drop |= pads.hit(id, Button::East);
                cheer |= pads.hit(id, Button::North);
                held = [Button::LeftTrigger, Button::RightTrigger, Button::LeftTrigger2, Button::RightTrigger2]
                    .map(|b| pads.held(id, b));
            }
            Device::Demo => {
                self.demo(g, v, dt);
                return;
            }
        }

        if v.mode == Mode::Aim {
            act |= self.wind_up(v, cam, pads, taps, stick, dt);
        } else {
            self.winding = None;
            self.pulling = false;
        }
        self.ctl.walk = walk.clamp(-1.0, 1.0);
        self.ctl.act = self.ctl.act.wrapping_add(act as u8);
        self.ctl.drop = self.ctl.drop.wrapping_add(drop as u8);
        self.ctl.cheer = self.ctl.cheer.wrapping_add(cheer as u8);
        if !climbing {
            self.ctl.limb = None;
            self.drag = None;
            self.lifted = None;
            return;
        }

        // One limb at a time: the first one lifted keeps priority until it is let go.
        let old = self.ctl.limb;
        let lifted = self.lifted.map(|l| l.0);
        let still = old.filter(|l| held[*l as usize] || self.drag == Some(*l));
        let limb = still.or(self.drag).or(lifted).or_else(|| held.iter().position(|h| *h).map(|i| i as u8));
        if let Some(l) = limb {
            if self.device == Device::Mouse {
                self.ctl.aim = cam.from(mouse_position().into()).into();
            } else {
                if old != limb {
                    self.ctl.aim = v.limb[l as usize];
                }
                let chest = Vec2::from(v.s);
                let aim = Vec2::from(self.ctl.aim) + stick * 2.0 * dt;
                self.ctl.aim = (chest + (aim - chest).clamp_length_max(1.7)).into();
            }
        }
        self.ctl.limb = limb;
    }

    /// Lines up a leap. True when it should go: on letting go of a drag, or of the leap key once
    /// the aim has moved. (Pressing the leap key again also works, for touchpads that switch off
    /// while a key is held.)
    fn wind_up(&mut self, v: &View, cam: &Cam, pads: &Pads, taps: Taps, stick: Vec2, dt: f32) -> bool {
        let mouse = Vec2::from(mouse_position());
        let chest = Vec2::from(v.s);
        let fresh = self.winding.is_none();
        let (from, since) = *self.winding.get_or_insert((mouse, get_time()));
        let held_a_while = get_time() - since > 0.3;
        if self.device == Device::Mouse {
            self.ctl.aim = cam.from(mouse).into();
            self.pulling |= is_mouse_button_pressed(MouseButton::Left) && !taps.busy;
            let let_go = self.pulling && is_mouse_button_released(MouseButton::Left);
            return let_go || (is_key_released(KeyCode::Space) && held_a_while && mouse.distance(from) > 12.0);
        }
        let aim = if fresh { chest + vec2(0.0, 1.0) } else { Vec2::from(self.ctl.aim) + stick * 2.5 * dt };
        self.ctl.aim = (chest + (aim - chest).clamp_length_max(LEAP_PULL)).into();
        let released = match self.device {
            Device::Pad(id) => pads.released.contains(&(id, Button::South)),
            _ => is_key_released(KeyCode::Enter),
        };
        released && held_a_while
    }

    /// Tap a key to lift a limb, move, then click (or tap again) to grab. Laptops switch the
    /// touchpad off while a key is held, so holding must never be required; holding and
    /// releasing still works with a real mouse.
    fn lift_with_keys(&mut self, taps: Taps) {
        const KEYS: [KeyCode; 4] = [KeyCode::Q, KeyCode::E, KeyCode::A, KeyCode::D];
        let mouse = Vec2::from(mouse_position());
        if taps.drop || self.drag.is_some() {
            self.lifted = None;
            return;
        }
        if let Some((limb, from, at)) = self.lifted {
            let aimed = mouse.distance(from) > 12.0 && get_time() - at > 0.3;
            if is_key_released(KEYS[limb as usize]) && aimed {
                self.lifted = None;
            }
        }
        if let Some(i) = KEYS.iter().position(|k| is_key_pressed(*k)) {
            let again = self.lifted.is_some_and(|l| l.0 == i as u8);
            self.lifted = (!again).then_some((i as u8, mouse, get_time()));
        }
    }

    /// Drag a limb, tap the start holds, or press on the mats to walk there.
    fn pointer(&mut self, g: &Gym, v: &View, cam: &Cam, taps: Taps, climbing: bool, act: &mut bool) -> f32 {
        let m = Vec2::from(mouse_position());
        let down = is_mouse_button_down(MouseButton::Left);
        if !down {
            self.drag = None;
            self.walking = false;
            return 0.0;
        }
        let p = cam.from(m);
        if is_mouse_button_pressed(MouseButton::Left) && !taps.busy && cam.rect.contains(m) {
            if climbing && self.lifted.take().is_some() {
                // This click let go of the limb a key had lifted.
            } else if climbing {
                // Flying: only hands, and they needn't be hit so exactly.
                let (limbs, near) = if v.mode == Mode::Leap { (0..2, 0.6) } else { (0..4, 0.32) };
                self.drag = limbs
                    .map(|i| (i, Vec2::from(v.limb[i as usize]).distance(p)))
                    .filter(|(_, d)| *d < near)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i);
            } else if v.mode == Mode::Walk {
                let near = g.route_near(v.s[0]);
                let on_start = g.holds.iter().any(|h| h.start && Some(h.route as usize) == near && h.pos.distance(p) < 0.3);
                if on_start {
                    *act = true;
                } else {
                    self.walking = true;
                }
            }
        }
        if self.walking && !climbing {
            let d = p.x - v.s[0];
            if d.abs() > 0.08 { (d * 3.0).clamp(-1.0, 1.0) } else { 0.0 }
        } else {
            0.0
        }
    }

    fn demo(&mut self, g: &'static Gym, v: &View, dt: f32) {
        let d = &mut self.demo;
        d.wait -= dt;
        self.ctl.walk = 0.0;
        match v.mode {
            Mode::Walk => {
                d.bot = None;
                self.ctl.limb = None;
                let r = &g.routes[d.route % g.routes.len()];
                let x = g.start_x(r);
                let dx = x - v.s[0];
                if dx.abs() > 0.1 {
                    self.ctl.walk = (dx * 3.0).clamp(-1.0, 1.0);
                } else if d.wait <= 0.0 {
                    self.ctl.act = self.ctl.act.wrapping_add(1);
                    d.wait = 1.0;
                }
            }
            Mode::Climb => {
                let route = v.route as usize;
                let bot = d.bot.get_or_insert_with(|| Bot::new(g, plan(g, route, 0.9, 1.0).unwrap_or_default(), 0.4));
                bot.drive(&mut self.ctl, &v.limb.map(Vec2::from), dt);
            }
            Mode::Topped if d.bot.take().is_some() => d.route += 1,
            _ => self.ctl.limb = None,
        }
    }
}

/// Where the lifted limb's shoulder or hip is.
pub fn joint_of(v: &View, limb: usize) -> Vec2 {
    joints(v.s.into(), v.h.into())[limb]
}
