//! The plugin as a host runs it: choose a piano, wait for the watcher to
//! load it, then play MIDI notes and pedals through `process`.

use ichos::params::{Param, ParamEnum};
use ichos::prelude::*;
use ichos::{LoadStatus, OfflineRender, render_offline};
use klavion::Klavion;
use klavion::pianos::PianoId;
use std::time::{Duration, Instant};

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn note_on(time: u32, key: u8) -> Event {
    Event::new(
        time,
        EventKind::NoteOn {
            channel: 0,
            key,
            velocity: 0.8,
            note_id: -1,
        },
    )
}

fn note_off(time: u32, key: u8) -> Event {
    Event::new(
        time,
        EventKind::NoteOff {
            channel: 0,
            key,
            velocity: 0.0,
            note_id: -1,
        },
    )
}

fn cc(time: u32, cc: u8, value: f32) -> Event {
    Event::new(
        time,
        EventKind::ControlChange {
            channel: 0,
            cc,
            value,
        },
    )
}

#[test]
fn plays_midi_through_process() {
    // the smallest prepared piano, so the test loads quickly
    let order = [
        PianoId::UprightKw,
        PianoId::Splendid,
        PianoId::Iowa,
        PianoId::Salamander,
        PianoId::Maestro,
        PianoId::In162,
    ];
    let Some(id) = order.into_iter().find(|p| p.is_installed()) else {
        eprintln!("no prepared piano: skipped");
        return;
    };
    let mut plugin = Klavion::default();
    let params = plugin.params();
    params
        .piano
        .set_normalized(id.index() as f32 / (PianoId::ALL.len() - 1) as f32);
    let shared = plugin.shared();

    // prepare starts the watcher, which loads the piano
    let silence = OfflineRender {
        frames: 512,
        ..OfflineRender::default()
    };
    render_offline(&mut plugin, &silence);
    let started = Instant::now();
    while !matches!(
        shared.status(),
        LoadStatus::Ready(_) | LoadStatus::Loaded(_)
    ) {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "load: {:?}",
            shared.status()
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // a held chord, released at 0.5 s with the sustain pedal down, the pedal lifted at 1.5 s
    let sr = 48_000u32;
    let events = [
        note_on(0, 60),
        note_on(0, 64),
        note_on(0, 67),
        cc(sr / 4, 64, 1.0),
        note_off(sr / 2, 60),
        note_off(sr / 2, 64),
        note_off(sr / 2, 67),
        cc(sr * 3 / 2, 64, 0.0),
    ];
    let job = OfflineRender {
        frames: (sr * 3) as usize,
        events: &events,
        ..OfflineRender::default()
    };
    let out = render_offline(&mut plugin, &job);
    assert_eq!(
        plugin.engine().piano().map(|p| p.id),
        Some(id),
        "the chosen piano plays"
    );
    let l = &out.audio[0];
    let at = |s: f32| (s * sr as f32) as usize;
    let chord = rms(&l[at(0.05)..at(0.45)]);
    let pedal = rms(&l[at(1.2)..at(1.45)]);
    let after = rms(&l[at(2.6)..at(3.0)]);
    eprintln!(
        "{}: chord {chord:.4}, pedal held {pedal:.4}, pedal up {after:.5}",
        id.info().name
    );
    assert!(chord > 0.01, "the chord sounds");
    assert!(pedal > 0.002, "the pedal holds it after the keys are up");
    assert!(after < pedal * 0.05, "lifting the pedal damps it");
    assert!(
        out.audio
            .iter()
            .flatten()
            .all(|s| s.is_finite() && s.abs() < 1.0)
    );
}
