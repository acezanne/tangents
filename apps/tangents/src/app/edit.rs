//! The toolbar's, the synth pane's and the drum header's actions, and the keyboard's edits.

use super::{KnobTurn, Message, Part, Projects, Tangents, fmt_bpm};
use crate::model::notes::{self, NoteKey};
use crate::model::project::{self, ProjectFile};
use crate::state::{CanvasTool, Editor, Focus, Popup, Tool};
use crate::studio::Studio;
use crate::ui::fader;
use crate::ui::knob::{KnobEvent, KnobInput};
use crate::ui::menu::FILTER_ID;
use iced::{Task, window};
use soundcraft_engine::model::TrackId;
use soundcraft_mix::INSTRUMENT_SLOT;

/// Tempo limits.
pub const BPM_MIN: f64 = 40.0;
pub const BPM_MAX: f64 = 240.0;

/// The notes in `after` that are not in `before` (as a multiset).
fn appeared(before: &[NoteKey], after: &[NoteKey]) -> Vec<NoteKey> {
    let mut pool = before.to_vec();
    after
        .iter()
        .filter(|n| match pool.iter().position(|p| p == *n) {
            Some(i) => {
                pool.swap_remove(i);
                false
            }
            None => true,
        })
        .copied()
        .collect()
}

impl Tangents {
    /// Tab: the piano roll view or the canvas (only while the roll view is kept, `ROLL_VIEW`).
    fn toggle_editor(&mut self) {
        if crate::state::ROLL_VIEW {
            self.set_editor(if self.view.editor == Editor::Canvas { Editor::Roll } else { Editor::Canvas });
        }
    }

    /// Escape: autorepeat's ghosts showing, they go alone; else what is in hand is dropped, a
    /// popup closes, or the selection goes.
    fn escape(&mut self) {
        if self.ar.suggest.is_some() {
            self.autorepeat_dismiss();
            return;
        }
        // The play strip's round, else its kept ones (see `margin_play`).
        if self.view.editor == Editor::Canvas && self.strip_escape() {
            return;
        }
        if self.chord_drag_escape() || self.move_escape() || self.ctx_escape() {
            return;
        }
        // The floating 3D object (a popup open over it closes first).
        if self.view.popup.is_none() && (self.con_escape() || self.pop_escape() || self.object_escape()) {
            return;
        }
        if self.head_name_escape() {
            return;
        }
        // The plugin wall (a popup open over it closes first).
        if self.view.popup.is_none() && self.wall_escape() {
            return;
        }
        if self.view.popup.take().is_none() && !self.lane_escape() {
            match self.view.focus {
                Focus::Lane => self.view.lane_selection.clear(),
                Focus::Drums => self.view.drum_sel.clear(),
                Focus::Notes if self.view.editor == Editor::Canvas => self.canvas_escape(),
                Focus::Notes | Focus::Roll => self.view.selection.clear(),
                Focus::Autos => self.view.focus = Focus::Notes,
            }
            self.events_offer_escape();
        }
    }

    /// Autorepeat's messages: tab (the ghosts filled, else piano roll / canvas), the toggles.
    fn autorepeat_msg(&mut self, m: &Message) {
        match m {
            Message::AutoTab => {
                // The play strip's round first (see `margin_play`).
                let strip = self.view.editor == Editor::Canvas && self.strip_tab();
                if !strip && !self.autorepeat_tab() {
                    self.toggle_editor();
                }
            }
            Message::ToggleRollAutorepeat => self.toggle_roll_autorepeat(),
            Message::ToggleAutorepeatOff => self.toggle_autorepeat_off(),
            Message::ToggleWrapDraw => self.toggle_wrap_draw(),
            _ => {}
        }
    }

