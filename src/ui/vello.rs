//! The piano's front panel drawn with Vello: GPU vector graphics in the
//! Ichos skeuomorphic skin. The crug panel in [`super`] opens instead where
//! Vello can't run.

use crate::Shared;
use crate::params::PianoParams;
use crate::pianos::PianoId;
use crate::status::Status;
use ichos::gui::egui::{self, Key};
use ichos::gui::{PresetBar, undo_buttons};
use ichos::params::{FloatParam, Param, ParamEnum};
use ichos::prelude::*;
use ichos::vello::skin::{ButtonLook, ButtonShape, Interaction};
use ichos::vello::{
    Align2, Chassis, Color32, Keyboard, Knob, Led, Meter, Module, NoteEvent, PillButton, Pos2,
    Rect, Theme, Ui, Vec2, VelloEditor, WindowIcon, layout,
};
use ichos::{EventSender, LoadStatus, PresetLibrary};
use std::sync::Mutex;

/// Window size (logical pixels).
pub const SIZE: (u32, u32) = super::SIZE;

/// The smallest the window can be scaled to, as a fraction of [`SIZE`].
const MIN_SCALE: f32 = 0.75;

/// Accents: warm ivory-gold for the piano, blue for the room, green for
/// the pedals.
const GOLD: Color32 = Color32::from_rgb(236, 196, 120);
const BLUE: Color32 = Color32::from_rgb(110, 170, 255);
const GREEN: Color32 = Color32::from_rgb(120, 210, 140);
const RED: Color32 = Color32::from_rgb(240, 100, 80);

/// The full 88 keys.
const LOW_KEY: u8 = 21;
const HIGH_KEY: u8 = 108;

/// The computer keys that play notes, a semitone apart from C.
const PLAY_KEYS: [Key; 17] = [
    Key::A,
    Key::W,
    Key::S,
    Key::E,
    Key::D,
    Key::F,
    Key::T,
    Key::G,
    Key::Y,
    Key::H,
    Key::U,
    Key::J,
    Key::K,
    Key::O,
    Key::L,
    Key::P,
    Key::Semicolon,
];

const CC_SUSTAIN: u8 = 64;
const CC_SOSTENUTO: u8 = 66;
const CC_SOFT: u8 = 67;

/// The theme the panel is drawn in.
pub fn theme() -> Theme {
    Theme::skeuomorphic()
}

/// Everything the panel keeps between frames.
pub struct Panel {
    params: Arc<PianoParams>,
    shared: Arc<Shared>,
    status: Arc<Status>,
    tx: Arc<Mutex<EventSender>>,
    presets: PresetBar,
    /// Notes held anywhere (MIDI, mouse, computer keys), from the engine.
    held: Vec<u8>,
    /// Computer keys down, with the note each started.
    typing: Vec<(Key, u8)>,
    octave: i32,
    /// Velocity for mouse and computer-key notes.
    velocity: f32,
    /// Pedals pressed on the panel (the engine also takes MIDI pedals):
    /// soft, sostenuto, sustain.
    pedal: [bool; 3],
    space_sustain: bool,
    meter: (f32, f32),
}

impl std::fmt::Debug for Panel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Panel").finish_non_exhaustive()
    }
}

impl Panel {
    pub fn new(
        params: Arc<PianoParams>,
        shared: Arc<Shared>,
        status: Arc<Status>,
        tx: Arc<Mutex<EventSender>>,
    ) -> Self {
        let library = PresetLibrary::new(&crate::Kyma::INFO, Vec::new());
        Self {
            params,
            shared,
            status,
            tx,
            presets: PresetBar::new(library),
            held: Vec::with_capacity(128),
            typing: Vec::new(),
            octave: 0,
            velocity: 0.7,
            pedal: [false; 3],
            space_sustain: false,
            meter: (0.0, 0.0),
        }
    }

    fn send(&self, kind: EventKind) {
        if let Ok(mut tx) = self.tx.lock() {
            tx.send(kind);
        }
    }

    fn note(&self, key: u8, on: bool, velocity: f32) {
        self.send(if on {
            EventKind::NoteOn {
                channel: 0,
                key,
                velocity,
                note_id: -1,
            }
        } else {
            EventKind::NoteOff {
                channel: 0,
                key,
                velocity: 0.0,
                note_id: -1,
            }
        });
    }

    fn cc(&self, cc: u8, on: bool) {
        self.send(EventKind::ControlChange {
            channel: 0,
            cc,
            value: if on { 1.0 } else { 0.0 },
        });
    }

