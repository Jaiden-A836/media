//! Player, queue, trim, settings, and help layouts.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;
use ratatui_image::{picker::ProtocolType, Resize, StatefulImage};

use crate::app::{App, Focus, Hits, Overlay, TrimFocus, TrimUi};
use crate::input::{self, Action};
use crate::player::PlaybackState;
use crate::settings::SettingItem;
use crate::timeutil::format_timestamp;
use crate::ui::theme::Theme;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let theme = Theme::new(app.color);
    let area = frame.area();
    frame.render_widget(Block::default().style(theme.base()), area);
    app.hits = Hits::default();
    draw_player(frame, app, area, &theme);
    if app.overlay != Overlay::None || app.confirm.is_some() {
        forge_ui::dim_backdrop(frame, area);
    }
    match app.overlay {
        Overlay::Help => draw_help(frame, area, &theme),
        Overlay::Settings => draw_settings(frame, app, area, &theme),
        Overlay::Browser => draw_browser(frame, app, area, &theme),
        Overlay::Trim => draw_trim(frame, app, area, &theme),
        Overlay::None => {}
    }
    if app.confirm.is_some() {
        draw_confirm(frame, app, area, &theme);
    }
}

fn draw_player(frame: &mut Frame, app: &mut App, area: Rect, theme: &Theme) {
    let compact = app.settings.compact || area.height < 22;
    let footer = if area.height < 14 {
        5
    } else if compact {
        6
    } else {
        7
    };
    let header = if compact { 2 } else { 3 };
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(header),
        Constraint::Min(3),
        Constraint::Length(footer),
    ])
    .areas(area);
    draw_header(frame, app, header_area, theme);
    let queue_width = if app.settings.show_queue && body_area.width >= 64 {
        28
    } else {
        0
    };
    let [stage_area, queue_area] =
        Layout::horizontal([Constraint::Min(20), Constraint::Length(queue_width)]).areas(body_area);
    draw_stage(frame, app, stage_area, theme);
    if queue_width > 0 {
        draw_queue(frame, app, queue_area, theme);
    }
    draw_footer(frame, app, footer_area, theme);
}

fn draw_header(frame: &mut Frame, app: &mut App, area: Rect, theme: &Theme) {
    let title = app
        .info
        .as_ref()
        .map(|info| info.display_title().to_string())
        .unwrap_or_else(|| "no media".to_string());
    let kind = app.info.as_ref().map(|info| {
        let mut text = info.kind.label().to_string();
        if let (Some(width), Some(height)) = (info.width, info.height) {
            text.push_str(&format!(" {width}\u{d7}{height}"));
        }
        text
    });
    let top = Rect { height: 1, ..area };
    frame.render_widget(Block::default().style(theme.bar()), top);
    let menu = [
        (" Open ", Action::Open),
        (" Trim ", Action::Trim),
        (" Info ", Action::ToggleInfo),
        (" Queue ", Action::ToggleQueue),
        (" Settings ", Action::Settings),
        (" ? ", Action::Help),
    ];
    let menu_width: u16 = menu
        .iter()
        .map(|(label, _)| label.chars().count() as u16 + 1)
        .sum();
    let mut left = vec![
        Span::styled(" media ", theme.chip()),
        Span::styled(
            format!(" {title}"),
            theme.bar().add_modifier(Modifier::BOLD),
        ),
    ];
    if let Some(kind) = kind {
        left.push(Span::styled(format!("  {kind}"), theme.bar_muted()));
    }
    let title_area = Rect {
        width: top.width.saturating_sub(menu_width),
        ..top
    };
    frame.render_widget(
        Paragraph::new(Line::from(left)).style(theme.bar()),
        title_area,
    );
    let mut x = top.right().saturating_sub(menu_width);
    for (label, action) in menu {
        let width = label.chars().count() as u16;
        let rect = Rect {
            x,
            y: top.y,
            width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(label).style(theme.button()), rect);
        app.hits.buttons.push((rect, action));
        x += width + 1;
    }
    if area.height < 2 {
        return;
    }
    let state = match app.player.state() {
        PlaybackState::Playing => "\u{25b6} playing",
        PlaybackState::Paused => "\u{275a}\u{275a} paused",
        PlaybackState::Stopped => "\u{25a0} stopped",
    };
    let mut status = vec![Span::styled(format!(" {state}"), theme.accent())];
    if (app.player.speed() - 1.0).abs() > 0.01 {
        status.push(Span::styled(
            format!("  {:.2}x", app.player.speed()),
            theme.muted(),
        ));
    }
    let second = Rect {
        y: area.y + 1,
        height: 1,
        ..area
    };
    frame.render_widget(
        Paragraph::new(Line::from(status)).style(theme.base()),
        second,
    );
    let renderer = format!("video: {} ", app.renderer);
    let width = renderer.chars().count() as u16;
    if second.width > width + 24 {
        let rect = Rect {
            x: second.right() - width,
            width,
            ..second
        };
        frame.render_widget(Paragraph::new(renderer).style(theme.steel()), rect);
    }
}