    pub(super) fn edit(&mut self, message: Message) -> Task<Message> {
        match message {
            // While a take is on its way, space ends it (the arrangement plays on).
            Message::TogglePlay => {
                // The loop dialog's audition gives the player back first (see `loop_dialog`).
                self.loop_stop();
                if !self.space_taken() {
                    self.toggle_play();
                }
            }
            Message::Undo | Message::Redo => self.history(matches!(message, Message::Redo)),
            Message::Escape => self.escape(),
            Message::Enter if self.rec_lane_enter() || self.sections_enter() => {}
            Message::Enter if self.view.editor == Editor::Canvas && self.curve_open() => self.finish_curve(),
            // The events lane's selection applied (see `events::span`).
            Message::Enter if self.events_enter() => {}
            // Enter with nothing to end, in another editor.
            Message::Enter => {}
            Message::SetEditor(e) => self.set_editor(e),
            Message::Group(on) => {
                if self.view.editor == Editor::Canvas {
                    self.group_selection(on);
                }
            }
            m @ (Message::AutoTab | Message::ToggleRollAutorepeat | Message::ToggleAutorepeatOff | Message::ToggleWrapDraw) => self.autorepeat_msg(&m),
            Message::SetCanvasTool(t) => self.set_canvas_tool(t),
            Message::BrushSmooth(v) => self.view.brush_smooth = v.clamp(0.0, 1.0),
            Message::BrushSmoothDone => self.keep_brush_smooth(),
            Message::BrushExpression(v) => self.view.brush_expression = v.clamp(0.0, 1.0),
            Message::BrushExpressionDone => self.keep_brush_ink(),
            Message::BrushTip(t) => {
                self.view.brush_tip = t;
                self.keep_brush_ink();
            }
            Message::DrawAid(m) => self.draw_aid(m),
            Message::WaveKind(k) => {
                self.ctx.menu = None;
                self.set_wave_kind(k);
                self.set_canvas_tool(CanvasTool::Wave);
            }
            Message::WaveKey(back) => {
                if self.view.editor == Editor::Canvas && self.view.canvas_tool == CanvasTool::Wave {
                    self.set_wave_kind(self.view.wave_kind.cycled(back));
                } else {
                    self.set_canvas_tool(CanvasTool::Wave);
                }
            }
            Message::ToggleSnap => self.view.snap = !self.view.snap,
            Message::ToggleNoteColours => self.toggle_note_colours(),
            Message::AddInstrument => {
                self.view.popup = None;
                self.add_instrument();
            }
            Message::AddAudio => {
                self.view.popup = None;
                self.add_audio_track();
            }
            Message::SetTool(t) if self.view.editor == Editor::Canvas => {
                self.view.tool = t;
                self.set_canvas_tool(if t == Tool::Draw { CanvasTool::Brush } else { CanvasTool::Select });
            }
            Message::SelectAll if self.view.focus == Focus::Drums => self.view.drum_sel = self.hits.clone(),
            Message::DeleteSelection if self.view.focus == Focus::Drums => self.delete_drum_selection(),
            // The left and right arrows step the play strip's rounds while the pointer is there.
            Message::Nudge(n) if n.steps != 0 && n.semitones == 0 && self.view.editor == Editor::Canvas && self.strip_takes_arrows() => {
                self.strip_step(n.steps.signum());
            }
            Message::Nudge(n) if self.view.focus == Focus::Drums => self.nudge_drum_selection(n),
            Message::Duplicate if self.view.focus == Focus::Drums => self.duplicate_drum_selection(),
            Message::Duplicate if self.view.focus == Focus::Roll => self.duplicate_notes(),
            Message::SelectAll if self.view.editor == Editor::Canvas && self.view.focus == Focus::Notes => self.select_all_shapes(),
            Message::DeleteSelection if self.view.editor == Editor::Canvas && self.view.focus == Focus::Notes => self.delete_selection(),
            Message::Nudge(n) if self.view.editor == Editor::Canvas && self.view.focus == Focus::Notes => self.nudge_selection(n),
            Message::Duplicate if self.view.editor == Editor::Canvas => self.duplicate(),
            Message::Mirror(axis) if self.view.editor == Editor::Canvas => self.mirror(axis),
            Message::Duplicate | Message::Mirror(_) => {}
            Message::Copy => {
                let _ = self.copy_notes();
            }
            Message::Cut => self.cut_notes(),
            Message::Paste => self.paste_notes(),
            Message::SelectAll if self.view.focus == Focus::Lane => self.view.lane_selection = self.lane_points.iter().map(|p| p.at).collect(),
            Message::SelectAll => self.view.selection = self.notes.clone(),
            Message::DeleteSelection if self.view.focus == Focus::Lane => self.delete_lane_selection(),
            Message::Nudge(n) if self.view.focus == Focus::Lane => self.nudge_lane(n),
            Message::ToggleLane => {
                self.view.lane_open = !self.view.lane_open;
                // A folded lane's points are out of sight: the keys go back to the notes.
                if !self.view.lane_open {
                    self.view.focus = Focus::Notes;
                }
            }
            Message::LaneParam(id) => self.show_in_lane(&id),
            Message::LaneVariance(t, id) => self.show_variance_lane(soundcraft_engine::model::TrackId(t), &id),
            Message::LaneFilter(f) => self.view.lane_filter = f,
            Message::ClearLane => self.clear_lane(),
            Message::LaneStamp => self.view.lane_stamp = !self.view.lane_stamp,
            Message::DeleteSelection => {
                let sel = notes::resolve(&self.view.selection, &self.notes);
                if !sel.is_empty() {
                    let r = self.studio.action("delete", |s, k| s.delete_notes(k, &sel));
                    self.report(r);
                    self.view.selection.clear();
                }
            }
            Message::Nudge(n) => self.nudge(n),
            Message::Zoom(f) => self.set_h_zoom(self.view.vp.px_per_beat * f),
            Message::SetTool(t) => self.view.tool = t,
            Message::Toggle(p) => return self.toggle_popup(p),
            Message::Dismiss => {
                self.view.popup = None;
                self.delete_armed = None;
                self.finish_typing();
            }
            Message::NewProject => self.new_project(),
            Message::OpenProject(id) => self.open_project(&id),
            Message::DeleteProject(id) => self.delete_project(id),
            Message::CopyProject(id) => return self.copy_project(id),
            Message::ProjectCopied(r) => return self.project_copied(r),
            Message::NameInput(s) => self.name_text = s,
            Message::NameDone => {
                self.projects.rename(&self.name_text);
                self.name_text = self.projects.meta.name.clone();
            }
            Message::SetRoot(r) => self.set_key(Some(r), None),
            Message::SetMode(m) => {
                self.set_key(None, Some(m));
                self.view.popup = None;
            }
            Message::ModeFilter(s) => self.view.mode_filter = s,
            Message::TempoInput(s) => self.tempo_input(s),
            Message::TempoDone => self.finish_typing(),
            Message::TempoStep(d) => {
                let bpm = (self.studio.bpm().round() + d).clamp(BPM_MIN, BPM_MAX);
                // Wheel steps in a row merge into one undo step.
                let key = self.tempo_key.get_or_insert_with(|| String::from("tangents-tempo-wheel")).clone();
                let r = self.studio.set_tempo(&key, bpm);
                self.report(r);
                self.tempo_key = None;
                self.tempo_text = fmt_bpm(bpm);
            }
            Message::TempoDrag(dy, fine) => self.tempo_drag(dy, fine),
            Message::TempoDragEnd => self.finish_typing(),
            Message::TempoLock => self.tempo_lock_click(),
            Message::SetSwing(v) => {
                self.studio.set_swing(v);
                self.projects.set_swing(self.studio.swing());
            }
            Message::SetGrid(g) => {
                self.set_grid(g);
                self.view.popup = None;
            }
            Message::GridText(s) => self.view.grid_text = s,
            Message::GridTyped => {
                // Invalid input is left in the field, quietly.
                if let Some(g) = crate::model::grid::typed(&self.view.grid_text) {
                    match (self.view.popup, self.override_track()) {
                        (Some(Popup::OvGrid), Some((t, _))) => self.set_override(t, super::settings::Ov::Grid(Some(g))),
                        _ => {
                            self.set_grid(g);
                            self.view.popup = None;
                        }
                    }
                }
            }
            m @ (Message::ToggleOverrides
            | Message::Override(..)
            | Message::SetColor(..)
            | Message::ColorText(_)
            | Message::ColorTyped(_)
            | Message::SystemColor(_)
            | Message::CustomColor(..)
            | Message::ClearCustom(_)) => {
                self.settings_message(m);
            }
            Message::Fullscreen => {
                let mode = if self.fullscreen { window::Mode::Windowed } else { window::Mode::Fullscreen };
                self.fullscreen = !self.fullscreen;
                return self.main_window_task(move |id| window::set_mode(id, mode));
            }
            Message::SetInstrument(part, id) => self.set_instrument(part, &id),
            Message::OpenEditor(part) => {
                let r = self.open_editor(part);
                self.report(r);
            }
            Message::ToggleMute(part) => {
                let t = self.track(part);
                let on = !self.studio.muted(t);
                let r = self.studio.action("mute", |s, k| s.set_mute(k, t, on));
                self.report(r);
            }
            Message::ToggleRowMute(row) => {
                // A performance toggle, like a fader move on a desk: kept in the tangents file,
                // not in the session's undo history, and heard from the next audio block. The
                // keys always mean the default drum track's pads.
                return self.update(self.row_mute_press(self.studio.base_drums, row));
            }
            Message::AddDrumTrack => {
                self.view.popup = None;
                self.add_drum_track();
            }
            Message::RemoveDrumTrack => self.remove_drum_track(),
            Message::DuplicateDrumTrack => {
                self.duplicate_track(self.studio.drums);
            }
            Message::ToggleHideUnused => {
                let t = self.studio.drums;
                self.projects.toggle_hide_unused(t);
            }
            Message::DrumKit(v) => self.choose_kit(v),
            Message::ToggleSynthPane => {
                self.view.synth_open = !self.view.synth_open;
                // A peeking panel pinned (or folded again): no peek left over.
                self.view.peek = Default::default();
            }
            Message::ToggleDrums => self.toggle_fold(false, self.studio.drums.0),
            Message::Choice(id, v) => {
                let r = self.studio.action("param", |s, k| s.set_param(k, id, v));
                self.report(r);
            }
            // The messages `dispatch` handles itself before it hands the rest here (see `mod.rs`),
            // named one by one and with no catch-all: a message added to `Message` and handled in
            // neither place does not compile, where it used to do nothing without a word.
            Message::ZoomH(..) | Message::ZoomV(..) | Message::ZoomVBy(..) | Message::ZoomFit | Message::Edge(..) | Message::ToStart | Message::KeyPanel(..)
            | Message::Mid(..) | Message::OnDrums(..) | Message::Hot(..) | Message::Insp(..) | Message::Nav(..) | Message::Info(..)
            | Message::AddRollTrack | Message::KeysRelease | Message::Focus(..) | Message::MoveHandNotes(..) | Message::OnRoll(..)
            | Message::NoteLinks(..) | Message::DrumSwitch(..) | Message::Kits(..) | Message::Space(..) | Message::Chop(..) | Message::Match(..) | Message::PadMap(..)
            | Message::Knob(..) | Message::SynthPad(..) | Message::NoiseLift(..) | Message::Mix(..) | Message::Roll(..) | Message::Canvas(..)
            | Message::Drums(..) | Message::Lane(..) | Message::Scroll(..) | Message::Ctx(..) | Message::ToggleLoop | Message::ToggleFollow
            | Message::MuteKey(..) | Message::Key(..) | Message::LiveKey(..) | Message::Tick(..) | Message::Backstop(..) | Message::Scrolled | Message::MarginWheel(..) | Message::Project(..)
            | Message::Todo(..) | Message::Lit(..) | Message::Unfolded(..) | Message::Quick(..) | Message::OpenLogFolder | Message::OpenDataFolder | Message::Credits(..) | Message::Panel(..) | Message::Setup(..)
            | Message::Object(..) | Message::Pop(..) | Message::Contraption(..) | Message::Bug | Message::BugDance(..) | Message::BugDanceDone | Message::Room(..) | Message::PianoHd(..) | Message::DragWindow | Message::NextVisual
            | Message::CloseRequested | Message::Screenshot(..) | Message::Audio(..) | Message::Rec(..) | Message::RollRec(..) | Message::RecLane(..)
            | Message::RollTake(..) | Message::Part(..) | Message::MarginPress | Message::MarginRelease | Message::Strip(..) | Message::Sing(..) | Message::Tip(..)
            | Message::Phys(..) | Message::Midi(..) | Message::Inst(..) | Message::Device(..) | Message::Rig(..) | Message::Chords(..)
            | Message::Section(..) | Message::Events(..) | Message::Export(..) | Message::Devices(..) | Message::Extract(..) | Message::Pattern(..)
            | Message::Variance(..) | Message::In(..) | Message::Moved(..) | Message::Resized(..) | Message::Matrix(..) | Message::Super(..)
            | Message::Controls(..) | Message::PadKey(..) | Message::CanvasInst(..) | Message::CanvasFlag(..) | Message::CanvasListHover(..)
            | Message::GroupsOpen(..) | Message::CanvasListLeave(..) | Message::TrackHeight(..) | Message::Perf(..) | Message::Wall(..) | Message::Loop(..)
            | Message::AddHover(..) | Message::Gallery(..) | Message::Move(..) | Message::InRow(..) | Message::Bound(..) | Message::Auto(..)
            | Message::MidiFile(..) | Message::Bring(..) | Message::Phone(..) | Message::Look(..) | Message::History(..) | Message::Rewind(..)
            | Message::Sess(..) | Message::Autos(..) | Message::HeadName(..) | Message::TrackHover(_) => {}
        }
        Task::none()
    }

