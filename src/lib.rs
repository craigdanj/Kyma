//! Klavion: a sampled acoustic piano.
//!
//! The same code runs as a desktop app (`src/main.rs`) and as a CLAP, VST3,
//! LV2 and AU plugin; Ichos provides the formats, audio and MIDI, crug the
//! panel. The pianos are prepared by `klavion-prep` from the downloaded
//! sample libraries (see `scripts/fetch-samples.sh`).

pub mod engine;
pub mod library;
pub mod params;
pub mod pianos;
pub mod prep;
pub mod status;
pub mod ui;

use engine::Engine;
use ichos::prelude::*;
use ichos::{EventReceiver, EventSender, LoadReceiver, LoadStatus, Loader, event_queue, loader};
use library::{Piano, Progress};
use params::PianoParams;
use pianos::PianoId;
use status::Status;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

const CC_SUSTAIN: u8 = 64;
const CC_SOSTENUTO: u8 = 66;
const CC_SOFT: u8 = 67;
const CC_ALL_SOUND_OFF: u8 = 120;
const CC_RESET_CONTROLLERS: u8 = 121;
const CC_ALL_NOTES_OFF: u8 = 123;

/// How often the watcher checks which piano is wanted.
const WATCH: Duration = Duration::from_millis(40);

/// The piano loading machinery, shared by the plugin, its watcher thread
/// and the panel.
#[derive(Debug)]
pub struct Shared {
    loader: Loader<Piano>,
    progress: Arc<Progress>,
    /// `PianoId` index + 1 last asked of the loader; 0 for none, so the
    /// watcher asks again.
    requested: AtomicU32,
    /// The wanted piano isn't installed.
    missing: AtomicBool,
}

impl Shared {
    pub fn status(&self) -> LoadStatus {
        self.loader.status()
    }

    pub fn progress(&self) -> f32 {
        self.progress.fraction()
    }

    /// Whether the selected piano has no prepared library.
    pub fn missing(&self) -> bool {
        self.missing.load(Ordering::Relaxed)
    }

    /// Makes the watcher load the selected piano again (after it was
    /// installed, say).
    pub fn reload(&self) {
        self.requested.store(0, Ordering::Release);
    }

    /// Asks the loader for `piano` if it isn't what was asked last.
    fn want(self: &Arc<Self>, piano: PianoId) {
        let code = piano as u32 + 1;
        if self.requested.swap(code, Ordering::AcqRel) == code {
            return;
        }
        if !piano.is_installed() {
            self.missing.store(true, Ordering::Relaxed);
            return;
        }
        self.missing.store(false, Ordering::Relaxed);
        let progress = self.progress.clone();
        self.loader.load(piano.info().name, move || {
            library::load(piano, &piano.dir(), &progress)
        });
    }
}

