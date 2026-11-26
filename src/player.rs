//! Playback coordination. The interface talks to this type, not to decoders.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use crate::audio::{self, Engine, Shared, VideoFrame, BARS};
use crate::media_info::{MediaInfo, MediaKind};
use crate::settings::VideoBackend;
use crate::tools;
use crate::video::VideoEngine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Playing,
    Paused,
}

pub struct Player {
    audio: Engine,
    video: VideoEngine,
    render_video: bool,
    video_open: bool,
    fps: u8,
}

impl Player {
    pub fn new(volume: f32, speed: f32, backend: VideoBackend, fps: u8) -> Self {
        let audio = Engine::start(volume, speed);
        let video = VideoEngine::start(Arc::clone(&audio.shared));
        Self {
            audio,
            video,
            render_video: backend != VideoBackend::None,
            video_open: false,
            fps: fps.clamp(4, 24),
        }
    }

    pub fn set_rendering(&mut self, enabled: bool) {
        self.render_video = enabled;
        if !enabled {
            self.video.stop();
            self.video_open = false;
        }
    }

    /// Tell the decoder how large a picture the stage can show, in pixels.
    pub fn set_video_box(&self, width: u32, height: u32) {
        self.audio
            .shared
            .video_box
            .store(crate::video::pack_box(width, height), Ordering::Relaxed);
    }

    pub fn set_fps(&mut self, fps: u8) {
        self.fps = fps.clamp(4, 24);
    }

    pub fn load(&mut self, info: MediaInfo, start: Duration) {
        let show_video = self.render_video && info.kind == MediaKind::Video;
        self.audio.load(info.clone(), start);
        if show_video {
            if tools::ffmpeg().is_none() {
                self.video.stop();
                self.video_open = false;
                set_note(
                    &self.audio.shared,
                    "Install ffmpeg to preview video frames. Playback controls still work.",
                );
            } else {
                self.video.start_file(
                    info.path.clone(),
                    info.width.unwrap_or(0),
                    info.height.unwrap_or(0),
                    self.fps,
                    start,
                );
                self.video_open = true;
            }
        } else {
            self.video.stop();
            self.video_open = false;
        }
    }

    pub fn toggle(&self) {
        if !self.audio.shared.loaded.load(Ordering::Relaxed) {
            return;
        }
        let paused = !self.audio.shared.paused.load(Ordering::Relaxed);
        self.audio.shared.paused.store(paused, Ordering::Relaxed);
    }

    pub fn pause(&self, paused: bool) {
        if self.audio.shared.loaded.load(Ordering::Relaxed) {
            self.audio.shared.paused.store(paused, Ordering::Relaxed);
        }
    }

    pub fn stop(&mut self) {
        self.video.stop();
        self.video_open = false;
        self.audio.stop();
    }

    pub fn seek(&mut self, position: Duration) {
        let duration = self.duration();
        let position = if duration.is_zero() {
            position
        } else {
            position.min(duration)
        };
        self.audio.seek(position);
        if self.video_open {
            self.video.seek(position);
        }
    }

    pub fn seek_by(&mut self, delta_ms: i64) {
        let current = self.position().as_millis() as i64;
        let next = (current + delta_ms).max(0) as u64;
        self.seek(Duration::from_millis(next));
    }

    pub fn set_volume(&self, volume: f32) {
        audio::store_f32(&self.audio.shared.volume, volume.clamp(0.0, 1.0));
    }

    pub fn change_volume(&self, delta: f32) {
        self.set_volume(self.volume() + delta);
    }

    pub fn volume(&self) -> f32 {
        audio::load_f32(&self.audio.shared.volume)
    }

    pub fn toggle_mute(&self) {
        let muted = !self.audio.shared.muted.load(Ordering::Relaxed);
        self.audio.shared.muted.store(muted, Ordering::Relaxed);
    }

    pub fn muted(&self) -> bool {
        self.audio.shared.muted.load(Ordering::Relaxed)
    }

    pub fn set_speed(&self, speed: f32) {
        audio::store_f32(&self.audio.shared.speed, speed.clamp(0.25, 2.0));
    }

    pub fn speed(&self) -> f32 {
        audio::load_f32(&self.audio.shared.speed)
    }

    pub fn position(&self) -> Duration {
        Duration::from_millis(self.audio.shared.position_ms.load(Ordering::Relaxed))
    }

    pub fn duration(&self) -> Duration {
        Duration::from_millis(self.audio.shared.duration_ms.load(Ordering::Relaxed))
    }

    pub fn state(&self) -> PlaybackState {
        if !self.audio.shared.loaded.load(Ordering::Relaxed) {
            PlaybackState::Stopped
        } else if self.audio.shared.paused.load(Ordering::Relaxed) {
            PlaybackState::Paused
        } else {
            PlaybackState::Playing
        }
    }

    pub fn take_ended(&self) -> bool {
        self.audio.shared.ended.swap(false, Ordering::Relaxed)
    }

    pub fn take_error(&self) -> Option<String> {
        self.audio
            .shared
            .error
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .take()
    }

    pub fn note(&self) -> String {
        self.audio
            .shared
            .note
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    pub fn peaks(&self) -> [f32; BARS] {
        self.audio.peaks()
    }

    pub fn frame(&self) -> Option<VideoFrame> {
        self.audio
            .shared
            .frame
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    pub fn set_visualization(&self, enabled: bool) {
        self.audio.shared.viz.store(enabled, Ordering::Relaxed);
    }
}

fn set_note(shared: &Shared, message: &str) {
    *shared.note.lock().unwrap_or_else(|err| err.into_inner()) = message.to_string();
}
