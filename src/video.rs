//! Video frames decoded by FFmpeg and published for the terminal renderer.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::audio::{Shared, VideoFrame};
use crate::tools;

pub struct VideoEngine {
    tx: Sender<VideoCmd>,
    join: Option<JoinHandle<()>>,
    child: Arc<Mutex<Option<Child>>>,
}

enum VideoCmd {
    Start {
        path: PathBuf,
        width: u32,
        height: u32,
        fps: u8,
        start: Duration,
    },
    Seek(Duration),
    Stop,
    Shutdown,
}

impl VideoEngine {
    pub fn start(shared: Arc<Shared>) -> Self {
        let (tx, rx) = mpsc::channel();
        let child = Arc::new(Mutex::new(None));
        let thread_child = Arc::clone(&child);
        let join = std::thread::Builder::new()
            .name("media-video".to_string())
            .spawn(move || video_loop(rx, shared, thread_child))
            .ok();
        Self { tx, join, child }
    }

    pub fn start_file(&self, path: PathBuf, width: u32, height: u32, fps: u8, start: Duration) {
        let _ = self.tx.send(VideoCmd::Start {
            path,
            width,
            height,
            fps,
            start,
        });
    }

    pub fn seek(&self, position: Duration) {
        let _ = self.tx.send(VideoCmd::Seek(position));
    }

    pub fn stop(&self) {
        let _ = self.tx.send(VideoCmd::Stop);
        kill_child(&self.child);
    }

