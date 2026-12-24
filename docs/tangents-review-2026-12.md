# tangents review, December 2026

A review of tangents at `e261bdb7` (the `tangents` branch) ahead of the public beta: what was found, what is proposed, and what is already tried out on the branch `claude/determined-hopper-kisr1g`.

How to read it:

- **Measured** means I ran it here (a 4-core Linux container, no sound card; the real audio callback driven by a headless driver).
- **Read** means it was found by reading the code and has not been reproduced. Most findings outside the audio engine are of this kind.
- File paths are relative to the repository root unless they start with `app/`, `ui/` or `model/`, which are under `apps/tangents/src/`.
- Percentages of "a buffer" are the share of the time one audio callback may take (256 frames at 48 kHz = 5.3 ms) that it did take. Over 100 % is an audible dropout.

## 1. Summary

The engine is in good shape for what it is asked to do today. With the built-in devices, a 14-instrument project with drums and the default mix uses about 12 % of a 256-frame buffer on this machine, and nothing in the render path blocks, locks or panics. The limits are elsewhere, and four of them matter for a live tool:

1. **Edits while playing did the heavy work on the audio thread.** Adding a tg-noise track while playing cost one 36 ms callback (680 % of a buffer). Fixed on the branch: worst case 17 %.
2. **Every note of every clip under the playhead was looked at in every callback.** A 500 000-note clip cost 27 % of a buffer before it played a single note. Fixed on the branch: 0.6 %, whatever the size.
3. **There was no load sensor and no way to shed load.** The branch adds the watchdog, the toolbar dog and a performance monitor (section 3).
4. **A lost audio device is never noticed** (unplugging a USB interface mid-set gives silence and no message), and on **macOS Cmd-Q skips the save-and-quit path**. Both are open; see section 7.

Outside the engine, the items I would not ship a beta without are in section 10: four history and project-file integrity items, the macOS and Windows blockers, and gating the developer tools out of the release build.

## 2. What is on the branch

Four commits on top of `tangents` (the last is this report), all pushed. No pull request is open; integration is yours to decide.

| Change | Where | Effect (measured) |
|---|---|---|
| Stress harness: `tangents --stress [scenario]...` | `apps/tangents/src/stress.rs` | Seven scenarios (`voices`, `tracks`, `scan`, `black`, `burst`, `edit`, `overload`) over the real callback; prints mean, p99, worst and late callbacks; `--json` for comparisons |
| Devices are built off the audio thread | `crates/mix/src/instances.rs`, `strip.rs`, `crates/playback/src/callback.rs` | Adding tg-noise while playing: worst callback 680.9 % → 13.2 %, late callbacks 3 → 0; tg-chop 50.7 % → 6.3 %; tg-dub 19.6 % → 6.8 % |
| Index for dense note clips | `crates/mix/src/note_index.rs`, `midi.rs` | Clip of 10k / 100k / 500k notes outside the loop: 1.0 / 5.9 / 27.1 % → 0.6 % each. 14 × tg-mid at 1024 notes a beat: 9.6 % → 5.7 % |
| Overload watchdog (engine) | `crates/mix/src/watchdog.rs`, `midi_out.rs`, `crates/playback/src/{lib,callback,stream}.rs` | Simulated overload: mean load about halved, late callbacks 62 % → 3 % in a 20 s run, drums untouched (see 3.2) |
| Group flags: no overflow on the "no group" id | `app/projects.rs` `keep_group_flags` | A debug-build panic (a subtraction evaluated before its guard); the existing test `hidden_members_are_not_picked_but_go_with_their_group` failed on `tangents` and passes now |
| Toolbar dog, popover with "longer buffer", performance monitor | `app/watchdog.rs`, `ui/load_chart.rs`, `ui/toolbar.rs`, `ui/icons.rs` | Screenshots: `tangents --screenshot out.png populated msg=watchdog` and `msg=watchdog-dropping` |

One existing test changed its contract on purpose: `side_creates_each_missing_instance_once` in `crates/playback/src/tests.rs` asserted that built-in devices are made by the engine on the audio thread. It now asserts the opposite (the control thread makes them once and the engine adopts them), which is the point of the fix. It was rewritten, not weakened.

