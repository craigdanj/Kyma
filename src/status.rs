//! What the audio thread shows the panel: held keys, pedals, levels and
//! voice count. Plain atomics, so neither side ever waits for the other.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

#[derive(Debug, Default)]
struct AtomicF32(AtomicU32);

impl AtomicF32 {
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed);
    }
}

#[derive(Debug, Default)]
pub struct Status {
    peak_l: AtomicF32,
    peak_r: AtomicF32,
    held: [AtomicU64; 2],
    /// Bits: sustain, sostenuto, soft.
    pedals: AtomicU8,
    voices: AtomicU32,
    /// `PianoId` index + 1 of the piano playing; 0 for none.
    playing: AtomicU32,
}

impl Status {
    /// Records the block's peaks; the panel reads and decays them.
    pub fn set_peaks(&self, l: f32, r: f32) {
        self.peak_l.set(self.peak_l.get().max(l));
        self.peak_r.set(self.peak_r.get().max(r));
    }

    /// Peaks since the last call.
    pub fn take_peaks(&self) -> (f32, f32) {
        let p = (self.peak_l.get(), self.peak_r.get());
        self.peak_l.set(0.0);
        self.peak_r.set(0.0);
        p
    }

    pub fn set_held(&self, is_down: impl Fn(u8) -> bool) {
        for (word, bits) in self.held.iter().enumerate() {
            let mut v = 0u64;
            for b in 0..64 {
                if is_down((word * 64 + b) as u8) {
                    v |= 1 << b;
                }
            }
            bits.store(v, Relaxed);
        }
    }

    /// Notes held down, from any source.
    pub fn held(&self, into: &mut Vec<u8>) {
        into.clear();
        for (word, bits) in self.held.iter().enumerate() {
            let v = bits.load(Relaxed);
            for b in 0..64 {
                if v & (1 << b) != 0 {
                    into.push((word * 64 + b) as u8);
                }
            }
        }
    }

    pub fn set_pedals(&self, sustain: bool, sostenuto: bool, soft: bool) {
        self.pedals.store(
            sustain as u8 | (sostenuto as u8) << 1 | (soft as u8) << 2,
            Relaxed,
        );
    }

    /// (sustain, sostenuto, soft)
    pub fn pedals(&self) -> (bool, bool, bool) {
        let p = self.pedals.load(Relaxed);
        (p & 1 != 0, p & 2 != 0, p & 4 != 0)
    }

    pub fn set_voices(&self, n: usize) {
        self.voices.store(n as u32, Relaxed);
    }

    pub fn voices(&self) -> usize {
        self.voices.load(Relaxed) as usize
    }

    pub fn set_playing(&self, piano: Option<crate::pianos::PianoId>) {
        self.playing
            .store(piano.map_or(0, |p| p as u32 + 1), Relaxed);
    }

    pub fn playing(&self) -> Option<crate::pianos::PianoId> {
        use ichos::params::ParamEnum;
        match self.playing.load(Relaxed) {
            0 => None,
            n => Some(crate::pianos::PianoId::from_index(n as usize - 1)),
        }
    }
}
