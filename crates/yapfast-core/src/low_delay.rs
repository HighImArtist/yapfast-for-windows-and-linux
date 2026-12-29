//! What keeps a Discord call's delay down on both ends of it: the microphone
//! catches up after the voice gate opens ([`Outgoing`]), and the speakers
//! after a hiccup ([`Slack`]). Both take time out with
//! [`yapfast_discord::shorten`], where it goes unheard.
use std::time::Duration;

use yapfast_discord::{
    shorten::{SHORTEST, shorten},
    voice::{FRAME, SAMPLE_RATE},
};

/// The most that goes out of the microphone for each 20 ms that come, in
/// samples: 10 ms, so speech goes at most half as fast again until it has
/// caught up, and a soft "h" or "f" keeps half its length and more.
const MOST: usize = SAMPLE_RATE as usize / 100;

/// The microphone's sound on its way from the voice gate to the call: mono in
/// full scale. The gate hands over the 100 ms from before it opened together
/// with the word that opened it; they go out 20 ms at a time as the
/// microphone goes on, so all that follows is as late until what waits is
/// cut shorter.
#[derive(Default)]
pub(crate) struct Outgoing {
    waiting: Vec<f32>,
    /// The frame that goes out.
    frame: Vec<f32>,
}

impl Outgoing {
    pub(crate) fn add(&mut self, samples: &[f32]) {
        self.waiting.extend_from_slice(samples);
    }

    /// The next 20 ms to send, once for each 20 ms of the microphone, if as
    /// much waits. To `catch_up`, what waits behind them goes shorter first.
    pub(crate) fn next(&mut self, catch_up: bool) -> Option<&[f32]> {
        if catch_up {
            let behind = self.waiting.len().saturating_sub(FRAME);
            if behind >= SHORTEST {
                shorten(&mut self.waiting, 1, behind.min(MOST));
            }
        }
        if self.waiting.len() < FRAME {
            return None;
        }
        self.frame.clear();
        self.frame.extend(self.waiting.drain(..FRAME));
        Some(&self.frame)
    }

    pub(crate) fn clear(&mut self) {
        self.waiting.clear();
    }
}

/// Finds delay the speakers can do without. Each time the call or the
/// speakers' thread is held up for longer than what's queued lasts, the
/// speakers run dry and are as much later from then on, for the rest of the
/// call. This watches the least that waits to play in each second, and once
/// that's more than [`Slack::KEPT`] over the least it ever was, says how much
/// may go. Speakers that keep falling behind again are left more each time.
///
/// A device's own delay counts in what waits, 150 ms or more for Bluetooth
/// headphones. If what goes makes no difference, what waits is the device's
/// own.
#[derive(Default)]
pub(crate) struct Slack {
    /// The least that waited in this window, and how long it's been.
    fewest: Option<Duration>,
    passed: Duration,
    /// The least that waited in the last whole window, and in any.
    last: Duration,
    best: Option<Duration>,
    /// What may still go in this window, and what went.
    spare: Duration,
    gone: Duration,
    /// After time went: what waited before and what should wait since, until
    /// a whole window tells.
    expected: Option<(Duration, Duration)>,
    /// Windows since some last went, if it did.
    since: Option<u32>,
    /// Windows in a row with some to spare, and how many it takes: twice as
    /// many each time the speakers fell behind again soon after.
    windows: u32,
    patience: u32,
}

impl Slack {
    const WINDOW: Duration = Duration::from_secs(1);
    /// Left over the least that ever waited, for the next hiccup.
    const KEPT: Duration = Duration::from_millis(5);
    /// The least worth taking out: what [`shorten`] can.
    const LEAST: Duration = Duration::from_micros(2500);
    /// Falling behind again within this many windows is soon.
    const SOON: u32 = 60;
    /// The most windows time to spare waits to go.
    const PATIENCE_MOST: u32 = 64;

    /// Notes what waits to play as `length` of sound is about to be written.
    pub(crate) fn note(&mut self, waiting: Duration, length: Duration) {
        self.fewest = Some(self.fewest.map_or(waiting, |fewest| fewest.min(waiting)));
        self.passed += length;
        if self.passed < Self::WINDOW {
            return;
        }
        self.passed = Duration::ZERO;
        let fewest = self.fewest.take().unwrap_or_default();
        self.spare = Duration::ZERO;
        let gone = std::mem::take(&mut self.gone);
        if gone > Duration::ZERO {
            // Only the next window is all after it went.
            self.expected = Some((self.last, self.last.saturating_sub(gone)));
            self.since = Some(0);
            self.windows = 0;
            return;
        }
        if let Some((before, wanted)) = self.expected.take() {
            if fewest > wanted + (before - wanted) / 2 {
                self.best = Some(fewest);
            }
        } else if let Some(since) = &mut self.since {
            *since += 1;
            if *since > Self::SOON {
                self.since = None;
            } else if fewest > self.last + Self::KEPT {
                self.since = None;
                self.patience = (self.patience.max(1) * 2).min(Self::PATIENCE_MOST);
            }
        }
        self.last = fewest;
        let best = self.best.map_or(fewest, |best| best.min(fewest));
        self.best = Some(best);
        let spare = fewest.saturating_sub(best + Self::KEPT);
        if spare < Self::LEAST {
            self.windows = 0;
            return;
        }
        self.windows += 1;
        if self.windows > self.patience {
            self.spare = spare;
        }
    }

