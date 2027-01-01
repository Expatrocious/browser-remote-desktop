//! The colours of the desktop, for the page.

use crate::session;
use std::path::PathBuf;

/// As the page names them: behind everything, panels, letters, what is chosen, what is dangerous.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub page: String,
    pub panel: String,
    pub text: String,
    pub accent: String,
    pub danger: String,
}

fn file() -> PathBuf {
    std::env::var_os("RD_THEME").map(PathBuf::from).unwrap_or_else(|| session::home().join(".local/state/omarchy/current/theme/colors.toml"))
}

/// Only `#rrggbb` is taken out of the file, so nothing but colours can come from there.
fn colour<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        let v = v.trim().strip_prefix('"')?.strip_suffix('"')?;
        (k.trim() == name && v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit())).then_some(v)
    })
}

impl Theme {
    pub fn now() -> Theme {
        Theme::from(&std::fs::read_to_string(file()).unwrap_or_default())
    }

    fn from(text: &str) -> Theme {
        let c = |name, or: &str| colour(text, name).unwrap_or(or).to_lowercase();
        let panel = c("background", "#142620");
        Theme {
            page: colour(text, "darker_background").map_or_else(|| if text.is_empty() { "#0a1713".into() } else { panel.clone() }, |p| p.to_lowercase()),
            text: c("foreground", "#dfede5"), accent: c("accent", "#8bcbb1"), danger: c("red", "#d88d91"), panel,
        }
    }

    pub fn css(&self) -> String {
        let rgb = |c: &str| [1, 3, 5].map(|i| u8::from_str_radix(&c[i..i + 2], 16).unwrap_or(0).to_string()).join(" ");
        // letters on the accent: whichever of the two can be read better
        let light = |c: &str| [(1, 0.299), (3, 0.587), (5, 0.114)].iter().map(|(i, w)| u8::from_str_radix(&c[*i..i + 2], 16).unwrap_or(0) as f64 * w).sum::<f64>();
        let ink = if (light(&self.accent) - light(&self.page)).abs() > (light(&self.accent) - light(&self.text)).abs() { &self.page } else { &self.text };
        format!(
            ":root{{--page:{};--panel:{};--panel-rgb:{};--text:{};--text-rgb:{};--accent:{};--accent-rgb:{};--ink:{ink};--danger:{};color-scheme:{}}}",
            self.page, self.panel, rgb(&self.panel), self.text, rgb(&self.text), self.accent, rgb(&self.accent), self.danger,
            if light(&self.panel) > 128.0 { "light" } else { "dark" },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_and_nothing_else() {
        let t = Theme::from("background = \"#1E1E2e\"\naccent=\"#89b4fa\"\nred = \"</style><script>\"\nforeground = \"#cdd6f4\"\ndarker_background = \"#11111b\"");
        assert_eq!((&*t.panel, &*t.accent, &*t.danger, &*t.page), ("#1e1e2e", "#89b4fa", "#d88d91", "#11111b"));
        assert!(t.css().contains("--panel-rgb:30 30 46") && t.css().contains("--ink:#11111b") && !t.css().contains("script"));
        assert_eq!(Theme::from("").page, "#0a1713");
        assert!(Theme::from("background = \"#f0f0f0\"").css().contains("color-scheme:light"));
    }
}