    /// Undo or redo; the selection moves to the notes that came back or changed.
    pub(super) fn history(&mut self, redo: bool) {
        self.finish_typing();
        let before = self.notes.clone();
        // The engine's own steps first; older (or newer) ones from the history on disk.
        let held = if redo { self.studio.engine.can_redo() } else { self.studio.engine.can_undo() };
        let r = match (held, redo) {
            (true, true) => self.studio.redo(),
            (true, false) => self.studio.undo(),
            (false, _) => self.history_jump(redo),
        };
        self.report(r);
        let after = self.studio.notes();
        let back = appeared(&before, &after);
        if !back.is_empty() {
            self.view.selection = back;
        }
    }

    fn toggle_popup(&mut self, p: Popup) -> Task<Message> {
        self.delete_armed = None;
        if p == Popup::SynthInstrument {
            self.view.synth_open = true;
        }
        self.finish_typing();
        self.view.toggle(p);
        if self.view.popup == Some(Popup::Add) {
            self.bring_refresh();
        }
        if self.view.popup == Some(Popup::Settings) {
            self.scan_midi_ports();
        }
        if p == Popup::Projects {
            self.name_text = self.projects.meta.name.clone();
            if self.view.popup == Some(Popup::Projects) {
                self.project_panel_opened();
                self.gallery.menu = None;
                self.gallery_refresh();
                return Task::none();
            }
        }
        if matches!(self.view.popup, Some(Popup::TuneMode | Popup::MidSound))
            || (self.view.popup == Some(Popup::LaneParam) && matches!(self.lane_params, super::lane::LaneParams::Hosted(..)))
        {
            return super::keys::focus_in(super::keys::MAIN_ROOT, FILTER_ID);
        }
        Task::none()
    }

