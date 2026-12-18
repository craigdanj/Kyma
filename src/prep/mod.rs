//! Turns a downloaded source library into a Klavion piano: reads its SFZ
//! (or, for the Iowa set, its file names), trims each sample's silence and
//! inaudible tail, and writes 24-bit FLAC files and a `piano.json`.
//!
//! Used by the `klavion-prep` tool; the plugin never runs this.

pub mod aiff;
pub mod sfz;

use crate::library::{FORMAT, Manifest, ZoneSpec};
use crate::pianos::PianoId;
use ichos::io::{AudioData, FileFormat};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// At most this many velocity layers per note (evenly chosen).
    pub max_layers: usize,
    /// Longest note kept at A0, in seconds; shorter towards the top.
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

/// Level the loudest middle-C sample peaks at, so pianos match.
const TARGET_PEAK_DB: f32 = -8.0;
/// Tails are cut where they fall this far below the sample's peak.
const TAIL_FLOOR_DB: f32 = -72.0;
/// The FLAC encoder's (fixed) block size.
const FLAC_BLOCK: usize = 4096;
/// The cut fades over this long.
const TAIL_FADE: f32 = 0.3;

/// A zone before its audio is converted.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceZone {
    pub path: PathBuf,
    pub offset: u64,
    /// Find the attack and drop the silence before it (unedited recordings).
    pub trim_onset: bool,
    pub lo_key: u8,
    pub hi_key: u8,
    pub root: f32,
    pub lo_vel: u8,
    pub hi_vel: u8,
    pub gain_db: f32,
    pub veltrack: f32,
    pub rt_decay: f32,
    pub release: bool,
    /// Low-pass the sample at this frequency (SFZ `cutoff`).
    pub cutoff: Option<f32>,
}

impl From<sfz::Region> for SourceZone {
    fn from(r: sfz::Region) -> Self {
        Self {
            path: r.sample,
            offset: r.offset,
            trim_onset: false,
            lo_key: r.lo_key,
            hi_key: r.hi_key,
            root: r.root,
            lo_vel: r.lo_vel,
            hi_vel: r.hi_vel,
            gain_db: r.gain_db,
            veltrack: r.veltrack,
            rt_decay: r.rt_decay,
            release: r.release,
            cutoff: r.cutoff,
        }
    }
}

/// Every `.sfz` file under `dir`.
fn find_sfz(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("sfz")) {
                found.push(p);
            }
        }
    }
    found.sort();
    found
}

/// The instrument file to use: the first whose name contains one of
/// `prefer` (in that order), else the first found.
fn pick_sfz(dir: &Path, prefer: &[&str], avoid: &[&str]) -> Result<PathBuf, String> {
    let all = find_sfz(dir);
    let name = |p: &PathBuf| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    let ok: Vec<&PathBuf> = all
        .iter()
        .filter(|p| !avoid.iter().any(|a| name(p).contains(a)))
        .collect();
    for want in prefer {
        if let Some(p) = ok.iter().find(|p| name(p).contains(&want.to_lowercase())) {
            return Ok((*p).clone());
        }
    }
    ok.first()
        .map(|p| (*p).clone())
        .ok_or_else(|| format!("no .sfz instrument in {}", dir.display()))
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
        let Some(key) = sfz::note(parts[2]) else {
            continue;
        };
        zones.push(SourceZone {
            path,
            offset: 0,
            trim_onset: true,
            lo_key: key as u8,
            hi_key: key as u8,
            root: key as f32,
            lo_vel,
            hi_vel,
            gain_db: 0.0,
            // each layer gets a little softer towards its bottom edge
            veltrack: 0.6,
            rt_decay: 0.0,
            release: false,
            cutoff: None,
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
        let path = pick_sfz(src, prefer, avoid)?;
        let regions = sfz::read(&path)?;
        if regions.is_empty() {
            return Err(format!("{} has no playable regions", path.display()));
        }
        Ok(regions.into_iter().map(SourceZone::from).collect())
    };
    match piano {
        PianoId::Iowa => iowa_zones(src),
        // its release group mixes key-up noises with sympathetic string
        // resonances (harm*); Klavion's key noise is the former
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
        // the close microphones: the room is Klavion's own
        PianoId::In162 => sfz(&["close", "piano in 162"], &["pedal"]),
    }
}

/// Keeps at most `max` velocity layers for each key range, evenly spread,
/// and stretches the kept ones over the gaps.
pub fn reduce_layers(zones: Vec<SourceZone>, max: usize) -> Vec<SourceZone> {
    let max = max.max(1);
    let (releases, notes): (Vec<_>, Vec<_>) = zones.into_iter().partition(|z| z.release);
    let mut groups: Vec<((u8, u8), Vec<SourceZone>)> = Vec::new();
    for z in notes {
        match groups.iter_mut().find(|(k, _)| *k == (z.lo_key, z.hi_key)) {
            Some((_, g)) => g.push(z),
            None => groups.push(((z.lo_key, z.hi_key), vec![z])),
        }
    }
    let mut out = Vec::new();
    for (_, mut g) in groups {
        g.sort_by_key(|z| (z.hi_vel, z.lo_vel));
        if g.len() > max {
            let n = g.len();
            let keep: Vec<usize> = if max == 1 {
                vec![n - 1]
            } else {
                (0..max)
                    .map(|k| (k * (n - 1) + (max - 1) / 2) / (max - 1))
                    .collect()
            };
            let mut kept: Vec<SourceZone> = Vec::with_capacity(max);
            for (i, z) in g.into_iter().enumerate() {
                if keep.contains(&i) {
                    kept.push(z);
                }
            }
            g = kept;
        }
        // contiguous ranges: each layer starts above the previous one
        let mut lo = 1u8;
        let last = g.len() - 1;
        for (i, mut z) in g.into_iter().enumerate() {
            z.lo_vel = lo;
            if i == last {
                z.hi_vel = 127;
            }
            lo = z.hi_vel.saturating_add(1).min(127);
            out.push(z);
        }
    }
    out.extend(releases);
    out
}

/// What a conversion produced.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub zones: usize,
    pub releases: usize,
    pub files: usize,
    pub layers: usize,
    /// Memory the piano takes when loaded (16-bit stereo).
    pub bytes: usize,
    pub seconds: f64,
    pub level_db: f32,
}

