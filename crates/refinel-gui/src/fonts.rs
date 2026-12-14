use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Galley, Painter, Pos2,
    vec2,
};
use refinel_core::ResolvedPropValue;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Canonical Refinel font weight scale supporting all 6 primary weights plus fine weights.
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
    pub fn from_keyword(raw: Option<&str>, default: Self) -> Self {
        let Some(raw) = raw else { return default };
        let norm = normalize_keyword(raw);
        match norm.to_ascii_lowercase().as_str() {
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

    /// Primary 6 weight steps displayed in the inspector slider and selector.
    pub const PRIMARY_SIX: [Self; 6] = [
        Self::Light,
        Self::Regular,
        Self::Medium,
        Self::Semibold,
        Self::Bold,
        Self::Black,
    ];

    /// Optical alpha modulation for ultra-light/thin/light weights when a static thin face is unavailable.
    pub fn optical_alpha_factor(self) -> f32 {
        match self {
            Self::UltraLight => 0.68,
            Self::Thin => 0.74,
            Self::Light => 0.82,
            _ => 1.0,
        }
    }

    /// Subpixel reinforcement offsets (dx, dy, alpha_scale) so all 6 weights render with crisp,
    /// unmistakably distinct stroke thickness even for variable fonts under `ab_glyph`.
    pub fn synthetic_reinforcement_passes(self, font_size: f32) -> Vec<(f32, f32, f32)> {
        let scale = (font_size / 18.0).clamp(0.65, 2.2);
        match self {
            Self::UltraLight | Self::Thin | Self::Light | Self::Regular => Vec::new(),
            Self::Medium => vec![(0.38 * scale, 0.0, 0.56)],
            Self::Semibold => vec![
                (0.55 * scale, 0.0, 0.78),
                (0.0, 0.16 * scale, 0.35),
            ],
            Self::Bold => vec![
                (0.65 * scale, 0.0, 0.90),
                (1.10 * scale, 0.0, 0.58),
                (0.32 * scale, 0.25 * scale, 0.52),
            ],
            Self::Heavy => vec![
                (0.75 * scale, 0.0, 0.95),
                (1.35 * scale, 0.0, 0.78),
                (0.35 * scale, 0.35 * scale, 0.65),
                (0.95 * scale, 0.30 * scale, 0.55),
            ],
            Self::Black => vec![
                (0.80 * scale, 0.0, 1.0),
                (1.55 * scale, 0.0, 0.88),
                (0.40 * scale, 0.42 * scale, 0.75),
                (1.15 * scale, 0.40 * scale, 0.72),
            ],
        }
    }
}

/// Canonical preset design names (`system`, `rounded`, `serif`, `mono`).
pub fn canonical_preset_design(raw: &str) -> &'static str {
    match normalize_keyword(raw).to_ascii_lowercase().as_str() {
        "default" | "system" => "system",
        "rounded" => "rounded",
        "serif" => "serif",
        "mono" | "monospaced" => "mono",
        _ => "system",
    }
}

pub fn normalize_keyword(raw: &str) -> &str {
    raw.trim().trim_start_matches(':')
}

/// Curated custom font names presented in the inspector font dropdown.
pub const CURATED_CUSTOM_FONTS: &[&str] = &[
    "Helvetica Neue",
    "Avenir Next",
    "Georgia",
    "Menlo",
    "Hiragino Sans",
    "Futura",
    "Baskerville",
    "Gill Sans",
    "Palatino",
    "Courier New",
];

/// Descriptor of an OS-probed font file loaded dynamically at runtime.
#[derive(Debug, Clone)]
pub struct LoadedFontEntry {
    pub key: String,
    pub path: PathBuf,
}

/// Runtime OS font loader & cache.
///
/// Strictly obeys license rules: NEVER embeds or redistributes Apple or proprietary font files.
/// All OS fonts are read dynamically from system font directories at runtime and fall back
/// cleanly to open-license OS fonts or egui's built-in open-license fonts.
pub struct FontRegistry {
    defs: FontDefinitions,
    loaded_custom_families: HashMap<String, FontFamily>,
    failed_custom_names: HashSet<String>,
    loaded_os_entries: Vec<LoadedFontEntry>,
    discovered_system_fonts: Vec<String>,
    native_weight_families: HashSet<String>,
    dirty: bool,
}

