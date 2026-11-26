//! User preferences stored between launches.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::queue::RepeatMode;

pub const SPEEDS: [f32; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoBackend {
    Auto,
    Halfblocks,
    Kitty,
    Sixel,
    Iterm2,
    None,
}

impl VideoBackend {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Halfblocks => "halfblocks",
            Self::Kitty => "kitty",
            Self::Sixel => "sixel",
            Self::Iterm2 => "iterm2",
            Self::None => "text",
        }
    }

    fn cycle(self, dir: i32) -> Self {
        let all = [
            Self::Auto,
            Self::Halfblocks,
            Self::Kitty,
            Self::Sixel,
            Self::Iterm2,
            Self::None,
        ];
        step_enum(&all, self, dir)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrimFormat {
    Auto,
    Mp4,
    Mkv,
    Webm,
    Mp3,
    Wav,
    Flac,
    M4a,
    Ogg,
}

impl TrimFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Webm => "webm",
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::M4a => "m4a",
            Self::Ogg => "ogg",
        }
    }

    pub fn extension(self, source: Option<&str>, has_video: bool) -> String {
        match self {
            Self::Auto => source
                .filter(|ext| !ext.is_empty())
                .unwrap_or(if has_video { "mp4" } else { "m4a" })
                .to_ascii_lowercase(),
            other => other.label().to_string(),
        }
    }

    fn cycle(self, dir: i32) -> Self {
        let all = [
            Self::Auto,
            Self::Mp4,
            Self::Mkv,
            Self::Webm,
            Self::Mp3,
            Self::Wav,
            Self::Flac,
            Self::M4a,
            Self::Ogg,
        ];
        step_enum(&all, self, dir)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub speed: f32,
    pub repeat: RepeatMode,
    pub resume: bool,
    pub color: bool,
    pub compact: bool,
    pub show_visualization: bool,
    pub show_queue: bool,
    pub video_backend: VideoBackend,
    pub max_fps: u8,
    pub stream_copy: bool,
    pub trim_format: TrimFormat,
    pub output_dir: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 0.8,
            speed: 1.0,
            repeat: RepeatMode::Off,
            resume: true,
            color: true,
            compact: false,
            show_visualization: true,
            show_queue: true,
            video_backend: VideoBackend::Auto,
            max_fps: 12,
            stream_copy: true,
            trim_format: TrimFormat::Auto,
            output_dir: None,
        }
    }
}

impl Settings {
    pub fn sanitized(mut self) -> Self {
        self.volume = self.volume.clamp(0.0, 1.0);
        self.speed = nearest_speed(self.speed);
        self.max_fps = self.max_fps.clamp(4, 24);
        self
    }