Not included: the two commits on `claude/jolly-dijkstra-m4vj1v` (another session's work, ahead of `tangents`).

## 3. Audio engine

### 3.1 Where the time goes (measured)

`tangents --stress`, 256 frames at 48 kHz, before any change:

| Scenario | Mean | Worst |
|---|---|---|
| One synth track, 1 held note → 128 held notes | 0.6 % → 2.5 % | 4.7 % |
| tg-mid, 1 → 128 held notes | 0.5 % → 0.6 % | 2.0 % |
| tg-piano, 1 → 128 held notes | 0.6 % → 2.5 % | 5.1 % |
| 4 / 8 / 14 instruments × 8 notes + drums + default mix | 8.6 / 10.5 / 12.4 % | 17.6 % |
| 128 note-ons on one sample, each beat (tg-mid / synth / piano) | 0.6 / 2.5 / 2.6 % | 5.0 % |

Two conclusions follow, and they shape the watchdog:

- **The built-in instruments get only a little more expensive with more notes.** Their voice pools are fixed (tg-mid 64 regions, piano 48, synth 16, drum sampler 32) and extra notes steal voices. Dropping notes on a built-in track therefore buys at most about 2 % of a buffer per track.
- **The fixed cost of a project is the mix and the effects**, not the notes. Dropping notes cannot relieve a project that is heavy because of tg-space, tg-sunnnnnnn or a hosted plugin's effect. For that, the only levers are a longer buffer (offered by the dog) and cheaper effect settings (proposed below as an "eco" tier).

Note shedding pays off where note count does drive cost: hosted (CLAP/VST3/AU) instruments without a voice limit, and black-MIDI densities where the scheduling itself is the cost.

### 3.2 The watchdog (on the branch)

**Sensor.** The device callback tells the watchdog how long it took and how long it had (`Watchdog::observe`). The mix engine tells it what each track's strip cost and, inside the strip, what the instrument and each insert cost (`Timed`, two clock reads per device per block). Everything is atomics; the audio thread never waits.

**Levels.** A smoothed load and a decaying peak pick one of four levels:

| Level | From | What happens |
|---|---|---|
| Calm | below 55 % | Nothing |
| Heavy | 55 % | The dog appears in the toolbar |
| Shedding | 75 % | Tracks costlier than the average unprotected track strike at most 2 clip notes per block |
| Emergency | 92 % | Those tracks strike no new clip notes; the other unprotected tracks are thinned to 2 per block |

The level rises at once and falls one step at a time after a calm stretch (2 s, doubling up to 32 s if it has to rise again right after easing off, so it does not flutter).

**What is never dropped:** tracks marked protected (the app protects every drum track), notes played live on keys or pads, note-offs and controllers (so nothing hangs), and notes already sounding. The gate is the one place every scheduled note-on already passes (`midi_out::Tap`), so variance, physics and matrix-made notes are all covered.

**Priority.** "Drums and simple tracks first" is implemented as: drums are protected outright; among the rest, only tracks above the mean cost are touched at the Shedding level. A cheap bass line keeps every note until Emergency.

**In the app.** `app/watchdog.rs` reads the status four times a second. While the level is Heavy or above, and for ten seconds after, a dog's face sits in the toolbar's round buttons: in the text colour when heavy, in the warning colour while notes are dropped (the tooltip says which, so colour is not the only signal). Its popover shows the headline, the load against the running buffer, the monitor chart, the busiest tracks, how many notes were dropped, and a **"longer buffer: 512 frames · 10.7 ms"** button that picks the next standard size the device accepts through the existing audio settings path (`AudioMsg::Buffer`). The caption says the sound stops for a moment, because the device is reopened.

**Measured** (`tangents --stress overload`: drums, eight 16-note synth chord tracks and one single-note track; the callback's measured time is multiplied until the mean load is about 105 %, which simulates a machine 10–13× slower):

| Run | No watchdog: mean, late callbacks | Watchdog: mean, late callbacks | Notes dropped |
|---|---|---|---|
| 6 s | 100.8 %, 515 of 1125 | 50.2 %, 54 of 1125 | 1536: drums 0, single-note track 0, each chord track 192 |
| 6 s | 126.4 %, 979 of 1125 | 64.3 %, 182 of 1125 | 1528: drums 0, single-note track 8, each chord track 190 |
| 6 s | 109.7 %, 968 of 1125 | 49.5 %, 168 of 1125 | 1444: drums 0, single-note track 4, each chord track 180 |
| 20 s | 106.7 %, 2323 of 3750 | 50.7 %, 102 of 3750 | 4716: drums 0, single-note track 12, each chord track 588 |

The mean load roughly halves and the drums keep every note in every run. The late-callback counts vary a lot between runs because multiplying the measured time also multiplies this shared container's scheduling jitter by ten or more; an earlier run gave 8 of 1125. Treat them as "most dropouts gone, not all", and re-measure on real hardware.

**Limits, stated plainly:**

- It drops clip note-ons. It does not yet release sounding voices, cap polyphony, or lighten effects.
- When the running buffer size is not known (the device runs at its own default and does not report it), the popover points to the audio settings instead of offering a size.
- The thresholds are first guesses from a simulated overload. They need a session on real hardware with a real heavy project.
- It reacts, it does not predict: the first overloaded callbacks happen before the level rises, and each time it eases off it finds out by trying whether the load is still too high.

**Proposed next steps for the watchdog, in order of value:**

1. **An "eco" tier before notes are dropped.** At Shedding, ask the expensive effects to get cheaper: tg-space to a shorter response, tg-sunnnnnnn and tg-basics saturation from 4× to 2× oversampling, tg-brick meters off. This is the lever that actually relieves an effects-heavy project.
2. **Voice hooks on the `Plugin` trait** (`crates/dsp/src/lib.rs:206`), default-implemented so hosted plugins are untouched: `active_voices()`, `set_voice_limit(n)`, `shed_voices(n)`, `dropped_events()`, `all_sound_off()`. tg-mid and tg-piano already count voices; the forwarding wrappers (`Shifted`, `Tap`, `Fwd`) must pass them through.
3. **Count what is silently lost today.** Each instrument takes at most 512 events per block (`crates/dsp/src/synth.rs:11`); extra note-ons are dropped with only a `log::warn!`, and the app installs no logger, so nobody is told. Voice steals are silent too. Both should feed the watchdog's "dropped" count.
4. **Show device xruns** (`player.health().xruns`) in the popover next to the callback load: the OS can drop a buffer even when our callback was on time.

### 3.3 Black MIDI and game-of-life input

With the note index, the engine side is ready for this: clip size no longer matters, and a burst of 128 note-ons on one sample costs under 5 % of a buffer on any built-in instrument. What limits it:

- **512 events per instrument per block** (above). At 256 frames that is about 96 000 events a second per track before note-ons are dropped, so real black MIDI fits, but a generator that emits several hundred notes on the same tick over many ticks will hit it. Make the drops visible first, then decide whether to raise the limit.
- **tg-mid polyphony is 64 regions; a stereo patch uses two per note**, so 32 notes sound at once. For clusters of hundreds this is the audible limit. A higher cap is a memory and CPU trade that the monitor now lets you measure.
- **The piano roll** rebuilds several per-note lists on every frame and has two quadratic loops in its note layer (section 5). The editor will be the first thing to struggle, long before the engine.

Design proposal: build the generator as a **note source in the engine** (like variance and physics, which already write notes ahead bar by bar from a shared table) and not as a plugin in the insert chain. It then passes the same gate, is covered by the watchdog and the index, and can be bounced offline. A rule-based cluster generator and a life-pattern stepper would be two implementations of one small "pattern source" interface: given the input notes and the bar, return the notes of that bar.

### 3.4 Open findings (read, not reproduced)

High:

| Finding | Where | Proposal |
|---|---|---|
| Strips and their buffers are still allocated in the callback when a track is added (the remaining 13–17 % worst case in `edit`) | `crates/mix/src/lib.rs` `sync` | Build whole strips on the control thread and hand them over like devices; retire removed ones off-thread |
| tg-piano with autotouch looks at every note for every near note (quadratic) | `crates/mix/src/touch.rs:221-263` | Use the note index window |
| Drum variance rescans and sorts the drum track's notes per bar segment, per piece | `crates/mix/src/variance.rs:763-803` | Cache per (bar, pass, session) |
| tg-mid can spin forever on a bank with extreme pitch generators; an integer underflow panics in dev builds | `crates/dsp/src/plugins/mid/voice.rs:348-361`, `mid/bank.rs:186-212` | Clamp the generators; replace the `while` wrap with a modulo; `saturating_sub`. Low risk today (only the bundled bank loads), a blocker the day user SoundFonts are allowed |
| The drum sampler decodes its 117 bundled WAVs on first use, which can be inside the callback | `crates/dsp/src/plugins/drum_sampler/kits.rs:50-53` | Warm it at app start, as the tg-space worker already is. Largely covered by the device fix, worth an explicit warm-up |

Medium:

| Finding | Where | Proposal |
|---|---|---|
| With the modulation matrix on, all per-block fixed work is redone every 128 samples | `crates/mix/src/lib.rs:701-738` | Run the matrix per piece, the rest once per block |
| Each strip (about 26 KB) is moved out of a map and back every piece | `crates/mix/src/lib.rs:769-772` | `Box<Strip>` or a vector in processing order |
| Fader, mute and solo changes step at block edges (clicks) | `crates/mix/src/strip.rs:896-950` | Ramp from the last block's gain; upstream has a version of this |
| Seek or reset clears 2–24 MB of delay memory at once | tg-space, tg-chop, tg-dub | Clear lazily or cross-fade to a spare buffer |
| No device skips work when idle, and several compute `powf`/`tan` per sample with no voice on | `crates/dsp/src/plugins/` | Early return when silent and the tail is done; this is paid on every track, always |
| Old sessions and tables can be dropped on the audio thread when the 16-slot hand-back queue is full | `crates/playback/src/callback.rs:346-355` | Upstream's "session publication slots" solve the same problem |

For DJ mode specifically:

- **Free-running loops drift against the timeline at tempos where a bar is not a whole number of samples** (127, 130, 140, 174 bpm at 48 kHz): the timeline wraps on integer sample lengths with no fractional carry (`crates/mix/src/free_run.rs:304-333`, `crates/playback/src/callback.rs:964-979`). One estimate from the code is about 5 ms an hour for an 8-bar loop over a 4-bar arrangement at 127 bpm. Two decks with different loop lengths would drift apart the same way. Derive the cycle phase from musical time, and add a 1000-pass alignment test at 127 bpm.
- **Mixing is single-threaded on the audio thread.** Two full projects in one callback double the load. The clean shape is one device stream, one master clock, and two engines, each rendered on its own real-time worker and summed, each with its own watchdog. That needs the `Deck` extraction in section 9.
- **The audio thread is not raised to real-time priority on Windows or Linux** (section 7 and 8).

Done well and worth keeping: lock-free tables handed over as `Arc`s and never freed in the callback, hosted plugins made and dropped off-thread, the panic latch and the NaN quarantine, fixed voice pools with click-free steals, integer sample positions with sample-accurate MIDI, and a seamless loop wrap.

## 4. Performance monitor (on the branch, as a prototype)

The dog's popover is the monitor. It is also reachable when all is calm: settings › audio › load › "performance monitor".

- **The chart** (`ui/load_chart.rs`) shows the last minute as stacked areas: one band per track in the track's own colour, a dim band on top for what the engine does besides the tracks (master, routing, resampling), a line for the worst callback of each moment, and a line at 100 % of a buffer once the load is near it. The scale steps up with the load so a light project is not a hairline.
- **The list** under it gives each busy track's share and names the device that costs it the most ("aux 1 · 2.2 % · tg-space"), which answers "which effect is it".

The readings come from the watchdog's per-track and per-device timers, so the monitor costs nothing more than the watchdog does.

What it does not do yet, and what else is worth plotting:

- **Per-device bands.** The data is there (`TrackLoad::devices`: the instrument, then each insert). A click on a track's band could split it into its devices.
- **Voices in use per instrument, and notes and events dropped per track**: needs the `Plugin` hooks from 3.2.
- **Device xruns as marks on the time axis.**
- **UI frame time.** A second chart of update, view and draw time per frame would make the UI work in section 5 measurable in the same place.
- **Memory**: history size on disk and the undo stack in RAM (section 6, M6).
- It is a popover, so it closes when you click elsewhere. As a monitor to keep open during a set it should become a floating panel or a window of its own.

## 5. UI responsiveness

All of this section is **read**, not profiled; the first step of any work here should be the frame-time chart above.

### 5.1 The chord sheet resize lag

Root cause: the chord sheet window (`app/super_view.rs`, internally "super matrix") lays its grid out with fixed pixel widths computed from a window size kept in app state (`app/super_view.rs:108-111`, `:537`). That size only changes when a resize event comes back through the event subscription, one turn of the loop after the OS has already drawn the window at its new size. So every resize step draws one frame with the old widths, then a second, correct one. The height does not lag because it already uses iced's `responsive`.

It is amplified by the grid being about 3 000 widgets (276 cells, each a stack with a mouse area) with 600 text paragraphs re-shaped per width change, by each resize event also rebuilding the main window, and by a mouse-move handler around the whole window that turns every pointer move into a full update and view of all windows (`app/super_view.rs:143`).

Fix, in order:

1. Take the width from layout (`responsive`, or `FillPortion` cells), and keep the stored size only for remembering the window's place.
2. Listen for pointer moves only while a press is active.
3. Later: draw the grid as one canvas widget with cached geometry, shared with the chord panel.

The same one-frame-late pattern exists wherever layout reads `view.window_w/h` (matrix window, project panel, tool row, piano-room panels) and wherever an editor learns its size by publishing a `Resized` message back to itself (`ui/piano_roll.rs:1000`, `ui/canvas.rs:1750`, `ui/drums.rs:529`, `ui/scrollbar.rs:55`, `ui/lane.rs:258`), which costs up to three update-view-layout passes per resize step.

### 5.2 Why it feels heavier than it should

| Finding | Where | Proposal |
|---|---|---|
| Every message runs about 30 follow-up functions, then rebuilds and redraws every window | `app/mod.rs:2279-2353` | No messages for pure hover and animation (keep them in widget state); early-out for messages that cannot change the document |
| While playing, the playhead drives the whole loop at display rate: tick, about 50 tick functions, full view | `app/mod.rs:2801`, `:3139` | Let the live layers read the playhead and meters from the shared atomics in `draw` and request their own redraw, as the 3D widgets do; run the upkeep tick at 30 Hz. Largest CPU win during playback |
| `view` rebuilds several per-note lists on each call; `draw` hashes all notes for its cache key each frame | `app/view.rs:462-581`, `ui/piano_roll.rs:1139-1152` | Memoise per engine revision; key caches on the revision |
| Two quadratic loops in the note layer; every note is a tessellated rounded rectangle | `ui/piano_roll.rs:668-670`, `:963-978` | Hash set and map; plain rectangles for small notes; an instanced-quad shader widget for 10 000 notes and up |
| Autosave runs on the UI thread 1.5 s after each edit: serialise, two fsyncs, preview, history audio scan | `app/mod.rs:3208`, `app/projects.rs:546-591` | Snapshot the `Arc<Session>` and write on a worker |
| Each edit deep-clones the session; `sync` re-reads everything and reads the notes twice | `crates/engine/src/lib.rs:346-350`, `app/mod.rs:2941-2991` | Structural sharing is a larger change; the double read is a quick fix |
| A wrapped message for the main window calls `update` recursively, so the follow-ups run twice per key press | `app/matrix_window.rs:453` | Unwrap before the follow-up chain |
| Computer-keyboard notes arrive through the subscription, one thread hop late | `app/mod.rs:895-922` | Take keys in the root widget's `update` |
| The piano room ticks at 30 Hz whenever open, with a full-window 4× MSAA render, even unfocused | `app/mod.rs:2810`, `app/piano_room.rs:102` | Gate on focus and on the candles being shown |

The boundary between UI and audio is good: the audio thread only ever `try_lock`s the meters, and nowhere waits for the UI.

### 5.3 The 3D views

There are three shader widgets: `room3d` (the piano room, nine pipelines, a 1 461-line shader), `object3d` (the ribbon) and `bug3d`. Their basics are right: pipelines are made once, each frame writes one uniform block, and they redraw themselves only while the camera moves.

Problems:

- **Render targets are freed and re-made every frame while a second window is open** (`ui/room3d/gpu.rs:251-256`, `ui/object3d/gpu.rs:267-272`): iced trims shared storage after each window's draw, and the window that did not draw the widget reports it unused. For a full-window room at 2880×1800 that is about 190 MB of 4× MSAA targets re-allocated per frame. Release after N unused trims instead. This is the most likely cause of 3D feeling slow with the matrix or chord sheet open.
- **VRAM is unbounded** (about 530 MB for a full-window room at 5K); there is no resolution scale and no MSAA fallback.
- **The first entry compiles the shader and nine pipelines on the UI thread.**
- **One pipeline per widget type shares targets and uniforms**, so two instances in one frame draw the same picture. This blocks thumbnails and split views.
- **Uniform blocks are serialised by hand with hand-counted sizes**, with no test tying them to the shader.
- **Much is written twice or three times**: targets, the blit, the pipeline builder, vector and matrix maths, two camera controllers, three copies of the click/drag/double-click machine.

Since you want to explore 3D further, the proposal is a shared `ui/gfx3d/` before the next 3D feature:

| Module | Holds |
|---|---|
| `math` | Vec3, Mat4, rays (or `glam`, if its licence is on the list) |
| `mesh` | One vertex type; builders for box, lathe, extrude, tube |
| `camera` | One orbit controller with inertia and limits; the shared pointer-gesture machine |
| `targets` | Targets keyed per widget instance, released after idle frames, with a pixel budget and MSAA fallback |
| `uniforms` | `#[repr(C)]` blocks with a size test, and a test that parses every shader |
| `pass` | Pipeline builder, the composite blit, a common shader prelude |
| `pick` | Ray against box and plane |

With instancing on top, a 3D piano roll or a black-MIDI view is one draw call.

## 6. Project relations and editing history

**Read**, not run. The design is sound: project folders are named by id and referenced by id, versions copy and never share (so there is no cross-project garbage collection to get wrong), the session file is written durably and refuses newer formats, and the history is in effect a write-ahead log with hash-verified objects, where a damaged step is isolated and not fatal. A crash between an edit and the autosave is recoverable by undoing the "opened" step, which is worth surfacing as "recover unsaved changes".

### High

**H1. Trimming the history can delete audio that is in use.** `history.rs:1342-1364`, `:1448-1483`. "In use" is decided by comparing file names as text. A file whose name on disk differs from the session's string only by letter case or Unicode normalisation (after a zip, a sync service, a rename in Finder) still plays but counts as unused, and is moved to the Trash on macOS and **deleted outright on Windows, Linux and portable folders**. Fix: match by file identity; never hard-delete (system trash everywhere, or a `History/trimmed/` folder); keep audio when a kept step cannot be read.

**H2. Nothing stops two writers on one project.** `lock.rs:52-58`, `app/projects.rs:597-611`. The window overwrites any existing lock without looking; there is no single-instance guard; the CLI holds no lock. Two windows on one project interleave history records, share one temp file name, and a trim in one deletes objects the other still references. Fix: an OS advisory lock on `tangents.lock` held for the project's lifetime by the window and by CLI writers; a second opener is refused or read-only.

**H3. No guard against opening a newer project with an older build.** `model/project.rs:495`, `:966-977`, `history.rs:349`. An older build silently drops fields it does not know and autosaves, keeping the newer version number. The history log's `format` is never checked, and a trim drops record kinds it does not know. A portable folder used from two machines on different betas is the realistic case, and public betas make it likely. Fix: refuse or open read-only when the version is newer, and preserve unknown fields.

**H4. `tangents.json` and `prefs.json` can be lost to a bad write.** `model/project.rs:955-964`, `:1048-1074`. `tangents.json` is renamed into place without an fsync; after a power loss it can be empty, the project is listed as damaged and cannot be opened, although the history holds the full state. `prefs.json` is written in place and read with a silent fallback to defaults, so one bad write resets devices, theme and rig. Fix: reuse the engine's durable `replace_file`; parse before renaming; keep a `.bak`; add "recover from history"; move bad prefs aside.

### Medium

| | Finding | Where |
|---|---|---|
| M1 | A torn history object left by a power loss is trusted because it exists; every later step that reuses that content is unreadable | `history.rs:772-797` |
| M2 | A take-back drops the engine's redo entry but not the step on disk: redo is still offered and loads a step whose take files are gone | `app/rec_lane.rs:486-499`, `app/autoauto.rs:705-712` |
| M3 | A failed step write leaves later records naming a parent that is not in the log; after reopening, undo stops at the gap | `history.rs:1047-1050` |
| M4 | View-only changes (tab, mutes, heights, name) make the next open add an "opened" step, and the first undo then appears to do nothing | `history.rs:653-670`, `:1179-1191` |
| M5 | Trim does not keep the steps that versions and recorded sessions point to (`Lineage.base`, `start_step`) | `history.rs:1224-1271` |
| M6 | Unbounded growth and UI-thread I/O: 200 deep session clones in the undo stack, never-pruned canvas snapshots, history open and trim on the UI thread, one file per object | `crates/engine/src/lib.rs:294`, `app/canvas.rs:146` |
| M7 | An autosave during a version copy can pair a new session with an old `tangents.json` | `app/edit.rs:886-913` |

Low: project delete is a permanent `remove_dir_all` with no trash and no lock check (`model/project.rs:1033`); group mute and solo flags are left out of `meta_at`; no history flush on quit; imported audio keeps file names that may be illegal on Windows when a portable folder moves.

### Tests that are missing

1. A corrupt, non-empty object exists at reopen; the next step with that content reads back.
2. A step write fails; later steps and a reopen keep the chain whole.
3. Reopening after a view-only change adds no step.
4. `tangents.json` with a newer version and unknown fields is refused or preserved; likewise a log with `format: 2`.
5. An empty or garbage `tangents.json` is recoverable from history and never overwritten; a corrupt `prefs.json` is kept aside.
6. Two history handles on one folder: a trim in one while the other appends; a second opener is refused.
7. Trim keeps audio whose name differs by case or normalisation, `Lineage.base`, and sessions' `start_step`.
8. A take-back leaves no redo.
9. A crash between the two project-file writes is restorable.
10. A complete version-1 fixture (log, objects, old project file and session) loads.
11. Several steps made in one update keep their own group flags.
12. A NaN in the project metadata never yields an unreadable file.

## 7. Being a good citizen on the host OS

**Read**; none of it was tried on a Mac or on Windows from here.

### Blockers

| Platform | Finding | Where | Fix |
|---|---|---|---|
| All | A lost audio device is never surfaced: the callback notes it, but the app never asks (`Player::trouble()` has no caller outside the probe) | `crates/playback/src/callback.rs:79-87`, `app/rig.rs:102` | Poll it in the tick; reopen on the default device; show it at the dog |
| All | The app installs no log backend, so every engine warning goes nowhere | only `controls/raw_probe.rs:99` sets one | Forward `log` to the app log, handing off when on the audio thread |
| macOS | Cmd-Q, Dock › Quit and logout skip the save-and-quit path: a running session recording is not ended, plugin states are not captured, MIDI notes can hang on external gear | `app/keys.rs:154-175`, `app/mod.rs:2841-2874` | Make terminate send a close request (a flag in the windowing layer), or a real menu whose Quit does |
| macOS | The declared minimum, macOS 11.0, is probably untrue: cpal 0.18 uses an API from 14.2 unconditionally | `bundle-macos.sh:68` | Declare 14.2, or test and patch |
| macOS | The signed build's entitlements only allow audio input; hosted plugins need library validation off and unsigned executable memory | `apps/tangents/assets/tangents.entitlements` | Copy the two from `packaging/macos/entitlements.plist` |
| Windows | The audio thread runs at normal priority: cpal puts real-time scheduling behind a feature that is not enabled | `Cargo.toml:58` | Upstream fixed this on 23 December (`105af58d`, section 8) |
| Windows, Linux | The in-app "local install" and "portable copy" copy only the executable and leave the bundled sounds, device data and licence files behind | `setup.rs:316-324`, `:525-594` | Copy the resource folder; one `resources::dir()` for the ten copies of the lookup |

### Should fix

- **All:** no single-instance guard; the input device stays open for the app's life once used (microphone indicator on, Bluetooth headsets stuck in call mode); no sleep inhibition while playing or recording; the main window's size and place are not remembered; a startup failure is silent (no dialog); worker threads are unnamed and none has a priority, and the MIDI-out thread wakes 1 000 times a second while idle.
- **macOS:** the menu bar is the windowing layer's stub (no File, Edit, Window; no Cmd-W, Cmd-M); `Info.plist` gaps; the device's sample rate is changed to the project's and never restored.
- **Windows:** console windows flash when helper commands run; the data folder is under Roaming `%APPDATA%`, so projects, audio and history roam; no application manifest (long paths, UTF-8, per-monitor DPI); the zip is unsigned and there is no installer; CLI output is invisible in a console.
- **Linux:** ALSA only, no real-time scheduling, no PipeWire or JACK backend; no Wayland app id; logs and prefs live under the data folder.
- **CI:** the smoke run cannot fail the build (`continue-on-error: true` in all three tangents workflows).
- **Accessibility:** iced 0.14 exposes no accessibility tree, so rule 21 of AGENTS.md cannot be met today; system appearance, Reduce Motion and Increase Contrast are ignored. Worth stating in the beta notes.

### Licensing flags to check before a public release

- LAME is statically linked; the attribution files never name it and the bundles carry no LGPL text; the manifest says LGPL-3.0 where upstream LAME is LGPL-2.x.
- The ASIO build variant carries no Steinberg notice.
- `bundle-macos.sh:47-50` bundles the git-ignored trial fonts folder; confirm that those faces may be redistributed.
- `apple_pads.rs` uses `unsafe` outside the three crates AGENTS.md names.
- `applog::stamp` hand-rolls calendar maths (rule 12 asks for `chrono`).

Already good: the phone link is off by default, binds only a private address, uses a 128-bit token compared in constant time and stops on quit; there is no telemetry and no update check; the idle tick is 500 ms; logs are bounded; zip import is treated as untrusted with caps.

## 8. SoundCraft changes worth pulling

Upstream moved 1 136 non-GUI commits from the fork point (`bebeea7b`) to `72b64b53` (24 December). A full merge conflicts in 34 files with 188 hunks, mostly in the files tangents weaves its extensions into (`crates/mix/src/{lib,strip,midi}.rs`, `crates/playback/src/{lib,callback}.rs`). The 441 "tangents fork" markers make those conflicts tractable, but it is days of work, not a beta task. Cherry-picks first:

| Commit | What | Why |
|---|---|---|
| `105af58d` | Windows: real-time priority for the audio threads | The Windows blocker above |
| `3c27dc04` | Dense live MIDI input is played, not cut | Directly relevant to black-MIDI input and pad rolls |
| `b0560ba2` and its series | Buffers too short for PipeWire's ALSA plugin are not opened; buffer sizes depend on the rate | Overlaps the "longer buffer" button: after it, `longer_buffer` in `app/watchdog.rs` should take its list from `buffer_sizes(rate)` |
| `2f933da0`, `84ebdcc7` | Drum synth skips inactive voice slots | Idle cost on every drum-synth track |
| `eaf115b0` | Mono instrument tracks sit in the middle at centre pan | A mix correctness fix |
| `acc73482` | Peak meter release starts in the block where hold expires | Small meter fix |
| `42bba17b` (the mix part) | No panic for a session with an unusual first bar number | A panic in the callback silences the engine |
| `cf37dfe6` | VST3 host: the parameter queue is sized to the parameter cap | Hosted plugin robustness |
| `c95b0a23` | A MIDI port that cannot be opened is logged once | Needs the log backend to be useful |

Second priority, to reconcile with work on this branch and not simply take:

- **Upstream's playback load meter** (`crates/playback/src/load.rs`) measures the same thing as the watchdog's sensor. Keep one.
- **Fader ramps** fix the mute and fader clicks in 3.4.
- **Session publication slots** remove the last frees on the audio thread.
- **Same-sample MIDI ordering**, and `asked.rs` (what a command asked for ends when the command is taken).

Do not pull for now: the plugin scan helper series and the CLAP/VST3 editor-resize series (about 80 commits; they depend on the egui plugin windows), parity and catalog work, and anything under `crates/ui-egui`.

The local upstream clone used for this was shallow, so commit ranges older than the fork point were not inspected.

## 9. Structure and refactoring

The engine side and the widget layer are in decent shape. About 95 widgets are generic over their message type, the four editors share one viewport model and one convention, theme tokens are respected, and the tangents engine extensions sit in about 26 separate files behind eleven optional handles with "tangents fork" markers at each weave point.

The debt is concentrated in one place: **`app::Tangents`**.

- 144 fields (plus 90 in `View`), about 2 570 methods across 197 `impl` blocks in 170 files. Every method can reach every field, which is why few functions needed long argument lists.
- `Message` has 189 variants; there are 101 message enums with 1 117 variants in all.
- Dispatch is two large matches, the second ending in `_ => {}` (`app/edit.rs:306`): a new message with no handler compiles and silently does nothing.
- After every message about 30 follow-up hooks run unconditionally.
- **`app/scoped.rs`:** `studio`, `player` and `projects` are wrapped so that their `Deref` silently switches to the piano room's second document while a global flag is set. That is the two-documents problem solved by ambient mode, and it is exactly what DJ mode needs solved properly.

Other sprawl:

| Area | What | Proposal |
|---|---|---|
| Track kinds | No kind enum; the kind is inferred from the track's **name** ("drums 2") and a settings flag mirrored by hand. The first keys-track commit touched 25 app files | `Studio::kind_of(TrackId) -> TrackKind`, then a per-kind lane trait |
| Value controls | The press/drag/double-click/reset machine is written about nine times (fader and pan are line-for-line), with 12 private double-click constants | `ui::press::Press`, reading the OS double-click time |
| Track headers | Four copies of the chevron, frame and tooltip tail | `ui::track_header::Frame` |
| Tooltips | 65 raw sites; the shared helper lives in `ui::audio_header` and is called from unrelated modules | `ui::controls::tip` |
| 3D | Section 5.3 | `ui::gfx3d` |
| Device meters | The same throttle in six device panels | `ui::reading::Throttled<R>` |
| Live and bounce | What plays is held twice: 21 `player.set_*` tables for live, a JSON re-encoding for bounce, kept equal by tests in 28 files | One `PlayTables` snapshot read by both |
| Layering | `model/` imports from `app`, `ui` and `state` in 8 files; 7 widget files are hard-wired to `app::Message`; `state.rs` and `app` form a cycle | Move the few types down; a test that `model/` imports none of them |
| Developer code in the release | The probe (3 169 lines), 83 screenshot scenes (about 4 100 lines), the notation spike, `--llm-demo` with its HTTP client and a direct VST3-host dependency: none is feature-gated | A `dev-tools` feature |
| Naming | `roll` means four things; "super matrix" is the chord sheet while `ui/chord_sheet.rs` also exists; `autoauto`, `the_one`, `lead`, `carry`, `rig`, `movement` need a doc header | Rename the chord sheet module; a header line each |
| Big files | `app/mod.rs` 3 247 lines (a `look_step` of 804), `app/panel.rs` 2 276 (frame, strips, inspector and eight device panels), `ui/theme.rs` 1 458 (135 style functions) | Split by concern |

The tests make this refactorable: 2 509 tests, most driving a real headless app through `update(Message)`. They also reach into private fields about 4 000 times, so moving fields breaks them widely but mechanically. 92 `thread::sleep` calls in tests are the brittle part.

Two repository-level notes:

- **The tree does not pass `cargo fmt --check`** under the pinned rustfmt: formatting the three crates I touched rewrote 286 files. I reverted that and formatted only the new files. One formatting-only commit would fix it; until then nobody can run `cargo fmt` as AGENTS.md asks.
- **AGENTS.md's "This repository" section still describes SoundCraft** (egui, `crates/ui-egui`, parity checks) and says nothing of `apps/tangents`, its commands (`--smoke`, `--stress`, `--screenshot`), or that its UI is iced. It also says apps should use the translation system; tangents has none.

## 10. Suggested order

### Before the beta

Engine and live safety:

1. Integrate the branch: devices off the audio thread, the note index, the watchdog with the dog and monitor.
2. Poll `Player::trouble()` and surface a lost device; install a log backend.
3. Cherry-pick `105af58d` (Windows audio priority), `3c27dc04`, `eaf115b0`, `42bba17b`.
4. tg-mid: the loop and underflow fixes; warm the drum kits at start.

Data safety:

5. H1 (trim never hard-deletes; match files by identity).
6. H2 (advisory lock; single writer).
7. H3 (refuse newer project and history formats).
8. H4 (durable `tangents.json`, safe `prefs.json`, "recover from history").
9. M2 and M4, with tests 3, 4, 5, 7 and 8 from the list.

Platform:

10. macOS: quit path, minimum version, entitlements.
11. Windows and Linux: the in-app installs copy the resources.
12. Make the CI smoke run able to fail.
13. Clear the licensing flags.

Hygiene:

14. Exhaustive dispatch (remove the `_ => {}`).
15. Gate developer tools behind a feature.
16. One formatting commit; update AGENTS.md's repository section.

UI quick wins:

17. Chord sheet width from layout; pointer moves only while pressed.
18. 3D targets released after idle frames, not on every trim.
19. Unwrap wrapped messages before the follow-up chain; gate the piano-room tick on focus.

### After the beta

1. **`Deck` extraction** (one struct owning studio, player, project and derived caches) and removal of `Scoped<T>`: the prerequisite for DJ mode and the highest-value refactor.
2. Watchdog: the eco tier, voice hooks, dropped-event counts; thresholds tuned on hardware.
3. Loop phase from musical time (the drift fix), then two engines on one clock.
4. Self-animating live layers and revision-keyed memoisation in the editors; autosave on a worker.
5. `ui/gfx3d`, then instanced note rendering.
6. Upstream merge of `crates/mix` and `crates/playback` (load meter, fader ramps, publication slots).
7. Track kinds, `PlayTables`, components for piano room, chord sheet, events, phone; split the big files.
8. History: pack files or automatic trim, pinned references, UI-thread I/O off the UI thread.

## 11. Checks

What ran, on the branch's final state unless noted, and what did not:

| Check | Result |
|---|---|
| `cargo test -p soundcraft-mix -p soundcraft-playback` | Passed: mix 289 (1 ignored) + 33 + 15 + 6, playback 162 |
| `cargo clippy -p soundcraft-mix -p soundcraft-playback --all-targets` | No warnings in mix or playback. Five `needless_range_loop` warnings in `crates/dsp` are there on `tangents` too |
| `cargo clippy -p tangents --all-targets` | Exit 0. Warnings only in files I did not touch (`ui/nib.rs`, `controls/pads.rs`, `controls/mod.rs`, `spaces/tests.rs`, `model/autoauto.rs`, `extract/bass.rs`) |
| `cargo test -p tangents` | **2484 passed, 8 failed, 15 ignored.** The same eight fail on the base commit; see below |
| `tangents --smoke` (release) | Passed |
| `tangents --stress` (release) | Ran: all seven scenarios; numbers in sections 2 and 3 |
| `tangents --screenshot … msg=watchdog`, `msg=watchdog-dropping` | Rendered and looked at: dog in both states, popover, chart |
| `cargo fmt` | **Not run on the crates** (it rewrites 286 files, see section 9). New files are formatted with the repository's settings; edits to existing files are formatted by hand |
| `cargo xtask layers`, `wasm`, `assets`, `parity`, `ci` | **Not run** |
| Any run on macOS or Windows, or with a real audio device | **Not possible here.** The watchdog's thresholds, the "longer buffer" button against a real device, and every finding in section 7 are unverified on hardware |
| Accessibility tree with the screenshots (AGENTS.md rule 21) | **Not read**: iced exposes none |

The eight failing app tests, all failing identically with my changes stashed:

| Test | Likely cause |
|---|---|
| `model::project::tests::a_failed_copy_leaves_nothing_behind`, `setup::tests::a_copy_is_all_or_nothing_and_never_overwrites`, `setup::tests::unwritable_places_and_too_little_space_are_said` | This container runs as root, which can read and write "unreadable" and "locked" files |
| `app::phone::tests::the_link_follows_the_network` | No local network address here |
| `app::credits::tests::the_crate_list_is_current` | `cargo tree` wants to download a crate the network policy here does not serve |
| `app::shape_panel::tests::in_the_window_the_steps_and_transform_line_sets_the_panels_width`, `ui::head_buttons::tests::in_the_window_the_headers_mute_and_solo_are_the_mixers`, `ui::head_buttons::tests::record_is_directly_left_of_mute_and_solo_in_every_header` | **Not diagnosed.** All three measure laid-out widgets, and the licensed fonts are not in this checkout, so fallback font widths are my guess. Worth one run on your machine |

Two more failed on the base commit and no longer fail:

- `app::groups::tests::hidden_members_are_not_picked_but_go_with_their_group` failed from a real overflow, fixed on the branch (section 2).
- `app::project_panel::tests::tags_notes_and_todos_survive_a_save_and_a_reopen_and_are_no_undo_steps` failed in two of three runs here and passed in the last. It asserts that a background index has finished, so it is timing-dependent; I did not change anything near it.

The reviews behind sections 5 to 9 were done by reading the code. Where a line number is given, the mechanism was read there; nothing in those sections was reproduced by running it, except where the text says measured.

## 12. What was implemented afterwards

After the review the "before the beta" list of section 10 was worked through on the same branch, one commit an item or pair of items. This section says what each commit does, what was left out and why, and how each was checked. Nothing in it ran on macOS, on Windows or with a sound card.

| # | Item | State | Commit | Checked by |
|---|---|---|---|---|
| 1 | Integrate the branch | **Yours**: merging into `tangents` is not done | | |
| 2 | Lost device surfaced; log backend | Done: a lost output is reopened and said in the status line; records from the engine's `log` calls reach the app's log | `d3c76c1f` | Tests with a failing stream; no real device |
| 3 | Upstream picks | Three of four: `105af58d`, `3c27dc04`, `eaf115b0`. **`42bba17b` does not apply**: it needs a first-bar number this fork's tempo map does not have | `66adc201`, `ee458e5a`, `dd09ddad` | The picked tests pass (mix, playback). The Windows priority change is compiled for Linux only |
| 4 | tg-mid loop and underflow; kits warmed | Done | `8c3e5a51` | New test, seen to fail on the old code |
| 5 | H1 trim | Done: trim moves audio to the system's trash, or into `History/trimmed/<date>` for 30 days where there is none; files are matched by identity; an unreadable step means no audio is trimmed | `1ca23bc2` | New test |
| 6 | H2 single writer | Done: the lock is the system's advisory lock on the lock file (pid file where a file system has none); the window refuses a project another tangents holds; the command line holds the lock while it writes | `2c6480d9` | New tests, on Linux. Windows' lock behaves differently (it also blocks reads of the lock file): read, not run |
| 7 | H3 newer formats | Done for refusing: a newer project or history format is neither opened nor written. **Not done**: carrying unknown fields through a save (it breaks the number-keyed maps in the file); the version must be raised for any change an older build would destroy, and the constant's comment says so | `1e34e0a1` | New tests |
| 8 | H4 durable files; recovery | Done: `tangents.json` and `prefs.json` are written to the side and renamed; an unreadable `prefs.json` is kept aside, not overwritten; a lost or damaged `tangents.json` is made again from the history's last step, in the gallery and as `tangents project recover <id>`. Tags, notes and to-dos are not in the history and start empty, and the app says so. No `.bak` copy was added | `1e34e0a1` | New tests |
| 9 | M2, M4 | Done: a step dropped from redo for good is forgotten on disk too; a project whose view alone changed opens on the step it was left on | `aa3e7bb0` | New tests, both seen to fail before |
| 10 | macOS | Entitlements and minimum version (14.2) done. **The quit path is not**: Cmd-Q needs winit's `with_close_requested_on_terminate`, and iced builds the event loop itself with no way to set it. It needs a patched `iced_winit` or a change upstream | `0d437e89`, `b1cbfb7e` | The plist parses; nothing ran on a Mac |
| 11 | Installs copy the resources | Done for the in-app install and the portable copy, and for removal. The ten places that each look the resources folder up were not merged into one | `3d032e82` | New test |
| 12 | CI smoke can fail | Done, as a commit of its own that touches only the workflows. **The workflows have not run**: the first run may show a smoke failure that was hidden until now | `b1cbfb7e` | The YAML parses |
| 13 | Licensing flags | LAME and ASIO are named in `NOTICE`. **Open**: the fonts (yours), and whether the LGPL's text must travel with the bundles | `b03a269f` | |
| 14 | Exhaustive dispatch | Done | `70a8252c` | Compiles; each listed message checked to have an arm in `dispatch` |
| 15 | Developer tools behind a feature | Done for the two that are only a developer's: `--llm-demo` and the notation spike. The shipped app no longer links an HTTPS client (23 crates fewer). The diagnostics a tester may be asked to run stay in | `47af9bec` | Both builds compile; `cargo tree`; credits list regenerated |
| 16 | Formatting commit; AGENTS.md | AGENTS.md has a tangents section. **The formatting commit is not made** (286 files; it should land when no other branch is open) | `b03a269f` | |
| 17 | Chord sheet | Done | `a2cd8cfa` | Renders the same pixel for pixel; the lag itself needs a live window |
| 18 | 3D targets | Done | `99141005` | The rule has a test; the saving was not measured |
| 19 | Wrapped messages; piano-room tick | The unwrapping is done. **The tick is left alone**: it also takes what a MIDI keyboard plays into the room, which must go on while another window is in front | `7b16ceb8` | The full test suite |

Checks on the branch's last commit:

| Check | Result |
|---|---|
| `cargo test -p tangents` | 2498 passed, 8 failed, 15 ignored. The eight are those of section 11, with one change: `the_crate_list_is_current` passes here once the crates are fetched (`cargo fetch --locked`), and `tags_notes_and_todos_survive…` (timing-dependent, section 11) failed in these runs |
| `cargo test -p soundcraft-mix -p soundcraft-playback` | Passed: mix 290 (1 ignored) + 33 + 15 + 6, playback 164 |
| `cargo test -p soundcraft-dsp` | 283 passed, 2 failed, 12 ignored. The two (`sunnnnnnn … input_at_its_default_plays_bit_for_bit_as_before`, `synth … poly_by_default_sounds_bit_identical_to_before_the_switch`) compare a hash of the output bit for bit and fail the same way with the base commit's `crates/dsp` |
| `cargo clippy --all-targets` for tangents, dsp, mix, playback | Warnings only in files not touched (the list of section 11) |
| `tangents --smoke` (release, default features) | Passed |
| `cargo check -p tangents --features dev-tools --all-targets` | Compiles |
| The three workflows, macOS, Windows, a real audio device | **Not run** |
