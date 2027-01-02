//! `--screenshot`: the look-only instance. It renders the app offscreen (iced's headless wgpu
//! renderer: a GPU device with no window, no surface and no event loop), so it never puts
//! anything on screen, takes focus, or shows in the Dock; and it runs isolated (see
//! `isolation`): its own data folder, no devices, no plugins. Safe beside the owner's tangents.
//!
//! `tangents --screenshot <out.png> [scene] [--data-dir <dir>] [step]...`
//!
//! The scene is one of `shot::Scene`'s (default `plain`); the data folder defaults to a fresh
//! temporary one, removed afterwards (`--data-dir` keeps it, and is refused if it is the owner's
//! data folder or inside it). Then the steps, in order, as the pointer and keyboard would do them:
//!
//! - `size=1440x900`, `scale=2`: the window's size in points, and its scale (1 or 2);
//! - `move=x,y` (the pointer there: hover), `click=x,y`, `rclick=x,y`, `drag=x,y,x2,y2`
//!   (or on through more points: `drag=x,y,x2,y2,x3,y3...`), `hold=` (a drag that keeps the
//!   button down: caught under way) and `release=` (lets it go), `wheel=x,y,dy` (lines), in
//!   points; `rpress=` and `rrelease=` (the right button down, up, where the pointer is);
//! - `keydown=q`, `keyup=q` (a key held, let go);
//! - `key=space`, `key=cmd+z`, `key=a`; `type=some text` (into the focused field);
//! - `window=matrix` (opens the matrix window and looks at it) or `window=main`;
//! - `msg=<name>`: a few app actions (`perf`, `perf-pad`, `perf-slider`, `phone`, `settings`,
//!   `projects`, `history` (the trim popup; open `projects` first), `matrix`, `add`, `export`,
//!   `add-roll`, `editor:<roll|canvas>`, `tab:drums`, `tab:main`, `rec` (an audio track with its recording helper), `loop-drop`, `loop-track` (the audio loop dialog on a dropped made-up beat, analysed; or on the track made from it), `multi-rec`, `multi-live`, `multi`, `multi-mixer`, `multi-chop` (multitrack: the helper, a take recording, a kept group inspected, with tg-chop on it), `space`, `brick`, `tune`, `space-pick`, `dub`,
//!   `dub-mode`, `ink` (brush strokes with expression: speed and a flat nib), `select-last` (the
//!   last canvas shape selected, its panel), `select-kind:<line|curve|wave|brush>` (the first
//!   shape of that kind selected; a wave drawn first where there is none), `select-all`, `roll-chords` (a piano roll instrument with notes, a chord chosen, its override section open: its chord role), `pad-hits` (the drums inspected, shown playing just after bar 2's second beat: the pads' hit marks), `aux-solo` (main's aux solo switched on; `tab:main` shows its switch), `duck`, `duck-pick` (tg-duck on the synth, its trace made up; its chooser), `duck-more`
//!   (two more tg-ducks on the synth), `fx-chain` (saturator, eq 1-band and phaser on the synth, folded), `chop`, `chop-busy` (tg-chop on the synth; busy: its pads
//!   off centre, a repeat playing (made up), its left slot held), `chop-gate`, `chop-sends` (so,
//!   the right pad up in the gate, down in the phaser's last fifth), `chop-pad-armed`, `chop-pad`, `piano`, `piano-busy` (tg-piano on the synth, its panel; busy: its pads and sliders moved), `mid`, `mid-busy`, `mid-pick` (tg-mid on the synth, its panel; busy: strings, its pads and envelope moved; pick: its sound picker open on the fingered bass), `basics`, `basics-busy`, `basics-send`, `basics-send-dot` (the synth's tg-basics; busy: bands, filters, compressing, a chorus; send: its send side busy, before the fader at -6 db, shown (the channel side's dot lit) or behind its dot), `noise`, `noise-busy`, `noise-held`, `noise-pick` (tg-noise on the synth, its panel; busy: dark, hollow, rainy, lifted; held: a made-up DualSense holds it, sticks and triggers moved; pick: its pump key chooser open), `stack`, `stack-busy` (tg-stack on main, its panel open; busy: pushed hard, scooped, the 2×15 ribbon, well worn, the input +12 db, the room feedback on at 8), `stack-wah`, `stack-fuzz`, `stack-floor` (its floor: the auto-wah on, its pads moved; the fuzz on, starved into its danger zone; both, the fuzz first, the gain at 9), `stack-tuner`, `stack-tuned` (its tuner open on a made-up e2 4 cents sharp; an a2 in tune) (its gamepad icon armed with no pad; held by a made-up DualSense, gyro on), `rig` ("connected devices" with named devices), `visual:<spectrum|waveform|drift|off>` (the picture behind the window in that style, on a test signal), `reopen` (the project opened again from the store, as from the welcome screen), `device`, `device-pick`, `device-drums` (the synth on a
//!   midi out device with its parameters, its chooser; the drums on the TR-8S's notes),
//!   `move-notes` (the synth's notes to a piano roll track), `fold-all` (every lane folded), `play`, `escape`, `fixtures` (fake projects of different character in the data
//!   folder), `welcome` (the welcome screen as at start), `welcome-back`, `filter:<text>` (the
//!   projects dropdown's filter), `move-rec`, `move-draw` (a control's menu entries; right-click
//!   the control first), `move-recording`, `move-take`, `move-shape` (a take or a stroke, made up), `move-playhead:<0..1>` (shown
//!   playing there: modulated controls follow their rows), `session-arm` (a session armed),
//!   `project-panel` (the project panel on made-up projects, tags, notes and to-dos),
//!   `session-rec` (recording, 1:23 on its third pass, made up), `session-made` (a made-up
//!   finished session in the project), `sessions` (the toolbar's list), `session-page` (the
//!   newest session's page), `session-style:<spectrum|notes|loudness>`,
//!   `session-zoom:<bands|sound|tangents|across>`, `session-head`, `session-todo`, `session-todos`, `session-export` (on that page: the
//!   sound's picture, a strip or all of them zoomed, the playhead part way, a to-do typed or some made, the export's formats), `paste-setup` (the first bar's hits copied, four bars, the
//!   playhead in bar 3), `paste`, `carry-ghost` (a hit dragged over a second drum track),
//!   `autorepeat:<drums|canvas|roll|tab>` (autorepeat's ghosts after a hi-hat, a line or a
//!   roll note; tab: filled, the next stage's ghosts)), `status:<words>` (an action's message,
//!   `_` for spaces);
//! - the automation strips (see `app::auto_strip`), `<t>` being `drums`, `roll` or a canvas
//!   instrument's number: `msg=autos-add:<t>:<parameter>,<parameter>…` (made-up curves),
//!   `autos-tab:<t>:<all|n>`, `autos-off:<t>:<n>`, `autos-menu:<t>`, `autos-open:<t>`,
//!   `autos-fold:<t>`, `autos-tool:<t>:<tool>`, `autos-span:<t>:<beat>:<beat>`, `autos-draw:<t>`, `autos-dup:<t>` (cmd d)
//!   (a line half drawn on the tab), `autos-shuffle:<t>:<percent>[:<drum row>]` (a time warp with that shuffle);
//! - `msg=note-colours:<chromatic|fifths|scriabin|newton|rimsky|castel>`, `msg=note-depth:<0..100>`,
//!   `msg=colour-by:<track|note>` (also `canvas-colours:`, `arrangement-colours:`: the one
//!   switch): the look's note colours;
//! - `msg=slide:<welcome|main>:<0..1>`: the slide between the screens held part way (toward
//!   the welcome screen: open it first, `msg=welcome-back`);
//! - `msg=theme:<light|dark>`: the look in that mode (its default colours);
//! - `msg=settings-tab:<audio|look|help>`: the settings' tab; `msg=settings-tldr:<id>` a long
//!   explanation there unfolded (`colours`, `note-colours`, `autorepeat`, `auto-automate`,
//!   `timing`); `msg=settings-type`: the typography group unfolded;
//! - `msg=type:font=<system|quicksand|clash-quicksand|clash|satoshi|karma|roundo|sora|
//!   synonym>,size=<75..135>,weight=<light|regular|medium|semibold>` (any of them;
//!   `msg=type:reset`): the typography trial (see `ui::fonts`);
//! - `msg=inst:<synth|mid|piano|noise|pop|plugin|sampler|off|midi>`: the inspected instrument's switch
//!   there (`plugin`: its chooser open; `sampler`: the sampler playing as a plug-in; `midi`: midi
//!   out on a made-up port); `msg=inst-six` (`inst-six:off`): a made-up sixth position (see
//!   `app::inst_switch`);
//! - `msg=head:<overrides|variance|pattern>`: the inspected track's head with that panel of its
//!   three-way switch open (see `app::head_switch`); `msg=midi-out:drums`: the drums inspected,
//!   midi out on, on a made-up port;
//! - `msg=events`, `msg=events:open`, `msg=events:menu`: the events lane with made-up content in
//!   every category (folded; a lane per category; a loop picked, ✓'s menu open); `events:chords`,
//!   `events:chords-menu`: chords and the chord field's settings moved (after
//!   `msg=chords:playing:B:3` the menu says where they go);
//! - `msg=watchdog`, `msg=watchdog-dropping`, `msg=watchdog-pulse`: the overload watchdog's dog: the load
//!   heavy; notes dropped, its popover open; notes dropped, the dog at its pulse's height;
//! - `msg=pop`, `msg=pop-open`, `msg=pop-wood`: tg-pop on the synth, its panel; its contraption
//!   floating in the window; so, a wooden stick on a glass plate with a bend stored (see `app::pop`);
//! - `msg=bug`: the bug out, or away; `msg=bug:<beat>`: out, dancing as if playing there;
//!   `msg=bug-dance:<0..1>`: how much it dances (its slider; 0: idling only);
//! - `msg=bundle:<ask|work|exported|imported>`: a project's export or import dialog (see
//!   `app::project_bundle`), made up;
//! - `msg=credits`: the credits (settings → help & credits → credits; see `app::credits`);
//!   `msg=credits-crates`: so, with the crates' list unfolded (`wheel=` scrolls it);
//! - `msg=tool:<name>`: a canvas
//!   tool (`select`, `knife`, `brush`, `line`, `curve`, `wave`, `block`);
//! - `msg=blocks` (four block chords: upright, turned, rolled, one from a chord),
//!   `msg=select-block:<i>` (block i selected: its box, handles and popup),
//!   `msg=chord-ghost:<degree>` (that degree's seventh dragged from the chord panel over the
//!   canvas: its ghost notes), `msg=shape-menu:<i>` (shape i's right-click menu),
//!   `msg=make-curve:<i>` (shape i a modulation curve on the synth's pan),
//!   `msg=pick-target:<i>` (shape i picking a target: every control offers itself, a pad its x
//!   and y), `msg=add-inst` (one more canvas instrument),
//!   `msg=curve-colour:<white|ink|accent|cyan|mint|amber|pink|violet>` (and
//!   `msg=selection-colour:<...>`, the canvas selection's, the same names);
//! - `msg=group-demo` (a line on the synth, one on a second instrument and a modulation curve,
//!   grouped and selected), `msg=group-enter` (inside that group, a member picked),
//!   `msg=tempo-lock` (a click on the tempo's lock), `msg=tempo-up` (8 bpm faster),
//!   `msg=links-demo` (a curve and its two linked copies; then `links-two`: a second line and its
//!   copy, `links-track`: the synth duplicated, `links-hide`: that copy hidden, `links-select`:
//!   the first shape selected), `msg=note-links` (a bar of drums and of piano roll notes laid down
//!   in three bars; then `note-links-local`: a note added, one changed and one deleted in single
//!   copies, `note-links-pen`: the pens on, `note-links-drums`: the drums unfolded), `note-links-pick` (notes picked, two copies),
//!   `msg=group-two` (a second group of two lines; the layers list then shows both groups); `msg=lock:<i>`, `hide:<i>`,
//!   `mute:<i>`, `solo:<i>` (canvas instrument i's toggles in its list), `list-hover:<i>` (the
//!   pointer on its row); `msg=subselect` (part of a shape's points subselected), `msg=cut` (a
//!   click of the knife on a shape: two pieces, the right one selected; `msg=tool:knife` and
//!   `hold=` show its dashed stroke and the shapes' landmarks, `drag=` cuts), `msg=full-width` (a line across
//!   the whole arrangement, selected; `msg=fit` first shows it all); `msg=height:<i>:<px>` (track i of the lanes under the
//!   editor, top to bottom, that tall by hand);
//! - `msg=fullscreen` (the app's full screen flag toggled: there is no real window);
//! - `msg=matrix-rows:<n>`: n made-up matrix rows (a new curve each, on the synth's pan), so
//!   the toolbar's matrix button shows its connections;
//! - `msg=matrix-shapes:<n>`: n made-up matrix rows from the canvas's shapes (each in its
//!   instrument's colour; curves where there are none), and `msg=matrix-off:<i>` (row i
//!   bypassed): the toolbar's ring of jacks with its cords in their colours, past its cap, and
//!   a bypassed one dashed; `move=` onto the add "+" then `wait=300` opens the add menu by
//!   hover;
//! - `msg=matrix-pick` (the matrix window's picker for new rows, every kind of target) and
//!   `msg=matrix-chords` (its "chords" kind: the chord and part selectors, a new curve and the
//!   chord picked); look with `window=matrix` after;
//! - mixdowns (see `model::artifacts`): `msg=mixdowns` (the made-up history of `history-fork`
//!   with two mixdowns on it: one of part a at the current step, its file there; an older one
//!   whose file is gone, dimmed) then `msg=timeline` (the history's timeline, its markers);
//!   `msg=fixtures` gives "glass arpeggios" two mixdowns: `msg=projects` shows its tile's counter
//!   (`move=` onto the tile: its tooltip, "2 mixdowns");
//! - hotspots (see `app::hotspots`): `msg=hotspots` (the panel's flame tab, again: back),
//!   `msg=inspect:<channel>`, `msg=add-fx:<channel>:<plugin>` (e.g. `add-fx:a0:tg-space`),
//!   `msg=hotspot:<channel>:<row>` (a row's flame), `msg=collapse:<channel>:<row>` (its fold in
//!   its inspector), `msg=hot-collapse:<channel>[:<row>]` (a group's or a row's fold in the
//!   hotspots panel). A channel: `i0` (an instrument), `a0` (an audio track, top first), `d0` (a
//!   drum track), `r0` (a piano roll track), `drums`, `main`; a row: `synth.pads`, `synth.osc`,
//!   `synth.env`, `piano.pads`, `piano.touch`, `mid.sound`, `mid.pads`, `mid.env`,
//!   `plugin`, `drums.levels`, `drums.pad`, `audio.channels`, `audio.playback`, or `fx0`,
//!   `fx1`... (its nth effect);
//! - an xy pad's automation (see `app::xy_route`): `msg=xy-path:<both|one|sends|perf>`, the
//!   synth's filter pad driven by made-up loops on both axes (a Lissajous figure) or across only,
//!   its sends' pad by two, or a performance pad by two (the panel open);
//!   `msg=move-playhead:<0..1>` then shows its dot there, and a `drag=` on the pad followed by
//!   `wait=<ms>` its hand's trail fading;
//! - auto-automate (see `app::autoauto`; refused while `AUTO_AUTOMATE_AVAILABLE` is false): `msg=auto:<slider|pad|strip|sends|wave|aux>[-hot][:<capturing|stopped|loop>][:playing]`,
//!   (`wave`: oscillator 1's wave, `aux`: main's aux solo switch: stepped lanes),
//!   a made-up capture under the synth's oscillators' row (its mix fader) or its pads' row (the
//!   filter pad), under the mixer's strips (`strip`: its volume) or the inspector's head
//!   (`sends`: its sends pad), in its inspector or (`-hot`: gather the row with `msg=hotspot:i0:synth.osc` or
//!   `synth.pads` and show the panel with `msg=hotspots` first) the hotspots panel; mid-movement,
//!   stopped (the hint) or a loop picked and previewed; `playing`: begun at bar 2 (bar numbers);
//! - a take's lane (see `app::rec_lane`): `msg=rec:<audio|roll>[:<recording|stopped|loop>][:add]`,
//!   a made-up take on a new audio track or piano roll instrument, begun half a bar in:
//!   mid-take, stopped with its whole bars picked and heard, or a one-bar piece picked; `add`: a
//!   piano roll overdub over a two-bar part (with `loop`, the "repeat" switch shows);
//! - the chord row and song parts (see `app::sections`):
//!   `msg=chords:<idle|recording|stopped|parts:<n>|playing:<letter>[:<n>]|menu>`: the row with V
//!   chosen; a made-up chord take (I V vi IV and a modulation, begun half a bar in) mid-take or
//!   stopped with its whole bars picked and heard; `n` made-up parts; part `letter` of `n` (at
//!   least 3) playing half way through; the first part's right-click menu;
//!   `msg=chords:matrix[:<custom|seventh|off|now>[:<n>]]`: V chosen, the matrix unfolded (its
//!   chords as the row's blocks, each colour line its root then a gradient through its other
//!   tones) with the options under it and `n` parts (3); `custom` a 3/16 custom lead-in with held
//!   notes moving; `seventh` G7 chosen in the full voicing; `off` the lead-in off (its held-notes
//!   switch faint); `now` timing now (the word that it leaves no lead-in). The parts end on the
//!   canvas's right edge and the chevron sits in the tail beside the row, over the bar buttons
//!   (`size=960x640` for the crowded row, `msg=theme:light` for the light look);
//!   `msg=chords:panel[:pad=<n>][:hover=<d>,<kind>][:tab=<instrument>][:drag=<d>,<kind>][:pulse=<i>][:lane][:pick=<i>][:menu=<i>][:roll][:key=<root>:<mode>][:closed][:auto][:parts][:keyed][:tied][:step=<part>,<i>][:global]`:
//!   the chord panel (see `app::chord_panel`) open in c major, V chosen: `n` chords in the
//!   scratchpad, a cell hovered (its info on the right: staff, keys, fretboard), the tab
//!   instrument, a cell dragged over the scratchpad's second place, a scratchpad chord pulsing,
//!   the lane in scratchpad mode, scratchpad chord `i` chosen or its menu, a piano roll
//!   instrument playing chords the roll recognises (its strip's chord blocks; `move=` over one
//!   shows its "+"), another key, the panel closed again; `parts` its parts & structures (made
//!   up), `keyed` two parts of keys alone and a structure of them, `tied` part 1's automation listed, `step` a part's chord picked with a lead-in of its
//!   own, `global` the transition's "apply globally". `msg=export-part` / `msg=export-structure`:
//!   the mixdown popup on a part or a structure of those;
//! - the super matrix window (see `app::super_matrix`): `window=super` shows it (the piano
//!   room's in the room), `msg=super[:demo][:played=<n>][:panel][:tab][:dim][:bright][:chromatic][:absolute][:schemes][:ink=<auto|contrast|#rrggbb>][:<dim-by|global|font|root-shade|mix-shade|dark-tint|flip>=<value>][:<root-weight|name-weight>=<light|regular|medium|semibold|bold>][:hover=<quality>][:drag]` its states,
//! - the key panel (see `app::key_panel`): `msg=key-panel[:modulate][:<root>:<mode>][:tab=<guitar|bass|ukulele|banjo>][:preview=<i>]`,
//!   open (to modulate, not on the project's key); on a root (`C`, `D#`...) and mode (dashes for spaces: `harmonic-minor`); its tab on
//!   that instrument; a preview shown sounding its `i`th note (held there);
//! - `msg=extract:<track id>:<melody|bass|drums>`: an audio track's extraction, run to its end;
//! - `msg=pad:<left|right|up|down|cross|triangle|square|circle>`: a gamepad's general control
//!   pressed on the made-up pad (see `app::pad_keys`; `msg=chop-pad` first: held by tg-chop).
//! - `msg=bring:versions` / `msg=bring:projects` (the chooser of tracks to bring over),
//!   `msg=open:<name>` (a project by name), `msg=bring-from:<name>` (its tracks offered);
//! - micro-timing (see `app::timing`): `msg=nudge:<hit|note|shape|audio>:<i>:<ms>` (the `i`th
//!   drum hit or synth note by time, canvas shape, or audio track given a manual offset, 0:
//!   none, one undo step), `msg=timing-marks:<all|manual|off>` (which marks show),
//!   `msg=timing-demo` (off-beat snare ghosts the shuffle moves, chords around a3 for
//!   tg-piano's autotouch: `msg=piano` first);
//! - the shape panel's pulse (see `app::shape_panel`): `msg=pulse-open` (opened or folded),
//!   `msg=pulse:<k>,<n>` (the selected shapes on a euclidean pulse); its transform: `msg=xf-fold`;
//! - physics tangents (see `app::physics`): `msg=physics-shape` (a zig-zag curve melody over two
//!   bars, selected), `msg=tangent:<target>:<gravity>,<inertia>,<friction>,<attraction>` (a
//!   tangent on the lone selected shape with those settings; target `notes`, `none`, or picked
//!   through pick mode: `cutoff`, `volume`, `pan`, `aux-solo`), `msg=physics-open:<n>` (the
//!   selected shape's nth tangent open in its panel; 0: none), `msg=derivative-math:<0…3>` (the
//!   open one based on that derivative), `msg=derivative-target` (its first control's range and
//!   gain open), `msg=matrix-gain:<g>` (the first matrix row's gain),
//!   `msg=row-physics:<g>,<i>,<f>,<a>`
//!   (the first matrix row given a physics transformer);
//! - creating a to-do (see `app::todo_pick`): `msg=todo-start` (the window captured, pick mode;
//!   then `drag=` or `click=` picks, `type=` names it, `key=enter` creates it),
//!   `msg=todo-ripple:<x>,<y>[:grand]` (a set of ripples from there), `msg=todo-freeze:<s>`
//!   (every set held at that age);
//! - `msg=kit-edit`: the kit editor on a made-up kit (`hold=` from a chip: a sound dragged);
//! - `wait=<ms>`: time passing (a tooltip's delay), then frames;
//! - `shot=<file.png>`: a picture now (the last one is `<out.png>`).
//!
//! Every step is followed by frames until the app settles (each one with a redraw and a tick).
//! The clock is the machine's, so anything animated (a pulse, a playhead) may differ between
//! runs; the demo content is fixed. Tasks (file dialogs, background work such as the history's
//! size) are not run: what waits on one shows its waiting state.

