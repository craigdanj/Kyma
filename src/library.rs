//! A loaded piano: one of Kyma's pianos and its prepared sample library.
//!
//! The library format, loading and sharing between plugin instances are
//! `ichos::sampler::library`; `kyma-prep` writes the libraries.

use crate::pianos::PianoId;
pub use ichos::sampler::{Library, Progress, Zone};
use std::path::Path;
use std::sync::Arc;

/// A piano in memory. Plugin instances in one process share the samples: a
/// second instance choosing the same piano loads nothing.
#[derive(Debug, Clone)]
pub struct Piano {
    pub id: PianoId,
    pub data: Arc<Library>,
}

impl std::ops::Deref for Piano {
    type Target = Library;
    fn deref(&self) -> &Library {
        &self.data
    }
}

/// The piano `id` from its library in `dir`.
pub fn load(id: PianoId, dir: &Path, progress: &Progress) -> Result<Piano, String> {
    ichos::sampler::library::load(dir, progress)
        .map(|data| Piano { id, data })
        .map_err(|e| e.to_string())
}
