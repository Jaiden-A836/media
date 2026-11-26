//! Application state and the event loop.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, MouseButton, MouseEvent, MouseEventKind};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;

use crate::editing::{self, TrimJob, TrimUpdate};
use crate::error::{Error, Result};
use crate::input::{self, Action, Context};
use crate::media_info::{self, MediaInfo};
use crate::player::Player;
use crate::queue::{Advance, Queue};
use crate::settings::{self, SettingItem, Settings};
use crate::storage::{self, Session};
use crate::terminal::{contains, horizontal_ratio};
use crate::timeutil::parse_timestamp;
use crate::ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    None,
    Help,
    Settings,
    Browser,
    Trim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Player,
    Queue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimFocus {
    Start,
    End,
    Output,
}

#[derive(Default, Clone)]
pub struct Hits {
    pub progress: Rect,
    pub volume: Rect,
    pub buttons: Vec<(Rect, Action)>,
    pub stage: Rect,
    pub queue_area: Rect,
    pub queue: Vec<(Rect, usize)>,
    pub browser: Vec<(Rect, usize)>,
    pub timeline: Rect,
}

#[derive(Clone)]
pub struct DirEntry {
    pub path: PathBuf,
    pub name: String,
    pub dir: bool,
}

pub struct Browser {
    pub dir: PathBuf,
    pub entries: Vec<DirEntry>,
    pub cursor: usize,
    pub show_all: bool,
    pub typing: Option<String>,
    pub error: Option<String>,
}

pub struct SettingsUi {
    pub cursor: usize,
    pub typing: Option<String>,
}

pub struct TrimUi {
    pub start: Duration,
    pub end: Duration,
    pub focus: TrimFocus,
    pub typing: Option<String>,
    pub output: String,
    pub message: String,
    pub preview: bool,
    pub progress: f32,
    pub job_active: bool,
    job: Option<TrimJob>,
}

pub struct Confirm {
    pub message: String,
    pub yes: bool,
    action: ConfirmAction,
}

enum ConfirmAction {
    ClearQueue,
    Overwrite,
}

enum Drag {
    None,
    Seek,
    Volume,
}

pub struct App {
    pub settings: Settings,
    pub queue: Queue,
    pub player: Player,
    pub info: Option<MediaInfo>,
    pub overlay: Overlay,
    pub focus: Focus,
    pub hits: Hits,
    pub browser: Browser,
    pub settings_ui: SettingsUi,
    pub trim: TrimUi,
    pub confirm: Option<Confirm>,
    pub renderer: String,
    pub color: bool,
    pub image_picker: Picker,
    pub protocol: Option<StatefulProtocol>,
    pub frame_seq: u64,
    pub show_info: bool,
    session: Session,
    notice: Option<(String, Instant)>,
    drag: Drag,
    quit: bool,
    last_save: Instant,
}

impl App {
    pub fn new(
        settings: Settings,
        session: Session,
        image_picker: Picker,
        renderer: String,
        color: bool,
        files: Vec<PathBuf>,
    ) -> Self {
        let mut queue = Queue::new(settings.repeat);
        for file in files {
            queue.add(file);
        }
        let player = Player::new(
            settings.volume,
            settings.speed,
            settings.video_backend,
            settings.max_fps,
        );
        player.set_visualization(settings.show_visualization);
        let mut app = Self {
            settings,
            queue,
            player,
            info: None,
            overlay: Overlay::None,
            focus: Focus::Player,
            hits: Hits::default(),
            browser: Browser {
                dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
                entries: Vec::new(),
                cursor: 0,
                show_all: false,
                typing: None,
                error: None,
            },
            settings_ui: SettingsUi {
                cursor: 0,
                typing: None,
            },
            trim: TrimUi {
                start: Duration::ZERO,
                end: Duration::from_secs(1),
                focus: TrimFocus::Start,
                typing: None,
                output: String::new(),
                message: String::new(),
                preview: false,
                progress: 0.0,
                job_active: false,
                job: None,
            },
            confirm: None,
            renderer,
            color,
            image_picker,
            protocol: None,
            frame_seq: 0,
            show_info: true,
            session,
            notice: None,
            drag: Drag::None,
            quit: false,
            last_save: Instant::now(),
        };
        if !app.queue.is_empty() {
            app.queue.select(0);
            if let Some(path) = app.queue.activate_cursor() {
                app.load_path(path, true);
            }
        }
        app
    }

