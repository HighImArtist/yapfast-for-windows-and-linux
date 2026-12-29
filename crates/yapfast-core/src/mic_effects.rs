//! The microphone's tuning, after Yapfast's processing or on the raw
//! microphone: a ten band equalizer, a compressor, stereo width and balance,
//! and a limiter that keeps what they raise from clipping. Everything is
//! [`Modules`]'; with nothing set the samples pass through untouched.

use std::f32::consts::PI;

use crate::voice_modules::Modules;

/// The equalizer's bands, an octave apart, in Hz.
pub const BANDS: [f32; 10] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
/// How far a band goes up or down, in dB.
pub const MOST_BAND_DB: i8 = 12;
/// The widest stereo, in percent of what the microphone hears.
pub const MOST_WIDTH: u8 = 200;

/// The rate calls' audio runs at.
const RATE: f32 = 48_000.0;
/// A band's width: about an octave.
const Q: f32 = 1.41;
/// Nothing goes out above this, about -1 dBFS.
const CEILING: f32 = 0.89;

/// One band's filter, a peaking biquad.
#[derive(Clone, Copy, Default)]
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    /// Each channel's two delayed values.
    z: [[f32; 2]; 2],
}

impl Filter {
    fn set(&mut self, frequency: f32, db: f32) {
        let amplitude = 10f32.powf(db / 40.0);
        let (sin, cos) = (2.0 * PI * frequency / RATE).sin_cos();
        let alpha = sin / (2.0 * Q);
        let a0 = 1.0 + alpha / amplitude;
        self.b = [
            (1.0 + alpha * amplitude) / a0,
            -2.0 * cos / a0,
            (1.0 - alpha * amplitude) / a0,
        ];
        self.a = [-2.0 * cos / a0, (1.0 - alpha / amplitude) / a0];
    }

    fn pass(&mut self, sample: f32, channel: usize) -> f32 {
        let z = &mut self.z[channel];
        let out = self.b[0] * sample + z[0];
        z[0] = self.b[1] * sample - self.a[0] * out + z[1];
        z[1] = self.b[2] * sample - self.a[1] * out;
        out
    }
}

/// The tuning's state between blocks of one microphone.
pub struct Effects {
    filters: [Filter; BANDS.len()],
    /// The bands the filters are set to.
    set: [i8; BANDS.len()],
    /// The compressor's level follower, in full scale.
    envelope: f32,
    /// What the limiter turns down by now.
    limit: f32,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            filters: [Filter::default(); BANDS.len()],
            set: [0; BANDS.len()],
            envelope: 0.0,
            limit: 1.0,
        }
    }
}

impl Effects {
    /// Tunes `samples` in full scale, interleaved in `channels`, as
    /// `modules` says.
    pub fn process(&mut self, samples: &mut [f32], channels: usize, modules: &Modules) {
        let channels = channels.clamp(1, 2);
        let bands = modules
            .equalizer
            .map(|db| db.clamp(-MOST_BAND_DB, MOST_BAND_DB));
        let squeeze = f32::from(modules.compressor.min(100));
        let width = f32::from(modules.stereo_width.min(MOST_WIDTH)) / 100.0;
        let balance = f32::from(modules.balance.clamp(-100, 100)) / 100.0;
        let stereo = channels == 2 && (width != 1.0 || balance != 0.0);
        let flat = bands == [0; BANDS.len()];
        if flat && squeeze == 0.0 && !stereo {
            *self = Self::default();
            return;
        }
        for ((filter, set), (db, frequency)) in self
            .filters
            .iter_mut()
            .zip(&mut self.set)
            .zip(bands.into_iter().zip(BANDS))
        {
            if *set != db {
                *set = db;
                filter.set(frequency, f32::from(db));
            }
        }
        // The more of it, the lower it starts and the harder it holds, with
        // half of what that takes from the loudest given back.
        let threshold = -12.0 - 0.24 * squeeze;
        let slope = 1.0 - 1.0 / (1.0 + 0.05 * squeeze);
        let makeup = -threshold * slope * 0.5;
        let (attack, release) = (follow(0.005), follow(0.12));
        let recover = 1.0 - follow(0.05);
        for frame in samples.chunks_mut(channels) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                for (filter, db) in self.filters.iter_mut().zip(self.set) {
                    if db != 0 {
                        *sample = filter.pass(*sample, channel);
                    }
                }
            }
            if stereo && let [left, right] = frame {
                let middle = (*left + *right) / 2.0;
                let side = (*left - *right) / 2.0 * width;
                *left = (middle + side) * (1.0 - balance.max(0.0));
                *right = (middle - side) * (1.0 + balance.min(0.0));
            }
            if squeeze > 0.0 {
                let peak = loudest(frame);
                let toward = if peak > self.envelope {
                    attack
                } else {
                    release
                };
                self.envelope = peak + (self.envelope - peak) * toward;
                let over = 20.0 * self.envelope.max(1e-6).log10() - threshold;
                let gain = 10f32.powf((makeup - over.max(0.0) * slope) / 20.0);
                frame.iter_mut().for_each(|sample| *sample *= gain);
            }
            let peak = loudest(frame);
            let most = if peak > CEILING { CEILING / peak } else { 1.0 };
            self.limit = if most < self.limit {
                most
            } else {
                (self.limit + (1.0 - self.limit) * recover).min(most)
            };
            frame.iter_mut().for_each(|sample| *sample *= self.limit);
        }
    }
}

