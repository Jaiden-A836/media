//! Audio decoding through Symphonia, with FFmpeg as a fallback.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;

use crate::media_info::{self, MediaInfo};
use crate::tools;

pub struct PcmChunk {
    pub rate: u32,
    pub channels: usize,
    pub samples: Vec<f32>,
}

pub trait PcmSource: Send {
    fn read(&mut self) -> Result<Option<PcmChunk>, String>;
    fn seek(&mut self, position: Duration) -> Result<(), String>;
}

pub fn open_source(
    path: &Path,
    info: &MediaInfo,
    rate: u32,
    channels: usize,
) -> Result<Box<dyn PcmSource>, String> {
    if !media_info::prefers_ffmpeg_audio(info) {
        match SymphoniaSource::open(path) {
            Ok(source) => return Ok(Box::new(source)),
            Err(error) => {
                if tools::ffmpeg().is_none() {
                    return Err(error);
                }
            }
        }
    }
    match FfmpegSource::open(path, rate, channels) {
        Ok(source) => Ok(Box::new(source)),
        Err(error) => Err(error),
    }
}

struct SymphoniaSource {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    samples: Vec<f32>,
}

impl SymphoniaSource {
    fn open(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|err| err.to_string())?;
        let source = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = media_info::extension(path) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                source,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|err| format!("unsupported or unreadable media: {err}"))?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| "no audio stream in this file".to_string())?;
        let track_id = track.id;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .cloned()
            .ok_or_else(|| "missing audio parameters".to_string())?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|err| format!("cannot decode this audio: {err}"))?;
        Ok(Self {
            format,
            decoder,
            track_id,
            samples: Vec::new(),
        })
    }
}

impl PcmSource for SymphoniaSource {
    fn read(&mut self) -> Result<Option<PcmChunk>, String> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(None),
                Err(SymError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(err) => return Err(err.to_string()),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(buffer) => {
                    let rate = buffer.spec().rate();
                    let channels = buffer.spec().channels().count();
                    let count = buffer.samples_interleaved();
                    if channels == 0 || count == 0 {
                        continue;
                    }
                    self.samples.resize(count, 0.0);
                    buffer.copy_to_slice_interleaved(self.samples.as_mut_slice());
                    return Ok(Some(PcmChunk {
                        rate,
                        channels,
                        samples: std::mem::take(&mut self.samples),
                    }));
                }
                Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
                Err(err) => return Err(err.to_string()),
            }
        }
    }

    fn seek(&mut self, position: Duration) -> Result<(), String> {
        let time = Time::try_from_secs_f64(position.as_secs_f64()).unwrap_or(Time::ZERO);
        let accurate = SeekTo::Time {
            time,
            track_id: Some(self.track_id),
        };
        if self.format.seek(SeekMode::Accurate, accurate).is_err() {
            let coarse = SeekTo::Time {
                time,
                track_id: Some(self.track_id),
            };
            self.format
                .seek(SeekMode::Coarse, coarse)
                .map_err(|err| err.to_string())?;
        }
        self.decoder.reset();
        Ok(())
    }
}

struct FfmpegSource {
    ffmpeg: PathBuf,
    path: PathBuf,
    rate: u32,
    channels: usize,
    child: Option<Child>,
    stdout: Option<std::process::ChildStdout>,
    pending: Vec<u8>,
}

impl FfmpegSource {
    fn open(path: &Path, rate: u32, channels: usize) -> Result<Self, String> {
        let ffmpeg = tools::ffmpeg().ok_or_else(|| {
            "this file needs ffmpeg, and ffmpeg was not found on PATH".to_string()
        })?;
        let mut source = Self {
            ffmpeg,
            path: path.to_path_buf(),
            rate: rate.max(1),
            channels: channels.clamp(1, 8),
            child: None,
            stdout: None,
            pending: Vec::new(),
        };
        source.spawn(Duration::ZERO)?;
        Ok(source)
    }

