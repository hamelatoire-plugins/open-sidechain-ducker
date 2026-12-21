//! The ducker's DSP (ADR 0001): a key envelope, a soft gain computer and a peaking cut on the
//! main signal. Nothing here allocates after `Ducker::new`.

use std::f32::consts::PI;

/// The knee of the gain computer, in dB: the reduction rises across this range above the
/// threshold, from nothing to the full max cut.
pub const KNEE_DB: f32 = 12.0;

/// The lowest frequency the cut may sit at, so the bass's fundamental is never ducked (ADR 0001).
pub const MIN_FREQUENCY_HZ: f32 = 150.0;

/// The reduction a key at `level_db` asks for: 0 dB below the threshold, rising linearly across
/// the knee to `max_cut_db` at `KNEE_DB` above it.
pub fn reduction_db(level_db: f32, threshold_db: f32, max_cut_db: f32) -> f32 {
    let fraction = ((level_db - threshold_db) / KNEE_DB).clamp(0.0, 1.0);
    max_cut_db * fraction
}

/// Second-order section coefficients, normalised so a0 is 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Coefs {
    /// The identity: the output is the input, bit for bit.
    pub const IDENTITY: Coefs = Coefs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// An RBJ peaking filter at `freq_hz` with width `q` and `gain_db` at the centre. A gain of
    /// 0 dB returns the identity exactly, not a near-identity.
    pub fn peaking(sample_rate: f32, freq_hz: f32, q: f32, gain_db: f32) -> Coefs {
        if gain_db.abs() < 1e-6 {
            return Coefs::IDENTITY;
        }
        let freq = freq_hz.clamp(MIN_FREQUENCY_HZ, sample_rate * 0.45);
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let alpha = w0.sin() / (2.0 * q.max(0.05));
        let cos_w0 = w0.cos();
        let a0 = 1.0 + alpha / a;
        Coefs {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos_w0) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }

    /// The gain in dB this section applies at `freq_hz`, for the curve and the tests.
    pub fn magnitude_db(&self, sample_rate: f32, freq_hz: f32) -> f32 {
        let w = 2.0 * PI * freq_hz / sample_rate;
        let (c1, s1) = (w.cos(), w.sin());
        let (c2, s2) = ((2.0 * w).cos(), (2.0 * w).sin());
        let num_re = self.b0 + self.b1 * c1 + self.b2 * c2;
        let num_im = -(self.b1 * s1 + self.b2 * s2);
        let den_re = 1.0 + self.a1 * c1 + self.a2 * c2;
        let den_im = -(self.a1 * s1 + self.a2 * s2);
        let num = num_re * num_re + num_im * num_im;
        let den = den_re * den_re + den_im * den_im;
        10.0 * (num / den).max(1e-30).log10()
    }
}

/// One channel's state for the transposed direct form II section.
#[derive(Clone, Copy, Debug, Default)]
struct State {
    z1: f32,
    z2: f32,
}

impl State {
    #[inline]
    fn process(&mut self, c: &Coefs, x: f32) -> f32 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
}

/// The ducker for a stereo (or mono) signal: one key envelope, one cut shared by both channels.
pub struct Ducker {
    sample_rate: f32,
    envelope_db: f32,
    coefs: Coefs,
    states: [State; 2],
    /// The reduction applied at the last block's end, in dB, for the editor's readout.
    reduction_db: f32,
}

/// The settings the audio thread reads once per block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub frequency_hz: f32,
    pub q: f32,
    pub max_cut_db: f32,
    pub threshold_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub mix: f32,
}

/// The floor of the key's envelope, in dB, below which it counts as silence.
pub const FLOOR_DB: f32 = -120.0;

