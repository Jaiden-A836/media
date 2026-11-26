//! Audio output. Decoding happens off the UI thread; the device callback only mixes queued PCM.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, Stream};

use crate::decode::{self, PcmChunk, PcmSource};
use crate::media_info::{MediaInfo, MediaKind};

pub const BARS: usize = 36;

#[derive(Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub rgb: std::sync::Arc<[u8]>,
    pub seq: u64,
}

pub struct Shared {
    pub paused: AtomicBool,
    pub volume: AtomicU32,
    pub muted: AtomicBool,
    pub speed: AtomicU32,
    pub position_ms: AtomicU64,
    pub duration_ms: AtomicU64,
    pub loaded: AtomicBool,
    pub ended: AtomicBool,
    pub seeking: AtomicBool,
    pub viz: AtomicBool,
    /// Largest picture the stage can show, in pixels: width in the high 32 bits, height in the low.
    pub video_box: AtomicU64,
    pub device_channels: usize,
    pub device_rate: u32,
    queue: Mutex<SampleQueue>,
    peaks: Mutex<[f32; BARS]>,
    peak_index: AtomicUsize,
    played_frames: AtomicU64,
    origin_ms: AtomicU64,
    pub frame: Mutex<Option<VideoFrame>>,
    pub error: Mutex<Option<String>>,
    pub note: Mutex<String>,
}

struct SampleQueue {
    data: VecDeque<f32>,
    carry: f32,
    held: Vec<f32>,
}

struct LoadRequest {
    path: PathBuf,
    info: MediaInfo,
    start: Duration,
}

enum AudioCmd {
    Load(Box<LoadRequest>),
    Seek(Duration),
    Stop,
    Shutdown,
}

struct Session {
    active: Option<Box<dyn PcmSource>>,
    timer: Option<Timer>,
    converter: Converter,
    source_done: bool,
    signaled: bool,
    kind: MediaKind,
}

pub struct Engine {
    pub shared: Arc<Shared>,
    tx: Sender<AudioCmd>,
    join: Option<JoinHandle<()>>,
    stream: Option<Stream>,
}

impl Engine {
    pub fn start(volume: f32, speed: f32) -> Self {
        let (shared, stream, device_error) = match open_device(volume, speed) {
            Ok(opened) => (opened.shared, Some(opened.stream), None),
            Err(err) => {
                let shared = Arc::new(Shared::new(2, 48_000, volume, speed));
                set_error(&shared, &err);
                (shared, None, Some(err))
            }
        };
        let (tx, rx) = mpsc::channel();
        let thread_shared = Arc::clone(&shared);
        let join = std::thread::Builder::new()
            .name("media-audio".to_string())
            .spawn(move || audio_loop(rx, thread_shared))
            .ok();
        if join.is_none() {
            set_error(&shared, "could not start the audio thread");
        }
        if let Some(err) = device_error {
            set_error(&shared, &err);
        }
        Self {
            shared,
            tx,
            join,
            stream,
        }
    }

    pub fn load(&self, info: MediaInfo, start: Duration) {
        let path = info.path.clone();
        let _ = self
            .tx
            .send(AudioCmd::Load(Box::new(LoadRequest { path, info, start })));
    }

    pub fn seek(&self, position: Duration) {
        let _ = self.tx.send(AudioCmd::Seek(position));
    }

    pub fn stop(&self) {
        let _ = self.tx.send(AudioCmd::Stop);
    }

