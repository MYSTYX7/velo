//! The sounds a message makes. Every one is worked out here from sine waves,
//! so Velo carries no recording and owes nobody for one.
//!
//! Each voice has two sounds: a message from one person rises, a message in a
//! group is lower and falls, so the two can be told apart without looking.

/// Which voice the message sounds speak in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Voice {
    /// Two round notes. What Velo has always sounded like.
    #[default]
    Soft,
    /// Small bells, ringing on a little.
    Glass,
    /// A plucked string, three quick notes.
    Pluck,
    /// One short drop of water. The quickest of them.
    Drop,
}

impl Voice {
    pub const ALL: [Self; 4] = [Self::Soft, Self::Glass, Self::Pluck, Self::Drop];

    /// What the choice is called where it is saved.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Soft => "soft",
            Self::Glass => "glass",
            Self::Pluck => "pluck",
            Self::Drop => "drop",
        }
    }

    /// The voice saved as `id`, and the usual one for a name nobody knows.
    #[must_use]
    pub fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|voice| voice.id() == id)
            .unwrap_or_default()
    }
}

pub const RATE: u32 = 48_000;

/// A note: when it starts, its pitch in hertz, and how loud it is.
type Note = (f32, f32, f32);
/// A part of a note's tone: how many times its pitch, how loud, and how many
/// seconds it takes to fade to about a third.
type Partial = (f32, f32, f32);

const SOFT: &[Partial] = &[(1.0, 1.0, 0.12), (2.0, 0.12, 0.033)];
// A struck bell's parts are not whole multiples of its pitch.
const GLASS: &[Partial] = &[(1.0, 1.0, 0.22), (2.76, 0.28, 0.09), (5.4, 0.08, 0.04)];
const PLUCK: &[Partial] = &[
    (1.0, 1.0, 0.13),
    (2.0, 0.42, 0.075),
    (3.0, 0.2, 0.045),
    (4.0, 0.08, 0.03),
];

/// The samples of a sound, mono at [`RATE`], for a message or for a group.
#[must_use]
pub fn samples(voice: Voice, group: bool) -> Vec<i16> {
    let (notes, partials, seconds): (&[Note], _, f32) = match (voice, group) {
        (Voice::Soft, false) => (&[(0.0, 783.99, 0.72), (0.095, 1046.5, 0.58)], SOFT, 0.72),
        (Voice::Soft, true) => (&[(0.0, 659.26, 0.70), (0.11, 523.25, 0.62)], SOFT, 0.78),
        (Voice::Glass, false) => (&[(0.0, 1046.5, 0.6), (0.11, 1318.51, 0.6)], GLASS, 0.95),
        (Voice::Glass, true) => (&[(0.0, 783.99, 0.6), (0.13, 659.26, 0.6)], GLASS, 0.95),
        (Voice::Pluck, false) => (
            &[(0.0, 440.0, 0.6), (0.07, 554.37, 0.6), (0.14, 659.26, 0.7)],
            PLUCK,
            0.7,
        ),
        (Voice::Pluck, true) => (
            &[(0.0, 440.0, 0.6), (0.08, 369.99, 0.6), (0.16, 329.63, 0.7)],
            PLUCK,
            0.75,
        ),
        (Voice::Drop, group) => return drop_of_water(if group { 330.0 } else { 520.0 }),
    };
    render(seconds, |t| {
        notes
            .iter()
            .filter(|(start, ..)| t >= *start)
            .map(|(start, pitch, level)| {
                let age = t - start;
                let attack = 1.0 - (-age / 0.009).exp();
                let tone: f32 = partials
                    .iter()
                    .map(|(times, loud, fade)| {
                        loud * (-age / fade).exp()
                            * (std::f32::consts::TAU * pitch * times * age).sin()
                    })
                    .sum();
                level * attack * tone
            })
            .sum()
    })
}

/// One note whose pitch climbs by two thirds as it fades.
fn drop_of_water(from: f32) -> Vec<i16> {
    const CLIMB: f32 = 0.05;
    render(0.24, |t| {
        // The turn is the pitch added up over time, so it climbs smoothly.
        let turns = from * (t + 0.68 * (t - CLIMB * (1.0 - (-t / CLIMB).exp())));
        (1.0 - (-t / 0.004).exp()) * (-t / 0.05).exp() * (std::f32::consts::TAU * turns).sin()
    })
}

/// How loud the loudest moment is. Quiet on purpose, about -16 dB: this plays
/// over whatever else the person is listening to.
const PEAK: f32 = 0.158;

fn render(seconds: f32, at: impl Fn(f32) -> f32) -> Vec<i16> {
    let raw: Vec<f32> = (0..(RATE as f32 * seconds) as usize)
        .map(|index| {
            let t = index as f32 / RATE as f32;
            // To silence at the end, or the cut would click.
            at(t) * ((seconds - t) / 0.045).clamp(0.0, 1.0)
        })
        .collect();
    let loudest = raw.iter().fold(f32::EPSILON, |top, s| top.max(s.abs()));
    raw.into_iter()
        .map(|sample| (sample * PEAK / loudest * f32::from(i16::MAX)) as i16)
        .collect()
}

/// The sound as a WAV file, at `volume` percent, for a system that plays those.
#[must_use]
pub fn wav(voice: Voice, group: bool, volume: u32) -> Vec<u8> {
    let samples = samples(voice, group);
    let bytes = (samples.len() * 2) as u32;
    let gain = volume.min(100) as f32 / 100.0;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    // Plain samples, one channel.
    out.extend_from_slice(&[1, 0, 1, 0]);
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&[2, 0, 16, 0]);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&((f32::from(sample) * gain) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_short_as_loud_as_the_others_and_ends_in_silence() {
        for voice in Voice::ALL {
            for group in [false, true] {
                let samples = samples(voice, group);
                let seconds = samples.len() as f32 / RATE as f32;
                assert!((0.2..1.0).contains(&seconds), "{voice:?} takes {seconds} s");
                let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
                assert!((5000..5400).contains(&peak), "{voice:?} peaks at {peak}");
                assert!(samples[0].unsigned_abs() < 20);
                assert!(samples[samples.len() - 1].unsigned_abs() < 20);
            }
        }
    }

    #[test]
    fn a_group_never_sounds_like_a_person() {
        for voice in Voice::ALL {
            assert_ne!(samples(voice, false), samples(voice, true));
        }
    }

    #[test]
    fn a_saved_voice_is_the_one_heard() {
        for voice in Voice::ALL {
            assert_eq!(Voice::from_id(voice.id()), voice);
        }
        assert_eq!(Voice::from_id("trumpet"), Voice::Soft);
    }

    #[test]
    fn the_volume_reaches_the_file() {
        let loud = wav(Voice::Soft, false, 100);
        let quiet = wav(Voice::Soft, false, 50);
        assert_eq!(&loud[..4], b"RIFF");
        assert_eq!(loud.len(), quiet.len());
        let peak = |wav: &[u8]| {
            wav[44..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b).unsigned_abs())
                .max()
                .unwrap()
        };
        assert!(peak(&quiet).abs_diff(peak(&loud) / 2) <= 1);
    }
}
