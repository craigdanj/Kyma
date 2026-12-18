//! Prepares Klavion's pianos from the downloaded source libraries.
//!
//!     klavion-prep [piano ...] [--sources DIR] [--out DIR]
//!                  [--max-layers N] [--max-seconds S] [--list]
//!
//! Pianos are named by their folder (salamander, iowa, upright-kw, in162,
//! splendid, maestro); with none, every downloaded one is prepared.

use klavion::pianos::{PianoId, pianos_dir, sources_dir};
use klavion::prep::{Options, prepare};
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage: klavion-prep [piano ...] [--sources DIR] [--out DIR] [--max-layers N] [--max-seconds S] [--list]\n\
         pianos: {}",
        PianoId::ALL.map(|p| p.info().slug).join(", ")
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut sources = sources_dir();
    let mut out = pianos_dir();
    let mut opts = Options::default();
    let mut wanted = Vec::new();
    let mut list = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--sources" => match args.next() {
                Some(v) => sources = PathBuf::from(v),
                None => return usage(),
            },
            "--out" => match args.next() {
                Some(v) => out = PathBuf::from(v),
                None => return usage(),
            },
            "--max-layers" => match args.next().and_then(|v| v.parse().ok()) {
                Some(v) => opts.max_layers = v,
                None => return usage(),
            },
            "--max-seconds" => match args.next().and_then(|v| v.parse().ok()) {
                Some(v) => opts.max_seconds = v,
                None => return usage(),
            },
            "--list" => list = true,
            "-h" | "--help" => return usage(),
            slug => match PianoId::from_slug(slug) {
                Some(p) => wanted.push(p),
                None => {
                    eprintln!("unknown piano: {slug}");
                    return usage();
                }
            },
        }
    }
    let explicit = !wanted.is_empty();
    if !explicit {
        wanted = PianoId::ALL.to_vec();
    }
    if list {
        for p in PianoId::ALL {
            let i = p.info();
            let src = sources.join(i.slug).is_dir();
            let ready = out.join(i.slug).join(klavion::library::MANIFEST).is_file();
            println!(
                "{:<11} {:<22} source: {:<10} prepared: {}",
                i.slug,
                i.name,
                if src { "yes" } else { "no" },
                if ready { "yes" } else { "no" }
            );
        }
        return ExitCode::SUCCESS;
    }

    println!("sources: {}\npianos:  {}", sources.display(), out.display());
    let mut failed = false;
    for p in wanted {
        let info = p.info();
        let src = sources.join(info.slug);
        if !src.is_dir() {
            if explicit {
                eprintln!(
                    "\n{}: not downloaded ({} missing); run scripts/fetch-samples.sh {}",
                    info.name,
                    src.display(),
                    info.slug
                );
                failed = true;
            }
            continue;
        }
        println!("\n{} ({}, {})", info.name, info.instrument, info.license);
        let started = std::time::Instant::now();
        match prepare(p, &src, &out.join(info.slug), &opts, &|m| println!("{m}")) {
            Ok(r) => println!(
                "  {} zones in up to {} velocity layers, {} release noises, {} files\n  {:.0} s of audio, {:.0} MB in memory, level {:+.1} dB ({:.1} s)",
                r.zones,
                r.layers,
                r.releases,
                r.files,
                r.seconds,
                r.bytes as f64 / 1e6,
                r.level_db,
                started.elapsed().as_secs_f32()
            ),
            Err(e) => {
                eprintln!("  failed: {e}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