    pub fn peaks(&self) -> [f32; BARS] {
        *self
            .shared
            .peaks
            .lock()
            .unwrap_or_else(|err| err.into_inner())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(AudioCmd::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
        self.stream.take();
    }
}

struct Opened {
    shared: Arc<Shared>,
    stream: Stream,
}

impl Shared {
    fn new(channels: usize, rate: u32, volume: f32, speed: f32) -> Self {
        Self {
            paused: AtomicBool::new(true),
            volume: AtomicU32::new(volume.clamp(0.0, 1.0).to_bits()),
            muted: AtomicBool::new(false),
            speed: AtomicU32::new(speed.clamp(0.25, 2.0).to_bits()),
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            loaded: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            seeking: AtomicBool::new(false),
            viz: AtomicBool::new(true),
            video_box: AtomicU64::new(0),
            device_channels: channels.max(1),
            device_rate: rate.max(1),
            queue: Mutex::new(SampleQueue {
                data: VecDeque::new(),
                carry: 0.0,
                held: Vec::new(),
            }),
            peaks: Mutex::new([0.0; BARS]),
            peak_index: AtomicUsize::new(0),
            played_frames: AtomicU64::new(0),
            origin_ms: AtomicU64::new(0),
            frame: Mutex::new(None),
            error: Mutex::new(None),
            note: Mutex::new(String::new()),
        }
    }
}

fn open_device(volume: f32, speed: f32) -> Result<Opened, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no audio output device is available".to_string())?;
    let config = device
        .default_output_config()
        .map_err(|err| err.to_string())?;
    let channels = config.channels() as usize;
    let rate = config.sample_rate();
    let shared = Arc::new(Shared::new(channels, rate, volume, speed));
    let stream = build_stream(&device, &config, Arc::clone(&shared))?;
    stream.play().map_err(|err| err.to_string())?;
    Ok(Opened { shared, stream })
}

fn build_stream(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    shared: Arc<Shared>,
) -> Result<Stream, String> {
    let stream_config = config.config();
    let format = config.sample_format();
    match format {
        SampleFormat::F32 => stream_of::<f32>(device, &stream_config, shared),
        SampleFormat::I16 => stream_of::<i16>(device, &stream_config, shared),
        SampleFormat::U16 => stream_of::<u16>(device, &stream_config, shared),
        SampleFormat::I32 => stream_of::<i32>(device, &stream_config, shared),
        SampleFormat::F64 => stream_of::<f64>(device, &stream_config, shared),
        SampleFormat::U8 => stream_of::<u8>(device, &stream_config, shared),
        SampleFormat::I8 => stream_of::<i8>(device, &stream_config, shared),
        other => Err(format!(
            "audio device sample format {other} is not supported"
        )),
    }
}

fn stream_of<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Shared>,
) -> Result<Stream, String>
where
    T: Sample + SizedSample + FromSample<f32> + Send + 'static,
{
    let shared_error = Arc::clone(&shared);
    device
        .build_output_stream(
            *config,
            move |data: &mut [T], _| fill(data, &shared),
            move |err| set_error(&shared_error, &err.to_string()),
            None,
        )
        .map_err(|err| err.to_string())
}

fn fill<T>(data: &mut [T], shared: &Shared)
where
    T: Sample + FromSample<f32>,
{
    let channels = shared.device_channels.max(1);
    if shared.seeking.load(Ordering::Relaxed) {
        silence(data);
        return;
    }
    let paused = shared.paused.load(Ordering::Relaxed);
    let volume = if shared.muted.load(Ordering::Relaxed) {
        0.0
    } else {
        f32::from_bits(shared.volume.load(Ordering::Relaxed))
    };
    let speed = f32::from_bits(shared.speed.load(Ordering::Relaxed)).clamp(0.25, 2.0);
    let mut queue = shared.queue.lock().unwrap_or_else(|err| err.into_inner());
    let mut peak = 0.0_f32;
    let mut consumed = 0_u64;
    for frame in data.chunks_mut(channels) {
        if paused {
            for sample in frame.iter_mut() {
                *sample = T::from_sample(0.0);
            }
            continue;
        }
        queue.carry += speed;
        while queue.carry >= 1.0 {
            if queue.data.len() < channels {
                queue.carry = queue.carry.min(1.0);
                break;
            }
            queue.held.clear();
            for _ in 0..channels {
                if let Some(sample) = queue.data.pop_front() {
                    queue.held.push(sample);
                }
            }
            queue.carry -= 1.0;
            consumed += 1;
        }
        if queue.held.len() != channels {
            for sample in frame.iter_mut() {
                *sample = T::from_sample(0.0);
            }
            continue;
        }
        for (dest, source) in frame.iter_mut().zip(queue.held.iter()) {
            let value = (source * volume).clamp(-1.0, 1.0);
            peak = peak.max(value.abs());
            *dest = T::from_sample(value);
        }
    }
    if consumed > 0 {
        let played = shared.played_frames.fetch_add(consumed, Ordering::Relaxed) + consumed;
        let origin = shared.origin_ms.load(Ordering::Relaxed);
        let ms = origin + played.saturating_mul(1000) / shared.device_rate.max(1) as u64;
        shared.position_ms.store(ms, Ordering::Relaxed);
    }
    drop(queue);
    if shared.viz.load(Ordering::Relaxed) && peak > 0.0 {
        let mut peaks = shared.peaks.lock().unwrap_or_else(|err| err.into_inner());
        let index = shared.peak_index.fetch_add(1, Ordering::Relaxed) % BARS;
        peaks[index] = peak;
    }
}

