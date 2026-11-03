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
use ratatui_image::picker::{Picker, ProtocolType};

use crate::error::{Error, Result};
use crate::settings::{colors_enabled, Settings, VideoBackend};

pub struct TerminalSession {
    pub terminal: Terminal<CrosstermBackend<Stdout>>,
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
    let backend = CrosstermBackend::new(stdout);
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
    let mut picker = Picker::halfblocks();
    let protocol = match preference {
        VideoBackend::Auto => env_protocol(),
        VideoBackend::Halfblocks | VideoBackend::None => None,
        VideoBackend::Kitty => Some(ProtocolType::Kitty),
        VideoBackend::Sixel => Some(ProtocolType::Sixel),
        VideoBackend::Iterm2 => Some(ProtocolType::Iterm2),
    };
    if let Some(protocol) = protocol {
        picker.set_protocol_type(protocol);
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
/// A stdio capability query is not used. `ratatui-image` leaves a thread reading stdin after
/// its timeout, which steals later keypresses.
fn env_protocol() -> Option<ProtocolType> {
    let term = env::var("TERM").unwrap_or_default();
    let program = env::var("TERM_PROGRAM").unwrap_or_default();
    let inside_tmux = term.starts_with("tmux") || program == "tmux";
    if !inside_tmux
        && (term.contains("kitty")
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
