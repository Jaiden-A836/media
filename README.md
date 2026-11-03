# Media

Media is a lightweight terminal player for audio and video. It plays files, shows progress, keeps a short queue, and trims a clip to a new file. It is a player with a few quick edits, not an editor, library, or converter.

## Features

- Play, pause, stop, seek, and change volume or speed.
- Mute, repeat the current file or the queue, and shuffle.
- Open files from the command line, a file browser, or a pasted path.
- Show duration, codecs, and other metadata when the file provides them.
- Draw a simple level meter for audio.
- Draw video frames in the terminal when the terminal and FFmpeg allow it.
- Trim audio or video to a separate file.
- Store settings and the last playback position between launches.

## Platforms

The interface uses [Ratatui](https://github.com/ratatui/ratatui) and [Crossterm](https://github.com/crossterm-rs/crossterm). Audio output uses [cpal](https://github.com/RustAudio/cpal) (CoreAudio on macOS, WASAPI on Windows, ALSA on Linux). Paths and the config directory go through the `dirs` crate.

This repository was built and tested on macOS 15 (arm64) with Rust 1.98. Linux and Windows builds were not run here. The code avoids platform-specific paths except for the Windows `.exe` suffix when looking up FFmpeg.

## Installation

Install a recent stable Rust toolchain from [rustup](https://rustup.rs/).

```bash
cargo install --path .
```

From a clone, `cargo run --release` also works. A real terminal is required. The program exits if stdin is not a TTY.

### Optional: FFmpeg

Audio playback of common royalty-free and MP3/AAC/ALAC files uses [Symphonia](https://github.com/pdeljanov/Symphonia) and does not need FFmpeg. Install FFmpeg, including `ffprobe`, when you want any of these:

- Video frames inside the terminal.
- Opus, AC-3, E-AC-3, or WMA audio.
- Trimming.

macOS (Homebrew):

```bash
brew install ffmpeg
```

Debian or Ubuntu:

```bash
sudo apt install ffmpeg
```

Windows: install a build that puts `ffmpeg.exe` and `ffprobe.exe` on `PATH`, for example from [ffmpeg.org](https://ffmpeg.org/download.html) or `winget install ffmpeg`.

## Usage

```bash
media
media track.flac clip.mp4
```

Press `?` in the player for the shortcut list. `q` quits.

### Keyboard

| Key | Action |
|---|---|
| space | Play or pause |
| s | Stop |
| left / right | Seek 5 seconds |
| shift+arrows, comma, period | Seek 1 second |
| up / down | Volume, or move in the queue when it is focused |
| m | Mute |
| n / p | Next / previous |
| - / = | Playback speed |
| r | Cycle repeat (off, one, all) |
| z | Shuffle |
| o | Open a file |
| t | Trim |
| i | File information |
| l | Show or hide the queue |
| tab | Focus the queue |
| enter | Play the selected queue item |
| d | Remove the selected item |
| c | Clear the queue (asks first) |
| ctrl+up / ctrl+down | Reorder the queue |
| g | Settings |
| ? | Help |
| q | Quit |

In the file browser, `j` and `k` or the arrow keys move, enter opens, backspace goes up, `a` shows every file, and `/` types a path.

### Mouse

Click the progress bar to seek, including a drag. Click the transport buttons. Click or drag the volume bar, or scroll to change volume. Click a queued file to play it. Paste or drop a file path to open it. Dropping a path depends on the terminal sending a paste or a `file://` path.

### Trimming

Press `t`. Set the start and end on the timeline with the mouse or the arrow keys, or type a timestamp (`90`, `1:30`, or `1:02:03`). Space previews the range. Enter exports. The original file is not overwritten. If the destination already exists, the app asks before replacing it.

Stream copy is the default when the output extension matches the source. It keeps the original codecs and cuts near keyframes, so the saved range can be slightly longer than the markers. Re-encoding is used when the extension differs, when stream copy is turned off, or when a copy fails. Re-encoding follows the markers more closely and is slower. The trim screen states which path it will use.

## Supported formats

Recognition is by extension and by what Symphonia or FFmpeg can actually open. An unrecognized or corrupt file stays closed and shows an error.

| Kind | Extensions the browser accepts | Playback |
|---|---|---|
| Audio | mp3, wav, flac, ogg, oga, opus, aac, m4a, aiff, aif, alac | Symphonia for the formats its enabled features cover. Opus and several surround codecs use FFmpeg PCM. |
| Video | mp4, m4v, mkv, webm, mov, avi | Audio may play through Symphonia or FFmpeg. Frames require FFmpeg. |

A WAV decode test and a WAV trim test (when `ffmpeg` is on `PATH`) run in `cargo test`. Other containers were not playback-tested in this environment.

## Terminal video

`auto` draws Unicode half-blocks, which work in ordinary terminals. If the environment looks like Kitty, or like iTerm2, WezTerm, VS Code, mintty, Tabby, or Hyper, `auto` selects that protocol instead. Inside tmux, `auto` stays on half-blocks. Settings can force `halfblocks`, `kitty`, `sixel`, `iterm2`, or `text`. The app does not probe the terminal over stdin; that probe can keep reading keypresses after it times out. Half-blocks need color. `NO_COLOR` or the color setting off skips frame images. If a protocol fails to encode a frame, the app switches to half-blocks.

Without FFmpeg, or with the text backend, video files still play their audio when a decoder is available. Seeking, pause, and the queue keep working. There is no separate mpv window.

Preview frames are scaled to fit inside 480×360 and capped at the configured rate (4–24 fps, default 12). The audio clock is the timing source. If a frame drifts far ahead, FFmpeg is restarted at the current position.

Kitty, Sixel, and iTerm2 selection was implemented through [ratatui-image](https://github.com/benjajaja/ratatui-image). Those protocols were not exercised against a live terminal in this environment. Half-block rendering is the universal fallback.

## Configuration

Settings are written as TOML:

- macOS: `~/Library/Application Support/media/config.toml`
- Linux: `$XDG_CONFIG_HOME/media/config.toml` or `~/.config/media/config.toml`
- Windows: `%APPDATA%\media\config.toml`

`session.toml` in the same directory stores the last file and position. Resume seeks when that same file is opened again, and skips the last two seconds of the file. The queue is not saved.

Open settings with `g`. Left and right change the highlighted value. The trim output folder is stored only by editing `output_dir` in the file; the settings screen shows the current folder.

| Setting | Default |
|---|---|
| Default volume | 80% |
| Default speed | 1.00x (steps from 0.50x to 2.00x) |
| Repeat | off |
| Resume position | on |
| Color | on (`NO_COLOR` still forces plain text) |
| Compact layout | off (also used when the terminal is short) |
| Visualization | on |
| Show queue | on |
| Video renderer | auto |
| Video frame rate | 12 |
| Trim with stream copy | on |
| Trim format | auto (same extension as the source) |
| Trim output folder | same folder as the source |

## Architecture

The UI sends commands to a player. It does not open audio devices or decode frames itself.

- Symphonia demuxes and decodes audio on a background thread.
- cpal plays queued PCM from the device callback.
- Optional FFmpeg produces scaled RGB frames and PCM for codecs Symphonia does not handle.
- FFmpeg also performs trims.
- ratatui-image picks a terminal graphics protocol.

## Known limitations

- Linux and Windows were not executed in this repository's verification.
- Live Kitty, Sixel, and iTerm2 drawing was not verified.
- Stream-copy trims follow keyframes.
- Opus and some video soundtracks need FFmpeg.
- Very small terminals hide the queue and compress the footer.
- Sixel is available only when selected in settings. `auto` does not detect it.
- Playback speed changes how queued audio is consumed. It is not a pitch-preserving time stretch.
- Dropping files works only when the terminal delivers the path as paste text.
