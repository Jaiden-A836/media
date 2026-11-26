//! Industrial Forge palette, with a plain fallback when color is unavailable.

use forge_ui::theme::Palette;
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
        let p = Palette::default();
        Self {
            bg: p.background,
            surface: p.surface_raised,
            deep: p.surface,
            orange: p.accent,
            rust: p.accent2,
            steel: p.code,
            text: p.text_primary,
            muted: p.muted,
            border: p.border,
            ok: p.ok,
            warn: p.warn,
            err: p.err,
            color: true,
        }
    }

    pub fn base(&self) -> Style {
        Style::default().fg(self.text).bg(self.bg)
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

    /// Top bar background.
    pub fn bar(&self) -> Style {
        Style::default().fg(self.text).bg(self.surface)
    }

    pub fn bar_muted(&self) -> Style {
        Style::default().fg(self.muted).bg(self.surface)
    }

    /// The app name chip in the top bar.
    pub fn chip(&self) -> Style {
        Style::default()
            .fg(self.bg)
            .bg(self.orange)
            .add_modifier(Modifier::BOLD)
    }

    /// A clickable control.
    pub fn button(&self) -> Style {
        Style::default().fg(self.text).bg(self.surface)
    }

    /// A clickable control that is on, or the main action.
    pub fn primary(&self) -> Style {
        Style::default()
            .fg(self.bg)
            .bg(self.orange)
            .add_modifier(Modifier::BOLD)
    }

    pub fn error(&self) -> Style {
        Style::default().fg(self.err).bg(self.bg)
    }

    pub fn ok(&self) -> Style {
        Style::default().fg(self.ok).bg(self.bg)
    }
}
