use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use lunatui_core::Color;
use lunatui_theme::{Theme, Token, Variant};

use crate::diff_palette::{color, colors_path, legible, theme_for, DiffPalette};
use crate::wake::Wake;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeColors {
    pub chrome: Theme,
    pub(crate) wordmark_end: Color,
    pub(crate) diff: DiffPalette,
}

impl Default for ThemeColors {
    fn default() -> Self {
        Self {
            chrome: Theme::builtin(Variant::Dark),
            wordmark_end: Color::Rgb(187, 154, 247),
            diff: DiffPalette::fallback(),
        }
    }
}

impl ThemeColors {
    pub fn from_source(source: &str) -> Self {
        let Ok(table) = source.parse::<toml::Table>() else {
            return Self::default();
        };
        let variant = if table.get("mode").and_then(toml::Value::as_str) == Some("light") {
            Variant::Light
        } else {
            Variant::Dark
        };
        let mut chrome = theme_for(variant);
        for (token, key) in [
            (Token::Surface0, "background"),
            (Token::Surface1, "lighter_background"),
            (Token::Border, "muted"),
            (Token::SurfaceRaised, "lighter_background"),
            (Token::FocusFill, "selection"),
        ] {
            if let Some([r, g, b]) = color(&table, key) {
                chrome.set_token(token, Color::Rgb(r, g, b));
            }
        }
        for (token, key) in [
            (Token::TextPrimary, "foreground"),
            (Token::Accent, "accent"),
            (Token::FocusRing, "accent"),
            (Token::MotionHead, "bright_cyan"),
            (Token::Warn, "yellow"),
            (Token::Ok, "green"),
            (Token::Fail, "red"),
            (Token::TextMuted, "dark_foreground"),
            (Token::TextStrong, "bright_foreground"),
            (Token::BorderTitle, "accent"),
            (Token::HoverOutline, "accent"),
            (Token::FocusLine, "accent"),
        ] {
            let Color::Rgb(r, g, b) = chrome.resolve(token) else {
                continue;
            };
            let mut rgb = color(&table, key).unwrap_or([r, g, b]);
            for surface in [Token::Surface0, Token::Surface1] {
                if let Color::Rgb(r, g, b) = chrome.resolve(surface) {
                    rgb = legible(rgb, [r, g, b], 450);
                }
            }
            chrome.set_token(token, Color::Rgb(rgb[0], rgb[1], rgb[2]));
        }
        let wordmark_end = color(&table, "bright_magenta")
            .or_else(|| color(&table, "magenta"))
            .map(|[r, g, b]| Color::Rgb(r, g, b))
            .unwrap_or(chrome.resolve(Token::Accent));
        Self {
            wordmark_end,
            chrome,
            diff: DiffPalette::from_table(&table),
        }
    }

    pub fn load() -> Self {
        colors_path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .as_deref()
            .map(Self::from_source)
            .unwrap_or_default()
    }
}

pub(crate) struct ThemeWatch {
    current: ThemeColors,
    changes: Receiver<ThemeColors>,
    _stop: Sender<()>,
}

impl ThemeWatch {
    pub(crate) fn start(wake: Wake) -> std::io::Result<Self> {
        let path = colors_path();
        let read = move || path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let mut previous = read();
        let current = previous
            .as_deref()
            .map(ThemeColors::from_source)
            .unwrap_or_default();
        let (updates, changes) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        std::thread::Builder::new()
            .name("trigmark-theme".into())
            .spawn(move || {
                while stopped.recv_timeout(Duration::from_millis(250))
                    == Err(RecvTimeoutError::Timeout)
                {
                    let source = read();
                    if source != previous {
                        let colors = source
                            .as_deref()
                            .map(ThemeColors::from_source)
                            .unwrap_or_default();
                        if updates.send(colors).is_err() {
                            break;
                        }
                        previous = source;
                        wake.ping();
                    }
                }
            })?;
        Ok(Self {
            current,
            changes,
            _stop: stop,
        })
    }

    pub(crate) fn current(&mut self) -> &ThemeColors {
        if let Some(latest) = self.changes.try_iter().last() {
            self.current = latest;
        }
        &self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_tokens_use_the_omarchy_colors() {
        let colors = ThemeColors::from_source(
            r##"
            background = "#121524"
            lighter_background = "#161827"
            foreground = "#bbccee"
            accent = "#99aadd" # inline TOML comment
            yellow = "#efbb77"
            muted = "#545a60"
            "##,
        );
        for (token, expected) in [
            (Token::Surface0, Color::Rgb(0x12, 0x15, 0x24)),
            (Token::TextPrimary, Color::Rgb(0xbb, 0xcc, 0xee)),
            (Token::Warn, Color::Rgb(0xef, 0xbb, 0x77)),
            (Token::Accent, Color::Rgb(0x99, 0xaa, 0xdd)),
            (Token::Border, Color::Rgb(0x54, 0x5a, 0x60)),
        ] {
            assert_eq!(colors.chrome.resolve(token), expected, "{token:?}");
        }
        assert_eq!(ThemeColors::from_source("mode = ["), ThemeColors::default());
    }
    #[test]
    fn palette_uses_the_current_surfaces_and_wordmark_colors() {
        let source =
            "mode = 'light'\nbackground = '#ffffff'\naccent = '#332211'\nmagenta = '#80448c'";
        let colors = ThemeColors::from_source(source);
        assert_eq!(colors.chrome.variant(), Variant::Light);
        assert_eq!(
            colors.chrome.resolve(Token::Surface0),
            Color::Rgb(255, 255, 255)
        );
        assert_eq!(colors.chrome.resolve(Token::Accent), Color::Rgb(51, 34, 17));
        assert_eq!(colors.wordmark_end, Color::Rgb(128, 68, 140));
        let bright = ThemeColors::from_source(&format!("{source}\nbright_magenta = '#b554ff'"));
        assert_eq!(bright.wordmark_end, Color::Rgb(181, 84, 255));
        assert_eq!(ThemeColors::from_source("["), ThemeColors::default());
    }
}
