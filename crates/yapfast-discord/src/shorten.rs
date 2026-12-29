//! Takes a little time out of speech without a click or a change of pitch,
//! so audio that waits longer than it needs to catches up. It cuts out a
//! piece about as long as the voice's own period, or a few of them, where
//! what follows the cut carries on like what came before it, and fades one
//! into the other: as WebRTC's jitter buffer does ("accelerate"), and as
//! PSOLA and WSOLA do.

/// The shortest and longest piece cut, in samples of each channel at 48 kHz:
/// 2.5 ms, a pitch of 400 Hz, and 15 ms, one of 67 Hz.
pub const SHORTEST: usize = 120;
pub const LONGEST: usize = 720;
/// How long the sound before a cut fades into the sound after it: 5 ms.
pub const FADE: usize = 240;
/// The search runs on every fourth sample, which holds a voice's pitch, and
/// compares 7.5 ms at most.
const EVERY: usize = 4;
const COMPARED: usize = 90;
/// Starts of a cut are tried this far apart, in searched samples: 2.5 ms.
const STEP: usize = 30;
/// How alike the two sides of a cut have to be, from -1 to 1: what WebRTC asks
/// of a voice.
const ALIKE: f32 = 0.9;
/// Quieter than this, in mean square of full scale, any cut goes unheard:
/// -50 dBFS.
const QUIET: f32 = 1e-5;

/// A sample to cut: full scale is 1.
pub trait Sample: Copy {
    fn value(self) -> f32;
    fn of(value: f32) -> Self;
}

impl Sample for f32 {
    fn value(self) -> f32 {
        self
    }
    fn of(value: f32) -> Self {
        value
    }
}

impl Sample for i16 {
    fn value(self) -> f32 {
        f32::from(self) / 32768.0
    }
    fn of(value: f32) -> Self {
        (value * 32768.0).round().clamp(-32768.0, 32767.0) as i16
    }
}

/// Takes up to `most` samples of each channel out of interleaved `samples`
/// and says how many it took: none when no cut would go unheard, or when
/// they're too few to cut.
pub fn shorten<S: Sample>(samples: &mut Vec<S>, channels: usize, most: usize) -> usize {
    let length = samples.len() / channels;
    let most = most.min(LONGEST).min(length.saturating_sub(FADE));
    if most < SHORTEST {
        return 0;
    }
    let mono: Vec<f32> = samples
        .chunks_exact(channels * EVERY)
        .map(|group| group.iter().map(|sample| sample.value()).sum::<f32>())
        .map(|sum| sum / (channels * EVERY) as f32)
        .collect();
    let power = mono.iter().map(|value| value * value).sum::<f32>() / mono.len() as f32;
    let (start, cut) = if power < QUIET {
        // The quietest place, so what little there is stays.
        (quietest(&mono, most / EVERY), most)
    } else {
        let Some((start, cut)) = alike(&mono, most / EVERY) else {
            return 0;
        };
        (start, cut * EVERY)
    };
    let start = (start * EVERY).min(length - cut - FADE);
    for at in 0..FADE {
        let weight = (at as f32 + 0.5) / FADE as f32;
        for channel in 0..channels {
            let before = (start + at) * channels + channel;
            let after = samples[before + cut * channels].value();
            let faded = samples[before].value() * (1.0 - weight) + after * weight;
            samples[before] = S::of(faded);
        }
    }
    samples.drain((start + FADE) * channels..(start + FADE + cut) * channels);
    cut
}

/// Where the `cut` samples of `mono` with the least sound in them start.
fn quietest(mono: &[f32], cut: usize) -> usize {
    let room = mono.len() - cut - FADE / EVERY;
    (0..=room)
        .step_by(STEP)
        .min_by(|a, b| {
            let power = |start: usize| {
                mono[start..start + cut + FADE / EVERY]
                    .iter()
                    .map(|value| value * value)
                    .sum::<f32>()
            };
            power(*a).total_cmp(&power(*b))
        })
        .unwrap_or(0)
}

