//! File identity, container metadata, and codec details.

use std::path::{Path, PathBuf};
use std::time::Duration;

use symphonia::core::codecs::audio::well_known as audio_codec;
use symphonia::core::codecs::audio::AudioCodecId;
use symphonia::core::codecs::video::well_known as video_codec;
use symphonia::core::codecs::video::VideoCodecId;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTag};
use symphonia::core::units::Time;

use crate::timeutil::format_bytes;
use crate::tools;

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "wav", "flac", "ogg", "oga", "opus", "aac", "m4a", "aiff", "aif", "alac",
];
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "m4v", "mkv", "webm", "mov", "avi"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Audio,
    Video,
    Unknown,
}

impl MediaKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Unknown => "media",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MediaInfo {
    pub path: PathBuf,
    pub filename: String,
    pub kind: MediaKind,
    pub format: Option<String>,
    pub duration: Option<Duration>,
    pub size_bytes: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub frame_rate: Option<f32>,
    pub audio_codec: Option<String>,
    pub video_codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

impl MediaInfo {
    pub fn from_path(path: &Path) -> Self {
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let kind = kind_from_extension(path);
        Self {
            path: path.to_path_buf(),
            filename,
            kind,
            format: extension(path).map(|ext| ext.to_ascii_uppercase()),
            duration: None,
            size_bytes: std::fs::metadata(path).ok().map(|meta| meta.len()),
            width: None,
            height: None,
            frame_rate: None,
            audio_codec: None,
            video_codec: None,
            sample_rate: None,
            channels: None,
            title: None,
            artist: None,
            album: None,
        }
    }

    pub fn display_title(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.filename)
    }

    pub fn rows(&self) -> Vec<(String, String)> {
        let mut rows = Vec::new();
        rows.push(("File".to_string(), self.filename.clone()));
        if let Some(format) = &self.format {
            rows.push(("Format".to_string(), format.clone()));
        }
        if let Some(duration) = self.duration {
            rows.push((
                "Duration".to_string(),
                crate::timeutil::format_timestamp(duration),
            ));
        }
        if let Some(size) = self.size_bytes {
            rows.push(("Size".to_string(), format_bytes(size)));
        }
        if let (Some(width), Some(height)) = (self.width, self.height) {
            rows.push(("Resolution".to_string(), format!("{width}x{height}")));
        }
        if let Some(rate) = self.frame_rate {
            rows.push(("Frame rate".to_string(), format!("{rate:.2} fps")));
        }
        if let Some(codec) = &self.video_codec {
            rows.push(("Video".to_string(), codec.clone()));
        }
        if let Some(codec) = &self.audio_codec {
            rows.push(("Audio".to_string(), codec.clone()));
        }
        if let Some(rate) = self.sample_rate {
            rows.push(("Sample rate".to_string(), format!("{rate} Hz")));
        }
        if let Some(channels) = self.channels {
            rows.push(("Channels".to_string(), channels.to_string()));
        }
        if let Some(artist) = &self.artist {
            rows.push(("Artist".to_string(), artist.clone()));
        }
        if let Some(album) = &self.album {
            rows.push(("Album".to_string(), album.clone()));
        }
        rows
    }
}

pub fn extension(path: &Path) -> Option<&str> {
    path.extension().and_then(|ext| ext.to_str())
}

pub fn is_media_extension(path: &Path) -> bool {
    extension(path)
        .map(|ext| {
            let ext = ext.to_ascii_lowercase();
            AUDIO_EXTENSIONS.contains(&ext.as_str()) || VIDEO_EXTENSIONS.contains(&ext.as_str())
        })
        .unwrap_or(false)
}

pub fn kind_from_extension(path: &Path) -> MediaKind {
    match extension(path).map(|ext| ext.to_ascii_lowercase()) {
        Some(ext) if VIDEO_EXTENSIONS.contains(&ext.as_str()) => MediaKind::Video,
        Some(ext) if AUDIO_EXTENSIONS.contains(&ext.as_str()) => MediaKind::Audio,
        _ => MediaKind::Unknown,
    }
}

pub fn probe(path: &Path) -> Result<MediaInfo, String> {
    if !path.is_file() {
        return Err(format!("file not found: {}", path.display()));
    }
    let mut info = MediaInfo::from_path(path);
    let symphonia_error = enrich_symphonia(&mut info).err();
    let ffprobe_ok = tools::ffprobe()
        .map(|tool| enrich_ffprobe(&mut info, &tool))
        .unwrap_or(false);
    if info.audio_codec.is_none() && info.video_codec.is_none() && !ffprobe_ok {
        if let Some(error) = symphonia_error {
            if !is_media_extension(path) {
                return Err(error);
            }
        }
    }
    if info.kind == MediaKind::Unknown {
        info.kind = if info.video_codec.is_some() || info.width.is_some() {
            MediaKind::Video
        } else if info.audio_codec.is_some() {
            MediaKind::Audio
        } else {
            MediaKind::Unknown
        };
    }
    if info.video_codec.is_none() && info.width.is_none() && info.kind == MediaKind::Video {
        // Extension says video, but no video stream was found. Keep the extension hint.
    } else if info.width.is_some() || info.video_codec.is_some() {
        info.kind = MediaKind::Video;
    } else if info.audio_codec.is_some() && !matches_video_extension(path) {
        info.kind = MediaKind::Audio;
    }
    Ok(info)
}

