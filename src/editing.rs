//! Trim audio and video by shelling out to FFmpeg.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::media_info::{self, MediaKind};
use crate::settings::TrimFormat;
use crate::tools;

#[derive(Debug, Clone)]
pub struct TrimPlan {
    pub input: PathBuf,
    pub output: PathBuf,
    pub start: Duration,
    pub end: Duration,
    pub stream_copy: bool,
    pub has_video: bool,
    pub note: String,
}

#[derive(Debug, Clone)]
pub enum TrimUpdate {
    Progress(f32),
    Note(String),
    Done(PathBuf),
    Failed(String),
}

pub struct TrimJob {
    rx: std::sync::mpsc::Receiver<TrimUpdate>,
    cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl TrimJob {
    pub fn poll(&self) -> Option<TrimUpdate> {
        self.rx.try_recv().ok()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        kill_child(&self.child);
    }
}

impl Drop for TrimJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn validate_range(
    start: Duration,
    end: Duration,
    duration: Option<Duration>,
) -> Result<(), String> {
    if end <= start {
        return Err("the end time has to be after the start time".to_string());
    }
    if let Some(duration) = duration {
        if start >= duration {
            return Err("the start time is past the end of the file".to_string());
        }
        if end > duration + Duration::from_millis(200) {
            return Err("the end time is past the end of the file".to_string());
        }
    }
    Ok(())
}

pub fn default_output(
    input: &Path,
    format: TrimFormat,
    directory: Option<&Path>,
    has_video: bool,
) -> PathBuf {
    let ext = format.extension(input.extension().and_then(|ext| ext.to_str()), has_video);
    let stem = input
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "trim".to_string());
    let parent = directory
        .map(Path::to_path_buf)
        .or_else(|| input.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    parent.join(format!("{stem}-trim.{ext}"))
}

pub fn plan(
    input: &Path,
    output: &Path,
    start: Duration,
    end: Duration,
    stream_copy: bool,
    kind: MediaKind,
) -> Result<TrimPlan, String> {
    if same_target(input, output) {
        return Err("choose an output path that is not the original file".to_string());
    }
    let has_video = kind == MediaKind::Video && !is_audio_extension(output);
    let same_ext = extensions_match(input, output);
    let copy = stream_copy && same_ext;
    let note = if copy {
        "Stream copy keeps the original codecs and cuts near keyframes.".to_string()
    } else if stream_copy && !same_ext {
        "The output format differs, so the trim will be re-encoded.".to_string()
    } else {
        "Re-encoding trims at the exact timestamps.".to_string()
    };
    Ok(TrimPlan {
        input: input.to_path_buf(),
        output: output.to_path_buf(),
        start,
        end,
        stream_copy: copy,
        has_video,
        note,
    })
}

pub fn start(plan: TrimPlan) -> Result<TrimJob, String> {
    let ffmpeg = tools::ffmpeg()
        .ok_or_else(|| "ffmpeg is required for trimming and was not found on PATH".to_string())?;
    let (tx, rx) = std::sync::mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let child = Arc::new(Mutex::new(None));
    let cancel_worker = Arc::clone(&cancel);
    let child_worker = Arc::clone(&child);
    std::thread::spawn(move || {
        let result = run_trim(&ffmpeg, &plan, &cancel_worker, &child_worker, &tx);
        if let Err(err) = result {
            let _ = tx.send(TrimUpdate::Failed(err));
        }
    });
    Ok(TrimJob { rx, cancel, child })
}

fn run_trim(
    ffmpeg: &Path,
    plan: &TrimPlan,
    cancel: &AtomicBool,
    child_slot: &Mutex<Option<Child>>,
    tx: &std::sync::mpsc::Sender<TrimUpdate>,
) -> Result<(), String> {
    if let Some(parent) = plan.output.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let _ = tx.send(TrimUpdate::Note(plan.note.clone()));
    let first = if plan.stream_copy {
        run_once(ffmpeg, &copy_args(plan), plan, cancel, child_slot, tx)
    } else {
        run_once(ffmpeg, &encode_args(plan), plan, cancel, child_slot, tx)
    };
    match first {
        Ok(()) => {
            let _ = tx.send(TrimUpdate::Done(plan.output.clone()));
            Ok(())
        }
        Err(err) if cancel.load(Ordering::Relaxed) => Err(err),
        Err(err) if plan.stream_copy => {
            let _ = std::fs::remove_file(&plan.output);
            let _ = tx.send(TrimUpdate::Note(
                "Stream copy failed. Re-encoding for an exact trim.".to_string(),
            ));
            run_once(ffmpeg, &encode_args(plan), plan, cancel, child_slot, tx)
                .map_err(|encode_err| format!("{err}; re-encode failed: {encode_err}"))?;
            let _ = tx.send(TrimUpdate::Done(plan.output.clone()));
            Ok(())
        }
        Err(err) => {
            let _ = std::fs::remove_file(&plan.output);
            Err(err)
        }
    }
}

fn run_once(
    ffmpeg: &Path,
    args: &[String],
    plan: &TrimPlan,
    cancel: &AtomicBool,
    child_slot: &Mutex<Option<Child>>,
    tx: &std::sync::mpsc::Sender<TrimUpdate>,
) -> Result<(), String> {
    let mut command = Command::new(ffmpeg);
    command.args(args);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|err| format!("could not start ffmpeg: {err}"))?;
    let mut stderr = child.stderr.take();
    {
        let mut slot = child_slot.lock().unwrap_or_else(|err| err.into_inner());
        *slot = Some(child);
    }
    let clip = plan.end.saturating_sub(plan.start);
    let mut error_tail = String::new();
    if let Some(stderr) = stderr.as_mut() {
        let mut reader = std::io::BufReader::new(stderr);
        let mut line = String::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                kill_child(child_slot);
                let _ = std::fs::remove_file(&plan.output);
                return Err("trim cancelled".to_string());
            }
            line.clear();
            let read = std::io::BufRead::read_line(&mut reader, &mut line);
            match read {
                Ok(0) => break,
                Ok(_) => {
                    if let Some(progress) = parse_progress(line.trim(), clip) {
                        let _ = tx.send(TrimUpdate::Progress(progress));
                    } else if !line.trim().is_empty() && !line.starts_with("progress=") {
                        push_tail(&mut error_tail, line.trim());
                    }
                }
                Err(err) => {
                    push_tail(&mut error_tail, &err.to_string());
                    break;
                }
            }
        }
    }
    let status = {
        let mut slot = child_slot.lock().unwrap_or_else(|err| err.into_inner());
        match slot.take() {
            Some(mut child) => child.wait().map_err(|err| err.to_string())?,
            None => return Err("ffmpeg exited before it could be waited on".to_string()),
        }
    };
    if status.success() {
        Ok(())
    } else {
        Err(if error_tail.is_empty() {
            format!("ffmpeg exited with {status}")
        } else {
            error_tail
        })
    }
}

