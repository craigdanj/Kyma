//! A prepared piano library: `piano.json` naming FLAC samples and the keys
//! and velocities each one plays, and loading it into memory for playback.
//!
//! `klavion-prep` writes libraries from the downloaded sources; the plugin
//! only ever reads this one format.

use crate::pianos::PianoId;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// The library's index file.
pub const MANIFEST: &str = "piano.json";
/// Manifest format version.
pub const FORMAT: u32 = 1;

/// Silent frames kept before and after every sample, so 4-point
/// interpolation never reads outside it.
pub const PAD_BEFORE: usize = 1;
pub const PAD_AFTER: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// [`crate::pianos::PianoInfo::slug`].
    pub piano: String,
    /// Overall level, so the pianos play at similar loudness.
    #[serde(default)]
    pub level_db: f32,
    /// Sustained notes.
    pub zones: Vec<ZoneSpec>,
    /// Release (key-up) noises, if the library has them.
    #[serde(default)]
    pub releases: Vec<ZoneSpec>,
}

/// One sample and where on the keyboard it plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneSpec {
    /// Relative to the library folder.
    pub file: String,
    /// The pitch recorded, as a (fractional) MIDI note.
    pub root: f32,
    pub lo_key: u8,
    pub hi_key: u8,
    pub lo_vel: u8,
    pub hi_vel: u8,
    #[serde(default)]
    pub gain_db: f32,
    /// How much quieter soft notes play on top of the velocity layers,
    /// 0..=1 (SFZ `amp_veltrack` / 100).
    #[serde(default)]
    pub veltrack: f32,
    /// Release noises only: how fast they fade the longer the key was held
    /// (dB per second, SFZ `rt_decay`).
    #[serde(default)]
    pub rt_decay: f32,
}

impl Manifest {
    pub fn read(dir: &Path) -> Result<Self, String> {
        let path = dir.join(MANIFEST);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("can't read {}: {e}", path.display()))?;
        let m: Manifest =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if m.format != FORMAT {
            return Err(format!(
                "{} is format {}, this Klavion reads {FORMAT}: prepare it again",
                path.display(),
                m.format
            ));
        }
        if m.zones.is_empty() {
            return Err(format!("{} has no samples", path.display()));
        }
        Ok(m)
    }

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(MANIFEST), text).map_err(|e| e.to_string())
    }
}

/// A stereo sample held as 16-bit integers (half the memory of floats),
/// scaled so its peak uses the full range.
#[derive(Debug, Clone, Default)]
pub struct SampleData {
    left: Vec<i16>,
    right: Vec<i16>,
    /// Multiplies the integers back to the original level.
    scale: f32,
    frames: usize,
    /// The file's sample rate.
    pub rate: f32,
}

impl SampleData {
    /// From one channel (played on both sides) or two.
    pub fn new(channels: &[Vec<f32>], rate: u32) -> Result<Self, String> {
        let left = channels
            .first()
            .filter(|c| !c.is_empty())
            .ok_or("the file has no audio")?;
        let right = channels.get(1).unwrap_or(left);
        let peak = left
            .iter()
            .chain(right)
            .fold(0.0f32, |m, s| m.max(s.abs()))
            .max(1e-9);
        let k = 32767.0 / peak;
        let pack = |c: &[f32]| {
            let mut v = Vec::with_capacity(PAD_BEFORE + left.len() + PAD_AFTER);
            v.resize(PAD_BEFORE, 0);
            v.extend(
                c.iter()
                    .map(|s| (s * k).round().clamp(-32767.0, 32767.0) as i16),
            );
            v.resize(PAD_BEFORE + left.len() + PAD_AFTER, 0);
            v
        };
        Ok(Self {
            left: pack(left),
            right: pack(&right[..left.len().min(right.len())]),
            scale: peak / 32767.0,
            frames: left.len(),
            rate: rate as f32,
        })
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    pub fn bytes(&self) -> usize {
        (self.left.len() + self.right.len()) * 2
    }

    /// The stereo frame at fractional position `pos` (`0..frames`),
    /// interpolated with a 4-point Catmull-Rom spline.
    #[inline]
    pub fn frame(&self, pos: f64) -> (f32, f32) {
        let i = pos as usize;
        let t = (pos - i as f64) as f32;
        let at = i + PAD_BEFORE - 1;
        let l = &self.left[at..at + 4];
        let r = &self.right[at..at + 4];
        (
            catmull_rom(l, t) * self.scale,
            catmull_rom(r, t) * self.scale,
        )
    }
}

#[inline]
fn catmull_rom(x: &[i16], t: f32) -> f32 {
    let (xm1, x0, x1, x2) = (x[0] as f32, x[1] as f32, x[2] as f32, x[3] as f32);
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * t + c2) * t + c1) * t + x0
}

