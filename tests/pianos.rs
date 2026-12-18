//! Plays every piano prepared on this computer (skipping the rest): each
//! must load, sound at every velocity and stay within full scale.

use klavion::engine::{Engine, Settings};
use klavion::library::{self, Progress};
use klavion::pianos::PianoId;

const SR: f32 = 48_000.0;

fn peak_and_rms(x: &[f32]) -> (f32, f32) {
    let peak = x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let rms = (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt();
    (peak, rms)
}

#[test]
fn prepared_pianos_play() {
    let mut tested = 0;
    for id in PianoId::ALL {
        if !id.is_installed() {
            eprintln!("{}: not prepared, skipped", id.info().name);
            continue;
        }
        let started = std::time::Instant::now();
        let piano = library::load(id, &id.dir(), &Progress::default()).expect("loads");
        let load_secs = started.elapsed().as_secs_f32();
        let mut e = Engine::new(SR);
        // the default volume (-6 dB), dry
        let defaults = klavion::params::PianoParams::default().settings();
        e.apply(&Settings {
            room: 0.0,
            ..defaults
        });
        e.reset();
        e.swap_piano(piano);
        let mut loudness = Vec::new();
        for vel in [0.15, 0.5, 1.0] {
            // a chord across the keyboard
            for key in [21, 36, 48, 60, 64, 67, 72, 84, 96, 108] {
                e.note_on(key, vel);
            }
            let n = (0.6 * SR) as usize;
            let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
            for (cl, cr) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
                e.render(cl, cr);
            }
            assert!(
                l.iter().chain(&r).all(|s| s.is_finite()),
                "{}: non-finite",
                id.info().name
            );
            let (peak, rms) = peak_and_rms(&l);
            loudness.push(rms);
            assert!(rms > 1e-3, "{} at {vel}: silent", id.info().name);
            assert!(peak < 1.0, "{} at {vel}: clips ({peak})", id.info().name);
            e.all_notes_off();
            let mut tail = vec![0.0; (1.5 * SR) as usize];
            let mut tail_r = tail.clone();
            e.render(&mut tail, &mut tail_r);
            e.reset();
        }
        assert!(
            loudness[0] < loudness[2],
            "{}: velocity changes loudness",
            id.info().name
        );
        eprintln!(
            "{}: loaded in {load_secs:.1} s, chord rms {:.3} / {:.3} / {:.3}",
            id.info().name,
            loudness[0],
            loudness[1],
            loudness[2]
        );
        tested += 1;
    }
    eprintln!("{tested} pianos played");
}