use crate::app::{Message, Tangents};
use crate::isolation;
use iced::advanced::renderer::Headless;
use iced::{Event, Point, Size, mouse, window};
use iced_runtime::user_interface::{Cache, UserInterface};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

/// Frames run after a step, at most, for the app to settle.
const SETTLE_FRAMES: usize = 8;

pub fn run(args: &[String]) -> ExitCode {
    match look(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tangents --screenshot: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The steps of a run: the picture's path, the scene, the data folder, the steps.
#[derive(Debug, PartialEq)]
pub struct Script {
    pub out: PathBuf,
    pub scene: crate::shot::Scene,
    pub data: Option<PathBuf>,
    pub steps: Vec<String>,
}

pub fn parse(args: &[String]) -> Result<Script, String> {
    let mut it = args.iter();
    let out = it.next().ok_or("usage: tangents --screenshot <out.png> [scene] [--data-dir <dir>] [step]...")?.into();
    let mut scene = crate::shot::Scene::Plain;
    let (mut data, mut steps) = (None, Vec::new());
    let mut first = true;
    while let Some(a) = it.next() {
        if a == "--data-dir" {
            data = Some(PathBuf::from(it.next().ok_or("--data-dir needs a folder")?));
        } else if first && !a.contains('=') {
            scene = crate::shot::Scene::parse(a).ok_or_else(|| format!("no scene `{a}`"))?;
        } else {
            steps.push(a.clone());
        }
        first = false;
    }
    Ok(Script { out, scene, data, steps })
}

fn look(args: &[String]) -> Result<(), String> {
    let script = parse(args)?;
    // The data folder: the one given (never the owner's), or a fresh one, removed afterwards.
    let temp = script.data.is_none().then(|| crate::tempdir::TempDir::new("tangents-look"));
    let data = script.data.clone().or_else(|| temp.as_ref().map(|t| t.to_path_buf())).ok_or("no data folder")?;
    isolation::enter(&data)?;
    let root = crate::model::project::default_root().ok_or("no data folder")?;
    crate::applog::init(crate::applog::folder(&root));
    soundcraft_dsp::plugins::space::start_worker();
    let store = crate::model::project::Store::new(root);
    let mut app = Tangents::boot(Some(store));
    crate::app::stage_scene(&mut app, script.scene);
    // The scene's project is a stand-in: never saved (only `msg=fixtures` makes projects).
    app.projects.placeholder = true;
    let mut look = Look::new(app)?;
    look.settle(&[]);
    for step in &script.steps {
        look.step(step)?;
    }
    look.shot(&script.out)?;
    drop(look);
    // A graphics error does not end the app (see `ui::gpu_guard`); a look run fails on one.
    let errors = crate::ui::gpu_guard::count();
    if errors > 0 {
        drop(temp);
        return Err(format!("{errors} graphics error(s) while drawing (see above)"));
    }
    drop(temp);
    Ok(())
}

/// The app, drawn offscreen.
pub struct Look {
    pub app: Tangents,
    renderer: iced::Renderer,
    size: Size,
    scale: f32,
    main: window::Id,
    /// The window looked at.
    window: window::Id,
    cache: Option<Cache>,
    cursor: Point,
}

/// Runs a future that does not wait on anything outside (the headless renderer's setup).
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

impl Look {
    pub fn new(mut app: Tangents) -> Result<Look, String> {
        let renderer =
            block_on(<iced::Renderer as Headless>::new(iced::Font::DEFAULT, iced::Pixels(16.0), None)).ok_or("no GPU for offscreen drawing")?;
        let main = window::Id::unique();
        app.set_main_window(main);
        // (A picture taken as something folds shows its chevron there.)
        crate::ui::chevron::still(true);
        let size = Size::new(1440.0, 900.0);
        let _ = app.update(Message::In(main, Box::new(Message::Resized(size))));
        Ok(Look { app, renderer, size, scale: 2.0, main, window: main, cache: None, cursor: Point::new(-1.0, -1.0) })
    }

    fn cursor(&self) -> mouse::Cursor {
        if self.cursor.x < 0.0 { mouse::Cursor::Unavailable } else { mouse::Cursor::Available(self.cursor) }
    }

    /// One frame: `events` go through the window's widgets; the messages they make (and those
    /// the app makes of what no widget took, as the window would) go to the app.
    fn frame(&mut self, events: &[Event]) -> usize {
        let mut events = events.to_vec();
        events.push(Event::Window(window::Event::RedrawRequested(Instant::now())));
        let cursor = self.cursor();
        let mut messages = Vec::new();
        let statuses = {
            let view = self.app.view_window(self.window);
            let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
            let (_, statuses) = ui.update(&events, cursor, &mut self.renderer, &mut iced_runtime::core::clipboard::Null, &mut messages);
            self.cache = Some(ui.into_cache());
            statuses
        };
        for (e, s) in events.into_iter().zip(statuses) {
            if self.app.view.peek.shown
                && let Some(m) = crate::app::inspector_tabs::peek_event(e.clone(), s, self.window)
            {
                messages.push(m);
            }
            if let Some(m) = crate::app::window_event(e, s, self.window) {
                messages.push(m);
            }
        }
        messages.push(Message::Tick(Instant::now()));
        let n = messages.len();
        let tasks: Vec<_> = messages.into_iter().map(|m| self.app.update(m)).collect();
        self.run_widget_tasks(tasks);
        n
    }

    /// What the tasks ask of the widgets (a scroll, a focus) done on the window as it is now, as
    /// the window's runtime does, and a capture of the window (`window::screenshot`: the
    /// offscreen picture, as the window's renderer would give it); creating a to-do's answers
    /// go to the app. The rest of what tasks do (dialogs, background work) is not heard.
    fn run_widget_tasks(&mut self, tasks: Vec<iced::Task<Message>>) {
        let mut streams: Vec<_> = tasks.into_iter().filter_map(iced_runtime::task::into_stream).collect();
        for _ in 0..4 {
            if streams.is_empty() {
                return;
            }
            let (ops, outputs) = self.poll_streams(&mut streams);
            self.run_ops(ops);
            // A finished operation's answer (and a capture's) is ready now.
            let (more_ops, more) = self.poll_streams(&mut streams);
            self.run_ops(more_ops);
            let mut next = Vec::new();
            for m in outputs.into_iter().chain(more) {
                let t = self.app.update(m);
                next.extend(iced_runtime::task::into_stream(t));
            }
            streams.retain(|_| false);
            streams.extend(next);
        }
    }

    /// What `streams` have ready now: widget operations to run, outputs for the app; a capture
    /// of the window is answered at once.
    fn poll_streams(
        &mut self,
        streams: &mut [iced_runtime::futures::BoxStream<iced_runtime::Action<Message>>],
    ) -> (Vec<Box<dyn iced::advanced::widget::Operation>>, Vec<Message>) {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let (mut ops, mut outputs) = (Vec::new(), Vec::new());
        for s in streams.iter_mut() {
            // What is ready now (a widget operation is; what waits on the world is left). A
            // channel's answer may take a second look to come out of it.
            let mut waits = 0;
            for _ in 0..16 {
                match s.as_mut().poll_next(&mut cx) {
                    std::task::Poll::Pending if waits < 2 => waits += 1,
                    std::task::Poll::Ready(Some(iced_runtime::Action::Widget(op))) => ops.push(op),
                    // Only creating a to-do's answers (the element found, the capture), where lit
                    // controls are, a
                    // screen key's and the tool switch's key (once no text field has focus), and a track's
                    // name let go of by a click elsewhere: what other tasks output
                    // stays unheard here, as it always was.
                    std::task::Poll::Ready(Some(iced_runtime::Action::Output(m @ (Message::Todo(_) | Message::HeadName(_) | Message::Nav(_) | Message::Quick(_) | Message::Lit(..))))) => outputs.push(m),
                    std::task::Poll::Ready(Some(iced_runtime::Action::Window(iced_runtime::window::Action::Screenshot(_, channel)))) => {
                        let (w, h, rgba) = self.pixels();
                        let _ = channel.send(window::Screenshot::new(rgba, Size::new(w, h), self.scale));
                    }
                    std::task::Poll::Ready(Some(_)) => {}
                    _ => break,
                }
            }
        }
        (ops, outputs)
    }

    fn run_ops(&mut self, ops: Vec<Box<dyn iced::advanced::widget::Operation>>) {
        use iced::advanced::widget::operation::Outcome;
        if ops.is_empty() {
            return;
        }
        let view = self.app.view_window(self.window);
        let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
        for mut op in ops {
            for _ in 0..8 {
                ui.operate(&self.renderer, op.as_mut());
                match op.finish() {
                    Outcome::Chain(next) => op = next,
                    _ => break,
                }
            }
        }
        self.cache = Some(ui.into_cache());
    }

    /// Every text the window shows now, overlays (open panels) included, in order.
    #[cfg(test)]
    pub fn texts(&mut self) -> Vec<String> {
        struct Texts(Vec<String>);
        impl iced::advanced::widget::Operation for Texts {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
                operate(self);
            }
            fn text(&mut self, _id: Option<&iced::advanced::widget::Id>, _bounds: iced::Rectangle, text: &str) {
                self.0.push(text.to_string());
            }
        }
        let mut found = Texts(Vec::new());
        let view = self.app.view_window(self.window);
        let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
        ui.operate(&self.renderer, &mut found);
        self.cache = Some(ui.into_cache());
        found.0
    }

    /// `op` run over the window's widgets as they are now (to read where things are).
    #[cfg(test)]
    pub fn operate(&mut self, op: &mut dyn iced::advanced::widget::Operation) {
        let view = self.app.view_window(self.window);
        let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
        ui.operate(&self.renderer, op);
        self.cache = Some(ui.into_cache());
    }

    /// `op` run over `e` laid out in `size` (a part of a window on its own).
    #[cfg(test)]
    pub fn operate_on<M>(&mut self, e: iced::Element<'_, M>, size: Size, op: &mut dyn iced::advanced::widget::Operation) {
        let mut ui = UserInterface::build(e, size, iced_runtime::user_interface::Cache::default(), &mut self.renderer);
        ui.operate(&self.renderer, op);
    }

    /// The messages a press at `at` makes (the app is not given them).
    #[cfg(test)]
    pub fn press_messages(&mut self, at: Point) -> Vec<Message> {
        self.cursor = at;
        self.settle(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
        let mut messages = Vec::new();
        let view = self.app.view_window(self.window);
        let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
        let _ = ui.update(
            &[Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))],
            self.cursor(),
            &mut self.renderer,
            &mut iced_runtime::core::clipboard::Null,
            &mut messages,
        );
        self.cache = Some(ui.into_cache());
        messages
    }

    /// Lets go of a press off everything: what was held ends, no button is clicked.
    #[cfg(test)]
    pub fn release_away(&mut self) {
        let at = std::mem::replace(&mut self.cursor, Point::new(-1.0, -1.0));
        self.settle(&[Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
        self.cursor = at;
    }

    /// The messages a click (press and release) at `at` makes (the app is not given them): a
    /// button's are made on the release.
    #[cfg(test)]
    pub fn click_messages(&mut self, at: Point) -> Vec<Message> {
        self.cursor = at;
        self.settle(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
        let mut messages = Vec::new();
        let view = self.app.view_window(self.window);
        let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
        let _ = ui.update(
            &[Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))],
            self.cursor(),
            &mut self.renderer,
            &mut iced_runtime::core::clipboard::Null,
            &mut messages,
        );
        self.cache = Some(ui.into_cache());
        messages
    }

    /// The pointer moved to `p`: one frame, no settling (for timing).
    #[cfg(test)]
    pub fn move_once(&mut self, p: Point) {
        self.cursor = p;
        self.frame(&[Event::Mouse(mouse::Event::CursorMoved { position: p })]);
    }

    /// The cursor the window shows now (none if it could not tell).
    #[cfg(test)]
    pub fn interaction(&mut self) -> Option<mouse::Interaction> {
        let cursor = self.cursor();
        let view = self.app.view_window(self.window);
        let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
        let mut none = Vec::new();
        let (state, _) = ui.update(&[], cursor, &mut self.renderer, &mut iced_runtime::core::clipboard::Null, &mut none);
        self.cache = Some(ui.into_cache());
        match state {
            iced_runtime::user_interface::State::Updated { mouse_interaction, .. } => Some(mouse_interaction),
            iced_runtime::user_interface::State::Outdated => None,
        }
    }

    /// What the window's widgets ask for after a redraw at `now` (as a window delivers one after
    /// each frame it draws): the next redraw they want, if any, and the messages they made then
    /// (given to the app, as a window would). A window at rest asks for nothing.
    #[cfg(test)]
    pub fn after_redraw(&mut self, now: Instant) -> (Option<window::RedrawRequest>, usize) {
        let mut messages = Vec::new();
        let state = {
            let view = self.app.view_window(self.window);
            let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
            let events = [Event::Window(window::Event::RedrawRequested(now))];
            let (state, _) = ui.update(&events, self.cursor(), &mut self.renderer, &mut iced_runtime::core::clipboard::Null, &mut messages);
            self.cache = Some(ui.into_cache());
            state
        };
        let n = messages.len();
        for m in messages {
            let _ = self.app.update(m);
        }
        let wanted = match state {
            iced_runtime::user_interface::State::Updated { redraw_request: window::RedrawRequest::Wait, .. } => None,
            iced_runtime::user_interface::State::Updated { redraw_request, .. } => Some(redraw_request),
            iced_runtime::user_interface::State::Outdated => Some(window::RedrawRequest::NextFrame),
        };
        (wanted, n)
    }

    /// The pointer placed at `p` (no frames): where it rests while the app is watched.
    #[cfg(test)]
    pub fn rest_pointer(&mut self, p: Point) {
        self.cursor = p;
    }

    /// Draws the window as it is now, without taking a picture (for timing).
    #[cfg(test)]
    pub fn draw(&mut self) {
        let theme = self.app.theme().clone();
        let base = crate::ui::theme::base(&theme);
        let cursor = self.cursor();
        let view = self.app.view_window(self.window);
        let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
        ui.draw(&mut self.renderer, &theme, &iced::advanced::renderer::Style { text_color: base.text_color }, cursor);
        self.cache = Some(ui.into_cache());
    }

    /// `events`, then frames until nothing more comes of them.
    pub fn settle(&mut self, events: &[Event]) {
        self.frame(events);
        for _ in 0..SETTLE_FRAMES {
            // A redraw and a tick make two messages: anything more is the app still moving.
            if self.frame(&[]) <= 2 {
                break;
            }
        }
        // The projects' index, read off the UI thread, is in (see `project_panel`).
        for _ in 0..400 {
            if !self.app.index_building() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.frame(&[]);
        }
        // A zoom glide lands (the picture shows where it goes, not a frame on the way).
        if self.app.view.glide.is_some() {
            self.app.finish_glide();
            self.frame(&[]);
        }
        // And the settings panel's slide.
        if self.app.settings_side_sliding() {
            self.app.finish_settings_slide();
            self.frame(&[]);
            self.frame(&[]);
        }
        // And the track headers' controls, in or out.
        if self.app.heads_fading() {
            self.app.finish_heads();
            self.frame(&[]);
        }
        // So does a slide between the screens (unless held part way: `msg=slide:...`).
        if self.app.slide.is_some_and(|s| s.frozen.is_none()) {
            self.app.finish_slide();
            self.frame(&[]);
        }
    }

    fn at(v: &str) -> Result<Vec<f32>, String> {
        v.split(',').map(|x| x.trim().parse::<f32>().map_err(|_| format!("not a number: {x}"))).collect()
    }

    pub fn step(&mut self, step: &str) -> Result<(), String> {
        let (what, v) = step.split_once('=').unwrap_or((step, ""));
        let mouse_at = |p: Point| Event::Mouse(mouse::Event::CursorMoved { position: p });
        match what {
            "size" => {
                let (w, h) = v.split_once('x').ok_or("size=WxH")?;
                self.size = Size::new(w.parse().map_err(|_| "size=WxH")?, h.parse().map_err(|_| "size=WxH")?);
                self.cache = None;
                let _ = self.app.update(Message::In(self.window, Box::new(Message::Resized(self.size))));
                self.settle(&[]);
            }
            "scale" => self.scale = v.parse().map_err(|_| "scale=1 or scale=2")?,
            "move" | "click" | "rclick" => {
                let p = Self::at(v)?;
                let p = Point::new(*p.first().ok_or("x,y")?, *p.get(1).ok_or("x,y")?);
                self.cursor = p;
                self.settle(&[mouse_at(p)]);
                if what != "move" {
                    let b = if what == "click" { mouse::Button::Left } else { mouse::Button::Right };
                    self.settle(&[Event::Mouse(mouse::Event::ButtonPressed(b))]);
                    self.settle(&[Event::Mouse(mouse::Event::ButtonReleased(b))]);
                }
            }
            "drag" | "hold" => {
                // Through every point given (two or more), eight moves a leg; `hold` keeps the
                // button down at the end (a drag caught under way; `release` lets go).
                let p = Self::at(v)?;
                if p.len() < 4 || p.len() % 2 != 0 {
                    return Err("drag=x,y,x2,y2[,x3,y3...]".into());
                }
                let pts: Vec<Point> = p.chunks(2).map(|c| Point::new(c[0], c[1])).collect();
                self.cursor = pts[0];
                self.settle(&[mouse_at(self.cursor), Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))]);
                for w in pts.windows(2) {
                    for k in 1..=8 {
                        let f = k as f32 / 8.0;
                        self.cursor = Point::new(w[0].x + (w[1].x - w[0].x) * f, w[0].y + (w[1].y - w[0].y) * f);
                        self.settle(&[mouse_at(self.cursor)]);
                    }
                }
                if what == "drag" {
                    self.settle(&[Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
                }
            }
            "release" => self.settle(&[Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]),
            // The right button alone, down or up, where the pointer is (with `hold=`: the tool
            // switch's chord).
            "rpress" => self.settle(&[Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))]),
            "rrelease" => self.settle(&[Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Right))]),
            // A key held down, or let go (`key=` does both).
            "keydown" | "keyup" => {
                let (down, up) = keys::events(v)?;
                self.settle(&[if what == "keydown" { down } else { up }]);
            }
            "wheel" => {
                let p = Self::at(v)?;
                let [x, y, dy] = p[..] else { return Err("wheel=x,y,dy".into()) };
                self.cursor = Point::new(x, y);
                let delta = mouse::ScrollDelta::Lines { x: 0.0, y: dy };
                self.settle(&[mouse_at(self.cursor), Event::Mouse(mouse::Event::WheelScrolled { delta })]);
            }
            "key" => {
                let (down, up) = keys::events(v)?;
                self.settle(&[down]);
                self.settle(&[up]);
            }
            "type" => {
                for c in v.chars() {
                    let (down, up) = keys::char_events(c);
                    self.settle(&[down, up]);
                }
            }
            "window" => {
                self.window = match v {
                    "main" => self.main,
                    "matrix" => {
                        if !self.app.matrix_open() {
                            let _ = self.app.update(Message::Matrix(crate::app::matrix_window::MatrixMsg::Open));
                        }
                        self.app.matrix_window().ok_or("the matrix window did not open")?
                    }
                    "super" => {
                        if self.app.super_window().is_none() {
                            let _ = self.app.update(Message::Super(crate::app::super_matrix::SuperMsg::Open));
                        }
                        self.app.super_window().ok_or("the super matrix window did not open")?
                    }
                    _ => return Err("window=main, window=matrix or window=super".into()),
                };
                self.cache = None;
                let _ = self.app.update(Message::In(self.window, Box::new(Message::Resized(self.size))));
                self.settle(&[]);
            }
            "msg" => {
                if !crate::app::look_step(&mut self.app, v) {
                    return Err(format!("no msg `{v}`"));
                }
                self.settle(&[]);
            }
            "shot" => self.shot(Path::new(v))?,
            // Time passing (a tooltip's delay, say), then frames.
            "wait" => {
                let ms: u64 = v.parse().map_err(|_| format!("wait=<ms>, not `{v}`"))?;
                std::thread::sleep(std::time::Duration::from_millis(ms.min(5000)));
                self.settle(&[]);
            }
            _ => return Err(format!("no step `{step}`")),
        }
        Ok(())
    }

    /// The window as it is now, to a PNG; said on stdout.
    pub fn shot(&mut self, path: &Path) -> Result<(), String> {
        let (w, h) = self.save(path)?;
        println!("screenshot: {} ({w}x{h} px, scale {})", path.display(), self.scale);
        Ok(())
    }

    /// The window as it is now, to a PNG; its size in pixels. Prints nothing.
    pub fn save(&mut self, path: &Path) -> Result<(u32, u32), String> {
        let (w, h, rgba) = self.pixels();
        let img = image::RgbaImage::from_raw(w, h, rgba).ok_or("the picture's size does not match its pixels")?;
        img.save(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok((w, h))
    }

    /// The window as it is now: its size in pixels and its RGBA bytes.
    pub fn pixels(&mut self) -> (u32, u32, Vec<u8>) {
        let theme = self.app.theme().clone();
        let base = crate::ui::theme::base(&theme);
        let cursor = self.cursor();
        {
            let view = self.app.view_window(self.window);
            let mut ui = UserInterface::build(view, self.size, self.cache.take().unwrap_or_default(), &mut self.renderer);
            // A redraw's update first, as a window's would be: it lays out the overlays (menus,
            // popovers) and settles each widget's status (a button that never saw one is drawn
            // disabled).
            let redraw = [Event::Window(window::Event::RedrawRequested(Instant::now()))];
            let mut none = Vec::new();
            let _ = ui.update(&redraw, cursor, &mut self.renderer, &mut iced_runtime::core::clipboard::Null, &mut none);
            ui.draw(&mut self.renderer, &theme, &iced::advanced::renderer::Style { text_color: base.text_color }, cursor);
            self.cache = Some(ui.into_cache());
        }
        let (w, h) = ((self.size.width * self.scale).round() as u32, (self.size.height * self.scale).round() as u32);
        let rgba = Headless::screenshot(&mut self.renderer, Size::new(w, h), self.scale, base.background_color);
        (w, h, rgba)
    }
}