    pub fn items() -> &'static [SettingItem] {
        &ITEMS
    }

    pub fn adjust(&mut self, item: SettingItem, dir: i32) {
        match item {
            SettingItem::Volume => {
                self.volume = (self.volume + dir as f32 * 0.05).clamp(0.0, 1.0);
            }
            SettingItem::Speed => self.speed = step_speed(self.speed, dir),
            SettingItem::Repeat => self.repeat = self.repeat.cycle(dir),
            SettingItem::Resume => self.resume = flip(self.resume, dir),
            SettingItem::Color => self.color = flip(self.color, dir),
            SettingItem::Compact => self.compact = flip(self.compact, dir),
            SettingItem::Visualization => {
                self.show_visualization = flip(self.show_visualization, dir)
            }
            SettingItem::Queue => self.show_queue = flip(self.show_queue, dir),
            SettingItem::Video => self.video_backend = self.video_backend.cycle(dir),
            SettingItem::Fps => {
                self.max_fps = self.max_fps.saturating_add_signed(dir as i8).clamp(4, 24);
            }
            SettingItem::StreamCopy => self.stream_copy = flip(self.stream_copy, dir),
            SettingItem::TrimFormat => self.trim_format = self.trim_format.cycle(dir),
            SettingItem::OutputDir => {}
        }
    }

    pub fn value(&self, item: SettingItem) -> String {
        match item {
            SettingItem::Volume => format!("{}%", (self.volume * 100.0).round()),
            SettingItem::Speed => format!("{:.2}x", self.speed),
            SettingItem::Repeat => self.repeat.label().to_string(),
            SettingItem::Resume => on_off(self.resume),
            SettingItem::Color => on_off(self.color),
            SettingItem::Compact => on_off(self.compact),
            SettingItem::Visualization => on_off(self.show_visualization),
            SettingItem::Queue => on_off(self.show_queue),
            SettingItem::Video => self.video_backend.label().to_string(),
            SettingItem::Fps => self.max_fps.to_string(),
            SettingItem::StreamCopy => on_off(self.stream_copy),
            SettingItem::TrimFormat => self.trim_format.label().to_string(),
            SettingItem::OutputDir => self
                .output_dir
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "same folder as the source".to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingItem {
    Volume,
    Speed,
    Repeat,
    Resume,
    Color,
    Compact,
    Visualization,
    Queue,
    Video,
    Fps,
    StreamCopy,
    TrimFormat,
    OutputDir,
}

impl SettingItem {
    pub fn name(self) -> &'static str {
        match self {
            Self::Volume => "Default volume",
            Self::Speed => "Default speed",
            Self::Repeat => "Repeat",
            Self::Resume => "Resume position",
            Self::Color => "Color",
            Self::Compact => "Compact layout",
            Self::Visualization => "Visualization",
            Self::Queue => "Show queue",
            Self::Video => "Video renderer",
            Self::Fps => "Video frame rate",
            Self::StreamCopy => "Trim with stream copy",
            Self::TrimFormat => "Trim format",
            Self::OutputDir => "Trim output folder",
        }
    }
}

const ITEMS: [SettingItem; 13] = [
    SettingItem::Volume,
    SettingItem::Speed,
    SettingItem::Repeat,
    SettingItem::Resume,
    SettingItem::Color,
    SettingItem::Compact,
    SettingItem::Visualization,
    SettingItem::Queue,
    SettingItem::Video,
    SettingItem::Fps,
    SettingItem::StreamCopy,
    SettingItem::TrimFormat,
    SettingItem::OutputDir,
];

pub fn nearest_speed(current: f32) -> f32 {
    SPEEDS
        .iter()
        .copied()
        .min_by(|left, right| {
            let left_delta = (left - current).abs();
            let right_delta = (right - current).abs();
            left_delta
                .partial_cmp(&right_delta)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(1.0)
}

pub fn step_speed(current: f32, dir: i32) -> f32 {
    let current = nearest_speed(current);
    let index = SPEEDS
        .iter()
        .position(|speed| (*speed - current).abs() < f32::EPSILON)
        .unwrap_or(2);
    if dir == 0 {
        return SPEEDS[index];
    }
    let next = index as i32 + dir.signum();
    SPEEDS[next.clamp(0, SPEEDS.len() as i32 - 1) as usize]
}

fn flip(value: bool, dir: i32) -> bool {
    if dir == 0 {
        value
    } else {
        !value
    }
}

fn on_off(value: bool) -> String {
    if value {
        "on".to_string()
    } else {
        "off".to_string()
    }
}

fn step_enum<T: Copy + PartialEq>(all: &[T], current: T, dir: i32) -> T {
    let index = all.iter().position(|item| *item == current).unwrap_or(0);
    let next = index as i32 + dir.signum();
    all[next.clamp(0, all.len() as i32 - 1) as usize]
}

pub fn colors_enabled(settings: &Settings) -> bool {
    settings.color && std::env::var_os("NO_COLOR").is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_steps_stay_on_the_scale() {
        assert_eq!(step_speed(1.0, 1), 1.25);
        assert_eq!(step_speed(0.5, -1), 0.5);
        assert_eq!(step_speed(2.0, 1), 2.0);
    }

    #[test]
    fn settings_round_trip() {
        let settings = Settings::default();
        let text = toml::to_string(&settings).expect("serialize");
        let loaded: Settings = toml::from_str(&text).expect("deserialize");
        assert_eq!(loaded.volume, 0.8);
        assert_eq!(loaded.video_backend, VideoBackend::Auto);
    }
}