    pub fn event_loop(
        &mut self,
        terminal: &mut Terminal<CrosstermBackend<crate::terminal::Output>>,
    ) -> Result<()> {
        while !self.quit {
            terminal
                .draw(|frame| ui::draw(frame, self))
                .map_err(Error::Terminal)?;
            if event::poll(Duration::from_millis(20)).map_err(Error::Terminal)? {
                match event::read().map_err(Error::Terminal)? {
                    Event::Key(key) => {
                        if let Some(action) = input::map_key(self.context(), key) {
                            self.apply(action);
                        }
                    }
                    Event::Mouse(mouse) => self.on_mouse(mouse),
                    Event::Paste(text) => self.open_dropped(&text),
                    Event::Resize(_, _) => {}
                    _ => {}
                }
            }
            self.tick();
        }
        Ok(())
    }

    pub fn persist(&mut self) {
        self.session = self.current_session();
        let _ = storage::save_settings(&self.settings);
        let _ = storage::save_session(&self.session);
    }

    pub fn notify(&mut self, message: impl Into<String>) {
        self.notice = Some((message.into(), Instant::now()));
    }

    pub fn notice_text(&self) -> Option<String> {
        let (message, created) = self.notice.as_ref()?;
        (created.elapsed() < Duration::from_secs(5)).then(|| message.clone())
    }

    pub fn prepare_frame(&mut self) -> bool {
        if !self.color || self.settings.video_backend == settings::VideoBackend::None {
            return false;
        }
        let Some(frame) = self.player.frame() else {
            return self.protocol.is_some();
        };
        if frame.seq == self.frame_seq && self.protocol.is_some() {
            return true;
        }
        let Some(image) =
            image::RgbImage::from_raw(frame.width, frame.height, frame.rgb.as_ref().to_vec())
        else {
            return false;
        };
        self.protocol = Some(crate::terminal::frame_protocol(
            &self.image_picker,
            image::DynamicImage::ImageRgb8(image),
        ));
        self.frame_seq = frame.seq;
        true
    }

    fn context(&self) -> Context {
        if self.confirm.is_some() {
            return Context::Confirm;
        }
        if self.settings_ui.typing.is_some()
            || self.browser.typing.is_some()
            || self.trim.typing.is_some()
        {
            return Context::Typing;
        }
        match self.overlay {
            Overlay::None => {
                if self.focus == Focus::Queue {
                    Context::Queue
                } else {
                    Context::Player
                }
            }
            Overlay::Help => Context::Help,
            Overlay::Settings => Context::Settings,
            Overlay::Browser => Context::Browser,
            Overlay::Trim => Context::Trim,
        }
    }