/// A thread that loads whichever piano the parameter asks for, so
/// automation, presets and projects switch pianos without the panel open.
#[derive(Debug)]
struct Watcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    fn start(params: Arc<PianoParams>, shared: Arc<Shared>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("klavion-watcher".into())
            .spawn(move || {
                while !flag.load(Ordering::Acquire) {
                    shared.want(params.piano.value());
                    std::thread::sleep(WATCH);
                }
            })
            .ok();
        Self { stop, thread }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[derive(Debug)]
pub struct Klavion {
    params: Arc<PianoParams>,
    shared: Arc<Shared>,
    receiver: LoadReceiver<Piano>,
    /// A loaded piano waiting for this block to fade out.
    pending: Option<Piano>,
    engine: Engine,
    watcher: Option<Watcher>,
    /// Notes from the panel. The GUI end is shared because hosts may close
    /// and reopen the editor; only the GUI thread locks it.
    keyboard_tx: Arc<Mutex<EventSender>>,
    keyboard_rx: EventReceiver,
    status: Arc<Status>,
}

impl Default for Klavion {
    fn default() -> Self {
        let (loader, receiver) = loader();
        let (tx, rx) = event_queue(512);
        Self {
            params: Arc::new(PianoParams::default()),
            shared: Arc::new(Shared {
                loader,
                progress: Arc::default(),
                requested: AtomicU32::new(0),
                missing: AtomicBool::new(false),
            }),
            receiver,
            pending: None,
            engine: Engine::new(48_000.0),
            watcher: None,
            keyboard_tx: Arc::new(Mutex::new(tx)),
            keyboard_rx: rx,
            status: Arc::new(Status::default()),
        }
    }
}

impl Klavion {
    pub fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    fn handle(&mut self, kind: &EventKind) {
        match *kind {
            EventKind::NoteOn { key, velocity, .. } if velocity > 0.0 => {
                self.engine.note_on(key, velocity)
            }
            EventKind::NoteOn { key, .. } | EventKind::NoteOff { key, .. } => {
                self.engine.note_off(key)
            }
            EventKind::ControlChange { cc, value, .. } => match cc {
                CC_SUSTAIN => self.engine.set_sustain(value >= 0.5),
                CC_SOSTENUTO => self.engine.set_sostenuto(value >= 0.5),
                CC_SOFT => self.engine.set_soft(value >= 0.5),
                CC_RESET_CONTROLLERS => {
                    self.engine.set_sustain(false);
                    self.engine.set_sostenuto(false);
                    self.engine.set_soft(false);
                }
                CC_ALL_SOUND_OFF => self.engine.reset(),
                CC_ALL_NOTES_OFF => self.engine.all_notes_off(),
                _ => {}
            },
            _ => {}
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], events: &[Event]) {
        // render up to each event, then apply it: sample-accurate notes
        let frames = left.len();
        let mut start = 0;
        for event in events {
            let at = (event.time as usize).min(frames);
            if at > start {
                self.engine.render(&mut left[start..at], &mut right[start..at]);
                start = at;
            }
            self.handle(&event.kind);
        }
        if start < frames {
            self.engine.render(&mut left[start..], &mut right[start..]);
        }
    }
}

impl Plugin for Klavion {
    const INFO: PluginInfo = PluginInfo {
        name: "Klavion",
        vendor: "Klavion",
        id: "audio.klavion.piano",
        version: env!("CARGO_PKG_VERSION"),
        ..PluginInfo::instrument()
    };
    type Params = PianoParams;

    fn params(&self) -> Arc<PianoParams> {
        self.params.clone()
    }

    fn prepare(&mut self, config: &ProcessConfig) -> bool {
        if config.output_channels != 2 {
            return false;
        }
        self.engine.set_sample_rate(config.sample_rate as f32);
        // the first lock of the loader's mailbox allocates on some platforms
        // (macOS boxes its mutexes lazily): take it here, off the audio thread
        if self.pending.is_none() {
            self.pending = self.receiver.try_recv();
        }
        if self.watcher.is_none() {
            self.watcher = Some(Watcher::start(self.params.clone(), self.shared.clone()));
        }
        true
    }

    fn reset(&mut self) {
        let s = self.params.settings();
        self.engine.apply(&s);
        self.engine.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer<'_, '_>,
        context: &mut ProcessContext<'_>,
    ) -> ProcessStatus {
        while let Some(kind) = self.keyboard_rx.try_recv() {
            self.handle(&kind);
        }
        if self.pending.is_none() {
            self.pending = self.receiver.try_recv();
        }
        if !self.engine.is_active() {
            if let Some(next) = self.pending.take() {
                if let Some(old) = self.engine.swap_piano(next) {
                    self.receiver.retire(old);
                }
            }
        }
        let s = self.params.settings();
        self.engine.apply(&s);

        let frames = buffer.frames();
        let mut channels = buffer.channels_mut();
        let (Some(left), Some(right)) = (channels.next(), channels.next()) else {
            return ProcessStatus::Error("Klavion needs a stereo output");
        };
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        self.render(left, right, context.events);

        if let Some(next) = self.pending.take() {
            // a new piano while notes sound: fade this block out, then swap
            let step = 1.0 / frames.max(1) as f32;
            for i in 0..frames {
                let g = 1.0 - (i + 1) as f32 * step;
                left[i] *= g;
                right[i] *= g;
            }
            if let Some(old) = self.engine.swap_piano(next) {
                self.receiver.retire(old);
            }
        }

        let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        self.status.set_peaks(peak(left), peak(right));
        let engine = &self.engine;
        self.status.set_held(|n| engine.is_key_down(n));
        let (sustain, sostenuto, soft) = engine.pedals();
        self.status.set_pedals(sustain, sostenuto, soft);
        self.status.set_voices(engine.active_voices());
        self.status.set_playing(engine.piano().map(|p| p.id));
        if self.engine.is_active() {
            ProcessStatus::Normal
        } else {
            ProcessStatus::Sleep
        }
    }

    fn editor(&mut self) -> Option<Box<dyn Editor>> {
        Some(ui::editor(ui::Panel::new(
            self.params.clone(),
            self.shared.clone(),
            self.status.clone(),
            self.keyboard_tx.clone(),
        )))
    }
}

ichos::clap::export_clap!(Klavion);
ichos::vst3::export_vst3!(Klavion);
ichos::lv2::export_lv2!(Klavion);