    /// Draws the whole panel; called every frame.
    pub fn show(&mut self, ui: &mut Ui<'_>) {
        self.computer_keys(ui);
        self.status.held(&mut self.held);
        let peaks = self.status.take_peaks();
        let fall = 0.88;
        self.meter = (
            peaks.0.max(self.meter.0 * fall),
            peaks.1.max(self.meter.1 * fall),
        );

        let inside = Chassis::new().show(ui, ui.rect());
        let (header, rest) = layout::split_top(inside, 30.0, 12.0);
        let (top, keys) = layout::split_top(rest, 292.0, 12.0);
        self.header(ui, header);
        let (pianos, modules) = layout::split_left(top, 400.0, 12.0);
        self.pianos(ui, pianos);
        let rows = layout::rows(modules, 2, 12.0);
        let [touch, tuning] = layout::columns_weighted(rows[0], &[4.0, 2.3], 12.0)[..] else {
            return;
        };
        let [sound, output] = layout::columns_weighted(rows[1], &[4.0, 2.3], 12.0)[..] else {
            return;
        };
        self.touch(ui, touch);
        self.tuning(ui, tuning);
        self.sound(ui, sound);
        self.output(ui, output);
        self.keys(ui, keys);
    }

    fn header(&mut self, ui: &mut Ui<'_>, rect: Rect) {
        let theme = ui.theme().clone();
        let title = theme.typography.heading(1.5).color(GOLD);
        let end = ui.text(rect.left_center(), Align2::LEFT_CENTER, "KYMA", &title);
        let dim = theme.typography.label().color(theme.palette.text_dim);
        let end = ui.text(
            end.right_center() + Vec2::new(14.0, 1.0),
            Align2::LEFT_CENTER,
            "SAMPLED PIANO",
            &dim,
        );
        let (rest, undo) = layout::split_right(rect, 70.0, 8.0);
        let presets = Rect::from_min_max(Pos2::new(end.right() + 24.0, rest.top()), rest.max);
        let presets = Rect::from_min_size(
            presets.min,
            Vec2::new(presets.width().min(420.0), presets.height()),
        );
        let (params, bar) = (&self.params, &mut self.presets);
        ui.egui_in("presets", presets, |ui| bar.show(ui, &**params, None));
        ui.egui_in("undo", undo, |ui| undo_buttons(ui, &**params));
    }

    /// The five pianos, the selected one's credits and its loading state.
    fn pianos(&mut self, ui: &mut Ui<'_>, rect: Rect) {
        let param = &self.params.piano;
        let selected = param.value();
        let module = Module::new("PIANO").show(ui, rect);
        let body = module.body;

        // three buttons to a row
        let (w, h, gap) = ((body.width() - 16.0) / 3.0, 40.0, 8.0);
        for (i, p) in PianoId::ALL.into_iter().enumerate() {
            let at = body.min + Vec2::new((i % 3) as f32 * (w + gap), (i / 3) as f32 * (h + gap));
            let mut on = p == selected;
            let accent = if p.is_installed() { GOLD } else { RED };
            let r = PillButton::toggle(short_name(p), &mut on)
                .accent(accent)
                .size(Vec2::new(w, h))
                .tooltip(if p.is_installed() {
                    "Play this piano"
                } else {
                    "Not installed yet: click for how to fetch its samples"
                })
                .show(ui, at);
            if r.clicked && p != selected {
                let n = p.index() as f32 / (PianoId::ALL.len() - 1) as f32;
                let host = ui.host();
                host.begin_edit(param);
                host.set_param(param, n);
                host.end_edit(param);
            }
        }

        let theme = ui.theme().clone();
        let dim = theme.typography.label().color(theme.palette.text_dim);
        let info = selected.info();
        let mut y = body.top() + 2.0 * (h + gap) + 6.0;
        let text = |ui: &mut Ui<'_>, y: &mut f32, s: &str, style: &ichos::vello::TextStyle| {
            let r = ui.text(Pos2::new(body.left(), *y), Align2::LEFT_TOP, s, style);
            *y = r.bottom() + 6.0;
        };
        text(
            ui,
            &mut y,
            info.instrument,
            &theme.typography.value(15.0).color(GOLD),
        );
        text(
            ui,
            &mut y,
            &format!("Recorded by {}  ·  {}", info.credit, info.license),
            &dim,
        );

