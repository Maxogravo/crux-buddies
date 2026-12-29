//! Crux Buddies: a cartoon bouldering game for the couch and the local network.

mod audio;
mod bot;
mod career;
mod draw;
mod input;
mod map;
mod net;
mod profile;
mod scenery;
mod setter;
mod sim;
mod update;

use audio::{Audio, Sfx};
use career::{Career, Climb};
use draw::*;
use gilrs::Button;
use input::{joint_of, Device, Local, Pads, Taps};
use macroquad::prelude::*;
use map::{practice, Gym, GYM, LENGTHS, MAPS, MAX_GRADE, ROUTES};
use net::{Client, Finder, Lost, Server, Spec, View, DANGLING, MAX_LOCAL, PORT};
use profile::{Profile, BIOS, BIO_LEN, EXTRAS, HAIRS, NAMES, NAME_LEN};
use sim::{leap_cost, leap_path, leap_velocity, hold_point, holdable, length, snap_hold, steady, Mode};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::OnceLock;
use update::Version;

/// Joining menu state.
struct Joining {
    finder: Option<Finder>,
    ip: String,
}

/// The update pop-up's state.
struct Updating {
    version: Version,
    /// Seconds since the pop-up appeared.
    age: f32,
    job: Option<Receiver<Result<PathBuf, String>>>,
    problem: Option<String>,
}

/// Set when the game should start again, as the file named here, once its window has closed.
static RESTART: OnceLock<PathBuf> = OnceLock::new();

/// `App::sel` when the title screen's avatar is chosen rather than a button.
const AVATAR: usize = usize::MAX;
/// Seconds of celebration between topping out and the overview card.
const CARD_DELAY: f32 = 1.2;

enum Screen {
    Title,
    /// A newer version is out.
    Update(Updating),
    Coop,
    /// Choosing a map, either to host on the LAN or to play solo.
    Maps { lan: bool },
    /// Choosing how hard an outdoor map's route should be.
    Grade { lan: bool, map: usize },
    Join(Joining),
    Settings,
    Help,
    Profile,
    Editor,
    Game(Box<Game>),
}

struct Game {
    client: Client,
    /// Present when this computer is the host. Declared after `client` so we say goodbye first.
    server: Option<Server>,
    lan: bool,
    /// Hosting a map whose route is generated.
    outdoors: bool,
    locals: Vec<Local>,
    seen: Vec<View>,
    smooth: Vec<View>,
    waiting: [f32; MAX_LOCAL],
    /// The climb each seat just finished, and how long ago, until its overview is closed.
    cards: [Option<(Climb, f32)>; MAX_LOCAL],
    paused: bool,
    editing: bool,
    since_send: f32,
    cleared: bool,
    banner: f32,
    ip: Option<String>,
}

/// Everything a menu needs to know about this frame's presses.
struct Nav {
    step: i32,
    side: i32,
    ok: Option<Device>,
    back: bool,
    mouse: Vec2,
    moved: bool,
    click: bool,
}

struct App {
    art: Art,
    audio: Audio,
    pads: Pads,
    fx: Fx,
    /// One climber per couch seat, saved at `save_to`.
    profiles: Vec<Profile>,
    save_to: Option<PathBuf>,
    /// Finished climbs, saved next to the profiles.
    career: Career,
    /// Which page of the career the profile shows; 0 has the newest climbs.
    page: usize,
    /// Whose profile the profile page and the editor show.
    who: usize,
    /// When Backspace next repeats.
    erase_at: f64,
    sel: usize,
    toast: (String, f32),
    /// The grade and length last chosen, and the example route the menus show for them.
    grade: u8,
    length: usize,
    preview: Option<(Spec, Gym)>,
    last_mouse: Vec2,
    t: f32,
    u: f32,
}

fn lerp_view(a: &mut View, b: &View, k: f32) {
    let jump = Vec2::from(a.s).distance(Vec2::from(b.s)) > 1.5;
    let k = if jump { 1.0 } else { k };
    let mix = |x: &mut [f32; 2], y: [f32; 2]| *x = Vec2::from(*x).lerp(Vec2::from(y), k).into();
    let (mut s, mut h, mut limb) = (a.s, a.h, a.limb);
    mix(&mut s, b.s);
    mix(&mut h, b.h);
    for i in 0..4 {
        mix(&mut limb[i], b.limb[i]);
    }
    *a = View { s, h, limb, ..b.clone() };
}

impl Game {
    fn new(server: Option<Server>, client: Client, lan: bool, devices: &[Device]) -> Self {
        Game {
            client,
            server,
            lan,
            outdoors: false,
            locals: devices.iter().enumerate().map(|(i, d)| Local::new(i as u8, *d)).collect(),
            seen: vec![],
            smooth: vec![],
            waiting: [0.0; MAX_LOCAL],
            cards: [None; MAX_LOCAL],
            paused: false,
            editing: false,
            since_send: 1.0,
            cleared: false,
            banner: 0.0,
            ip: net::lan_ip(),
        }
    }

    fn host(lan: bool, name: &str, devices: &[Device], spec: Spec) -> Result<Self, String> {
        let server = Server::start(lan, name, spec).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                "A GAME IS ALREADY HOSTED ON THIS COMPUTER".to_string()
            } else {
                format!("COULD NOT START: {e}").to_uppercase()
            }
        })?;
        let client = Client::connect(server.local()).map_err(|e| e.to_string().to_uppercase())?;
        Ok(Game { outdoors: spec.map != GYM, ..Game::new(Some(server), client, lan, devices) })
    }

    /// The overview a seat is looking at, once the celebration is over.
    fn card(&self, slot: u8) -> Option<(Climb, f32)> {
        self.cards[slot as usize].filter(|c| c.1 > CARD_DELAY)
    }

    fn id_of(&self, slot: u8) -> Option<u8> {
        self.client.snap.as_ref()?.you[slot as usize]
    }

    fn view_of(&self, slot: u8) -> Option<&View> {
        let id = self.id_of(slot)?;
        self.smooth.iter().find(|v| v.id == id)
    }

    /// One screen rectangle per local player.
    fn layout(&self) -> Vec<Rect> {
        let (w, h) = (screen_width(), screen_height());
        match self.locals.len() {
            0 | 1 => vec![Rect::new(0.0, 0.0, w, h)],
            2 if w >= h => vec![Rect::new(0.0, 0.0, w * 0.5, h), Rect::new(w * 0.5, 0.0, w * 0.5, h)],
            2 => vec![Rect::new(0.0, 0.0, w, h * 0.5), Rect::new(0.0, h * 0.5, w, h * 0.5)],
            n => (0..n)
                .map(|i| Rect::new((i % 2) as f32 * w * 0.5, (i / 2) as f32 * h * 0.5, w * 0.5, h * 0.5))
                .collect(),
        }
    }
}

impl App {
    fn say(&mut self, s: impl Into<String>) {
        self.toast = (s.into(), 4.0);
    }

    fn nav(&mut self) -> Nav {
        let mouse = Vec2::from(mouse_position());
        let moved = mouse.distance(self.last_mouse) > 0.5;
        self.last_mouse = mouse;
        let mut n = Nav { step: 0, side: 0, ok: None, back: is_key_pressed(KeyCode::Escape), mouse, moved, click: false };
        n.step += is_key_pressed(KeyCode::Down) as i32 - is_key_pressed(KeyCode::Up) as i32;
        n.side += is_key_pressed(KeyCode::Right) as i32 - is_key_pressed(KeyCode::Left) as i32;
        if is_key_pressed(KeyCode::Enter) {
            n.ok = Some(Device::Mouse);
        }
        if is_mouse_button_pressed(MouseButton::Left) {
            n.click = true;
        }
        for (id, b) in &self.pads.pressed {
            match b {
                Button::DPadDown => n.step += 1,
                Button::DPadUp => n.step -= 1,
                Button::DPadRight => n.side += 1,
                Button::DPadLeft => n.side -= 1,
                Button::South | Button::Start => n.ok = Some(Device::Pad(*id)),
                Button::East => n.back = true,
                _ => {}
            }
        }
        n
    }

    /// Draws a centred column of buttons; returns the chosen one and who chose it.
    fn menu(&mut self, nav: &Nav, items: &[String], top: f32, width: f32) -> Option<(usize, Device)> {
        self.menu_at(nav, items, screen_width() * 0.5, top, width)
    }

    fn menu_at(&mut self, nav: &Nav, items: &[String], centre: f32, top: f32, width: f32) -> Option<(usize, Device)> {
        let u = self.u;
        let (h, gap) = (58.0 * u, 17.0 * u);
        let n = items.len();
        if self.sel != AVATAR {
            self.sel = self.sel.min(n - 1);
        }
        if nav.step != 0 {
            self.sel = (self.sel as i32 + nav.step).rem_euclid(n as i32) as usize;
            self.audio.play(Sfx::Click, 0.5);
        }
        let mut chosen = nav.ok.map(|d| (self.sel, d));
        for (i, label) in items.iter().enumerate() {
            let mut r = Rect::new(centre - width * 0.5, top + i as f32 * (h + gap), width, h);
            let hover = r.contains(nav.mouse);
            if hover && nav.moved {
                self.sel = i;
            }
            if hover && nav.click {
                self.sel = i;
                chosen = Some((i, Device::Mouse));
            }
            let on = self.sel == i;
            if on {
                r.y -= 3.0 * u;
            }
            panel(r, 18.0 * u, 4.0 * u, if on { hex(0xFFD23F) } else { CREAM });
            self.art.text(label, r.x + r.w * 0.5, r.y + r.h * 0.5, 25.0 * u, 0.5, INK, None);
        }
        if chosen.is_some() {
            self.audio.play(Sfx::Click, 0.8);
        }
        chosen
    }

    fn backdrop(&self) {
        let (w, h) = (screen_width(), screen_height());
        let x = 17.0 + (self.t * 0.07).sin() * 11.0;
        let cam = Cam::new(Rect::new(0.0, 0.0, w, h), vec2(x, 0.0), 1.0, practice());
        scene(&self.art, &cam, practice(), self.t);
        holds(&self.art, &cam, practice(), None, None, self.t);
        draw_rectangle(0.0, 0.0, w, h, alpha(INK, 0.35));
    }

    /// Types into `text`; returns true if it changed.
    fn typing(erase_at: &mut f64, text: &mut String, max: usize, upper: bool, ok: impl Fn(char) -> bool) {
        while let Some(c) = get_char_pressed() {
            if ok(c) && text.chars().count() < max {
                text.push(if upper { c.to_ascii_uppercase() } else { c });
            }
        }
        if is_key_pressed(KeyCode::Backspace) {
            text.pop();
            *erase_at = get_time() + 0.4;
        } else if is_key_down(KeyCode::Backspace) && get_time() > *erase_at {
            text.pop();
            *erase_at = get_time() + 0.05;
        }
    }

