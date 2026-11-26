//! Terminal setup and graphics-protocol selection.

use std::env;
use std::io::{self, Stdout, Write};

use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use ratatui_image::picker::{Capability, Picker, ProtocolType};
use ratatui_image::protocol::kitty::StatefulKitty;
use ratatui_image::protocol::{StatefulProtocol, StatefulProtocolType};

use crate::error::{Error, Result};
use crate::settings::{colors_enabled, Settings, VideoBackend};

/// Standard output with Kitty graphics replies silenced, so they do not read as key presses.
pub type Output = forge_ui::QuietKitty<Stdout>;

pub struct TerminalSession {
    pub terminal: Terminal<CrosstermBackend<Output>>,
    pub picker: Picker,
    pub renderer: String,
    pub color: bool,
}

pub fn enter(settings: &Settings) -> Result<TerminalSession> {
    if !io::IsTerminal::is_terminal(&io::stdout()) {
        return Err(Error::message("media needs an interactive terminal"));
    }
    enable_raw_mode().map_err(Error::Terminal)?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture).map_err(Error::Terminal)?;
    let _ = stdout.flush();
    let color = colors_enabled(settings);
    let (picker, renderer) = select_picker(settings.video_backend);
    let backend = CrosstermBackend::new(forge_ui::QuietKitty::new(stdout));
    let terminal = match Terminal::new(backend) {
        Ok(terminal) => terminal,
        Err(err) => {
            leave();
            return Err(Error::Terminal(err));
        }
    };
    Ok(TerminalSession {
        terminal,
        picker,
        renderer,
        color,
    })
}

pub fn leave() {
    let mut stdout = io::stdout();
    let _ = disable_raw_mode();
    let _ = execute!(stdout, LeaveAlternateScreen, DisableMouseCapture);
    let _ = stdout.flush();
}

pub struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        leave();
    }
}

fn select_picker(preference: VideoBackend) -> (Picker, String) {
    // The query reports the real cell size in pixels, which frames need to be sized and
    // placed correctly, and it names the protocols this terminal answers for. It runs once,
    // after raw mode starts and before the event loop reads keys.
    let mut picker = match preference {
        VideoBackend::None | VideoBackend::Halfblocks => Picker::halfblocks(),
        _ => Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks()),
    };
    match preference {
        VideoBackend::Auto => {
            if matches!(picker.protocol_type(), ProtocolType::Halfblocks) {
                if let Some(protocol) = env_protocol() {
                    picker.set_protocol_type(protocol);
                }
            }
        }
        VideoBackend::Halfblocks | VideoBackend::None => {}
        VideoBackend::Kitty => picker.set_protocol_type(ProtocolType::Kitty),
        VideoBackend::Sixel => picker.set_protocol_type(ProtocolType::Sixel),
        VideoBackend::Iterm2 => picker.set_protocol_type(ProtocolType::Iterm2),
    }
    let name = if preference == VideoBackend::None {
        "text"
    } else {
        protocol_name(picker.protocol_type())
    };
    (picker, name.to_string())
}

/// Guess a graphics protocol from the environment.
///
/// Only used when the terminal did not answer the capability query.
fn env_protocol() -> Option<ProtocolType> {
    let term = env::var("TERM").unwrap_or_default();
    let program = env::var("TERM_PROGRAM").unwrap_or_default();
    let inside_tmux = term.starts_with("tmux") || program == "tmux";
    if !inside_tmux
        && (term.contains("kitty")
            || term.contains("ghostty")
            || program.eq_ignore_ascii_case("ghostty")
            || env::var("KITTY_WINDOW_ID").is_ok_and(|value| !value.is_empty()))
    {
        return Some(ProtocolType::Kitty);
    }
    if program.contains("iTerm")
        || program.contains("WezTerm")
        || program.contains("mintty")
        || program.contains("vscode")
        || program.contains("Tabby")
        || program.contains("Hyper")
        || env::var("ITERM_SESSION_ID").is_ok_and(|value| !value.is_empty())
    {
        return Some(ProtocolType::Iterm2);
    }
    None
}

/// Image id every video frame is sent under on Kitty terminals. Reusing one id makes the
/// terminal replace the previous frame instead of keeping every frame in its image store.
const FRAME_IMAGE_ID: u32 = 0x4D45_4449;

/// A protocol for one video frame.
pub fn frame_protocol(picker: &Picker, image: image::DynamicImage) -> StatefulProtocol {
    if picker.protocol_type() == ProtocolType::Kitty {
        let compress = picker
            .capabilities()
            .contains(&Capability::KittyCompression);
        let kitty = StatefulKitty::new(FRAME_IMAGE_ID, picker.tmux_detected(), compress);
        return StatefulProtocol::new(
            image,
            picker.font_size(),
            None,
            StatefulProtocolType::Kitty(kitty),
        );
    }
    picker.new_resize_protocol(image)
}

/// Pixel box the decoder should aim for when the stage is `columns` by `rows` cells.
///
/// Half-blocks show two samples per cell high, so a bigger picture only costs time. Pixel
/// protocols use the real cell size but stay under a budget, since every frame crosses the
/// terminal connection.
pub fn stage_pixels(picker: &Picker, columns: u16, rows: u16) -> (u32, u32) {
    let (columns, rows) = (columns.max(1) as u32, rows.max(1) as u32);
    let (width, height, budget) = match picker.protocol_type() {
        ProtocolType::Halfblocks => (columns, rows * 2, u32::MAX),
        ProtocolType::Sixel => {
            let cell = picker.font_size();
            (
                columns * cell.width as u32,
                rows * cell.height as u32,
                250_000,
            )
        }
        ProtocolType::Kitty | ProtocolType::Iterm2 => {
            let cell = picker.font_size();
            (
                columns * cell.width as u32,
                rows * cell.height as u32,
                520_000,
            )
        }
    };
    let area = width as u64 * height as u64;
    if area <= budget as u64 {
        return (width, height);
    }
    let scale = (budget as f64 / area as f64).sqrt();
    (
        (width as f64 * scale) as u32,
        (height as f64 * scale) as u32,
    )
}

fn protocol_name(protocol: ProtocolType) -> &'static str {
    match protocol {
        ProtocolType::Halfblocks => "halfblocks",
        ProtocolType::Kitty => "kitty",
        ProtocolType::Sixel => "sixel",
        ProtocolType::Iterm2 => "iterm2",
    }
}

pub fn contains(rect: ratatui::layout::Rect, column: u16, row: u16) -> bool {
    column >= rect.x
        && row >= rect.y
        && column < rect.x.saturating_add(rect.width)
        && row < rect.y.saturating_add(rect.height)
}

pub fn horizontal_ratio(rect: ratatui::layout::Rect, column: u16) -> f64 {
    if rect.width == 0 {
        return 0.0;
    }
    let offset = column.saturating_sub(rect.x);
    (offset as f64 / rect.width as f64).clamp(0.0, 0.999)
}
