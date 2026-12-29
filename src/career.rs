//! Every climb each couch seat has finished, one line per climb in a file that only grows.

use crate::map::{practice, GYM, MAPS, MAX_GRADE};
use crate::net::MAX_LOCAL;
use std::io::Write;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Climb {
    /// Index into `MAPS`.
    pub map: usize,
    pub grade: u8,
    /// Height of the top hold.
    pub metres: f32,
    pub secs: f32,
    /// Sent on the first try.
    pub flash: bool,
}

/// Climbs by couch seat, oldest first.
pub type Career = [Vec<Climb>; MAX_LOCAL];

impl Climb {
    pub fn setting(&self) -> &'static str {
        MAPS[self.map].0
    }

    /// Gym problems have names of their own.
    pub fn problem(&self) -> Option<&'static str> {
        let named = practice().routes.iter().find(|r| r.grade == self.grade);
        named.filter(|_| self.map == GYM).map(|r| r.name)
    }

    pub fn length(&self) -> String {
        format!("{:.0} M", self.metres)
    }

    pub fn time(&self) -> String {
        let tenths = (self.secs * 10.0).round() as u32;
        let (mins, secs, part) = (tenths / 600, tenths / 10 % 60, tenths % 10);
        if mins == 0 { format!("{secs}.{part}s") } else { format!("{mins}:{secs:02}.{part}") }
    }

    fn to_line(self, seat: usize) -> String {
        format!("{seat} {} {} {:.2} {:.2} {}\n", self.map, self.grade, self.metres, self.secs, self.flash as u8)
    }

    fn from_line(line: &str) -> Option<(usize, Self)> {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let [seat, map, grade, metres, secs, flash] = parts[..] else { return None };
        let number = |s: &str| s.parse::<f32>().ok().filter(|n| (0.0..1e6).contains(n));
        let seat = seat.parse().ok().filter(|s| *s < MAX_LOCAL)?;
        let climb = Climb {
            map: map.parse().ok().filter(|m| *m < MAPS.len())?,
            grade: grade.parse().ok().filter(|g| *g <= MAX_GRADE)?,
            metres: number(metres)?,
            secs: number(secs)?,
            flash: flash == "1",
        };
        Some((seat, climb))
    }
}

/// Loads every climb, skipping damaged lines.
pub fn load(path: &Path) -> Career {
    let mut all = Career::default();
    for (seat, climb) in std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(Climb::from_line) {
        all[seat].push(climb);
    }
    all
}

/// Adds one climb to the end of the file.
pub fn append(path: &Path, seat: usize, climb: Climb) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(climb.to_line(seat).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn careers_survive_saving_and_damage() {
        let dir = std::env::temp_dir().join(format!("crux-career-{}", std::process::id()));
        let file = dir.join("career.txt");
        let a = Climb { map: GYM, grade: 1, metres: 3.98, secs: 12.5, flash: true };
        let b = Climb { map: 4, grade: 0, metres: 22.0, secs: 95.25, flash: false };
        append(&file, 0, a).unwrap();
        append(&file, 3, b).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(b"junk\n9 0 1 4 5 1\n0 99 1 4 5 1\n0 0 99 4 5 1\n0 0 1 NaN 5 1\n").unwrap();
        append(&file, 0, b).unwrap();
        let all = load(&file);
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(all, [vec![a, b], vec![], vec![], vec![b]]);
        assert_eq!((a.problem(), b.problem()), (Some("BABY STEPS"), None));
    }

    #[test]
    fn times_read_well() {
        let time = |secs| Climb { map: GYM, grade: 1, metres: 4.0, secs, flash: false }.time();
        assert_eq!([time(9.04), time(59.97), time(75.3)], ["9.0s", "1:00.0", "1:15.3"]);
    }
}
