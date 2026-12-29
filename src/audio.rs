//! Synthesised sound effects and menu music, so there are no audio files to ship.

use macroquad::audio::{load_sound_from_bytes, play_sound, set_sound_volume, stop_sound, PlaySoundParams, Sound};
use std::f32::consts::TAU;
use std::sync::mpsc::{channel, Receiver};

const RATE: f32 = 44100.0;

#[derive(Clone, Copy)]
pub enum Sfx {
    Grab,
    Miss,
    Fall,
    Thud,
    Top,
    Cheer,
    Click,
}

pub struct Audio {
    sounds: Vec<Sound>,
    tune: Option<Sound>,
    /// The tune takes a moment to make, so it arrives here from another thread.
    making: Receiver<Vec<u8>>,
    /// How loud the menu music is right now; 0 when it's stopped.
    level: f32,
    pub muted: bool,
}

/// Renders `f(t) -> sample` to a 16-bit stereo WAV.
fn wav(secs: f32, mut f: impl FnMut(f32) -> f32) -> Vec<u8> {
    pack((0..(secs * RATE) as u32).map(|i| {
        let t = i as f32 / RATE;
        f(t) * ((secs - t) / 0.01).min(1.0) // no click at the end
    }))
}

/// Samples from -1 to 1 as a 16-bit stereo WAV.
fn pack(samples: impl ExactSizeIterator<Item = f32>) -> Vec<u8> {
    let bytes = samples.len() as u32 * 4;
    let mut w = Vec::with_capacity(44 + bytes as usize);
    w.extend(b"RIFF");
    w.extend((36 + bytes).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend((RATE as u32).to_le_bytes());
    w.extend((RATE as u32 * 4).to_le_bytes());
    w.extend(4u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend(bytes.to_le_bytes());
    for s in samples {
        let s = (s.clamp(-1.0, 1.0) * 30000.0) as i16;
        w.extend(s.to_le_bytes());
        w.extend(s.to_le_bytes());
    }
    w
}

/// A tone whose pitch slides from `a` to `b` Hz.
fn slide(t: f32, secs: f32, a: f32, b: f32) -> f32 {
    (TAU * (a * t + (b - a) * t * t / (2.0 * secs))).sin()
}

fn notes(t: f32, step: f32, freqs: &[f32]) -> f32 {
    let i = ((t / step) as usize).min(freqs.len() - 1);
    let local = t - i as f32 * step;
    let p = TAU * freqs[i] * t;
    (p.sin() + 0.35 * (p * 2.0).sin() + 0.15 * (p * 3.0).sin()) * (-local * 6.0).exp() * (local / 0.004).min(1.0)
}

/// Frames the mixer plays at a time. It only loops cleanly if a sound is a whole number of these.
const BLOCK: usize = 4096;
/// Sixteen bars of four beats, at just under 100 beats a minute.
const BEATS: usize = 64;
const TUNE: usize = 414 * BLOCK;
const TUNE_VOLUME: f32 = 0.4;

/// The menu music: a lazy, swung tune on a marimba, over plucked chords and a bass.
fn tune() -> Vec<f32> {
    // Each bar's bass note, then its chord, as MIDI note numbers.
    const BARS: [[u8; 4]; 16] = [
        [36, 60, 64, 67], [45, 60, 64, 69], [41, 60, 65, 69], [43, 59, 62, 67],
        [36, 60, 64, 67], [40, 59, 64, 67], [41, 60, 65, 69], [43, 59, 65, 67],
        [41, 60, 65, 69], [43, 59, 62, 67], [40, 59, 64, 67], [45, 60, 64, 69],
        [38, 60, 65, 69], [43, 59, 65, 67], [36, 60, 64, 67], [43, 59, 62, 67],
    ];
    // Eight half beats a bar; 0 is a rest.
    const MELODY: [[u8; 8]; 16] = [
        [76, 0, 79, 76, 0, 74, 72, 0], [76, 0, 72, 0, 69, 0, 0, 0],
        [69, 0, 72, 69, 0, 72, 77, 0], [74, 0, 0, 71, 74, 0, 0, 0],
        [76, 0, 79, 76, 0, 79, 84, 0], [83, 0, 79, 0, 76, 0, 0, 0],
        [77, 0, 76, 74, 0, 72, 69, 0], [71, 0, 74, 0, 79, 0, 0, 0],
        [81, 0, 0, 77, 81, 0, 84, 0], [83, 0, 79, 0, 74, 0, 0, 0],
        [79, 0, 0, 76, 79, 0, 83, 0], [81, 0, 76, 0, 72, 0, 0, 0],
        [77, 0, 74, 77, 0, 81, 77, 0], [79, 0, 77, 74, 0, 71, 74, 0],
        [72, 0, 76, 79, 0, 76, 72, 0], [0, 0, 0, 67, 71, 0, 74, 0],
    ];
    let mut out = vec![0.0f32; TUNE];
    // Adds a note `at` some beat. Tails that run past the end wrap round to the start.
    let mut add = |at: f32, secs: f32, note: u8, volume: f32, overtone: f32, decay: f32| {
        let start = (at * (TUNE / BEATS) as f32) as usize;
        let w = TAU * 440.0 * 2f32.powf((note as f32 - 69.0) / 12.0);
        for i in 0..(secs * RATE) as usize {
            let t = i as f32 / RATE;
            let shape = (-t * decay).exp() * (t / 0.004).min(1.0) * ((secs - t) / 0.03).min(1.0);
            // The overtone dies away quickly, like a mallet hitting wood.
            let s = (w * t).sin() + overtone * (w * 4.0 * t).sin() * (-t * 22.0).exp();
            out[(start + i) % TUNE] += s * shape * volume;
        }
    };
    for (bar, ([bass, chord @ ..], melody)) in BARS.iter().zip(&MELODY).enumerate() {
        let bar = bar as f32 * 4.0;
        for (beat, note) in [(0.0, *bass), (1.66, *bass), (2.0, *bass + 7)] {
            add(bar + beat, 0.55, note, 0.3, 0.15, 4.0);
            add(bar + beat, 0.4, note + 12, 0.12, 0.0, 6.0); // so small speakers have some bass too
        }
        for beat in [1.0, 2.66, 3.0] {
            for (i, note) in chord.iter().enumerate() {
                add(bar + beat + i as f32 * 0.025, 0.35, *note, 0.075, 0.3, 9.0);
            }
        }
        for (i, note) in melody.iter().enumerate().filter(|(_, n)| **n > 0) {
            let swing = if i % 2 == 1 { 0.16 } else { 0.0 };
            add(bar + i as f32 * 0.5 + swing, 0.7, *note, 0.2, 0.4, 5.5);
        }
    }
    out
}

impl Audio {
    pub async fn new() -> Self {
        let mut seed = 1u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as f32 / 32768.0 - 1.0
        };
        let data = [
            wav(0.14, |t| (slide(t, 0.14, 420.0, 190.0) * 0.7 + noise() * 0.25 * (-t * 90.0).exp()) * (-t * 28.0).exp()),
            wav(0.18, |t| slide(t, 0.18, 330.0, 150.0).signum() * 0.18 * (-t * 14.0).exp()),
            wav(0.55, |t| slide(t, 0.55, 950.0, 180.0) * 0.35 * (t / 0.02).min(1.0)),
            wav(0.30, |t| slide(t, 0.30, 120.0, 45.0) * 0.9 * (-t * 12.0).exp()),
            wav(1.10, |t| notes(t, 0.13, &[523.3, 659.3, 784.0, 1046.5]) * 0.4),
            wav(0.40, |t| notes(t, 0.12, &[587.3, 880.0]) * 0.4),
            wav(0.05, |t| slide(t, 0.05, 700.0, 900.0) * 0.3 * (-t * 60.0).exp()),
        ];
        let mut sounds = vec![];
        for d in &data {
            if let Ok(s) = load_sound_from_bytes(d).await {
                sounds.push(s);
            }
        }
        let (tx, making) = channel();
        std::thread::spawn(move || tx.send(pack(tune().into_iter())));
        Audio { sounds, tune: None, making, level: 0.0, muted: false }
    }

    /// Fades the menu music in or out. Call every frame.
    pub async fn music(&mut self, on: bool, dt: f32) {
        if let Ok(wav) = self.making.try_recv() {
            self.tune = load_sound_from_bytes(&wav).await.ok();
        }
        let Some(tune) = &self.tune else { return };
        let goal = if on && !self.muted { TUNE_VOLUME } else { 0.0 };
        if self.level == goal {
            return;
        }
        let step = dt * TUNE_VOLUME / 0.6;
        let was = self.level;
        self.level += (goal - was).clamp(-step, step);
        if self.level == 0.0 {
            stop_sound(tune);
        } else if was == 0.0 {
            play_sound(tune, PlaySoundParams { looped: true, volume: self.level });
        } else {
            set_sound_volume(tune, self.level);
        }
    }

    pub fn play(&self, s: Sfx, volume: f32) {
        if self.muted {
            return;
        }
        if let Some(snd) = self.sounds.get(s as usize) {
            play_sound(snd, PlaySoundParams { looped: false, volume });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tune_loops_without_clipping() {
        assert_eq!((TUNE % BLOCK, TUNE % BEATS), (0, 0));
        let t = tune();
        assert_eq!(t.len(), TUNE);
        let peak = t.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!((0.3..1.0).contains(&peak), "peak {peak}");
        // The seam is as smooth as anywhere else.
        assert!((t[0] - t[TUNE - 1]).abs() < 0.1);
    }
}