fn silence<T: Sample + FromSample<f32>>(data: &mut [T]) {
    for sample in data {
        *sample = T::from_sample(0.0);
    }
}

fn audio_loop(rx: Receiver<AudioCmd>, shared: Arc<Shared>) {
    let mut session = Session {
        active: None,
        timer: None,
        converter: Converter::new(shared.device_rate, shared.device_channels),
        source_done: false,
        signaled: false,
        kind: MediaKind::Unknown,
    };
    loop {
        let command = if session.active.is_none() && session.timer.is_none() {
            match rx.recv() {
                Ok(command) => Some(command),
                Err(_) => break,
            }
        } else {
            rx.recv_timeout(Duration::from_millis(8)).ok()
        };
        if let Some(command) = command {
            if !handle_command(command, &shared, &mut session) {
                break;
            }
        }
        while let Ok(command) = rx.try_recv() {
            if !handle_command(command, &shared, &mut session) {
                return;
            }
        }

        if let Some(clock) = session.timer.as_mut() {
            clock.tick(&shared, &mut session.signaled);
            continue;
        }

        let Some(source) = session.active.as_mut() else {
            continue;
        };
        if session.source_done {
            maybe_finish(&shared, &mut session.signaled);
            continue;
        }
        let queued = shared
            .queue
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .data
            .len();
        let capacity = shared.device_rate as usize * shared.device_channels;
        if queued > capacity {
            continue;
        }
        match source.read() {
            Ok(Some(chunk)) if chunk.samples.is_empty() => {}
            Ok(Some(chunk)) => push_chunk(&shared, &mut session.converter, chunk),
            Ok(None) => {
                session.source_done = true;
                maybe_finish(&shared, &mut session.signaled);
            }
            Err(err) => {
                if session.kind == MediaKind::Video {
                    session.active = None;
                    session.timer = Some(Timer::new(Duration::from_millis(
                        shared.position_ms.load(Ordering::Relaxed),
                    )));
                    set_note(
                        &shared,
                        "Audio decode failed. Video timing is using a clock.",
                    );
                    set_error(&shared, &err);
                } else {
                    set_error(&shared, &err);
                    stop_playback(&shared, &mut session);
                }
            }
        }
    }
}

fn handle_command(command: AudioCmd, shared: &Shared, session: &mut Session) -> bool {
    match command {
        AudioCmd::Shutdown => {
            stop_playback(shared, session);
            false
        }
        AudioCmd::Stop => {
            stop_playback(shared, session);
            true
        }
        AudioCmd::Seek(position) => {
            apply_seek(shared, session, position);
            session.source_done = false;
            session.signaled = false;
            true
        }
        AudioCmd::Load(request) => {
            stop_playback(shared, session);
            session.kind = request.info.kind;
            let duration_ms = request
                .info
                .duration
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or(0);
            shared.duration_ms.store(duration_ms, Ordering::Relaxed);
            clear_error(shared);
            match decode::open_source(
                &request.path,
                &request.info,
                shared.device_rate,
                shared.device_channels,
            ) {
                Ok(mut source) => {
                    if !request.start.is_zero() {
                        if let Err(err) = source.seek(request.start) {
                            set_error(shared, &err);
                        }
                    }
                    session.active = Some(source);
                    arm(shared, request.start);
                }
                Err(err) if request.info.kind == MediaKind::Video => {
                    session.timer = Some(Timer::new(request.start));
                    arm(shared, request.start);
                    set_note(
                        shared,
                        &format!("Playing video without an audio decoder ({err})."),
                    );
                }
                Err(err) => set_error(shared, &err),
            }
            true
        }
    }
}