    fn save_profiles(&mut self) {
        for p in &mut self.profiles {
            *p = p.clean();
        }
        if self.save_to.as_ref().is_some_and(|path| profile::save(path, &self.profiles).is_err()) {
            self.say("COULD NOT SAVE YOUR CLIMBERS");
        }
    }

    /// Adds a finished climb to a seat's career.
    fn record(&mut self, seat: usize, climb: Climb) {
        self.career[seat].push(climb);
        let file = self.save_to.as_ref().map(|p| p.with_file_name("career.txt"));
        if file.is_some_and(|f| career::append(&f, seat, climb).is_err()) {
            self.say("COULD NOT SAVE YOUR CAREER");
        }
    }

    /// A labelled row with an arrow at each end. Returns the middle of the space between the
    /// arrows, and -1 or 1 if one was clicked.
    fn arrow_row(&self, nav: &Nav, r: Rect, label: &str, on: bool) -> (f32, i32) {
        let u = self.u;
        round_rect(r, 13.0 * u, if on { hex(0xFFD23F) } else { hex(0xFFE7B0) });
        let mid = r.y + r.h * 0.5;
        self.art.text(label, r.x + 16.0 * u, mid, 20.0 * u, 0.0, hex(0xC4472F), None);
        let (left, right) = (r.x + 190.0 * u, r.x + r.w - 26.0 * u);
        let mut change = 0;
        for (x, dir) in [(left, -1), (right, 1)] {
            let tip = 9.0 * u * dir as f32;
            draw_triangle(vec2(x + tip, mid), vec2(x - tip, mid - 11.0 * u), vec2(x - tip, mid + 11.0 * u), INK);
            if r.contains(nav.mouse) && nav.click && (nav.mouse.x - x).abs() < 28.0 * u {
                change += dir;
            }
        }
        ((left + right) * 0.5, change)
    }

    /// What the first three rows of the profile page and the editor say: player, name, bio.
    fn who_row(&self, row: usize, on: bool) -> (String, f32) {
        let blink = if !on { "" } else if (self.t * 2.0).fract() < 0.5 { "_" } else { " " };
        let p = &self.profiles[self.who];
        match row {
            0 => (format!("PLAYER {}", self.who + 1), 22.0),
            1 => (format!("{}{blink}", p.name), 24.0),
            _ => (format!("{}{blink}", p.bio), 20.0),
        }
    }

    /// Typing and arrow presses for those same three rows.
    fn edit_who(&mut self, change: i32) {
        // Always read typing, so keys pressed on other rows don't pile up.
        let p = &mut self.profiles[self.who];
        let mut scrap = String::new();
        let (text, max) = match self.sel {
            1 => (&mut p.name, NAME_LEN),
            2 => (&mut p.bio, BIO_LEN),
            _ => (&mut scrap, BIO_LEN),
        };
        let upper = self.sel == 1;
        Self::typing(&mut self.erase_at, text, max, upper, |c| c.is_ascii_graphic() || c == ' ');
        if change == 0 {
            return;
        }
        let preset = |text: &mut String, list: &[&str]| {
            let at = list.iter().position(|s| s == text);
            let next = at.map_or(0, |i| (i as i32 + change).rem_euclid(list.len() as i32) as usize);
            *text = list[next].into();
        };
        match self.sel {
            0 => self.who = (self.who as i32 + change).rem_euclid(MAX_LOCAL as i32) as usize,
            1 => preset(&mut p.name, &NAMES),
            2 => preset(&mut p.bio, &BIOS),
            _ => {}
        }
    }

    /// A climber standing still at x = 1, for portraits.
    fn model(&self, p: &Profile, facing: f32) -> View {
        let mut model = sim::Player::new(practice(), 0, p.clone(), Default::default());
        for v in [&mut model.s, &mut model.h].into_iter().chain(&mut model.limb) {
            v.x -= 1.0;
        }
        model.facing = facing;
        let mut view = View::of(&model);
        for hand in 0..2 {
            view.limb[hand][1] += (self.t * 2.2).sin() * 0.015;
        }
        view
    }

    /// A live preview of the climber being edited, with their name and bio.
    fn portrait(&self, card: Rect, mouse: Vec2) {
        let u = self.u;
        panel(card, 20.0 * u, 4.0 * u, hex(0x7ED0D6));
        let p = self.profiles[self.who].clean();
        let stand = card.h - 196.0 * u;
        let floor = Rect::new(card.x, card.y + stand, card.w, 40.0 * u);
        draw_rectangle(floor.x, floor.y, floor.w, floor.h, hex(0x3C6FD1));
        draw_rectangle(floor.x, floor.y, floor.w, 4.0 * u, INK);
        let k = (stand / 2.15).min(200.0 * u); // room for the tallest hair
        let view = self.model(&p, if mouse.x < card.x + card.w * 0.5 { -1.0 } else { 1.0 });
        let cam = Cam { rect: Rect::new(card.x, card.y, card.w, stand + 6.0 * u + FLOOR_SHOWN * k), x: 0.0, y: 0.0, k };
        climber(&cam, &view, self.t);
        let mid = card.x + card.w * 0.5;
        self.art.text(&p.name, mid, floor.y + 72.0 * u, 36.0 * u, 0.5, shade(tag_color(&p.look), 1.1), Some(INK));
        for (i, line) in two_lines(&p.bio).iter().enumerate() {
            self.art.text(line, mid, floor.y + (118.0 + i as f32 * 28.0) * u, 20.0 * u, 0.5, INK, None);
        }
    }

    /// The first player's face in the corner of the title screen. True when clicked.
    fn avatar(&mut self, nav: &Nav) -> bool {
        let u = self.u;
        let mut r = Rect::new(screen_width() - 126.0 * u, 26.0 * u, 100.0 * u, 100.0 * u);
        let hover = r.contains(nav.mouse);
        if hover && (nav.moved || nav.click) {
            self.sel = AVATAR;
        }
        let on = self.sel == AVATAR;
        if on {
            r.y -= 3.0 * u;
        }
        panel(r, 24.0 * u, 5.0 * u, if on { hex(0xFFD23F) } else { hex(0x7ED0D6) });
        let p = self.profiles[0].clean();
        let view = self.model(&p, if nav.mouse.x < r.x { -1.0 } else { 1.0 });
        // Close on the face; anything below the frame is cut off.
        let k = 118.0 * u;
        let head = view.s[1] + 0.27;
        let cam = Cam { rect: r, x: view.s[0], y: head + FLOOR_SHOWN - r.h / k * 0.5, k };
        clip(Some(r));
        climber(&cam, &view, self.t);
        clip(None);
        self.art.text(&p.name, r.x + r.w * 0.5, r.y + r.h + 24.0 * u, 20.0 * u, 0.5, CREAM, Some(INK));
        hover && nav.click
    }

    /// Who you are and everything you've climbed.
    fn profile(&mut self) -> Option<Screen> {
        const CAREER: usize = 3;
        const EDIT: usize = 4;
        const BACK: usize = 5;
        const SHOWN: usize = 9;
        self.backdrop();
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        let nav = self.nav();
        if nav.step != 0 {
            self.sel = (self.sel as i32 + nav.step).rem_euclid(BACK as i32 + 1) as usize;
            self.audio.play(Sfx::Click, 0.5);
        }
        let frame = Rect::new(w * 0.5 - 600.0 * u, h * 0.5 - 370.0 * u, 1200.0 * u, 740.0 * u);
        panel(frame, 28.0 * u, 5.0 * u, CREAM);
        self.art.text("YOUR PROFILE", w * 0.5, frame.y + 44.0 * u, 44.0 * u, 0.5, hex(0xFF7F6B), Some(INK));

        let pages = self.career[self.who].len().div_ceil(SHOWN).max(1);
        self.page = self.page.min(pages - 1);
        let mut change = nav.side;
        let (x, wide) = (frame.x + 430.0 * u, 735.0 * u);
        for (i, label) in ["CLIMBER", "NAME", "BIO", "CAREER"].iter().enumerate() {
            let gap = if i == CAREER { 14.0 } else { 0.0 };
            let r = Rect::new(x, frame.y + (88.0 + i as f32 * 53.0 + gap) * u, wide, 43.0 * u);
            if r.contains(nav.mouse) && (nav.moved || nav.click) {
                self.sel = i;
            }
            let on = self.sel == i;
            let (centre, clicked) = self.arrow_row(&nav, r, label, on);
            change += clicked;
            let (words, size) = if i == CAREER {
                let climbs = &self.career[self.who];
                let hardest = climbs.iter().map(|c| c.grade).max();
                let s = if climbs.len() == 1 { "" } else { "S" };
                let best = hardest.map_or(String::new(), |g| format!("   HARDEST V{g}"));
                let at = if pages > 1 { format!("   PAGE {}/{pages}", self.page + 1) } else { String::new() };
                (format!("{} CLIMB{s}{best}{at}", climbs.len()), 20.0)
            } else {
                self.who_row(i, on)
            };
            self.art.text(&words, centre, r.y + r.h * 0.5, size * u, 0.5, INK, None);
        }

        // The career, newest climb first.
        let top = frame.y + 332.0 * u;
        let columns = [16.0, 400.0, 495.0, 600.0].map(|c| x + c * u);
        for (cx, s) in columns.iter().zip(["SETTING", "LEVEL", "LENGTH", "TIME"]) {
            self.art.text(s, *cx, top, 18.0 * u, 0.0, hex(0xC4472F), None);
        }
        let climbs = &self.career[self.who];
        for (i, c) in climbs.iter().rev().skip(self.page * SHOWN).take(SHOWN).enumerate() {
            let y = top + (34.0 + i as f32 * 36.0) * u;
            if i % 2 == 0 {
                round_rect(Rect::new(x, y - 17.0 * u, wide, 34.0 * u), 9.0 * u, hex(0xFFEDC4));
            }
            let place = c.problem().map_or(c.setting().to_string(), |p| format!("{}: {p}", c.setting()));
            let time = c.time() + if c.flash { "  FLASH" } else { "" };
            for (cx, s) in columns.iter().zip([place, format!("V{}", c.grade), c.length(), time]) {
                self.art.text(&s, *cx, y, 19.0 * u, 0.0, INK, None);
            }
        }
        if climbs.is_empty() {
            let mid = x + wide * 0.5;
            self.art.text("NO CLIMBS YET", mid, top + 130.0 * u, 28.0 * u, 0.5, INK, None);
            self.art.text("REACH THE TOP OF A ROUTE AND IT SHOWS UP HERE", mid, top + 168.0 * u, 19.0 * u, 0.5, INK, None);
        }

        let left = frame.x + 34.0 * u;
        self.portrait(Rect::new(left, frame.y + 88.0 * u, 360.0 * u, 490.0 * u), nav.mouse);
        let mut pick = nav.ok.map(|_| self.sel);
        for (i, label, y) in [(EDIT, "EDIT CHARACTER", 598.0), (BACK, "BACK", 664.0)] {
            let r = Rect::new(left, frame.y + y * u, 360.0 * u, 50.0 * u);
            let hover = r.contains(nav.mouse);
            if hover && (nav.moved || nav.click) {
                self.sel = i;
            }
            if hover && nav.click {
                pick = Some(i);
            }
            panel(r, 15.0 * u, 4.0 * u, if self.sel == i { hex(0xFFD23F) } else { WHITE });
            self.art.text(label, r.x + r.w * 0.5, r.y + r.h * 0.5, 23.0 * u, 0.5, INK, None);
        }

        let was = (self.who, self.page);
        self.edit_who(change);
        let turn = if self.sel == CAREER { change } else { 0 };
        self.page = (self.page as i32 + turn).clamp(0, pages as i32 - 1) as usize;
        if self.who != was.0 {
            self.page = 0;
        }
        if (change != 0 && self.sel < CAREER) || self.page != was.1 {
            self.audio.play(Sfx::Click, 0.6);
        }

        let next = match pick {
            _ if nav.back => Screen::Title,
            Some(BACK) => Screen::Title,
            Some(EDIT) => Screen::Editor,
            _ => return None,
        };
        self.audio.play(Sfx::Click, 0.8);
        self.save_profiles();
        if matches!(next, Screen::Editor) {
            self.open_editor(self.who);
        }
        Some(next)
    }