    /// Ends a typing session in the tempo or name field.
    pub(super) fn finish_typing(&mut self) {
        self.tempo_drag = None;
        if self.tempo_key.take().is_some() {
            self.studio.end_gesture();
        }
        self.tempo_text = fmt_bpm(self.studio.bpm());
        if self.name_text.trim() != self.projects.meta.name {
            self.projects.rename(&self.name_text);
        }
        self.name_text = self.projects.meta.name.clone();
    }

    /// Typing in the tempo field: every valid value is applied at once; the whole typing is one
    /// undo step.
    fn tempo_input(&mut self, s: String) {
        let clean: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.').take(6).collect();
        self.tempo_text = clean.clone();
        let Ok(bpm) = clean.parse::<f64>() else { return };
        if !(BPM_MIN..=BPM_MAX).contains(&bpm) || (bpm - self.studio.bpm()).abs() < 1e-6 {
            return;
        }
        let key = match &self.tempo_key {
            Some(k) => k.clone(),
            None => {
                let k = self.studio.gesture("tempo");
                self.tempo_key = Some(k.clone());
                k
            }
        };
        let r = self.studio.set_tempo(&key, bpm);
        self.report(r);
    }

    /// A drag on the tempo: about one bpm per 4 points (a tenth per 2 with shift), up faster.
    /// The whole drag is one undo step.
    fn tempo_drag(&mut self, dy: f32, fine: bool) {
        let start = match self.tempo_drag {
            Some(v) => v,
            None => {
                self.finish_typing();
                self.tempo_key = Some(self.studio.gesture("tempo"));
                self.studio.bpm()
            }
        };
        let per_point = if fine { 0.05 } else { 0.25 };
        let v = (start - f64::from(dy) * per_point).clamp(BPM_MIN, BPM_MAX);
        self.tempo_drag = Some(v);
        let bpm = if fine { (v * 10.0).round() / 10.0 } else { v.round() };
        self.tempo_text = fmt_bpm(bpm);
        if let Some(key) = self.tempo_key.clone()
            && (bpm - self.studio.bpm()).abs() > 1e-6
        {
            let r = self.studio.set_tempo(&key, bpm);
            self.report(r);
        }
    }

    fn set_key(&mut self, root: Option<u8>, mode: Option<String>) {
        let (r0, m0) = self.studio.key();
        let (root, mode) = (root.unwrap_or(r0), mode.unwrap_or(m0));
        let before = self.hand_sounding();
        self.rendered_action("key", |s, k| s.set_key(k, root, &mode));
        // A modulation to what is the project's key now is none.
        if self.projects.meta.chords.key.as_ref() == Some(&self.studio.key()) {
            let field = crate::model::chords::Field { key: None, ..self.projects.meta.chords.clone() };
            self.projects.set_chords(field);
        }
        // A chord take records the modulation, as does the events lane.
        self.sections_key();
        self.events_key(before);
    }

    pub(super) fn set_instrument(&mut self, part: Part, plugin: &str) {
        self.view.popup = None;
        let t = self.track(part);
        if self.studio.instrument(t).as_deref() == Some(plugin) {
            return;
        }
        self.player.close_editor(t, INSTRUMENT_SLOT);
        let from = self.studio.drum_map_of(t);
        let key = self.studio.gesture("instrument");
        let r = match part {
            Part::Synth => self.studio.set_synth_instrument(&key, plugin),
            // The matrix's per-drum targets follow their rows, in the same step.
            Part::Drums => self.studio.set_drum_instrument(&key, plugin).and_then(|()| {
                let moves = crate::model::drums::remap(from, self.studio.drum_map_of(t));
                let mut m = self.projects.meta.matrix.clone();
                if m.follow_drum_rows(t.0, &moves) {
                    self.put_matrix(&key, m)?;
                }
                // The notes canvas shapes send here find their rows in the new map (see `sends`).
                self.regenerate(&key)
            }),
        };
        self.studio.end_gesture();
        let chosen = r.is_ok();
        self.report(r);
        if chosen && part == Part::Drums {
            self.apply_matrix();
        }
        // A plugin with a window of its own shows it at once; a built-in one has none.
        if chosen {
            self.player.update_session(self.studio.engine.session_arc());
            if self.player.has_editor(t, INSTRUMENT_SLOT) {
                let r = self.player.open_editor(t, INSTRUMENT_SLOT).map_err(|e| format!("editor: {e}"));
                self.report(r);
            }
        }
    }