fn apply_seek(shared: &Shared, session: &mut Session, position: Duration) {
    shared.seeking.store(true, Ordering::Relaxed);
    {
        let mut queue = shared.queue.lock().unwrap_or_else(|err| err.into_inner());
        queue.data.clear();
        queue.carry = 0.0;
        queue.held.clear();
    }
    session.converter.reset();
    shared
        .origin_ms
        .store(position.as_millis() as u64, Ordering::Relaxed);
    shared.played_frames.store(0, Ordering::Relaxed);
    shared
        .position_ms
        .store(position.as_millis() as u64, Ordering::Relaxed);
    shared.ended.store(false, Ordering::Relaxed);
    if let Some(source) = session.active.as_mut() {
        if let Err(err) = source.seek(position) {
            set_error(shared, &err);
        }
    }
    if let Some(clock) = session.timer.as_mut() {
        clock.seek(position);
    }
    shared.seeking.store(false, Ordering::Relaxed);
}

fn arm(shared: &Shared, start: Duration) {
    shared
        .origin_ms
        .store(start.as_millis() as u64, Ordering::Relaxed);
    shared.played_frames.store(0, Ordering::Relaxed);
    shared
        .position_ms
        .store(start.as_millis() as u64, Ordering::Relaxed);
    shared.loaded.store(true, Ordering::Relaxed);
    shared.paused.store(false, Ordering::Relaxed);
    shared.ended.store(false, Ordering::Relaxed);
}

fn stop_playback(shared: &Shared, session: &mut Session) {
    session.active = None;
    session.timer = None;
    session.source_done = false;
    session.signaled = false;
    session.converter.reset();
    let mut queue = shared.queue.lock().unwrap_or_else(|err| err.into_inner());
    queue.data.clear();
    queue.carry = 0.0;
    queue.held.clear();
    drop(queue);
    shared.loaded.store(false, Ordering::Relaxed);
    shared.paused.store(true, Ordering::Relaxed);
    shared.position_ms.store(0, Ordering::Relaxed);
    shared.duration_ms.store(0, Ordering::Relaxed);
    shared.ended.store(false, Ordering::Relaxed);
    *shared.frame.lock().unwrap_or_else(|err| err.into_inner()) = None;
}

fn push_chunk(shared: &Shared, converter: &mut Converter, chunk: PcmChunk) {
    converter.push(&chunk);
    let mut frame = vec![0.0; shared.device_channels];
    let mut queue = shared.queue.lock().unwrap_or_else(|err| err.into_inner());
    while converter.pull_into(&mut frame) {
        queue.data.extend(frame.iter().copied());
    }
}

fn maybe_finish(shared: &Shared, signaled: &mut bool) {
    if *signaled || shared.paused.load(Ordering::Relaxed) {
        return;
    }
    let empty = shared
        .queue
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .data
        .is_empty();
    if empty {
        *signaled = true;
        shared.ended.store(true, Ordering::Relaxed);
    }
}

struct Timer {
    origin: Duration,
    started: Instant,
    running: bool,
}

impl Timer {
    fn new(origin: Duration) -> Self {
        Self {
            origin,
            started: Instant::now(),
            running: true,
        }
    }

    fn seek(&mut self, position: Duration) {
        self.origin = position;
        self.started = Instant::now();
    }