impl Ducker {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            envelope_db: FLOOR_DB,
            coefs: Coefs::IDENTITY,
            states: [State::default(); 2],
            reduction_db: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.envelope_db = FLOOR_DB;
        self.coefs = Coefs::IDENTITY;
        self.states = [State::default(); 2];
        self.reduction_db = 0.0;
    }

    pub fn reduction_db(&self) -> f32 {
        self.reduction_db
    }

    /// One-pole coefficient for a time constant in ms.
    fn one_pole(&self, ms: f32) -> f32 {
        (-1.0 / (ms.max(0.01) * 0.001 * self.sample_rate)).exp()
    }

    /// Process one block. `key` is the sidechain as per-channel slices of the same length as
    /// `main`, or `None` to key from the main input. The cut is updated once per block from
    /// the envelope at the block's end, which keeps `process` free of per-sample trig.
    ///
    /// `main` is `[left]` or `[left, right]`, and is replaced by the ducked signal, mixed with
    /// the dry input by `settings.mix`.
    pub fn process(&mut self, settings: &Settings, key: Option<&[&[f32]]>, main: &mut [&mut [f32]]) {
        let channels = main.len().min(2);
        if channels == 0 {
            return;
        }
        let len = main[0].len();
        let attack = self.one_pole(settings.attack_ms);
        let release = self.one_pole(settings.release_ms);
        let mix = settings.mix.clamp(0.0, 1.0);

        // The key envelope, linked across channels: the loudest channel drives it. With no
        // sidechain the key is the main input, read here before the cut changes it.
        for i in 0..len {
            let mut peak = 0.0f32;
            match key {
                Some(key) => {
                    for k in key.iter().take(channels) {
                        peak = peak.max(k.get(i).copied().unwrap_or(0.0).abs());
                    }
                }
                None => {
                    for m in main.iter().take(channels) {
                        peak = peak.max(m[i].abs());
                    }
                }
            }
            let level_db = if peak > 0.0 { (20.0 * peak.log10()).max(FLOOR_DB) } else { FLOOR_DB };
            let coeff = if level_db > self.envelope_db { attack } else { release };
            self.envelope_db = coeff * self.envelope_db + (1.0 - coeff) * level_db;
        }

        self.reduction_db = reduction_db(self.envelope_db, settings.threshold_db, settings.max_cut_db);
        self.coefs = Coefs::peaking(self.sample_rate, settings.frequency_hz, settings.q, -self.reduction_db);

        for (c, channel) in main.iter_mut().take(channels).enumerate() {
            let state = &mut self.states[c];
            for sample in channel.iter_mut() {
                // Non-finite input is silence (AGENTS.md), so it can't leak through the mix.
                let dry = if sample.is_finite() { *sample } else { 0.0 };
                let wet = state.process(&self.coefs, dry);
                *sample = dry + (wet - dry) * mix;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn no_reduction_below_the_threshold() {
        assert_eq!(reduction_db(-40.0, -30.0, 6.0), 0.0);
        assert_eq!(reduction_db(-30.0, -30.0, 6.0), 0.0);
    }

    #[test]
    fn reduction_rises_across_the_knee_to_the_max() {
        let half = reduction_db(-24.0, -30.0, 6.0);
        assert!((half - 3.0).abs() < 1e-4, "half way up the knee is half the max, got {half}");
        assert_eq!(reduction_db(-18.0, -30.0, 6.0), 6.0);
        assert_eq!(reduction_db(0.0, -30.0, 6.0), 6.0, "the max holds above the knee");
    }

    #[test]
    fn zero_gain_is_the_exact_identity() {
        assert_eq!(Coefs::peaking(SR, 350.0, 1.0, 0.0), Coefs::IDENTITY);
        assert_eq!(Coefs::peaking(SR, 350.0, 1.0, -1e-9), Coefs::IDENTITY);
    }

    #[test]
    fn the_cut_is_at_its_centre_and_flat_far_away() {
        let c = Coefs::peaking(SR, 350.0, 1.0, -6.0);
        assert!((c.magnitude_db(SR, 350.0) + 6.0).abs() < 0.05, "centre {}", c.magnitude_db(SR, 350.0));
        assert!(c.magnitude_db(SR, 10_000.0).abs() < 0.5);
    }

    #[test]
    fn the_low_end_is_barely_touched_by_the_default_cut() {
        // The default: 350 Hz, Q 1, the full 6 dB. A low E (41 Hz) and the 25 Hz track range
        // must stay near unity (ADR 0001).
        let c = Coefs::peaking(SR, 350.0, 1.0, -6.0);
        for f in [25.0, 41.0, 82.0] {
            let db = c.magnitude_db(SR, f);
            assert!(db.abs() < 0.5, "{f} Hz moved by {db} dB");
        }
    }

    #[test]
    fn the_frequency_is_held_at_or_above_the_floor() {
        let low = Coefs::peaking(SR, 40.0, 1.0, -6.0);
        let at_floor = Coefs::peaking(SR, MIN_FREQUENCY_HZ, 1.0, -6.0);
        assert_eq!(low, at_floor);
    }

    #[test]
    fn a_quiet_key_leaves_the_signal_bit_exact() {
        let settings = Settings {
            frequency_hz: 350.0,
            q: 1.0,
            max_cut_db: 6.0,
            threshold_db: -30.0,
            attack_ms: 5.0,
            release_ms: 150.0,
            mix: 1.0,
        };
        let mut d = Ducker::new(SR);
        let key = vec![0.0f32; 256];
        let mut left: Vec<f32> = (0..256).map(|i| ((i as f32) * 0.37).sin() * 0.5).collect();
        let original = left.clone();
        let mut ch = [left.as_mut_slice()];
        d.process(&settings, Some(&[&key]), &mut ch);
        assert_eq!(left, original);
        assert_eq!(d.reduction_db(), 0.0);
    }

    #[test]
    fn a_loud_key_ducks_the_band() {
        let settings = Settings {
            frequency_hz: 350.0,
            q: 1.0,
            max_cut_db: 6.0,
            threshold_db: -30.0,
            attack_ms: 0.5,
            release_ms: 150.0,
            mix: 1.0,
        };
        let mut d = Ducker::new(SR);
        let key: Vec<f32> = (0..4800).map(|i| ((i as f32) * 2.0 * PI * 80.0 / SR).sin()).collect();
        let mut main: Vec<f32> = (0..4800).map(|i| ((i as f32) * 2.0 * PI * 350.0 / SR).sin() * 0.5).collect();
        let mut ch = [main.as_mut_slice()];
        d.process(&settings, Some(&[&key]), &mut ch);
        assert!(d.reduction_db() > 5.5, "the full key should ask for nearly the max, got {}", d.reduction_db());
    }

    #[test]
    fn non_finite_input_comes_out_finite() {
        let settings = Settings {
            frequency_hz: 350.0,
            q: 1.0,
            max_cut_db: 12.0,
            threshold_db: -60.0,
            attack_ms: 1.0,
            release_ms: 50.0,
            mix: 1.0,
        };
        let mut d = Ducker::new(SR);
        let key = vec![1.0f32; 64];
        let mut main = vec![f32::NAN; 64];
        let mut ch = [main.as_mut_slice()];
        d.process(&settings, Some(&[&key]), &mut ch);
        assert!(main.iter().all(|s| s.is_finite()));
    }
}
