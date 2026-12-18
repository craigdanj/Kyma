//! The piano engine: voices playing the loaded piano's samples, the
//! dampers and pedals, and the output stage (tone, width, room, volume).

use crate::library::{Piano, Zone};
use ichos::dsp::{EqBand, EqShape, Reverb, Smoother, StereoWidth, db_to_gain};

/// Voice slots. Notes past [`POLYPHONY`] fade the oldest out, so the extra
/// slots give them room to finish without clicks.
pub const MAX_VOICES: usize = 160;
/// Sounding notes kept before old ones are faded out.
pub const POLYPHONY: usize = 128;
/// The highest key with a damper (E6 on many grands; F6 here).
pub const LAST_DAMPED_KEY: u8 = 89;

/// Fade time for a note restruck while sounding, or stolen (s).
const RESTRIKE_FADE: f32 = 0.08;
const STEAL_FADE: f32 = 0.012;
/// Below this a fading voice is silent.
const SILENT: f32 = 1e-4;

/// Everything the parameters decide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Linear output gain.
    pub volume: f32,
    /// Scales each sample's own velocity tracking (0..=2).
    pub dynamics: f32,
    /// Velocity curve exponent: below 1 plays louder for the same touch.
    pub curve: f32,
    /// Tuning offset in semitones (from the A4 setting).
    pub tune: f32,
    pub transpose: i32,
    /// Multiplies the damper times (0.25..=4).
    pub damper: f32,
    /// Level of the key-release noises (0..=1).
    pub release_noise: f32,
    /// Tilt: -1 dark .. +1 bright.
    pub tone: f32,
    /// Stereo width (0 mono, 1 as recorded, 1.5 wider).
    pub width: f32,
    /// Room mix and decay.
    pub room: f32,
    pub room_size: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 0.5,
            dynamics: 1.0,
            curve: 1.0,
            tune: 0.0,
            transpose: 0,
            damper: 1.0,
            release_noise: 0.5,
            tone: 0.0,
            width: 1.0,
            room: 0.15,
            room_size: 2.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    /// A sustained note.
    Note,
    /// A key-release noise.
    Release,
}

#[derive(Debug, Clone)]
struct Voice {
    on: bool,
    kind: Kind,
    /// The key pressed (before transposition): pedals and dampers act on it.
    key: u8,
    /// The key that sounds.
    sounding: u8,
    zone: u32,
    pos: f64,
    step: f64,
    gain: f32,
    /// Envelope, multiplied by `mul` every sample.
    env: f32,
    mul: f32,
    /// The damper is down on it (or it's fading out for another reason).
    damped: bool,
    started: u64,
}

impl Voice {
    fn off() -> Self {
        Self {
            on: false,
            kind: Kind::Note,
            key: 0,
            sounding: 0,
            zone: 0,
            pos: 0.0,
            step: 1.0,
            gain: 0.0,
            env: 0.0,
            mul: 1.0,
            damped: false,
            started: 0,
        }
    }
}

/// A key's state.
#[derive(Debug, Clone, Copy, Default)]
struct KeyState {
    down: bool,
    /// Held by the sostenuto pedal.
    sostenuto: bool,
    /// Velocity of the last strike (1..=127).
    velocity: u8,
    struck: u64,
}

#[derive(Debug)]
pub struct Engine {
    sample_rate: f32,
    piano: Option<Piano>,
    voices: Vec<Voice>,
    keys: [KeyState; 128],
    sustain: bool,
    sostenuto: bool,
    soft: bool,
    /// Samples rendered so far.
    clock: u64,
    settings: Settings,
    volume: Smoother,
    low: [EqBand; 2],
    high: [EqBand; 2],
    width: StereoWidth,
    reverb: Reverb,
    room_mix: Smoother,
}

impl Engine {
    pub fn new(sample_rate: f32) -> Self {
        let mut e = Self {
            sample_rate,
            piano: None,
            voices: vec![Voice::off(); MAX_VOICES],
            keys: [KeyState::default(); 128],
            sustain: false,
            sostenuto: false,
            soft: false,
            clock: 0,
            settings: Settings::default(),
            volume: Smoother::new(30.0),
            low: [EqBand::new(), EqBand::new()],
            high: [EqBand::new(), EqBand::new()],
            width: StereoWidth::new(sample_rate as f64),
            reverb: Reverb::default(),
            room_mix: Smoother::new(50.0),
        };
        e.set_sample_rate(sample_rate);
        e
    }

