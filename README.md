# Klavion

A sampled acoustic piano for macOS, Windows and Linux: a **desktop app** and a
**CLAP, VST3, LV2 and AU plugin** from the same Rust code. It plays six freely
licensed piano sample libraries. Audio, MIDI and plugin formats come from
[Ichos](../Ichos); the panel is built with [crug](../crug).

| Piano | Instrument | Recorded by | Licence |
|---|---|---|---|
| Salamander Grand | Yamaha C5 grand | Alexander Holm | CC BY 3.0 |
| Iowa Steinway | Steinway & Sons Model B | University of Iowa Electronic Music Studios | Free to use |
| Upright KW | Kawai upright | FreePats | CC0 |
| Piano in 162 | Steinway Model B | Ivy Audio | Free for any use |
| Splendid Grand | Steinway grand | AKAI Professional (via sfzinstruments) | Public domain |
| Maestro Concert Grand | Yamaha CF-3 concert grand | Mats Helgesson | Free (Maestro licence) |

The samples are **not** in this repository. Download and prepare them once
(see below); they go in your user data folder, where both the app and the
plugins find them.

## Build

Rust 1.87 or later, with [Ichos](https://github.com/craigdanj/Ichos) and
[crug](https://github.com/craigdanj/crug) checked out next to this folder
(`../Ichos`, `../crug`).

```sh
cargo run --release                       # the desktop app
cargo test --release                      # unit tests, plus every prepared piano
```

Plugins, with `cargo-ichos` (`cargo install --path ../Ichos/crates/cargo-ichos`):

```sh
cargo ichos bundle klavion --release      # target/bundled: .clap .vst3 (.component on macOS, .lv2 on Linux)
cargo ichos install klavion               # copies them to your plugin folders
cargo ichos validate klavion              # runs whatever validators you have
```

The AU needs CMake (`brew install cmake`). On macOS, `tools/bundle-macos.sh
--install` builds `Klavion.app` with its icon in `~/Applications`.

## Get the pianos

```sh
scripts/fetch-samples.sh                  # all six, or name some: salamander iowa upright-kw in162 splendid maestro
cargo run --release --bin klavion-prep    # converts every downloaded one
cargo run --release --bin klavion-prep -- --list
```

`fetch-samples.sh` downloads about 2.5 GB (plus 4.6 GB for Piano in 162) into
the data folder's `sources/`: `~/Library/Application Support/Klavion` on macOS,
`%APPDATA%\Klavion` on Windows, `~/.local/share/klavion` on Linux
(`KLAVION_DATA` overrides it). It resumes interrupted downloads; run it again
after a failure.

**Piano in 162** is distributed only by BitTorrent. The script uses `aria2c`
(`brew install aria2`) if you have it, but the torrent has had no peers lately.
If you get `Ivy Audio - Piano in 162 sfz.zip` some other way, put it in
`sources/` and run `scripts/fetch-samples.sh in162` to unpack it.

`klavion-prep` reads each library's SFZ (or, for Iowa, its file names) and
writes `pianos/<name>/piano.json` plus 24-bit FLAC samples. It also:

- trims silence before the attack (Iowa) and tails once they sink into the
  recording's noise, at most 24 s for A0 and shorter higher up;
- keeps at most 8 velocity layers (Salamander has 16), evenly spread;
- matches levels, so every piano's loudest middle C peaks at −8 dBFS.

`--max-layers N` and `--max-seconds S` trade memory for detail. Loaded pianos
take 30 MB (Upright KW) to 760 MB (Maestro) of RAM. Plugin instances in one
DAW share a piano's samples.

## Playing

Pick a piano on the panel (it loads in the background; the first notes wait
for it). Play from a MIDI keyboard, the on-screen keys, or the computer
keyboard: `A W S E D F T G Y H U J K O L P ;` from C, `Z`/`X` to change octave,
Shift for softer notes, Space for the sustain pedal.

| Control | |
|---|---|
| Dynamics | How much quieter soft notes are within each velocity layer (0–200% of the library's own velocity tracking). |
| Touch | Light (soft playing sounds louder) to heavy. |
| Dampers | How quickly the dampers stop a string after key-up (×0.25–×4). |
| Key noise | Level of the release noises (Salamander and Maestro have them). |
| A4 / Transpose | Tuning reference, 425–455 Hz; ±12 semitones. |
| Tone / Width / Room / Decay | Tilt EQ, stereo width, room reverb mix and decay time. |

MIDI: sustain (CC64), sostenuto (CC66), soft/una corda (CC67), all notes off
(CC123), all sound off (CC120) and reset controllers (CC121). Keys above F6
have no dampers and ring on, as on a grand. Every control is automatable, and
the piano choice is saved with presets and DAW projects.

## How it works

- `src/library.rs`: the prepared-library format, a key × velocity map, and a
  multi-threaded loader that keeps samples as 16-bit integers.
- `src/engine.rs`: up to 160 voices with cubic interpolation, dampers,
  sustain/sostenuto/soft pedals, restrike fades, release noises that fade with
  hold time, then tone, width, reverb and volume.
- `src/lib.rs`: the Ichos plugin. A watcher thread loads whichever piano the
  parameter selects, so automation and project recall work with no editor open.
- `src/prep/`: the SFZ reader (`#define`/`#include` anywhere on a line, header
  inheritance, CC, keyswitch and round-robin conditions at their defaults,
  modulation curves, fixed low-pass cutoffs), an AIFF reader and the converter.
- `src/ui/`: the crug panel and the app icon (drawn in code).

### Not modelled

Only each library's default state is used: no pedal-down sample layers,
sympathetic or string-resonance samples, half-pedalling, round robins,
alternative tunings or microphone mixes (Piano in 162 uses its close mics).
SFZ envelopes and per-region release times are replaced by Klavion's own
damper model.

## Validation

On macOS: Steinberg's VST3 validator passes 47/47 and `auval` passes the AU.
`clap-validator` and `pluginval` weren't installed for this run. The plugins
haven't been tried in a DAW yet.

## Licence

Klavion's code is MIT (see `LICENSE`). The sample libraries keep their own
licences (table above, and [docs/THIRD_PARTY.md](docs/THIRD_PARTY.md)). They
are downloaded from their publishers and not redistributed here.
