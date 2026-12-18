//! Turns a downloaded source library into a Kyma piano. What's particular to
//! each piano lives here: which of its SFZ instruments to use, the Iowa set's
//! file names, Salamander's resonance samples. The conversion itself
//! (trimming, layer thinning, level matching, writing FLAC and the manifest)
//! is `ichos::sampler::prep`.
//!
//! Used by the `kyma-prep` tool; the plugin never runs this.

use crate::pianos::PianoId;
use ichos::sampler::prep::{self, BuildReport, BuildSettings, SourceZone};
use ichos::sampler::sfz;
use std::path::Path;

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// At most this many velocity layers per note (evenly chosen).
    pub max_layers: usize,
    /// Longest note kept at A0, in seconds; a quarter of that at C8.
    pub max_seconds: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_layers: 8,
            max_seconds: 24.0,
        }
    }
}

impl Options {
    fn settings(&self) -> BuildSettings {
        BuildSettings {
            max_layers: self.max_layers,
            max_seconds: self.max_seconds,
            max_seconds_top: self.max_seconds * 0.25,
            ..BuildSettings::default()
        }
    }
}

/// The Iowa set: `Piano.<pp|mf|ff>.<note><octave>.aiff`, one note a file.
fn iowa_zones(dir: &Path) -> Result<Vec<SourceZone>, String> {
    let mut zones = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries.flatten() {
        let path = e.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let parts: Vec<&str> = name.split('.').collect();
        if parts.len() != 4 || parts[0] != "Piano" || !parts[3].eq_ignore_ascii_case("aiff") {
            continue;
        }
        let (lo_vel, hi_vel) = match parts[1] {
            "pp" => (1, 50),
            "mf" => (51, 95),
            "ff" => (96, 127),
            _ => continue,
        };
        let Some(key) = sfz::note(parts[2]).filter(|k| (0..=127).contains(k)) else {
            continue;
        };
        zones.push(SourceZone {
            path,
            // unedited recordings: find each attack
            trim_onset: true,
            lo_key: key as u8,
            hi_key: key as u8,
            root: key as f32,
            lo_vel,
            hi_vel,
            // each layer gets a little softer towards its bottom edge
            veltrack: 0.6,
            ..SourceZone::default()
        });
    }
    if zones.is_empty() {
        return Err(format!("no Piano.*.aiff files in {}", dir.display()));
    }
    zones.sort_by_key(|a| (a.lo_key, a.lo_vel));
    Ok(zones)
}

/// The zones of `piano`'s source library in `src`.
pub fn source_zones(piano: PianoId, src: &Path) -> Result<Vec<SourceZone>, String> {
    let sfz = |prefer: &[&str], avoid: &[&str]| -> Result<Vec<SourceZone>, String> {
        let path = sfz::pick(src, prefer, avoid).map_err(|e| e.to_string())?;
        let regions = sfz::read(&path).map_err(|e| e.to_string())?;
        if regions.is_empty() {
            return Err(format!("{} has no playable regions", path.display()));
        }
        Ok(regions.into_iter().map(SourceZone::from).collect())
    };
    match piano {
        PianoId::Iowa => iowa_zones(src),
        // its release group mixes key-up noises with sympathetic string
        // resonances (harm*); Kyma's key noise is the former
        PianoId::Salamander => Ok(sfz(&["salamander grand piano v3"], &[])?
            .into_iter()
            .filter(|z| {
                let name = z
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                !(z.release && name.starts_with("harm"))
            })
            .collect()),
        PianoId::Splendid => sfz(&["splendid grand piano"], &[]),
        PianoId::Maestro => sfz(&["maestro concert grand"], &[]),
        PianoId::UprightKw => sfz(&["uprightpianokw"], &["small"]),
    }
}

/// Converts `piano` from the source library in `src` into `out` (its
/// folder is replaced only once everything succeeded).
pub fn prepare(
    piano: PianoId,
    src: &Path,
    out: &Path,
    opts: &Options,
    log: &(dyn Fn(&str) + Sync),
) -> Result<BuildReport, String> {
    let zones = source_zones(piano, src)?;
    let progress = |done: usize, total: usize| {
        if done.is_multiple_of(25) || done == total {
            log(&format!("  {done}/{total} samples"));
        }
    };
    prep::build(piano.info().slug, zones, out, &opts.settings(), &progress)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iowa_names() {
        let dir = std::env::temp_dir().join(format!("kyma-iowa-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in [
            "Piano.ff.C4.aiff",
            "Piano.pp.A0.aiff",
            "Piano.xx.C4.aiff",
            "notes.txt",
        ] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let z = iowa_zones(&dir).unwrap();
        assert_eq!(z.len(), 2);
        assert_eq!((z[0].lo_key, z[0].lo_vel, z[0].hi_vel), (21, 1, 50));
        assert_eq!((z[1].lo_key, z[1].lo_vel, z[1].trim_onset), (60, 96, true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn options_shorten_high_notes() {
        let s = Options::default().settings();
        assert_eq!(s.max_len(21.0), 24.0);
        assert_eq!(s.max_len(108.0), 6.0);
    }
}
