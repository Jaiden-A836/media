//! Player, queue, trim, settings, and help layouts.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Gauge, Paragraph, Wrap};
use ratatui::Frame;
use ratatui_image::{picker::ProtocolType, Resize, StatefulImage};

use crate::app::{App, Focus, Hits, Overlay, TrimFocus, TrimUi};
use crate::input;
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

fn draw_header(frame: &mut Frame, app: &App, area: Rect, theme: &Theme) {
    let state = match app.player.state() {
        PlaybackState::Playing => "playing",
        PlaybackState::Paused => "paused",
        PlaybackState::Stopped => "stopped",
    };
    let title = app
        .info
        .as_ref()
        .map(|info| info.display_title())
        .unwrap_or("no media");
    let kind = app
        .info
        .as_ref()
        .map(|info| info.kind.label())
        .unwrap_or("ready");
    let mut status = state.to_string();
    if (app.player.speed() - 1.0).abs() > 0.01 {
        status.push_str(&format!("  {:.2}x", app.player.speed()));
    }
    status.push_str(&format!("  repeat {}", app.queue.repeat().label()));
    if app.queue.shuffle() {
        status.push_str("  shuffle");
    }
    let lines = vec![
        Line::from(vec![
            Span::styled(" media ", theme.title()),
            Span::styled(title.to_string(), theme.base().add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {kind}"), theme.muted()),
        ]),
        Line::from(Span::styled(status, theme.muted())),
        Line::from(Span::styled(
            format!("video {}", app.renderer),
            theme.steel(),
        )),
    ];
    let shown = if area.height <= 2 {
        lines[..2].to_vec()
    } else {
        lines
    };
    frame.render_widget(Paragraph::new(shown).style(theme.base()), area);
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
        draw_bars(frame, inner, &app.player.peaks(), theme);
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

fn draw_bars(frame: &mut Frame, area: Rect, peaks: &[f32], theme: &Theme) {
    let buffer = frame.buffer_mut();
    for (index, peak) in peaks.iter().enumerate() {
        let x = area.x + index as u16 * 2;
        if x + 1 >= area.x + area.width {
            break;
        }
        let filled = (peak.clamp(0.0, 1.0) * area.height as f32).round() as u16;
        for row in 0..area.height {
            let y = area.y + area.height - 1 - row;
            let symbol = if row < filled { "▮" } else { "·" };
            let style = if row < filled {
                theme.accent()
            } else {
                theme.muted()
            };
            buffer[(x, y)].set_symbol(symbol).set_style(style);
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
        Constraint::Length(2),
        Constraint::Length(2),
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
    let label = format!(
        "{} / {}",
        format_timestamp(position),
        format_timestamp(duration)
    );
    let gauge = Gauge::default()
        .ratio(ratio.clamp(0.0, 1.0))
        .label(label)
        .gauge_style(theme.accent().bg(theme.surface))
        .style(theme.base());
    frame.render_widget(gauge, progress_area);
    app.hits.progress = progress_area;

    let playing = app.player.state() == PlaybackState::Playing;
    let play = if playing { "pause" } else { "play" };
    let mute = if app.player.muted() { "unmute" } else { "mute" };
    let buttons = [
        ("prev", 6_u16),
        (play, 7),
        ("stop", 6),
        ("next", 6),
        (mute, 8),
    ];
    let mut x = control_area.x;
    let mut rects = Vec::new();
    for (label, width) in buttons {
        if x + width > control_area.x + control_area.width {
            break;
        }
        let rect = Rect {
            x,
            y: control_area.y,
            width,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!(" {label} "),
                theme.selected(),
            ))),
            rect,
        );
        rects.push(rect);
        x += width + 1;
    }
    if rects.len() == 5 {
        app.hits.prev = rects[0];
        app.hits.play = rects[1];
        app.hits.stop = rects[2];
        app.hits.next = rects[3];
        app.hits.mute = rects[4];
    }
    if x + 12 < control_area.right() {
        let volume_area = Rect {
            x,
            y: control_area.y,
            width: control_area.right().saturating_sub(x),
            height: 1,
        };
        let volume = if app.player.muted() {
            0.0
        } else {
            app.player.volume() as f64
        };
        frame.render_widget(
            Gauge::default()
                .ratio(volume)
                .label(format!("vol {}%", (app.player.volume() * 100.0).round()))
                .gauge_style(theme.muted().bg(theme.surface))
                .style(theme.base()),
            volume_area,
        );
        app.hits.volume = volume_area;
    }
    let notice = app
        .notice_text()
        .unwrap_or_else(|| "o open   t trim   g settings   ? help   q quit".to_string());
    let style = if app.notice_text().is_some() {
        theme.error()
    } else {
        theme.muted()
    };
    frame.render_widget(Paragraph::new(notice).style(style), hint_area);
}

fn draw_help(frame: &mut Frame, area: Rect, theme: &Theme) {
    let rect = centered(area, 72, 28);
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
