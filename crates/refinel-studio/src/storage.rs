use crate::backend::InspectorPresentation;
use crate::theme::ColorSchemePreference;
use refinel_server::storage::{JsonFileStore, ModelCacheStore, StoragePaths};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const STUDIO_SETTINGS_SCHEMA_VERSION: u32 = 1;
pub const STUDIO_STATE_SCHEMA_VERSION: u32 = 1;
pub const MAX_RECENT_FILES: usize = 10;

pub const DEFAULT_WINDOW_WIDTH: f32 = 920.0;
pub const DEFAULT_WINDOW_HEIGHT: f32 = 620.0;
pub const MIN_WINDOW_WIDTH: f32 = 360.0;
pub const MIN_WINDOW_HEIGHT: f32 = 280.0;
pub const MAX_WINDOW_WIDTH: f32 = 4096.0;
pub const MAX_WINDOW_HEIGHT: f32 = 2560.0;
const MAX_POPOVER_OFFSET: f32 = 4000.0;

pub const UI_TEST_SCRIPT_ENV: &str = "REFINEL_UI_TEST_SCRIPT";

fn default_settings_schema_version() -> u32 {
    STUDIO_SETTINGS_SCHEMA_VERSION
}

fn default_state_schema_version() -> u32 {
    STUDIO_STATE_SCHEMA_VERSION
}

/// Persisted Studio UI preferences (`studio_settings.json`, `schema_version: 1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioSettings {
    #[serde(default = "default_settings_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub color_scheme_pref: ColorSchemePreference,
    #[serde(default)]
    pub inspector_presentation: InspectorPresentation,
    #[serde(default)]
    pub chat_presentation: InspectorPresentation,
    #[serde(default)]
    pub chat_open: bool,
    #[serde(default)]
    pub mock_mode: bool,
    #[serde(default)]
    pub ai_advanced_settings_open: bool,
}

impl Default for StudioSettings {
    fn default() -> Self {
        Self {
            schema_version: STUDIO_SETTINGS_SCHEMA_VERSION,
            color_scheme_pref: ColorSchemePreference::System,
            inspector_presentation: InspectorPresentation::Popover,
            chat_presentation: InspectorPresentation::Popover,
            chat_open: false,
            mock_mode: false,
            ai_advanced_settings_open: false,
        }
    }
}

/// Persisted Studio window & session state (`studio_state.json`, `schema_version: 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudioState {
    #[serde(default = "default_state_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub window_width: Option<f32>,
    #[serde(default)]
    pub window_height: Option<f32>,
    #[serde(default)]
    pub popover_offset: (f32, f32),
    #[serde(default)]
    pub chat_popover_offset: (f32, f32),
    #[serde(default)]
    pub recent_files: Vec<String>,
}

impl Default for StudioState {
    fn default() -> Self {
        Self {
            schema_version: STUDIO_STATE_SCHEMA_VERSION,
            window_width: None,
            window_height: None,
            popover_offset: (0.0, 0.0),
            chat_popover_offset: (0.0, 0.0),
            recent_files: Vec::new(),
        }
    }
}

impl StudioState {
    /// Records an opened `.rfl` file path at the front of `recent_files` (deduped, capped at 10).
    pub fn record_recent_file(&mut self, path: &Path) {
        let normalized = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.record_recent_file_str(&normalized.to_string_lossy());
    }

    pub fn record_recent_file_str(&mut self, path: &str) {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return;
        }
        self.recent_files.retain(|existing| existing != trimmed);
        self.recent_files.insert(0, trimmed.to_string());
        self.recent_files.truncate(MAX_RECENT_FILES);
    }

    pub fn sanitize(&mut self) {
        self.schema_version = STUDIO_STATE_SCHEMA_VERSION;
        self.window_width = self
            .window_width
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH));
        self.window_height = self
            .window_height
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT));
        self.popover_offset = sanitize_offset(self.popover_offset);
        self.chat_popover_offset = sanitize_offset(self.chat_popover_offset);

        let mut seen = HashSet::new();
        let mut deduped = Vec::with_capacity(self.recent_files.len().min(MAX_RECENT_FILES));
        for entry in self.recent_files.drain(..) {
            let trimmed = entry.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                deduped.push(trimmed.to_string());
                if deduped.len() >= MAX_RECENT_FILES {
                    break;
                }
            }
        }
        self.recent_files = deduped;
    }
}