    fn spawn(&mut self, position: Duration) -> Result<(), String> {
        self.stop();
        let mut child = Command::new(&self.ffmpeg)
            .arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .arg("-ss")
            .arg(format!("{:.3}", position.as_secs_f64()))
            .arg("-i")
            .arg(&self.path)
            .arg("-vn")
            .arg("-f")
            .arg("f32le")
            .arg("-ac")
            .arg(self.channels.to_string())
            .arg("-ar")
            .arg(self.rate.to_string())
            .arg("pipe:1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("could not start ffmpeg: {err}"))?;
        self.stdout = child.stdout.take();
        self.child = Some(child);
        self.pending.clear();
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.stdout = None;
    }
}

impl Drop for FfmpegSource {
    fn drop(&mut self) {
        self.stop();
    }
}

impl PcmSource for FfmpegSource {
    fn read(&mut self) -> Result<Option<PcmChunk>, String> {
        let frame_bytes = self.channels * 4;
        let mut incoming = [0_u8; 16 * 1024];
        let read = {
            let Some(stdout) = self.stdout.as_mut() else {
                return Ok(None);
            };
            std::io::Read::read(stdout, &mut incoming).map_err(|err| err.to_string())?
        };
        if read == 0 && self.pending.len() < frame_bytes {
            return Ok(None);
        }
        self.pending.extend_from_slice(&incoming[..read]);
        let usable = self.pending.len() - (self.pending.len() % frame_bytes);
        if usable == 0 {
            return Ok(Some(PcmChunk {
                rate: self.rate,
                channels: self.channels,
                samples: Vec::new(),
            }));
        }
        let bytes: Vec<u8> = self.pending.drain(..usable).collect();
        let mut samples = Vec::with_capacity(usable / 4);
        let (frames, _) = bytes.as_chunks::<4>();
        for frame in frames {
            samples.push(f32::from_le_bytes(*frame));
        }
        Ok(Some(PcmChunk {
            rate: self.rate,
            channels: self.channels,
            samples,
        }))
    }

    fn seek(&mut self, position: Duration) -> Result<(), String> {
        self.spawn(position)
    }
}

#[cfg(test)]
fn read_symphonia_samples(path: &Path, max_samples: usize) -> Result<(u32, Vec<f32>), String> {
    let mut source = SymphoniaSource::open(path)?;
    let mut all = Vec::new();
    let mut rate = 0;
    while all.len() < max_samples {
        match source.read()? {
            Some(chunk) => {
                rate = chunk.rate;
                all.extend(chunk.samples);
            }
            None => break,
        }
    }
    all.truncate(max_samples);
    Ok((rate, all))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_generated_wav() {
        let path = std::env::temp_dir().join("media-sine.wav");
        write_sine(&path, 44_100, 0.2, 440.0);
        let (rate, samples) = read_symphonia_samples(&path, 8_000).expect("decode");
        let _ = std::fs::remove_file(&path);
        assert_eq!(rate, 44_100);
        assert!(samples.iter().any(|sample| sample.abs() > 0.1));
    }

    fn write_sine(path: &Path, rate: u32, seconds: f32, frequency: f32) {
        let frames = (rate as f32 * seconds) as usize;
        let mut data = Vec::with_capacity(44 + frames * 2);
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&(36 + frames as u32 * 2).to_le_bytes());
        data.extend_from_slice(b"WAVEfmt ");
        data.extend_from_slice(&16_u32.to_le_bytes());
        data.extend_from_slice(&1_u16.to_le_bytes());
        data.extend_from_slice(&1_u16.to_le_bytes());
        data.extend_from_slice(&rate.to_le_bytes());
        data.extend_from_slice(&(rate * 2).to_le_bytes());
        data.extend_from_slice(&2_u16.to_le_bytes());
        data.extend_from_slice(&16_u16.to_le_bytes());
        data.extend_from_slice(b"data");
        data.extend_from_slice(&(frames as u32 * 2).to_le_bytes());
        for index in 0..frames {
            let time = index as f32 / rate as f32;
            let sample = (time * frequency * std::f32::consts::TAU).sin();
            data.extend_from_slice(&((sample * i16::MAX as f32) as i16).to_le_bytes());
        }
        std::fs::write(path, data).expect("write wav");
    }
}