fn matches_video_extension(path: &Path) -> bool {
    extension(path)
        .map(|ext| VIDEO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn enrich_symphonia(info: &mut MediaInfo) -> Result<(), String> {
    let file = std::fs::File::open(&info.path).map_err(|err| err.to_string())?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = extension(&info.path) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|err| format!("unsupported or unreadable media: {err}"))?;

    if let Some(revision) = format.metadata().skip_to_latest() {
        apply_tags(&revision.media.tags, info);
    }

    let media = format.media_info();
    if info.duration.is_none() {
        if let (Some(time_base), Some(duration)) = (media.time_base, media.duration) {
            info.duration = time_base.calc_duration(duration).map(time_to_std);
        }
    }

    for track in format.tracks() {
        let Some(params) = track.codec_params.as_ref() else {
            continue;
        };
        match track_type(params) {
            Some(TrackType::Audio) => {
                if let Some(audio) = params.audio() {
                    info.audio_codec = Some(audio_codec_name(audio.codec));
                    info.sample_rate = info.sample_rate.or(audio.sample_rate);
                    info.channels = info.channels.or(audio
                        .channels
                        .as_ref()
                        .map(|channels| channels.count() as u16));
                }
                if info.duration.is_none() {
                    info.duration = track_duration(track);
                }
            }
            Some(TrackType::Video) => {
                if let Some(video) = params.video() {
                    info.video_codec = Some(video_codec_name(video.codec));
                    info.width = info.width.or(video.width.map(u32::from));
                    info.height = info.height.or(video.height.map(u32::from));
                }
                info.kind = MediaKind::Video;
            }
            _ => {}
        }
    }
    Ok(())
}

fn track_type(params: &symphonia::core::codecs::CodecParameters) -> Option<TrackType> {
    if params.audio().is_some() {
        Some(TrackType::Audio)
    } else if params.video().is_some() {
        Some(TrackType::Video)
    } else {
        None
    }
}

fn track_duration(track: &symphonia::core::formats::Track) -> Option<Duration> {
    let time_base = track.time_base?;
    let duration = track.duration?;
    time_base.calc_duration(duration).map(time_to_std)
}

fn time_to_std(time: Time) -> Duration {
    let seconds = time.as_secs_f64();
    if seconds <= 0.0 {
        Duration::ZERO
    } else {
        Duration::from_secs_f64(seconds)
    }
}

fn apply_tags(tags: &[symphonia::core::meta::Tag], info: &mut MediaInfo) {
    for tag in tags {
        match &tag.std {
            Some(StandardTag::TrackTitle(value)) => info.title = Some(value.to_string()),
            Some(StandardTag::Artist(value)) | Some(StandardTag::AlbumArtist(value)) => {
                if info.artist.is_none() {
                    info.artist = Some(value.to_string());
                }
            }
            Some(StandardTag::Album(value)) => info.album = Some(value.to_string()),
            _ => apply_raw_tag(&tag.raw.key, &tag.raw.value.to_string(), info),
        }
    }
}

fn apply_raw_tag(key: &str, value: &str, info: &mut MediaInfo) {
    if value.trim().is_empty() {
        return;
    }
    match key.to_ascii_lowercase().as_str() {
        "title" | "tit2" if info.title.is_none() => info.title = Some(value.to_string()),
        "artist" | "tpe1" if info.artist.is_none() => info.artist = Some(value.to_string()),
        "album" | "talb" if info.album.is_none() => info.album = Some(value.to_string()),
        _ => {}
    }
}

fn enrich_ffprobe(info: &mut MediaInfo, ffprobe: &Path) -> bool {
    let output = std::process::Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(&info.path)
        .output();
    let Ok(output) = output else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return false;
    };
    if let Some(format) = value.get("format") {
        if let Some(name) = json_str(format, "format_name") {
            info.format = Some(name);
        }
        if info.duration.is_none() {
            info.duration = json_str(format, "duration").and_then(|text| {
                text.parse::<f64>()
                    .ok()
                    .filter(|seconds| *seconds >= 0.0)
                    .map(Duration::from_secs_f64)
            });
        }
        if let Some(tags) = format.get("tags").and_then(serde_json::Value::as_object) {
            apply_json_tags(tags, info);
        }
    }
    let Some(streams) = value.get("streams").and_then(serde_json::Value::as_array) else {
        return true;
    };
    for stream in streams {
        match json_str(stream, "codec_type").as_deref() {
            Some("audio") => {
                info.audio_codec = info.audio_codec.clone().or(json_str(stream, "codec_name"));
                info.sample_rate = info
                    .sample_rate
                    .or(json_str(stream, "sample_rate").and_then(|text| text.parse().ok()));
                info.channels = info.channels.or(stream
                    .get("channels")
                    .and_then(serde_json::Value::as_u64)
                    .map(|n| n as u16));
            }
            Some("video") => {
                info.kind = MediaKind::Video;
                info.video_codec = json_str(stream, "codec_name").or(info.video_codec.clone());
                info.width = info.width.or(stream
                    .get("width")
                    .and_then(serde_json::Value::as_u64)
                    .map(|n| n as u32));
                info.height = info.height.or(stream
                    .get("height")
                    .and_then(serde_json::Value::as_u64)
                    .map(|n| n as u32));
                info.frame_rate = info.frame_rate.or(json_str(stream, "avg_frame_rate")
                    .as_deref()
                    .and_then(parse_rate));
            }
            _ => {}
        }
    }
    true
}