        // where it's at
        let status = self.shared.status();
        let loading = matches!(status, LoadStatus::Loading(_));
        let (lamp, line, color) = if self.shared.missing() {
            (0.0, "Not prepared on this computer".to_string(), RED)
        } else if loading {
            let pct = (self.shared.progress() * 100.0).round();
            (0.5, format!("Loading {pct:.0}%"), GOLD)
        } else if let LoadStatus::Failed { error, .. } = &status {
            (0.0, format!("Couldn't load: {error}"), RED)
        } else if self.status.playing() == Some(selected) {
            (
                1.0,
                format!("Ready  ·  {} voices", self.status.voices()),
                GREEN,
            )
        } else {
            (0.5, "Switching after the notes stop…".to_string(), GOLD)
        };
        y += 4.0;
        Led::new(lamp)
            .color(color)
            .show_at(ui, Pos2::new(body.left() + 6.0, y + 8.0));
        ui.text(
            Pos2::new(body.left() + 20.0, y + 8.0),
            Align2::LEFT_CENTER,
            &line,
            &theme.typography.label().color(color),
        );
        y += 24.0;
        if loading {
            let bar = Rect::from_min_size(Pos2::new(body.left(), y), Vec2::new(body.width(), 8.0));
            Meter::new(self.shared.progress()).show(ui, bar);
            y = bar.bottom() + 8.0;
        }
        if self.shared.missing() {
            let slug = info.slug;
            for line in [
                "Download and prepare it from the Kyma folder:".to_string(),
                format!("scripts/fetch-samples.sh {slug}"),
                format!("cargo run --release --bin kyma-prep {slug}"),
            ] {
                text(ui, &mut y, &line, &dim);
            }
            if PillButton::new("CHECK AGAIN")
                .accent(GOLD)
                .tooltip("Look for the samples again once you've fetched them")
                .show(ui, Pos2::new(body.left(), y + 2.0))
                .clicked
            {
                self.shared.reload();
            }
        }
    }

    fn touch(&mut self, ui: &mut Ui<'_>, rect: Rect) {
        let p = self.params.clone();
        let module = Module::new("TOUCH").show(ui, rect);
        knob_row(
            ui,
            module.body,
            &[
                (
                    &p.dynamics,
                    "DYNAMICS",
                    "How far apart soft and loud notes are in level",
                ),
                (
                    &p.touch,
                    "TOUCH",
                    "The velocity curve: turn left for a light touch that plays loud easily, right for a heavy one",
                ),
                (
                    &p.damper,
                    "DAMPERS",
                    "How quickly notes stop when you let go of the keys",
                ),
                (
                    &p.release_noise,
                    "KEY NOISE",
                    "The sound of the keys and dampers coming back up",
                ),
            ],
            GOLD,
        );
    }

    fn tuning(&mut self, ui: &mut Ui<'_>, rect: Rect) {
        let p = self.params.clone();
        let module = Module::new("TUNING").show(ui, rect);
        let cells = layout::columns(module.body, 2, 6.0);
        Knob::new(&p.a4)
            .arc(true)
            .accent(GOLD)
            .label("A4")
            .tooltip("Concert pitch: the frequency of the A above middle C")
            .show_labelled(ui, cells[0]);
        Knob::new(&p.transpose)
            .arc(true)
            .bipolar()
            .accent(GOLD)
            .label("TRANSPOSE")
            .tooltip("Shifts everything you play by semitones")
            .show_labelled(ui, cells[1]);
    }

    fn sound(&mut self, ui: &mut Ui<'_>, rect: Rect) {
        let p = self.params.clone();
        let module = Module::new("SOUND").show(ui, rect);
        let cells = layout::columns(module.body, 4, 6.0);
        Knob::new(&p.tone)
            .arc(true)
            .bipolar()
            .accent(BLUE)
            .label("TONE")
            .tooltip("Darker to the left, brighter to the right")
            .formatter(|v| {
                if v.abs() < 0.02 {
                    "NEUTRAL".to_string()
                } else if v > 0.0 {
                    format!("BRIGHT {:.0}%", v * 100.0)
                } else {
                    format!("DARK {:.0}%", -v * 100.0)
                }
            })
            .show_labelled(ui, cells[0]);
        for ((param, label, tip), cell) in [
            (&p.width, "WIDTH", "Stereo width"),
            (&p.room, "ROOM", "How much of the room you hear"),
            (&p.room_size, "DECAY", "How long the room rings on"),
        ]
        .into_iter()
        .zip(&cells[1..])
        {
            Knob::new(param)
                .arc(true)
                .accent(BLUE)
                .label(label)
                .tooltip(tip)
                .show_labelled(ui, *cell);
        }
    }

    fn output(&mut self, ui: &mut Ui<'_>, rect: Rect) {
        let p = self.params.clone();
        let module = Module::new("OUTPUT").show(ui, rect);
        let (knob, meters) = layout::split_right(module.body, 34.0, 10.0);
        Knob::new(&p.volume)
            .arc(true)
            .accent(GOLD)
            .label("VOLUME")
            .tooltip("Output level")
            .show_labelled(ui, knob);
        let bars = layout::columns(meters, 2, 4.0);
        let db = |x: f32| 20.0 * x.max(1e-6).log10();
        Meter::db(db(self.meter.0), -48.0)
            .segments(16)
            .show(ui, bars[0]);
        Meter::db(db(self.meter.1), -48.0)
            .segments(16)
            .show(ui, bars[1]);
    }

    fn keys(&mut self, ui: &mut Ui<'_>, rect: Rect) {
        let module = Module::new("").show(ui, rect);
        let body = module.rect.shrink2(Vec2::new(16.0, 12.0));
        let (controls, keyboard) = layout::split_top(body, 34.0, 10.0);

        // pedals: lit by the pedal itself, from here, MIDI or the space bar
        let (sustain, sostenuto, soft) = self.status.pedals();
        let (pedals, rest) = layout::split_left(controls, 3.0 * 104.0 + 2.0 * 8.0, 16.0);
        let cells = layout::columns(pedals, 3, 8.0);
        for (i, (label, cc, lit)) in [
            ("SOFT", CC_SOFT, soft),
            ("SOSTENUTO", CC_SOSTENUTO, sostenuto),
            ("SUSTAIN", CC_SUSTAIN, sustain),
        ]
        .into_iter()
        .enumerate()
        {
            if pedal_button(ui, cells[i], label, lit) {
                self.pedal[i] = !self.pedal[i];
                let down = self.pedal[i] || (cc == CC_SUSTAIN && self.space_sustain);
                self.cc(cc, down);
            }
        }

        // velocity for the mouse and computer keys, and how to play
        let (velocity, hint) = layout::split_left(rest, 150.0, 18.0);
        let centre = Pos2::new(velocity.left() + 17.0, velocity.center().y);
        Knob::value(&mut self.velocity, 0.05..=1.0)
            .accent(GOLD)
            .diameter(32.0)
            .default_value(0.7)
            .no_label()
            .show(ui, centre);
        let theme = ui.theme().clone();
        let label = theme.typography.label().color(theme.palette.text);
        let dim = theme.typography.label().color(theme.palette.text_dim);
        let rows = layout::rows(velocity, 2, 0.0);
        let x = velocity.left() + 42.0;
        ui.text(
            Pos2::new(x, rows[0].center().y),
            Align2::LEFT_CENTER,
            "VELOCITY",
            &label,
        );
        ui.text(
            Pos2::new(x, rows[1].center().y),
            Align2::LEFT_CENTER,
            &format!("{:.0}  mouse & keys", self.velocity * 127.0),
            &dim,
        );
        let octave = if self.octave == 0 {
            String::new()
        } else {
            format!("  (octave {:+})", self.octave)
        };
        let rows = layout::rows(hint, 2, 0.0);
        ui.text_in(
            rows[0],
            Align2::LEFT_CENTER,
            "Play with a MIDI keyboard, the mouse, or the computer keys:",
            &dim,
        );
        ui.text_in(
            rows[1],
            Align2::LEFT_CENTER,
            &format!(
                "A W S E D F T G Y H U J K O L P ;  —  Z / X octave, Shift softer, Space sustain{octave}"
            ),
            &dim,
        );

        let (_, events) = Keyboard::new(LOW_KEY..=HIGH_KEY)
            .held(&self.held)
            .highlight_color(GOLD)
            .show(ui, keyboard);
        for e in events {
            match e {
                NoteEvent::On { note, .. } => self.note(note, true, self.velocity),
                NoteEvent::Off { note } => self.note(note, false, 0.0),
            }
        }
    }

    /// Plays notes from the computer keyboard (A W S E D … ;): Z and X change
    /// octave, Space holds the sustain pedal. Not while a text field has the
    /// keyboard.
    fn computer_keys(&mut self, ui: &mut Ui<'_>) {
        let ctx = ui.egui().clone();
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (events, focused) = ctx.input(|i| (i.events.clone(), i.focused));
        for e in events {
            let egui::Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
                ..
            } = e
            else {
                continue;
            };
            if repeat || modifiers.command || modifiers.ctrl || modifiers.alt {
                continue;
            }
            if key == Key::Space {
                if pressed != self.space_sustain {
                    self.space_sustain = pressed;
                    self.cc(CC_SUSTAIN, pressed || self.pedal[2]);
                }
                continue;
            }
            if pressed {
                match key {
                    Key::Z => self.octave = (self.octave - 1).max(-3),
                    Key::X => self.octave = (self.octave + 1).min(3),
                    _ => {
                        if let Some(i) = PLAY_KEYS.iter().position(|k| *k == key) {
                            let note = (60 + 12 * self.octave + i as i32).clamp(0, 127) as u8;
                            if !self.typing.iter().any(|(k, _)| *k == key) {
                                self.typing.push((key, note));
                                let v = if modifiers.shift {
                                    self.velocity * 0.5
                                } else {
                                    self.velocity
                                };
                                self.note(note, true, v);
                            }
                        }
                    }
                }
            } else if let Some(i) = self.typing.iter().position(|(k, _)| *k == key) {
                let (_, note) = self.typing.swap_remove(i);
                self.note(note, false, 0.0);
            }
        }
        // the window lost focus with keys down: let them go
        if !focused {
            for (_, note) in std::mem::take(&mut self.typing) {
                self.note(note, false, 0.0);
            }
            if self.space_sustain {
                self.space_sustain = false;
                self.cc(CC_SUSTAIN, self.pedal[2]);
            }
        }
    }
}

