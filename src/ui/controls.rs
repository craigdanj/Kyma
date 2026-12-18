//! crug controls bound to Ichos parameters.
//!
//! crug widgets edit plain values; these read the parameter, show the
//! widget, and send any change through the editor's host as an automation
//! gesture (begin, set…, end), so DAWs record it and undo sees one step per
//! drag. Right-click offers MIDI learn.

use crug::prelude::*;
use ichos::gui::egui::{Color32, Response, Ui};
use ichos::gui::{gui_host, midi_learn_menu};
use ichos::params::{FloatParam, IntParam, Param};

/// Sends a drag as one gesture, or a click, wheel step or reset as a whole
/// gesture of its own.
pub fn send(ui: &Ui, response: &Response, param: &dyn Param, normalized: f32) {
    let host = gui_host(ui.ctx());
    if response.drag_started() {
        host.begin_edit(param);
        host.set_param(param, normalized);
    } else if response.drag_stopped() {
        host.set_param(param, normalized);
        host.end_edit(param);
    } else if response.dragged() {
        if response.changed() {
            host.set_param(param, normalized);
        }
    } else if response.changed() {
        host.begin_edit(param);
        host.set_param(param, normalized);
        host.end_edit(param);
    }
}

/// A knob for a float parameter.
pub fn knob(ui: &mut Ui, param: &FloatParam, label: &str, accent: Color32, log: bool) -> Response {
    knob_with(ui, param, label, accent, log, None)
}

/// A knob with a custom value readout.
pub fn knob_with(
    ui: &mut Ui,
    param: &FloatParam,
    label: &str,
    accent: Color32,
    log: bool,
    fmt: Option<&dyn Fn(f32) -> String>,
) -> Response {
    let range = param.range();
    let mut v = param.value();
    let unit = param.unit().trim().to_string();
    let mut k = Knob::new(&mut v, range.min()..=range.max())
        .diameter(46.0)
        .label(label)
        .accent(accent)
        .default_value(param.default_value());
    if log {
        k = k.logarithmic();
    }
    k = match fmt {
        Some(f) => k.formatter(f),
        None => k.formatter(move |x| {
            let n = param.normalized_of(x);
            format!("{} {unit}", param.format_normalized(n))
                .trim()
                .to_string()
        }),
    };
    let response = ui.add(k);
    send(ui, &response, param, param.normalized_of(v));
    midi_learn_menu(ui, &response, param);
    response
}

/// A stepped knob for a whole-number parameter.
pub fn knob_int(ui: &mut Ui, param: &IntParam, label: &str, accent: Color32) -> Response {
    let (min, max) = (param.plain_of(0.0), param.plain_of(1.0));
    let mut v = param.value() as f32;
    let k = Knob::new(&mut v, min..=max)
        .diameter(46.0)
        .label(label)
        .accent(accent)
        .default_value(param.plain_of(param.default_normalized()))
        .formatter(|x| format!("{:+}", x.round() as i32));
    let response = ui.add(k);
    send(ui, &response, param, param.normalized_of(v.round()));
    midi_learn_menu(ui, &response, param);
    response
}
