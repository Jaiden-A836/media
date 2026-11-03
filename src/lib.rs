//! Terminal audio and video player.
//!
//! Playback, decoding, video rendering, trimming, and the interface are separate
//! modules so a backend can be replaced without rewriting the application.

mod app;
mod audio;
mod decode;
mod editing;
mod error;
mod input;
mod media_info;
mod player;
mod queue;
mod settings;
mod storage;
mod terminal;
mod timeutil;
mod tools;
mod ui;
mod video;

pub use error::{Error, Result};

use std::path::PathBuf;

pub fn run(files: Vec<PathBuf>) -> Result<()> {
    let settings = storage::load_settings();
    let session = storage::load_session();
    let opened = terminal::enter(&settings)?;
    let _restore = terminal::Restore;
    let terminal::TerminalSession {
        mut terminal,
        picker,
        renderer,
        color,
    } = opened;
    let mut app = app::App::new(settings, session, picker, renderer, color, files);
    let result = app.event_loop(&mut terminal);
    app.persist();
    result
}
