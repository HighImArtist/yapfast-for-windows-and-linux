//! Even voices: each person in a call is brought toward one loudness, so a
//! quiet friend and a loud one come out alike. It hears how loud someone
//! speaks, not their silences, and turns them up or down by at most 12 dB,
//! before the volume chosen for them.

/// Where everyone's speech is brought to, in RMS dBFS.
const TARGET: f32 = -23.0;
/// The most anyone is turned up or down, in dB.
const MOST: f32 = 12.0;
/// Quieter than this is a pause or noise, which says nothing about a voice.
const SPEECH: f32 = -50.0;
/// Nothing is raised past this share of full scale.
const CEILING: f32 = 0.97;
/// Frames of audio in a second.
const RATE: f32 = 48_000.0;

/// One person's loudness as heard so far, and what they're turned by.
pub struct Evener {
    /// Their speech's level, once they've spoken.
    level: Option<f32>,
    /// Seconds of speech heard.
    heard: f32,
    /// The linear gain the last frame ended at.
    gain: f32,
}

impl Default for Evener {
    fn default() -> Self {
        Self {
            level: None,
            heard: 0.0,
            gain: 1.0,
        }
    }
}

impl Evener {
    /// Evens a frame of interleaved stereo in place, 10 or 20 ms.
    pub fn process(&mut self, samples: &mut [i16]) {
        if samples.is_empty() {
            return;
        }
        let frames = (samples.len() / 2).max(1) as f32;
        let lasts = frames / RATE;
        let (mut power, mut peak) = (0.0f32, 0.0f32);
        for sample in samples.iter() {
            let value = f32::from(*sample) / 32768.0;
            power += value * value;
            peak = peak.max(value.abs());
        }
        let level = 10.0 * (power / samples.len() as f32).max(1e-10).log10();
        if level > SPEECH {
            // Quickly at first, then slowly, so a word said loudly doesn't
            // move the whole voice.
            let pace = if self.heard < 1.0 { 0.2 } else { 4.0 };
            let heard = self.level.unwrap_or(level);
            self.level = Some(heard + (level - heard) * (1.0 - (-lasts / pace).exp()));
            self.heard += lasts;
        }
        let wanted = self
            .level
            .map_or(0.0, |heard| (TARGET - heard).clamp(-MOST, MOST));
        let wanted = 10f32.powf(wanted / 20.0);
        let mut next = self.gain + (wanted - self.gain) * (1.0 - (-lasts / 0.3).exp());
        let mut from = self.gain;
        if peak > 0.0 {
            let room = CEILING / peak;
            next = next.min(room);
            from = from.min(room);
        }
        for (at, pair) in samples.chunks_mut(2).enumerate() {
            let gain = from + (next - from) * (at + 1) as f32 / frames;
            for sample in pair {
                *sample = (f32::from(*sample) * gain).clamp(-32768.0, 32767.0) as i16;
            }
        }
        self.gain = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 20 ms stereo frame of a tone at an RMS level in dBFS.
    fn tone(level: f32) -> Vec<i16> {
        let amplitude = 32768.0 * 10f32.powf(level / 20.0) * std::f32::consts::SQRT_2;
        (0..960)
            .flat_map(|at| {
                let value = (amplitude * (at as f32 * 0.03).sin()).clamp(-32768.0, 32767.0) as i16;
                [value, value]
            })
            .collect()
    }

    fn level(samples: &[i16]) -> f32 {
        let power: f32 = samples
            .iter()
            .map(|sample| (f32::from(*sample) / 32768.0).powi(2))
            .sum();
        10.0 * (power / samples.len() as f32).max(1e-10).log10()
    }

    /// What `evener` makes of `seconds` of speech at `at`, at its end.
    fn speak(evener: &mut Evener, at: f32, seconds: f32) -> f32 {
        let mut out = vec![];
        for _ in 0..(seconds * 50.0) as usize {
            out = tone(at);
            evener.process(&mut out);
        }
        level(&out)
    }

    #[test]
    fn a_quiet_and_a_loud_voice_come_out_alike() {
        let quiet = speak(&mut Evener::default(), -33.0, 6.0);
        let loud = speak(&mut Evener::default(), -13.0, 6.0);
        assert!((quiet - TARGET).abs() < 1.5, "{quiet}");
        assert!((loud - TARGET).abs() < 1.5, "{loud}");
    }

    #[test]
    fn a_pause_keeps_the_gain_and_silence_stays_silent() {
        let mut evener = Evener::default();
        speak(&mut evener, -33.0, 6.0);
        let gain = evener.gain;
        let mut silence = vec![0i16; 1920];
        for _ in 0..500 {
            evener.process(&mut silence);
        }
        assert!(silence.iter().all(|sample| *sample == 0));
        assert!((evener.gain - gain).abs() < 0.01);
    }

    #[test]
    fn a_shout_after_whispering_does_not_clip() {
        let mut evener = Evener::default();
        speak(&mut evener, -40.0, 6.0);
        let mut shout = tone(-6.0);
        evener.process(&mut shout);
        let most = shout.iter().map(|sample| sample.unsigned_abs()).max();
        assert!(most.is_some_and(|most| most <= (CEILING * 32768.0) as u16 + 1));
    }
}