    fn open_editor(&mut self, who: usize) {
        while get_char_pressed().is_some() {} // forget keys typed during play
        self.who = who;
        self.sel = 1;
    }

    /// The climber editor. Returns true when finished.
    fn editor(&mut self) -> bool {
        const ROWS: [&str; 12] = [
            "CLIMBER", "NAME", "BIO", "SKIN", "HAIR", "HAIR COLOUR", "FACE", "SHIRT", "TROUSERS", "SHOES", "SURPRISE ME", "DONE",
        ];
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        let nav = self.nav();
        if nav.step != 0 {
            self.sel = (self.sel as i32 + nav.step).rem_euclid(ROWS.len() as i32) as usize;
            self.audio.play(Sfx::Click, 0.5);
        }
        let frame = Rect::new(w * 0.5 - 600.0 * u, h * 0.5 - 370.0 * u, 1200.0 * u, 740.0 * u);
        panel(frame, 28.0 * u, 5.0 * u, CREAM);
        self.art.text("YOUR CLIMBER", w * 0.5, frame.y + 44.0 * u, 44.0 * u, 0.5, hex(0xFF7F6B), Some(INK));

        let mut change = nav.side;
        let mut done = nav.back;
        let mut surprise = false;
        for (i, label) in ROWS.iter().enumerate() {
            let r = Rect::new(frame.x + 430.0 * u, frame.y + (88.0 + i as f32 * 53.0) * u, 735.0 * u, 43.0 * u);
            let hover = r.contains(nav.mouse);
            if hover && (nav.moved || nav.click) {
                self.sel = i;
            }
            let on = self.sel == i;
            let pressed = (hover && nav.click) || (on && nav.ok.is_some());
            if i >= 10 {
                panel(r, 13.0 * u, 3.0 * u, if on { hex(0xFFD23F) } else { WHITE });
                self.art.text(label, r.x + r.w * 0.5, r.y + r.h * 0.5, 22.0 * u, 0.5, INK, None);
                surprise |= i == 10 && pressed;
                done |= i == 11 && pressed;
                continue;
            }
            let (centre, clicked) = self.arrow_row(&nav, r, label, on);
            change += clicked;
            let mid = r.y + r.h * 0.5;
            let p = &self.profiles[self.who];
            let swatch = |table: &[Color], n: u8| {
                let c = table[n as usize % table.len()];
                panel(Rect::new(centre - 90.0 * u, mid - 12.0 * u, 180.0 * u, 24.0 * u), 12.0 * u, 3.0 * u, c);
            };
            let words = |s: &str, size: f32| self.art.text(s, centre, mid, size * u, 0.5, INK, None);
            let l = &p.look;
            match i {
                0..=2 => {
                    let (s, size) = self.who_row(i, on);
                    words(&s, size);
                }
                3 => swatch(&SKINS, l.skin),
                4 => words(HAIRS[l.hair as usize % HAIRS.len()], 22.0),
                5 => swatch(&HAIR, l.hair_color),
                6 => words(EXTRAS[l.extra as usize % EXTRAS.len()], 22.0),
                7 => swatch(&CLOTHES, l.shirt),
                8 => swatch(&CLOTHES, l.pants),
                _ => swatch(&CLOTHES, l.shoes),
            }
        }

        self.edit_who(change);
        if change != 0 {
            let turn = |n: &mut u8, len: usize| *n = (*n as i32 + change).rem_euclid(len as i32) as u8;
            let l = &mut self.profiles[self.who].look;
            match self.sel {
                3 => turn(&mut l.skin, SKINS.len()),
                4 => turn(&mut l.hair, HAIRS.len()),
                5 => turn(&mut l.hair_color, HAIR.len()),
                6 => turn(&mut l.extra, EXTRAS.len()),
                7 => turn(&mut l.shirt, CLOTHES.len()),
                8 => turn(&mut l.pants, CLOTHES.len()),
                9 => turn(&mut l.shoes, CLOTHES.len()),
                _ => {}
            }
            self.audio.play(Sfx::Click, 0.6);
        }
        if surprise {
            self.profiles[self.who].look = profile::Look::random();
            self.audio.play(Sfx::Cheer, 0.6);
        }

        self.portrait(Rect::new(frame.x + 34.0 * u, frame.y + 88.0 * u, 360.0 * u, 626.0 * u), nav.mouse);
        if done {
            self.audio.play(Sfx::Click, 0.8);
            self.save_profiles();
        }
        done
    }

    fn title(&mut self) -> Option<Screen> {
        self.backdrop();
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        let wob = (self.t * 1.8).sin() * 5.0 * u;
        for (i, (word, dy)) in [("CRUX", 0.0), ("BUDDIES", 96.0)].iter().enumerate() {
            let y = h * 0.5 - 318.0 * u + dy * u + if i == 0 { wob } else { -wob * 0.5 };
            let c = if i == 0 { hex(0xFFD23F) } else { hex(0xFF7F6B) };
            self.art.text(word, w * 0.5, y, 104.0 * u, 0.5, c, Some(INK));
        }
        let mut nav = self.nav();
        let items = ["SOLO", "CO-OP", "SETTINGS", "QUIT"].map(String::from);
        // The avatar sits above the first button, and to the right of them all.
        let was = self.sel;
        if self.sel == AVATAR && (nav.step != 0 || nav.side < 0) {
            self.sel = if nav.step < 0 { items.len() - 1 } else { 0 };
        } else if self.sel != AVATAR && (nav.side > 0 || (self.sel == 0 && nav.step < 0)) {
            self.sel = AVATAR;
        }
        if self.sel != was {
            nav.step = 0;
            self.audio.play(Sfx::Click, 0.5);
        }
        let clicked = self.avatar(&nav);
        let pick = self.menu(&nav, &items, h * 0.5 - 90.0 * u, 430.0 * u);
        let foot = "MOUSE, KEYBOARD, TOUCH OR GAMEPAD";
        self.art.text(foot, w * 0.5, h - 26.0 * u, 18.0 * u, 0.5, CREAM, Some(INK));
        if clicked {
            self.audio.play(Sfx::Click, 0.8);
        }
        match if clicked { AVATAR } else { pick?.0 } {
            AVATAR => {
                (self.who, self.page) = (0, 0);
                Some(Screen::Profile)
            }
            0 => Some(Screen::Maps { lan: false }),
            1 => Some(Screen::Coop),
            2 => Some(Screen::Settings),
            _ => std::process::exit(0),
        }
    }

    /// A headed page of buttons ending in BACK. Returns the choice; Escape counts as BACK.
    fn submenu(&mut self, heading: &str, items: &[&str]) -> Option<usize> {
        self.backdrop();
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        self.art.text(heading, w * 0.5, h * 0.5 - 220.0 * u, 58.0 * u, 0.5, hex(0xFFD23F), Some(INK));
        let nav = self.nav();
        let mut items: Vec<String> = items.iter().map(|s| s.to_string()).collect();
        items.push("BACK".into());
        let pick = self.menu(&nav, &items, h * 0.5 - 130.0 * u, 430.0 * u);
        if nav.back {
            return Some(items.len() - 1);
        }
        pick.map(|p| p.0)
    }

    fn coop(&mut self) -> Option<Screen> {
        match self.submenu("CO-OP", &["HOST", "JOIN"])? {
            0 => Some(Screen::Maps { lan: true }),
            1 => {
                while get_char_pressed().is_some() {}
                let finder = Finder::new(PORT).ok();
                Some(Screen::Join(Joining { finder, ip: String::new() }))
            }
            _ => Some(Screen::Title),
        }
    }

    fn settings(&mut self) -> Option<Screen> {
        match self.submenu("SETTINGS", &["HOW TO PLAY", self.sound_label()])? {
            0 => Some(Screen::Help),
            1 => {
                self.audio.muted = !self.audio.muted;
                None
            }
            _ => Some(Screen::Title),
        }
    }