pub(crate) mod keys {
    use iced::Event;
    use iced::keyboard::{self, Key, Location, Modifiers, key};
    use iced_runtime::core::SmolStr;

    fn code(c: char) -> Option<key::Code> {
        use key::Code as C;
        Some(match c.to_ascii_lowercase() {
            'a' => C::KeyA,
            'b' => C::KeyB,
            'c' => C::KeyC,
            'd' => C::KeyD,
            'e' => C::KeyE,
            'f' => C::KeyF,
            'g' => C::KeyG,
            'h' => C::KeyH,
            'i' => C::KeyI,
            'j' => C::KeyJ,
            'k' => C::KeyK,
            'l' => C::KeyL,
            'm' => C::KeyM,
            'n' => C::KeyN,
            'o' => C::KeyO,
            'p' => C::KeyP,
            'q' => C::KeyQ,
            'r' => C::KeyR,
            's' => C::KeyS,
            't' => C::KeyT,
            'u' => C::KeyU,
            'v' => C::KeyV,
            'w' => C::KeyW,
            'x' => C::KeyX,
            'y' => C::KeyY,
            'z' => C::KeyZ,
            '0' => C::Digit0,
            '1' => C::Digit1,
            '2' => C::Digit2,
            '3' => C::Digit3,
            '4' => C::Digit4,
            '5' => C::Digit5,
            '6' => C::Digit6,
            '7' => C::Digit7,
            '8' => C::Digit8,
            '9' => C::Digit9,
            ' ' => C::Space,
            _ => return None,
        })
    }

