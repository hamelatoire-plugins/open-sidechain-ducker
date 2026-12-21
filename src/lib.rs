use nice_plug::prelude::*;
use std::num::NonZeroU32;
use std::sync::Arc;

pub mod ducker;

use ducker::{Ducker, Settings, MIN_FREQUENCY_HZ};

/// Frequencies in the editor and the host read in Hz or kHz.
pub fn hz_to_string(v: f32) -> String {
    if v >= 1000.0 {
        format!("{:.2} kHz", v / 1000.0)
    } else {
        format!("{v:.0} Hz")
    }
}

#[derive(Params)]
pub struct DuckerParams {
    /// Where the cut sits, held at or above `MIN_FREQUENCY_HZ` so the bass's lows are never ducked.
    #[id = "frequency"]
    pub frequency: FloatParam,
    /// The width of the cut: higher is narrower.
    #[id = "q"]
    pub q: FloatParam,
    /// The deepest cut, in dB, at full key.
    #[id = "max_cut"]
    pub max_cut: FloatParam,
    /// The key level, in dBFS, where the cut starts.
    #[id = "threshold"]
    pub threshold: FloatParam,
    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "release"]
    pub release: FloatParam,
    /// Dry and ducked signal blended.
    #[id = "mix"]
    pub mix: FloatParam,
}

fn milliseconds(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_unit(" ms")
        .with_value_to_string(Arc::new(|v| format!("{v:.1}")))
}

impl Default for DuckerParams {
    fn default() -> Self {
        Self {
            frequency: FloatParam::new(
                "Frequency",
                350.0,
                FloatRange::Skewed { min: MIN_FREQUENCY_HZ, max: 1_000.0, factor: FloatRange::skew_factor(-1.0) },
            )
            .with_value_to_string(Arc::new(hz_to_string)),
            q: FloatParam::new("Q", 1.0, FloatRange::Skewed { min: 0.3, max: 4.0, factor: FloatRange::skew_factor(-1.0) })
                .with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
            max_cut: FloatParam::new("Max cut", 6.0, FloatRange::Linear { min: 0.0, max: 12.0 })
                .with_unit(" dB")
                .with_value_to_string(Arc::new(|v| format!("{v:.1}"))),
            threshold: FloatParam::new("Threshold", -30.0, FloatRange::Linear { min: -60.0, max: 0.0 })
                .with_unit(" dBFS")
                .with_value_to_string(Arc::new(|v| format!("{v:.1}"))),
            attack: milliseconds("Attack", 5.0, 0.5, 50.0),
            release: milliseconds("Release", 150.0, 20.0, 1_000.0),
            mix: FloatParam::new("Mix", 1.0, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_unit("%")
                .with_value_to_string(formatters::v2s_f32_percentage(0))
                .with_string_to_value(formatters::s2v_f32_percentage()),
        }
    }
}

impl DuckerParams {
    pub fn settings(&self) -> Settings {
        Settings {
            frequency_hz: self.frequency.value(),
            q: self.q.value(),
            max_cut_db: self.max_cut.value(),
            threshold_db: self.threshold.value(),
            attack_ms: self.attack.value(),
            release_ms: self.release.value(),
            mix: self.mix.value(),
        }
    }
}

pub struct SidechainDucker {
    params: Arc<DuckerParams>,
    /// Created in `activate()`, once the sample rate is known.
    ducker: Option<Ducker>,
}

impl Default for SidechainDucker {
    fn default() -> Self {
        Self { params: Arc::new(DuckerParams::default()), ducker: None }
    }
}

/// The main input and output with a sidechain input of the same width.
const fn layout(channels: u32, sidechain: &'static [NonZeroU32]) -> AudioIOLayout {
    AudioIOLayout {
        main_input_channels: NonZeroU32::new(channels),
        main_output_channels: NonZeroU32::new(channels),
        aux_input_ports: sidechain,
        names: PortNames {
            layout: None,
            main_input: Some("Input"),
            main_output: Some("Output"),
            aux_inputs: &["Sidechain"],
            aux_outputs: &[],
        },
        ..AudioIOLayout::const_default()
    }
}

impl Plugin for SidechainDucker {
    const NAME: &'static str = "Sidechain Ducker";
    const VENDOR: &'static str = "hamelatoire";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        layout(2, &[new_nonzero_u32(2)]),
        layout(1, &[new_nonzero_u32(1)]),
    ];

    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type Editor = ();
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn activate(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.ducker = Some(Ducker::new(buffer_config.sample_rate));
        true
    }

    fn reset(&mut self) {
        if let Some(ducker) = self.ducker.as_mut() {
            ducker.reset();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let Some(ducker) = self.ducker.as_mut() else {
            return ProcessStatus::Normal;
        };
        let settings = self.params.settings();
        // The sidechain when the host feeds one, otherwise the main input (ADR 0001).
        let sidechain_buffer = aux.inputs.first().map(|b| b.as_slice_immutable()).filter(|s| !s.is_empty());
        // Re-borrow the sidechain as immutable slices in a fixed array, so nothing allocates.
        let mut key: [&[f32]; 2] = [&[], &[]];
        let key_channels = sidechain_buffer.map(|s| {
            let n = s.len().min(2);
            for (k, channel) in key.iter_mut().zip(s.iter()).take(n) {
                *k = &channel[..];
            }
            n
        });
        let main = buffer.as_slice();
        let key_slice = key_channels.map(|n| &key[..n]);
        ducker.process(&settings, key_slice, main);
        ProcessStatus::Normal
    }
}
impl ClapPlugin for SidechainDucker {
    const CLAP_ID: &'static str = "com.hamelatoire.sidechain-ducker";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("A sidechain ducker: a make-room bell cut on the bass");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Equalizer,
        ClapFeature::Stereo,
        ClapFeature::Mono,
    ];
}

impl Vst3Plugin for SidechainDucker {
    const VST3_CLASS_ID: [u8; 16] = *b"HamelatoireSdck_";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Eq];
}

nice_export_clap!(SidechainDucker);
nice_export_vst3!(SidechainDucker);
