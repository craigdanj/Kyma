//! The piano's front panel built with crug, opened where the Vello panel
//! in [`vello`] can't run (no usable GPU, or `ICHOS_GUI=egui`).

pub mod controls;
pub mod icon;
pub mod vello;

use crate::Shared;
use crate::params::PianoParams;
use crate::pianos::PianoId;
use crate::status::Status;
use controls::{knob, knob_int, send};
use crug::prelude::*;
use ichos::gui::egui::{self, Align2, Color32, FontId, Key, RichText, Ui, Vec2};
use ichos::gui::{EguiEditor, PresetBar, undo_buttons};
use ichos::params::ParamEnum;
use ichos::prelude::*;
use ichos::{EventSender, LoadStatus, PresetLibrary};
use std::sync::Mutex;
use std::time::Duration;

/// Window size.
pub const SIZE: (u32, u32) = (1180, 640);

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
    /// Pedals pressed on the panel (the engine also takes MIDI pedals).
    pedal: [bool; 3],
    space_sustain: bool,
    meter: (f32, f32),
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

    /// Plays notes from the computer keyboard (A W S E D … ;): Z and X change
    /// octave, Space holds the sustain pedal. Not while a text field has the
    /// keyboard.
    fn computer_keys(&mut self, ui: &Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let events = ui.input(|i| i.events.clone());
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
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let theme = Theme::skeuomorphic();
        theme.apply_to_egui(ui.ctx());
        crug::set_theme(ui.ctx(), theme.clone());
        self.computer_keys(ui);
        self.status.held(&mut self.held);
        let peaks = self.status.take_peaks();
        let fall = 0.88;
        self.meter = (
            peaks.0.max(self.meter.0 * fall),
            peaks.1.max(self.meter.1 * fall),
        );
        // meters, held keys and loading progress move on their own
        ui.ctx().request_repaint_after(Duration::from_millis(33));

        let rect = ui.max_rect();
        ui.painter()
            .rect_filled(rect, 0.0, theme.palette.background);
        ui.spacing_mut().item_spacing = Vec2::new(12.0, 12.0);

        // the chassis' own margins sit outside the width it's given
        let inner = ui.available_width() - 2.0 * 18.0 - 4.0;
        Chassis::new().margin(18).radius(24.0).show(ui, |ui| {
            ui.set_width(inner);
            self.header(ui);
            ui.horizontal_top(|ui| {
                self.pianos(ui);
                ui.vertical(|ui| {
                    // knob modules on the left, the narrower ones filling the rest
                    let gap = ui.spacing().item_spacing.x;
                    let wide = 4.0 * 66.0 + 2.0 * 16.0;
                    // each module adds its own margins (20 left, 16 right) to the width it's given
                    let margins = 36.0;
                    let rest = (ui.available_width() - wide - gap - 2.0 * margins - 1.0).max(120.0);
                    ui.horizontal_top(|ui| {
                        self.touch(ui, wide);
                        self.tuning(ui, rest);
                    });
                    ui.horizontal_top(|ui| {
                        self.sound(ui, wide);
                        self.output(ui, rest);
                    });
                });
            });
            self.keys(ui);
        });
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(160.0, 30.0), egui::Sense::hover());
            let p = ui.painter();
            let font = FontId::proportional(25.0);
            p.text(
                r.left_center() + Vec2::new(1.5, 1.5),
                Align2::LEFT_CENTER,
                "KYMA",
                font.clone(),
                Color32::from_black_alpha(170),
            );
            p.text(r.left_center(), Align2::LEFT_CENTER, "KYMA", font, GOLD);
            ui.label(
                RichText::new("SAMPLED PIANO")
                    .size(11.0)
                    .color(crug::theme(ui.ctx()).palette.text_dim),
            );
            ui.add_space(16.0);
            self.presets.show(ui, &*self.params, None);
            ui.add_space((ui.available_width() - 64.0).max(0.0));
            undo_buttons(ui, &*self.params);
        });
    }

    /// The five pianos, the selected one's credits and its loading state.
    fn pianos(&mut self, ui: &mut Ui) {
        let param = &self.params.piano;
        let selected = param.value();
        let playing = self.status.playing();
        let status = self.shared.status();
        let loading = matches!(status, LoadStatus::Loading(_));
        Module::new("PIANO").show(ui, |ui| {
            ui.set_width(372.0);
            egui::Grid::new("pianos")
                .spacing(Vec2::new(8.0, 8.0))
                .show(ui, |ui| {
                    for (i, p) in PianoId::ALL.into_iter().enumerate() {
                        let mut on = p == selected;
                        let installed = p.is_installed();
                        let accent = if installed { GOLD } else { RED };
                        // two lines: the first word, then the rest
                        let label = p.info().name.replacen(' ', "\n", 1);
                        let r = ui.add(
                            PillButton::toggle(label, &mut on)
                                .accent(accent)
                                .size(Vec2::new(114.0, 42.0)),
                        );
                        if r.clicked() && p != selected {
                            let n = p.index() as f32 / (PianoId::ALL.len() - 1) as f32;
                            send(ui, &r, param, n);
                        }
                        let r = r.on_hover_text(if installed {
                            format!("{} — {}", p.info().instrument, p.info().credit)
                        } else {
                            "Not prepared yet: see below".to_string()
                        });
                        ichos::gui::midi_learn_menu(ui, &r, param);
                        if i % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
            let info = selected.info();
            let dim = crug::theme(ui.ctx()).palette.text_dim;
            ui.add_space(2.0);
            ui.label(RichText::new(info.instrument).size(14.0).color(GOLD));
            ui.label(
                RichText::new(format!("Recorded by {}  ·  {}", info.credit, info.license))
                    .size(11.0)
                    .color(dim),
            );
            // where it's at
            let (lamp, text, color) = if self.shared.missing() {
                (0.0, "Not prepared on this computer".to_string(), RED)
            } else if loading {
                let pct = (self.shared.progress() * 100.0).round();
                (0.5, format!("Loading {pct:.0}%"), GOLD)
            } else if let LoadStatus::Failed { error, .. } = &status {
                (0.0, format!("Couldn't load: {error}"), RED)
            } else if playing == Some(selected) {
                (
                    1.0,
                    format!("Ready  ·  {} voices", self.status.voices()),
                    GREEN,
                )
            } else {
                (0.5, "Switching after the notes stop…".to_string(), GOLD)
            };
            ui.horizontal(|ui| {
                ui.add(Led::new(lamp).color(color));
                ui.label(RichText::new(text).size(12.0).color(color));
            });
            if loading {
                ui.add(
                    Meter::new(self.shared.progress())
                        .horizontal()
                        .size(Vec2::new(340.0, 8.0)),
                );
            }
            if self.shared.missing() {
                let slug = info.slug;
                ui.label(
                    RichText::new(format!(
                        "Download and prepare it from the Kyma folder:\n\
                         scripts/fetch-samples.sh {slug}\n\
                         cargo run --release --bin kyma-prep {slug}"
                    ))
                    .monospace()
                    .size(11.0)
                    .color(dim),
                );
                if ui.button("Check again").clicked() {
                    self.shared.reload();
                }
            }
        });
    }

    fn touch(&mut self, ui: &mut Ui, width: f32) {
        let p = self.params.clone();
        Module::new("TOUCH").show(ui, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                knob(ui, &p.dynamics, "DYNAMICS", GOLD, false);
                knob(ui, &p.touch, "TOUCH", GOLD, false);
                knob(ui, &p.damper, "DAMPERS", GOLD, true);
                knob(ui, &p.release_noise, "KEY NOISE", GOLD, false);
            });
        });
    }

    fn tuning(&mut self, ui: &mut Ui, width: f32) {
        let p = self.params.clone();
        Module::new("TUNING").show(ui, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                knob(ui, &p.a4, "A4", GOLD, false);
                knob_int(ui, &p.transpose, "TRANSPOSE", GOLD);
            });
        });
    }

    fn sound(&mut self, ui: &mut Ui, width: f32) {
        let p = self.params.clone();
        Module::new("SOUND").show(ui, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                let tone = |v: f32| {
                    if v.abs() < 0.02 {
                        "NEUTRAL".to_string()
                    } else if v > 0.0 {
                        format!("BRIGHT {:.0}%", v * 100.0)
                    } else {
                        format!("DARK {:.0}%", -v * 100.0)
                    }
                };
                controls::knob_with(ui, &p.tone, "TONE", BLUE, false, Some(&tone));
                knob(ui, &p.width, "WIDTH", BLUE, false);
                knob(ui, &p.room, "ROOM", BLUE, false);
                knob(ui, &p.room_size, "DECAY", BLUE, true);
            });
        });
    }

    fn output(&mut self, ui: &mut Ui, width: f32) {
        let p = self.params.clone();
        let (l, r) = self.meter;
        Module::new("OUTPUT").show(ui, |ui| {
            ui.set_width(width);
            ui.horizontal_top(|ui| {
                knob(ui, &p.volume, "VOLUME", GOLD, false);
                let to_meter =
                    |x: f32| ((20.0 * x.max(1e-6).log10() + 48.0) / 54.0).clamp(0.0, 1.0);
                let h = Vec2::new(10.0, 78.0);
                ui.add(Meter::new(to_meter(l)).size(h).segments(16));
                ui.add(Meter::new(to_meter(r)).size(h).segments(16));
            });
        });
    }

    fn pedal(&mut self, ui: &mut Ui, i: usize, label: &str, cc: u8, lit: bool) {
        let mut on = lit;
        let r = ui.add(
            PillButton::toggle(label, &mut on)
                .accent(GREEN)
                .size(Vec2::new(96.0, 30.0)),
        );
        if r.clicked() {
            self.pedal[i] = !self.pedal[i];
            let down = self.pedal[i] || (cc == CC_SUSTAIN && self.space_sustain);
            self.cc(cc, down);
        }
    }

    fn keys(&mut self, ui: &mut Ui) {
        let (sustain, sostenuto, soft) = self.status.pedals();
        Module::new("").margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
            ui.horizontal(|ui| {
                self.pedal(ui, 0, "SOFT", CC_SOFT, soft);
                self.pedal(ui, 1, "SOSTENUTO", CC_SOSTENUTO, sostenuto);
                self.pedal(ui, 2, "SUSTAIN", CC_SUSTAIN, sustain);
                ui.add_space(12.0);
                let mut v = self.velocity;
                ui.add(
                    Knob::new(&mut v, 0.05..=1.0)
                        .diameter(30.0)
                        .accent(GOLD)
                        .default_value(0.7)
                        .formatter(|x| format!("{:.0}", x * 127.0)),
                );
                self.velocity = v;
                let dim = crug::theme(ui.ctx()).palette.text_dim;
                let octave = if self.octave == 0 { String::new() } else { format!("  (octave {:+})", self.octave) };
                ui.label(
                    RichText::new(format!(
                        "Velocity for the mouse and computer keys.  Play with a MIDI keyboard, the mouse, or \
                         A W S E D F T G Y H U J K O L P ;  —  Z / X octave, Shift softer, Space sustain{octave}"
                    ))
                    .size(10.5)
                    .color(dim),
                );
            });
            let width = ui.available_width();
            let whites = (LOW_KEY..=HIGH_KEY).filter(|n| !crug::is_black(*n)).count() as f32;
            let (_, events) = Keyboard::new(LOW_KEY..=HIGH_KEY)
                .held(&self.held)
                .key_width((width / whites).floor())
                .height(118.0)
                .highlight_color(GOLD)
                .show(ui);
            for e in events {
                match e {
                    NoteEvent::On { note, .. } => self.note(note, true, self.velocity),
                    NoteEvent::Off { note } => self.note(note, false, 0.0),
                }
            }
        });
    }
}

/// The editor: the panel in a window or a host's plugin view.
pub fn editor(panel: Panel) -> Box<dyn Editor> {
    let icon = egui::IconData {
        rgba: icon::rgba(256),
        width: 256,
        height: 256,
    };
    Box::new(EguiEditor::new(SIZE, panel, |ui, panel: &mut Panel| panel.show(ui)).with_icon(icon))
}