    fn open_editor(&mut self, part: Part) -> Result<(), String> {
        let t = self.track(part);
        // The player makes the plugin's instance when it gets the session.
        self.player.update_session(self.studio.engine.session_arc());
        if !self.player.has_editor(t, INSTRUMENT_SLOT) {
            return Err("this instrument has no window of its own".into());
        }
        self.player.open_editor(t, INSTRUMENT_SLOT).map_err(|e| format!("editor: {e}"))
    }

    /// A knob: drags and wheel steps through the parameter's normalised travel.
    /// Where an automated knob writes: the playhead while playing, else the playhead snapped to
    /// the grid.
    pub(super) fn write_at(&self) -> i64 {
        let pos = self.player.position();
        if self.player.is_playing() {
            return pos;
        }
        let t = self.steps().snap(self.studio.ticks_at(pos)).clamp(0, self.studio.total_ticks());
        self.studio.samples_at(t)
    }

    /// A knob: drags and wheel steps through the parameter's normalised travel. On a parameter
    /// with automation the lane wins over the stored value (as the engine plays it), so the knob
    /// writes lane points at the playhead instead (replacing what it passes while playing), and
    /// shows that parameter in the lane. One turn is one undo step either way.
    /// The edited instrument's descriptors, when it is a built-in one (the subtractive synth,
    /// tg-piano): what its faders and pads set.
    pub(super) fn synth_info(&self) -> Option<&'static soundcraft_dsp::PluginInfo> {
        self.studio.instrument(self.studio.synth).as_deref().and_then(soundcraft_dsp::plugin_info).filter(|i| i.is_instrument)
    }

    /// Where the built-in synth's pad `which` is (travel 0..1 each): what sounds at the playhead
    /// where a lane drives a parameter, and what the matrix moves it to while playing.
    pub(super) fn synth_pad_at(&self, which: crate::ui::synth_pads::Which) -> (f32, f32) {
        let track = self.studio.synth.0;
        let press = super::bind::pad_press(which.ids().iter().map(|id| vec![super::bind::param_target(track, id)]).collect());
        self.synth_pad_in(self.studio.synth, &self.automated, which, &press)
    }

    /// [`Self::synth_pad_at`] for the instrument on `track` (its parameters `automated`), its
    /// pad pressed by `press` (the matrix's rows read it).
    pub(super) fn synth_pad_in(&self, track: TrackId, automated: &[String], which: crate::ui::synth_pads::Which, press: &Message) -> (f32, f32) {
        let info = self.studio.instrument(track).as_deref().and_then(soundcraft_dsp::plugin_info).filter(|i| i.is_instrument);
        let Some(info) = info else { return (0.5, 0.5) };
        let head = self.player.position();
        let at = |axis: usize, id: &str| {
            let Some(p) = info.param(id) else { return 0.5 };
            let automated = automated.iter().any(|a| a == id);
            let v = if automated { self.studio.sounding(track, id, head) } else { self.studio.param_of(track, id) }.unwrap_or(p.default);
            p.to_normalized(self.moved_or(press, axis, v))
        };
        let [x, y] = which.ids();
        (at(0, x), at(1, y))
    }

    /// Where tg-noise's stick pad `which` is on `ch` (travel 0 … 1 each): the gamepad's sticks
    /// when it holds the pad, else the parameters as they sound (moved by the matrix or the hand).
    pub(super) fn noise_pad(&self, ch: crate::model::mix::Channel, which: crate::ui::synth_pads::Which) -> (f32, f32) {
        if let Some(at) = self.device_at(ch, super::pad_map::INST_SLOT, which.ids()) {
            return at;
        }
        let Some(track) = self.studio.channel_track(ch) else { return (0.5, 0.5) };
        let press = super::bind::pad_press(self.inst_axes(ch, &which.ids()));
        self.synth_pad_in(track, &[], which, &press)
    }

    /// The built-in synth's pad `which` moved: both its parameters at once, one undo step a
    /// gesture; a parameter a lane drives gets points written, as its fader writes them.
    pub(super) fn synth_pad(&mut self, which: crate::ui::synth_pads::Which, input: crate::ui::xy::XyInput) {
        use crate::ui::xy::{self, XyInput};
        let Some(info) = self.synth_info() else { return };
        let ids = which.ids();
        // A gamepad holding tg-noise drives its pads: the mouse moves the sticks' values.
        if matches!(which, crate::ui::synth_pads::Which::NoiseColour | crate::ui::synth_pads::Which::NoiseGrain)
            && let Some(ch) = self.channel_of_track(self.studio.synth)
            && self.device_pad(ch, super::pad_map::INST_SLOT, ids, (0.5, 0.5), input)
        {
            self.crank_tick();
            return;
        }
        let set = |app: &mut Tangents, key: &str, (x, y): (f32, f32)| {
            let playing = app.player.is_playing();
            let at = app.write_at();
            let mut r = Ok(());
            for (id, n) in [(ids[0], x), (ids[1], y)] {
                let Some(p) = info.param(id) else { continue };
                if r.is_err() {
                    break;
                }
                let v = p.from_normalized(n);
                r = if app.automated.iter().any(|a| a == id) && !app.movement.taking() {
                    let from = if playing { app.pad_written } else { None };
                    app.studio.write_point(key, id, at, v, from).map(drop)
                } else {
                    app.studio.set_param(key, id, v)
                };
            }
            app.pad_written = Some(at);
            app.report(r);
        };
        match input {
            // Taken before it gets here (see `movement`).
            XyInput::Context(_) => {}
            XyInput::Begin(at) => {
                self.end_pad();
                let key = self.studio.gesture("pad");
                let from = self.synth_pad_at(which);
                self.pad_drag = Some((key.clone(), (usize::MAX, ids), at.unwrap_or(from)));
                if let Some(at) = at {
                    set(self, &key, at);
                }
            }
            XyInput::Drag { dx, dy, fine } => {
                let Some((key, _, at)) = &mut self.pad_drag else { return };
                *at = xy::dragged(*at, dx, dy, fine);
                let (key, at) = (key.clone(), *at);
                set(self, &key, at);
            }
            XyInput::End => self.end_pad(),
            XyInput::Reset => {
                self.end_pad();
                let key = self.studio.gesture("pad");
                let d = |id: &str| info.param(id).map_or(0.5, |p| p.to_normalized(p.default));
                set(self, &key, (d(ids[0]), d(ids[1])));
                self.studio.end_gesture();
                self.pad_written = None;
            }
        }
        self.refresh_lane();
    }

    pub(super) fn knob(&mut self, KnobEvent { id, input }: KnobEvent) {
        if input == KnobInput::Lane {
            self.show_in_lane(id);
            return;
        }
        let Some(info) = self.synth_info().and_then(|p| p.param(id)) else { return };
        // A gamepad holding tg-noise drives its triggers and lift: the mouse moves their values.
        if let Some(ch) = self.channel_of_track(self.studio.synth)
            && self.device_knob(ch, super::pad_map::INST_SLOT, id, input)
        {
            return;
        }
        // During a take the knob sets its parameter (the take records it), lane or not.
        let writes = self.automated.iter().any(|a| a == id) && !self.movement.taking();
        if writes {
            if self.view.lane_param != id {
                self.show_in_lane(id);
            }
            self.view.lane_open = true;
            let current = self.studio.sounding(self.studio.synth, id, self.player.position()).unwrap_or(info.default);
            let write = |app: &mut Tangents, key: &str, v: f32, from: Option<i64>| -> Option<i64> {
                let at = app.write_at();
                let r = app.studio.write_point(key, id, at, v, from).map(drop);
                let ok = r.is_ok();
                app.report(r);
                ok.then_some(at)
            };
            match input {
                // Taken before it gets here (see `movement`).
                KnobInput::Context(_) => {}
                KnobInput::Begin => {
                    let key = self.studio.gesture("knob-write");
                    self.knob = Some(KnobTurn { n: info.to_normalized(current), key, last: None });
                }
                KnobInput::Drag { dy, fine } => {
                    let Some(t) = &mut self.knob else { return };
                    t.n = fader::dragged(t.n, dy, fine);
                    let (n, key, last) = (t.n, t.key.clone(), t.last);
                    let from = if self.player.is_playing() { last } else { None };
                    let at = write(self, &key, info.from_normalized(n), from);
                    if let Some(t) = &mut self.knob {
                        t.last = at.or(t.last);
                    }
                }
                KnobInput::End => {
                    if self.knob.take().is_some() {
                        self.studio.end_gesture();
                    }
                }
                KnobInput::Reset | KnobInput::Step { .. } => {
                    self.knob = None;
                    self.studio.end_gesture();
                    let v = match input {
                        KnobInput::Step { dir, fine } => {
                            info.from_normalized(info.to_normalized(current) + f32::from(dir) * if fine { 0.002 } else { 0.02 })
                        }
                        _ => info.default,
                    };
                    let key = self.studio.gesture("knob-write");
                    let _ = write(self, &key, v, None);
                    self.studio.end_gesture();
                }
                KnobInput::Lane => {}
            }
            return;
        }
        let current = self.studio.param(id).unwrap_or(info.default);
        let set = |app: &mut Tangents, key: &str, n: f32| {
            let v = app.within_range_heads(id, info.from_normalized(n));
            let r = app.studio.set_param(key, id, v);
            app.report(r);
        };
        match input {
            // Taken before it gets here (see `movement`).
            KnobInput::Context(_) => {}
            KnobInput::Begin => {
                let key = self.studio.gesture("knob");
                self.knob = Some(KnobTurn { n: info.to_normalized(current), key, last: None });
            }
            KnobInput::Drag { dy, fine } => {
                let Some(t) = &mut self.knob else { return };
                t.n = fader::dragged(t.n, dy, fine);
                let (n, key) = (t.n, t.key.clone());
                set(self, &key, n);
            }
            KnobInput::End => {
                if self.knob.take().is_some() {
                    self.studio.end_gesture();
                }
            }
            KnobInput::Reset => {
                self.knob = None;
                self.studio.end_gesture();
                let r = self.studio.action("knob", |s, k| s.set_param(k, id, info.default));
                self.report(r);
            }
            KnobInput::Step { dir, fine } => {
                let step = if fine { 0.002 } else { 0.02 };
                let n = (info.to_normalized(current) + f32::from(dir) * step).clamp(0.0, 1.0);
                let r = self.studio.action("knob", |s, k| s.set_param(k, id, info.from_normalized(n)));
                self.report(r);
            }
            KnobInput::Lane => {}
        }
    }

    // ---- projects ---------------------------------------------------------------------------

    pub(super) fn leave_current(&mut self) -> bool {
        self.finish_typing();
        self.note_left_off();
        let r = self.projects.save(&mut self.studio);
        let ok = r.is_ok();
        self.report(r);
        ok
    }

    /// Makes `studio` the open project (the player, window and tools stay).
    pub(super) fn install(&mut self, mut studio: Studio, projects: Projects) {
        // A session being recorded on the project left is ended and kept; its page closes.
        self.end_session(None, false);
        self.close_session_page();
        // (What was copied of a curve may be pasted in the next project.)
        let clip = self.autos.clip.take();
        self.autos = super::auto_strip::Autos::default();
        self.autos.clip = clip;
        studio.share_note_mutes(self.studio.note_mutes());
        studio.share_swing(self.studio.swing_arc());
        studio.share_live_targets(self.studio.live_targets());
        studio.share_grains(self.studio.grains_arc());
        studio.share_stops(self.studio.stops_arc());
        // A scale preview's note ends (the panel closes with the view below), and a completion
        // sound's.
        self.preview_stop();
        self.chime_stop();
        // (A project the piano room handed over already plays: its player is left as it is.)
        let handed = self.room.handing.is_some();
        if !handed {
            self.player.stop();
            // The project left leaves no effect tails ringing into the next one.
            self.player.silence();
            self.player.close_editors();
        }
        // Nor anything its instances held: the next project's tracks may have the same ids and
        // plugins (a new project's drum track always does), and an instance kept would go on
        // with what it was last sent that the next one does not store (the kit before).
        if !handed {
            self.player.anew();
        }
        // Another document: its chains are not this one's in another order.
        super::scoped::Scoped::set_main(&mut self.fx_seen, None);
        self.pending_states.clear();
        super::scoped::Scoped::set_main(&mut self.studio, studio);
        super::scoped::Scoped::set_main(&mut self.projects, projects);
        // Tied to the new project's history at the end (`attach_history`).
        self.hist = super::history::HistLink::default();
        self.studio.rolls = super::roll_tracks::rolls_in(&self.projects.meta.tracks);
        // A take is called off (its lane belonged to the project left); its helper closes.
        self.sing_stop();
        self.cancel_roll_take();
        self.cancel_take();
        self.rec.lane = None;
        self.rec.open = None;
        self.roll_rec = super::roll_record::RollRec::default();
        // The computer keyboard stays on; its notes end. The play strip's rounds go.
        self.release_computer_keys();
        self.strip_forget();
        self.phone_canvas_forget();
        let keys = std::mem::take(&mut self.rolls_ui.keys);
        self.rolls_ui = super::roll_tracks::RollsUi::default();
        self.rolls_ui.keys = keys;
        self.studio.set_active(self.projects.meta.active);
        // The new project's chord field (its tracks are others); no part plays, no take.
        self.sections = super::sections::SectionState::default();
        self.super_ui.solo = None;
        self.chords.panel.forget();
        self.apply_chords(false);
        // The bounce's variance is made afresh for it (a version of the project has the same).
        self.variance.forget_bounce();
        self.pattern.editors.clear();
        self.canvas = super::canvas::CanvasState::new(&self.projects.meta, self.studio.canvas_mark(), self.projects.grid());
        // The new project's matrix (built afresh).
        self.matrix = super::matrix::MatrixState::default();
        self.apply_matrix();
        self.adopt_xf_automation();
        self.canvas.rendered = self.studio.rendered();
        self.kits.menu = None;
        self.kits.editor = None;
        self.use_kits(false);
        self.use_spaces();
        self.load_chop(true);
        self.view = crate::state::View {
            grid: self.projects.grid(),
            editor: Editor::opened(&self.projects.meta.editor),
            canvas_tool: self.view.canvas_tool,
            snap: self.view.snap,
            tool: self.view.tool,
            folded_drums: self.view.folded_drums.clone(),
            folded_audio: self.view.folded_audio.clone(),
            synth_open: self.view.synth_open,
            lane_open: self.view.lane_open,
            roll_size: self.view.roll_size,
            avail_w: self.view.avail_w,
            room: self.view.room,
            pane_w: self.view.pane_w,
            window_w: self.view.window_w,
            window_h: self.view.window_h,
            tab_inst: self.view.tab_inst,
            tab: crate::model::mix::Channel::parse(&self.projects.meta.tab, self.studio.active),
            ..crate::state::View::default()
        }
        .with_zoom(self.projects.meta.zoom)
        .with_home(self.projects.fresh);
        (self.drag, self.paint, self.knob, self.tempo_key, self.delete_armed) = (None, None, None, None, None);
        self.lane_drag = None;
        self.refresh_lane();
        self.notes = self.studio.notes();
        self.ghosts = self.studio.ghosts();
        self.hits = self.studio.drum_hits();
        self.read_drum_tracks();
        self.read_audio_tracks();
        // Each piano roll lane its own layers before the first frame (`sync` does not run for
        // an opening: the revision is taken as seen below).
        self.sync_rolls();
        // Its code patterns' notes to show, and their passes (`sync` does not run either).
        self.read_patterns();
        self.apply_free_run();
        self.apply_midi();
        if self.view.roll_size.width > 0.0 {
            // Laid out already: fit and centre the opened arrangement now, as the first layout does.
            let _ = self.update(Message::Roll(crate::ui::piano_roll::RollInput::Resized(self.view.roll_size)));
        }
        self.tempo_text = fmt_bpm(self.studio.bpm());
        self.name_text = self.projects.meta.name.clone();
        self.attach_history();
        self.refresh_sessions();
        self.last_rev = self.studio.engine.revision;
        self.player.update_session(self.studio.engine.session_arc());
        self.stretch_tick();
        if let Some(into) = self.room.handing {
            self.resume_handed(into);
        } else {
            self.resume();
        }
        // The 3D view it was left with; the one of the project left goes.
        self.float_again();
        // Centre the roll on the new notes, the canvas on its shapes.
        let size = self.view.roll_size;
        self.roll_input(crate::ui::piano_roll::RollInput::Resized(size));
        self.view.canvas_centre = true;
        self.centre_canvas();
        if self.view.new_home && self.view.editor == Editor::Canvas && size.height > 0.0 {
            // Laid out already, maybe at the size it keeps (then no resize comes): its home now.
            self.canvas_input(crate::ui::canvas::CanvasInput::Resized(size));
        }
        // A new project is written at once, so it is in the list.
        let r = self.projects.save(&mut self.studio);
        self.report(r);
    }

    pub(super) fn new_project(&mut self) {
        self.view.popup = None;
        if !self.leave_current() {
            return;
        }
        let studio = match Studio::new_project() {
            Ok(s) => s,
            Err(e) => return self.report(Err(e)),
        };
        self.install_new(studio, |_| {});
    }

    /// `studio` (a new project's) opened as "new project" opens one, its tangents file made as
    /// that makes it and then given `meta` (the open project was left before).
    pub(super) fn install_new(&mut self, studio: Studio, meta: impl FnOnce(&mut ProjectFile)) {
        let store = self.projects.store.take();
        let mut m = ProjectFile::new(project::new_id(), project::now());
        // Its shuffle (see `Studio::new_project`), kept in the tangents file.
        m.swing = f64::from(studio.swing());
        meta(&mut m);
        let rev = studio.engine.revision;
        let mut fresh = Projects::new(store, m, rev);
        fresh.fresh = true;
        self.install(studio, fresh);
    }

    pub(super) fn open_project(&mut self, id: &str) {
        self.view.popup = None;
        if id == self.projects.meta.id {
            return;
        }
        // One writer a project (see `lock`): one another tangents has open stays there.
        let held = self.projects.store.as_ref().filter(|_| self.locking).and_then(|s| crate::lock::holder(&s.dir(id)));
        if let Some(h) = held {
            self.report(Err(format!("that project is {}: close it there first", crate::lock::held_text(&h))));
            return;
        }
        if !self.leave_current() {
            return;
        }
        let Some(store) = self.projects.store.take() else { return };
        match Projects::load(&store, id) {
            Ok((studio, meta)) => {
                let rev = studio.engine.revision;
                self.install(studio, Projects::new(Some(store), meta, rev));
            }
            Err(e) => {
                self.projects.store = Some(store);
                self.report(Err(format!("could not open that project: {e}")));
            }
        }
    }

    /// A new version of project `id` (see `Store::new_version`). The open project is saved
    /// first, so the version is what is on the screen (its undo history is not copied: the
    /// version's starts at the state copied, "version of <parent>"). The files are copied off the
    /// UI thread (audio may be large); the version opens when it is made, named "<name> v2" (the
    /// family's next number), the name ready to type over.
    fn copy_project(&mut self, id: String) -> Task<Message> {
        self.delete_armed = None;
        if self.projects.copying {
            return Task::none();
        }
        let Some(store) = self.projects.store.clone() else { return Task::none() };
        if id == self.projects.meta.id && !self.leave_current() {
            return Task::none();
        }
        let all = store.list();
        let Ok(source) = store.read(&id) else {
            self.report(Err("that project cannot be read".into()));
            return Task::none();
        };
        let names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
        let family: Vec<String> = all.iter().filter(|p| p.family() == source.family()).map(|p| p.name.clone()).collect();
        let name = crate::model::project::Store::version_name(&source.name, &family, &names);
        if id == self.projects.meta.id {
            // Its current step on disk: the version records it.
            self.history_sync();
            if let Some(h) = &self.projects.history {
                h.flush();
            }
        }
        let new = project::new_id();
        self.projects.copying = true;
        Task::perform(async move { store.new_version(&id, &new, &name).map(|m| m.id) }, Message::ProjectCopied)
    }

    fn project_copied(&mut self, r: Result<String, String>) -> Task<Message> {
        self.projects.copying = false;
        match r {
            Ok(id) => {
                self.open_project(&id);
                if self.projects.meta.id != id {
                    return Task::none();
                }
                self.name_text = self.projects.meta.name.clone();
                self.gallery.welcome = None;
                self.view.popup = Some(crate::state::Popup::Projects);
                self.gallery_refresh();
                super::keys::select_all_in(super::keys::MAIN_ROOT, super::view::NAME_ID)
            }
            Err(e) => {
                self.report(Err(format!("could not make the version: {e}")));
                Task::none()
            }
        }
    }

    fn delete_project(&mut self, id: String) {
        if self.delete_armed.as_deref() != Some(id.as_str()) {
            self.delete_armed = Some(id);
            return;
        }
        self.delete_armed = None;
        if id == self.projects.meta.id {
            return;
        }
        let r = self.projects.store.as_ref().map_or(Ok(()), |s| s.delete(&id));
        self.report(r);
        self.gallery_refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::appeared;
    use crate::model::notes::NoteKey;

    #[test]
    fn appeared_is_a_multiset_difference() {
        let a = NoteKey { pitch: 60, start: 0, length: 1 };
        let b = NoteKey { pitch: 62, start: 0, length: 1 };
        assert_eq!(appeared(&[a], &[a, a, b]), vec![a, b]);
        assert!(appeared(&[a, b], &[b]).is_empty());
    }
}