impl FontRegistry {
    /// Probes OS font directories dynamically and installs runtime fonts into `ctx`.
    pub fn initialize(ctx: &egui::Context) -> Self {
        let mut reg = Self::probe_os_fonts();
        reg.apply_if_dirty(ctx);
        reg
    }

    /// Probes OS system font paths without requiring an active egui context (used by tests & init).
    pub fn probe_os_fonts() -> Self {
        let defs = FontDefinitions::default();
        let mut reg = Self {
            defs,
            loaded_custom_families: HashMap::new(),
            failed_custom_names: HashSet::new(),
            loaded_os_entries: Vec::new(),
            discovered_system_fonts: discover_installed_font_names(),
            native_weight_families: HashSet::new(),
            dirty: true,
        };

        reg.install_platform_defaults();
        reg
    }

    pub fn loaded_os_entries(&self) -> &[LoadedFontEntry] {
        &self.loaded_os_entries
    }

    pub fn discovered_system_fonts(&self) -> &[String] {
        &self.discovered_system_fonts
    }

    pub fn apply_if_dirty(&mut self, ctx: &egui::Context) {
        if self.dirty {
            ctx.set_fonts(self.defs.clone());
            self.dirty = false;
        }
    }

    /// Resolves a Refinel `:font` property value into an `egui::FontFamily`, lazily loading
    /// on-demand custom OS fonts if requested.
    pub fn resolve_family(
        &mut self,
        ctx: &egui::Context,
        font_prop: Option<&ResolvedPropValue>,
        weight: RefinelWeight,
    ) -> (FontFamily, bool) {
        match font_prop {
            Some(ResolvedPropValue::Keyword { value }) => {
                let preset = canonical_preset_design(value);
                self.preset_family(preset, weight)
            }
            Some(ResolvedPropValue::String { value }) => {
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    return self.preset_family("system", weight);
                }
                if let Some(fam) = self.ensure_custom_font(ctx, trimmed, weight) {
                    let key = fam_name(&fam);
                    let has_native = self.native_weight_families.contains(&key);
                    (fam, has_native)
                } else {
                    self.preset_family("system", weight)
                }
            }
            _ => self.preset_family("system", weight),
        }
    }

    /// Convenience resolver for UI chrome text (`System` design).
    pub fn ui_font_id(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Proportional)
    }

    pub fn mono_font_id(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Monospace)
    }

    pub fn preset_family(&self, preset: &str, weight: RefinelWeight) -> (FontFamily, bool) {
        let weighted_key = format!("{preset}:{}", weight.keyword());
        let weighted_fam = FontFamily::Name(Arc::from(weighted_key.as_str()));
        if self.defs.families.contains_key(&weighted_fam) {
            let has_native = self.native_weight_families.contains(&weighted_key);
            return (weighted_fam, has_native);
        }

        let family = match preset {
            "rounded" => FontFamily::Name(Arc::from("rounded")),
            "serif" => FontFamily::Name(Arc::from("serif")),
            "mono" => FontFamily::Monospace,
            _ => FontFamily::Proportional,
        };
        (family, false)
    }

    fn ensure_custom_font(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        weight: RefinelWeight,
    ) -> Option<FontFamily> {
        let lower = name.to_ascii_lowercase();
        let is_bold_weight = matches!(
            weight,
            RefinelWeight::Semibold | RefinelWeight::Bold | RefinelWeight::Heavy | RefinelWeight::Black
        );
        let cache_key = if is_bold_weight {
            format!("{lower}#bold")
        } else {
            lower.clone()
        };

        if let Some(fam) = self.loaded_custom_families.get(&cache_key) {
            return Some(fam.clone());
        }
        if let Some(fam) = self.loaded_custom_families.get(&lower) {
            return Some(fam.clone());
        }
        if self.failed_custom_names.contains(&lower) {
            return None;
        }

        // First try a weight-specific OS file (e.g. "Georgia Bold.ttf") if bold requested.
        if is_bold_weight
            && let Some(path) = locate_os_font_file(name, true)
            && self.register_font_file(&cache_key, &path, 0)
        {
            let family_name = format!("custom:{cache_key}");
            let fam = FontFamily::Name(Arc::from(family_name.clone()));
            let mut chain = vec![cache_key.clone()];
            chain.extend(self.default_fallback_chain());
            self.defs.families.insert(fam.clone(), chain);
            self.native_weight_families.insert(family_name);
            self.loaded_custom_families.insert(cache_key, fam.clone());
            self.dirty = true;
            self.apply_if_dirty(ctx);
            return Some(fam);
        }

        if let Some(path) = locate_os_font_file(name, false)
            && self.register_font_file(&lower, &path, 0)
        {
            let fam = FontFamily::Name(Arc::from(format!("custom:{lower}")));
            let mut chain = vec![lower.clone()];
            chain.extend(self.default_fallback_chain());
            self.defs.families.insert(fam.clone(), chain);
            self.loaded_custom_families.insert(lower, fam.clone());
            self.dirty = true;
            self.apply_if_dirty(ctx);
            return Some(fam);
        }

        self.failed_custom_names.insert(lower);
        None
    }

    fn default_fallback_chain(&self) -> Vec<String> {
        let mut chain = Vec::new();
        for key in ["os_jp_w3", "os_jp_gb", "os_system"] {
            if self.defs.font_data.contains_key(key) {
                chain.push(key.to_string());
            }
        }
        if let Some(existing) = self.defs.families.get(&FontFamily::Proportional) {
            for k in existing {
                if !chain.contains(k) {
                    chain.push(k.clone());
                }
            }
        }
        chain
    }

    fn register_font_file(&mut self, key: &str, path: &Path, index: u32) -> bool {
        self.register_font_file_with_tweak(key, path, index, FontTweak::default())
    }

    fn register_font_file_with_tweak(
        &mut self,
        key: &str,
        path: &Path,
        index: u32,
        tweak: FontTweak,
    ) -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            return false;
        };
        if bytes.len() < 128 {
            return false;
        }
        let mut data = FontData::from_owned(bytes);
        data.index = index;
        data.tweak = tweak;
        self.defs.font_data.insert(key.to_string(), Arc::new(data));
        self.loaded_os_entries.push(LoadedFontEntry {
            key: key.to_string(),
            path: path.to_path_buf(),
        });
        true
    }

    fn install_platform_defaults(&mut self) {
        #[cfg(target_os = "macos")]
        self.install_macos_defaults();

        #[cfg(not(target_os = "macos"))]
        self.install_non_macos_defaults();
    }

    #[cfg(target_os = "macos")]
    fn install_macos_defaults(&mut self) {
        let fonts_dir = Path::new("/System/Library/Fonts");

        // Primary Apple system designs loaded dynamically from macOS OS directories (never bundled!).
        let has_sfns = self.register_font_file("os_system", &fonts_dir.join("SFNS.ttf"), 0);
        let has_rounded =
            self.register_font_file("os_rounded", &fonts_dir.join("SFNSRounded.ttf"), 0);
        let has_serif = self.register_font_file("os_serif", &fonts_dir.join("NewYork.ttf"), 0);
        let has_mono = self.register_font_file("os_mono", &fonts_dir.join("SFNSMono.ttf"), 0)
            || self.register_font_file("os_mono", &fonts_dir.join("Menlo.ttc"), 0);

        // Japanese Hiragino fallbacks (probing both NFC and APFS NFD filenames).
        let jp_w2 = find_hiragino_file(fonts_dir, "W2");
        let jp_w3 = find_hiragino_file(fonts_dir, "W3");
        let jp_w4 = find_hiragino_file(fonts_dir, "W4");
        let jp_w6 = find_hiragino_file(fonts_dir, "W6");
        let jp_w8 = find_hiragino_file(fonts_dir, "W8");
        let jp_rounded = find_hiragino_rounded(fonts_dir);
        let jp_mincho = find_hiragino_mincho(fonts_dir);

        // Calibrated FontTweak for macOS Hiragino fallback fonts relative to SFNS.ttf:
        // SFNS.ttf has hhea (asc=1980, desc=-432, line_gap=0) => baseline at 0.8209 * size.
        // Hiragino TTCs have hhea (asc=880, desc=-120, line_gap=500) => epaint places unadjusted
        // fallback baseline at (0.88 + 0.5 * (1.0 - 1.5)) = 0.6300 * size (~2.3pt higher!).
        // Scaling Hiragino to 0.88 harmonizes kanji/kana em-size with SFNS cap-height and
        // y_offset_factor=0.27 aligns Latin + Japanese baselines to the exact same visual line.
        let jp_tweak = FontTweak {
            scale: 0.88,
            y_offset_factor: 0.27,
            y_offset: 0.0,
            baseline_offset_factor: 0.0,
        };

        let has_jp_w2 = jp_w2
            .as_deref()
            .is_some_and(|p| self.register_font_file_with_tweak("os_jp_w2", p, 0, jp_tweak));
        let has_jp_w3 = jp_w3
            .as_deref()
            .is_some_and(|p| self.register_font_file_with_tweak("os_jp_w3", p, 0, jp_tweak));
        let has_jp_w4 = jp_w4
            .as_deref()
            .is_some_and(|p| self.register_font_file_with_tweak("os_jp_w4", p, 0, jp_tweak));
        let has_jp_w6 = jp_w6
            .as_deref()
            .is_some_and(|p| self.register_font_file_with_tweak("os_jp_w6", p, 0, jp_tweak));
        let has_jp_w8 = jp_w8
            .as_deref()
            .is_some_and(|p| self.register_font_file_with_tweak("os_jp_w8", p, 0, jp_tweak));
        let has_jp_rounded = jp_rounded
            .as_deref()
            .is_some_and(|p| self.register_font_file_with_tweak("os_jp_rounded", p, 0, jp_tweak));
        let has_jp_mincho = jp_mincho
            .as_deref()
            .is_some_and(|p| self.register_font_file_with_tweak("os_jp_mincho", p, 0, jp_tweak));
        let has_jp_gb = !has_jp_w3
            && self.register_font_file_with_tweak(
                "os_jp_gb",
                &fonts_dir.join("Hiragino Sans GB.ttc"),
                0,
                jp_tweak,
            );

        let builtin_prop = self
            .defs
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        let builtin_mono = self
            .defs
            .families
            .get(&FontFamily::Monospace)
            .cloned()
            .unwrap_or_default();

        let mut jp_default = Vec::new();
        if has_jp_w3 {
            jp_default.push("os_jp_w3".to_string());
        } else if has_jp_gb {
            jp_default.push("os_jp_gb".to_string());
        }

        // System (Proportional)
        let mut system_chain = Vec::new();
        if has_sfns {
            system_chain.push("os_system".to_string());
        }
        system_chain.extend(jp_default.iter().cloned());
        system_chain.extend(builtin_prop.iter().cloned());
        self.defs
            .families
            .insert(FontFamily::Proportional, system_chain.clone());

        // Rounded
        let mut rounded_chain = Vec::new();
        if has_rounded {
            rounded_chain.push("os_rounded".to_string());
        } else if has_sfns {
            rounded_chain.push("os_system".to_string());
        }
        if has_jp_rounded {
            rounded_chain.push("os_jp_rounded".to_string());
        }
        rounded_chain.extend(jp_default.iter().cloned());
        rounded_chain.extend(builtin_prop.iter().cloned());
        self.defs
            .families
            .insert(FontFamily::Name(Arc::from("rounded")), rounded_chain);

        // Serif
        let mut serif_chain = Vec::new();
        if has_serif {
            serif_chain.push("os_serif".to_string());
        } else if has_sfns {
            serif_chain.push("os_system".to_string());
        }
        if has_jp_mincho {
            serif_chain.push("os_jp_mincho".to_string());
        }
        serif_chain.extend(jp_default.iter().cloned());
        serif_chain.extend(builtin_prop.iter().cloned());
        self.defs
            .families
            .insert(FontFamily::Name(Arc::from("serif")), serif_chain);

        // Monospace
        let mut mono_chain = Vec::new();
        if has_mono {
            mono_chain.push("os_mono".to_string());
        }
        mono_chain.extend(jp_default.iter().cloned());
        mono_chain.extend(builtin_mono.iter().cloned());
        self.defs
            .families
            .insert(FontFamily::Monospace, mono_chain.clone());
        self.defs
            .families
            .insert(FontFamily::Name(Arc::from("mono")), mono_chain);

        // Weight-aware Japanese fallback chains so Japanese UI & content render real Hiragino weights W2..W8.
        let jp_weight_map: &[(&str, bool, &str)] = &[
            ("light", has_jp_w2, "os_jp_w2"),
            ("medium", has_jp_w4, "os_jp_w4"),
            ("semibold", has_jp_w6, "os_jp_w6"),
            ("bold", has_jp_w6, "os_jp_w6"),
            ("black", has_jp_w8, "os_jp_w8"),
        ];
        for &(w_name, loaded, jp_key) in jp_weight_map {
            if !loaded {
                continue;
            }
            for (preset, latin_key) in [
                ("system", if has_sfns { Some("os_system") } else { None }),
                ("rounded", if has_rounded { Some("os_rounded") } else { None }),
                ("serif", if has_serif { Some("os_serif") } else { None }),
                ("mono", if has_mono { Some("os_mono") } else { None }),
            ] {
                let fam_key = format!("{preset}:{w_name}");
                let mut chain = Vec::new();
                if let Some(lk) = latin_key {
                    chain.push(lk.to_string());
                }
                chain.push(jp_key.to_string());
                chain.extend(builtin_prop.iter().cloned());
                self.defs
                    .families
                    .insert(FontFamily::Name(Arc::from(fam_key)), chain);
                // Note: do NOT mark in `native_weight_families` because SFNS/SFNSRounded/NewYork
                // Latin glyphs still use variable default weight in ab_glyph and benefit from
                // crisp weight-calibrated rendering!
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn install_non_macos_defaults(&mut self) {
        let sans_candidates = [
            "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
            "/usr/share/fonts/opentype/inter/Inter-Regular.otf",
            "/usr/share/fonts/TTF/Inter-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "C:\\Windows\\Fonts\\segoeui.ttf",
        ];
        let jp_candidates = [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansJP-Regular.ttf",
            "C:\\Windows\\Fonts\\YuGothR.ttc",
            "C:\\Windows\\Fonts\\meiryo.ttc",
        ];
        let serif_candidates = [
            "/usr/share/fonts/truetype/noto/NotoSerif-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
            "C:\\Windows\\Fonts\\georgia.ttf",
        ];
        let mono_candidates = [
            "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "C:\\Windows\\Fonts\\consola.ttf",
        ];

        let has_sans = sans_candidates
            .iter()
            .find(|p| Path::new(p).is_file())
            .is_some_and(|p| self.register_font_file("os_system", Path::new(p), 0));
        let has_jp = jp_candidates
            .iter()
            .find(|p| Path::new(p).is_file())
            .is_some_and(|p| self.register_font_file("os_jp_w3", Path::new(p), 0));
        let has_serif = serif_candidates
            .iter()
            .find(|p| Path::new(p).is_file())
            .is_some_and(|p| self.register_font_file("os_serif", Path::new(p), 0));
        let has_mono = mono_candidates
            .iter()
            .find(|p| Path::new(p).is_file())
            .is_some_and(|p| self.register_font_file("os_mono", Path::new(p), 0));

        let builtin_prop = self
            .defs
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        let builtin_mono = self
            .defs
            .families
            .get(&FontFamily::Monospace)
            .cloned()
            .unwrap_or_default();

        let mut system_chain = Vec::new();
        if has_sans {
            system_chain.push("os_system".to_string());
        }
        if has_jp {
            system_chain.push("os_jp_w3".to_string());
        }
        system_chain.extend(builtin_prop.iter().cloned());
        self.defs
            .families
            .insert(FontFamily::Proportional, system_chain.clone());
        self.defs
            .families
            .insert(FontFamily::Name(Arc::from("rounded")), system_chain);

        let mut serif_chain = Vec::new();
        if has_serif {
            serif_chain.push("os_serif".to_string());
        }
        if has_jp {
            serif_chain.push("os_jp_w3".to_string());
        }
        serif_chain.extend(builtin_prop);
        self.defs
            .families
            .insert(FontFamily::Name(Arc::from("serif")), serif_chain);

        let mut mono_chain = Vec::new();
        if has_mono {
            mono_chain.push("os_mono".to_string());
        }
        if has_jp {
            mono_chain.push("os_jp_w3".to_string());
        }
        mono_chain.extend(builtin_mono);
        self.defs
            .families
            .insert(FontFamily::Monospace, mono_chain.clone());
        self.defs
            .families
            .insert(FontFamily::Name(Arc::from("mono")), mono_chain);
    }
}

fn fam_name(fam: &FontFamily) -> String {
    match fam {
        FontFamily::Proportional => "Proportional".to_string(),
        FontFamily::Monospace => "Monospace".to_string(),
        FontFamily::Name(n) => n.to_string(),
    }
}

/// Paints a laid-out `Galley` with crisp weight-calibrated rendering so all 6 weights
/// (`light`..`black`) are visually unmistakable at 60fps.
pub fn paint_weighted_galley(
    painter: &Painter,
    pos: Pos2,
    galley: Arc<Galley>,
    color: Color32,
    weight: RefinelWeight,
    font_size: f32,
    has_native_weight: bool,
) {
    let primary_color = if has_native_weight {
        color
    } else {
        scale_alpha(color, weight.optical_alpha_factor())
    };
    painter.galley(pos, Arc::clone(&galley), primary_color);

    if !has_native_weight {
        for (dx, dy, alpha_scale) in weight.synthetic_reinforcement_passes(font_size) {
            painter.galley(
                pos + vec2(dx, dy),
                Arc::clone(&galley),
                scale_alpha(color, alpha_scale),
            );
        }
    }
}

/// Paints only the reinforcement passes on top of an already-painted galley (e.g. `TextEdit`).
pub fn paint_weight_reinforcement(
    painter: &Painter,
    pos: Pos2,
    galley: &Arc<Galley>,
    color: Color32,
    weight: RefinelWeight,
    font_size: f32,
    has_native_weight: bool,
) {
    if has_native_weight {
        return;
    }
    for (dx, dy, alpha_scale) in weight.synthetic_reinforcement_passes(font_size) {
        painter.galley(
            pos + vec2(dx, dy),
            Arc::clone(galley),
            scale_alpha(color, alpha_scale),
        );
    }
}

pub fn scale_alpha(color: Color32, factor: f32) -> Color32 {
    let a = ((color.a() as f32) * factor).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

#[cfg(target_os = "macos")]
fn find_hiragino_file(fonts_dir: &Path, weight_tag: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(fonts_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s.contains("ヒラ") && s.contains("角") && s.contains(weight_tag) && s.ends_with(".ttc")
        {
            return Some(entry.path());
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn find_hiragino_rounded(fonts_dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(fonts_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s.contains("ヒラ") && s.contains("丸") && s.ends_with(".ttc") {
            return Some(entry.path());
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn find_hiragino_mincho(fonts_dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(fonts_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s.contains("ヒラ") && s.contains("明朝") && s.ends_with(".ttc") {
            return Some(entry.path());
        }
    }
    None
}

fn os_font_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/System/Library/Fonts/Supplemental"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(home).join("Library/Fonts"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(home).join(".local/share/fonts"));
        }
    }
    #[cfg(target_os = "windows")]
    {
        dirs.push(PathBuf::from("C:\\Windows\\Fonts"));
    }
    dirs
}

fn locate_os_font_file(requested: &str, prefer_bold: bool) -> Option<PathBuf> {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Direct alias support for Hiragino Sans on macOS.
    #[cfg(target_os = "macos")]
    if trimmed.eq_ignore_ascii_case("hiragino sans") {
        let dir = Path::new("/System/Library/Fonts");
        return find_hiragino_file(dir, if prefer_bold { "W6" } else { "W3" })
            .or_else(|| Some(dir.join("Hiragino Sans GB.ttc")).filter(|p| p.is_file()));
    }

    let compact = trimmed.to_ascii_lowercase().replace([' ', '-', '_'], "");
    let mut best_match: Option<(u8, PathBuf)> = None;

    for dir in os_font_search_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let stem_compact = stem.to_ascii_lowercase().replace([' ', '-', '_'], "");
            let is_italic = stem_compact.contains("italic") || stem_compact.contains("oblique");
            if is_italic {
                continue;
            }
            let is_bold = stem_compact.contains("bold");

            let score = if prefer_bold {
                if stem_compact == format!("{compact}bold") {
                    Some(100)
                } else if stem_compact.starts_with(&compact) && is_bold {
                    Some(90)
                } else {
                    None
                }
            } else if stem_compact == compact || stem_compact == format!("{compact}regular") {
                Some(100)
            } else if stem_compact.starts_with(&compact) && !is_bold {
                Some(80)
            } else if stem_compact.contains(&compact) && !is_bold {
                Some(60)
            } else {
                None
            };

            if let Some(sc) = score
                && best_match.as_ref().is_none_or(|(best_sc, _)| sc > *best_sc)
            {
                best_match = Some((sc, path));
            }
        }
    }

    best_match.map(|(_, p)| p)
}

fn discover_installed_font_names() -> Vec<String> {
    let mut names = HashSet::new();
    for dir in os_font_search_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem.starts_with('.') || stem.starts_with("LastResort") || stem.contains("Braille") {
                continue;
            }
            let cleaned = stem
                .trim_end_matches(" Bold Italic")
                .trim_end_matches(" Bold")
                .trim_end_matches(" Italic")
                .trim_end_matches("-Regular")
                .trim();
            if !cleaned.is_empty() {
                names.insert(cleaned.to_string());
            }
        }
    }
    let mut sorted: Vec<String> = names.into_iter().collect();
    sorted.sort();
    sorted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_font_loader_never_references_bundled_repo_fonts() {
        let registry = FontRegistry::probe_os_fonts();
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .expect("workspace root");

        for entry in registry.loaded_os_entries() {
            assert!(
                !entry.path.starts_with(repo_root),
                "font loader must never load bundled repo fonts: {:?}",
                entry.path
            );
            assert!(
                entry.path.is_absolute(),
                "OS font path must be absolute: {:?}",
                entry.path
            );
        }
    }

    #[test]
    fn all_six_weights_have_distinct_rendering_profiles() {
        let mut seen = Vec::new();
        for w in RefinelWeight::PRIMARY_SIX {
            let sig = (
                (w.optical_alpha_factor() * 100.0).round() as i32,
                w.synthetic_reinforcement_passes(18.0).len(),
            );
            assert!(
                !seen.contains(&sig) || matches!(w, RefinelWeight::Bold | RefinelWeight::Black),
                "weight {:?} overlapped unexpectedly",
                w
            );
            seen.push(sig);
        }
        assert!(
            RefinelWeight::Black.synthetic_reinforcement_passes(18.0).len()
                > RefinelWeight::Medium.synthetic_reinforcement_passes(18.0).len()
        );
    }

    #[test]
    fn weighted_preset_resolution_uses_registered_weight_families() {
        let mut registry = FontRegistry::probe_os_fonts();
        let weighted_fam = FontFamily::Name(Arc::from("serif:bold"));
        registry
            .defs
            .families
            .entry(weighted_fam.clone())
            .or_insert_with(|| vec!["os_serif".to_string()]);

        let (resolved, has_native) = registry.preset_family("serif", RefinelWeight::Bold);
        assert_eq!(resolved, weighted_fam);
        assert!(!has_native);

        #[cfg(target_os = "macos")]
        if registry.defs.font_data.contains_key("os_jp_w6") {
            let (fam, native) = registry.preset_family("rounded", RefinelWeight::Bold);
            assert_eq!(fam, FontFamily::Name(Arc::from("rounded:bold")));
            assert!(!native);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_japanese_fallback_fonts_have_baseline_tweak_calibrated() {
        let registry = FontRegistry::probe_os_fonts();
        if let Some(jp) = registry.defs.font_data.get("os_jp_w3") {
            assert!(
                jp.tweak.y_offset_factor > 0.15,
                "expected calibrated Japanese fallback y_offset_factor, got {}",
                jp.tweak.y_offset_factor
            );
            assert!(
                (0.80..=0.95).contains(&jp.tweak.scale),
                "expected calibrated Japanese fallback scale, got {}",
                jp.tweak.scale
            );
        }
    }
}