/// A sample placed on the keyboard, ready to play.
#[derive(Debug, Clone)]
pub struct Zone {
    pub sample: u32,
    pub root: f32,
    /// Linear gain.
    pub gain: f32,
    pub veltrack: f32,
    pub rt_decay: f32,
}

/// No zone.
const NONE: u16 = u16::MAX;

/// Which zone plays each key and velocity.
#[derive(Debug, Clone)]
pub struct KeyMap(Vec<u16>);

impl KeyMap {
    /// Every key and velocity gets a zone: the one covering it, else the
    /// same key's nearest velocity layer, else the nearest key's.
    pub fn build(specs: &[ZoneSpec]) -> Self {
        let mut map = vec![NONE; 128 * 128];
        for (z, s) in specs.iter().enumerate().take(NONE as usize) {
            for key in s.lo_key.min(127)..=s.hi_key.min(127) {
                for vel in s.lo_vel.clamp(1, 127)..=s.hi_vel.min(127) {
                    let slot = &mut map[key as usize * 128 + vel as usize];
                    if *slot == NONE {
                        *slot = z as u16;
                    }
                }
            }
        }
        // velocity gaps within a key
        for key in 0..128 {
            let row = &mut map[key * 128..key * 128 + 128];
            let filled: Vec<usize> = (1..128).filter(|&v| row[v] != NONE).collect();
            if filled.is_empty() {
                continue;
            }
            for v in 1..128 {
                if row[v] == NONE {
                    let near = *filled.iter().min_by_key(|&&f| f.abs_diff(v)).unwrap();
                    row[v] = row[near];
                }
            }
            row[0] = row[1];
        }
        // keys with nothing: copy the nearest key that has samples
        let keys: Vec<usize> = (0..128).filter(|&k| map[k * 128 + 1] != NONE).collect();
        if !keys.is_empty() {
            for key in 0..128 {
                if map[key * 128 + 1] == NONE {
                    let near = *keys.iter().min_by_key(|&&k| k.abs_diff(key)).unwrap();
                    map.copy_within(near * 128..near * 128 + 128, key * 128);
                }
            }
        }
        Self(map)
    }

    /// The zone for `key` at `velocity` (1..=127), if the map has any.
    #[inline]
    pub fn get(&self, key: u8, velocity: u8) -> Option<usize> {
        let z = self.0[(key.min(127) as usize) * 128 + velocity.min(127) as usize];
        (z != NONE).then_some(z as usize)
    }
}

/// A piano loaded into memory. Plugin instances in one process share the
/// sample data: a second instance choosing the same piano loads nothing.
#[derive(Debug, Clone)]
pub struct Piano {
    pub id: PianoId,
    pub data: Arc<PianoData>,
}

impl std::ops::Deref for Piano {
    type Target = PianoData;
    fn deref(&self) -> &PianoData {
        &self.data
    }
}

/// Pianos loaded by any instance in this process, while one still uses them.
static LOADED: Mutex<Vec<(PianoId, Weak<PianoData>)>> = Mutex::new(Vec::new());

/// A piano's samples and key maps.
#[derive(Debug)]
pub struct PianoData {
    pub samples: Vec<SampleData>,
    pub zones: Vec<Zone>,
    pub map: KeyMap,
    pub releases: Vec<Zone>,
    pub release_map: KeyMap,
    /// Linear overall level.
    pub level: f32,
}

impl PianoData {
    pub fn has_releases(&self) -> bool {
        !self.releases.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.samples.iter().map(SampleData::bytes).sum()
    }
}

/// How far a load has got, for the panel.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicU32,
    pub total: AtomicU32,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0.0;
        }
        self.done.load(Ordering::Relaxed) as f32 / total as f32
    }
}