#[cfg(test)]
mod tempo_tests {
    use crate::app::Message;
    use crate::app::roll::tests_support::app;

    #[test]
    fn a_drag_on_the_tempo_changes_it_in_one_undo_step() {
        let mut a = app();
        assert_eq!(a.studio.bpm(), 120.0);
        // Up 20 points in small moves: 5 bpm faster.
        for _ in 0..10 {
            let _ = a.update(Message::TempoDrag(-2.0, false));
        }
        assert_eq!(a.studio.bpm(), 125.0);
        assert_eq!(a.tempo_text, "125");
        // Shift: finely, a tenth per two points.
        let _ = a.update(Message::TempoDrag(4.0, true));
        assert!((a.studio.bpm() - 124.8).abs() < 1e-9, "{}", a.studio.bpm());
        let _ = a.update(Message::TempoDragEnd);
        assert!(a.tempo_drag.is_none() && a.tempo_key.is_none());
        let _ = a.update(Message::Undo);
        assert_eq!(a.studio.bpm(), 120.0, "the whole drag is one step");
        assert!(!a.studio.engine.can_undo());
        // Held in range.
        let _ = a.update(Message::TempoDrag(10_000.0, false));
        let _ = a.update(Message::TempoDragEnd);
        assert_eq!(a.studio.bpm(), super::BPM_MIN);
    }

    #[test]
    fn the_shuffle_is_kept_with_the_project_and_not_an_undo_step() {
        let mut a = app();
        let _ = a.update(Message::SetSwing(0.5));
        assert_eq!(a.studio.swing(), 0.5);
        assert_eq!(a.projects.meta.swing, 0.5);
        assert!(!a.studio.engine.can_undo());
        let _ = a.update(Message::SetSwing(3.0));
        assert_eq!(a.studio.swing(), 1.0, "clamped");
    }
}