fn sanitize_offset(offset: (f32, f32)) -> (f32, f32) {
    let x = if offset.0.is_finite() {
        offset.0.clamp(-MAX_POPOVER_OFFSET, MAX_POPOVER_OFFSET)
    } else {
        0.0
    };
    let y = if offset.1.is_finite() {
        offset.1.clamp(-MAX_POPOVER_OFFSET, MAX_POPOVER_OFFSET)
    } else {
        0.0
    };
    (x, y)
}

/// Computes the base window width to save by subtracting any temporary outward side-panel
/// expansion (`applied_side_panel_extra_w`) so restarting never inflates window width.
pub fn saved_base_window_width(viewport_width: f32, applied_side_panel_extra_w: f32) -> f32 {
    if !viewport_width.is_finite() || viewport_width <= 0.0 {
        return DEFAULT_WINDOW_WIDTH;
    }
    let extra = if applied_side_panel_extra_w.is_finite() {
        applied_side_panel_extra_w.max(0.0)
    } else {
        0.0
    };
    (viewport_width - extra).clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH)
}

/// Computes the sanitized window height to save.
pub fn saved_window_height(viewport_height: f32) -> f32 {
    if !viewport_height.is_finite() || viewport_height <= 0.0 {
        return DEFAULT_WINDOW_HEIGHT;
    }
    viewport_height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT)
}

/// Safely clamps restored window dimensions against minimum bounds, maximum sanity bounds,
/// and the active display's dimensions (when known).
pub fn clamp_restored_window_size(
    saved_width: Option<f32>,
    saved_height: Option<f32>,
    display_size: Option<(f32, f32)>,
) -> (f32, f32) {
    let max_w = display_size
        .map(|(w, _)| w)
        .filter(|w| w.is_finite() && *w > 0.0)
        .map(|w| w.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH))
        .unwrap_or(MAX_WINDOW_WIDTH);
    let max_h = display_size
        .map(|(_, h)| h)
        .filter(|h| h.is_finite() && *h > 0.0)
        .map(|h| h.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT))
        .unwrap_or(MAX_WINDOW_HEIGHT);

    let raw_w = saved_width
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(DEFAULT_WINDOW_WIDTH);
    let raw_h = saved_height
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(DEFAULT_WINDOW_HEIGHT);

    (
        raw_w.clamp(MIN_WINDOW_WIDTH, max_w),
        raw_h.clamp(MIN_WINDOW_HEIGHT, max_h),
    )
}

/// Computes initial `(open_width, open_height, applied_side_panel_extra_w)` at startup,
/// incorporating any startup outward side panel without exceeding display bounds.
pub fn initial_window_size_with_side_panel(
    saved_width: Option<f32>,
    saved_height: Option<f32>,
    startup_side_panel_extra_w: f32,
    display_size: Option<(f32, f32)>,
) -> (f32, f32, f32) {
    let (base_w, base_h) = clamp_restored_window_size(saved_width, saved_height, display_size);
    let extra = if startup_side_panel_extra_w.is_finite() {
        startup_side_panel_extra_w.max(0.0)
    } else {
        0.0
    };
    if extra <= 0.0 {
        return (base_w, base_h, 0.0);
    }
    let max_w = display_size
        .map(|(w, _)| w)
        .filter(|w| w.is_finite() && *w > 0.0)
        .map(|w| w.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH))
        .unwrap_or(MAX_WINDOW_WIDTH);
    let open_w = (base_w + extra).clamp(MIN_WINDOW_WIDTH, max_w);
    (open_w, base_h, extra)
}

pub fn is_ui_test_mode_from_env_val(val: Option<&str>) -> bool {
    val.is_some_and(|raw| !raw.trim().is_empty())
}

pub fn is_ui_test_mode() -> bool {
    is_ui_test_mode_from_env_val(std::env::var(UI_TEST_SCRIPT_ENV).ok().as_deref())
}

/// Local persistence handle for Studio UI settings, window/popover state, and model cache.
/// Automatically disables all disk reads/writes when `REFINEL_UI_TEST_SCRIPT` is set so
/// automated UI tests remain deterministic.
#[derive(Debug, Clone)]
pub struct StudioStorage {
    paths: Option<StoragePaths>,
    enabled: bool,
}

impl StudioStorage {
    pub fn from_env() -> Self {
        Self::from_env_with_reader(|k| std::env::var(k).ok(), StoragePaths::from_env())
    }

    pub fn from_env_with_reader(
        get_env: impl Fn(&str) -> Option<String>,
        paths: Option<StoragePaths>,
    ) -> Self {
        if is_ui_test_mode_from_env_val(get_env(UI_TEST_SCRIPT_ENV).as_deref()) {
            Self::disabled()
        } else {
            Self {
                paths,
                enabled: true,
            }
        }
    }

