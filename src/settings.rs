//! Persistent UI & terminal font settings synchronized across Overlord peers.
use crate::fs_util::{lock, write_atomic};
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f64,
    #[serde(default = "default_term_font_size")]
    pub term_font_size: u32,
    #[serde(default = "default_term_line_height")]
    pub term_line_height: f64,
    #[serde(default = "default_editor_font_size")]
    pub editor_font_size: u32,
    #[serde(default = "default_editor_line_height")]
    pub editor_line_height: f64,
    #[serde(default = "default_ui_scale")]
    pub desktop_ui_scale: f64,
    #[serde(default = "default_term_font_size")]
    pub desktop_term_font_size: u32,
    #[serde(default = "default_term_line_height")]
    pub desktop_term_line_height: f64,
    #[serde(default = "default_editor_font_size")]
    pub desktop_editor_font_size: u32,
    #[serde(default = "default_editor_line_height")]
    pub desktop_editor_line_height: f64,
    #[serde(default = "default_mobile_rail")]
    pub mobile_rail: bool,
    /// Colour mode: `system` (follow the device), `light` or `dark`.
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub voice_hosts: String,
    #[serde(default)]
    pub voice_language: String,
    #[serde(default)]
    pub voice_keywords: String,
    #[serde(default)]
    pub updated_at: u64,
}

const fn default_ui_scale() -> f64 {
    1.0
}

const fn default_term_font_size() -> u32 {
    12
}

const fn default_term_line_height() -> f64 {
    1.0
}

const fn default_editor_font_size() -> u32 {
    12
}

const fn default_editor_line_height() -> f64 {
    1.5
}

const fn default_mobile_rail() -> bool {
    true
}

fn default_theme() -> String {
    "system".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ui_scale: default_ui_scale(),
            term_font_size: default_term_font_size(),
            term_line_height: default_term_line_height(),
            editor_font_size: default_editor_font_size(),
            editor_line_height: default_editor_line_height(),
            desktop_ui_scale: default_ui_scale(),
            desktop_term_font_size: default_term_font_size(),
            desktop_term_line_height: default_term_line_height(),
            desktop_editor_font_size: default_editor_font_size(),
            desktop_editor_line_height: default_editor_line_height(),
            mobile_rail: default_mobile_rail(),
            theme: default_theme(),
            voice_hosts: String::new(),
            voice_language: String::new(),
            voice_keywords: String::new(),
            updated_at: 0,
        }
    }
}

static STORE: OnceLock<Mutex<Settings>> = OnceLock::new();

fn clamp_scale(v: f64) -> f64 {
    let v = if v.is_finite() { v } else { 1.0 };
    (v.clamp(0.85, 1.35) * 100.0).round() / 100.0
}

fn clamp_lh(v: f64, fallback: f64, max: f64) -> f64 {
    let v = if v.is_finite() { v } else { fallback };
    (v.clamp(1.0, max) * 10.0).round() / 10.0
}

fn clamp_str(s: &str, max_chars: usize) -> String {
    s.trim().chars().take(max_chars).collect()
}

fn clamp(mut s: Settings) -> Settings {
    s.ui_scale = clamp_scale(s.ui_scale);
    s.term_font_size = s.term_font_size.clamp(9, 22);
    s.term_line_height = clamp_lh(s.term_line_height, 1.0, 1.8);
    s.editor_font_size = s.editor_font_size.clamp(9, 22);
    s.editor_line_height = clamp_lh(s.editor_line_height, 1.5, 2.0);
    s.desktop_ui_scale = clamp_scale(s.desktop_ui_scale);
    s.desktop_term_font_size = s.desktop_term_font_size.clamp(9, 22);
    s.desktop_term_line_height = clamp_lh(s.desktop_term_line_height, 1.0, 1.8);
    s.desktop_editor_font_size = s.desktop_editor_font_size.clamp(9, 22);
    s.desktop_editor_line_height = clamp_lh(s.desktop_editor_line_height, 1.5, 2.0);
    if !matches!(s.theme.as_str(), "system" | "light" | "dark") {
        s.theme = default_theme();
    }
    s.voice_hosts = clamp_str(&s.voice_hosts, 256);
    s.voice_language = clamp_str(&s.voice_language, 32);
    s.voice_keywords = clamp_str(&s.voice_keywords, 2048);
    s
}

