//! Industrial Forge palette, with a plain fallback when color is unavailable.

use ratatui::style::{Color, Modifier, Style};

pub struct Theme {
    pub bg: Color,
    pub surface: Color,
    pub deep: Color,
    pub orange: Color,
    pub rust: Color,
    pub steel: Color,
    pub text: Color,
    pub muted: Color,
    pub border: Color,
    pub ok: Color,
    pub warn: Color,
    pub err: Color,
    pub color: bool,
}

impl Theme {
    pub fn new(color: bool) -> Self {
        if !color {
            return Self {
                bg: Color::Reset,
                surface: Color::Reset,
                deep: Color::Reset,
                orange: Color::Reset,
                rust: Color::Reset,
                steel: Color::Reset,
                text: Color::Reset,
                muted: Color::Reset,
                border: Color::Reset,
                ok: Color::Reset,
                warn: Color::Reset,
                err: Color::Reset,
                color: false,
            };
        }
        Self {
            bg: Color::Rgb(23, 27, 33),
            surface: Color::Rgb(52, 59, 70),
            deep: Color::Rgb(34, 39, 47),
            orange: Color::Rgb(217, 120, 57),
            rust: Color::Rgb(169, 78, 59),
            steel: Color::Rgb(143, 156, 172),
            text: Color::Rgb(229, 232, 238),
            muted: Color::Rgb(165, 173, 185),
            border: Color::Rgb(72, 81, 93),
            ok: Color::Rgb(121, 184, 155),
            warn: Color::Rgb(213, 161, 95),
            err: Color::Rgb(209, 123, 112),
            color: true,
        }
    }

    pub fn base(&self) -> Style {
        Style::default().fg(self.text).bg(self.bg)
    }

    pub fn title(&self) -> Style {
        Style::default()
            .fg(self.orange)
            .add_modifier(Modifier::BOLD)
    }

    pub fn steel(&self) -> Style {
        Style::default()
            .fg(if self.color { self.steel } else { Color::Reset })
            .bg(self.bg)
    }

    pub fn warn(&self) -> Style {
        Style::default().fg(self.warn).bg(self.bg)
    }

    pub fn accent(&self) -> Style {
        Style::default()
            .fg(self.orange)
            .bg(self.bg)
            .add_modifier(Modifier::BOLD)
    }

    pub fn muted(&self) -> Style {
        Style::default().fg(self.muted).bg(self.bg)
    }

    pub fn panel(&self) -> Style {
        Style::default().fg(self.text).bg(self.deep)
    }

    pub fn border(&self) -> Style {
        Style::default().fg(self.border)
    }

    pub fn selected(&self) -> Style {
        Style::default()
            .fg(self.orange)
            .bg(self.surface)
            .add_modifier(Modifier::BOLD)
    }

    pub fn error(&self) -> Style {
        Style::default().fg(self.err).bg(self.bg)
    }

    pub fn ok(&self) -> Style {
        Style::default().fg(self.ok).bg(self.bg)
    }
}
