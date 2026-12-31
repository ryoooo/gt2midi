use crate::dsp::{DEFAULT_GATE_DB, Settings};
use nice_plug::prelude::*;

#[derive(Params)]
pub(crate) struct Controls {
    #[cfg(feature = "polyphonic")]
    #[id = "polyphonic"]
    pub(crate) polyphonic: BoolParam,
    #[id = "pitch_bend"]
    pub(crate) pitch_bend: BoolParam,
    #[id = "bend_range"]
    pub(crate) bend_range: IntParam,
    #[id = "articulation"]
    pub(crate) articulation: FloatParam,
    #[id = "probe"]
    pub(crate) probe: BoolParam,
    #[id = "dry"]
    pub(crate) dry: BoolParam,
    #[id = "gate"]
    pub(crate) gate: FloatParam,
    #[id = "min"]
    pub(crate) low: IntParam,
    #[id = "max"]
    pub(crate) high: IntParam,
    #[id = "ref"]
    pub(crate) tuning: FloatParam,
    #[id = "speed"]
    pub(crate) confirmations: IntParam,
    #[id = "fixed_velocity"]
    pub(crate) fixed_velocity: BoolParam,
    #[id = "velocity_value"]
    pub(crate) velocity_value: IntParam,
    #[id = "velocity_gain"]
    pub(crate) velocity_gain: FloatParam,
    #[id = "velocity_curve"]
    pub(crate) velocity_curve: FloatParam,
    #[id = "velocity_min"]
    pub(crate) velocity_min: IntParam,
    #[id = "velocity_max"]
    pub(crate) velocity_max: IntParam,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            #[cfg(feature = "polyphonic")]
            polyphonic: BoolParam::new("Polyphonic (experimental)", false),
            pitch_bend: BoolParam::new("Pitch Bend (experimental)", false),
            bend_range: IntParam::new("Bend Range", 2, IntRange::Linear { min: 1, max: 12 }),
            articulation: FloatParam::new(
                "Articulation",
                40.,
                FloatRange::Linear { min: 0., max: 100. },
            )
            .with_unit("%"),
            probe: BoolParam::new("Fixed A4 test", false),
            dry: BoolParam::new("Pass DI", false),
            gate: FloatParam::new(
                "Gate",
                DEFAULT_GATE_DB,
                FloatRange::Linear {
                    min: -65.,
                    max: -15.,
                },
            )
            .with_unit(" dBFS"),
            low: IntParam::new("Low MIDI", 40, IntRange::Linear { min: 36, max: 87 }),
            high: IntParam::new("High MIDI", 88, IntRange::Linear { min: 37, max: 88 }),
            tuning: FloatParam::new(
                "A4",
                440.,
                FloatRange::Linear {
                    min: 420.,
                    max: 460.,
                },
            )
            .with_unit(" Hz"),
            fixed_velocity: BoolParam::new("Fixed Velocity", false),
            velocity_value: IntParam::new(
                "Velocity Value",
                100,
                IntRange::Linear { min: 1, max: 127 },
            ),
            velocity_gain: FloatParam::new(
                "Velocity Gain",
                100.,
                FloatRange::Linear {
                    min: 50.,
                    max: 300.,
                },
            )
            .with_step_size(0.1)
            .with_unit(" %"),
            velocity_curve: FloatParam::new(
                "Velocity Curve",
                100.,
                FloatRange::Linear {
                    min: 50.,
                    max: 200.,
                },
            )
            .with_step_size(0.1)
            .with_unit(" %"),
            velocity_min: IntParam::new("Min Velocity", 1, IntRange::Linear { min: 1, max: 127 }),
            velocity_max: IntParam::new("Max Velocity", 127, IntRange::Linear { min: 1, max: 127 }),
            confirmations: IntParam::new("Stable frames", 2, IntRange::Linear { min: 1, max: 10 }),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Velocity {
    Fixed(f32),
    Dynamic {
        gain: f32,
        exponent: f32,
        min: f32,
        max: f32,
    },
}

impl Velocity {
    pub(crate) fn apply(self, input: f32) -> f32 {
        match self {
            Self::Fixed(value) => value,
            Self::Dynamic {
                gain,
                exponent,
                min,
                max,
            } => {
                let curved = if exponent == 1. {
                    input
                } else {
                    input.powf(exponent)
                };
                (curved * gain).clamp(min.min(max), max)
            }
        }
    }
}

impl Controls {
    pub(crate) fn velocity(&self) -> Velocity {
        if self.fixed_velocity.value() {
            return Velocity::Fixed(self.velocity_value.value() as f32 / 127.);
        }
        Velocity::Dynamic {
            gain: self.velocity_gain.value() / 100.,
            exponent: 100. / self.velocity_curve.value(),
            min: self.velocity_min.value() as f32 / 127.,
            max: self.velocity_max.value() as f32 / 127.,
        }
    }

    pub(crate) fn snapshot(&self) -> Settings {
        Settings {
            threshold: 10f32.powf(self.gate.value() / 20.),
            min: self.low.value() as u8,
            max: self.high.value() as u8,
            a4: self.tuning.value(),
            confirmations: self.confirmations.value() as u8,
            #[cfg(feature = "polyphonic")]
            polyphonic: self.polyphonic.value(),
            #[cfg(not(feature = "polyphonic"))]
            polyphonic: false,
            probe: self.probe.value(),
            bend_range: if self.pitch_bend.value() {
                self.bend_range.value() as u8
            } else {
                0
            },
            articulation: self.articulation.value() / 100.,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_are_continuous_to_the_host() {
        let controls = Controls::default();
        for param in [&controls.velocity_gain, &controls.velocity_curve] {
            assert_eq!(param.step_count(), None);
            assert_eq!(param.value(), 100.);
        }
    }
}
