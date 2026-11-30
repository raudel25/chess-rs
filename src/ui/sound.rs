//! Interface sounds. Short WAV files are synthesised the first time and played with the system
//! player (`afplay` on macOS, `paplay` or `aplay` on Linux), so no audio library is needed.

use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SAMPLE_RATE: u32 = 22_050;
/// Bump it when the synthesis changes so old files are regenerated.
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Move,
    Capture,
    Check,
    GameEnd,
    Correct,
    Wrong,
}

impl Sound {
    const ALL: [Sound; 6] = [Sound::Move, Sound::Capture, Sound::Check, Sound::GameEnd, Sound::Correct, Sound::Wrong];

    fn file_name(self) -> &'static str {
        match self {
            Sound::Move => "move.wav",
            Sound::Capture => "capture.wav",
            Sound::Check => "check.wav",
            Sound::GameEnd => "game-end.wav",
            Sound::Correct => "correct.wav",
            Sound::Wrong => "wrong.wav",
        }
    }

    fn samples(self) -> Vec<f32> {
        match self {
            // wooden "tock": two damped partials and a tiny click
            Sound::Move => mix(&[tone(820.0, 0.07, 0.012, 0.5), tone(1650.0, 0.07, 0.008, 0.25), click(0.003, 0.25)]),
            Sound::Capture => mix(&[tone(560.0, 0.11, 0.02, 0.6), tone(1180.0, 0.11, 0.012, 0.3), click(0.006, 0.45)]),
            Sound::Check => concat(&[tone(880.0, 0.08, 0.05, 0.35), tone(1320.0, 0.12, 0.06, 0.35)]),
            Sound::GameEnd => mix(&[
                tone(523.25, 0.9, 0.35, 0.3),
                delayed(tone(659.25, 0.75, 0.3, 0.26), 0.12),
                delayed(tone(783.99, 0.6, 0.28, 0.24), 0.24),
            ]),
            Sound::Correct => concat(&[tone(660.0, 0.09, 0.06, 0.35), tone(990.0, 0.16, 0.08, 0.35)]),
            Sound::Wrong => concat(&[tone(330.0, 0.1, 0.08, 0.35), tone(247.0, 0.18, 0.1, 0.35)]),
        }
    }
}

/// Damped sine: `duration` and the decay constant `tau` in seconds.
fn tone(frequency: f32, duration: f32, tau: f32, amplitude: f32) -> Vec<f32> {
    let n = (duration * SAMPLE_RATE as f32) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / SAMPLE_RATE as f32;
            // a 2 ms attack avoids a click at the start
            let attack = (t / 0.002).min(1.0);
            amplitude * attack * (-t / tau).exp() * (TAU * frequency * t).sin()
        })
        .collect()
}

/// Short burst of decaying noise (deterministic, so the files never change).
fn click(duration: f32, amplitude: f32) -> Vec<f32> {
    let n = (duration * SAMPLE_RATE as f32) as usize;
    let mut state = 0x2545_f491_u32;
    (0..n)
        .map(|i| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let noise = state as f32 / u32::MAX as f32 * 2.0 - 1.0;
            amplitude * noise * (1.0 - i as f32 / n as f32)
        })
        .collect()
}

fn delayed(samples: Vec<f32>, seconds: f32) -> Vec<f32> {
    let mut out = vec![0.0; (seconds * SAMPLE_RATE as f32) as usize];
    out.extend(samples);
    out
}

fn mix(parts: &[Vec<f32>]) -> Vec<f32> {
    let len = parts.iter().map(Vec::len).max().unwrap_or(0);
    (0..len).map(|i| parts.iter().map(|p| p.get(i).copied().unwrap_or(0.0)).sum::<f32>().clamp(-1.0, 1.0)).collect()
}

fn concat(parts: &[Vec<f32>]) -> Vec<f32> {
    parts.concat()
}

/// 16-bit mono PCM WAV.
fn wav(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

/// System program that plays a WAV file, with its arguments before the path.
fn find_player() -> Option<(PathBuf, &'static [&'static str])> {
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") { &[("afplay", &[])] } else { &[("paplay", &[]), ("aplay", &["-q"])] };
    let paths: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    candidates.iter().find_map(|&(name, args)| {
        paths.iter().chain([PathBuf::from("/usr/bin")].iter()).map(|d| d.join(name)).find(|p| p.is_file()).map(|p| (p, args))
    })
}

pub struct Sounds {
    dir: PathBuf,
    player: Option<(PathBuf, &'static [&'static str])>,
}

impl Sounds {
    /// Writes the sound files (if missing) and looks for a system player. Without a player the
    /// sounds are silently skipped.
    pub fn new() -> Sounds {
        let dir = std::env::temp_dir().join(format!("chess-rs-sounds-v{VERSION}"));
        let ready = std::fs::create_dir_all(&dir).is_ok() && Sound::ALL.iter().all(|s| ensure_file(&dir, *s));
        Sounds { dir, player: if ready { find_player() } else { None } }
    }

    pub fn play(&self, sound: Sound) {
        let Some((player, args)) = &self.player else { return };
        let child = Command::new(player)
            .args(*args)
            .arg(self.dir.join(sound.file_name()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        // wait in the background so the finished process does not linger
        if let Ok(mut child) = child {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

fn ensure_file(dir: &Path, sound: Sound) -> bool {
    let path = dir.join(sound.file_name());
    path.is_file() || std::fs::write(&path, wav(&sound.samples())).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_matches_the_data() {
        let bytes = wav(&Sound::Move.samples());
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        let riff_len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let data_len = u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize;
        assert_eq!(riff_len + 8, bytes.len());
        assert_eq!(data_len + 44, bytes.len());
    }

    #[test]
    fn sounds_are_short_and_do_not_clip() {
        for sound in Sound::ALL {
            let samples = sound.samples();
            let seconds = samples.len() as f32 / SAMPLE_RATE as f32;
            assert!(seconds > 0.05 && seconds < 1.2, "{sound:?} lasts {seconds}s");
            assert!(samples.iter().all(|s| s.abs() <= 1.0));
            assert!(samples.iter().any(|s| s.abs() > 0.1), "{sound:?} is silent");
        }
    }
}