pub fn copy_args(plan: &TrimPlan) -> Vec<String> {
    timed_prefix(plan)
        .into_iter()
        .chain([
            "-map".to_string(),
            "0".to_string(),
            "-c".to_string(),
            "copy".to_string(),
        ])
        .chain([plan.output.display().to_string()])
        .collect()
}

pub fn encode_args(plan: &TrimPlan) -> Vec<String> {
    let ext = media_info::extension(&plan.output)
        .unwrap_or("mp4")
        .to_ascii_lowercase();
    let mut args = timed_prefix(plan);
    if plan.has_video && !is_audio_extension(plan.output.as_path()) {
        args.push("-c:v".to_string());
        if ext == "webm" {
            args.extend([
                "libvpx-vp9".to_string(),
                "-deadline".to_string(),
                "realtime".to_string(),
                "-cpu-used".to_string(),
                "8".to_string(),
            ]);
        } else {
            args.extend([
                "libx264".to_string(),
                "-preset".to_string(),
                "veryfast".to_string(),
                "-crf".to_string(),
                "20".to_string(),
            ]);
        }
    } else {
        args.push("-vn".to_string());
    }
    args.push("-c:a".to_string());
    args.push(audio_encoder(&ext).to_string());
    args.push(plan.output.display().to_string());
    args
}

fn timed_prefix(plan: &TrimPlan) -> Vec<String> {
    vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-loglevel".to_string(),
        "error".to_string(),
        "-progress".to_string(),
        "pipe:2".to_string(),
        "-nostats".to_string(),
        "-ss".to_string(),
        format_seconds(plan.start),
        "-to".to_string(),
        format_seconds(plan.end),
        "-i".to_string(),
        plan.input.display().to_string(),
    ]
}

fn audio_encoder(ext: &str) -> &'static str {
    match ext {
        "mp3" => "libmp3lame",
        "ogg" | "oga" => "libvorbis",
        "opus" => "libopus",
        "flac" => "flac",
        "wav" => "pcm_s16le",
        "webm" => "libopus",
        _ => "aac",
    }
}

fn is_audio_extension(path: &Path) -> bool {
    media_info::extension(path)
        .map(|ext| {
            let ext = ext.to_ascii_lowercase();
            media_info::AUDIO_EXTENSIONS.contains(&ext.as_str())
        })
        .unwrap_or(false)
}

pub fn parse_progress(line: &str, clip: Duration) -> Option<f32> {
    let micros = line
        .strip_prefix("out_time_us=")
        .or_else(|| line.strip_prefix("out_time_ms="))?;
    let micros: u64 = micros.trim().parse().ok()?;
    let clip_us = clip.as_micros().max(1);
    Some((micros as f64 / clip_us as f64).clamp(0.0, 1.0) as f32)
}