    fn apply(&mut self, action: Action) {
        match action {
            Action::Quit => self.quit = true,
            Action::Close => self.close(),
            Action::Yes => self.confirm_yes(),
            Action::No => self.confirm = None,
            Action::Left => self.nudge_choice(-1),
            Action::Right => self.nudge_choice(1),
            Action::Play => self.play_or_preview(),
            Action::Stop => self.player.stop(),
            Action::Seek(delta) => self.seek_action(delta),
            Action::Volume(delta) => self.player.change_volume(delta),
            Action::Mute => self.player.toggle_mute(),
            Action::Next => self.skip(1),
            Action::Prev => self.skip(-1),
            Action::Repeat => {
                self.queue.cycle_repeat();
                self.settings.repeat = self.queue.repeat();
            }
            Action::Shuffle => self.queue.toggle_shuffle(),
            Action::Speed(dir) => self
                .player
                .set_speed(settings::step_speed(self.player.speed(), dir)),
            Action::Open => self.open_browser(),
            Action::Trim => self.open_trim(),
            Action::Help => self.overlay = Overlay::Help,
            Action::Settings => self.overlay = Overlay::Settings,
            Action::ToggleQueue => self.settings.show_queue = !self.settings.show_queue,
            Action::ToggleInfo => self.show_info = !self.show_info,
            Action::Delete => self.delete_selected(),
            Action::Clear => {
                self.confirm = Some(Confirm {
                    message: "Clear the playback queue?".to_string(),
                    yes: false,
                    action: ConfirmAction::ClearQueue,
                });
            }
            Action::Move(delta) => self.move_cursor(delta),
            Action::Reorder(delta) => self.queue.reorder_cursor(delta),
            Action::Activate => self.activate(),
            Action::Backspace => self.backspace(),
            Action::Tab => {
                if self.overlay == Overlay::Trim {
                    self.trim.focus = match self.trim.focus {
                        TrimFocus::Start => TrimFocus::End,
                        TrimFocus::End => TrimFocus::Output,
                        TrimFocus::Output => TrimFocus::Start,
                    };
                } else if self.settings.show_queue {
                    self.focus = if self.focus == Focus::Player {
                        Focus::Queue
                    } else {
                        Focus::Player
                    };
                }
            }
            Action::Up => self.move_cursor(-1),
            Action::Down => self.move_cursor(1),
            Action::Insert(ch) => self.insert(ch),
            Action::ToggleAll => {
                self.browser.show_all = !self.browser.show_all;
                self.refresh_browser();
            }
        }
    }

    fn tick(&mut self) {
        if let Some(error) = self.player.take_error() {
            self.notify(error);
        }
        if self.player.take_ended() {
            if self.trim.preview {
                self.player.seek(self.trim.start);
            } else {
                self.advance_after_end();
            }
        }
        if self.trim.preview {
            let end = self.trim.end;
            if self.player.position() + Duration::from_millis(80) >= end {
                self.player.seek(self.trim.start);
            }
        }
        self.poll_trim();
        if self.last_save.elapsed() > Duration::from_secs(2)
            && self.player.state() != crate::player::PlaybackState::Stopped
        {
            self.session = self.current_session();
            let _ = storage::save_session(&self.session);
            self.last_save = Instant::now();
        }
    }

    fn advance_after_end(&mut self) {
        match self.queue.on_ended() {
            Advance::Play(path) => self.load_path(path, false),
            Advance::Restart => self.player.seek(Duration::ZERO),
            Advance::Stop => self.player.pause(true),
        }
    }

    fn play_or_preview(&mut self) {
        if self.overlay == Overlay::Trim {
            self.trim.preview = !self.trim.preview;
            if self.trim.preview {
                self.player.seek(self.trim.start);
                self.player.pause(false);
            } else {
                self.player.pause(true);
            }
            return;
        }
        if self.player.state() == crate::player::PlaybackState::Stopped {
            if let Some(path) = self.queue.activate_cursor() {
                self.load_path(path, true);
            }
        } else {
            self.player.toggle();
        }
    }

    fn seek_action(&mut self, delta: i64) {
        if self.overlay == Overlay::Trim {
            self.nudge_trim(delta);
        } else {
            self.player.seek_by(delta);
        }
    }

    fn skip(&mut self, dir: i32) {
        match self.queue.skip(dir) {
            Advance::Play(path) => self.load_path(path, false),
            Advance::Restart => self.player.seek(Duration::ZERO),
            Advance::Stop => self.player.pause(true),
        }
    }

    fn load_path(&mut self, path: PathBuf, resume: bool) {
        match media_info::probe(&path) {
            Ok(info) => {
                let mut start = Duration::ZERO;
                if resume
                    && self.settings.resume
                    && self.session.path.as_deref() == Some(path.as_path())
                {
                    start = self.session.position();
                }
                if let Some(duration) = info.duration {
                    if start + Duration::from_secs(2) >= duration {
                        start = Duration::ZERO;
                    }
                }
                self.protocol = None;
                self.frame_seq = 0;
                self.info = Some(info.clone());
                self.player
                    .set_visualization(self.settings.show_visualization);
                self.player.load(info, start);
            }
            Err(err) => self.notify(err),
        }
    }

