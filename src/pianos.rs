//! The six pianos Klavion plays, and where their prepared libraries live.

use ichos::params::ParamEnum;
use std::path::PathBuf;

/// One of the sampled pianos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PianoId {
    Salamander,
    Iowa,
    UprightKw,
    In162,
    Splendid,
    Maestro,
}

/// Who recorded a piano, and on what terms.
#[derive(Debug, Clone, Copy)]
pub struct PianoInfo {
    /// Folder name under the pianos directory and the `fetch-samples.sh` set.
    pub slug: &'static str,
    pub name: &'static str,
    /// The instrument that was recorded.
    pub instrument: &'static str,
    pub credit: &'static str,
    pub license: &'static str,
    pub url: &'static str,
}

impl PianoId {
    pub const ALL: [PianoId; 6] = [
        PianoId::Salamander,
        PianoId::Iowa,
        PianoId::UprightKw,
        PianoId::In162,
        PianoId::Splendid,
        PianoId::Maestro,
    ];

    pub fn info(self) -> PianoInfo {
        match self {
            PianoId::Salamander => PianoInfo {
                slug: "salamander",
                name: "Salamander Grand",
                instrument: "Yamaha C5 grand",
                credit: "Alexander Holm",
                license: "CC BY 3.0",
                url: "https://github.com/sfzinstruments/SalamanderGrandPiano",
            },
            PianoId::Iowa => PianoInfo {
                slug: "iowa",
                name: "Iowa Steinway",
                instrument: "Steinway & Sons Model B",
                credit: "University of Iowa Electronic Music Studios",
                license: "Free to use (MIS)",
                url: "https://theremin.music.uiowa.edu/MISpiano.html",
            },
            PianoId::UprightKw => PianoInfo {
                slug: "upright-kw",
                name: "Upright KW",
                instrument: "Kawai upright",
                credit: "FreePats",
                license: "CC0",
                url: "https://freepats.zenvoid.org/Piano/acoustic-grand-piano.html",
            },
            PianoId::In162 => PianoInfo {
                slug: "in162",
                name: "Piano in 162",
                instrument: "Steinway Model B",
                credit: "Ivy Audio",
                license: "Free for any use",
                url: "https://ivyaudio.com/Piano-in-162",
            },
            PianoId::Splendid => PianoInfo {
                slug: "splendid",
                name: "Splendid Grand",
                instrument: "Steinway grand (AKAI)",
                credit: "AKAI Professional, sfzinstruments",
                license: "Public domain",
                url: "https://github.com/sfzinstruments/SplendidGrandPiano",
            },
            PianoId::Maestro => PianoInfo {
                slug: "maestro",
                name: "Maestro Concert Grand",
                instrument: "Yamaha CF-3 concert grand",
                credit: "Mats Helgesson",
                license: "Free (Maestro licence)",
                url: "https://github.com/sfzinstruments/MatsHelgesson.MaestroConcertGrandPiano",
            },
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.info().slug == slug)
    }

    /// Where this piano's prepared library is (`piano.json` and its samples).
    pub fn dir(self) -> PathBuf {
        pianos_dir().join(self.info().slug)
    }

    /// Whether its prepared library is there.
    pub fn is_installed(self) -> bool {
        self.dir().join(crate::library::MANIFEST).is_file()
    }
}

impl ParamEnum for PianoId {
    const NAMES: &'static [&'static str] = &[
        "Salamander Grand",
        "Iowa Steinway",
        "Upright KW",
        "Piano in 162",
        "Splendid Grand",
        "Maestro Concert Grand",
    ];
    fn from_index(index: usize) -> Self {
        Self::ALL[index.min(Self::ALL.len() - 1)]
    }
    fn index(self) -> usize {
        self as usize
    }
}

/// Klavion's data folder: `$KLAVION_DATA`, or the system's per-user
/// application data folder.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("KLAVION_DATA").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = || {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
    };
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Klavion")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(home)
            .join("Klavion")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".local/share"))
            .join("klavion")
    }
}

/// Prepared pianos: one folder per piano.
pub fn pianos_dir() -> PathBuf {
    data_dir().join("pianos")
}

/// Downloaded source libraries (see `scripts/fetch-samples.sh`).
pub fn sources_dir() -> PathBuf {
    std::env::var_os("KLAVION_SOURCES")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir().join("sources"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_slugs_and_indices_agree() {
        for (i, p) in PianoId::ALL.into_iter().enumerate() {
            assert_eq!(p.index(), i);
            assert_eq!(PianoId::from_index(i), p);
            assert_eq!(PianoId::NAMES[i], p.info().name);
            assert_eq!(PianoId::from_slug(p.info().slug), Some(p));
        }
    }
}
