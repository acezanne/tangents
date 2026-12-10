//! The window's pieces. Canvases (piano roll, drum grid, knobs, icons) draw and report pointer
//! input; the rest are stock iced widgets in tangents' styles (`theme`).

pub mod audio_header;
pub mod audio_lane;
pub mod backdrop;
pub mod brick;
pub mod canvas;
pub mod code;
pub mod context_area;
pub mod controls;
pub mod drag_value;
pub mod drum_header;
pub mod drums;
pub mod fader;
pub mod icons;
pub mod knob;
pub mod lane;
pub mod lane_header;
pub mod matrix;
pub mod menu;
pub mod midi_overview;
pub mod palette;
pub mod pan;
pub mod perf;
pub mod piano_roll;
pub mod popover;
pub mod qr;
pub mod scrollbar;
pub mod spectrum;
pub mod synth_pane;
pub mod take_overview;
pub mod theme;
pub mod timeline;
pub mod toolbar;
pub mod tune;
pub mod variance;
pub mod xy;
