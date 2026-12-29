//! How late a speaker's packets come, so a call waits for them no longer
//! than it has to. A packet's lateness is how much longer it took than the
//! quickest of late, by its RTP timestamp, which runs on its sender's clock.
//! What counts is the latest of each half second: nearly all of those of the
//! last minute or so came within what [`Lateness::wanted`] says. Something
//! held up for a moment makes many packets late at once, and by the packet,
//! one such moment would have everyone wait that long for minutes. WebRTC's
//! jitter buffer goes by the latest of each half second for that too.

use std::time::{Duration, Instant};

/// Lateness is counted in steps of 2 ms, up to 160; the last counts later.
const STEP: f32 = 2.0;
const STEPS: usize = 80;
/// So many packets, half a second, count as their latest.
const TOGETHER: u32 = 25;
/// The share of those that have to come in time: a hiccup every ten seconds is
/// waited for, and one in half a minute isn't.
const IN_TIME: f32 = 0.965;
/// What one counts for against the one after: after 40, 20 s of speech, it
/// counts for a third.
const FORGET: f32 = 0.975;
/// A speaker's first packets say little about the rest: until this many
/// have come, 2 s, they're waited for this long, in ms.
const FEW: u32 = 100;
const AT_FIRST: f32 = 20.0;
/// The quickest packet is looked for over this long and as long before, so
/// a sender's clock that runs a little fast or slow doesn't add up.
const WINDOW: Duration = Duration::from_secs(10);
/// Someone who starts to talk this late, in ms, didn't: their clock stood
/// still while they were quiet, as some bots' do, or started again.
const NEW_CLOCK: f32 = 80.0;

pub(crate) struct Lateness {
    /// A packet's time to reckon the others' from: when it came, and its
    /// timestamp.
    from: Option<(Instant, u32)>,
    /// The quickest packet's transit in this window and in the last, in ms
    /// against `from`'s.
    quickest: f32,
    before: f32,
    window: Option<Instant>,
    /// The latest of the packets counted together so far, in ms.
    latest: f32,
    counts: [f32; STEPS],
    total: f32,
    packets: u32,
}

impl Lateness {
    pub(crate) fn new() -> Self {
        // As if all before had come in time, so a hiccup in someone's first
        // words weighs no more than a later one.
        let total = 1.0 / (1.0 - FORGET);
        let mut counts = [0.0; STEPS];
        counts[0] = total;
        Self {
            from: None,
            quickest: f32::INFINITY,
            before: f32::INFINITY,
            window: None,
            latest: 0.0,
            counts,
            total,
            packets: 0,
        }
    }

    /// Notes a packet that came `at`; `first`, it's the first after a pause.
    pub(crate) fn note(&mut self, at: Instant, timestamp: u32, first: bool) {
        if first && self.late(at, timestamp) > NEW_CLOCK {
            self.from = None;
        }
        if self.from.is_none() {
            self.from = Some((at, timestamp));
            (self.quickest, self.before) = (f32::INFINITY, f32::INFINITY);
            self.window = Some(at);
        }
        let transit = self.transit(at, timestamp);
        if self
            .window
            .is_some_and(|since| at.saturating_duration_since(since) >= WINDOW)
        {
            // Reckoning from a packet of this window keeps the numbers
            // small however long the call.
            self.before = self.quickest - transit;
            self.quickest = 0.0;
            self.from = Some((at, timestamp));
            self.window = Some(at);
        } else {
            self.quickest = self.quickest.min(transit);
        }
        self.latest = self.latest.max(self.late(at, timestamp));
        self.packets = self.packets.wrapping_add(1).max(1);
        if self.packets.is_multiple_of(TOGETHER) {
            let step = (std::mem::take(&mut self.latest) / STEP) as usize;
            for count in &mut self.counts {
                *count *= FORGET;
            }
            self.counts[step.min(STEPS - 1)] += 1.0;
            self.total = self.total * FORGET + 1.0;
        }
    }

    /// How long after its timestamp's time it is, in ms, against `from`'s.
    fn transit(&self, at: Instant, timestamp: u32) -> f32 {
        let Some((from, first)) = self.from else {
            return 0.0;
        };
        let came = if at >= from {
            (at - from).as_secs_f64()
        } else {
            -(from - at).as_secs_f64()
        };
        let sent =
            f64::from(timestamp.wrapping_sub(first) as i32) / f64::from(crate::voice::SAMPLE_RATE);
        ((came - sent) * 1000.0) as f32
    }