fn load_disk() -> Settings {
    let path = crate::state_file("settings.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Settings>(&raw).ok())
        .map(clamp)
        .unwrap_or_default()
}

fn save_disk(s: &Settings) {
    let path = crate::state_file("settings.json");
    if let Ok(bytes) = serde_json::to_vec(s) {
        let _ = write_atomic(&path, &bytes);
    }
}

fn store() -> &'static Mutex<Settings> {
    STORE.get_or_init(|| Mutex::new(load_disk()))
}

pub fn get() -> Settings {
    lock(store()).clone()
}

/// Applies newer settings using `updated_at` last-write-wins semantics.
pub fn update(incoming: Settings) -> Settings {
    let next = clamp(incoming);
    let mut cur = lock(store());
    if next.updated_at >= cur.updated_at {
        *cur = next;
        save_disk(&cur);
    }
    cur.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_handles_non_finite_values() {
        let non_finite = clamp(Settings {
            ui_scale: f64::NAN,
            term_line_height: f64::INFINITY,
            editor_line_height: f64::NEG_INFINITY,
            desktop_ui_scale: f64::NEG_INFINITY,
            desktop_term_line_height: f64::NAN,
            desktop_editor_line_height: f64::INFINITY,
            ..Settings::default()
        });
        assert_eq!(non_finite, Settings::default());
    }

    #[test]
    fn clamp_bounds_mobile_values() {
        let c = clamp(Settings {
            ui_scale: 0.2,
            term_font_size: 4,
            term_line_height: 0.5,
            editor_font_size: 40,
            editor_line_height: 3.5,
            mobile_rail: false,
            updated_at: 42,
            ..Settings::default()
        });
        assert_eq!((c.ui_scale, c.term_font_size, c.term_line_height), (0.85, 9, 1.0));
        assert_eq!(
            (c.editor_font_size, c.editor_line_height, c.mobile_rail, c.updated_at),
            (22, 2.0, false, 42)
        );
    }

    #[test]
    fn clamp_bounds_desktop_values() {
        let c = clamp(Settings {
            desktop_ui_scale: 2.5,
            desktop_term_font_size: 99,
            desktop_term_line_height: 2.9,
            desktop_editor_font_size: 1,
            desktop_editor_line_height: 0.1,
            ..Settings::default()
        });
        assert_eq!(
            (c.desktop_ui_scale, c.desktop_term_font_size, c.desktop_term_line_height),
            (1.35, 22, 1.8)
        );
        assert_eq!((c.desktop_editor_font_size, c.desktop_editor_line_height), (9, 1.0));
    }

    #[test]
    fn clamp_keeps_known_themes_and_resets_unknown_ones() {
        for theme in ["system", "light", "dark"] {
            let kept = clamp(Settings {
                theme: theme.into(),
                ..Settings::default()
            });
            assert_eq!(kept.theme, theme);
        }
        let reset = clamp(Settings {
            theme: "sepia".into(),
            ..Settings::default()
        });
        assert_eq!(reset.theme, "system");
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap().theme, "system");
    }

    #[test]
    fn clamp_trims_and_bounds_voice_fields() {
        let clamped = clamp(Settings {
            voice_hosts: " host-b, host-a ".into(),
            voice_language: " Korean ".into(),
            voice_keywords: format!(" {} ", "a".repeat(3000)),
            ..Settings::default()
        });
        assert_eq!(clamped.voice_hosts, "host-b, host-a");
        assert_eq!(clamped.voice_language, "Korean");
        assert_eq!(clamped.voice_keywords.len(), 2048);
    }

    #[test]
    fn serde_defaults_legacy_json_without_desktop_fields() {
        let legacy = r#"{"ui_scale":1.15,"term_font_size":14,"term_line_height":1.2,"editor_font_size":15,"editor_line_height":1.6,"updated_at":99}"#;
        let parsed: Settings = serde_json::from_str(legacy).unwrap();
        let expected = Settings {
            ui_scale: 1.15,
            term_font_size: 14,
            term_line_height: 1.2,
            editor_font_size: 15,
            editor_line_height: 1.6,
            updated_at: 99,
            ..Settings::default()
        };
        assert_eq!(parsed, expected);
        assert_eq!(serde_json::from_str::<Settings>("{}").unwrap(), Settings::default());
    }
}