    pub fn shutdown(&mut self) {
        kill_child(&self.child);
        let _ = self.tx.send(VideoCmd::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for VideoEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Job {
    path: PathBuf,
    width: u32,
    height: u32,
    fps: u8,
    start_ms: u64,
    index: u64,
    stdout: Option<std::process::ChildStdout>,
}

fn video_loop(rx: Receiver<VideoCmd>, shared: Arc<Shared>, child: Arc<Mutex<Option<Child>>>) {
    let mut job: Option<Job> = None;
    let mut failures = 0;
    loop {
        let command = if job.is_none() {
            match rx.recv() {
                Ok(command) => Some(command),
                Err(_) => break,
            }
        } else {
            rx.try_recv().ok()
        };
        if let Some(command) = command {
            match apply(command, &mut job, &child, &shared) {
                Control::Continue => {}
                Control::StopLoop => break,
            }
        }
        let Some(current) = job.as_mut() else {
            continue;
        };
        let fps = current.fps.max(1) as u64;
        let pts = current.start_ms + current.index.saturating_mul(1000) / fps;
        let position = shared.position_ms.load(Ordering::Relaxed);
        if position + 70 < pts {
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        if position > pts + 800 && current.index > 0 {
            let restart = Duration::from_millis(position);
            let path = current.path.clone();
            let width = current.width;
            let height = current.height;
            let fps = current.fps;
            let _ = apply(
                VideoCmd::Start {
                    path,
                    width,
                    height,
                    fps,
                    start: restart,
                },
                &mut job,
                &child,
                &shared,
            );
            continue;
        }
        match read_frame(current) {
            Ok(rgb) => {
                failures = 0;
                let frame = VideoFrame {
                    width: current.width,
                    height: current.height,
                    rgb: std::sync::Arc::from(rgb.into_boxed_slice()),
                    seq: current.start_ms + current.index + 1,
                };
                current.index += 1;
                *shared.frame.lock().unwrap_or_else(|err| err.into_inner()) = Some(frame);
            }
            Err(message) => {
                failures += 1;
                stop_job(&mut job, &child);
                *shared.frame.lock().unwrap_or_else(|err| err.into_inner()) = None;
                if failures == 1 {
                    set_note(&shared, &message);
                }
            }
        }
    }
    stop_job(&mut job, &child);
}

enum Control {
    Continue,
    StopLoop,
}

fn apply(
    command: VideoCmd,
    job: &mut Option<Job>,
    child: &Mutex<Option<Child>>,
    shared: &Shared,
) -> Control {
    match command {
        VideoCmd::Shutdown => {
            stop_job(job, child);
            Control::StopLoop
        }
        VideoCmd::Stop => {
            stop_job(job, child);
            *shared.frame.lock().unwrap_or_else(|err| err.into_inner()) = None;
            Control::Continue
        }
        VideoCmd::Seek(position) => {
            if let Some(current) = job.clone_request() {
                let _ = apply(
                    VideoCmd::Start {
                        path: current.0,
                        width: current.1,
                        height: current.2,
                        fps: current.3,
                        start: position,
                    },
                    job,
                    child,
                    shared,
                );
            }
            Control::Continue
        }
        VideoCmd::Start {
            path,
            width,
            height,
            fps,
            start,
        } => {
            stop_job(job, child);
            let (width, height) = preview_size(width, height);
            match spawn_ffmpeg(&path, width, height, fps, start, child) {
                Ok(stdout) => {
                    *job = Some(Job {
                        path,
                        width,
                        height,
                        fps: fps.clamp(4, 24),
                        start_ms: start.as_millis() as u64,
                        index: 0,
                        stdout: Some(stdout),
                    });
                    set_note(shared, "");
                }
                Err(err) => set_note(shared, &err),
            }
            Control::Continue
        }
    }
}

trait JobRequest {
    fn clone_request(&self) -> Option<(PathBuf, u32, u32, u8)>;
}

impl JobRequest for Option<Job> {
    fn clone_request(&self) -> Option<(PathBuf, u32, u32, u8)> {
        self.as_ref()
            .map(|job| (job.path.clone(), job.width, job.height, job.fps))
    }
}

fn spawn_ffmpeg(
    path: &std::path::Path,
    width: u32,
    height: u32,
    fps: u8,
    start: Duration,
    slot: &Mutex<Option<Child>>,
) -> Result<std::process::ChildStdout, String> {
    let ffmpeg = tools::ffmpeg().ok_or_else(|| {
        "ffmpeg is not installed, so video frames stay hidden. Audio controls still work."
            .to_string()
    })?;
    let filter = format!(
        "scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:black,fps={fps}"
    );
    let mut child = Command::new(ffmpeg)
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-ss")
        .arg(format!("{:.3}", start.as_secs_f64()))
        .arg("-i")
        .arg(path)
        .arg("-an")
        .arg("-vf")
        .arg(filter)
        .arg("-pix_fmt")
        .arg("rgb24")
        .arg("-f")
        .arg("rawvideo")
        .arg("pipe:1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("could not start ffmpeg: {err}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ffmpeg did not expose video frames".to_string())?;
    *slot.lock().unwrap_or_else(|err| err.into_inner()) = Some(child);
    Ok(stdout)
}

fn read_frame(job: &mut Job) -> Result<Vec<u8>, String> {
    let bytes = job.width as usize * job.height as usize * 3;
    let mut buffer = vec![0; bytes];
    let stdout = job
        .stdout
        .as_mut()
        .ok_or_else(|| "video decoder stopped".to_string())?;
    std::io::Read::read_exact(stdout, &mut buffer)
        .map_err(|_| "video frame stream ended".to_string())?;
    Ok(buffer)
}

fn stop_job(job: &mut Option<Job>, child: &Mutex<Option<Child>>) {
    *job = None;
    kill_child(child);
}

fn kill_child(slot: &Mutex<Option<Child>>) {
    let mut guard = slot.lock().unwrap_or_else(|err| err.into_inner());
    if let Some(mut child) = guard.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn set_note(shared: &Shared, message: &str) {
    *shared.note.lock().unwrap_or_else(|err| err.into_inner()) = message.to_string();
}

pub fn preview_size(width: u32, height: u32) -> (u32, u32) {
    if width < 2 || height < 2 {
        return (480, 270);
    }
    let mut fitted_width = 480.min(width).max(2);
    let mut fitted_height = ((fitted_width as u64 * height as u64) / width as u64).max(2) as u32;
    if fitted_height > 360 {
        fitted_height = 360;
        fitted_width = ((fitted_height as u64 * width as u64) / height as u64).max(2) as u32;
    }
    (fitted_width.max(2), fitted_height.max(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_keeps_a_wide_frame_inside_the_budget() {
        let (width, height) = preview_size(1920, 1080);
        assert!(width <= 480);
        assert!(height <= 360);
        assert!(width >= 2 && height >= 2);
    }
}