    fn open_browser(&mut self) {
        if let Some(parent) = self.info.as_ref().and_then(|info| info.path.parent()) {
            self.browser.dir = parent.to_path_buf();
        }
        self.refresh_browser();
        self.overlay = Overlay::Browser;
    }

    fn refresh_browser(&mut self) {
        self.browser.error = None;
        let mut entries = Vec::new();
        if let Some(parent) = self.browser.dir.parent() {
            entries.push(DirEntry {
                path: parent.to_path_buf(),
                name: "..".to_string(),
                dir: true,
            });
        }
        match std::fs::read_dir(&self.browser.dir) {
            Ok(read) => {
                for entry in read.flatten() {
                    let path = entry.path();
                    let dir = path.is_dir();
                    if !dir && !self.browser.show_all && !media_info::is_media_extension(&path) {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') && !self.browser.show_all {
                        continue;
                    }
                    entries.push(DirEntry { path, name, dir });
                }
            }
            Err(err) => self.browser.error = Some(err.to_string()),
        }
        if entries.len() > 1 {
            entries[1..].sort_by(|left, right| {
                right
                    .dir
                    .cmp(&left.dir)
                    .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            });
        }
        self.browser.entries = entries;
        if self.browser.cursor >= self.browser.entries.len() {
            self.browser.cursor = 0;
        }
    }

    fn open_trim(&mut self) {
        let Some(info) = self.info.clone() else {
            self.notify("open a file before trimming");
            return;
        };
        let Some(duration) = info.duration.or_else(|| {
            let duration = self.player.duration();
            (!duration.is_zero()).then_some(duration)
        }) else {
            self.notify("this file has no duration yet, so it cannot be trimmed");
            return;
        };
        let output = editing::default_output(
            &info.path,
            self.settings.trim_format,
            self.settings.output_dir.as_deref(),
            info.kind == media_info::MediaKind::Video,
        );
        self.trim = TrimUi {
            start: Duration::ZERO,
            end: duration,
            focus: TrimFocus::Start,
            typing: None,
            output: output.display().to_string(),
            message: if self.settings.stream_copy {
                "Stream copy keeps the original codecs and cuts near keyframes.".to_string()
            } else {
                "Re-encoding trims at the exact timestamps.".to_string()
            },
            preview: false,
            progress: 0.0,
            job_active: false,
            job: None,
        };
        self.overlay = Overlay::Trim;
    }

    fn activate(&mut self) {
        if self.context() == Context::Typing {
            self.commit_typing();
            return;
        }
        match self.overlay {
            Overlay::Browser => self.activate_browser(),
            Overlay::Trim => self.begin_trim(false),
            Overlay::Settings => {
                if crate::settings::Settings::items()[self.settings_ui.cursor]
                    == SettingItem::OutputDir
                {
                    self.settings_ui.typing = Some(
                        self.settings
                            .output_dir
                            .as_ref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_default(),
                    );
                }
            }
            Overlay::None if self.focus == Focus::Queue => {
                if let Some(path) = self.queue.activate_cursor() {
                    self.load_path(path, false);
                }
            }
            _ => self.play_or_preview(),
        }
    }

    fn activate_browser(&mut self) {
        let Some(entry) = self.browser.entries.get(self.browser.cursor).cloned() else {
            return;
        };
        if entry.dir {
            self.browser.dir = entry.path;
            self.browser.cursor = 0;
            self.refresh_browser();
        } else {
            self.queue.play_path(&entry.path);
            self.load_path(entry.path, true);
            self.overlay = Overlay::None;
        }
    }

    fn begin_trim(&mut self, overwrite: bool) {
        let Some(info) = self.info.clone() else {
            return;
        };
        if let Err(err) = editing::validate_range(self.trim.start, self.trim.end, info.duration) {
            self.trim.message = err;
            return;
        }
        let output = PathBuf::from(&self.trim.output);
        if output.exists() && !overwrite {
            self.confirm = Some(Confirm {
                message: format!("Overwrite {}?", output.display()),
                yes: false,
                action: ConfirmAction::Overwrite,
            });
            return;
        }
        let plan = match editing::plan(
            &info.path,
            &output,
            self.trim.start,
            self.trim.end,
            self.settings.stream_copy,
            info.kind,
        ) {
            Ok(plan) => plan,
            Err(err) => {
                self.trim.message = err;
                return;
            }
        };
        self.trim.message = plan.note.clone();
        match editing::start(plan) {
            Ok(job) => {
                self.trim.job = Some(job);
                self.trim.job_active = true;
                self.trim.progress = 0.0;
            }
            Err(err) => self.trim.message = err,
        }
    }