fn apply_json_tags(tags: &serde_json::Map<String, serde_json::Value>, info: &mut MediaInfo) {
    for (key, value) in tags {
        let Some(text) = value.as_str() else {
            continue;
        };
        apply_raw_tag(key, text, info);
    }
}

fn json_str(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

fn parse_rate(text: &str) -> Option<f32> {
    let (numer, denom) = text.split_once('/')?;
    let numer: f32 = numer.parse().ok()?;
    let denom: f32 = denom.parse().ok()?;
    if denom == 0.0 {
        return None;
    }
    let rate = numer / denom;
    (1.0..=240.0).contains(&rate).then_some(rate)
}

pub fn audio_codec_name(id: AudioCodecId) -> String {
    use audio_codec::*;
    if id == CODEC_ID_MP3 {
        "mp3"
    } else if id == CODEC_ID_AAC {
        "aac"
    } else if id == CODEC_ID_FLAC {
        "flac"
    } else if id == CODEC_ID_VORBIS {
        "vorbis"
    } else if id == CODEC_ID_OPUS {
        "opus"
    } else if id == CODEC_ID_ALAC {
        "alac"
    } else if id == CODEC_ID_MP1 {
        "mp1"
    } else if id == CODEC_ID_MP2 {
        "mp2"
    } else if id == CODEC_ID_AC3 {
        "ac3"
    } else if id == CODEC_ID_EAC3 {
        "eac3"
    } else if matches_pcm(id) {
        "pcm"
    } else {
        "audio"
    }
    .to_string()
}

fn matches_pcm(id: AudioCodecId) -> bool {
    use audio_codec::*;
    [
        CODEC_ID_PCM_S32LE,
        CODEC_ID_PCM_S16LE,
        CODEC_ID_PCM_S16BE,
        CODEC_ID_PCM_U8,
        CODEC_ID_PCM_F32LE,
        CODEC_ID_PCM_F32BE,
        CODEC_ID_PCM_ALAW,
        CODEC_ID_PCM_MULAW,
    ]
    .contains(&id)
}

pub fn video_codec_name(id: VideoCodecId) -> String {
    use video_codec::*;
    if id == CODEC_ID_H264 {
        "h264"
    } else if id == CODEC_ID_HEVC {
        "hevc"
    } else if id == CODEC_ID_VP8 {
        "vp8"
    } else if id == CODEC_ID_VP9 {
        "vp9"
    } else if id == CODEC_ID_AV1 {
        "av1"
    } else if id == CODEC_ID_MPEG4 {
        "mpeg4"
    } else if id == CODEC_ID_THEORA {
        "theora"
    } else {
        "video"
    }
    .to_string()
}

pub fn prefers_ffmpeg_audio(info: &MediaInfo) -> bool {
    matches!(
        info.audio_codec.as_deref(),
        Some("opus" | "ac3" | "eac3" | "wmav2")
    )
}

pub fn drop_paths(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(drop_path)
        .filter(|path| path.is_file())
        .collect()
}

fn drop_path(line: &str) -> Option<PathBuf> {
    let trimmed = line.trim().trim_matches(|ch| ch == '"' || ch == '\'');
    if trimmed.is_empty() {
        return None;
    }
    let without_scheme = trimmed.strip_prefix("file://").unwrap_or(trimmed);
    let decoded = percent_decode(without_scheme);
    let path = PathBuf::from(decoded);
    if path.is_file() {
        Some(path)
    } else {
        None
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(
                std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or(""),
                16,
            ) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_extensions() {
        assert_eq!(kind_from_extension(Path::new("song.mp3")), MediaKind::Audio);
        assert_eq!(kind_from_extension(Path::new("clip.MKV")), MediaKind::Video);
        assert!(!is_media_extension(Path::new("notes.txt")));
    }

    #[test]
    fn parses_frame_rates() {
        assert_eq!(
            parse_rate("30000/1001").map(|rate| rate.round()),
            Some(30.0)
        );
        assert_eq!(parse_rate("0/1"), None);
    }

    #[test]
    fn decodes_dropped_paths() {
        let file = std::env::temp_dir().join("media-drop-test.txt");
        std::fs::write(&file, b"x").expect("write");
        let text = format!("file://{}", file.display());
        let found = drop_paths(&text);
        let _ = std::fs::remove_file(&file);
        assert_eq!(found.len(), 1);
    }
}