    /// How late a packet with `timestamp` is `at` a time, in ms: 0 when the
    /// quickest would have come.
    pub(crate) fn late(&self, at: Instant, timestamp: u32) -> f32 {
        let quickest = self.quickest.min(self.before);
        if quickest.is_finite() {
            self.transit(at, timestamp) - quickest
        } else {
            0.0
        }
    }

    /// How late a packet should play for nearly all of them to have come, in
    /// ms.
    pub(crate) fn wanted(&self) -> f32 {
        let mut counted = 0.0;
        let mut wanted = STEP * STEPS as f32;
        for (step, count) in self.counts.iter().enumerate() {
            counted += count;
            if counted >= self.total * IN_TIME {
                wanted = STEP * (step + 1) as f32;
                break;
            }
        }
        // What the later ones took says less the more they vary.
        let wanted = wanted * 1.1;
        if self.packets < FEW {
            wanted.max(AT_FIRST)
        } else {
            wanted
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Notes `packets` 20 ms apart from `first` on, the sender's clock
    /// `ppm` slow, each `late` ms late by its number.
    fn hear(
        lateness: &mut Lateness,
        start: Instant,
        packets: std::ops::Range<u32>,
        ppm: f64,
        late: impl Fn(u32) -> f64,
    ) {
        for number in packets {
            let sent = f64::from(number) * 0.02 * (1.0 + ppm * 1e-6);
            let at = start + Duration::from_secs_f64(sent + 0.03 + late(number) / 1000.0);
            lateness.note(
                at,
                number.wrapping_mul(960).wrapping_add(u32::MAX - 5000),
                number == 0,
            );
        }
    }

    #[test]
    fn waits_for_as_late_as_packets_come() {
        let start = Instant::now();
        let mut lateness = Lateness::new();
        hear(&mut lateness, start, 0..50, 0.0, |_| 0.0);
        assert_eq!(lateness.wanted(), AT_FIRST, "too few to tell");
        hear(&mut lateness, start, 50..1000, 0.0, |number| {
            f64::from(number % 10)
        });
        assert_eq!(lateness.wanted(), 11.0);
        // Half a second of them much later every half minute isn't worth
        // making everyone wait.
        hear(&mut lateness, start, 1000..5000, 0.0, |number| {
            if number % 1500 < 25 {
                70.0
            } else {
                f64::from(number % 10)
            }
        });
        assert_eq!(lateness.wanted(), 11.0);
        // One in 40 is.
        hear(&mut lateness, start, 5000..7000, 0.0, |number| {
            if number % 40 == 0 { 44.0 } else { 1.0 }
        });
        assert!((48.0..=51.0).contains(&lateness.wanted()));
        // It's forgotten a minute or so after they keep time again.
        hear(&mut lateness, start, 7000..11_000, 0.0, |_| 1.0);
        assert!(lateness.wanted() <= 5.0, "{} ms", lateness.wanted());
    }

    #[test]
    fn a_hiccup_in_the_first_words_isnt_waited_for() {
        let start = Instant::now();
        let mut lateness = Lateness::new();
        hear(&mut lateness, start, 0..500, 0.0, |number| {
            if (80..88).contains(&number) {
                120.0
            } else {
                f64::from(number % 5)
            }
        });
        assert!(lateness.wanted() <= 7.0, "{} ms", lateness.wanted());
    }

    #[test]
    fn a_senders_clock_that_drifts_isnt_lateness() {
        for ppm in [200.0, -200.0] {
            let start = Instant::now();
            let mut lateness = Lateness::new();
            // An hour, 720 ms of drift.
            hear(&mut lateness, start, 0..180_000, ppm, |_| 0.0);
            assert!(
                lateness.wanted() <= 6.0,
                "{ppm} ppm: {} ms",
                lateness.wanted()
            );
        }
    }

    #[test]
    fn a_clock_that_stood_still_in_a_pause_starts_again() {
        let start = Instant::now();
        let mut lateness = Lateness::new();
        hear(&mut lateness, start, 0..500, 0.0, |_| 2.0);
        let later = start + Duration::from_secs(20);
        lateness.note(later, 500 * 960, true);
        assert_eq!(lateness.late(later, 500 * 960), 0.0);
        assert!(lateness.wanted() <= 5.0);
    }
}
