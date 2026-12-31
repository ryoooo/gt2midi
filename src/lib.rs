mod bend;
mod controls;
pub mod dsp;
mod editor;
#[cfg(feature = "polyphonic")]
pub mod model;
#[cfg(feature = "polyphonic")]
pub use model as gdi2m;
mod pitch;

use controls::{Controls, Velocity};
use dsp::{Engine, Event, SAMPLE_RATE};
use nice_plug::midi::{Channel, Key, VoiceID};
use nice_plug::prelude::*;
use std::{num::NonZeroU32, sync::Arc};

#[derive(Default)]
struct Gt {
    controls: Arc<Controls>,
    engine: Engine,
    meters: Arc<editor::Meters>,
}

fn clap_note(timing: u32, event: Event, response: Velocity) -> NoteEvent<()> {
    let channel = Channel::Number(0);
    match event {
        Event::PitchBend { value } => NoteEvent::MidiPitchBend {
            timing,
            channel: 0,
            value: value as f32 / 16383.,
        },
        Event::On { id, note, velocity } => NoteEvent::NoteOn {
            timing,
            voice_id: VoiceID::ID(id),
            channel,
            key: Key::Number(note),
            velocity: response.apply(velocity),
        },
        Event::Off { id, note } => NoteEvent::NoteOff {
            timing,
            voice_id: VoiceID::ID(id),
            channel,
            key: Key::Number(note),
            velocity: 0.,
        },
    }
}

#[cfg(feature = "polyphonic")]
impl Gt {
    fn activate_neural(
        &mut self,
        root: Result<std::path::PathBuf, Box<dyn std::error::Error>>,
        max_block: usize,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.engine.detach_model();
        self.meters
            .backend
            .store(0, std::sync::atomic::Ordering::Relaxed);
        let root = root?;
        if !root.is_file() {
            return Ok(());
        }
        model::init_runtime()?;
        self.engine.start_model(&root, max_block)
    }
}

impl Plugin for Gt {
    const NAME: &'static str = "gt2midi";
    const VENDOR: &'static str = "gt2midi";
    const URL: &'static str = env!("CARGO_PKG_REPOSITORY");
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[layout(2), layout(1)];
    const MIDI_OUTPUT: MidiConfig = MidiConfig::MidiCCs;
    type SysExMessage = ();
    type BackgroundTask = ();
    type Editor = nice_plug_egui::EguiEditor<editor::App>;

    fn editor(&mut self, _: AsyncExecutor<Self>) -> Option<Self::Editor> {
        editor::create(self.controls.clone(), self.meters.clone())
    }

    fn filter_state(state: &mut PluginState) {
        use nice_plug::plugin::ParamValue;
        // Older projects store the percentages as plain integers.
        for id in ["velocity_gain", "velocity_curve"] {
            if let Some(value) = state.params.get_mut(id)
                && let ParamValue::I32(percent) = *value
            {
                *value = ParamValue::F32(percent as f32);
            }
        }
    }