/// How much of a follower's distance stays after one sample, for a time
/// constant of `seconds`.
fn follow(seconds: f32) -> f32 {
    (-1.0 / (seconds * RATE)).exp()
}

fn loudest(frame: &[f32]) -> f32 {
    frame.iter().fold(0.0, |most, sample| most.max(sample.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frequency: f32, level: f32) -> Vec<f32> {
        (0..48_000)
            .map(|at| level * (2.0 * PI * frequency * at as f32 / RATE).sin())
            .collect()
    }

    /// The loudest of the second half, once everything settled.
    fn settled(samples: &[f32]) -> f32 {
        loudest(&samples[samples.len() / 2..])
    }

    fn run(mut samples: Vec<f32>, channels: usize, modules: &Modules) -> Vec<f32> {
        let mut effects = Effects::default();
        for block in samples.chunks_mut(480 * channels) {
            effects.process(block, channels, modules);
        }
        samples
    }

    #[test]
    fn nothing_set_leaves_the_samples_as_they_are() {
        let loud = tone(440.0, 1.0);
        assert_eq!(run(loud.clone(), 1, &Modules::default()), loud);
        // Width and balance are stereo's alone.
        let wide = Modules {
            stereo_width: 0,
            balance: 100,
            ..Modules::default()
        };
        assert_eq!(run(loud.clone(), 1, &wide), loud);
    }

    #[test]
    fn a_band_raises_its_own_frequency_by_about_what_it_says() {
        let mut modules = Modules::default();
        modules.equalizer[5] = 6;
        let at = settled(&run(tone(1000.0, 0.1), 1, &modules));
        assert!((0.19..0.21).contains(&at), "+6 dB is twice: {at}");
        let far = settled(&run(tone(62.5, 0.1), 1, &modules));
        assert!((0.099..0.102).contains(&far), "another band's: {far}");
        modules.equalizer[5] = -12;
        let cut = settled(&run(tone(1000.0, 0.1), 1, &modules));
        assert!((0.023..0.028).contains(&cut), "-12 dB is a quarter: {cut}");
    }

    #[test]
    fn the_compressor_brings_quiet_and_loud_closer() {
        let modules = Modules {
            compressor: 100,
            ..Modules::default()
        };
        let quiet = settled(&run(tone(440.0, 0.01), 1, &modules));
        let loud = settled(&run(tone(440.0, 0.8), 1, &modules));
        assert!(quiet > 0.02, "quiet comes up: {quiet}");
        assert!(loud < 0.5, "loud comes down: {loud}");
    }

    #[test]
    fn nothing_goes_out_above_the_ceiling() {
        let modules = Modules {
            equalizer: [MOST_BAND_DB; 10],
            compressor: 40,
            ..Modules::default()
        };
        let out = run(tone(1000.0, 1.0), 1, &modules);
        assert!(loudest(&out) <= CEILING + 1e-4, "{}", loudest(&out));
    }

    #[test]
    fn width_and_balance_move_the_stereo() {
        // Left a tone, right silent.
        let apart: Vec<f32> = tone(440.0, 0.4).into_iter().flat_map(|s| [s, 0.0]).collect();
        let narrow = Modules {
            stereo_width: 0,
            ..Modules::default()
        };
        let mono = run(apart.clone(), 2, &narrow);
        assert!(mono.chunks(2).all(|frame| frame[0] == frame[1]));
        let right = Modules {
            balance: 100,
            ..Modules::default()
        };
        let moved = run(apart, 2, &right);
        assert!(moved.chunks(2).all(|frame| frame[0] == 0.0));
    }
}