    /// Takes what may go out of `frame`, interleaved in `channels`, where it
    /// goes unheard.
    pub(crate) fn take(&mut self, frame: &mut Vec<i16>, channels: usize) {
        if self.spare < Self::LEAST {
            return;
        }
        let rate = f64::from(SAMPLE_RATE);
        let most = (self.spare.as_secs_f64() * rate).round() as usize;
        let cut = shorten(frame, channels, most);
        let cut = Duration::from_secs_f64(cut as f64 / rate);
        self.spare = self.spare.saturating_sub(cut);
        self.gone += cut;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice at 125 Hz, 20 ms at a time.
    fn voice(frame: usize) -> Vec<f32> {
        (frame * FRAME..(frame + 1) * FRAME)
            .map(|at| {
                let turn = at as f32 * std::f32::consts::TAU / 384.0;
                0.2 * (turn.sin() + 0.5 * (turn * 2.0).sin() + 0.3 * (turn * 5.0).sin())
            })
            .collect()
    }

    #[test]
    fn the_microphone_catches_up_after_the_gate_opens() {
        let mut outgoing = Outgoing::default();
        // 100 ms from before the gate opened.
        for frame in 0..5 {
            outgoing.add(&voice(frame));
        }
        let mut caught_up = None;
        for frame in 5..60 {
            outgoing.add(&voice(frame));
            // It never misses a frame for it.
            assert_eq!(outgoing.next(true).map(<[f32]>::len), Some(FRAME));
            // Less than a period of the voice is left.
            if outgoing.waiting.len() < 384 {
                caught_up.get_or_insert(frame - 5);
            }
        }
        let frames = caught_up.expect("caught up");
        assert!((10..=20).contains(&frames), "after {} ms", frames * 20);
    }

    #[test]
    fn the_microphone_stays_behind_unless_it_catches_up() {
        let mut outgoing = Outgoing::default();
        for frame in 0..5 {
            outgoing.add(&voice(frame));
        }
        for frame in 5..60 {
            outgoing.add(&voice(frame));
            let sent = outgoing.next(false).unwrap().to_vec();
            assert_eq!(sent, voice(frame - 5), "every sample as it came");
        }
        assert_eq!(outgoing.waiting.len(), 5 * FRAME);
        outgoing.clear();
        assert!(outgoing.next(false).is_none());
    }

    /// Runs `seconds` of a call against speakers that have `queued` waiting
    /// and `own` delay of their own, in µs, 10 ms at a time, and says how
    /// many times some went.
    fn play(
        slack: &mut Slack,
        (queued, own): (&mut u64, &mut u64),
        seconds: u32,
        change: impl Fn(u32, &mut u64, &mut u64),
    ) -> u32 {
        let mut went = 0;
        for second in 0..seconds {
            change(second, queued, own);
            for frame in 0..100u64 {
                // What's read of a real device goes up and down a little.
                let read = *queued + *own + frame % 7 * 300;
                slack.note(Duration::from_micros(read), Duration::from_millis(10));
                let mut quiet = vec![0i16; 960];
                slack.take(&mut quiet, 2);
                let cut = 480 - quiet.len() / 2;
                went += u32::from(cut > 0);
                *queued = queued.saturating_sub(cut as u64 * 1000 / 48);
            }
        }
        went
    }

    #[test]
    fn delay_left_by_a_hiccup_goes() {
        let mut slack = Slack::default();
        let (mut queued, mut own) = (4_000, 12_000);
        play(&mut slack, (&mut queued, &mut own), 10, |at, queued, _| {
            if at == 3 {
                *queued += 45_000;
            }
        });
        // To what's kept for the next one.
        assert!((8_900..=11_600).contains(&queued), "{queued} us still wait");
    }

    #[test]
    fn slow_speakers_dont_fall_behind() {
        // 100 ppm slow, over half an hour: 180 ms would wait by then.
        let mut slack = Slack::default();
        let (mut queued, mut own) = (4_000, 12_000);
        let mut most = 0;
        for _ in 0..1800 {
            play(&mut slack, (&mut queued, &mut own), 1, |_, queued, _| {
                *queued += 100;
            });
            most = most.max(queued);
        }
        assert!(most <= 14_000, "{most} us waited");
    }

    #[test]
    fn a_devices_own_delay_isnt_slack() {
        // The sound moves to Bluetooth headphones: some goes to see whether
        // it helps, and no more.
        let mut slack = Slack::default();
        let (mut queued, mut own) = (4_000, 12_000);
        play(&mut slack, (&mut queued, &mut own), 5, |_, _, _| {});
        own = 180_000;
        // They never hold less than this for long: dry, they wait.
        let dry = |_, queued: &mut u64, _: &mut u64| *queued = (*queued).max(4_000);
        play(&mut slack, (&mut queued, &mut own), 5, dry);
        let went = play(&mut slack, (&mut queued, &mut own), 60, dry);
        assert_eq!(went, 0);
    }

    #[test]
    fn hiccups_that_keep_coming_are_left_room() {
        // One every 5 s: taking the room away each time would let every one
        // be heard.
        let mut slack = Slack::default();
        let (mut queued, mut own) = (4_000, 12_000);
        let mut emptied = 0;
        for _ in 0..60 {
            let before = queued;
            play(&mut slack, (&mut queued, &mut own), 5, |at, queued, _| {
                if at == 4 {
                    *queued = (*queued).max(40_000);
                }
            });
            emptied += u32::from(queued + 10_000 < before);
        }
        assert!(emptied <= 12, "emptied {emptied} times in 60 hiccups");
    }
}
