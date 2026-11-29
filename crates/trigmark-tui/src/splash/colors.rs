use lunatui_core::Color;
use lunatui_theme::{Theme, Token, Variant};

use crate::diff_palette::{colors_path, legible, parse_hex, theme_for};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Colors {
    pub chrome: Theme,
    pub(crate) wordmark_end: Color,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            chrome: Theme::builtin(Variant::Dark),
            wordmark_end: Color::Rgb(187, 154, 247),
        }
    }
}

impl Colors {
    fn from_source(source: &str) -> Self {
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

fn color(table: &toml::Table, key: &str) -> Option<[u8; 3]> {
    parse_hex(table.get(key)?.as_str()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_uses_the_current_surfaces_and_wordmark_colors() {
        let source =
            "mode = 'light'\nbackground = '#ffffff'\naccent = '#332211'\nmagenta = '#80448c'";
        let colors = Colors::from_source(source);
        assert_eq!(colors.chrome.variant(), Variant::Light);
        assert_eq!(
            colors.chrome.resolve(Token::Surface0),
            Color::Rgb(255, 255, 255)
        );
        assert_eq!(colors.chrome.resolve(Token::Accent), Color::Rgb(51, 34, 17));
        assert_eq!(colors.wordmark_end, Color::Rgb(128, 68, 140));
        let bright = Colors::from_source(&format!("{source}\nbright_magenta = '#b554ff'"));
        assert_eq!(bright.wordmark_end, Color::Rgb(181, 84, 255));
        assert_eq!(Colors::from_source("["), Colors::default());
    }
}