/// The start and length of the cut whose two sides are most alike, the
/// longest of those about as good, if they're alike enough.
fn alike(mono: &[f32], most: usize) -> Option<(usize, usize)> {
    // The power up to each sample, for how loud any stretch is.
    let mut power = Vec::with_capacity(mono.len() + 1);
    power.push(0.0f32);
    for value in mono {
        power.push(power[power.len() - 1] + value * value);
    }
    let mut best: Option<(f32, usize, usize)> = None;
    let mut consider = |score: f32, start: usize, cut: usize| {
        // A cut of two periods is worth a little less likeness than one.
        let worth = score + 0.05 * cut as f32 / most as f32;
        if score >= ALIKE && best.is_none_or(|(most, ..)| worth > most) {
            best = Some((worth, start, cut));
        }
    };
    for cut in SHORTEST / EVERY..=most {
        let mut start = 0;
        while start + cut + FADE / EVERY <= mono.len() {
            // A pause between two sounds can go without being alike.
            let end = start + cut + FADE / EVERY;
            if power[end] - power[start] < QUIET * (end - start) as f32 {
                consider(1.0, start, cut);
                start += STEP;
                continue;
            }
            let compared = COMPARED.min(mono.len() - start - cut);
            let before = &mono[start..start + compared];
            let after = &mono[start + cut..start + cut + compared];
            let (mut product, mut one, mut other) = (0.0f32, 1e-9f32, 1e-9f32);
            for (a, b) in before.iter().zip(after) {
                product += a * b;
                one += a * a;
                other += b * b;
            }
            consider(product / (one * other).sqrt(), start, cut);
            start += STEP;
        }
    }
    best.map(|(_, start, cut)| (start, cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like sound at `pitch` Hz: ten harmonics, each weaker.
    fn voice(pitch: f32, length: usize) -> Vec<f32> {
        (0..length)
            .map(|at| {
                let turn = std::f32::consts::TAU * pitch * at as f32 / 48_000.0;
                (1..=10)
                    .map(|harmonic| {
                        (turn * harmonic as f32 + harmonic as f32).sin() / harmonic as f32
                    })
                    .sum::<f32>()
                    * 0.1
            })
            .collect()
    }

    /// The largest step between two samples.
    fn steepest(samples: &[f32]) -> f32 {
        samples
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn cuts_whole_periods_of_a_voice_without_a_click() {
        for pitch in [90.0, 125.0, 210.0, 330.0] {
            let whole = voice(pitch, 2880);
            let mut shorter = whole.clone();
            let cut = shorten(&mut shorter, 1, LONGEST);
            assert_eq!(shorter.len(), whole.len() - cut);
            let periods = cut as f32 * pitch / 48_000.0;
            assert!(cut >= SHORTEST, "{pitch} Hz: cut {cut}");
            assert!(
                (periods - periods.round()).abs() < 0.06,
                "{pitch} Hz: cut {periods} periods"
            );
            assert!(steepest(&shorter) < steepest(&whole) * 1.1, "{pitch} Hz");
        }
    }

    #[test]
    fn leaves_a_sound_alone_that_no_cut_would_go_unheard_in() {
        // A sweep: no part of it is like another.
        let mut sweep: Vec<f32> = (0..1440)
            .map(|at| {
                let time = at as f32 / 48_000.0;
                0.3 * (std::f32::consts::TAU * (200.0 + 30_000.0 * time) * time).sin()
            })
            .collect();
        let whole = sweep.clone();
        assert_eq!(shorten(&mut sweep, 1, LONGEST), 0);
        assert_eq!(sweep, whole);
    }

    #[test]
    fn cuts_the_most_out_of_silence_and_keeps_what_it_can_hear() {
        let mut samples = vec![0i16; 2 * 1920];
        // A faint tick at the end stays.
        samples[2 * 1900] = 200;
        assert_eq!(shorten(&mut samples, 2, 480), 480);
        assert_eq!(samples.len(), 2 * 1440);
        assert_eq!(samples[2 * 1420], 200);
    }

    #[test]
    fn keeps_a_stereo_sounds_channels_apart() {
        let left = voice(125.0, 1920);
        let mut samples: Vec<i16> = left
            .iter()
            .flat_map(|value| [i16::of(*value), i16::of(value * -0.5)])
            .collect();
        let cut = shorten(&mut samples, 2, LONGEST);
        assert!(cut > 0);
        for pair in samples.as_chunks::<2>().0 {
            assert!((i32::from(pair[0]) + 2 * i32::from(pair[1])).abs() <= 3);
        }
    }

    #[test]
    fn too_little_to_cut_stays_as_it_is() {
        let mut samples = voice(125.0, SHORTEST + FADE - 1);
        assert_eq!(shorten(&mut samples, 1, LONGEST), 0);
        let mut samples = voice(125.0, 1920);
        assert_eq!(shorten(&mut samples, 1, SHORTEST - 1), 0);
    }
}
