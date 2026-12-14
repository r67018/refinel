use refinel_core::ResolvedPropValue;
use gpui::{FontWeight, SharedString};
use std::collections::HashSet;

/// Curated cross-platform custom font families shown in the Inspector custom font picker.
/// Zero Apple font binaries are bundled; all fonts resolve dynamically via OS font engines.
pub const CURATED_CUSTOM_FONTS: &[&str] = &[
    "Helvetica Neue",
    "Avenir Next",
    "Georgia",
    "Futura",
    "Menlo",
    "Hiragino Sans",
];

/// Canonical Refinel font weight scale mapped directly to GPUI/CoreText native `FontWeight`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefinelWeight {
    UltraLight,
    Thin,
    Light,
    Regular,
    Medium,
    Semibold,
    Bold,
    Heavy,
    Black,
}

impl RefinelWeight {
    pub const PRIMARY_SIX: [Self; 6] = [
        Self::Light,
        Self::Regular,
        Self::Medium,
        Self::Semibold,
        Self::Bold,
        Self::Black,
    ];

    pub fn from_keyword(raw: Option<&str>, default: Self) -> Self {
        let Some(raw) = raw else { return default };
        match normalize_keyword(raw).to_ascii_lowercase().as_str() {
            "ultralight" | "ultra-light" => Self::UltraLight,
            "thin" => Self::Thin,
            "light" => Self::Light,
            "regular" => Self::Regular,
            "medium" => Self::Medium,
            "semibold" | "semi-bold" => Self::Semibold,
            "bold" => Self::Bold,
            "heavy" => Self::Heavy,
            "black" => Self::Black,
            _ => default,
        }
    }

    pub fn keyword(self) -> &'static str {
        match self {
            Self::UltraLight => "ultra-light",
            Self::Thin => "thin",
            Self::Light => "light",
            Self::Regular => "regular",
            Self::Medium => "medium",
            Self::Semibold => "semibold",
            Self::Bold => "bold",
            Self::Heavy => "heavy",
            Self::Black => "black",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::UltraLight => "UltraLight",
            Self::Thin => "Thin",
            Self::Light => "Light",
            Self::Regular => "Regular",
            Self::Medium => "Medium",
            Self::Semibold => "Semibold",
            Self::Bold => "Bold",
            Self::Heavy => "Heavy",
            Self::Black => "Black",
        }
    }

    pub fn to_gpui(self) -> FontWeight {
        match self {
            Self::UltraLight => FontWeight::EXTRA_LIGHT,
            Self::Thin => FontWeight::THIN,
            Self::Light => FontWeight::LIGHT,
            Self::Regular => FontWeight::NORMAL,
            Self::Medium => FontWeight::MEDIUM,
            Self::Semibold => FontWeight::SEMIBOLD,
            Self::Bold => FontWeight::BOLD,
            Self::Heavy => FontWeight::EXTRA_BOLD,
            Self::Black => FontWeight::BLACK,
        }
    }
}

pub fn normalize_keyword(raw: &str) -> &str {
    raw.trim().trim_start_matches(':')
}

pub fn canonical_preset_design(raw: &str) -> &'static str {
    match normalize_keyword(raw).to_ascii_lowercase().as_str() {
        "rounded" => "rounded",
        "serif" => "serif",
        "mono" | "monospace" | "monospaced" => "mono",
        _ => "system",
    }
}

/// Default UI font family for Studio chrome (dynamically resolved by CoreText / DirectWrite / Parley).
pub fn ui_font_family() -> SharedString {
    #[cfg(target_os = "macos")]
    {
        SharedString::from(".SystemUIFont")
    }
    #[cfg(target_os = "windows")]
    {
        SharedString::from("Segoe UI")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        SharedString::from("Inter")
    }
}

/// Default monospace font family for node IDs, hex values, and S-expression snippets.
pub fn mono_font_family(available: &HashSet<String>) -> SharedString {
    #[cfg(target_os = "macos")]
    {
        for candidate in [".AppleSystemUIFontMonospaced", "SF Mono", "Menlo", "Monaco"] {
            if candidate.starts_with('.') || available.contains(candidate) {
                return SharedString::from(candidate);
            }
        }
        SharedString::from("Menlo")
    }
    #[cfg(not(target_os = "macos"))]
    {
        for candidate in ["JetBrains Mono", "Consolas", "DejaVu Sans Mono", "monospace"] {
            if available.contains(candidate) {
                return SharedString::from(candidate);
            }
        }
        SharedString::from("monospace")
    }
}

