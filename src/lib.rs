// `as_chunks` (what this lint suggests) needs Rust 1.88; `chunks_exact`
// builds on older compilers too, and a project an examiner builds must not
// depend on having the newest one.
#![allow(clippy::chunks_exact_to_as_chunks)]

pub mod assets;
pub mod bot;
pub mod client;
pub mod game;
pub mod hosts;
pub mod launcher;
pub mod maze;
pub mod mesh3d;
pub mod obj;
pub mod protocol;
pub mod rig;
pub mod server;
