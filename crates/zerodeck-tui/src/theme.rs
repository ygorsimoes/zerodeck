//! Brand palette and the monochrome `NO_COLOR` fallback.

use ratatui::style::{Color, Modifier, Style};

/// `ZeroDeck` brand accent (`#FF5A1F`).
pub const BRAND_ACCENT: Color = Color::Rgb(255, 90, 31);

const OK_COLOR: Color = Color::Rgb(63, 185, 80);
const WARN_COLOR: Color = Color::Rgb(210, 153, 34);
const DANGER_COLOR: Color = Color::Rgb(248, 81, 73);
const INFO_COLOR: Color = Color::Rgb(88, 166, 255);
const PREVIEW_COLOR: Color = Color::Rgb(188, 140, 255);
const MUTED_COLOR: Color = Color::Rgb(139, 148, 158);
const SELECTION_BG: Color = Color::Rgb(48, 54, 61);
const BORDER_COLOR: Color = Color::Rgb(48, 54, 61);

/// Semantic styles for the dashboard.
///
/// When `NO_COLOR` is set the theme drops every foreground/background colour and relies on
/// attributes (`REVERSED`, `BOLD`, `DIM`) so the interface stays readable on monochrome terminals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    colored: bool,
}

impl Theme {
    /// Builds the theme from the process environment (`NO_COLOR`).
    #[must_use]
    pub fn from_env() -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        Self::resolve(no_color)
    }

    /// Builds the theme for an explicit `NO_COLOR` decision.
    #[must_use]
    pub const fn resolve(no_color: bool) -> Self {
        Self { colored: !no_color }
    }

    /// Coloured brand theme.
    #[must_use]
    pub const fn color() -> Self {
        Self { colored: true }
    }

    /// Monochrome fallback for `NO_COLOR`.
    #[must_use]
    pub const fn monochrome() -> Self {
        Self { colored: false }
    }

    /// Whether colours are enabled.
    #[must_use]
    pub const fn is_colored(self) -> bool {
        self.colored
    }

    const fn style(self, color: Color, fallback: Modifier) -> Style {
        if self.colored {
            Style::new().fg(color)
        } else {
            Style::new().add_modifier(fallback)
        }
    }

    /// Brand accent.
    #[must_use]
    pub const fn accent(self) -> Style {
        if self.colored {
            Style::new().fg(BRAND_ACCENT).add_modifier(Modifier::BOLD)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }

    /// Healthy / successful state.
    #[must_use]
    pub const fn ok(self) -> Style {
        self.style(OK_COLOR, Modifier::empty())
    }

    /// Warning state.
    #[must_use]
    pub const fn warn(self) -> Style {
        self.style(WARN_COLOR, Modifier::BOLD)
    }

    /// Failure / destructive state.
    #[must_use]
    pub const fn danger(self) -> Style {
        self.style(DANGER_COLOR, Modifier::BOLD)
    }

    /// Informational state.
    #[must_use]
    pub const fn info(self) -> Style {
        self.style(INFO_COLOR, Modifier::empty())
    }

    /// Preview state.
    #[must_use]
    pub const fn preview(self) -> Style {
        self.style(PREVIEW_COLOR, Modifier::DIM)
    }

    /// Secondary / muted text.
    #[must_use]
    pub const fn muted(self) -> Style {
        self.style(MUTED_COLOR, Modifier::DIM)
    }

    /// Selected list or tab item.
    #[must_use]
    pub const fn selection(self) -> Style {
        if self.colored {
            Style::new()
                .fg(Color::Rgb(255, 255, 255))
                .bg(SELECTION_BG)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().add_modifier(Modifier::REVERSED)
        }
    }

    /// Primary header text.
    #[must_use]
    pub const fn header(self) -> Style {
        if self.colored {
            Style::new()
                .fg(Color::Rgb(255, 255, 255))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().add_modifier(Modifier::BOLD)
        }
    }

    /// Panel borders.
    #[must_use]
    pub const fn border(self) -> Style {
        if self.colored {
            Style::new().fg(BORDER_COLOR)
        } else {
            Style::new().add_modifier(Modifier::DIM)
        }
    }

    /// Panel titles.
    #[must_use]
    pub const fn title(self) -> Style {
        self.accent()
    }
}

#[cfg(test)]
mod tests {
    use super::{BRAND_ACCENT, Theme};
    use ratatui::style::{Color, Modifier};

    #[test]
    fn color_theme_uses_the_brand_accent() {
        let theme = Theme::color();
        assert!(theme.is_colored());
        assert_eq!(theme.accent().fg, Some(BRAND_ACCENT));
        assert_eq!(BRAND_ACCENT, Color::Rgb(255, 90, 31));
    }

    #[test]
    fn monochrome_theme_has_no_colors_and_uses_attributes() {
        let theme = Theme::monochrome();
        assert!(!theme.is_colored());
        for style in [
            theme.accent(),
            theme.ok(),
            theme.warn(),
            theme.danger(),
            theme.info(),
            theme.preview(),
            theme.muted(),
            theme.selection(),
            theme.header(),
            theme.border(),
            theme.title(),
        ] {
            assert_eq!(style.fg, None);
            assert_eq!(style.bg, None);
        }
        assert!(theme.selection().add_modifier.contains(Modifier::REVERSED));
        assert!(theme.header().add_modifier.contains(Modifier::BOLD));
        assert!(theme.muted().add_modifier.contains(Modifier::DIM));
    }

    #[test]
    fn resolve_honors_no_color() {
        assert!(!Theme::resolve(true).is_colored());
        assert!(Theme::resolve(false).is_colored());
    }
}