    fn poll_trim(&mut self) {
        let updates = {
            let Some(job) = self.trim.job.as_ref() else {
                return;
            };
            let mut updates = Vec::new();
            while let Some(update) = job.poll() {
                updates.push(update);
            }
            updates
        };
        let mut done = false;
        for update in updates {
            match update {
                TrimUpdate::Progress(value) => self.trim.progress = value,
                TrimUpdate::Note(message) => self.trim.message = message,
                TrimUpdate::Done(path) => {
                    self.notify(format!("saved {}", path.display()));
                    self.trim.message = format!("saved {}", path.display());
                    done = true;
                }
                TrimUpdate::Failed(err) => {
                    self.trim.message = err;
                    done = true;
                }
            }
        }
        if done {
            self.trim.job = None;
            self.trim.job_active = false;
        }
    }

    fn delete_selected(&mut self) {
        let Some(removed) = self.queue.remove_cursor() else {
            return;
        };
        self.notify(format!("removed {}", removed.path.display()));
        if removed.was_current {
            if let Some(path) = self.queue.activate_cursor() {
                self.load_path(path, false);
            } else {
                self.player.stop();
                self.info = None;
            }
        }
    }

    fn move_cursor(&mut self, delta: isize) {
        match self.overlay {
            Overlay::Browser => {
                shift_index(&mut self.browser.cursor, self.browser.entries.len(), delta);
            }
            Overlay::Settings => {
                shift_index(&mut self.settings_ui.cursor, Settings::items().len(), delta);
            }
            Overlay::Trim => {
                self.trim.focus = if delta < 0 {
                    match self.trim.focus {
                        TrimFocus::Start => TrimFocus::Output,
                        TrimFocus::End => TrimFocus::Start,
                        TrimFocus::Output => TrimFocus::End,
                    }
                } else {
                    match self.trim.focus {
                        TrimFocus::Start => TrimFocus::End,
                        TrimFocus::End => TrimFocus::Output,
                        TrimFocus::Output => TrimFocus::Start,
                    }
                };
            }
            Overlay::None if self.focus == Focus::Queue => self.queue.move_cursor(delta),
            _ => {}
        }
    }

    fn nudge_choice(&mut self, dir: i32) {
        if let Some(confirm) = self.confirm.as_mut() {
            if dir != 0 {
                confirm.yes = !confirm.yes;
            }
            return;
        }
        if self.overlay == Overlay::Settings {
            let item = Settings::items()[self.settings_ui.cursor];
            self.settings.adjust(item, dir);
            self.player.set_fps(self.settings.max_fps);
            self.player
                .set_rendering(self.settings.video_backend != settings::VideoBackend::None);
            self.player
                .set_visualization(self.settings.show_visualization);
            if item == SettingItem::Volume {
                self.player.set_volume(self.settings.volume);
            }
            if item == SettingItem::Speed {
                self.player.set_speed(self.settings.speed);
            }
            if item == SettingItem::Repeat {
                self.queue.set_repeat(self.settings.repeat);
            }
        }
    }

    fn nudge_trim(&mut self, delta_ms: i64) {
        let duration = self.info.as_ref().and_then(|info| info.duration);
        let shift = |value: Duration| {
            let millis = (value.as_millis() as i64 + delta_ms).max(0) as u64;
            let shifted = Duration::from_millis(millis);
            duration
                .map(|duration| shifted.min(duration))
                .unwrap_or(shifted)
        };
        match self.trim.focus {
            TrimFocus::Start => self.trim.start = shift(self.trim.start),
            TrimFocus::End => self.trim.end = shift(self.trim.end),
            TrimFocus::Output => return,
        }
        if self.trim.end <= self.trim.start {
            self.trim.end = self.trim.start + Duration::from_millis(200);
        }
    }

