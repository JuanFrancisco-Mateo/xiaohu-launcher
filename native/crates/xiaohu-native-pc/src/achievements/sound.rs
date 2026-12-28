//! The sound of a trophy won: a few soft notes, reckoned here and played by
//! Windows (`PlaySoundW`) beside the title's sound, whose device and streams are
//! not touched. (Classic's `trophies/sound.rs`, GPL-3.0-or-later.)

use std::f32::consts::TAU;
use std::sync::Mutex;

use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_NOSTOP};

use crate::panels::trophy::Metal;

const RATE: u32 = 48_000;
/// D, F sharp, A and the D above.
const NOTES: [f32; 4] = [587.33, 739.99, 880.0, 1174.66];
/// From one note to the next, and how long the last one rings, in seconds.
const STEP: f32 = 0.115;
const RINGS: f32 = 1.25;

/// The notes, one channel, from -1 to 1: two for bronze, three for silver, four
/// for gold.
fn notes(metal: Metal) -> Vec<f32> {
    let which: &[usize] = match metal {
        Metal::Bronze => &[0, 2],
        Metal::Silver => &[0, 1, 2],
        Metal::Gold => &[0, 1, 2, 3],
    };
    let length = (((which.len() - 1) as f32 * STEP + RINGS) * RATE as f32) as usize;
    let mut out = vec![0f32; length];
    for (n, &note) in which.iter().enumerate() {
        let begins = (n as f32 * STEP * RATE as f32) as usize;
        for (i, sample) in out[begins..].iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            // Struck softly, and dying away; the overtones sooner than the note.
            let struck = (t / 0.012).min(1.0);
            let wave =
                |times: f32, dies: f32| (TAU * NOTES[note] * times * t).sin() * (-t / dies).exp();
            *sample += struck * (wave(1.0, 0.34) + 0.22 * wave(2.0, 0.16) + 0.06 * wave(3.0, 0.08));
        }
    }
    let peak = out.iter().fold(1e-6f32, |peak, v| peak.max(v.abs()));
    let fade = RATE as f32 / 20.0;
    for (i, sample) in out.iter_mut().enumerate() {
        *sample *= ((length - 1 - i) as f32 / fade).min(1.0) / peak;
    }
    out
}

/// The file Windows plays: 48 kHz, 16 bits, two channels. `volume`: 0 to 100, as
/// an ear takes it; also at 100 it stays at half of what a sound may have.
fn wav(metal: Metal, volume: u8) -> Vec<u8> {
    let share = f32::from(volume.min(100)) / 100.0;
    let loud = 0.5 * share * share * f32::from(i16::MAX);
    let notes = notes(metal);
    let bytes = notes.len() as u32 * 4;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    // Plain samples, two channels.
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for v in notes {
        let sample = ((v * loud).round() as i16).to_le_bytes();
        out.extend_from_slice(&sample);
        out.extend_from_slice(&sample);
    }
    out
}

/// Plays it, and comes back at once. Not on a thread of the title's.
pub(super) fn play(metal: Metal, volume: u8) {
    /// What Windows reads from while it plays.
    static PLAYS: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    let wav = wav(metal, volume);
    let mut plays = PLAYS.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: a whole file in memory that stays there: it is let go of only once Windows took another one, which
    // it does not (SND_NOSTOP) while this one plays. Moving the `Vec` leaves its bytes where they are.
    let taken = unsafe {
        PlaySoundW(
            wav.as_ptr().cast(),
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_NOSTOP,
        )
    };
    if taken != 0 {
        *plays = wav;
    } else {
        tracing::debug!("trophies: no sound, another one plays or there is no device");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_whole_and_as_loud_as_asked() {
        let peak = |wav: &[u8]| {
            wav[44..]
                .chunks_exact(2)
                .map(|b| i32::from(i16::from_le_bytes([b[0], b[1]])).abs())
                .max()
                .unwrap()
        };
        for metal in [Metal::Bronze, Metal::Silver, Metal::Gold] {
            let all = wav(metal, 100);
            let size = |at: usize| u32::from_le_bytes(all[at..at + 4].try_into().unwrap()) as usize;
            assert_eq!((size(4) + 8, size(40) + 44), (all.len(), all.len()));
            assert!(
                all.starts_with(b"RIFF")
                    && all[8..].starts_with(b"WAVEfmt ")
                    && all[36..].starts_with(b"data")
            );
            assert!(all.len() < 400_000, "about two seconds at most");
            let loud = [0, 25, 50, 100, 200].map(|volume| peak(&wav(metal, volume)));
            assert_eq!(loud[0], 0);
            assert!(
                loud[0] < loud[1] && loud[1] < loud[2] && loud[2] < loud[3] && loud[3] == loud[4],
                "{loud:?}"
            );
            assert!((15_000..=16_384).contains(&loud[3]), "{loud:?}");
            // It begins and ends without a click.
            let notes = notes(metal);
            assert!(notes[0].abs() < 0.01 && notes[notes.len() - 1].abs() < 0.01);
        }
        assert!(notes(Metal::Bronze).len() < notes(Metal::Gold).len());
    }
}
