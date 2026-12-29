//! Whether a call can be heard, from what there is to go on while it runs.
//!
//! What arrives is judged by ear. The engine fills in for sound that did not
//! come, or that it could not decode, with samples of exactly zero, so a voice
//! that was loud a moment ago and is nothing at all now was cut off. Somebody
//! who stops talking fades out first, and one cut may be them switching their
//! microphone off: a call breaks up when it happens again and again.
//!
//! What we send cannot be heard from here. The other side counts it.

use std::collections::VecDeque;
use std::time::Duration;

use velo_core::CallTrouble;
use wacore::time::Instant;

use crate::CALL_RATE;

/// Nothing at all for this long, 15 ms, is a gap rather than a crossing of zero.
const GAP: usize = CALL_RATE as usize * 15 / 1000;
/// How loud it was when it stopped, about -30 dB. Speech that ends is below it.
const LOUD: f32 = 1000.;
/// The loudness halves in about 4 ms, so it is that of the last syllable.
const FADE: f32 = 0.99;
/// This many cuts within [`WINDOW`] are a call that breaks up.
const CUTS: usize = 3;
const WINDOW: Duration = Duration::from_secs(12);
/// A tenth of our sound lost, as RTCP writes it: in 256ths.
const MUCH_LOST: u8 = 26;
/// Two reports in a row, as one may be a hiccup.
const LOSSES: u8 = 2;
/// A report older than this says nothing about now.
const REPORT_LIFE: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(crate) struct Listener {
    loudness: f32,
    nothing: usize,
    cuts: VecDeque<Instant>,
    stopped: bool,
    losses: u8,
    reported: Option<Instant>,
}

impl Listener {
    /// The other side's sound, on its way to the speaker.
    pub(crate) fn heard(&mut self, samples: &[i16], now: Instant) {
        for sample in samples {
            if *sample != 0 {
                self.nothing = 0;
                self.stopped = false;
                self.loudness = (self.loudness * FADE).max(f32::from(sample.unsigned_abs()));
                continue;
            }
            self.nothing += 1;
            if self.nothing == GAP {
                if self.loudness > LOUD {
                    self.cuts.push_back(now);
                    if self.cuts.len() > CUTS {
                        self.cuts.pop_front();
                    }
                }
                self.loudness = 0.;
            }
        }
    }

    /// Nothing has arrived from them for some seconds, not even silence.
    pub(crate) fn stopped(&mut self) {
        self.stopped = true;
    }

    /// What the other side says was lost of our sound, in 256ths.
    pub(crate) fn lost(&mut self, fraction: u8, now: Instant) {
        self.losses = if fraction >= MUCH_LOST {
            self.losses.saturating_add(1)
        } else {
            0
        };
        self.reported = Some(now);
    }

    /// The worst of it, or `None` for a call that is fine.
    pub(crate) fn trouble(&self, now: Instant) -> Option<CallTrouble> {
        let since = |at: &Instant| now.saturating_duration_since(*at);
        if self.stopped {
            Some(CallTrouble::NothingArrives)
        } else if self.cuts.len() == CUTS && self.cuts.iter().all(|at| since(at) < WINDOW) {
            Some(CallTrouble::TheyBreakUp)
        } else if self.losses >= LOSSES
            && self
                .reported
                .as_ref()
                .is_some_and(|at| since(at) < REPORT_LIFE)
        {
            Some(CallTrouble::WeBreakUp)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn voice(loud: f32, millis: usize) -> Vec<i16> {
        (0..CALL_RATE as usize * millis / 1000)
            .map(|n| ((n as f32 * 0.08).sin() * loud) as i16)
            .collect()
    }

    fn silence(millis: usize) -> Vec<i16> {
        vec![0; CALL_RATE as usize * millis / 1000]
    }

    #[test]
    fn a_voice_cut_off_again_and_again_breaks_up() {
        let start = Instant::now();
        let mut listener = Listener::default();
        for n in 0..3 {
            assert_eq!(listener.trouble(start + SECOND * n), None);
            listener.heard(&voice(9000., 400), start + SECOND * n);
            listener.heard(&silence(60), start + SECOND * n);
        }
        assert_eq!(
            listener.trouble(start + SECOND * 3),
            Some(CallTrouble::TheyBreakUp)
        );
        // It clears by itself once the sound holds.
        assert_eq!(listener.trouble(start + SECOND * 13), None);
    }

    #[test]
    fn talking_with_pauses_and_a_quiet_line_are_fine() {
        let start = Instant::now();
        let mut listener = Listener::default();
        for n in 0..20 {
            let now = start + SECOND * n / 2;
            for loud in [9000., 4000., 1500., 500., 120.] {
                listener.heard(&voice(loud, 20), now);
            }
            listener.heard(&silence(300), now);
            assert_eq!(listener.trouble(now), None);
        }
    }

    #[test]
    fn a_microphone_switched_off_is_one_cut() {
        let start = Instant::now();
        let mut listener = Listener::default();
        listener.heard(&voice(9000., 400), start);
        listener.heard(&silence(9000), start);
        assert_eq!(listener.trouble(start), None);
    }

    #[test]
    fn nothing_arriving_is_said_until_something_does() {
        let now = Instant::now();
        let mut listener = Listener::default();
        listener.stopped();
        listener.heard(&silence(500), now);
        assert_eq!(listener.trouble(now), Some(CallTrouble::NothingArrives));
        listener.heard(&voice(3000., 20), now);
        assert_eq!(listener.trouble(now), None);
    }

    #[test]
    fn our_sound_is_lost_when_two_reports_say_so() {
        let now = Instant::now();
        let mut listener = Listener::default();
        listener.lost(80, now);
        assert_eq!(listener.trouble(now), None);
        listener.lost(60, now);
        assert_eq!(listener.trouble(now), Some(CallTrouble::WeBreakUp));
        assert_eq!(listener.trouble(now + SECOND * 21), None);
        listener.lost(2, now);
        assert_eq!(listener.trouble(now), None);
    }
}