/// A piano's name, short enough for its button; the full name of the
/// instrument shows underneath.
fn short_name(piano: PianoId) -> &'static str {
    match piano {
        PianoId::Salamander => "SALAMANDER",
        PianoId::Iowa => "IOWA",
        PianoId::UprightKw => "UPRIGHT KW",
        PianoId::Splendid => "SPLENDID",
        PianoId::Maestro => "MAESTRO",
    }
}

/// Knobs for `params` side by side across `rect`.
fn knob_row(ui: &mut Ui<'_>, rect: Rect, params: &[(&FloatParam, &str, &str)], accent: Color32) {
    let cells = layout::columns(rect, params.len(), 6.0);
    for ((param, label, tip), cell) in params.iter().zip(cells) {
        Knob::new(*param as &dyn Param)
            .arc(true)
            .accent(accent)
            .label(*label)
            .tooltip(*tip)
            .show_labelled(ui, cell);
    }
}

/// A latching pill for a pedal; returns whether it was clicked.
fn pedal_button(ui: &mut Ui<'_>, rect: Rect, label: &str, on: bool) -> bool {
    let clicked = ui.pressed_in(rect);
    let theme = ui.theme().clone();
    let look = ButtonLook {
        rect,
        shape: ButtonShape::Pill,
        on,
        accent: GREEN,
        state: Interaction {
            hovered: ui.hovers(rect),
            active: clicked,
            ..Interaction::idle()
        },
    };
    let ink = theme.skin.button(&mut ui.painter(), &look, &theme.palette);
    ui.text_in(
        rect,
        Align2::CENTER_CENTER,
        label,
        &theme.typography.label().color(ink),
    );
    clicked
}