    fn pair(k: Key, physical: key::Physical, modifiers: Modifiers, text: Option<SmolStr>) -> (Event, Event) {
        let down = keyboard::Event::KeyPressed {
            key: k.clone(),
            modified_key: k.clone(),
            physical_key: physical,
            location: Location::Standard,
            modifiers,
            text,
            repeat: false,
        };
        let up = keyboard::Event::KeyReleased { key: k.clone(), modified_key: k, physical_key: physical, location: Location::Standard, modifiers };
        (Event::Keyboard(down), Event::Keyboard(up))
    }

    fn physical(c: Option<key::Code>) -> key::Physical {
        c.map_or(key::Physical::Unidentified(key::NativeCode::Unidentified), key::Physical::Code)
    }

    /// A character typed.
    pub fn char_events(c: char) -> (Event, Event) {
        let s: SmolStr = c.to_string().into();
        pair(Key::Character(s.clone()), physical(code(c)), Modifiers::empty(), Some(s))
    }

    /// `cmd+shift+z`, `space`, `a`: the key's press and release.
    pub fn events(spec: &str) -> Result<(Event, Event), String> {
        let mut modifiers = Modifiers::empty();
        let mut parts: Vec<&str> = spec.split('+').collect();
        let name = parts.pop().ok_or("key=…")?;
        for m in parts {
            modifiers |= match m {
                "cmd" => Modifiers::LOGO,
                "shift" => Modifiers::SHIFT,
                "alt" => Modifiers::ALT,
                "ctrl" => Modifiers::CTRL,
                _ => return Err(format!("no modifier `{m}`")),
            };
        }
        use key::{Code as C, Named as N};
        let named = |n: N, c: C| -> (Key, key::Physical) { (Key::Named(n), key::Physical::Code(c)) };
        let (k, p) = match name {
            "space" => named(N::Space, C::Space),
            "escape" | "esc" => named(N::Escape, C::Escape),
            "enter" | "return" => named(N::Enter, C::Enter),
            "tab" => named(N::Tab, C::Tab),
            "backspace" => named(N::Backspace, C::Backspace),
            "delete" => named(N::Delete, C::Delete),
            "left" => named(N::ArrowLeft, C::ArrowLeft),
            "right" => named(N::ArrowRight, C::ArrowRight),
            "up" => named(N::ArrowUp, C::ArrowUp),
            "down" => named(N::ArrowDown, C::ArrowDown),
            s if s.chars().count() == 1 => {
                let c = s.chars().next().unwrap_or(' ');
                (Key::Character(c.to_string().into()), physical(code(c)))
            }
            _ => return Err(format!("no key `{name}`")),
        };
        let text = match &k {
            Key::Character(s) if modifiers.is_empty() || modifiers == Modifiers::SHIFT => Some(s.clone()),
            _ => None,
        };
        Ok(pair(k, p, modifiers, text))
    }
}

#[cfg(test)]
mod tests;