    fn insert(&mut self, ch: char) {
        match self.overlay {
            Overlay::Browser => {
                if self.browser.typing.is_none() && ch == '/' {
                    self.browser.typing = Some(String::new());
                    return;
                }
                if let Some(text) = self.browser.typing.as_mut() {
                    text.push(ch);
                }
            }
            Overlay::Trim => {
                if ch == '\u{1}' {
                    self.trim.typing = Some(if self.trim.focus == TrimFocus::Output {
                        self.trim.output.clone()
                    } else {
                        String::new()
                    });
                    return;
                }
                self.trim.typing.get_or_insert_with(String::new).push(ch);
            }
            Overlay::Settings => {
                if let Some(text) = self.settings_ui.typing.as_mut() {
                    text.push(ch);
                }
            }
            _ => {}
        }
    }

    fn backspace(&mut self) {
        if let Some(text) = self.browser.typing.as_mut() {
            text.pop();
            return;
        }
        if let Some(text) = self.trim.typing.as_mut() {
            text.pop();
            return;
        }
        if let Some(text) = self.settings_ui.typing.as_mut() {
            text.pop();
            return;
        }
        if self.overlay == Overlay::Browser {
            if let Some(parent) = self.browser.dir.parent() {
                self.browser.dir = parent.to_path_buf();
                self.browser.cursor = 0;
                self.refresh_browser();
            }
        }
    }

    fn commit_typing(&mut self) {
        if let Some(text) = self.settings_ui.typing.take() {
            let trimmed = text.trim();
            self.settings.output_dir = if trimmed.is_empty() {
                None
            } else {
                Some(PathBuf::from(trimmed))
            };
        }
        if let Some(text) = self.browser.typing.take() {
            let path = PathBuf::from(text.trim());
            if path.is_dir() {
                self.browser.dir = path;
                self.refresh_browser();
            } else if path.is_file() {
                self.queue.play_path(&path);
                self.load_path(path, true);
            } else {
                self.browser.error = Some("that path was not found".to_string());
            }
        }
        if let Some(text) = self.trim.typing.take() {
            if self.trim.focus == TrimFocus::Output {
                self.trim.output = text;
            } else if let Some(time) = parse_timestamp(&text) {
                match self.trim.focus {
                    TrimFocus::Start => self.trim.start = time,
                    TrimFocus::End => self.trim.end = time,
                    TrimFocus::Output => {}
                }
            } else {
                self.trim.message = format!("could not read timestamp {text}");
            }
        }
    }

    fn close(&mut self) {
        if self.confirm.is_some() {
            self.confirm = None;
            return;
        }
        if self.settings_ui.typing.is_some()
            || self.browser.typing.is_some()
            || self.trim.typing.is_some()
        {
            self.settings_ui.typing = None;
            self.browser.typing = None;
            self.trim.typing = None;
            return;
        }
        if self.trim.job_active {
            self.trim.job = None;
            self.trim.job_active = false;
            self.trim.message = "trim cancelled".to_string();
            return;
        }
        self.trim.preview = false;
        self.overlay = Overlay::None;
        let _ = storage::save_settings(&self.settings);
    }

    fn confirm_yes(&mut self) {
        let Some(confirm) = self.confirm.take() else {
            return;
        };
        if !confirm.yes {
            return;
        }
        match confirm.action {
            ConfirmAction::ClearQueue => {
                self.queue.clear();
                self.player.stop();
                self.info = None;
                self.protocol = None;
            }
            ConfirmAction::Overwrite => self.begin_trim(true),
        }
    }

    fn on_mouse(&mut self, mouse: MouseEvent) {
        let column = mouse.column;
        let row = mouse.row;
        match mouse.kind {
            MouseEventKind::ScrollUp if contains(self.hits.queue_area, column, row) => {
                self.queue.move_cursor(-1)
            }
            MouseEventKind::ScrollDown if contains(self.hits.queue_area, column, row) => {
                self.queue.move_cursor(1)
            }
            MouseEventKind::ScrollUp => self.player.change_volume(0.05),
            MouseEventKind::ScrollDown => self.player.change_volume(-0.05),
            MouseEventKind::Down(MouseButton::Left) => self.click(column, row),
            MouseEventKind::Drag(MouseButton::Left) => match self.drag {
                Drag::Seek => self.seek_ratio(horizontal_ratio(self.hits.progress, column)),
                Drag::Volume => self.volume_ratio(horizontal_ratio(self.hits.volume, column)),
                Drag::None => {}
            },
            MouseEventKind::Up(_) => self.drag = Drag::None,
            _ => {}
        }
    }