    fn tick(&mut self, shared: &Shared, signaled: &mut bool) {
        let paused = shared.paused.load(Ordering::Relaxed);
        if paused && self.running {
            self.origin = Duration::from_millis(shared.position_ms.load(Ordering::Relaxed));
            self.running = false;
        } else if !paused && !self.running {
            self.started = Instant::now();
            self.running = true;
        }
        if self.running {
            let speed = f32::from_bits(shared.speed.load(Ordering::Relaxed)).clamp(0.25, 2.0);
            let elapsed = self.started.elapsed().mul_f32(speed);
            let position = self.origin.saturating_add(elapsed);
            shared
                .position_ms
                .store(position.as_millis() as u64, Ordering::Relaxed);
            let duration = shared.duration_ms.load(Ordering::Relaxed);
            if duration > 0 && position.as_millis() as u64 >= duration && !*signaled {
                *signaled = true;
                shared.ended.store(true, Ordering::Relaxed);
            }
        }
    }
}

struct Converter {
    src_rate: u32,
    dst_rate: u32,
    src_ch: usize,
    pos: f64,
    frames: VecDeque<f32>,
}

impl Converter {
    fn new(dst_rate: u32, dst_ch: usize) -> Self {
        Self {
            src_rate: dst_rate,
            dst_rate,
            src_ch: dst_ch,
            pos: 0.0,
            frames: VecDeque::new(),
        }
    }

    fn reset(&mut self) {
        self.frames.clear();
        self.pos = 0.0;
    }

    fn push(&mut self, chunk: &PcmChunk) {
        if chunk.rate == 0 || chunk.channels == 0 || chunk.samples.is_empty() {
            return;
        }
        if self.src_rate != chunk.rate || self.src_ch != chunk.channels {
            self.reset();
            self.src_rate = chunk.rate;
            self.src_ch = chunk.channels;
        }
        self.frames.extend(chunk.samples.iter().copied());
    }

    fn pull_into(&mut self, out: &mut [f32]) -> bool {
        let src_ch = self.src_ch;
        let dst_ch = out.len();
        if src_ch == 0 || dst_ch == 0 || self.src_rate == 0 || self.dst_rate == 0 {
            return false;
        }
        let step = self.src_rate as f64 / self.dst_rate as f64;
        if !step.is_finite() || step <= 0.0 {
            return false;
        }
        while self.pos >= 1.0 {
            if self.frames.len() < src_ch {
                return false;
            }
            for _ in 0..src_ch {
                self.frames.pop_front();
            }
            self.pos -= 1.0;
        }
        if self.frames.len() < src_ch * 2 {
            return false;
        }
        let frac = self.pos as f32;
        if dst_ch == 1 && src_ch >= 2 {
            let left = 0.5 * (self.frames[0] + self.frames[1]);
            let right = 0.5 * (self.frames[src_ch] + self.frames[src_ch + 1]);
            out[0] = left + (right - left) * frac;
        } else {
            for (channel, sample) in out.iter_mut().enumerate() {
                let source = if src_ch == 1 {
                    0
                } else {
                    channel.min(src_ch - 1)
                };
                let first = self.frames[source];
                let second = self.frames[src_ch + source];
                *sample = first + (second - first) * frac;
            }
        }
        self.pos += step;
        true
    }
}

fn set_error(shared: &Shared, message: &str) {
    *shared.error.lock().unwrap_or_else(|err| err.into_inner()) = Some(message.to_string());
}

fn clear_error(shared: &Shared) {
    *shared.error.lock().unwrap_or_else(|err| err.into_inner()) = None;
}

fn set_note(shared: &Shared, message: &str) {
    *shared.note.lock().unwrap_or_else(|err| err.into_inner()) = message.to_string();
}

pub fn load_f32(value: &AtomicU32) -> f32 {
    f32::from_bits(value.load(Ordering::Relaxed))
}

pub fn store_f32(slot: &AtomicU32, value: f32) {
    slot.store(value.to_bits(), Ordering::Relaxed);
}