    fn sound_label(&self) -> &'static str {
        if self.audio.muted { "SOUND: OFF" } else { "SOUND: ON" }
    }

    /// Offers a newer version, then downloads it. Sets `RESTART` once it's in place.
    fn update(&mut self, up: &mut Updating, dt: f32) -> Option<Screen> {
        self.backdrop();
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        let mut nav = self.nav();
        up.age += dt;
        let r = Rect::new(w * 0.5 - 330.0 * u, h * 0.5 - 200.0 * u, 660.0 * u, 400.0 * u);
        panel(r, 26.0 * u, 5.0 * u, CREAM);
        let line = |s: &str, y: f32, size: f32| self.art.text(s, w * 0.5, r.y + y * u, size * u, 0.5, INK, None);
        self.art.text("UPDATE AVAILABLE", w * 0.5, r.y + 58.0 * u, 46.0 * u, 0.5, hex(0xFF7F6B), Some(INK));

        if let Some(job) = &up.job {
            line(&format!("GETTING VERSION {}{}", up.version, ".".repeat((self.t * 2.0) as usize % 4)), 190.0, 27.0);
            line("THE GAME WILL RESTART BY ITSELF", 240.0, 21.0);
            match job.try_recv() {
                Ok(Ok(exe)) => _ = RESTART.set(exe),
                Ok(Err(e)) => (up.job, up.problem) = (None, Some(e)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => (up.job, up.problem) = (None, Some("THE UPDATE STOPPED".into())),
            }
            return None;
        }
        match &up.problem {
            Some(e) => line(e, 140.0, 22.0),
            None => {
                line(&format!("VERSION {} IS OUT. YOU HAVE {}.", up.version, Version::current()), 125.0, 25.0);
                line("IT DOWNLOADS, THEN THE GAME RESTARTS.", 163.0, 21.0);
            }
        }
        if up.age < 0.5 {
            // A press meant for the title screen shouldn't answer this.
            (nav.ok, nav.click, nav.back) = (None, false, false);
        }
        let go = if up.problem.is_some() { "TRY AGAIN" } else { "UPDATE NOW" };
        let pick = self.menu(&nav, &[go.into(), "LATER".into()], r.y + 220.0 * u, 380.0 * u);
        match pick {
            _ if nav.back => Some(Screen::Title),
            Some((0, _)) => {
                up.job = Some(update::install(up.version));
                None
            }
            Some(_) => Some(Screen::Title),
            None => None,
        }
    }

    /// A live picture of a map in a frame.
    fn picture(&mut self, card: Rect, map: usize) {
        panel(card, 6.0 * self.u, 5.0 * self.u, CREAM);
        let spec = Spec { map, grade: self.grade, length: self.length };
        if map != GYM && self.preview.as_ref().is_none_or(|p| p.0 != spec) {
            self.preview = Some((spec, setter::preview(map, self.grade, self.length)));
        }
        let g = self.preview.as_ref().filter(|_| map != GYM).map_or_else(practice_ref, |p| &p.1);
        let sway = (self.t * 0.25).sin();
        // Along the gym's wall, or up and down the rock.
        let focus = if map == GYM { vec2(g.width * 0.5 + sway * 18.0, 0.0) } else { vec2(map::WILD_X, g.rock * (0.5 - sway * 0.45)) };
        let cam = Cam::new(card, focus, 1.0, g);
        clip(Some(card));
        scene(&self.art, &cam, g, self.t);
        holds(&self.art, &cam, g, None, None, self.t);
        clip(None);
    }

    fn start(&mut self, lan: bool, spec: Spec, dev: Device) -> Option<Screen> {
        match Game::host(lan, &self.profiles[0].name, &[dev], spec) {
            Ok(g) => Some(Screen::Game(Box::new(g))),
            Err(e) => {
                self.say(e);
                None
            }
        }
    }

    /// Pick a map. The gym starts straight away; the others ask for a grade first.
    fn maps(&mut self, lan: bool) -> Option<Screen> {
        self.backdrop();
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        self.art.text("CHOOSE A MAP", w * 0.5, h * 0.5 - 310.0 * u, 58.0 * u, 0.5, hex(0xFFD23F), Some(INK));
        let nav = self.nav();
        let mut items: Vec<String> = MAPS.iter().map(|m| m.0.to_string()).collect();
        items.push("BACK".into());
        let mut pick = self.menu_at(&nav, &items, w * 0.5 - 380.0 * u, h * 0.5 - 215.0 * u, 400.0 * u);
        let shown = self.sel.min(MAPS.len() - 1);
        let card = Rect::new(w * 0.5 - 130.0 * u, h * 0.5 - 215.0 * u, 720.0 * u, 433.0 * u);
        self.picture(card, shown);
        self.art.text(MAPS[shown].1, card.x + card.w * 0.5, h * 0.5 + 256.0 * u, 22.0 * u, 0.5, CREAM, Some(INK));
        if nav.click && card.contains(nav.mouse) {
            pick = Some((shown, Device::Mouse));
        }
        let back = if lan { Screen::Coop } else { Screen::Title };
        if nav.back {
            return Some(back);
        }
        match pick? {
            (GYM, dev) => self.start(lan, Spec::PRACTICE, dev),
            (map, _) if map < MAPS.len() => Some(Screen::Grade { lan, map }),
            _ => Some(back),
        }
    }

    /// Pick V0 to V12; the host then sets a new route of that grade.
    fn grades(&mut self, lan: bool, map: usize) -> Option<Screen> {
        self.backdrop();
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        self.art.text(MAPS[map].0, w * 0.5, h * 0.5 - 330.0 * u, 54.0 * u, 0.5, hex(0xFFD23F), Some(INK));
        self.art.text("HOW HARD, AND HOW FAR?", w * 0.5, h * 0.5 - 277.0 * u, 26.0 * u, 0.5, CREAM, Some(INK));
        self.picture(Rect::new(w * 0.5 - 330.0 * u, h * 0.5 - 245.0 * u, 660.0 * u, 296.0 * u), map);
        let feel = match self.grade {
            0 | 1 => "BIG FRIENDLY JUGS",
            2..=4 => "SMALLER EDGES, LONGER MOVES",
            5..=7 => "PINCHES AND SLOPERS. PLAN YOUR RESTS",
            8..=10 => "STEEP AND SLIPPERY",
            _ => "TINY CRIMPS. GOOD LUCK",
        };
        let line = format!("{feel}.  EVERY GAME SETS A NEW ROUTE");
        self.art.text(&line, w * 0.5, h * 0.5 + 77.0 * u, 20.0 * u, 0.5, CREAM, Some(INK));

        // Three rows: grade, length, then CLIMB and BACK. Up and down pick a row, left and right
        // move along it. Enter starts from anywhere but BACK.
        const CLIMB: usize = 2;
        const BACK: usize = 3;
        let nav = self.nav();
        let was = (self.sel, self.grade, self.length);
        if nav.step != 0 {
            self.sel = (self.sel.min(CLIMB) as i32 + nav.step).rem_euclid(3) as usize;
        }
        let along = |at: usize, max: usize| (at as i32 + nav.side).clamp(0, max as i32) as usize;
        match self.sel {
            0 => self.grade = along(self.grade as usize, MAX_GRADE as usize) as u8,
            1 => self.length = along(self.length, LENGTHS.len() - 1),
            _ => self.sel = along(self.sel - CLIMB, 1) + CLIMB,
        }
        let mut pick = nav.ok.map(|d| (self.sel, d));

        let grades: Vec<String> = (0..=MAX_GRADE).map(|g| format!("V{g}")).collect();
        if let Some(i) = self.chips(&nav, &grades, self.grade as usize, self.sel == 0, 105.0, 70.0) {
            (self.sel, self.grade) = (0, i as u8);
        }
        let lengths: Vec<String> = LENGTHS.iter().map(|l| format!("{}  {:.0} M", l.0, l.1)).collect();
        if let Some(i) = self.chips(&nav, &lengths, self.length, self.sel == 1, 187.0, 200.0) {
            (self.sel, self.length) = (1, i);
        }
        if was != (self.sel, self.grade, self.length) {
            self.audio.play(Sfx::Click, 0.5);
        }
        let last = [format!("CLIMB V{}", self.grade), "BACK".into()];
        let back = (self.sel == BACK) as usize;
        if let Some(i) = self.chips(&nav, &last, back, self.sel >= CLIMB, 279.0, 270.0) {
            pick = Some((CLIMB + i, Device::Mouse));
        }
        if nav.back {
            return Some(Screen::Maps { lan });
        }
        match pick? {
            (BACK, _) => Some(Screen::Maps { lan }),
            (_, dev) => self.start(lan, Spec { map, grade: self.grade, length: self.length }, dev),
        }
    }

    /// A row of buttons, `top` below the middle of the screen. The chosen one stands out, more so
    /// while the row is `active`. Returns the one clicked.
    fn chips(&self, nav: &Nav, labels: &[String], chosen: usize, active: bool, top: f32, wide: f32) -> Option<usize> {
        let u = self.u;
        let mut clicked = None;
        for (i, label) in labels.iter().enumerate() {
            let x = screen_width() * 0.5 + (i as f32 - (labels.len() - 1) as f32 * 0.5) * (wide + 14.0) * u;
            let mut r = Rect::new(x - wide * 0.5 * u, screen_height() * 0.5 + top * u, wide * u, 54.0 * u);
            if nav.click && r.contains(nav.mouse) {
                clicked = Some(i);
            }
            let on = chosen == i;
            if on && active {
                r.y -= 5.0 * u;
            }
            let fill = if on && active { hex(0xFFD23F) } else if on && top < 250.0 { hex(0xFFE7A0) } else { CREAM };
            panel(r, 16.0 * u, 4.0 * u, fill);
            self.art.text(label, x, r.y + r.h * 0.5, 24.0 * u, 0.5, INK, None);
        }
        clicked
    }

    fn join(&mut self, j: &mut Joining) -> Option<Screen> {
        self.backdrop();
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        self.art.text("JOIN A LAN GAME", w * 0.5, h * 0.5 - 310.0 * u, 58.0 * u, 0.5, hex(0xFFD23F), Some(INK));
        if let Some(f) = &mut j.finder {
            f.poll();
        }
        Self::typing(&mut self.erase_at, &mut j.ip, 21, false, |c| c.is_ascii_digit() || c == '.' || c == ':');
        let found: Vec<_> = j.finder.iter().flat_map(|f| f.found.iter().take(4).cloned()).collect();
        let mut items: Vec<String> = found
            .iter()
            .map(|f| {
                if f.compatible {
                    format!("{}'S GYM   {}/{}", f.name, f.players, sim::MAX_PLAYERS)
                } else {
                    format!("{} (DIFFERENT VERSION)", f.addr.ip())
                }
            })
            .collect();
        let cursor = if (self.t * 2.0).fract() < 0.5 { "_" } else { " " };
        items.push(if j.ip.is_empty() { format!("OR TYPE THE HOST'S IP{cursor}") } else { format!("IP: {}{cursor}", j.ip) });
        items.push("BACK".into());
        let dots = ".".repeat((self.t * 2.0) as usize % 4);
        let msg = if found.is_empty() { format!("LOOKING FOR GAMES{dots}") } else { "PICK A GYM".into() };
        self.art.text(&msg, w * 0.5, h * 0.5 - 235.0 * u, 26.0 * u, 0.5, CREAM, Some(INK));
        let nav = self.nav();
        let pick = self.menu(&nav, &items, h * 0.5 - 185.0 * u, 560.0 * u);
        if nav.back {
            return Some(Screen::Coop);
        }
        let (i, dev) = pick?;
        let addr = if i < found.len() {
            if !found[i].compatible {
                self.say("THAT GAME IS A DIFFERENT VERSION");
                return None;
            }
            found[i].addr
        } else if i == found.len() {
            match net::parse_addr(&j.ip) {
                Some(a) => a,
                None => {
                    self.say("TYPE AN IP LIKE 192.168.1.20");
                    return None;
                }
            }
        } else {
            return Some(Screen::Coop);
        };
        match Client::connect(addr) {
            Ok(c) => Some(Screen::Game(Box::new(Game::new(None, c, true, &[dev])))),
            Err(_) => {
                self.say("COULD NOT REACH THAT ADDRESS");
                None
            }
        }
    }

    fn help(&mut self) -> Option<Screen> {
        self.backdrop();
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        let r = Rect::new(w * 0.5 - 480.0 * u, h * 0.5 - 340.0 * u, 960.0 * u, 590.0 * u);
        panel(r, 26.0 * u, 5.0 * u, CREAM);
        self.art.text("HOW TO CLIMB", w * 0.5, r.y + 44.0 * u, 42.0 * u, 0.5, hex(0xFF7F6B), Some(INK));
        let tips = [
            "Walk to a route and grab the START holds.",
            "Drag a limb to a rock of its colour. Or tap its key, move the mouse, click.",
            "Put both hands on the TOP hold to send it. Tiny chips are for feet only.",
            "GRIP drains as you move. Pause with your weight over both feet to win it back.",
            "CHALK adds a little grip for a minute, up to 3 dabs. On the mats it also cheers.",
            "Too far? LEAP: aim, let go, then drag a hand to a rock before you drop.",
        ];
        for (i, s) in tips.iter().enumerate() {
            self.art.text(s, r.x + 40.0 * u, r.y + (98.0 + i as f32 * 33.0) * u, 23.0 * u, 0.0, INK, None);
        }
        let rows: [[&str; 5]; 9] = [
            ["", "MOUSE / TOUCH", "KEYS LEFT", "KEYS RIGHT", "GAMEPAD"],
            ["WALK", "HOLD ON MATS", "A  D", "ARROWS", "LEFT STICK"],
            ["START / LEAP", "TAP / BUTTON", "SPACE", "ENTER", "A"],
            ["HANDS", "DRAG", "Q  E", "U  I", "LB  RB"],
            ["FEET", "DRAG", "A  D", "J  K", "LT  RT"],
            ["AIM", "DRAG", "MOUSE", "ARROWS", "LEFT STICK"],
            ["LET GO", "BUTTON", "S", "L", "B"],
            ["CHALK", "BUTTON", "C", "O", "Y"],
            ["ZOOM", "", "+  -", "+  -", "RIGHT STICK"],
        ];
        for (y, row) in rows.iter().enumerate() {
            let ry = r.y + (312.0 + y as f32 * 30.5) * u;
            if y % 2 == 1 {
                round_rect(Rect::new(r.x + 24.0 * u, ry - 15.0 * u, r.w - 48.0 * u, 30.0 * u), 8.0 * u, hex(0xFFE7B0));
            }
            for (x, cell) in row.iter().enumerate() {
                let cx = r.x + [40.0, 200.0, 410.0, 575.0, 755.0][x] * u;
                let c = if x == 0 || y == 0 { hex(0xC4472F) } else { INK };
                self.art.text(cell, cx, ry, 21.0 * u, 0.0, c, None);
            }
        }
        let nav = self.nav();
        self.sel = 0;
        let pick = self.menu(&nav, &["GOT IT".into()], r.y + r.h + 24.0 * u, 260.0 * u);
        (pick.is_some() || nav.back).then_some(Screen::Settings)
    }

    /// Plays sounds and particles for whatever changed since the last snapshot.
    fn react(&mut self, g: &mut Game) {
        let (Some(snap), Some(gym)) = (&g.client.snap, g.client.gym) else { return };
        for v in &snap.players {
            let mine = snap.you.contains(&Some(v.id));
            let vol = if mine { 0.8 } else { 0.35 };
            if let Some(old) = g.seen.iter().find(|o| o.id == v.id && o.name == v.name) {
                let s = Vec2::from(v.s);
                if v.grabs != old.grabs {
                    self.audio.play(Sfx::Grab, vol);
                    let l = old.active.map_or(0, |l| l as usize);
                    self.fx.chalk(v.limb[l].into(), 7);
                }
                if v.leaps != old.leaps {
                    self.audio.play(Sfx::Miss, vol);
                    self.fx.chalk(s, 14);
                }
                if v.chalks != old.chalks {
                    self.audio.play(Sfx::Grab, vol);
                    self.fx.chalk(Vec2::from(v.h) + vec2(0.1, 0.1), 12);
                }
                if v.misses != old.misses && matches!(v.mode, Mode::Climb | Mode::Leap) {
                    self.audio.play(Sfx::Miss, vol);
                }
                if v.falls != old.falls {
                    self.audio.play(Sfx::Fall, vol);
                    self.fx.shout(s + vec2(0.0, 0.6), "PUMPED!");
                }
                if v.mode == Mode::Dazed && old.mode != Mode::Dazed {
                    self.audio.play(Sfx::Thud, vol);
                    self.fx.chalk(vec2(v.s[0], 0.1), 12);
                }
                if v.tops != old.tops {
                    self.audio.play(Sfx::Top, vol);
                    self.fx.confetti(s + vec2(0.0, 0.5));
                    let flash = v.attempts[v.route as usize] == 1;
                    let word = if flash { "FLASHED" } else { "SENT" };
                    let route = &gym.routes[v.route as usize];
                    self.fx.shout(s + vec2(0.0, 0.75), format!("V{} {word}!", route.grade));
                    let seat = snap.you.iter().position(|id| *id == Some(v.id));
                    let human = |seat: &usize| g.locals.iter().any(|l| l.slot as usize == *seat && l.device != Device::Demo);
                    if let Some(seat) = seat.filter(human) {
                        let metres = gym.holds[route.first + route.count - 1].pos.y;
                        let climb = Climb { map: gym.map, grade: route.grade, metres, secs: v.clock, flash };
                        g.cards[seat] = Some((climb, 0.0));
                        self.record(seat, climb);
                    }
                }
                if v.cheers != old.cheers {
                    self.audio.play(Sfx::Cheer, vol);
                    self.fx.shout(s + vec2(0.0, 0.8), "ALLEZ!");
                }
            }
        }
        g.seen = snap.players.clone();
        let done = snap.board[..gym.routes.len()].iter().all(|t| *t > 0.0);
        if done && !g.cleared {
            // Whoever sent a lone route gets an overview that says as much.
            let mine = g.cards.iter().any(|c| c.is_some());
            g.banner = if gym.map != GYM && mine { 0.0 } else { 6.0 };
            self.audio.play(Sfx::Top, 1.0);
        }
        g.cleared = done;
        g.smooth.retain(|s| snap.players.iter().any(|v| v.id == s.id));
        for v in &snap.players {
            if !g.smooth.iter().any(|s| s.id == v.id) {
                g.smooth.push(v.clone());
            }
        }
    }

    /// `enter_used`: Enter has just closed an overview, so it isn't someone joining.
    fn hot_join(&mut self, g: &mut Game, enter_used: bool) {
        let mut new = vec![];
        if is_key_pressed(KeyCode::Enter) && !enter_used {
            new.push(Device::Keys);
        }
        if is_key_pressed(KeyCode::Space) {
            new.push(Device::Mouse);
        }
        for (id, b) in &self.pads.pressed {
            if matches!(b, Button::South | Button::Start) {
                new.push(Device::Pad(*id));
            }
        }
        for d in new {
            if g.locals.iter().any(|l| l.device == d || l.device == Device::Demo) {
                continue;
            }
            match (0..MAX_LOCAL as u8).find(|s| g.locals.iter().all(|l| l.slot != *s)) {
                Some(slot) => {
                    g.waiting[slot as usize] = 0.0;
                    g.cards[slot as usize] = None;
                    g.locals.push(Local::new(slot, d));
                }
                None => self.say("FOUR PLAYERS PER COMPUTER IS THE MAX"),
            }
        }
    }

    fn game(&mut self, g: &mut Game, dt: f32) -> Option<Screen> {
        if g.client.poll() {
            self.react(g);
        }
        if let Some(why) = g.client.lost {
            self.say(match why {
                Lost::Timeout if g.client.snap.is_none() => "NO GAME ANSWERED AT THAT ADDRESS",
                Lost::Timeout => "LOST THE CONNECTION",
                Lost::HostLeft => "THE HOST CLOSED THE GAME",
                Lost::WrongVersion => "THAT GAME IS A DIFFERENT VERSION",
            });
            return Some(Screen::Title);
        }
        let snap = g.client.snap.clone();
        if let Some(snap) = &snap {
            let k = 1.0 - (-dt * 28.0).exp();
            for s in &mut g.smooth {
                if let Some(v) = snap.players.iter().find(|v| v.id == s.id) {
                    lerp_view(s, v, k);
                }
            }
            // No seat after a second means all eight places are taken.
            for l in &g.locals {
                let w = &mut g.waiting[l.slot as usize];
                *w = if snap.you[l.slot as usize].is_some() { 0.0 } else { *w + dt };
            }
            let waiting = g.waiting;
            let before = g.locals.len();
            g.locals.retain(|l| waiting[l.slot as usize] < 1.0);
            if g.locals.len() < before {
                self.say("THE GAME IS FULL (8 CLIMBERS)");
                if g.locals.is_empty() {
                    return Some(Screen::Title);
                }
            }
        }

        let pad_pause = self.pads.pressed.iter().any(|(id, b)| {
            *b == Button::Start && g.locals.iter().any(|l| l.device == Device::Pad(*id))
        });
        let toggled = !g.editing && (is_key_pressed(KeyCode::Escape) || pad_pause);
        if toggled {
            g.paused = !g.paused;
            self.sel = 0;
        }
        if !g.paused && !toggled {
            // Couch guests can wander off without ending the game.
            let gone: Vec<Device> = self.pads.pressed.iter().filter(|p| p.1 == Button::Select).map(|p| Device::Pad(p.0)).collect();
            let backspace = is_key_pressed(KeyCode::Backspace);
            if g.locals.len() > 1 {
                g.locals.retain(|l| !gone.contains(&l.device) && !(backspace && l.device == Device::Keys));
            }
            let solo = g.locals.iter().all(|l| l.device != Device::Keys);
            let reading = |l: &Local| l.device == Device::Mouse && g.card(l.slot).is_some();
            let enter_used = solo && g.locals.iter().any(reading);
            self.hot_join(g, enter_used);
            for (_, age) in g.cards.iter_mut().flatten() {
                *age += dt;
            }
        }

        let rects = g.layout();
        let gym = g.client.gym.unwrap_or_else(practice);
        let solo_keyboard = g.locals.iter().all(|l| l.device != Device::Keys);
        let mut scenes = vec![];
        for (i, rect) in rects.iter().enumerate().take(g.locals.len()) {
            let (slot, device) = (g.locals[i].slot, g.locals[i].device);
            let view = g.view_of(slot).cloned();
            if let Some(v) = &view {
                let l = &mut g.locals[i];
                let to = Vec2::from(v.s);
                if !g.paused {
                    l.update_zoom(gym, &self.pads, dt);
                }
                let far = l.focus.distance(to) > 8.0;
                l.focus += (to - l.focus) * if far { 1.0 } else { 1.0 - (-dt * 5.0).exp() };
            }
            let cam = Cam::new(*rect, g.locals[i].focus, g.locals[i].zoom, gym);
            let card = g.card(slot);
            let pills = view.as_ref().filter(|_| card.is_none()).map(|v| self.pills(gym, rect, v, device)).unwrap_or_default();
            if let Some((_, age)) = card.filter(|_| !g.paused && !toggled) {
                // A moment's grace, so a press meant for the wall doesn't close it unread.
                if age > CARD_DELAY + 0.3 && self.closes_card(rect, device, solo_keyboard) {
                    g.cards[slot as usize] = None;
                    self.audio.play(Sfx::Click, 0.8);
                }
            }
            if let Some(v) = &view {
                let l = &mut g.locals[i];
                if g.paused || card.is_some() {
                    l.ctl.walk = 0.0;
                } else {
                    let m = Vec2::from(mouse_position());
                    let hit = |n: usize| {
                        device == Device::Mouse
                            && is_mouse_button_pressed(MouseButton::Left)
                            && pills.iter().any(|p| p.0 == n && p.1.contains(m))
                    };
                    let taps = Taps { act: hit(0), drop: hit(1), cheer: hit(2), busy: pills.iter().any(|p| p.1.contains(m)) };
                    l.update(gym, v, &cam, &self.pads, taps, solo_keyboard, dt);
                }
            }
            scenes.push((cam, view, device, slot, pills));
        }

        // Fast screens don't need to flood the network; the game ticks at 60 Hz.
        g.since_send += dt;
        if g.since_send >= 1.0 / 90.0 {
            g.since_send = 0.0;
            let inputs = g.locals.iter().map(|l| (l.slot, l.ctl.clone(), self.profiles[l.slot as usize].clean())).collect();
            g.client.send(inputs);
        }

        for (cam, view, device, slot, pills) in &scenes {
            self.draw_view(g, gym, cam, view.as_ref(), *device, *slot, pills);
            if let Some((climb, _)) = g.card(*slot) {
                self.overview(&cam.rect, &climb, *device);
            }
        }
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        if g.locals.len() > 1 {
            let t = 6.0 * u;
            if g.locals.len() > 2 || w >= h {
                draw_rectangle(w * 0.5 - t * 0.5, 0.0, t, h, INK);
            }
            if g.locals.len() > 2 || w < h {
                draw_rectangle(0.0, h * 0.5 - t * 0.5, w, t, INK);
            }
            if g.locals.len() == 3 {
                draw_rectangle(w * 0.5, h * 0.5, w * 0.5, h * 0.5, INK);
                self.art.text("ROOM FOR ONE MORE", w * 0.75, h * 0.72, 30.0 * u, 0.5, CREAM, None);
                self.art.text("PRESS A OR ENTER TO JOIN", w * 0.75, h * 0.78, 20.0 * u, 0.5, hex(0xFFD23F), None);
            }
        }
        match &snap {
            // A lone route's grade is on its sign and by your name; a badge would only hide holds.
            Some(_) if gym.routes.len() == 1 => {}
            Some(s) => self.board(gym, &s.board, if g.locals.len() > 2 { 0.6 } else { 1.0 }),
            None => {
                draw_rectangle(0.0, 0.0, w, h, INK);
                let setting = g.server.is_some() && g.outdoors;
                let word = if setting { "SETTING A NEW ROUTE..." } else { "CONNECTING..." };
                self.art.text(word, w * 0.5, h * 0.5, 44.0 * u, 0.5, CREAM, Some(INK));
            }
        }
        // The big banner waits for the overviews to be read.
        let reading = g.locals.iter().any(|l| g.cards[l.slot as usize].is_some());
        if !reading {
            g.banner -= dt;
        }
        if g.banner > 0.0 && !reading {
            let s = 74.0 * u * (1.0 + (self.t * 5.0).sin() * 0.04);
            let (title, sub) = if gym.map == GYM {
                ("GYM CLEARED!", "V1 TO V12, ALL SENT".to_string())
            } else {
                ("ROUTE SENT!", format!("V{} ON {}", gym.routes[0].grade, gym.routes[0].name))
            };
            self.art.text(title, w * 0.5, h * 0.4, s, 0.5, hex(0xFFD23F), Some(INK));
            self.art.text(&sub, w * 0.5, h * 0.4 + 70.0 * u, 30.0 * u, 0.5, WHITE, Some(INK));
        }
        if g.editing {
            draw_rectangle(0.0, 0.0, w, h, alpha(INK, 0.8));
            if self.editor() {
                g.editing = false;
                self.sel = 0;
            }
            return None;
        }
        if g.paused {
            return self.pause(g, toggled);
        }
        None
    }

    fn pause(&mut self, g: &mut Game, just_opened: bool) -> Option<Screen> {
        let (w, h, u) = (screen_width(), screen_height(), self.u);
        draw_rectangle(0.0, 0.0, w, h, alpha(INK, 0.8));
        let best: Vec<String> = g.client.snap.iter().zip(g.client.gym)
            .flat_map(|(s, gym)| s.board.iter().zip(&gym.routes))
            .filter(|(t, _)| **t > 0.0)
            .map(|(t, r)| format!("V{} {t:.1}s", r.grade))
            .collect();
        if !best.is_empty() {
            let line = format!("BEST TIMES:  {}", best.join("   "));
            self.art.text(&line, w * 0.5, h * 0.5 + 320.0 * u, 21.0 * u, 0.5, hex(0xFFD23F), Some(INK));
        }
        self.art.text("TAKING A REST", w * 0.5, h * 0.5 - 260.0 * u, 60.0 * u, 0.5, hex(0xFFD23F), Some(INK));
        let mut nav = self.nav();
        if just_opened {
            nav.ok = None; // the Start press that opened the menu
        }
        let items = ["KEEP CLIMBING".into(), "EDIT CLIMBERS".into(), self.sound_label().into(), "FULL SCREEN (F11)".into(), "LEAVE".into()];
        let pick = self.menu(&nav, &items, h * 0.5 - 195.0 * u, 400.0 * u);
        let lines = [
            match (&g.server, g.lan, &g.ip) {
                (Some(_), true, Some(ip)) => format!("FRIENDS CAN JOIN AT {ip}"),
                (Some(_), true, None) => "NO NETWORK FOUND: CONNECT TO WI-FI FOR LAN PLAY".into(),
                (Some(_), false, _) => "SOLO GAME. PICK CO-OP, THEN HOST TO PLAY ACROSS COMPUTERS".into(),
                _ => "PLAYING ON A FRIEND'S COMPUTER".into(),
            },
            "COUCH: PRESS A ON A GAMEPAD OR ENTER ON THE KEYBOARD TO JOIN".into(),
            "LEAVE THE COUCH: SELECT ON A GAMEPAD OR BACKSPACE".into(),
        ];
        for (i, s) in lines.iter().enumerate() {
            self.art.text(s, w * 0.5, h * 0.5 + (205.0 + i as f32 * 34.0) * u, 21.0 * u, 0.5, CREAM, Some(INK));
        }
        if nav.back && !just_opened {
            g.paused = false;
        }
        match pick {
            Some((0, _)) => g.paused = false,
            Some((1, d)) => {
                let slot = g.locals.iter().find(|l| l.device == d).map_or(0, |l| l.slot);
                self.open_editor(slot as usize);
                g.editing = true;
            }
            Some((2, _)) => self.audio.muted = !self.audio.muted,
            Some((3, _)) => toggle_fullscreen(),
            Some((4, _)) => return Some(Screen::Title),
            _ => {}
        }
        None
    }

    /// Where a view's overview card goes, and the button on it.
    fn card_spots(rect: &Rect) -> (Rect, Rect) {
        let u = view_unit(rect);
        let card = Rect::new(rect.x + rect.w * 0.5 - 200.0 * u, rect.y + rect.h * 0.5 - 190.0 * u, 400.0 * u, 380.0 * u);
        (card, Rect::new(card.x + 60.0 * u, card.y + 312.0 * u, 280.0 * u, 46.0 * u))
    }

    fn closes_card(&self, rect: &Rect, d: Device, solo_keyboard: bool) -> bool {
        let enter = is_key_pressed(KeyCode::Enter);
        match d {
            Device::Mouse => {
                let on_button = Self::card_spots(rect).1.contains(mouse_position().into());
                let click = on_button && is_mouse_button_pressed(MouseButton::Left);
                click || is_key_pressed(KeyCode::Space) || (solo_keyboard && enter)
            }
            Device::Keys => enter,
            Device::Pad(id) => self.pads.pressed.contains(&(id, Button::South)),
            Device::Demo => true,
        }
    }

    /// What you just climbed.
    fn overview(&self, rect: &Rect, c: &Climb, d: Device) {
        let u = view_unit(rect);
        let (card, button) = Self::card_spots(rect);
        draw_rectangle(rect.x, rect.y, rect.w, rect.h, alpha(INK, 0.45));
        panel(card, 24.0 * u, 5.0 * u, CREAM);
        let mid = card.x + card.w * 0.5;
        let title = if c.flash { "FLASHED!" } else { "SENT!" };
        self.art.text(title, mid, card.y + 42.0 * u, 44.0 * u, 0.5, hex(0xFFD23F), Some(INK));
        self.art.text(c.problem().unwrap_or("NICE CLIMBING"), mid, card.y + 84.0 * u, 20.0 * u, 0.5, INK, None);
        let rows = [("TIME", c.time()), ("LEVEL", format!("V{}", c.grade)), ("LENGTH", c.length()), ("SETTING", c.setting().into())];
        for (i, (label, value)) in rows.iter().enumerate() {
            let r = Rect::new(card.x + 24.0 * u, card.y + (106.0 + i as f32 * 43.0) * u, card.w - 48.0 * u, 36.0 * u);
            round_rect(r, 10.0 * u, hex(0xFFE7B0));
            self.art.text(label, r.x + 14.0 * u, r.y + r.h * 0.5, 18.0 * u, 0.0, hex(0xC4472F), None);
            self.art.text(value, r.x + r.w - 14.0 * u, r.y + r.h * 0.5, 21.0 * u, 1.0, INK, None);
        }
        self.art.text("ADDED TO YOUR CAREER", mid, card.y + 292.0 * u, 16.0 * u, 0.5, hex(0xC4472F), None);
        panel(button, 14.0 * u, 4.0 * u, hex(0xFFD23F));
        let label = format!("{}  CONTINUE", d.action_keys()[0]);
        self.art.text(&label, mid, button.y + button.h * 0.5, 21.0 * u, 0.5, INK, None);
    }

    /// Action buttons for a view: (0 = climb, 1 = let go, 2 = cheer), rectangle, label.
    fn pills(&self, gym: &Gym, rect: &Rect, v: &View, d: Device) -> Vec<(usize, Rect, String)> {
        if d == Device::Demo {
            return vec![];
        }
        let u = view_unit(rect);
        let keys = d.action_keys();
        let mut out = vec![];
        let mut x = rect.x + rect.w - 16.0 * u;
        let mut add = |n: usize, label: String| {
            let w = self.art.width(&label, 20.0 * u) + 30.0 * u;
            x -= w;
            out.push((n, Rect::new(x, rect.y + rect.h - 52.0 * u, w, 38.0 * u), label));
            x -= 16.0 * u;
        };
        match v.mode {
            Mode::Climb => {
                add(1, format!("{}  LET GO", keys[1]));
                add(0, format!("{}  LEAP", keys[0]));
                add(2, format!("{}  CHALK", keys[2]));
            }
            Mode::Aim => add(1, format!("{}  CANCEL", keys[1])),
            Mode::Topped => add(1, format!("{}  LET GO", keys[1])),
            Mode::Walk => {
                if let Some(r) = gym.route_near(v.s[0]) {
                    add(0, format!("{}  CLIMB V{}", keys[0], gym.routes[r].grade));
                } else {
                    add(0, format!("{}  JUMP", keys[0]));
                }
                add(2, format!("{}  {}", keys[2], if v.cheer_cd <= 0.0 { "CHALK + CHEER" } else { "CHALK" }));
            }
            _ => {}
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_view(&self, g: &Game, gym: &Gym, cam: &Cam, me: Option<&View>, d: Device, slot: u8, pills: &[(usize, Rect, String)]) {
        let r = cam.rect;
        clip(Some(r));

        let u = view_unit(&r);
        // Zoomed out to read the route: keep labels out of the way.
        let near = cam.k > 57.0 * u;
        let ctl = g.locals.iter().find(|l| l.slot == slot).map(|l| &l.ctl);
        let lifted = me.filter(|v| matches!(v.mode, Mode::Climb | Mode::Leap)).and_then(|v| Some((v, v.active? as usize)));
        let lit = lifted.and_then(|(v, limb)| {
            let id = snap_hold(gym, v.route as usize, limb, ctl?.aim.into())?;
            // Only promise rocks the limb is touching and the body can hang from.
            let spot = hold_point(limb, &gym.holds[id]);
            let near = Vec2::from(v.limb[limb]).distance(spot) < 0.2;
            let mut all = std::array::from_fn(|i| (v.on[i] != DANGLING).then_some(v.limb[i].into()));
            all[limb] = Some(spot);
            (near && holdable(all)).then_some(id)
        });
        let starts = me.filter(|v| v.mode == Mode::Walk).and_then(|v| gym.route_near(v.s[0]));
        scene(&self.art, cam, gym, self.t);
        holds(&self.art, cam, gym, lit, starts, self.t);

        let mut order: Vec<&View> = g.smooth.iter().collect();
        order.sort_by_key(|v| me.is_some_and(|m| m.id == v.id)); // you are drawn in front
        for v in &order {
            climber(cam, v, self.t);
        }
        for v in &order {
            if me.is_none_or(|m| m.id != v.id) {
                let p = cam.to(Vec2::from(v.s) + vec2(0.0, 0.66));
                self.art.text(&v.name, p.x, p.y, 17.0 * u, 0.5, shade(tag_color(&v.look), 1.15), Some(INK));
                let close = |m: &View| m.mode == Mode::Walk && v.mode == Mode::Walk && (m.s[0] - v.s[0]).abs() < 1.6;
                let bio = &g.client.bios[v.id as usize];
                if !bio.is_empty() && me.is_some_and(close) {
                    self.bubble(cam, Vec2::from(v.s) + vec2(0.0, 0.88), bio, u);
                }
            }
        }

        // The path a leap would take, red if there isn't the grip for it.
        if let (Some(v), Some(ctl)) = (me.filter(|v| v.mode == Mode::Aim), ctl) {
            draw_rectangle(r.x, r.y, r.w, r.h, alpha(hex(0x3B5BD9), 0.16));
            let (vel, power) = leap_velocity(v.s.into(), ctl.aim.into());
            let c = if leap_cost(power) < v.grip { hex(0xFFD23F) } else { hex(0xFF5D5D) };
            for i in 1..14 {
                let p = cam.to(leap_path(v.s.into(), vel, i as f32 * 0.06));
                let size = (8.0 - i as f32 * 0.4) * u;
                draw_circle(p.x, p.y, size + 2.5 * u, INK);
                draw_circle(p.x, p.y, size, c);
            }
        } else if me.is_some_and(|v| v.mode == Mode::Leap) {
            draw_rectangle(r.x, r.y, r.w, r.h, alpha(hex(0x3B5BD9), 0.10));
        }

        // Aim line and limb labels.
        if let (Some((v, limb)), Some(ctl)) = (lifted, ctl) {
            let hand = cam.to(v.limb[limb].into());
            let j = cam.to(joint_of(v, limb));
            draw_circle_lines(j.x, j.y, length(limb) * cam.k, 2.0 * u, alpha(WHITE, 0.45));
            let aim = cam.to(ctl.aim.into());
            let c = if lit.is_some() { hex(0x7CFF8A) } else { WHITE };
            draw_line(hand.x, hand.y, aim.x, aim.y, 3.0 * u, alpha(c, 0.8));
            draw_circle(aim.x, aim.y, 9.0 * u, INK);
            draw_circle(aim.x, aim.y, 6.0 * u, c);
        } else if let Some(v) = me.filter(|v| near && matches!(v.mode, Mode::Climb | Mode::Leap) && d != Device::Demo) {
            for (i, k) in d.limb_keys().iter().enumerate().take(if v.mode == Mode::Leap { 2 } else { 4 }) {
                let side = if i % 2 == 0 { -1.0 } else { 1.0 };
                let p = cam.to(Vec2::from(v.limb[i]) + vec2(side * 0.21, 0.03));
                let w = (self.art.width(k, 16.0 * u) + 12.0 * u).max(25.0 * u);
                panel(Rect::new(p.x - w * 0.5, p.y - 12.0 * u, w, 24.0 * u), 7.0 * u, 2.0 * u, CREAM);
                self.art.text(k, p.x, p.y, 16.0 * u, 0.5, INK, None);
            }
        }
        self.fx.draw(&self.art, cam);
        if let Some(v) = me {
            self.hud(gym, &r, u, v, d, near);
        }
        for (_, rect, label) in pills {
            panel(*rect, 13.0 * u, 3.0 * u, CREAM);
            self.art.text(label, rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, 20.0 * u, 0.5, INK, None);
        }
        clip(None);
    }

    /// Meet someone on the mats and their bio pops up.
    fn bubble(&self, cam: &Cam, at: Vec2, bio: &str, u: f32) {
        let lines = two_lines(bio);
        let size = 16.0 * u;
        let w = lines.iter().map(|l| self.art.width(l, size)).fold(0.0, f32::max) + 22.0 * u;
        let h = lines.len() as f32 * 20.0 * u + 10.0 * u;
        let p = cam.to(at);
        let x = (p.x - w * 0.5).clamp(cam.rect.x + 8.0 * u, (cam.rect.x + cam.rect.w - w - 8.0 * u).max(cam.rect.x));
        let r = Rect::new(x, p.y - h, w, h);
        panel(r, 10.0 * u, 2.5 * u, WHITE);
        for (i, l) in lines.iter().enumerate() {
            self.art.text(l, r.x + w * 0.5, r.y + (15.0 + i as f32 * 20.0) * u, size, 0.5, INK, None);
        }
    }

    fn hud(&self, gym: &Gym, r: &Rect, u: f32, v: &View, d: Device, near: bool) {
        // Sits on the mats, clear of the route names.
        let (x, y) = (r.x + 16.0 * u, r.y + r.h - 46.0 * u);
        let color = shade(tag_color(&v.look), 1.1);
        self.art.text(&v.name, x, y, 22.0 * u, 0.0, color, Some(INK));
        let beside = x + self.art.width(&v.name, 22.0 * u) + 14.0 * u;
        let climbing = matches!(v.mode, Mode::Climb | Mode::Aim | Mode::Leap | Mode::Topped);
        if v.dabs > 0 {
            let s = format!("CHALK {}/{}   {}s", v.dabs, sim::MAX_DABS, v.chalk_left);
            self.art.text(&s, x, y - 26.0 * u, 16.0 * u, 0.0, WHITE, Some(INK));
        }
        if climbing {
            // Chalk makes the bar itself longer.
            let bar = Rect::new(x, y + 17.0 * u, 270.0 * (1.0 + v.dabs as f32 * sim::DAB) * u, 21.0 * u);
            panel(bar, 11.0 * u, 3.0 * u, hex(0x55496E));
            let g = v.grip.max(0.0);
            let c = if g > 0.6 { hex(0x6BE36F) } else if g > 0.3 { hex(0xFFD23F) } else { hex(0xFF5D5D) };
            let hot = g > 0.3 || (self.t * 6.0).fract() < 0.6;
            if g > 0.02 && hot {
                round_rect(Rect::new(bar.x, bar.y, (270.0 * u * g.max(0.12)).min(bar.w), bar.h), 11.0 * u, c);
            }
            let feet_steady = steady(v.h.into(), v.limb[2].into(), v.limb[3].into());
            let word = match v.mode {
                Mode::Aim | Mode::Leap => "SLOW-MO",
                Mode::Climb if v.on[2..].contains(&DANGLING) => "HANGING",
                Mode::Climb if v.active.is_none() && !feet_steady => "OFF BALANCE",
                Mode::Climb if v.active.is_none() && g < 0.995 + v.dabs as f32 * sim::DAB => "RESTING +",
                _ => "GRIP",
            };
            self.art.text(word, bar.x + bar.w * 0.5, bar.y + bar.h * 0.5, 16.0 * u, 0.5, WHITE, Some(INK));
            let i = v.route as usize;
            let s = format!("V{}   {:.1}s   TRY {}", gym.routes[i].grade, v.clock, v.attempts[i]);
            self.art.text(&s, beside, y, 17.0 * u, 0.0, WHITE, Some(INK));
        } else {
            let (mut sent, mut flash) = (0, 0);
            for i in 0..gym.routes.len() {
                sent += (v.sent >> i & 1) as usize;
                flash += (v.flashed >> i & 1) as usize;
            }
            let s = if gym.map == GYM {
                format!("SENT {sent}/{ROUTES}   FLASHED {flash}")
            } else {
                let state = if flash > 0 { "FLASHED!" } else if sent > 0 { "SENT!" } else { "NOT SENT YET" };
                format!("V{} {}   {state}", gym.routes[0].grade, gym.routes[0].name)
            };
            self.art.text(&s, x, y + 28.0 * u, 18.0 * u, 0.0, WHITE, Some(INK));
        }

        // Coach new climbers until their first send.
        let leaping = matches!(v.mode, Mode::Aim | Mode::Leap);
        if ((v.sent == 0 && near) || leaping) && d != Device::Demo {
            let k = d.limb_keys();
            let tip = match v.mode {
                Mode::Walk if gym.route_near(v.s[0]).is_none() => match d {
                    Device::Mouse => "WALK TO THE WALL: A / D".to_string(),
                    _ => format!("WALK TO THE WALL: {}", d.aim_name()),
                },
                Mode::Aim if d == Device::Mouse => "DRAG TO AIM AND LET GO, OR PRESS SPACE AGAIN".into(),
                Mode::Aim => format!("AIM WITH {}, THEN {} TO LEAP", d.aim_name(), d.action_keys()[0]),
                Mode::Leap if d == Device::Mouse => "QUICK! DRAG A HAND TO A ROCK AND LET GO".into(),
                Mode::Leap => format!("QUICK! HOLD {} OR {}, REACH A ROCK, LET GO", k[0], k[1]),
                Mode::Climb if v.active.is_some() && d == Device::Mouse => "MOVE TO A ROCK, THEN CLICK OR LET GO".into(),
                Mode::Climb if v.active.is_some() => "AIM AT A ROCK, THEN LET GO TO GRAB IT".into(),
                Mode::Climb if d == Device::Mouse => "DRAG A LIMB, OR TAP Q E A D, MOVE, CLICK".into(),
                Mode::Climb => format!("HOLD {} {} {} {} AND AIM WITH {}", k[0], k[1], k[2], k[3], d.aim_name()),
                _ => return,
            };
            let size = 18.0 * u;
            let w = self.art.width(&tip, size) + 34.0 * u;
            let b = Rect::new(r.x + (r.w - w) * 0.5, r.y + r.h - 94.0 * u, w, 28.0 * u);
            panel(b, 12.0 * u, 3.0 * u, hex(0xFFD23F));
            self.art.text(&tip, b.x + w * 0.5, b.y + b.h * 0.5, size, 0.5, INK, None);
        }
    }

    /// Shared progress: one badge per grade.
    fn board(&self, gym: &Gym, times: &[f32; ROUTES], scale: f32) {
        let u = self.u * scale;
        let (s, gap) = (40.0 * u, 9.0 * u);
        let total = gym.routes.len() as f32 * (s + gap) - gap;
        let x0 = (screen_width() - total) * 0.5;
        for (i, (t, route)) in times.iter().zip(&gym.routes).enumerate() {
            let r = Rect::new(x0 + i as f32 * (s + gap), 12.0 * u, s, s * 0.8);
            let done = *t > 0.0;
            panel(r, 9.0 * u, 3.0 * u, if done { route_color(gym, i) } else { hex(0x6D6383) });
            let c = if done { WHITE } else { hex(0xB9B1CC) };
            self.art.text(&format!("V{}", route.grade), r.x + s * 0.5, r.y + s * 0.4, 18.0 * u, 0.5, c, Some(INK));
        }
    }
}

/// Splits longer text at the space nearest its middle.
fn two_lines(s: &str) -> Vec<&str> {
    if s.len() <= 22 {
        return vec![s];
    }
    let mid = s.len() / 2;
    match s.match_indices(' ').min_by_key(|(i, _)| i.abs_diff(mid)) {
        Some((i, _)) => vec![&s[..i], &s[i + 1..]],
        None => vec![s],
    }
}

fn practice_ref<'a>() -> &'a Gym {
    practice()
}

/// Limits drawing to a rectangle, or lifts the limit.
fn clip(r: Option<Rect>) {
    let dpi = screen_dpi_scale();
    let px = |v: f32| (v * dpi).round() as i32;
    let area = r.map(|r| (px(r.x), px(r.y), px(r.x + r.w) - px(r.x), px(r.y + r.h) - px(r.y)));
    unsafe { get_internal_gl().quad_gl.scissor(area) };
}

fn view_unit(r: &Rect) -> f32 {
    (r.w / 640.0).min(r.h / 560.0).clamp(0.5, 3.0)
}

fn toggle_fullscreen() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static FULL: AtomicBool = AtomicBool::new(false);
    let now = !FULL.fetch_xor(true, Ordering::Relaxed);
    set_fullscreen(now);
}

struct Options {
    demo: usize,
    spec: Spec,
    shots: Option<String>,
}

async fn play(opt: Options) {
    rand::srand(macroquad::miniquad::date::now() as u64);
    let mut font = load_ttf_font_from_bytes(include_bytes!("../assets/Quicksand-Bold.ttf")).expect("bundled font");
    font.set_filter(FilterMode::Linear);
    let save_to = profile::path().filter(|_| opt.demo == 0);
    let new_here = save_to.as_ref().is_some_and(|p| !p.exists());
    let mut app = App {
        art: Art { font },
        audio: Audio::new().await,
        pads: Pads::new(),
        fx: Fx::default(),
        profiles: save_to.as_deref().map_or_else(profile::fresh, profile::load),
        career: save_to.as_deref().map_or_else(Career::default, |p| career::load(&p.with_file_name("career.txt"))),
        save_to,
        page: 0,
        who: 0,
        erase_at: 0.0,
        sel: 0,
        toast: (String::new(), 0.0),
        grade: 2,
        length: 1,
        preview: None,
        last_mouse: mouse_position().into(),
        t: 0.0,
        u: 1.0,
    };
    if new_here {
        app.save_profiles();
    }
    let mut screen = Screen::Title;
    if opt.demo > 0 {
        match Game::host(false, "DEMO", &vec![Device::Demo; opt.demo.min(MAX_LOCAL)], opt.spec) {
            Ok(g) => screen = Screen::Game(Box::new(g)),
            Err(e) => app.say(e),
        }
    }
    app.audio.muted = opt.shots.is_some();
    let news = (opt.demo == 0).then(update::check);
    let mut shot = 0;
    let mut slowest: f32 = 0.0;
    loop {
        let raw = get_frame_time();
        let dt = raw.min(0.1);
        app.t += dt;
        if app.t > 2.0 {
            slowest = slowest.max(raw);
        }
        app.u = (screen_width() / 1280.0).min(screen_height() / 800.0).max(0.3);
        app.pads.update();
        app.fx.update(dt);
        if is_key_pressed(KeyCode::F11) {
            toggle_fullscreen();
        }
        clear_background(INK);
        app.audio.music(!matches!(screen, Screen::Game(_)), dt).await;
        if matches!(screen, Screen::Title) {
            if let Some(version) = news.as_ref().and_then(|n| n.try_recv().ok()) {
                app.sel = 0;
                screen = Screen::Update(Updating { version, age: 0.0, job: None, problem: None });
            }
        }

        let next = match &mut screen {
            Screen::Title => app.title(),
            Screen::Update(up) => app.update(up, dt),
            Screen::Coop => app.coop(),
            Screen::Maps { lan } => app.maps(*lan),
            Screen::Grade { lan, map } => app.grades(*lan, *map),
            Screen::Settings => app.settings(),
            Screen::Join(j) => app.join(j),
            Screen::Help => app.help(),
            Screen::Editor => {
                app.backdrop();
                app.editor().then_some(Screen::Profile)
            }
            Screen::Profile => app.profile(),
            Screen::Game(g) => app.game(g, dt),
        };
        if let Some(s) = next {
            app.sel = matches!(s, Screen::Editor) as usize; // start on the name row
            app.fx = Fx::default();
            screen = s;
        }
        if RESTART.get().is_some() {
            break;
        }

        app.toast.1 -= dt;
        if app.toast.1 > 0.0 {
            let (w, h, u) = (screen_width(), screen_height(), app.u);
            let tw = app.art.width(&app.toast.0, 24.0 * u) + 50.0 * u;
            let r = Rect::new((w - tw) * 0.5, h - 130.0 * u, tw, 50.0 * u);
            panel(r, 16.0 * u, 4.0 * u, hex(0xFF7F6B));
            app.art.text(&app.toast.0, w * 0.5, r.y + r.h * 0.5, 24.0 * u, 0.5, WHITE, Some(INK));
        }

        // Developer aid: save a picture every two seconds, then report and quit.
        if let Some(dir) = &opt.shots {
            if app.t > shot as f32 * 2.0 + 1.0 {
                get_screen_data().export_png(&format!("{dir}/{shot:02}.png"));
                shot += 1;
                if shot == 24 {
                    println!("fps now {}, slowest frame {:.0} ms", get_fps(), slowest * 1000.0);
                    break;
                }
            }
        }
        next_frame().await
    }
}

const USAGE: &str = "Crux Buddies - a LAN and couch co-op bouldering game

  crux-buddies            play
  crux-buddies --server   run a LAN server with no window (UDP port 47777)
  crux-buddies --demo N   watch N (1-4) computer climbers

With --server or --demo:
  --map M     0 practice gym, 1 snowy mountain, 2 desert canyon, 3 skyscraper, 4 jungle waterfall
  --grade G   0-12, for maps 1-4
  --length L  0 short, 1 medium, 2 long, 3 epic, for maps 1-4";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).map(|i| args.get(i + 1).cloned());
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return;
    }
    let number = |flag: &str, usual: usize, max: usize| {
        value(flag).flatten().and_then(|n| n.parse::<usize>().ok()).unwrap_or(usual).min(max)
    };
    let spec = Spec {
        map: number("--map", 0, MAPS.len() - 1),
        grade: number("--grade", 0, MAX_GRADE as usize) as u8,
        length: number("--length", 1, LENGTHS.len() - 1),
    };
    if args.iter().any(|a| a == "--server") {
        match Server::start(true, "LAN", spec) {
            Ok(s) => {
                let ip = net::lan_ip().unwrap_or_else(|| "this computer".into());
                println!("Gym open at {ip} (UDP {}). Ctrl+C to close.", s.addr.port());
                s.wait();
            }
            Err(e) => {
                eprintln!("Could not open UDP port {PORT}: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    let demo = value("--demo").map_or(0, |v| v.and_then(|n| n.parse().ok()).unwrap_or(1));
    let opt = Options { demo, spec, shots: value("--shots").flatten() };
    let conf = macroquad::miniquad::conf::Conf {
        window_title: "Crux Buddies".into(),
        window_width: 1280,
        window_height: 800,
        high_dpi: true,
        sample_count: 4,
        platform: macroquad::miniquad::conf::Platform {
            linux_backend: macroquad::miniquad::conf::LinuxBackend::X11WithWaylandFallback,
            linux_wm_class: "crux-buddies",
            ..Default::default()
        },
        ..Default::default()
    };
    macroquad::Window::from_config(conf, play(opt));
    if let Some(exe) = RESTART.get() {
        eprintln!("Updated, but could not restart: {}", update::restart(exe));
        std::process::exit(1);
    }
}