fn format_seconds(duration: Duration) -> String {
    format!("{:.3}", duration.as_secs_f64())
}

fn extensions_match(left: &Path, right: &Path) -> bool {
    match (media_info::extension(left), media_info::extension(right)) {
        (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
        _ => false,
    }
}

fn same_target(input: &Path, output: &Path) -> bool {
    if input == output {
        return true;
    }
    match (input.canonicalize(), output.canonicalize()) {
        (Ok(input), Ok(output)) => input == output,
        _ => false,
    }
}

fn push_tail(tail: &mut String, line: &str) {
    if tail.len() > 800 {
        tail.drain(..400);
    }
    tail.push_str(line);
    tail.push('\n');
}

fn kill_child(slot: &Mutex<Option<Child>>) {
    let mut guard = slot.lock().unwrap_or_else(|err| err.into_inner());
    if let Some(mut child) = guard.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_inverted_ranges_and_the_source_path() {
        assert!(validate_range(Duration::from_secs(2), Duration::from_secs(1), None).is_err());
        let input = Path::new("clip.mp4");
        assert!(plan(
            input,
            input,
            Duration::from_secs(1),
            Duration::from_secs(2),
            true,
            MediaKind::Video
        )
        .is_err());
    }

    #[test]
    fn stream_copy_uses_the_source_timestamps() {
        let plan = plan(
            Path::new("clip.mp4"),
            Path::new("clip-trim.mp4"),
            Duration::from_secs(1),
            Duration::from_secs(4),
            true,
            MediaKind::Video,
        )
        .expect("plan");
        let args = copy_args(&plan);
        assert!(args.iter().any(|arg| arg == "copy"));
        assert!(args.iter().any(|arg| arg == "1.000"));
        assert!(args.iter().any(|arg| arg == "4.000"));
    }

    #[test]
    fn different_extension_is_reencoded() {
        let plan = plan(
            Path::new("song.flac"),
            Path::new("song-trim.mp3"),
            Duration::ZERO,
            Duration::from_secs(2),
            true,
            MediaKind::Audio,
        )
        .expect("plan");
        assert!(!plan.stream_copy);
        let args = encode_args(&plan);
        assert!(args.iter().any(|arg| arg == "libmp3lame"));
    }

    #[test]
    fn trims_a_wav_when_ffmpeg_is_installed() {
        let Some(_ffmpeg) = crate::tools::ffmpeg() else {
            return;
        };
        let input = std::env::temp_dir().join("media-trim-source.wav");
        let output = std::env::temp_dir().join("media-trim-result.wav");
        let _ = std::fs::remove_file(&output);
        write_silence(&input);
        let plan = plan(
            &input,
            &output,
            Duration::from_millis(100),
            Duration::from_millis(400),
            true,
            MediaKind::Audio,
        )
        .expect("plan");
        let job = start(plan).expect("start trim");
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let mut saved = false;
        while std::time::Instant::now() < deadline {
            match job.poll() {
                Some(TrimUpdate::Done(path)) => {
                    saved = path.is_file();
                    break;
                }
                Some(TrimUpdate::Failed(err)) => panic!("{err}"),
                _ => std::thread::sleep(Duration::from_millis(30)),
            }
        }
        let _ = std::fs::remove_file(&input);
        let _ = std::fs::remove_file(&output);
        assert!(saved, "trim did not finish");
    }

    fn write_silence(path: &Path) {
        let rate = 8_000_u32;
        let frames = rate;
        let mut data = Vec::with_capacity(44 + frames as usize * 2);
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&(36 + frames * 2).to_le_bytes());
        data.extend_from_slice(b"WAVEfmt ");
        data.extend_from_slice(&16_u32.to_le_bytes());
        data.extend_from_slice(&1_u16.to_le_bytes());
        data.extend_from_slice(&1_u16.to_le_bytes());
        data.extend_from_slice(&rate.to_le_bytes());
        data.extend_from_slice(&(rate * 2).to_le_bytes());
        data.extend_from_slice(&2_u16.to_le_bytes());
        data.extend_from_slice(&16_u16.to_le_bytes());
        data.extend_from_slice(b"data");
        data.extend_from_slice(&(frames * 2).to_le_bytes());
        data.resize(data.len() + frames as usize * 2, 0);
        std::fs::write(path, data).expect("write wav");
    }

    #[test]
    fn progress_is_relative_to_the_clip() {
        let progress =
            parse_progress("out_time_us=1500000", Duration::from_secs(3)).expect("progress");
        assert!((progress - 0.5).abs() < 0.01);
    }
}