    fn params(&self) -> Arc<dyn Params> {
        self.controls.clone()
    }
    fn activate(
        &mut self,
        _: &AudioIOLayout,
        c: &BufferConfig,
        _: &mut impl ActivateContext<Self>,
    ) -> bool {
        if c.sample_rate != SAMPLE_RATE as f32 {
            return false;
        }
        #[cfg(feature = "polyphonic")]
        if let Err(e) = self.activate_neural(model::installed(), c.max_buffer_size as usize) {
            eprintln!("gt2midi: {e}, polyphonic tracking unavailable");
        }
        true
    }
    fn reset(&mut self) {
        self.engine.reset();
        self.meters.reset();
    }
    fn stop_processing(&mut self) {
        self.reset()
    }
    fn process(
        &mut self,
        buffer: &mut Buffer,
        _: &mut AuxiliaryBuffers,
        ctx: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let channels = buffer.as_slice();
        if let Some(input) = channels.first() {
            self.meters.input(input);
            let response = self.controls.velocity();
            self.engine
                .process(input, self.controls.snapshot(), |offset, event| {
                    let note = clap_note(offset, event, response);
                    if ctx.try_send_event(note).is_err() {
                        return false;
                    }
                    self.meters.sent(note);
                    true
                });
        }
        #[cfg(feature = "polyphonic")]
        self.meters.backend.store(
            if self.engine.neural {
                self.engine.overruns.saturating_add(1)
            } else {
                0
            },
            std::sync::atomic::Ordering::Relaxed,
        );
        if !self.controls.dry.value() {
            for channel in channels {
                channel.fill(0.);
            }
        }
        ProcessStatus::Normal
    }
}
const fn layout(n: u32) -> AudioIOLayout {
    AudioIOLayout {
        main_input_channels: NonZeroU32::new(n),
        main_output_channels: NonZeroU32::new(n),
        ..AudioIOLayout::const_default()
    }
}
impl ClapPlugin for Gt {
    const CLAP_ID: &'static str = "local.gt2midi.fx";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Guitar DI to MIDI");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] =
        &[ClapFeature::AudioEffect, ClapFeature::NoteEffect];
}
nice_export_clap!(Gt);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_velocity_overrides_only_note_on() {
        for velocity in [0.1, 0.5, 1.] {
            let on = Event::On {
                id: 1,
                note: 64,
                velocity,
            };
            let default = Controls::default().velocity();
            assert_eq!(default.apply(velocity), velocity);
            for fixed in [1. / 127., 100. / 127., 1.] {
                let NoteEvent::NoteOn {
                    velocity: actual, ..
                } = clap_note(0, on, Velocity::Fixed(fixed))
                else {
                    panic!()
                };
                assert_eq!(actual, fixed);
                let off = Event::Off { id: 1, note: 64 };
                assert!(matches!(
                    clap_note(0, off, Velocity::Fixed(fixed)),
                    NoteEvent::NoteOff { velocity: 0., .. }
                ));
            }
        }
    }

    #[test]
    fn curve_then_gain_then_limits() {
        let response = Velocity::Dynamic {
            gain: 1.5,
            exponent: 0.5,
            min: 0.25,
            max: 0.9,
        };
        assert_eq!(response.apply(0.25), 0.75);
        assert_eq!(response.apply(0.01), 0.25);
        assert_eq!(response.apply(1.), 0.9);
    }

    #[test]
    fn inverted_velocity_range_respects_maximum() {
        let response = Velocity::Dynamic {
            gain: 1.,
            exponent: 2.,
            min: 0.8,
            max: 0.4,
        };
        assert_eq!(response.apply(0.1), 0.4);
        assert_eq!(response.apply(1.), 0.4);
    }
}

#[cfg(all(test, feature = "polyphonic", windows))]
#[test]
#[ignore = "requires local .pt weights and ONNX Runtime"]
fn local_model_import_and_activation() {
    let dir = std::path::Path::new("target/import-test");
    std::fs::create_dir_all(dir).unwrap();
    let dest = dir.join("model.pt");
    let source = std::path::Path::new("target/gdi2m-0.1.0/gdi2m_torch.pt");
    model::import(source, &dest).unwrap();
    let broken = dir.join("truncated.pt");
    std::fs::write(&broken, b"PK").unwrap();
    assert!(model::import(&broken, &dest).is_err());
    assert_eq!(
        std::fs::read(source).unwrap(),
        std::fs::read(&dest).unwrap()
    );
    let mut gt = Gt::default();
    gt.activate_neural(Ok(dest.clone()), 2048).unwrap();
    gt.engine.process(
        &[0.; 128],
        dsp::Settings {
            polyphonic: true,
            ..Default::default()
        },
        |_, _| true,
    );
    assert!(gt.engine.neural);
    let poly = dsp::Settings {
        polyphonic: true,
        ..Default::default()
    };
    gt.activate_neural(Ok(dir.join("missing-model.pt")), 2048)
        .unwrap();
    gt.engine.process(&[0.; 128], poly, |_, _| true);
    assert!(!gt.engine.neural);
    gt.activate_neural(Ok(dest), 2048).unwrap();
    assert!(gt.activate_neural(Ok(broken), 2048).is_err());
    gt.engine.process(&[0.; 128], poly, |_, _| true);
    assert!(!gt.engine.neural);
}

#[cfg(all(test, feature = "polyphonic", windows))]
#[test]
#[ignore = "requires custom.pt saved using POLYPHONIC.md and ONNX Runtime"]
fn custom_state_dict_import() {
    let dir = std::path::Path::new("target/import-test");
    std::fs::create_dir_all(dir).unwrap();
    let dest = dir.join("custom.pt");
    let source = std::path::Path::new("target/gdi2m-0.1.0/custom.pt");
    model::import(source, &dest).unwrap();
    let mut gt = Gt::default();
    gt.activate_neural(Ok(dest.clone()), 2048).unwrap();
    assert_eq!(std::fs::read(source).unwrap(), std::fs::read(dest).unwrap());
}
