//! Who a climber is: name, bio and look. Four profiles are saved, one per couch seat.

use crate::net::MAX_LOCAL;
use macroquad::rand::gen_range;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const NAME_LEN: usize = 10;
pub const BIO_LEN: usize = 40;

pub const HAIRS: [&str; 9] = ["BEANIE", "CURLY", "PONYTAIL", "SPIKY", "LONG", "MOHAWK", "BUN", "HELMET", "BALD"];
pub const EXTRAS: [&str; 7] = ["NONE", "GLASSES", "SHADES", "BEARD", "MOUSTACHE", "FRECKLES", "HEADBAND"];
pub const SKINS: u8 = 6;
pub const COLORS: u8 = 10;

/// Ready-made choices, so gamepad and touch players never need a keyboard.
pub const NAMES: [&str; 12] = [
    "PEBBLE", "CRIMPY", "NOODLE", "CHALKY", "BISCUIT", "MOSS", "GECKO", "DYNO", "WAFFLE", "PICKLE", "SLOTH", "TURBO",
];
pub const BIOS: [&str; 10] = [
    "Just here for the snacks",
    "Afraid of heights. Climbs anyway.",
    "One more go, then home",
    "It's a slab day",
    "Will crimp for coffee",
    "Feet? What feet?",
    "Professional mat tester",
    "My project is getting off the ground",
    "Ask me about my chalk",
    "Every hold is a jug if you believe",
];

/// Indexes into the art tables. Drawing wraps them, so any value is safe.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Look {
    pub skin: u8,
    pub hair: u8,
    pub hair_color: u8,
    pub extra: u8,
    pub shirt: u8,
    pub pants: u8,
    pub shoes: u8,
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub bio: String,
    pub look: Look,
}

fn keep(text: &str, max: usize) -> String {
    let s: String = text.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(max).collect();
    s.trim().to_string()
}

impl Look {
    pub fn random() -> Self {
        let r = |n: usize| gen_range(0, n as u32) as u8;
        let c = COLORS as usize;
        Look {
            skin: r(SKINS as usize),
            hair: r(HAIRS.len()),
            hair_color: r(c),
            extra: r(EXTRAS.len()),
            shirt: r(c),
            pants: r(c),
            shoes: r(c),
        }
    }
}

impl Profile {
    pub fn random() -> Self {
        Profile {
            name: NAMES[gen_range(0, NAMES.len())].into(),
            bio: BIOS[gen_range(0, BIOS.len())].into(),
            look: Look::random(),
        }
    }

    /// Short, drawable text whatever was typed or received.
    pub fn clean(&self) -> Self {
        let name = keep(&self.name, NAME_LEN).to_uppercase();
        Profile {
            name: if name.is_empty() { "CLIMBER".into() } else { name },
            bio: keep(&self.bio, BIO_LEN),
            look: self.look,
        }
    }

    fn to_line(&self) -> String {
        let l = self.look;
        let nums = [l.skin, l.hair, l.hair_color, l.extra, l.shirt, l.pants, l.shoes].map(|n| n.to_string());
        let p = self.clean();
        format!("{}\t{}\t{}\n", p.name, p.bio, nums.join(" "))
    }

    fn from_line(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        let (name, bio, nums) = (parts.next()?, parts.next()?, parts.next()?);
        let n: Vec<u8> = nums.split_whitespace().map(|n| n.parse().ok()).collect::<Option<_>>()?;
        let [skin, hair, hair_color, extra, shirt, pants, shoes] = n[..] else { return None };
        let look = Look {
            skin: skin % SKINS,
            hair: hair % HAIRS.len() as u8,
            hair_color: hair_color % COLORS,
            extra: extra % EXTRAS.len() as u8,
            shirt: shirt % COLORS,
            pants: pants % COLORS,
            shoes: shoes % COLORS,
        };
        Some(Profile { name: name.into(), bio: bio.into(), look }.clean())
    }
}

/// Four different-looking climbers to begin with.
pub fn fresh() -> Vec<Profile> {
    let first = gen_range(0, NAMES.len());
    (0..MAX_LOCAL)
        .map(|i| {
            let mut p = Profile::random();
            p.name = NAMES[(first + i) % NAMES.len()].into();
            p.look.shirt = ((first + i * 3) % COLORS as usize) as u8;
            p
        })
        .collect()
}

pub fn path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    Some(dir.join("crux-buddies").join("profiles.txt"))
}

/// Loads saved climbers; any missing or damaged one is replaced by a new one.
pub fn load(path: &Path) -> Vec<Profile> {
    let mut all = fresh();
    if let Ok(text) = std::fs::read_to_string(path) {
        for (slot, line) in all.iter_mut().zip(text.lines()) {
            if let Some(p) = Profile::from_line(line) {
                *slot = p;
            }
        }
    }
    all
}

pub fn save(path: &Path, all: &[Profile]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Write beside it, then swap, so a crash can't leave half a file.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, all.iter().map(Profile::to_line).collect::<String>())?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
impl From<&str> for Profile {
    fn from(name: &str) -> Self {
        Profile { name: name.into(), ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_survive_saving_and_damage() {
        let dir = std::env::temp_dir().join(format!("crux-test-{}", std::process::id()));
        let file = dir.join("deep").join("profiles.txt");
        let mut all = fresh();
        all[1] = Profile { name: "a\tb".into(), bio: "tabs\tand\nlines".into(), look: all[1].look };
        save(&file, &all).unwrap();
        let back = load(&file);
        assert_eq!((&back[0], &back[2], &back[3]), (&all[0], &all[2], &all[3]));
        assert_eq!((back[1].name.as_str(), back[1].bio.as_str()), ("AB", "tabsandlines"));

        std::fs::write(&file, "broken\nZOE\thi\t250 250 250 250 250 250 250\n").unwrap();
        let back = load(&file);
        assert_eq!((back.len(), back[1].name.as_str()), (MAX_LOCAL, "ZOE"));
        assert!((back[1].look.hair as usize) < HAIRS.len());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