    /// Allocates: call off the audio thread.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let sr = sample_rate as f64;
        self.volume.set_sample_rate(sr);
        self.room_mix.set_sample_rate(sr);
        self.width.set_sample_rate(sr);
        self.reverb.prepare(sr, 2);
        let s = self.settings;
        self.settings.tone = f32::NAN; // refresh the filters
        self.apply(&s);
        self.reset();
    }

    pub fn piano(&self) -> Option<&Piano> {
        self.piano.as_ref()
    }

    /// Plays `piano` from now on; returns the old one (to be freed elsewhere).
    pub fn swap_piano(&mut self, piano: Piano) -> Option<Piano> {
        for v in &mut self.voices {
            v.on = false;
        }
        self.piano.replace(piano)
    }

    /// Updates the settings; cheap when nothing changed.
    pub fn apply(&mut self, s: &Settings) {
        let sr = self.sample_rate as f64;
        if s.tone != self.settings.tone {
            // tilt around ~700 Hz: shelves in opposite directions
            let db = s.tone * 6.0;
            for b in &mut self.low {
                b.set(EqShape::LowShelf, 250.0, 0.7, -db * 0.6, sr);
            }
            for b in &mut self.high {
                b.set(EqShape::HighShelf, 2_500.0, 0.7, db, sr);
            }
        }
        if s.width != self.settings.width {
            self.width.set_width(s.width);
        }
        if s.room_size != self.settings.room_size {
            let _ = self
                .reverb
                .set(s.room_size.clamp(0.1, 15.0), 1.0, 7_000.0, 12.0, 0.75, 0.2);
        }
        self.volume.set_target(s.volume);
        self.room_mix.set_target(s.room.clamp(0.0, 1.0) * 0.6);
        self.settings = *s;
    }

    /// Silences everything at once.
    pub fn reset(&mut self) {
        for v in &mut self.voices {
            v.on = false;
        }
        self.keys = [KeyState::default(); 128];
        self.sustain = false;
        self.sostenuto = false;
        self.soft = false;
        for b in self.low.iter_mut().chain(&mut self.high) {
            b.reset();
        }
        self.width.reset();
        self.reverb.reset();
        self.volume.reset(self.settings.volume);
        self.room_mix
            .reset(self.settings.room.clamp(0.0, 1.0) * 0.6);
    }

    pub fn is_active(&self) -> bool {
        self.voices.iter().any(|v| v.on)
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.on).count()
    }

    pub fn is_key_down(&self, key: u8) -> bool {
        self.keys[key as usize & 127].down
    }

    pub fn pedals(&self) -> (bool, bool, bool) {
        (self.sustain, self.sostenuto, self.soft)
    }

    /// A key struck; `velocity` 0..=1.
    pub fn note_on(&mut self, key: u8, velocity: f32) {
        let key = key.min(127);
        let s = self.settings;
        let mut v = velocity.clamp(0.0, 1.0).powf(s.curve.max(0.05));
        if self.soft {
            v *= 0.78; // una corda: softer strikes
        }
        let vel = (v * 127.0).round().clamp(1.0, 127.0) as u8;
        self.keys[key as usize] = KeyState {
            down: true,
            sostenuto: self.keys[key as usize].sostenuto,
            velocity: vel,
            struck: self.clock,
        };
        let sounding = (key as i32 + s.transpose).clamp(0, 127) as u8;
        let Some(piano) = &self.piano else { return };
        let Some(z) = piano.map.get(sounding, vel) else {
            return;
        };
        let zone = &piano.zones[z];
        let gain = zone.gain * velocity_gain(zone, vel, s.dynamics) * piano.level;
        let step = step(piano, zone, sounding, s.tune, self.sample_rate);
        // the same string struck again: let the old sound go quickly
        let restrike = fade_mul(RESTRIKE_FADE, self.sample_rate);
        for v in &mut self.voices {
            if v.on && v.kind == Kind::Note && v.sounding == sounding {
                v.damped = true;
                v.mul = v.mul.min(restrike);
            }
        }
        self.start(Voice {
            on: true,
            kind: Kind::Note,
            key,
            sounding,
            zone: z as u32,
            pos: 0.0,
            step,
            gain,
            env: 1.0,
            mul: 1.0,
            damped: false,
            started: self.clock,
        });
    }

    /// A key let go.
    pub fn note_off(&mut self, key: u8) {
        let key = key.min(127);
        if !self.keys[key as usize].down {
            return;
        }
        self.keys[key as usize].down = false;
        if !self.sustain && !self.keys[key as usize].sostenuto {
            self.damp(key);
        }
    }

    pub fn set_sustain(&mut self, down: bool) {
        if self.sustain == down {
            return;
        }
        self.sustain = down;
        if !down {
            for key in 0..128u8 {
                let k = self.keys[key as usize];
                if !k.down && !k.sostenuto {
                    self.damp(key);
                }
            }
        }
    }

    /// The sostenuto pedal holds the dampers of the keys down when pressed.
    pub fn set_sostenuto(&mut self, down: bool) {
        if self.sostenuto == down {
            return;
        }
        self.sostenuto = down;
        for key in 0..128u8 {
            let k = &mut self.keys[key as usize];
            if down {
                k.sostenuto = k.down;
            } else if k.sostenuto {
                k.sostenuto = false;
                if !k.down && !self.sustain {
                    self.damp(key);
                }
            }
        }
    }

    pub fn set_soft(&mut self, down: bool) {
        self.soft = down;
    }

    /// Dampers down on everything (MIDI all notes off).
    pub fn all_notes_off(&mut self) {
        self.sustain = false;
        self.sostenuto = false;
        for key in 0..128u8 {
            self.keys[key as usize].down = false;
            self.keys[key as usize].sostenuto = false;
            self.damp(key);
        }
    }

    /// Lowers the damper on `key`'s strings, and plays its release noise.
    fn damp(&mut self, key: u8) {
        let s = self.settings;
        let sr = self.sample_rate;
        let mut any = false;
        for v in &mut self.voices {
            if !v.on || v.kind != Kind::Note || v.key != key || v.damped {
                continue;
            }
            if v.sounding > LAST_DAMPED_KEY {
                continue; // no damper: rings on
            }
            any = true;
            v.damped = true;
            v.mul = fade_mul(damper_time(v.sounding) * s.damper, sr);
        }
        if !any || s.release_noise <= 0.0 {
            return;
        }
        let Some(piano) = &self.piano else { return };
        let k = self.keys[key as usize];
        let sounding = (key as i32 + s.transpose).clamp(0, 127) as u8;
        let Some(z) = piano.release_map.get(sounding, k.velocity) else {
            return;
        };
        let zone = &piano.releases[z];
        let held = (self.clock - k.struck) as f32 / sr;
        let fade = db_to_gain(-zone.rt_decay * held);
        let gain = zone.gain
            * velocity_gain(zone, k.velocity, s.dynamics)
            * fade
            * s.release_noise
            * piano.level;
        if gain < SILENT {
            return;
        }
        let step = step(piano, zone, sounding, s.tune, sr);
        self.start(Voice {
            on: true,
            kind: Kind::Release,
            key,
            sounding,
            zone: z as u32,
            pos: 0.0,
            step,
            gain,
            env: 1.0,
            mul: 1.0,
            damped: true,
            started: self.clock,
        });
    }

    /// Puts `voice` in a free slot, fading out the oldest notes when too
    /// many sound.
    fn start(&mut self, voice: Voice) {
        let ringing = self.voices.iter().filter(|v| v.on && !v.damped).count();
        if ringing >= POLYPHONY
            && let Some(old) = self
                .voices
                .iter_mut()
                .filter(|v| v.on && !v.damped)
                .min_by_key(|v| v.started)
        {
            old.damped = true;
            old.mul = fade_mul(STEAL_FADE, self.sample_rate);
        }
        let slot = match self.voices.iter().position(|v| !v.on) {
            Some(i) => i,
            // every slot busy: take the quietest
            None => self
                .voices
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.env.total_cmp(&b.1.env))
                .map_or(0, |(i, _)| i),
        };
        self.voices[slot] = voice;
    }

    /// Adds the voices into `left` and `right` and runs the output stage.
    /// The buffers are overwritten.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        left.fill(0.0);
        right.fill(0.0);
        if let Some(piano) = &self.piano {
            for v in self.voices.iter_mut().filter(|v| v.on) {
                let zones = match v.kind {
                    Kind::Note => &piano.zones,
                    Kind::Release => &piano.releases,
                };
                let sample = &piano.samples[zones[v.zone as usize].sample as usize];
                let end = sample.frames() as f64;
                for i in 0..frames {
                    if v.pos >= end || v.env < SILENT {
                        v.on = false;
                        break;
                    }
                    let (l, r) = sample.frame(v.pos);
                    let g = v.gain * v.env;
                    left[i] += l * g;
                    right[i] += r * g;
                    v.pos += v.step;
                    v.env *= v.mul;
                }
            }
        }
        for i in 0..frames {
            let (mut l, mut r) = (left[i], right[i]);
            l = self.high[0].process(self.low[0].process(l));
            r = self.high[1].process(self.low[1].process(r));
            let (l, r) = self.width.process(l, r);
            left[i] = l;
            right[i] = r;
        }
        // the room: mix set per block, the reverb's own mix kept at 1
        let mut wet_l = [0.0f32; 256];
        let mut wet_r = [0.0f32; 256];
        for start in (0..frames).step_by(256) {
            let end = (start + 256).min(frames);
            let n = end - start;
            wet_l[..n].copy_from_slice(&left[start..end]);
            wet_r[..n].copy_from_slice(&right[start..end]);
            let room = self.room_mix.current();
            if room > 0.0 || self.room_mix.is_smoothing() {
                let mut ch = [&mut wet_l[..n], &mut wet_r[..n]];
                self.reverb.process(&mut ch);
            }
            for i in 0..n {
                let mix = self.room_mix.next_sample();
                let g = self.volume.next_sample();
                let at = start + i;
                // equal-ish loudness: the dry fades less than the wet rises
                left[at] = (left[at] * (1.0 - 0.5 * mix) + wet_l[i] * mix) * g;
                right[at] = (right[at] * (1.0 - 0.5 * mix) + wet_r[i] * mix) * g;
            }
        }
        self.clock += frames as u64;
    }
}

