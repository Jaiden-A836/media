//! Keyboard mapping and the help screen.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Player,
    Queue,
    Browser,
    Trim,
    Settings,
    Help,
    Confirm,
    Typing,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Quit,
    Play,
    Stop,
    Seek(i64),
    Volume(f32),
    Mute,
    Next,
    Prev,
    Repeat,
    Shuffle,
    Speed(i32),
    Open,
    Trim,
    Help,
    Settings,
    ToggleQueue,
    ToggleInfo,
    Close,
    Delete,
    Clear,
    Move(isize),
    Reorder(isize),
    Activate,
    Yes,
    No,
    Left,
    Right,
    Up,
    Down,
    Insert(char),
    Backspace,
    Tab,
    ToggleAll,
}

pub fn map_key(context: Context, key: KeyEvent) -> Option<Action> {
    if key.kind == KeyEventKind::Release {
        return None;
    }
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return Some(Action::Quit);
    }
    if context == Context::Typing {
        return match key.code {
            KeyCode::Esc => Some(Action::Close),
            KeyCode::Enter => Some(Action::Activate),
            KeyCode::Backspace => Some(Action::Backspace),
            KeyCode::Char(ch) => Some(Action::Insert(ch)),
            _ => None,
        };
    }
    if context == Context::Confirm {
        return match key.code {
            KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('q') => Some(Action::No),
            KeyCode::Enter | KeyCode::Char('y') => Some(Action::Yes),
            KeyCode::Left | KeyCode::Char('h') => Some(Action::Left),
            KeyCode::Right | KeyCode::Char('l') => Some(Action::Right),
            _ => None,
        };
    }
    if context == Context::Help {
        return match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') | KeyCode::Enter => {
                Some(Action::Close)
            }
            _ => None,
        };
    }
    match context {
        Context::Player | Context::Queue => player_key(context, key),
        Context::Browser => browser_key(key),
        Context::Trim => trim_key(key),
        Context::Settings => settings_key(key),
        Context::Help | Context::Confirm | Context::Typing => None,
    }
}

fn player_key(context: Context, key: KeyEvent) -> Option<Action> {
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('q') => Some(Action::Quit),
        KeyCode::Char('?') => Some(Action::Help),
        KeyCode::Char(' ') | KeyCode::Char('k') => Some(Action::Play),
        KeyCode::Char('s') => Some(Action::Stop),
        KeyCode::Left => Some(Action::Seek(if shift { -1_000 } else { -5_000 })),
        KeyCode::Right => Some(Action::Seek(if shift { 1_000 } else { 5_000 })),
        KeyCode::Char(',') => Some(Action::Seek(-1_000)),
        KeyCode::Char('.') => Some(Action::Seek(1_000)),
        KeyCode::Up if context == Context::Queue && !control => Some(Action::Move(-1)),
        KeyCode::Down if context == Context::Queue && !control => Some(Action::Move(1)),
        KeyCode::Up if control => Some(Action::Reorder(-1)),
        KeyCode::Down if control => Some(Action::Reorder(1)),
        KeyCode::Up => Some(Action::Volume(0.05)),
        KeyCode::Down => Some(Action::Volume(-0.05)),
        KeyCode::Char('m') => Some(Action::Mute),
        KeyCode::Char('n') => Some(Action::Next),
        KeyCode::Char('p') => Some(Action::Prev),
        KeyCode::Char('-') => Some(Action::Speed(-1)),
        KeyCode::Char('=') | KeyCode::Char('+') => Some(Action::Speed(1)),
        KeyCode::Char('r') => Some(Action::Repeat),
        KeyCode::Char('z') => Some(Action::Shuffle),
        KeyCode::Char('o') => Some(Action::Open),
        KeyCode::Char('t') => Some(Action::Trim),
        KeyCode::Char('i') => Some(Action::ToggleInfo),
        KeyCode::Char('l') => Some(Action::ToggleQueue),
        KeyCode::Char('g') => Some(Action::Settings),
        KeyCode::Tab => Some(Action::Tab),
        KeyCode::Enter => Some(Action::Activate),
        KeyCode::Delete | KeyCode::Char('d') if context == Context::Queue => Some(Action::Delete),
        KeyCode::Char('c') if context == Context::Queue => Some(Action::Clear),
        KeyCode::Esc => Some(Action::Close),
        _ => None,
    }
}

fn browser_key(key: KeyEvent) -> Option<Action> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => Some(Action::Close),
        KeyCode::Up | KeyCode::Char('k') => Some(Action::Move(-1)),
        KeyCode::Down | KeyCode::Char('j') => Some(Action::Move(1)),
        KeyCode::Enter | KeyCode::Char(' ') => Some(Action::Activate),
        KeyCode::Backspace => Some(Action::Backspace),
        KeyCode::Char('a') => Some(Action::ToggleAll),
        KeyCode::Char('/') => Some(Action::Insert('/')),
        _ => None,
    }
}

fn trim_key(key: KeyEvent) -> Option<Action> {
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match key.code {
        KeyCode::Esc => Some(Action::Close),
        KeyCode::Tab => Some(Action::Tab),
        KeyCode::Left => Some(Action::Seek(if shift { -5_000 } else { -1_000 })),
        KeyCode::Right => Some(Action::Seek(if shift { 5_000 } else { 1_000 })),
        KeyCode::Up => Some(Action::Up),
        KeyCode::Down => Some(Action::Down),
        KeyCode::Char(' ') => Some(Action::Play),
        KeyCode::Enter => Some(Action::Activate),
        KeyCode::Char('g') | KeyCode::Char('e') => Some(Action::Insert('\u{1}')),
        KeyCode::Char(ch) if ch.is_ascii_digit() || ch == ':' || ch == '.' => {
            Some(Action::Insert(ch))
        }
        _ => None,
    }
}

fn settings_key(key: KeyEvent) -> Option<Action> {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => Some(Action::Close),
        KeyCode::Up | KeyCode::Char('k') => Some(Action::Move(-1)),
        KeyCode::Down | KeyCode::Char('j') => Some(Action::Move(1)),
        KeyCode::Left | KeyCode::Char('h') => Some(Action::Left),
        KeyCode::Right | KeyCode::Char('l') => Some(Action::Right),
        KeyCode::Enter => Some(Action::Activate),
        _ => None,
    }
}

pub fn help_lines() -> &'static [&'static str] {
    &[
        "space      play / pause",
        "s          stop",
        "left/right seek 5 seconds",
        "shift+arrows or , .   seek 1 second",
        "up/down    volume",
        "m          mute",
        "n / p      next / previous",
        "- / =      playback speed",
        "r          cycle repeat",
        "z          shuffle",
        "o          open a file",
        "t          trim",
        "i          file information",
        "l          queue panel",
        "tab        focus the queue",
        "enter      play the selected item",
        "d          remove the selected item",
        "c          clear the queue",
        "ctrl+up/down  reorder the queue",
        "g          settings",
        "?          this help",
        "q          quit",
        "",
        "Mouse: click the progress bar to seek, click controls,",
        "scroll to change volume, and click a queued file.",
        "Paste or drop a file path to open it.",
    ]
}