/// The editor: the Vello panel, with the crug panel as its fallback.
pub fn editor(panel: Panel, fallback: Box<dyn Editor>) -> Box<dyn Editor> {
    VelloEditor::new(SIZE, panel, |ui, panel| panel.show(ui))
        .with_theme(theme())
        // Drag the window's corner to scale the whole panel, down to 75%.
        .with_scaling(MIN_SCALE)
        .with_icon(WindowIcon {
            rgba: super::icon::rgba(256),
            width: 256,
            height: 256,
        })
        .with_fallback(fallback)
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws the panel without a window, to `target/kyma-editor.png`
    /// (egui's preset bar and undo buttons aren't drawn).
    #[test]
    #[ignore = "renders on the GPU; run by hand to look at the panel"]
    fn editor_snapshot() {
        let kyma = crate::Kyma::default();
        let (tx, _rx) = ichos::event_queue(16);
        let status = Arc::new(Status::default());
        status.set_held(|n| matches!(n, 60 | 64 | 67));
        status.set_peaks(0.4, 0.35);
        let mut panel = Panel::new(
            kyma.params.clone(),
            kyma.shared(),
            status,
            Arc::new(Mutex::new(tx)),
        );
        let shot = ichos::vello::offscreen::render(SIZE, 2.0, theme(), |ui| panel.show(ui));
        if let Some(shot) = shot {
            let path =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/kyma-editor.png");
            shot.save_png(&path).unwrap();
        }
    }
}