/// The piano `id` from `dir`: shared if another instance has it loaded,
/// else read from disk.
pub fn load(id: PianoId, dir: &Path, progress: &Progress) -> Result<Piano, String> {
    let shared = {
        let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        loaded.retain(|(_, w)| w.strong_count() > 0);
        loaded
            .iter()
            .find(|(p, _)| *p == id)
            .and_then(|(_, w)| w.upgrade())
    };
    if let Some(data) = shared {
        progress.total.store(1, Ordering::Relaxed);
        progress.done.store(1, Ordering::Relaxed);
        return Ok(Piano { id, data });
    }
    let data = Arc::new(read(dir, progress)?);
    LOADED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((id, Arc::downgrade(&data)));
    Ok(Piano { id, data })
}

/// Reads a prepared piano from `dir`, decoding its samples on several threads.
pub fn read(dir: &Path, progress: &Progress) -> Result<PianoData, String> {
    let manifest = Manifest::read(dir)?;
    // each file once, even if several zones play it
    let mut files: Vec<&str> = manifest
        .zones
        .iter()
        .chain(&manifest.releases)
        .map(|z| z.file.as_str())
        .collect();
    files.sort_unstable();
    files.dedup();
    progress.total.store(files.len() as u32, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);

    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 8);
    let next = AtomicU32::new(0);
    let mut slots: Vec<Option<Result<SampleData, String>>> = vec![None; files.len()];
    let results = Mutex::new(&mut slots);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                    if i >= files.len() {
                        break;
                    }
                    let path = dir.join(files[i]);
                    let sample = ichos::io::read_file(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))
                        .and_then(|a| SampleData::new(&a.channels, a.sample_rate));
                    results.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(sample);
                    progress.done.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    let mut samples = Vec::with_capacity(files.len());
    for slot in slots {
        samples.push(slot.ok_or("a sample wasn't loaded")??);
    }
    let place = |specs: &[ZoneSpec]| -> Vec<Zone> {
        specs
            .iter()
            .map(|z| Zone {
                sample: files.binary_search(&z.file.as_str()).unwrap_or(0) as u32,
                root: z.root,
                gain: ichos::dsp::db_to_gain(z.gain_db),
                veltrack: z.veltrack.clamp(0.0, 1.0),
                rt_decay: z.rt_decay.max(0.0),
            })
            .collect()
    };
    Ok(PianoData {
        zones: place(&manifest.zones),
        map: KeyMap::build(&manifest.zones),
        releases: place(&manifest.releases),
        release_map: KeyMap::build(&manifest.releases),
        samples,
        level: ichos::dsp::db_to_gain(manifest.level_db),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(lo_key: u8, hi_key: u8, lo_vel: u8, hi_vel: u8) -> ZoneSpec {
        ZoneSpec {
            file: format!("{lo_key}-{lo_vel}.flac"),
            root: lo_key as f32,
            lo_key,
            hi_key,
            lo_vel,
            hi_vel,
            gain_db: 0.0,
            veltrack: 0.0,
            rt_decay: 0.0,
        }
    }

    #[test]
    fn map_covers_and_fills_gaps() {
        // two layers on 60..=62, one on 70 only up to velocity 80
        let specs = [
            zone(60, 62, 1, 64),
            zone(60, 62, 65, 127),
            zone(70, 70, 1, 80),
        ];
        let map = KeyMap::build(&specs);
        assert_eq!(map.get(61, 10), Some(0));
        assert_eq!(map.get(61, 100), Some(1));
        assert_eq!(map.get(70, 120), Some(2), "nearest layer of the same key");
        assert_eq!(map.get(0, 100), Some(1), "nearest key below");
        assert_eq!(map.get(127, 5), Some(2), "nearest key above");
        assert_eq!(map.get(66, 100), Some(1), "between: nearer to 62");
        assert_eq!(KeyMap::build(&[]).get(60, 60), None);
    }

    #[test]
    fn samples_round_trip_and_interpolate() {
        let ramp: Vec<f32> = (0..100).map(|i| i as f32 / 400.0).collect();
        let s = SampleData::new(std::slice::from_ref(&ramp), 44_100).unwrap();
        assert_eq!(s.frames(), 100);
        let (l, r) = s.frame(40.5);
        assert!((l - 40.5 / 400.0).abs() < 1e-3, "{l}");
        assert_eq!(l, r, "mono plays on both sides");
    }
}