    fn click(&mut self, column: u16, row: u16) {
        if self.confirm.is_some() {
            return;
        }
        if self.overlay == Overlay::Trim && contains(self.hits.timeline, column, row) {
            self.place_marker(horizontal_ratio(self.hits.timeline, column));
            return;
        }
        if self.overlay == Overlay::Browser {
            if let Some((_, index)) = self
                .hits
                .browser
                .iter()
                .find(|(rect, _)| contains(*rect, column, row))
            {
                self.browser.cursor = *index;
                self.activate_browser();
            }
            return;
        }
        if self.overlay != Overlay::None {
            return;
        }
        if contains(self.hits.progress, column, row) {
            self.drag = Drag::Seek;
            self.seek_ratio(horizontal_ratio(self.hits.progress, column));
        } else if contains(self.hits.volume, column, row) {
            self.drag = Drag::Volume;
            self.volume_ratio(horizontal_ratio(self.hits.volume, column));
        } else if let Some(action) = self
            .hits
            .buttons
            .iter()
            .find(|(rect, _)| contains(*rect, column, row))
            .map(|(_, action)| action.clone())
        {
            self.apply(action);
        } else if contains(self.hits.stage, column, row) {
            self.play_or_preview();
        } else if let Some((_, index)) = self
            .hits
            .queue
            .iter()
            .find(|(rect, _)| contains(*rect, column, row))
            .copied()
        {
            self.queue.select(index);
            self.focus = Focus::Queue;
            if let Some(path) = self.queue.activate_cursor() {
                self.load_path(path, false);
            }
        }
    }

    fn seek_ratio(&mut self, ratio: f64) {
        let duration = self.player.duration();
        if duration.is_zero() {
            return;
        }
        let millis = (duration.as_secs_f64() * ratio).max(0.0);
        self.player.seek(Duration::from_secs_f64(millis));
    }

    fn volume_ratio(&mut self, ratio: f64) {
        self.player.set_volume(ratio as f32);
    }

    fn place_marker(&mut self, ratio: f64) {
        let duration = self
            .info
            .as_ref()
            .and_then(|info| info.duration)
            .unwrap_or_else(|| self.player.duration());
        if duration.is_zero() {
            return;
        }
        let mark = Duration::from_secs_f64(duration.as_secs_f64() * ratio);
        let start_distance = self.trim.start.abs_diff(mark);
        let end_distance = self.trim.end.abs_diff(mark);
        if self.trim.focus == TrimFocus::End
            || (self.trim.focus != TrimFocus::Start && end_distance < start_distance)
        {
            self.trim.end = mark;
            self.trim.focus = TrimFocus::End;
        } else {
            self.trim.start = mark;
            self.trim.focus = TrimFocus::Start;
        }
        if self.trim.end <= self.trim.start {
            self.trim.end = self.trim.start + Duration::from_millis(200);
        }
    }

    fn open_dropped(&mut self, text: &str) {
        let paths = media_info::drop_paths(text);
        if paths.is_empty() {
            return;
        }
        for path in &paths {
            self.queue.add(path.clone());
        }
        let first = paths[0].clone();
        self.queue.play_path(&first);
        self.load_path(first, true);
    }

    fn current_session(&self) -> Session {
        Session {
            path: self.info.as_ref().map(|info| info.path.clone()),
            position_ms: self.player.position().as_millis() as u64,
        }
    }
}

fn shift_index(cursor: &mut usize, len: usize, delta: isize) {
    if len == 0 {
        *cursor = 0;
        return;
    }
    let next = *cursor as isize + delta;
    *cursor = next.clamp(0, len as isize - 1) as usize;
}