    pub fn from_paths(paths: StoragePaths, enabled: bool) -> Self {
        if enabled {
            Self {
                paths: Some(paths),
                enabled: true,
            }
        } else {
            Self::disabled()
        }
    }

    pub fn disabled() -> Self {
        Self {
            paths: None,
            enabled: false,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled && self.paths.is_some()
    }

    pub fn settings_path(&self) -> Option<PathBuf> {
        if !self.enabled {
            return None;
        }
        self.paths.as_ref().map(StoragePaths::studio_settings_path)
    }

    pub fn state_path(&self) -> Option<PathBuf> {
        if !self.enabled {
            return None;
        }
        self.paths.as_ref().map(StoragePaths::studio_state_path)
    }

    pub fn model_cache_store(&self) -> Option<ModelCacheStore> {
        if !self.enabled {
            return None;
        }
        self.paths.as_ref().map(ModelCacheStore::from_paths)
    }

    pub fn load_settings(&self) -> StudioSettings {
        let Some(path) = self.settings_path() else {
            return StudioSettings::default();
        };
        let mut loaded: StudioSettings = JsonFileStore::load_or_default(&path);
        loaded.schema_version = STUDIO_SETTINGS_SCHEMA_VERSION;
        loaded
    }

    pub fn save_settings(&self, settings: &StudioSettings) -> Result<(), String> {
        let Some(path) = self.settings_path() else {
            return Ok(());
        };
        let mut normalized = settings.clone();
        normalized.schema_version = STUDIO_SETTINGS_SCHEMA_VERSION;
        JsonFileStore::write_atomic(&path, &normalized)
    }

    pub fn load_state(&self) -> StudioState {
        let Some(path) = self.state_path() else {
            return StudioState::default();
        };
        let mut loaded: StudioState = JsonFileStore::load_or_default(&path);
        loaded.sanitize();
        loaded
    }

    pub fn save_state(&self, state: &StudioState) -> Result<(), String> {
        let Some(path) = self.state_path() else {
            return Ok(());
        };
        let mut normalized = state.clone();
        normalized.sanitize();
        JsonFileStore::write_atomic(&path, &normalized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_storage_paths(label: &str) -> (PathBuf, StoragePaths) {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "refinel-studio-storage-test-{}-{}-{seq}",
            label,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create temp dir");
        let paths = StoragePaths::with_base_dir(&root);
        (root, paths)
    }

    #[test]
    fn studio_settings_and_state_roundtrip_with_recent_files_dedup_and_cap() {
        let (root, paths) = temp_storage_paths("roundtrip");
        let storage = StudioStorage::from_paths(paths.clone(), true);

        let settings = StudioSettings {
            schema_version: STUDIO_SETTINGS_SCHEMA_VERSION,
            color_scheme_pref: ColorSchemePreference::Dark,
            inspector_presentation: InspectorPresentation::SidePanel,
            chat_presentation: InspectorPresentation::SidePanel,
            chat_open: true,
            mock_mode: true,
            ai_advanced_settings_open: true,
        };
        storage.save_settings(&settings).expect("save settings");
        let reloaded_settings = storage.load_settings();
        assert_eq!(reloaded_settings, settings);

        let raw_settings =
            std::fs::read_to_string(paths.studio_settings_path()).expect("read settings json");
        let val: serde_json::Value = serde_json::from_str(&raw_settings).expect("valid json");
        assert_eq!(val["schema_version"], 1);
        assert_eq!(val["color_scheme_pref"], "dark");
        assert_eq!(val["inspector_presentation"], "side_panel");
        assert_eq!(val["chat_presentation"], "side_panel");

        let mut state = StudioState {
            schema_version: STUDIO_STATE_SCHEMA_VERSION,
            window_width: Some(1120.0),
            window_height: Some(740.0),
            popover_offset: (24.0, -16.0),
            chat_popover_offset: (-12.0, 32.0),
            recent_files: Vec::new(),
        };
        for idx in 0..12 {
            state.record_recent_file_str(&format!("/tmp/project_{idx}.rfl"));
        }
        // Re-opening an older file moves it to the front without duplicating.
        state.record_recent_file_str("/tmp/project_5.rfl");
        assert_eq!(state.recent_files.len(), MAX_RECENT_FILES);
        assert_eq!(state.recent_files[0], "/tmp/project_5.rfl");
        assert_eq!(state.recent_files[1], "/tmp/project_11.rfl");
        assert_eq!(
            state
                .recent_files
                .iter()
                .filter(|p| p.as_str() == "/tmp/project_5.rfl")
                .count(),
            1
        );

        storage.save_state(&state).expect("save state");
        let reloaded_state = storage.load_state();
        assert_eq!(reloaded_state, state);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn window_width_subtracts_applied_side_panel_extra_and_clamps_bounds() {
        // Base 920 + left AI side panel 356 -> saves back as 920 (no inflation across restarts).
        assert_eq!(saved_base_window_width(920.0 + 356.0, 356.0), 920.0);
        // Base 920 + left 356 + right inspector 336 -> saves back as 920.
        assert_eq!(saved_base_window_width(920.0 + 356.0 + 336.0, 692.0), 920.0);
        // Very small viewport clamps safely to MIN_WINDOW_WIDTH.
        assert_eq!(saved_base_window_width(400.0, 356.0), MIN_WINDOW_WIDTH);
        // Non-finite values fall back safely.
        assert_eq!(
            saved_base_window_width(f32::NAN, 356.0),
            DEFAULT_WINDOW_WIDTH
        );
        assert_eq!(saved_window_height(f32::INFINITY), DEFAULT_WINDOW_HEIGHT);

        // Restored bounds clamp safely to display dimensions and minimums.
        assert_eq!(
            clamp_restored_window_size(Some(2400.0), Some(1800.0), Some((1440.0, 900.0))),
            (1440.0, 900.0)
        );
        assert_eq!(
            clamp_restored_window_size(Some(120.0), Some(100.0), Some((1440.0, 900.0))),
            (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
        );
        assert_eq!(
            clamp_restored_window_size(None, Some(-50.0), Some((1440.0, 900.0))),
            (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)
        );

        // Startup with left AI side panel opens at base + extra and tracks exact applied extra.
        assert_eq!(
            initial_window_size_with_side_panel(
                Some(920.0),
                Some(620.0),
                356.0,
                Some((1728.0, 1117.0)),
            ),
            (1276.0, 620.0, 356.0)
        );
        // And saving from that opened width subtracts back to the exact original base width!
        let (open_w, _, applied_extra) = initial_window_size_with_side_panel(
            Some(920.0),
            Some(620.0),
            356.0,
            Some((1728.0, 1117.0)),
        );
        assert_eq!(saved_base_window_width(open_w, applied_extra), 920.0);
    }

    #[test]
    fn ui_test_script_env_disables_reading_and_writing_local_studio_storage() {
        let (root, paths) = temp_storage_paths("ui-test-isolation");
        let enabled = StudioStorage::from_paths(paths.clone(), true);

        let custom_settings = StudioSettings {
            color_scheme_pref: ColorSchemePreference::Dark,
            chat_open: true,
            mock_mode: true,
            ..Default::default()
        };
        let custom_state = StudioState {
            window_width: Some(1280.0),
            window_height: Some(800.0),
            popover_offset: (50.0, 60.0),
            chat_popover_offset: (10.0, 20.0),
            recent_files: vec!["/tmp/a.rfl".to_string()],
            ..Default::default()
        };
        enabled.save_settings(&custom_settings).expect("seed settings");
        enabled.save_state(&custom_state).expect("seed state");

        // When REFINEL_UI_TEST_SCRIPT is set, storage ignores seeded disk files and never writes.
        let isolated = StudioStorage::from_env_with_reader(
            |key| {
                if key == UI_TEST_SCRIPT_ENV {
                    Some("/tmp/test_script.json".to_string())
                } else {
                    None
                }
            },
            Some(paths.clone()),
        );
        assert!(!isolated.is_enabled());
        assert!(isolated.model_cache_store().is_none());
        assert_eq!(isolated.load_settings(), StudioSettings::default());
        assert_eq!(isolated.load_state(), StudioState::default());

        // Attempting to write while isolated must be a no-op that preserves on-disk files.
        isolated
            .save_settings(&StudioSettings {
                color_scheme_pref: ColorSchemePreference::Light,
                ..Default::default()
            })
            .expect("no-op save settings");
        isolated
            .save_state(&StudioState {
                window_width: Some(500.0),
                ..Default::default()
            })
            .expect("no-op save state");

        assert_eq!(enabled.load_settings(), custom_settings);
        assert_eq!(enabled.load_state(), custom_state);

        // Blank REFINEL_UI_TEST_SCRIPT does NOT disable storage.
        let normal = StudioStorage::from_env_with_reader(
            |key| {
                if key == UI_TEST_SCRIPT_ENV {
                    Some("   ".to_string())
                } else {
                    None
                }
            },
            Some(paths),
        );
        assert!(normal.is_enabled());
        assert_eq!(normal.load_settings(), custom_settings);

        let _ = std::fs::remove_dir_all(&root);
    }
}