/// Sample frames per output frame for `zone` playing `key`.
fn step(piano: &Piano, zone: &Zone, key: u8, tune: f32, sample_rate: f32) -> f64 {
    let rate = piano.samples[zone.sample as usize].rate;
    let semis = key as f32 + tune - zone.root;
    f64::from((semis / 12.0).exp2() * rate / sample_rate)
}

/// Velocity tracking within a sample's layer, SFZ style: `veltrack` of 1
/// plays velocity `v` at (v/127)² of the full level.
fn velocity_gain(zone: &Zone, velocity: u8, dynamics: f32) -> f32 {
    let t = (zone.veltrack * dynamics).clamp(0.0, 1.0);
    let x = velocity as f32 / 127.0;
    1.0 - t + t * x * x
}

/// How long a damper takes to stop a string (time to −60 dB, s): longer
/// for the heavy bass strings.
fn damper_time(key: u8) -> f32 {
    let t = ((key as f32 - 21.0) / (LAST_DAMPED_KEY as f32 - 21.0)).clamp(0.0, 1.0);
    0.9 + (0.25 - 0.9) * t
}

/// Per-sample multiplier that falls 60 dB in `seconds`.
fn fade_mul(seconds: f32, sample_rate: f32) -> f32 {
    let samples = (seconds * sample_rate).max(1.0);
    10f32.powf(-3.0 / samples)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{KeyMap, PianoData, SampleData, ZoneSpec};
    use crate::pianos::PianoId;
    use std::sync::Arc;

    const SR: f32 = 48_000.0;

    /// A piano with one 2 s sine sample at A4 on every key, and a short
    /// release noise.
    fn test_piano() -> Piano {
        let sine: Vec<f32> = (0..(2.0 * SR) as usize)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / SR).sin() * 0.5)
            .collect();
        let click: Vec<f32> = (0..2_000)
            .map(|i| if i % 50 < 25 { 0.1 } else { -0.1 })
            .collect();
        let spec = |file: &str| ZoneSpec {
            file: file.into(),
            root: 69.0,
            lo_key: 0,
            hi_key: 127,
            lo_vel: 1,
            hi_vel: 127,
            gain_db: 0.0,
            veltrack: 1.0,
            rt_decay: 0.0,
        };
        let zone = |sample| Zone {
            sample,
            root: 69.0,
            gain: 1.0,
            veltrack: 1.0,
            rt_decay: 0.0,
        };
        Piano {
            id: PianoId::Salamander,
            data: Arc::new(PianoData {
                samples: vec![
                    SampleData::new(&[sine], SR as u32).unwrap(),
                    SampleData::new(&[click], SR as u32).unwrap(),
                ],
                zones: vec![zone(0)],
                map: KeyMap::build(&[spec("a")]),
                releases: vec![zone(1)],
                release_map: KeyMap::build(&[spec("b")]),
                level: 1.0,
            }),
        }
    }

    fn engine() -> Engine {
        let mut e = Engine::new(SR);
        e.apply(&Settings {
            room: 0.0,
            volume: 1.0,
            ..Settings::default()
        });
        e.reset();
        e.swap_piano(test_piano());
        e
    }

    fn render(e: &mut Engine, seconds: f32) -> (Vec<f32>, Vec<f32>) {
        let n = (seconds * SR) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        for (cl, cr) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            e.render(cl, cr);
        }
        (l, r)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn plays_and_dampers_stop_it() {
        let mut e = engine();
        e.note_on(60, 1.0);
        let (l, _) = render(&mut e, 0.2);
        assert!(rms(&l) > 0.1, "sounds: {}", rms(&l));
        e.note_off(60);
        let (l, _) = render(&mut e, 1.0);
        assert!(rms(&l[l.len() - 4800..]) < 1e-3, "damped");
        assert!(l.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn sustain_holds_until_the_pedal_lifts() {
        let mut e = engine();
        e.set_sustain(true);
        e.note_on(60, 1.0);
        e.note_off(60);
        let (l, _) = render(&mut e, 0.8);
        assert!(rms(&l[l.len() - 4800..]) > 0.1, "held by the pedal");
        e.set_sustain(false);
        let (l, _) = render(&mut e, 1.0);
        assert!(
            rms(&l[l.len() - 4800..]) < 1e-3,
            "damped when the pedal lifts"
        );
    }

    #[test]
    fn sostenuto_holds_only_keys_down_when_pressed() {
        let mut e = engine();
        e.note_on(48, 1.0);
        e.set_sostenuto(true);
        e.note_on(72, 1.0);
        e.note_off(48);
        e.note_off(72);
        render(&mut e, 1.0);
        let held: Vec<u8> = e
            .voices
            .iter()
            .filter(|v| v.on && v.kind == Kind::Note)
            .map(|v| v.key)
            .collect();
        assert_eq!(held, vec![48]);
    }

    #[test]
    fn top_keys_have_no_dampers() {
        let mut e = engine();
        // the 2 s test sample lasts ~0.45 s this far up
        e.note_on(95, 1.0);
        e.note_off(95);
        let (l, _) = render(&mut e, 0.3);
        assert!(rms(&l[l.len() - 2400..]) > 0.05, "rings on after key up");
    }

    #[test]
    fn velocity_and_curve_set_loudness() {
        let mut e = engine();
        e.note_on(60, 1.0);
        let (loud, _) = render(&mut e, 0.1);
        e.reset();
        e.note_on(60, 0.3);
        let (soft, _) = render(&mut e, 0.1);
        assert!(
            rms(&soft) < rms(&loud) * 0.3,
            "{} vs {}",
            rms(&soft),
            rms(&loud)
        );
    }

    #[test]
    fn pitch_follows_the_key() {
        let mut e = engine();
        e.note_on(81, 1.0); // an octave above the sample: 880 Hz
        let (l, _) = render(&mut e, 0.25);
        let crossings = l.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let hz = crossings as f32 / 0.25;
        assert!((hz - 880.0).abs() < 12.0, "{hz} Hz");
    }

    #[test]
    fn release_noise_plays_on_key_up() {
        let mut e = engine();
        e.note_on(60, 1.0);
        render(&mut e, 0.1);
        e.note_off(60);
        assert!(e.voices.iter().any(|v| v.on && v.kind == Kind::Release));
        e.apply(&Settings {
            release_noise: 0.0,
            room: 0.0,
            volume: 1.0,
            ..Settings::default()
        });
        e.note_on(62, 1.0);
        e.note_off(62);
        let releases = e
            .voices
            .iter()
            .filter(|v| v.on && v.kind == Kind::Release && v.key == 62)
            .count();
        assert_eq!(releases, 0);
    }

    #[test]
    fn polyphony_is_bounded() {
        let mut e = engine();
        e.set_sustain(true);
        for i in 0..400 {
            e.note_on(21 + (i % 88) as u8, 0.8);
            render(&mut e, 0.002);
        }
        assert!(e.active_voices() <= MAX_VOICES);
        let (l, _) = render(&mut e, 0.1);
        assert!(l.iter().all(|s| s.is_finite()));
    }
}
