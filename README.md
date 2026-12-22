# Kyma

A sampled acoustic piano for macOS, Windows and Linux: a **desktop app** and a
**CLAP, VST3, LV2 and AU plugin** from the same Rust code. It plays five freely
licensed piano sample libraries. Audio, MIDI and plugin formats come from
[Ichos](../Ichos). The panel is drawn on the GPU with Ichos's Vello widgets;
where the GPU can't be used, or with `ICHOS_GUI=egui`, a [crug](../crug)
panel opens instead. The window is resizable: drag its corner and the whole
panel scales to fit, keeping its shape, down to 75% of its full size.

| Piano | Instrument | Recorded by | Licence |
|---|---|---|---|
| Salamander Grand | Yamaha C5 grand | Alexander Holm | CC BY 3.0 |
| Iowa Steinway | Steinway & Sons Model B | University of Iowa Electronic Music Studios | Free to use |
| Upright KW | Kawai upright | FreePats | CC0 |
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
cargo ichos bundle kyma --release      # target/bundled: .clap .vst3 (.component on macOS, .lv2 on Linux)
cargo ichos install kyma               # copies them to your plugin folders
cargo ichos validate kyma              # runs whatever validators you have
```

The AU needs CMake (`brew install cmake`). On macOS, `tools/bundle-macos.sh
--install` builds `Kyma.app` with its icon in `~/Applications`.

## Get the pianos

```sh
scripts/fetch-samples.sh                  # all five, or name some: salamander iowa upright-kw splendid maestro
cargo run --release --bin kyma-prep    # converts every downloaded one
cargo run --release --bin kyma-prep -- --list
```

`fetch-samples.sh` downloads about 2.5 GB into
the data folder's `sources/`: `~/Library/Application Support/Kyma` on macOS,
`%APPDATA%\Kyma` on Windows, `~/.local/share/kyma` on Linux
(`KYMA_DATA` overrides it). It resumes interrupted downloads; run it again
after a failure.

`kyma-prep` reads each library's SFZ (or, for Iowa, its file names) and
writes `pianos/<name>/instrument.json` plus 24-bit FLAC samples, using
Ichos's sample-prep tools (`ichos::sampler::prep`). It also:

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

- Sample handling comes from Ichos's `sampler` feature (`ichos::sampler`):
  the SFZ reader, the library format and its shared multi-threaded loader,
  16-bit samples with cubic interpolation, and sample prep. AIFF reading is
  in `ichos::io`.
- `src/library.rs`: a loaded piano (its id and shared `Library`).
- `src/engine.rs`: up to 160 voices, dampers,
  sustain/sostenuto/soft pedals, restrike fades, release noises that fade with
  hold time, then tone, width, reverb and volume.
- `src/lib.rs`: the Ichos plugin. A watcher thread loads whichever piano the
  parameter selects, so automation and project recall work with no editor open.
- `src/prep/`: what's particular to each piano's download: which SFZ
  instrument to use, the Iowa set's file names, and leaving out Salamander's
  string-resonance samples.
- `src/ui/vello.rs`: the panel, drawn with Vello. `cargo test editor_snapshot
  -- --ignored` draws it to `target/kyma-editor.png`.
- `src/ui/mod.rs`: the crug panel it falls back to, and the app icon (drawn
  in code) in `src/ui/icon.rs`.

### Not modelled

Only each library's default state is used: no pedal-down sample layers,
sympathetic or string-resonance samples, half-pedalling, round robins,
alternative tunings or microphone mixes.
SFZ envelopes and per-region release times are replaced by Kyma's own
damper model.

## Validation

On macOS: Steinberg's VST3 validator passes 47/47 and `auval` passes the AU.
`clap-validator` and `pluginval` weren't installed for this run. The plugins
haven't been tried in a DAW yet.

## Licence

Kyma's code is MIT (see `LICENSE`). The sample libraries keep their own
licences (table above, and [docs/THIRD_PARTY.md](docs/THIRD_PARTY.md)). They
are downloaded from their publishers and not redistributed here.