fn draw_stage(frame: &mut Frame, app: &mut App, area: Rect, theme: &Theme) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.border())
        .style(theme.panel())
        .title(Span::styled(" now playing ", theme.accent()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 2 || inner.height < 2 {
        return;
    }
    let (box_w, box_h) =
        crate::terminal::stage_pixels(&app.image_picker, inner.width, inner.height);
    app.player.set_video_box(box_w, box_h);
    app.hits.stage = inner;
    let frame_ready = app.prepare_frame();
    if app.color && frame_ready {
        if let Some(protocol) = app.protocol.as_mut() {
            let fitted = protocol.size_for(Resize::Fit(None), inner.into());
            let target = forge_ui::widgets::centered(inner, fitted.width, fitted.height);
            frame.render_stateful_widget(StatefulImage::default(), target, protocol);
            if let Some(Err(_)) = protocol.last_encoding_result() {
                app.image_picker.set_protocol_type(ProtocolType::Halfblocks);
                app.renderer = "halfblocks".to_string();
                app.protocol = None;
                app.frame_seq = 0;
                app.notify("fell back to half-block video");
            }
            return;
        }
    }
    let note = app.player.note();
    let audio_view = app.settings.show_visualization
        && app.protocol.is_none()
        && app
            .info
            .as_ref()
            .is_some_and(|info| info.kind.label() != "video");
    if audio_view {
        draw_audio_stage(frame, app, inner, theme);
        if !note.is_empty() {
            let line = Rect {
                height: 1,
                y: inner.y,
                ..inner
            };
            frame.render_widget(Paragraph::new(note).style(theme.warn()), line);
        }
        return;
    }
    let message = if !note.is_empty() {
        note
    } else if app.info.is_none() {
        "Open a file with o, or pass paths on the command line.\n? shows the controls.".to_string()
    } else if app.show_info {
        app.info.as_ref().map(info_text).unwrap_or_default()
    } else {
        String::new()
    };
    if !message.is_empty() {
        frame.render_widget(
            Paragraph::new(message)
                .style(theme.panel())
                .wrap(Wrap { trim: true }),
            inset(inner, 1),
        );
    }
}

fn info_text(info: &crate::media_info::MediaInfo) -> String {
    info.rows()
        .into_iter()
        .map(|(label, value)| format!("{label}: {value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Audio view: the track card above a level meter that spans the stage.
fn draw_audio_stage(frame: &mut Frame, app: &App, area: Rect, theme: &Theme) {
    let Some(info) = app.info.as_ref() else {
        return;
    };
    let on_panel = |style: ratatui::style::Style| style.bg(theme.deep);
    let mut lines = vec![Line::from(Span::styled(
        info.display_title().to_string(),
        on_panel(theme.accent()),
    ))];
    let by = [info.artist.as_deref(), info.album.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("  \u{b7}  ");
    if !by.is_empty() {
        lines.push(Line::from(Span::styled(by, theme.panel())));
    }
    let mut facts = Vec::new();
    if let Some(format) = info.format.as_deref() {
        facts.push(format.to_string());
    }
    if let Some(codec) = info.audio_codec.as_deref() {
        if !info
            .format
            .as_deref()
            .is_some_and(|format| format.eq_ignore_ascii_case(codec))
        {
            facts.push(codec.to_string());
        }
    }
    if let Some(rate) = info.sample_rate {
        facts.push(format!("{:.1} kHz", rate as f64 / 1000.0));
    }
    if let Some(channels) = info.channels {
        facts.push(match channels {
            1 => "mono".to_string(),
            2 => "stereo".to_string(),
            n => format!("{n} ch"),
        });
    }
    if !facts.is_empty() {
        lines.push(Line::from(Span::styled(
            facts.join("  \u{b7}  "),
            on_panel(theme.muted()),
        )));
    }
    let card_height = (lines.len() as u16 + 1).min(area.height / 2);
    let card = Rect {
        height: card_height,
        ..area
    };
    frame.render_widget(
        Paragraph::new(lines)
            .style(theme.panel())
            .alignment(ratatui::layout::Alignment::Center),
        Rect {
            y: card.y + 1,
            height: card.height.saturating_sub(1),
            ..card
        },
    );
    let meter = Rect {
        y: area.y + card_height,
        height: area.height - card_height,
        ..area
    };
    draw_meter(frame, meter, &app.player.peaks(), theme);
}

/// Vertical level bars, one per band, stretched across `area` with eighth-block tops.
fn draw_meter(frame: &mut Frame, area: Rect, peaks: &[f32], theme: &Theme) {
    if area.width < 4 || area.height == 0 || peaks.is_empty() {
        return;
    }
    const LEVELS: [&str; 8] = [
        "\u{2581}", "\u{2582}", "\u{2583}", "\u{2584}", "\u{2585}", "\u{2586}", "\u{2587}",
        "\u{2588}",
    ];
    let bars = peaks.len().min(area.width as usize / 2).max(1);
    let slot = area.width as f64 / bars as f64;
    let buffer = frame.buffer_mut();
    for bar in 0..bars {
        let source = bar * peaks.len() / bars;
        let level = peaks[source].clamp(0.0, 1.0).sqrt();
        let eighths = (level * area.height as f32 * 8.0).round() as u32;
        let left = area.x + (bar as f64 * slot).round() as u16;
        let right = area.x + ((bar + 1) as f64 * slot).round() as u16;
        let width = right.saturating_sub(left).saturating_sub(1).max(1);
        for column in left..(left + width).min(area.right()) {
            for row in 0..area.height {
                let y = area.bottom() - 1 - row;
                let full = eighths.saturating_sub(row as u32 * 8);
                let (symbol, style) = match full {
                    0 => (" ", theme.panel()),
                    1..=7 => (LEVELS[full as usize - 1], theme.accent().bg(theme.deep)),
                    _ => ("\u{2588}", theme.accent().bg(theme.deep)),
                };
                buffer[(column, y)].set_symbol(symbol).set_style(style);
            }
        }
    }
}

fn draw_queue(frame: &mut Frame, app: &mut App, area: Rect, theme: &Theme) {
    let title = " queue ";
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(if app.focus == Focus::Queue {
            theme.accent()
        } else {
            theme.border()
        })
        .style(theme.panel())
        .title(Span::styled(title, theme.accent()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    app.hits.queue_area = area;
    let mut lines = Vec::new();
    let start = scroll_start(app.queue.len(), app.queue.cursor(), inner.height as usize);
    for (offset, item) in app
        .queue
        .items()
        .iter()
        .enumerate()
        .skip(start)
        .take(inner.height as usize)
    {
        let name = item
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| item.display().to_string());
        let marker = if app.queue.current() == Some(offset) {
            ">"
        } else {
            " "
        };
        let style = if offset == app.queue.cursor() {
            theme.selected()
        } else {
            theme.panel()
        };
        lines.push(Line::from(Span::styled(format!("{marker} {name}"), style)));
        let row = Rect {
            x: inner.x,
            y: inner.y + (offset - start) as u16,
            width: inner.width,
            height: 1,
        };
        app.hits.queue.push((row, offset));
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(" empty", theme.muted())));
    }
    frame.render_widget(Paragraph::new(lines).style(theme.panel()), inner);
}

fn draw_footer(frame: &mut Frame, app: &mut App, area: Rect, theme: &Theme) {
    let [progress_area, control_area, hint_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(area);
    let duration = app.player.duration();
    let position = app.player.position().min(if duration.is_zero() {
        app.player.position()
    } else {
        duration
    });
    let ratio = if duration.is_zero() {
        0.0
    } else {
        position.as_secs_f64() / duration.as_secs_f64()
    };
    let elapsed = format!(" {} ", format_timestamp(position));
    let total = format!(" {} ", format_timestamp(duration));
    let elapsed_width = elapsed.chars().count() as u16;
    let total_width = total.chars().count() as u16;
    frame.render_widget(
        Paragraph::new(elapsed).style(theme.accent()),
        Rect {
            width: elapsed_width.min(progress_area.width),
            ..progress_area
        },
    );
    let bar = Rect {
        x: progress_area.x + elapsed_width,
        width: progress_area
            .width
            .saturating_sub(elapsed_width + total_width),
        ..progress_area
    };
    if bar.width > 0 {
        draw_slider(frame, bar, ratio, theme, true);
        app.hits.progress = bar;
        frame.render_widget(
            Paragraph::new(total).style(theme.muted()),
            Rect {
                x: bar.right(),
                width: total_width,
                ..progress_area
            },
        );
    }

    let playing = app.player.state() == PlaybackState::Playing;
    let transport = [
        (" \u{25c0}\u{25c0} ".to_string(), Action::Prev, false),
        (
            if playing {
                " \u{275a}\u{275a} ".to_string()
            } else {
                " \u{25b6} ".to_string()
            },
            Action::Play,
            true,
        ),
        (" \u{25a0} ".to_string(), Action::Stop, false),
        (" \u{25b6}\u{25b6} ".to_string(), Action::Next, false),
    ];
    let mut x = control_area.x + 1;
    for (label, action, primary) in transport {
        let width = label.chars().count() as u16;
        if x + width > control_area.right() {
            break;
        }
        let rect = Rect {
            x,
            y: control_area.y,
            width,
            height: 1,
        };
        let style = if primary {
            theme.primary()
        } else {
            theme.button()
        };
        frame.render_widget(Paragraph::new(label).style(style), rect);
        app.hits.buttons.push((rect, action));
        x += width + 1;
    }
    x += 1;
    let toggles = [
        (
            format!(" repeat {} ", app.queue.repeat().label()),
            Action::Repeat,
            app.queue.repeat() != crate::queue::RepeatMode::Off,
        ),
        (
            " shuffle ".to_string(),
            Action::Shuffle,
            app.queue.shuffle(),
        ),
        (
            if app.player.muted() {
                " muted ".to_string()
            } else {
                " mute ".to_string()
            },
            Action::Mute,
            app.player.muted(),
        ),
    ];
    for (label, action, on) in toggles {
        let width = label.chars().count() as u16;
        if x + width + 34 > control_area.right() {
            break;
        }
        let rect = Rect {
            x,
            y: control_area.y,
            width,
            height: 1,
        };
        let style = if on { theme.primary() } else { theme.button() };
        frame.render_widget(Paragraph::new(label).style(style), rect);
        app.hits.buttons.push((rect, action));
        x += width + 1;
    }
    let speed = format!("{:.2}x", app.player.speed());
    let volume_label = format!(" vol {:>3}% ", (app.player.volume() * 100.0).round());
    let volume_label_width = volume_label.chars().count() as u16;
    let volume_slider_width = 10_u16;
    let speed_width = speed.chars().count() as u16 + 2 + 6;
    let right_width = speed_width + 1 + volume_label_width + volume_slider_width;
    if control_area.right() > x + right_width {
        let speed_x = control_area.right() - right_width - 1;
        let minus = Rect {
            x: speed_x,
            y: control_area.y,
            width: 3,
            height: 1,
        };
        frame.render_widget(Paragraph::new(" - ").style(theme.button()), minus);
        app.hits.buttons.push((minus, Action::Speed(-1)));
        let speed_rect = Rect {
            x: minus.right(),
            y: control_area.y,
            width: speed.chars().count() as u16 + 2,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(format!(" {speed} ")).style(theme.muted()),
            speed_rect,
        );
        let plus = Rect {
            x: speed_rect.right(),
            y: control_area.y,
            width: 3,
            height: 1,
        };
        frame.render_widget(Paragraph::new(" + ").style(theme.button()), plus);
        app.hits.buttons.push((plus, Action::Speed(1)));
        let volume_x = plus.right() + 1;
        frame.render_widget(
            Paragraph::new(volume_label).style(theme.muted()),
            Rect {
                x: volume_x,
                y: control_area.y,
                width: volume_label_width,
                height: 1,
            },
        );
        let volume_area = Rect {
            x: volume_x + volume_label_width,
            y: control_area.y,
            width: volume_slider_width,
            height: 1,
        };
        let volume = if app.player.muted() {
            0.0
        } else {
            app.player.volume() as f64
        };
        draw_slider(frame, volume_area, volume, theme, false);
        app.hits.volume = volume_area;
    }
    let notice = app.notice_text();
    let text = notice.clone().unwrap_or_else(|| {
        " space play   \u{2190}\u{2192} seek   o open   t trim   ? help   q quit".to_string()
    });
    let style = if notice.is_some() {
        theme.error()
    } else {
        theme.muted()
    };
    frame.render_widget(Paragraph::new(text).style(style), hint_area);
}

/// A thin track with a filled part and, for seeking, a knob at the current point.
fn draw_slider(frame: &mut Frame, area: Rect, ratio: f64, theme: &Theme, knob: bool) {
    let ratio = ratio.clamp(0.0, 1.0);
    let filled = (ratio * area.width as f64).floor() as u16;
    let buffer = frame.buffer_mut();
    for offset in 0..area.width {
        let x = area.x + offset;
        let is_knob = knob && offset == filled.min(area.width.saturating_sub(1));
        let (symbol, style) = if is_knob {
            ("\u{25cf}", theme.accent())
        } else if offset < filled {
            ("\u{2501}", theme.accent())
        } else {
            ("\u{2500}", theme.muted())
        };
        buffer[(x, area.y)].set_symbol(symbol).set_style(style);
    }
}

fn draw_help(frame: &mut Frame, area: Rect, theme: &Theme) {
    let rect = centered(area, 72, 28);
    frame.render_widget(Clear, rect);
    let lines: Vec<Line> = input::help_lines()
        .iter()
        .map(|line| Line::from(Span::styled(*line, theme.panel())))
        .collect();
    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(" controls ", theme.accent()))
        .border_style(theme.accent())
        .style(theme.panel());
    frame.render_widget(
        Paragraph::new(lines).block(block).wrap(Wrap { trim: true }),
        rect,
    );
}

fn draw_settings(frame: &mut Frame, app: &mut App, area: Rect, theme: &Theme) {
    let rect = centered(area, 70, 20);
    frame.render_widget(Clear, rect);
    let items = crate::settings::Settings::items();
    let mut lines = vec![Line::from(Span::styled(
        "left and right change a value",
        theme.muted(),
    ))];
    for (index, item) in items.iter().enumerate() {
        let style = if index == app.settings_ui.cursor {
            theme.selected()
        } else {
            theme.panel()
        };
        let value = if *item == SettingItem::OutputDir {
            if let Some(text) = &app.settings_ui.typing {
                format!("{text}_")
            } else {
                app.settings.value(*item)
            }
        } else {
            app.settings.value(*item)
        };
        lines.push(Line::from(Span::styled(
            format!(" {:<24} {value}", item.name()),
            style,
        )));
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(" settings ", theme.accent()))
        .border_style(theme.accent())
        .style(theme.panel());
    frame.render_widget(Paragraph::new(lines).block(block), rect);
}

fn draw_browser(frame: &mut Frame, app: &mut App, area: Rect, theme: &Theme) {
    let rect = centered(
        area,
        area.width.saturating_sub(4).min(80),
        area.height.saturating_sub(4).min(24),
    );
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(
            format!(" {} ", app.browser.dir.display()),
            theme.accent(),
        ))
        .border_style(theme.accent())
        .style(theme.panel());
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let start = scroll_start(
        app.browser.entries.len(),
        app.browser.cursor,
        inner.height as usize,
    );
    let mut lines = Vec::new();
    for (offset, entry) in app
        .browser
        .entries
        .iter()
        .enumerate()
        .skip(start)
        .take(inner.height as usize)
    {
        let prefix = if entry.dir { "dir " } else { "    " };
        let style = if offset == app.browser.cursor {
            theme.selected()
        } else {
            theme.panel()
        };
        lines.push(Line::from(Span::styled(
            format!("{prefix}{}", entry.name),
            style,
        )));
        app.hits.browser.push((
            Rect {
                x: inner.x,
                y: inner.y + (offset - start) as u16,
                width: inner.width,
                height: 1,
            },
            offset,
        ));
    }
    if let Some(error) = &app.browser.error {
        lines.push(Line::from(Span::styled(error.clone(), theme.error())));
    }
    if let Some(text) = &app.browser.typing {
        lines.push(Line::from(Span::styled(
            format!("path {text}_"),
            theme.accent(),
        )));
    }
    frame.render_widget(Paragraph::new(lines).style(theme.panel()), inner);
}

fn draw_trim(frame: &mut Frame, app: &mut App, area: Rect, theme: &Theme) {
    let rect = centered(area, area.width.saturating_sub(4).min(78), 14);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(" trim ", theme.accent()))
        .border_style(theme.accent())
        .style(theme.panel());
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let duration = app
        .info
        .as_ref()
        .and_then(|info| info.duration)
        .unwrap_or_else(|| app.player.duration());
    let focus = app.trim.focus;
    let start_style = if focus == TrimFocus::Start {
        theme.selected()
    } else {
        theme.panel()
    };
    let end_style = if focus == TrimFocus::End {
        theme.selected()
    } else {
        theme.panel()
    };
    let output = if let Some(text) = &app.trim.typing {
        format!("{text}_")
    } else {
        app.trim.output.clone()
    };
    let lines = vec![
        Line::from(Span::styled(
            format!("duration {}", format_timestamp(duration)),
            theme.muted(),
        )),
        Line::from(Span::styled(
            format!("start {}", format_timestamp(app.trim.start)),
            start_style,
        )),
        Line::from(Span::styled(
            format!("end   {}", format_timestamp(app.trim.end)),
            end_style,
        )),
        Line::from(Span::styled(
            app.trim.message.clone(),
            trim_message_style(&app.trim.message, theme),
        )),
        Line::from(Span::styled(format!("output {output}"), theme.panel())),
        Line::from(Span::styled(trim_action(&app.trim), theme.accent())),
    ];
    let text_area = Rect { height: 6, ..inner };
    frame.render_widget(Paragraph::new(lines).style(theme.panel()), text_area);
    let bar = Rect {
        x: inner.x,
        y: inner.y + 7,
        width: inner.width,
        height: 1,
    };
    if bar.y < inner.y + inner.height {
        draw_timeline(
            frame,
            bar,
            duration,
            &app.trim,
            app.player.position(),
            theme,
        );
        app.hits.timeline = bar;
    }
}

fn trim_message_style(message: &str, theme: &Theme) -> ratatui::style::Style {
    if message.contains("saved") {
        theme.ok()
    } else if message.contains("fail") || message.contains("error") || message.contains("cancel") {
        theme.error()
    } else {
        theme.warn()
    }
}

fn trim_action(trim: &TrimUi) -> String {
    if trim.job_active {
        format!("working {:3.0}%    esc cancels", trim.progress * 100.0)
    } else if trim.preview {
        "previewing the range    space stops    enter exports".to_string()
    } else {
        "space previews    enter exports    esc closes".to_string()
    }
}

fn draw_timeline(
    frame: &mut Frame,
    area: Rect,
    duration: std::time::Duration,
    trim: &TrimUi,
    position: std::time::Duration,
    theme: &Theme,
) {
    let buffer = frame.buffer_mut();
    let total = duration.as_secs_f64().max(0.001);
    for column in 0..area.width {
        let mark = column as f64 / area.width.max(1) as f64;
        let start = trim.start.as_secs_f64() / total;
        let end = trim.end.as_secs_f64() / total;
        let play = position.as_secs_f64() / total;
        let (symbol, style) = if (mark - play).abs() < 1.0 / area.width.max(1) as f64 {
            ("┃", theme.error())
        } else if (mark - start).abs() < 1.0 / area.width.max(1) as f64
            || (mark - end).abs() < 1.0 / area.width.max(1) as f64
        {
            ("│", theme.accent())
        } else if mark >= start && mark <= end {
            ("━", theme.accent())
        } else {
            ("─", theme.muted())
        };
        buffer[(area.x + column, area.y)]
            .set_symbol(symbol)
            .set_style(style);
    }
}

fn draw_confirm(frame: &mut Frame, app: &App, area: Rect, theme: &Theme) {
    let Some(confirm) = &app.confirm else { return };
    let rect = centered(area, 54, 5);
    frame.render_widget(Clear, rect);
    let choice = if confirm.yes { "yes" } else { "no" };
    let text = format!(
        "{}\n\nleft/right choose    enter confirms    current: {choice}",
        confirm.message
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(" confirm ", theme.accent()))
        .border_style(theme.rust_style())
        .style(theme.panel());
    frame.render_widget(
        Paragraph::new(text).block(block).wrap(Wrap { trim: true }),
        rect,
    );
}

fn inset(area: Rect, by: u16) -> Rect {
    Rect {
        x: area.x + by.min(area.width / 2),
        y: area.y,
        width: area.width.saturating_sub(by * 2),
        height: area.height,
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width).max(1);
    let height = height.min(area.height).max(1);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

fn scroll_start(len: usize, cursor: usize, height: usize) -> usize {
    if height == 0 || len <= height {
        return 0;
    }
    let cursor = cursor.min(len.saturating_sub(1));
    (cursor + 1).saturating_sub(height)
}

impl Theme {
    fn rust_style(&self) -> ratatui::style::Style {
        ratatui::style::Style::default().fg(self.rust)
    }
}
