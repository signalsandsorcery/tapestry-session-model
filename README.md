![Tapestry](docs/images/session-model.png)

# Tapestry

**A crash-safe project store today. A multi-track session model with undo is planned.**

Tapestry is the component that holds what a project is and how it changes. It is part of
[Signals & Sorcery](https://signalsandsorcery.com/), a platform for creating and playing interactive music, and one of the open-source audio
components its apps are built from. It works on its own in your application.

**Status: [Project store ready](https://signalsandsorcery.com/components/#what-the-status-means).** The crash-safe project store, [`tapestry-store`](crates/tapestry-store), is tested automatically on macOS, Windows
and Linux with simulated crashes. Note: `tapestry-store` is purely a crash-safe project folder store (DAW session/track/undo schemas live in the host application), and `tapestry-opfs` is currently an **in-memory pooled-slab simulator** (state does not survive browser tab reloads until `FileSystemSyncAccessHandle` worker bindings are wired). Next: the session model and its edits.

**Documentation:** [signalsandsorcery.com/components/tapestry-session-model](https://signalsandsorcery.com/components/tapestry-session-model/) · [all components](https://signalsandsorcery.com/components/) · [for agents](https://signalsandsorcery.com/#for-agents) · [llms.txt](https://signalsandsorcery.com/llms.txt)

[Grimoire](https://github.com/signalsandsorcery/grimoire-daw-engine) is the GitHub entry point for the
ecosystem. [Lab](https://github.com/signalsandsorcery/studio) is the desktop DAW.

## What it does

Every DAW has a document: tracks in folders, clips on a timeline, automation, a tempo map, plugin chains, maybe a
grid of launchable clips. Every DAW also needs undo that never lies, and a project folder that survives a crash in the
middle of a save. Tapestry is meant to be those three things as one generic model.

### The model (planned)

- **Tracks and folders**, with ordering, folder submixes and sends.
- **Clips**, MIDI and audio, of one clip type used both on a timeline lane and in a launcher slot.
- **Lanes**: each track has a timeline lane and an optional column of launcher slots. Take lanes and comping are part
  of the design.
- **Scenes and launch groups**: rows of slots that launch together, with a flag for whether a group owns its tracks.
- **An optional section layer** (intro, verse, chorus) above the timeline.
- **Automation lanes** for any parameter, with curves.
- **Tempo, meter and key maps**, using [Orrery](https://github.com/signalsandsorcery/orrery-musical-time)'s types.
- **Plugin chains as data**: which plugin, in which slot, with a reference to its saved state.
- **App data on every entity**: namespaced, size-capped, opaque values an application attaches to a project, track,
  clip or scene. Tapestry stores and versions them but never reads them, so an application can add its own concepts
  without forking the model.

The goal is that one model can describe a linear, timeline-first DAW, a session and arrangement DAW with a clip
launcher, and new shapes nobody has built yet.

### Edits with inverses (planned)

Every change will be an **intent**: a typed edit that applies to the document and returns the new document and its
inverse. Intents will go to an append-only log. That will give you linear undo and redo, replay of a whole session
from the log, and an inverse self-check (apply, invert, compare) that tests run over every intent. Applications can
register their own intents beside the built-in ones, and get undo and replay for free.

### The project store

A project is a folder: canonical JSON for the document, content-addressed blob stores (audio, plugin state, renders),
append-only logs, and a manifest. Saving uses a two-step commit with file-system barriers, so a crash at any moment
leaves either the old project or the new one, never a mix. Opening verifies what it reads. Unused blobs are collected,
and a lock stops two processes writing one project. Applications register their own stores and logs in the same
folder.

**This part exists now,** as [`tapestry-store`](crates/tapestry-store):
- **Atomic multi-file commits.** A power cut, a crash or a full disk at any instant leaves a project that opens as the
  last committed version or the one before it. The flushes and barriers are chosen per platform: `F_FULLFSYNC` on
  macOS, `fsync` or `syncfs` on Linux, `NtFlushBuffersFileEx` on Windows.
- **Content-addressed blobs** (SHA-256), streamed in, never rewritten, and collected through a trash with a grace
  period.
- **Append-only logs** whose records survive a crash up to the last committed one.
- **One writer at a time,** with a record of a writer that died holding the project.
- **A normative on-disk format,** [`FORMAT.md`](crates/tapestry-store/FORMAT.md), so another program can read, verify
  and recover a project without this crate.
- **Checked by simulation.** A simulated file system cuts power at every step of every commit, compaction, open and
  heal, keeping or losing each unflushed write, and the project must open as the old or the new version every time.
  It also injects a full disk and failed flushes at every step.

## The crate

```sh
cargo add tapestry-store --git https://github.com/signalsandsorcery/tapestry-session-model
```

Releases are on [crates.io](https://crates.io/crates/tapestry-store): `cargo add tapestry-store`. This page describes the main branch, which can be ahead of the
published version.

`cargo run -p tapestry-store --example autosave -- <folder>` runs an autosave loop with a session file, an edit log and
one sample. Features: `real-io` (the default: the real file system on macOS, Linux and Windows) and `serde` (JSON
helpers). The web and mobile build the simulator and the pure logic without `real-io`.

## How the store is used

This is the [`autosave`](crates/tapestry-store/examples/autosave.rs) example.

```rust
//! An autosave loop: a session file, an edit log and one sample.
//!
//! `cargo run --example autosave -- <folder>`. The folder must be on an
//! allowed local volume: not tmpfs, a network share or a sync folder.
use std::path::Path;

use tapestry_store::{
    AppInfo, BlobExt, BlobStore, DEFAULT_HORIZON, FilePath, LogName, OpenError, OpenOptions, Store,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "autosave-project".to_owned());
    let opts = OpenOptions::read_write(AppInfo::new("autosave-example", "0.1.0"));
    let mut store = match Store::open_at(Path::new(&dir), opts.clone()) {
        Ok((store, report)) => {
            println!("opened: {report:?}");
            store
        }
        Err(OpenError::NotAProject) => Store::create_at(Path::new(&dir), opts)?,
        Err(e) => return Err(e.into()),
    };
    let log = LogName::new("logs/edits.log")?;
    if store.manifest().log(&log).is_none() {
        let mut c = store.begin();
        c.create_log(log.clone());
        store.commit(c)?;
    }
    for record in store.uncommitted(&log)? {
        println!("replay record {}", record.seq); // re-apply it to the model
    }
    let sample = store.put_blob(&BlobStore::new("audio")?, &BlobExt::new("wav")?, b"RIFF")?;
    for tick in 0..3 {
        let seq = store.append(&log, format!("{{\"tick\":{tick}}}").as_bytes())?;
        let mut c = store.begin();
        c.write_file(
            FilePath::new("session.json")?,
            format!("{{\"tick\": {tick}}}\n").into_bytes(),
        )
        .commit_log(log.clone(), seq)
        .add_blob(sample.clone())
        .apply_horizon(&store, DEFAULT_HORIZON);
        println!("autosave {tick}: {:?}", store.commit(c)?);
    }
    store.close()?;
    Ok(())
}
```

## Design principles

- **One source of truth.** Every change will go through an intent, so that the log, undo and replay always agree with the
  document.
- **Crash safety is tested.** The store runs against a crash simulator that interrupts writes at every step.
- **Versioned formats.** The document, the store layout and the log all carry versions, are documented, and refuse
  unknown major versions.
- **Generic by rule.** No concept from any one product lives in the model. Product concepts attach through app data
  and app intents.
- **No global state.** A project is a value. Many can be open at once.
- **Headless.** The model is plain data and functions; it needs no window and no audio.
- **Platforms.** Desktop file I/O targets macOS, Windows and Linux. [Tapestry OPFS](crates/tapestry-opfs) models
  browser Worker storage. [Tapestry plugin state](crates/tapestry-plugin-state) removes host framing (a `.fxp`
  chunk header, a `VC2!` wrapper, an Audio Unit `ClassInfo` plist) from saved plugin state, so desktop and web builds
  open the same bytes: a desktop host passes what it saved to `normalize_host_state`. CI cross-builds the libraries
  for WebAssembly, Android and iOS. Browser project editing is planned.

## How it fits

Tapestry is in the "musical structure" row of Signals & Sorcery, beside
[Procession](https://github.com/signalsandsorcery/procession-timeline-engine). Today it depends on no other component, and
[Grimoire](https://github.com/signalsandsorcery/grimoire-daw-engine) uses the store in its browser version.

The rest is planned. The model will use [Orrery](https://github.com/signalsandsorcery/orrery-musical-time)'s time types. It will produce the mixer description that
[Leyline](https://github.com/signalsandsorcery/leyline-audio-graph)'s planned compiler turns into a graph, and refer to media in
[Scriptorium](https://github.com/signalsandsorcery/scriptorium-audio-media) by content. Above it,
Grimoire will turn a project into a playback description for Procession and expose intents through its protocol.

What Tapestry deliberately doesn't do:

- **No playback.** It describes; Procession and Leyline play.
- **No user interface.** Editors will emit intents, and Tapestry will apply them.
- **No collaborative merging.** It is a linear log, not a CRDT. Real-time collaboration is a different problem.
- **No interchange yet.** Import and export of an open DAW project format is a later addition.

## The Signals & Sorcery components

Signals & Sorcery is a platform for creating and playing interactive music
([signalsandsorcery.com](https://signalsandsorcery.com)). An artist writes a song in Lab, the desktop app, or in
[Web Lab](https://signalsandsorceryapi.com/lab/), its edition for the browser. Web Lab exports it as one `.sasplay` file or
publishes it, and a listener chooses a path through it in the Minstrel player. Lab's current installers export linear audio;
their interactive export is in the source and comes with a later release.

The apps are built from the open-source components below. Each one is useful on its own, and together they make a
complete engine for audio applications and DAWs. Components meet at small published interfaces (traits, plain data
types, a wire protocol and documented file formats), never at each other's internals, so any one of them can be
replaced by another crate or by your own code.

| Component | Repository | Role |
|---|---|---|
| [Runecraft](https://signalsandsorcery.com/components/runecraft-audio-core/) | [runecraft-audio-core](https://github.com/signalsandsorcery/runecraft-audio-core) | Shared contracts, realtime safety, process isolation and realtime-safe logging: the floor every other component stands on |
| [Orrery](https://signalsandsorcery.com/components/orrery-musical-time/) | [orrery-musical-time](https://github.com/signalsandsorcery/orrery-musical-time) | Tempo and meter, transports, bar, beat and sample maths, timed MIDI |
| [Summoner](https://signalsandsorcery.com/components/summoner-plugin-host/) | [summoner-plugin-host](https://github.com/signalsandsorcery/summoner-plugin-host) | Out-of-process VST3 and Audio Unit plugin hosting with crash isolation |
| [Aethergate](https://signalsandsorcery.com/components/aethergate-audio-platform/) | [aethergate-audio-platform](https://github.com/signalsandsorcery/aethergate-audio-platform) | Audio devices: CoreAudio, cpal, WASAPI and simulated devices (shared-memory meters planned) |
| [Leyline](https://signalsandsorcery.com/components/leyline-audio-graph/) | [leyline-audio-graph](https://github.com/signalsandsorcery/leyline-audio-graph) | A realtime audio graph with delay compensation and frame-timed events |
| [Cantrips](https://signalsandsorcery.com/components/cantrips-audio-dsp/) | [cantrips-audio-dsp](https://github.com/signalsandsorcery/cantrips-audio-dsp) | Effects, a sampler, time-stretch, meters and a synth kit, on plain audio buffers |
| [Scriptorium](https://signalsandsorcery.com/components/scriptorium-audio-media/) | [scriptorium-audio-media](https://github.com/signalsandsorcery/scriptorium-audio-media) | WAV, AIFF, FLAC and MIDI files, crash-safe recording, streaming from disk and a sample store |
| [Tapestry](https://signalsandsorcery.com/components/tapestry-session-model/) | [tapestry-session-model](https://github.com/signalsandsorcery/tapestry-session-model) | A crash-safe project store (tracks, clips, scenes and undo planned) |
| [Procession](https://signalsandsorcery.com/components/procession-timeline-engine/) | [procession-timeline-engine](https://github.com/signalsandsorcery/procession-timeline-engine) | What plays in each block: regions, notes, automation, launches |
| [Grimoire](https://signalsandsorcery.com/components/grimoire-daw-engine/) | [grimoire-daw-engine](https://github.com/signalsandsorcery/grimoire-daw-engine) | The assembled engine and its headless JSON-RPC protocol |
| [Familiar](https://signalsandsorcery.com/components/familiar-plugin-sdk/) | [familiar-plugin-sdk](https://github.com/signalsandsorcery/familiar-plugin-sdk) | Extension SDK: processors, instruments and panel permission checks (next: a panel API) |
| [Glyphwork](https://signalsandsorcery.com/components/glyphwork-audio-ui/) | [glyphwork-audio-ui](https://github.com/signalsandsorcery/glyphwork-audio-ui) | Audio widgets for web pages: knobs, faders, meters, piano keys, a piano roll, waveforms |

The interactive side has its own repositories.
[Wayfinder](https://github.com/signalsandsorcery/wayfinder-interactive-music) chooses and times the change from one
part of a song to the next, [Minstrel](https://github.com/signalsandsorcery/minstrel-audio-player) is the player,
a developer preview, and the [`.sasplay` contract](https://github.com/signalsandsorcery/runepact-contract) defines the file
between them.

Dependencies point down, never up. A component may depend on components in the rows below it, never on one above
it, and most need far less than everything below them.

```text
Extend and display   Familiar, Glyphwork
The engine           Grimoire
Musical structure    Tapestry, Procession
Signal flow          Leyline
Sound and devices    Cantrips, Scriptorium, Aethergate, Summoner
The floor            Runecraft, Orrery
```

## Licence

MIT. See [LICENSE](LICENSE).
