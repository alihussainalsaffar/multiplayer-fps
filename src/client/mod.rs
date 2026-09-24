//! The game client: everything between the network and the screen.
//!
//! The core (`net`, `interp`, `local`, `input`, `frame`) keeps `ClientState`
//! up to date and emits `FxEvent`s; the presentation (`render`, `effects`,
//! `hud`, `audio`) draws and plays them. `state` is the seam between the two.

pub mod announcer;
pub mod audio;
pub mod autopilot;
pub mod display;
pub mod effects;
pub mod frame;
pub mod hud;
pub mod input;
pub mod interp;
pub mod lan;
pub mod music;
pub mod local;
pub mod menu;
pub mod net;
pub mod practice;
pub mod render;
pub mod session;
pub mod settings;
pub mod state;
pub mod stats;
