//! Little synthesised sound effects, so there are no audio files to ship.

use macroquad::audio::{load_sound_from_bytes, play_sound, PlaySoundParams, Sound};
use std::f32::consts::TAU;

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
    pub muted: bool,
}

/// Renders `f(t) -> sample` to a 16-bit stereo WAV.
fn wav(secs: f32, mut f: impl FnMut(f32) -> f32) -> Vec<u8> {
    let n = (secs * RATE) as u32;
    let bytes = n * 4;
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
    for i in 0..n {
        let t = i as f32 / RATE;
        let fade = ((secs - t) / 0.01).min(1.0); // no click at the end
        let s = ((f(t) * fade).clamp(-1.0, 1.0) * 30000.0) as i16;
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
        Audio { sounds, muted: false }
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
