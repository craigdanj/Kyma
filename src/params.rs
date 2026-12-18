//! Every automatable control of the piano.

use crate::engine::Settings;
use crate::pianos::PianoId;
use ichos::dsp::db_to_gain;
use ichos::prelude::*;

#[derive(Debug, Params)]
pub struct PianoParams {
    pub piano: EnumParam<PianoId>,

    pub dynamics: FloatParam,
    pub touch: FloatParam,
    pub damper: FloatParam,
    pub release_noise: FloatParam,

    pub a4: FloatParam,
    pub transpose: IntParam,

    pub tone: FloatParam,
    pub width: FloatParam,
    pub room: FloatParam,
    pub room_size: FloatParam,
    pub volume: FloatParam,
}

fn linear(id: &'static str, name: &'static str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(id, name, default, FloatRange::Linear { min, max })
}

impl Default for PianoParams {
    fn default() -> Self {
        Self {
            piano: EnumParam::new("piano", "Piano", PianoId::Salamander),

            dynamics: linear("dynamics", "Dynamics", 1.0, 0.0, 2.0).with_decimals(2),
            touch: linear("touch", "Touch", 0.0, -1.0, 1.0).with_decimals(2),
            damper: FloatParam::new(
                "damper",
                "Damper Time",
                1.0,
                FloatRange::skewed_around(0.25, 4.0, 1.0),
            )
            .with_unit("×")
            .with_decimals(2),
            release_noise: linear("release_noise", "Release Noise", 0.5, 0.0, 1.0)
                .with_decimals(2),

            a4: linear("a4", "Tuning (A4)", 440.0, 425.0, 455.0)
                .with_unit(" Hz")
                .with_decimals(1),
            transpose: IntParam::new("transpose", "Transpose", 0, -12..=12),

            tone: linear("tone", "Tone", 0.0, -1.0, 1.0).with_decimals(2),
            width: linear("width", "Stereo Width", 1.0, 0.0, 1.5).with_decimals(2),
            room: linear("room", "Room", 0.2, 0.0, 1.0).with_decimals(2),
            room_size: FloatParam::new(
                "room_size",
                "Room Decay",
                2.2,
                FloatRange::skewed_around(0.4, 8.0, 2.0),
            )
            .with_unit(" s")
            .with_decimals(1),
            volume: linear("volume", "Volume", -6.0, -40.0, 6.0)
                .with_unit(" dB")
                .with_decimals(1),
        }
    }
}

impl PianoParams {
    /// The engine's settings from the current values.
    pub fn settings(&self) -> Settings {
        Settings {
            volume: db_to_gain(self.volume.value()),
            dynamics: self.dynamics.value(),
            // touch -1 (light: soft playing sounds louder) .. +1 (heavy)
            curve: (self.touch.value() * 1.3).exp2(),
            tune: 12.0 * (self.a4.value() / 440.0).log2(),
            transpose: self.transpose.value(),
            damper: self.damper.value(),
            release_noise: self.release_noise.value(),
            tone: self.tone.value(),
            width: self.width.value(),
            room: self.room.value(),
            room_size: self.room_size.value(),
        }
    }
}