/// Resolves a Refinel `:font` property value to a safe GPUI font family name.
/// Guarantees zero crashes when a custom font name is absent on the current OS by validating
/// against the live platform font catalog and gracefully falling back to the system UI font.
pub fn resolve_font_family(
    prop: Option<&ResolvedPropValue>,
    available_lower: &HashSet<String>,
    available_exact: &HashSet<String>,
) -> SharedString {
    match prop {
        Some(ResolvedPropValue::Keyword { value }) => {
            resolve_preset_family(canonical_preset_design(value), available_exact)
        }
        Some(ResolvedPropValue::String { value }) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return ui_font_family();
            }
            if let Some(exact) = available_exact.get(trimmed) {
                return SharedString::from(exact.clone());
            }
            let lower = trimmed.to_ascii_lowercase();
            if available_lower.contains(&lower) {
                // Find exact-case match from the catalog.
                if let Some(found) = available_exact
                    .iter()
                    .find(|name| name.to_ascii_lowercase() == lower)
                {
                    return SharedString::from(found.clone());
                }
            }
            // Fall back safely when a custom font is not installed on this machine.
            ui_font_family()
        }
        _ => ui_font_family(),
    }
}

fn resolve_preset_family(preset: &str, available: &HashSet<String>) -> SharedString {
    match preset {
        "rounded" => {
            #[cfg(target_os = "macos")]
            {
                for candidate in [
                    ".AppleSystemUIFontRounded",
                    "SF Pro Rounded",
                    "Arial Rounded MT Bold",
                    "Hiragino Maru Gothic ProN",
                ] {
                    if available.contains(candidate) {
                        return SharedString::from(candidate);
                    }
                }
                // CoreText resolves `.AppleSystemUIFontRounded` dynamically even when hidden from public family lists.
                SharedString::from(".AppleSystemUIFontRounded")
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = available;
                ui_font_family()
            }
        }
        "serif" => {
            #[cfg(target_os = "macos")]
            {
                for candidate in ["New York", "Georgia", "Times New Roman"] {
                    if available.contains(candidate) {
                        return SharedString::from(candidate);
                    }
                }
                SharedString::from("Georgia")
            }
            #[cfg(not(target_os = "macos"))]
            {
                for candidate in ["Georgia", "Noto Serif", "Times New Roman", "serif"] {
                    if available.contains(candidate) {
                        return SharedString::from(candidate);
                    }
                }
                SharedString::from("serif")
            }
        }
        "mono" => mono_font_family(available),
        _ => ui_font_family(),
    }
}

/// Builds a fast lookup catalog from GPUI's `TextSystem::all_font_names()`.
#[derive(Debug, Default, Clone)]
pub struct FontCatalog {
    pub exact: HashSet<String>,
    pub lower: HashSet<String>,
    pub sorted_public: Vec<String>,
}

impl FontCatalog {
    pub fn from_names(names: Vec<String>) -> Self {
        let mut exact = HashSet::with_capacity(names.len());
        let mut lower = HashSet::with_capacity(names.len());
        let mut sorted_public = Vec::new();
        for name in names {
            if name.is_empty() {
                continue;
            }
            let is_hidden = name.starts_with('.');
            lower.insert(name.to_ascii_lowercase());
            if exact.insert(name.clone()) && !is_hidden {
                sorted_public.push(name);
            }
        }
        sorted_public.sort();
        Self {
            exact,
            lower,
            sorted_public,
        }
    }

    pub fn resolve(&self, prop: Option<&ResolvedPropValue>) -> SharedString {
        resolve_font_family(prop, &self.lower, &self.exact)
    }

    pub fn mono(&self) -> SharedString {
        mono_font_family(&self.exact)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_font_resolves_when_present_and_falls_back_when_missing() {
        let catalog = FontCatalog::from_names(vec![
            "Futura".to_string(),
            "Georgia".to_string(),
            "Helvetica Neue".to_string(),
        ]);

        let futura = catalog.resolve(Some(&ResolvedPropValue::String {
            value: "Futura".to_string(),
        }));
        assert_eq!(futura.as_ref(), "Futura");

        let futura_ci = catalog.resolve(Some(&ResolvedPropValue::String {
            value: "futura".to_string(),
        }));
        assert_eq!(futura_ci.as_ref(), "Futura");

        let missing = catalog.resolve(Some(&ResolvedPropValue::String {
            value: "DefinitelyNotInstalledFont12345".to_string(),
        }));
        assert_eq!(missing, ui_font_family());
    }
}