/// Reads a source sample, whatever its format.
fn read_audio(path: &Path) -> Result<AudioData, String> {
    let is_aiff = path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("aiff") || x.eq_ignore_ascii_case("aif"));
    if is_aiff {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        aiff::read(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    } else {
        ichos::io::read_file(path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Trims a note: the offset, silence before the attack (if asked), the
/// tail below [`TAIL_FLOOR_DB`] and anything past `max_seconds`, fading
/// the end.
pub fn trim(audio: &AudioData, offset: u64, trim_onset: bool, max_seconds: f32) -> AudioData {
    let frames = audio.frames();
    let rate = audio.sample_rate.max(1) as f32;
    let abs_at = |i: usize| {
        audio
            .channels
            .iter()
            .map(|c| c[i].abs())
            .fold(0.0f32, f32::max)
    };
    let mut start = (offset as usize).min(frames);
    let peak = (start..frames).map(abs_at).fold(0.0f32, f32::max);
    if peak <= 0.0 {
        return AudioData {
            sample_rate: audio.sample_rate,
            channels: audio.channels.iter().map(|_| vec![0.0; 1]).collect(),
        };
    }
    if trim_onset {
        // the attack: first sample above −30 dB of the peak, less 3 ms
        if let Some(i) = (start..frames).find(|&i| abs_at(i) > peak * 0.03) {
            start = i.saturating_sub((0.003 * rate) as usize).max(start);
        }
    }
    // the tail ends where the note sinks into the recording's own noise
    // (measured at the very end) or TAIL_FLOOR_DB below the peak
    let win = ((0.05 * rate) as usize).max(1);
    let rms = |from: usize, to: usize| {
        let n = (to - from).max(1) as f32;
        let sum: f32 = (from..to)
            .map(|i| audio.channels.iter().map(|c| c[i] * c[i]).sum::<f32>())
            .sum();
        (sum / (n * audio.channels.len() as f32)).sqrt()
    };
    let noise = if frames - start > 20 * win {
        rms(frames - 8 * win, frames)
    } else {
        0.0
    };
    let floor = (peak * 10f32.powf(TAIL_FLOOR_DB / 20.0))
        .max(noise * 2.0)
        .max(1e-5);
    let mut last = start;
    let mut w = frames;
    while w > start + win {
        if rms(w - win, w) > floor {
            last = w;
            break;
        }
        w -= win;
    }
    let mut end = (last + win).min(frames);
    end = end
        .min(start + (max_seconds.max(0.5) * rate) as usize)
        .max(start + 1);
    let len = end - start;
    let fade = ((TAIL_FADE * rate) as usize).min(len / 4).max(1);
    let channels = audio
        .channels
        .iter()
        .map(|c| {
            let mut v = c[start..end].to_vec();
            for (k, s) in v[len - fade..].iter_mut().enumerate() {
                let t = (k + 1) as f32 / fade as f32;
                *s *= 0.5 * (1.0 + (std::f32::consts::PI * t).cos());
            }
            v
        })
        .collect();
    AudioData {
        sample_rate: audio.sample_rate,
        channels,
    }
}

/// A written file: (frames, sample rate, peak in its first second).
type Written = (usize, u32, f32);

/// One file to convert.
struct Job {
    path: PathBuf,
    offset: u64,
    onset: bool,
    /// Longest kept, in seconds.
    max: f32,
    cutoff: Option<f32>,
    /// Output, relative to the piano's folder.
    name: String,
}

/// A 12 dB/octave low-pass, as SFZ's default filter.
fn low_pass(audio: &mut AudioData, hz: f32) {
    let sr = audio.sample_rate as f64;
    if hz >= audio.sample_rate as f32 * 0.45 {
        return;
    }
    for c in &mut audio.channels {
        let mut f = ichos::dsp::EqBand::new();
        f.set(ichos::dsp::EqShape::LowPass, hz, 0.707, 0.0, sr);
        f.process_block(c);
    }
}

/// The longest a note on `key` is kept.
fn max_len(key: f32, opts: &Options) -> f32 {
    let t = ((key - 21.0) / 87.0).clamp(0.0, 1.0);
    opts.max_seconds * (1.0 - 0.75 * t)
}

fn safe_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    stem.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Converts `piano` from the source library in `src` into `out` (its
/// folder is replaced only once everything succeeded).
pub fn prepare(
    piano: PianoId,
    src: &Path,
    out: &Path,
    opts: &Options,
    log: &(dyn Fn(&str) + Sync),
) -> Result<Report, String> {
    let zones = reduce_layers(source_zones(piano, src)?, opts.max_layers);
    let missing: Vec<_> = zones.iter().filter(|z| !z.path.is_file()).collect();
    if let Some(z) = missing.first() {
        return Err(format!(
            "{} sample files are missing, e.g. {}",
            missing.len(),
            z.path.display()
        ));
    }

    // one output file per distinct (source, offset), named after the source
    let mut jobs: Vec<Job> = Vec::new();
    let mut job_of: HashMap<(PathBuf, u64, Option<u32>), usize> = HashMap::new();
    let mut zone_job = Vec::with_capacity(zones.len());
    for z in &zones {
        let k = (z.path.clone(), z.offset, z.cutoff.map(f32::to_bits));
        let j = *job_of.entry(k).or_insert_with(|| {
            let name = format!("samples/{:04}-{}.flac", jobs.len(), safe_name(&z.path));
            let max = if z.release {
                10.0
            } else {
                max_len(z.root, opts)
            };
            jobs.push(Job {
                path: z.path.clone(),
                offset: z.offset,
                onset: z.trim_onset,
                max,
                cutoff: z.cutoff,
                name,
            });
            jobs.len() - 1
        });
        // a shared file keeps the longest limit asked of it
        let max = if z.release {
            10.0
        } else {
            max_len(z.root, opts)
        };
        jobs[j].max = jobs[j].max.max(max);
        zone_job.push(j);
    }

    let tmp = out.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("samples")).map_err(|e| format!("{}: {e}", tmp.display()))?;

    // (frames, rate, first-second peak) of each written file
    let results: Mutex<Vec<Option<Result<Written, String>>>> = Mutex::new(vec![None; jobs.len()]);
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 12);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(i) else { break };
                    let name = &job.name;
                    let r = read_audio(&job.path).and_then(|a| {
                        let mut a = trim(&a, job.offset, job.onset, job.max);
                        if let Some(hz) = job.cutoff {
                            low_pass(&mut a, hz);
                        }
                        // whole FLAC blocks: the encoder can otherwise end on
                        // a block too short for the decoder to accept
                        let blocks = a.frames().div_ceil(FLAC_BLOCK) * FLAC_BLOCK;
                        for c in &mut a.channels {
                            c.resize(blocks, 0.0);
                        }
                        let n = (a.sample_rate as usize).min(a.frames());
                        let peak = a
                            .channels
                            .iter()
                            .flat_map(|c| &c[..n])
                            .fold(0.0f32, |m, s| m.max(s.abs()));
                        ichos::io::write_file(tmp.join(name), &a, FileFormat::Flac { bits: 24 })
                            .map_err(|e| format!("{name}: {e}"))?;
                        Ok((a.frames(), a.sample_rate, peak))
                    });
                    results.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(r);
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if d.is_multiple_of(25) || d == jobs.len() {
                        log(&format!("  {d}/{} samples", jobs.len()));
                    }
                }
            });
        }
    });
    let mut info = Vec::with_capacity(jobs.len());
    for r in results.into_inner().unwrap_or_else(|e| e.into_inner()) {
        info.push(r.ok_or("a sample wasn't converted")??);
    }

    let spec = |z: &SourceZone, j: usize| ZoneSpec {
        file: jobs[j].name.clone(),
        root: z.root,
        lo_key: z.lo_key,
        hi_key: z.hi_key,
        lo_vel: z.lo_vel,
        hi_vel: z.hi_vel,
        gain_db: z.gain_db,
        veltrack: z.veltrack,
        rt_decay: z.rt_decay,
    };
    let mut manifest = Manifest {
        format: FORMAT,
        piano: piano.info().slug.to_string(),
        level_db: 0.0,
        zones: Vec::new(),
        releases: Vec::new(),
    };
    for (z, &j) in zones.iter().zip(&zone_job) {
        if z.release {
            manifest.releases.push(spec(z, j));
        } else {
            manifest.zones.push(spec(z, j));
        }
    }
    if manifest.zones.is_empty() {
        return Err("no sustained notes".into());
    }

    // level: the loudest layer at middle C peaks at TARGET_PEAK_DB
    let probe = zones
        .iter()
        .zip(&zone_job)
        .filter(|(z, _)| !z.release)
        .min_by_key(|(z, _)| {
            let dist = if (z.lo_key..=z.hi_key).contains(&60) {
                0
            } else {
                z.lo_key.abs_diff(60).min(z.hi_key.abs_diff(60))
            };
            (dist, 255 - z.hi_vel)
        });
    if let Some((z, &j)) = probe {
        let peak_db = 20.0 * info[j].2.max(1e-6).log10() + z.gain_db;
        manifest.level_db = TARGET_PEAK_DB - peak_db;
    }
    manifest.write(&tmp)?;

    if out.exists() {
        std::fs::remove_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    std::fs::rename(&tmp, out).map_err(|e| format!("{}: {e}", out.display()))?;

    let frames: usize = info.iter().map(|i| i.0).sum();
    let mut layers: Vec<(u8, u8)> = manifest
        .zones
        .iter()
        .map(|z| (z.lo_key, z.hi_key))
        .collect();
    let per_key = |k: (u8, u8)| {
        manifest
            .zones
            .iter()
            .filter(|z| (z.lo_key, z.hi_key) == k)
            .count()
    };
    layers.dedup();
    Ok(Report {
        zones: manifest.zones.len(),
        releases: manifest.releases.len(),
        files: jobs.len(),
        layers: layers.into_iter().map(per_key).max().unwrap_or(0),
        bytes: frames * 4,
        seconds: info.iter().map(|i| i.0 as f64 / i.1.max(1) as f64).sum(),
        level_db: manifest.level_db,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn z(lo_vel: u8, hi_vel: u8) -> SourceZone {
        SourceZone {
            path: PathBuf::from(format!("{hi_vel}")),
            offset: 0,
            trim_onset: false,
            lo_key: 60,
            hi_key: 62,
            root: 61.0,
            lo_vel,
            hi_vel,
            gain_db: 0.0,
            veltrack: 0.0,
            rt_decay: 0.0,
            release: false,
            cutoff: None,
        }
    }

    #[test]
    fn layers_are_thinned_evenly_and_stay_contiguous() {
        let zones: Vec<_> = (0..16).map(|i| z(i * 8 + 1, i * 8 + 8)).collect();
        let r = reduce_layers(zones, 8);
        assert_eq!(r.len(), 8);
        assert_eq!(r[0].lo_vel, 1);
        assert_eq!(r.last().unwrap().hi_vel, 127);
        assert_eq!(
            r.last().unwrap().path,
            PathBuf::from("128"),
            "keeps the loudest"
        );
        for w in r.windows(2) {
            assert_eq!(w[1].lo_vel, w[0].hi_vel + 1);
        }
        assert_eq!(reduce_layers(vec![z(1, 60), z(61, 127)], 8).len(), 2);
    }

    #[test]
    fn trim_finds_the_attack_and_cuts_the_tail() {
        let sr = 1_000;
        let mut c = vec![0.0f32; 500];
        c.extend((0..3_000).map(|i| (-(i as f32) / 200.0).exp()));
        c.extend(vec![0.0; 2_000]);
        let a = AudioData {
            sample_rate: sr,
            channels: vec![c],
        };
        let t = trim(&a, 0, true, 60.0);
        assert!(t.frames() > 1_600 && t.frames() < 1_800, "{}", t.frames());
        assert!(t.channels[0][3] > 0.5, "starts at the attack");
        assert_eq!(*t.channels[0].last().unwrap(), 0.0, "fades out");
        let capped = trim(&a, 0, true, 1.0);
        assert_eq!(capped.frames(), 1_000);
    }
}
