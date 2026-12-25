use crate::backend::{InspectorPresentation, RightDockTab};
use crate::theme::ColorSchemePreference;
use crate::viewport::ViewportConfig;
use refinel_core::ast::TokenCategory;
use refinel_core::{RewriteOp, RuntimeValue};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum TestStep {
    WaitConnected {
        timeout_ms: u64,
    },
    ResizeWindow {
        width: f32,
        height: f32,
    },
    SetState {
        name: String,
        value: RuntimeValue,
    },
    SelectScreen {
        screen: String,
    },
    NavigateBack,
    InvokeAction {
        name: String,
        times: usize,
    },
    CommitEdit {
        ops: Vec<RewriteOp>,
    },
    SetEditMode {
        enabled: bool,
    },
    SimulateModifiers {
        alt: bool,
    },
    SimulateClickNode {
        node_id: String,
        alt: bool,
    },
    SimulateDoubleClickNode {
        node_id: String,
        alt: bool,
    },
    SimulateRightClickNode {
        node_id: String,
    },
    SimulateClickContextMenuDelete,
    SimulateClickContextMenuDecompose,
    SimulateClickPoint {
        x: f64,
        y: f64,
    },
    SimulateDragPoint {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    SimulateSpacingHandle {
        kind: String,
        mode: String,
        dx: f64,
        dy: f64,
    },
    FocusInspectorInput {
        key: String,
    },
    AssertState {
        is_option_held: Option<bool>,
        is_edit_mode: Option<bool>,
        selected_node_id: Option<Option<String>>,
        inline_edit_node_id: Option<Option<String>>,
        inline_edit_text: Option<String>,
        count: Option<i64>,
        tasks_len: Option<usize>,
        draft_title: Option<String>,
        error_message: Option<String>,
        input_target: Option<String>,
        input_text: Option<String>,
        window_width: Option<f32>,
        window_height: Option<f32>,
        viewport_mode: Option<String>,
        viewport_width: Option<u32>,
        viewport_height: Option<u32>,
        viewport_menu_open: Option<bool>,
        toast: Option<String>,
        animation_paused: Option<bool>,
        motion_keyframe_count: Option<usize>,
        motion_selected_keyframe: Option<usize>,
        motion_animate: Option<Option<String>>,
        motion_keyframes: Option<String>,
        motion_easing: Option<String>,
        screen: Option<String>,
        can_go_back: Option<bool>,
        node_exists: Option<String>,
        node_absent: Option<String>,
        context_menu_open: Option<bool>,
    },
    AssertNodeSize {
        node_id: String,
        width: Option<f32>,
        height: Option<f32>,
        tolerance: f32,
    },
    SimulateEnterKey,
    SimulateBackspaceKey,
    Undo,
    RestartStudio,
    SetTheme {
        pref: ColorSchemePreference,
    },
    SetViewport {
        config: ViewportConfig,
    },
    SetViewportMenuOpen {
        open: bool,
    },
    RotateViewport,
    SetPresentation {
        presentation: InspectorPresentation,
    },
    SelectNode {
        node_id: Option<String>,
    },
    SelectEditPane {
        pane: String,
    },
    SelectStyle {
        style: String,
    },
    SelectNodeState {
        state: Option<String>,
    },
    ToggleStateMenu {
        open: bool,
    },
    ToggleStatePropMenu {
        open: bool,
    },
    TogglePropStateOverride {
        prop: String,
        enabled: bool,
    },
    SelectCategory {
        category: String,
    },
    ExpandColorPicker {
        prop: String,
    },
    ExpandThemeColor {
        token: String,
        mode: String,
    },
    ExpandThemeMenu {
        category: TokenCategory,
        open: bool,
    },
    SelectThemeToken {
        category: TokenCategory,
        token: String,
    },
    AddThemeToken {
        category: TokenCategory,
    },
    DeleteThemeToken {
        category: TokenCategory,
        token: String,
    },
    ExpandFontMenu {
        open: bool,
    },
    ExpandIconMenu {
        open: bool,
    },
    SimulateScrollFontDrawer {
        target: String,
        delta_y: f32,
        y_fraction: f32,
        steps: usize,
    },
    AssertFontDrawerScroll {
        min_font_scroll_y: Option<f32>,
        max_font_scroll_y: Option<f32>,
        min_inspector_scroll_y: Option<f32>,
        max_inspector_scroll_y: Option<f32>,
    },
    ScrollInspector {
        offset_y: f32,
    },
    MotionSelectKeyframe {
        index: usize,
    },
    MotionAddKeyframe,
    MotionRemoveKeyframe,
    MotionConvertCustom,
    MotionSetCurve {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    },
    MotionTogglePause,
    MotionReplay,
    OpenContextMenu {
        node_id: String,
    },
    CloseContextMenu,
    SetChatPresentation {
        presentation: InspectorPresentation,
    },
    SetRightDockTab {
        tab: RightDockTab,
    },
    ScrollChat {
        offset_y: f32,
    },
    SetAiSettingsOpen {
        open: bool,
    },
    OpenComponentTab {
        name: String,
    },
    OpenScreenTab {
        name: String,
    },
    SwitchTab {
        index: usize,
    },
    CloseTab {
        index: usize,
    },
    ToggleWorkspacePicker {
        open: bool,
    },
    SetLeftDrawer {
        drawer: crate::backend::LeftDrawerKind,
    },
    SetLeftDrawerPinned {
        pinned: bool,
    },
    HoverPreviewTarget {
        kind: String,
        name: String,
    },
    ClearHoverPreview,
    ConfirmDrawerTarget {
        kind: String,
        name: String,
    },
    CreateComponent {
        name: String,
    },
    SetInputText {
        target: String,
        text: String,
        focus: bool,
    },
    SendChat {
        prompt: String,
    },
    WaitChatIdle {
        timeout_ms: u64,
    },
    WaitSettled {
        min_frames: u32,
        extra_ms: u64,
    },
    WaitVariants {
        active: bool,
        timeout_ms: u64,
    },
    CaptureSck {
        capture_bin: String,
        out_path: String,
    },
    SignalAndWait {
        ready_file: PathBuf,
        continue_file: PathBuf,
        timeout_ms: u64,
    },
    Exit,
}

pub enum ActiveStepState {
    Idle,
    Waiting {
        started: Instant,
        frames: u32,
    },
    Capturing {
        rx: mpsc::Receiver<Result<String, String>>,
    },
}

/// Opt-in automated UI test driver activated ONLY when `REFINEL_UI_TEST_SCRIPT=<json_path>` is set.
/// Drives real frame-by-frame GPUI Studio states and captures 2x Retina macOS screenshots via ScreenCaptureKit.
pub struct UiTestDriver {
    steps: Vec<TestStep>,
    index: usize,
    state: ActiveStepState,
}

impl UiTestDriver {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var("REFINEL_UI_TEST_SCRIPT").ok()?;
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return None;
        }
        let raw = match std::fs::read_to_string(trimmed) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("[ui-test] failed to read script '{trimmed}': {err}");
                return None;
            }
        };
        match parse_script(&raw) {
            Ok(steps) => Some(Self {
                steps,
                index: 0,
                state: ActiveStepState::Idle,
            }),
            Err(err) => {
                eprintln!("[ui-test] invalid script '{trimmed}': {err}");
                None
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.index < self.steps.len()
    }

    pub fn current_step(&self) -> Option<TestStep> {
        self.steps.get(self.index).cloned()
    }

    pub fn advance(&mut self) {
        self.index += 1;
        self.state = ActiveStepState::Idle;
    }

    pub fn poll_wait_condition(&mut self, satisfied: bool, timeout_ms: u64, label: &str) {
        match &mut self.state {
            ActiveStepState::Idle => {
                if satisfied {
                    self.advance();
                } else {
                    self.state = ActiveStepState::Waiting {
                        started: Instant::now(),
                        frames: 0,
                    };
                }
            }
            ActiveStepState::Waiting { started, .. } => {
                if satisfied {
                    self.advance();
                } else if started.elapsed() >= Duration::from_millis(timeout_ms) {
                    eprintln!("[ui-test] timed out waiting for {label}");
                    self.advance();
                }
            }
            ActiveStepState::Capturing { .. } => {}
        }
    }

    pub fn poll_wait_settled(&mut self, motion_active: bool, min_frames: u32, extra_ms: u64) {
        match &mut self.state {
            ActiveStepState::Idle => {
                self.state = ActiveStepState::Waiting {
                    started: Instant::now(),
                    frames: 1,
                };
            }
            ActiveStepState::Waiting { started, frames } => {
                *frames += 1;
                let settled = !motion_active
                    && *frames >= min_frames
                    && started.elapsed() >= Duration::from_millis(extra_ms);
                let timed_out = started.elapsed() >= Duration::from_millis(extra_ms + 3000);
                if settled || timed_out {
                    self.advance();
                }
            }
            ActiveStepState::Capturing { .. } => {}
        }
    }

    pub fn poll_capture(&mut self, capture_bin: String, out_path: String) {
        match &self.state {
            ActiveStepState::Idle => {
                let pid = std::process::id().to_string();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let res = if capture_bin.ends_with(".swift") {
                        Command::new("swift")
                            .arg(&capture_bin)
                            .arg("--pid")
                            .arg(&pid)
                            .arg("--out")
                            .arg(&out_path)
                            .output()
                    } else {
                        Command::new(&capture_bin)
                            .arg("--pid")
                            .arg(&pid)
                            .arg("--out")
                            .arg(&out_path)
                            .output()
                    };
                    match res {
                        Ok(output) if output.status.success() => {
                            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                            let _ = tx.send(Ok(stdout));
                        }
                        Ok(output) => {
                            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                            let _ = tx.send(Err(format!("capture failed: {stderr}")));
                        }
                        Err(err) => {
                            let _ = tx.send(Err(format!("spawn failed: {err}")));
                        }
                    }
                });
                self.state = ActiveStepState::Capturing { rx };
            }
            ActiveStepState::Capturing { rx } => {
                if let Ok(result) = rx.try_recv() {
                    match result {
                        Ok(info) => eprintln!("[ui-test] {info}"),
                        Err(err) => eprintln!("[ui-test] {err}"),
                    }
                    self.advance();
                }
            }
            ActiveStepState::Waiting { .. } => {}
        }
    }

    pub fn poll_signal_and_wait(
        &mut self,
        ready_file: &PathBuf,
        continue_file: &PathBuf,
        timeout_ms: u64,
    ) {
        match &mut self.state {
            ActiveStepState::Idle => {
                let _ = std::fs::write(ready_file, "ready\n");
                self.state = ActiveStepState::Waiting {
                    started: Instant::now(),
                    frames: 0,
                };
            }
            ActiveStepState::Waiting { started, .. } => {
                if continue_file.exists() {
                    let _ = std::fs::remove_file(continue_file);
                    self.advance();
                } else if started.elapsed() >= Duration::from_millis(timeout_ms) {
                    eprintln!(
                        "[ui-test] timed out waiting for continue file '{}'",
                        continue_file.display()
                    );
                    self.advance();
                }
            }
            ActiveStepState::Capturing { .. } => {}
        }
    }
}

pub fn parse_script(raw: &str) -> Result<Vec<TestStep>, String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let arr = val
        .as_array()
        .ok_or_else(|| "script root must be a JSON array".to_string())?;
    let mut steps = Vec::with_capacity(arr.len());
    for item in arr {
        let action = item
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| "step missing 'action'".to_string())?;
        let step = match action {
            "wait_connected" => TestStep::WaitConnected {
                timeout_ms: item
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(8000),
            },
            "resize_window" => TestStep::ResizeWindow {
                width: item.get("width").and_then(Value::as_f64).unwrap_or(920.0) as f32,
                height: item.get("height").and_then(Value::as_f64).unwrap_or(620.0) as f32,
            },
            "set_state" => {
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "set_state missing 'name'".to_string())?
                    .to_string();
                let v = item
                    .get("value")
                    .ok_or_else(|| "set_state missing 'value'".to_string())?;
                let value = if let Some(s) = v.as_str() {
                    RuntimeValue::Str(s.to_string())
                } else if let Some(b) = v.as_bool() {
                    RuntimeValue::Bool(b)
                } else if let Some(n) = v.as_i64() {
                    RuntimeValue::Int(n)
                } else if let Some(f) = v.as_f64() {
                    RuntimeValue::Float(f)
                } else {
                    RuntimeValue::Str(v.to_string())
                };
                TestStep::SetState { name, value }
            }
            "invoke_action" => TestStep::InvokeAction {
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "invoke_action missing 'name'".to_string())?
                    .to_string(),
                times: item.get("times").and_then(Value::as_u64).unwrap_or(1) as usize,
            },
            "commit_edit" => {
                let ops_val = item
                    .get("ops")
                    .ok_or_else(|| "commit_edit missing 'ops'".to_string())?;
                let ops: Vec<RewriteOp> =
                    serde_json::from_value(ops_val.clone()).map_err(|e| e.to_string())?;
                TestStep::CommitEdit { ops }
            }
            "set_edit_mode" => TestStep::SetEditMode {
                enabled: item.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            },
            "simulate_modifiers" => TestStep::SimulateModifiers {
                alt: item.get("alt").and_then(Value::as_bool).unwrap_or(false),
            },
            "simulate_click_node" => TestStep::SimulateClickNode {
                node_id: item
                    .get("node_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "simulate_click_node missing 'node_id'".to_string())?
                    .to_string(),
                alt: item.get("alt").and_then(Value::as_bool).unwrap_or(false),
            },
            "simulate_double_click_node" => TestStep::SimulateDoubleClickNode {
                node_id: item
                    .get("node_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "simulate_double_click_node missing 'node_id'".to_string())?
                    .to_string(),
                alt: item.get("alt").and_then(Value::as_bool).unwrap_or(false),
            },
            "simulate_right_click_node" => TestStep::SimulateRightClickNode {
                node_id: item
                    .get("node_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "simulate_right_click_node missing 'node_id'".to_string())?
                    .to_string(),
            },
            "simulate_click_context_menu_delete" => TestStep::SimulateClickContextMenuDelete,
            "simulate_click_context_menu_decompose" => TestStep::SimulateClickContextMenuDecompose,
            "simulate_click_point" => TestStep::SimulateClickPoint {
                x: item
                    .get("x")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "simulate_click_point missing 'x'".to_string())?,
                y: item
                    .get("y")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "simulate_click_point missing 'y'".to_string())?,
            },
            "simulate_drag_point" => TestStep::SimulateDragPoint {
                x1: item
                    .get("x1")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "simulate_drag_point missing 'x1'".to_string())?,
                y1: item
                    .get("y1")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "simulate_drag_point missing 'y1'".to_string())?,
                x2: item
                    .get("x2")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "simulate_drag_point missing 'x2'".to_string())?,
                y2: item
                    .get("y2")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "simulate_drag_point missing 'y2'".to_string())?,
            },
            "simulate_spacing_handle" => TestStep::SimulateSpacingHandle {
                kind: item
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("padding")
                    .to_string(),
                mode: item
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("hover")
                    .to_string(),
                dx: item.get("dx").and_then(Value::as_f64).unwrap_or(0.0),
                dy: item.get("dy").and_then(Value::as_f64).unwrap_or(0.0),
            },
            "focus_inspector_input" => TestStep::FocusInspectorInput {
                key: item
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "focus_inspector_input missing 'key'".to_string())?
                    .to_string(),
            },
            "assert_state" => TestStep::AssertState {
                is_option_held: item.get("is_option_held").and_then(Value::as_bool),
                is_edit_mode: item.get("is_edit_mode").and_then(Value::as_bool),
                selected_node_id: item
                    .get("selected_node_id")
                    .map(|v| v.as_str().map(ToOwned::to_owned)),
                inline_edit_node_id: item
                    .get("inline_edit_node_id")
                    .map(|v| v.as_str().map(ToOwned::to_owned)),
                inline_edit_text: item
                    .get("inline_edit_text")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                count: item.get("count").and_then(Value::as_i64),
                tasks_len: item
                    .get("tasks_len")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize),
                draft_title: item
                    .get("draft_title")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                error_message: item
                    .get("error_message")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                input_target: item
                    .get("input_target")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                input_text: item
                    .get("input_text")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                window_width: item
                    .get("window_width")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32),
                window_height: item
                    .get("window_height")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32),
                viewport_mode: item
                    .get("viewport_mode")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                viewport_width: item
                    .get("viewport_width")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32),
                viewport_height: item
                    .get("viewport_height")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32),
                viewport_menu_open: item.get("viewport_menu_open").and_then(Value::as_bool),
                toast: item
                    .get("toast")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                animation_paused: item.get("animation_paused").and_then(Value::as_bool),
                motion_keyframe_count: item
                    .get("motion_keyframe_count")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize),
                motion_selected_keyframe: item
                    .get("motion_selected_keyframe")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize),
                motion_animate: item
                    .get("motion_animate")
                    .map(|v| v.as_str().map(ToOwned::to_owned)),
                motion_keyframes: item
                    .get("motion_keyframes")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                motion_easing: item
                    .get("motion_easing")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                screen: item
                    .get("screen")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                can_go_back: item.get("can_go_back").and_then(Value::as_bool),
                node_exists: item
                    .get("node_exists")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                node_absent: item
                    .get("node_absent")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                context_menu_open: item.get("context_menu_open").and_then(Value::as_bool),
            },
            "select_screen" => TestStep::SelectScreen {
                screen: item
                    .get("screen")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "select_screen missing 'screen'".to_string())?
                    .to_string(),
            },
            "navigate_back" => TestStep::NavigateBack,
            "assert_node_size" => TestStep::AssertNodeSize {
                node_id: item
                    .get("node_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "assert_node_size missing 'node_id'".to_string())?
                    .to_string(),
                width: item.get("width").and_then(Value::as_f64).map(|v| v as f32),
                height: item.get("height").and_then(Value::as_f64).map(|v| v as f32),
                tolerance: item.get("tolerance").and_then(Value::as_f64).unwrap_or(0.5) as f32,
            },
            "simulate_enter_key" => TestStep::SimulateEnterKey,
            "simulate_backspace_key" => TestStep::SimulateBackspaceKey,
            "undo" => TestStep::Undo,
            "restart_studio" => TestStep::RestartStudio,
            "set_theme" => {
                let mode = item.get("mode").and_then(Value::as_str).unwrap_or("dark");
                let pref = match mode {
                    "light" => ColorSchemePreference::Light,
                    "dark" => ColorSchemePreference::Dark,
                    _ => ColorSchemePreference::System,
                };
                TestStep::SetTheme { pref }
            }
            "set_viewport" => {
                let mode = item.get("mode").and_then(Value::as_str).unwrap_or("full");
                let config = match mode {
                    "responsive" => ViewportConfig::Responsive {
                        width: item
                            .get("width")
                            .and_then(Value::as_u64)
                            .unwrap_or(crate::viewport::DEFAULT_RESPONSIVE_WIDTH as u64)
                            as u32,
                        height: item
                            .get("height")
                            .and_then(Value::as_u64)
                            .unwrap_or(crate::viewport::DEFAULT_RESPONSIVE_HEIGHT as u64)
                            as u32,
                    }
                    .sanitized(),
                    "preset" => ViewportConfig::Preset {
                        id: item
                            .get("preset_id")
                            .and_then(Value::as_str)
                            .unwrap_or("iphone_16")
                            .to_string(),
                        landscape: item
                            .get("landscape")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    }
                    .sanitized(),
                    _ => ViewportConfig::Full,
                };
                TestStep::SetViewport { config }
            }
            "set_viewport_menu_open" => TestStep::SetViewportMenuOpen {
                open: item.get("open").and_then(Value::as_bool).unwrap_or(true),
            },
            "rotate_viewport" => TestStep::RotateViewport,
            "set_presentation" => {
                let mode = item
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("popover");
                let presentation = match mode {
                    "side_panel" | "sidepanel" => InspectorPresentation::SidePanel,
                    _ => InspectorPresentation::Popover,
                };
                TestStep::SetPresentation { presentation }
            }
            "select_node" => TestStep::SelectNode {
                node_id: item
                    .get("node_id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
            },
            "select_edit_pane" => TestStep::SelectEditPane {
                pane: item
                    .get("pane")
                    .and_then(Value::as_str)
                    .unwrap_or("element")
                    .to_string(),
            },
            "select_style" => TestStep::SelectStyle {
                style: item
                    .get("style")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            },
            "select_node_state" => TestStep::SelectNodeState {
                state: item
                    .get("state")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("base"))
                    .map(String::from),
            },
            "toggle_state_menu" => TestStep::ToggleStateMenu {
                open: item.get("open").and_then(Value::as_bool).unwrap_or(true),
            },
            "toggle_state_prop_menu" => TestStep::ToggleStatePropMenu {
                open: item.get("open").and_then(Value::as_bool).unwrap_or(true),
            },
            "toggle_prop_state_override" => TestStep::TogglePropStateOverride {
                prop: item
                    .get("prop")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                enabled: item.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            },
            "select_category" => TestStep::SelectCategory {
                category: item
                    .get("category")
                    .and_then(Value::as_str)
                    .unwrap_or("text")
                    .to_string(),
            },
            "expand_color_picker" => TestStep::ExpandColorPicker {
                prop: item
                    .get("prop")
                    .and_then(Value::as_str)
                    .unwrap_or("color")
                    .to_string(),
            },
            "expand_theme_color" => TestStep::ExpandThemeColor {
                token: item
                    .get("token")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "expand_theme_color missing 'token'".to_string())?
                    .to_string(),
                mode: item
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("light")
                    .to_string(),
            },
            "expand_theme_menu" => TestStep::ExpandThemeMenu {
                category: parse_test_token_category(
                    item.get("category")
                        .and_then(Value::as_str)
                        .unwrap_or("space"),
                )?,
                open: item.get("open").and_then(Value::as_bool).unwrap_or(true),
            },
            "select_theme_token" => TestStep::SelectThemeToken {
                category: parse_test_token_category(
                    item.get("category")
                        .and_then(Value::as_str)
                        .unwrap_or("space"),
                )?,
                token: item
                    .get("token")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "select_theme_token missing 'token'".to_string())?
                    .to_string(),
            },
            "add_theme_token" => TestStep::AddThemeToken {
                category: parse_test_token_category(
                    item.get("category")
                        .and_then(Value::as_str)
                        .unwrap_or("space"),
                )?,
            },
            "delete_theme_token" => TestStep::DeleteThemeToken {
                category: parse_test_token_category(
                    item.get("category")
                        .and_then(Value::as_str)
                        .unwrap_or("space"),
                )?,
                token: item
                    .get("token")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "delete_theme_token missing 'token'".to_string())?
                    .to_string(),
            },
            "expand_icon_menu" => TestStep::ExpandIconMenu {
                open: item.get("open").and_then(Value::as_bool).unwrap_or(true),
            },
            "expand_font_menu" => TestStep::ExpandFontMenu {
                open: item.get("open").and_then(Value::as_bool).unwrap_or(true),
            },
            "simulate_scroll_font_drawer" => TestStep::SimulateScrollFontDrawer {
                target: item
                    .get("target")
                    .and_then(Value::as_str)
                    .unwrap_or("font_drawer")
                    .to_string(),
                delta_y: item.get("delta_y").and_then(Value::as_f64).unwrap_or(-40.0) as f32,
                y_fraction: item
                    .get("y_fraction")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.5) as f32,
                steps: item.get("steps").and_then(Value::as_u64).unwrap_or(1) as usize,
            },
            "assert_font_drawer_scroll" => TestStep::AssertFontDrawerScroll {
                min_font_scroll_y: item
                    .get("min_font_scroll_y")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32),
                max_font_scroll_y: item
                    .get("max_font_scroll_y")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32),
                min_inspector_scroll_y: item
                    .get("min_inspector_scroll_y")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32),
                max_inspector_scroll_y: item
                    .get("max_inspector_scroll_y")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32),
            },
            "scroll_inspector" => TestStep::ScrollInspector {
                offset_y: item.get("offset_y").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            },
            "select_motion_keyframe" => TestStep::MotionSelectKeyframe {
                index: item
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "select_motion_keyframe missing 'index'".to_string())?
                    as usize,
            },
            "add_motion_keyframe" => TestStep::MotionAddKeyframe,
            "open_component_tab" => TestStep::OpenComponentTab {
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "open_component_tab missing 'name'".to_string())?
                    .to_string(),
            },
            "open_screen_tab" => TestStep::OpenScreenTab {
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "open_screen_tab missing 'name'".to_string())?
                    .to_string(),
            },
            "switch_tab" => TestStep::SwitchTab {
                index: item.get("index").and_then(Value::as_u64).unwrap_or(0) as usize,
            },
            "close_tab" => TestStep::CloseTab {
                index: item.get("index").and_then(Value::as_u64).unwrap_or(1) as usize,
            },
            "toggle_workspace_picker" => TestStep::ToggleWorkspacePicker {
                open: item.get("open").and_then(Value::as_bool).unwrap_or(true),
            },
            "set_left_drawer" => {
                let raw = item
                    .get("drawer")
                    .and_then(Value::as_str)
                    .unwrap_or("none");
                let drawer = crate::backend::LeftDrawerKind::parse(raw)
                    .unwrap_or(crate::backend::LeftDrawerKind::None);
                TestStep::SetLeftDrawer { drawer }
            }
            "set_left_drawer_pinned" => TestStep::SetLeftDrawerPinned {
                pinned: item.get("pinned").and_then(Value::as_bool).unwrap_or(false),
            },
            "hover_preview_target" => TestStep::HoverPreviewTarget {
                kind: item
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("screen")
                    .to_string(),
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "hover_preview_target missing 'name'".to_string())?
                    .to_string(),
            },
            "clear_hover_preview" => TestStep::ClearHoverPreview,
            "confirm_drawer_target" => TestStep::ConfirmDrawerTarget {
                kind: item
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("screen")
                    .to_string(),
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "confirm_drawer_target missing 'name'".to_string())?
                    .to_string(),
            },
            "create_component" => TestStep::CreateComponent {
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "create_component missing 'name'".to_string())?
                    .to_string(),
            },
            "remove_motion_keyframe" => TestStep::MotionRemoveKeyframe,
            "convert_motion_to_custom" => TestStep::MotionConvertCustom,
            "set_motion_curve" => TestStep::MotionSetCurve {
                x1: item.get("x1").and_then(Value::as_f64).unwrap_or(0.33) as f32,
                y1: item.get("y1").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                x2: item.get("x2").and_then(Value::as_f64).unwrap_or(0.68) as f32,
                y2: item.get("y2").and_then(Value::as_f64).unwrap_or(1.0) as f32,
            },
            "toggle_animation_pause" => TestStep::MotionTogglePause,
            "replay_animation" => TestStep::MotionReplay,
            "open_context_menu" => TestStep::OpenContextMenu {
                node_id: item
                    .get("node_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "open_context_menu missing 'node_id'".to_string())?
                    .to_string(),
            },
            "close_context_menu" => TestStep::CloseContextMenu,
            "set_chat_presentation" => {
                let mode = item
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("popover");
                let presentation = match mode {
                    "side_panel" | "sidepanel" => InspectorPresentation::SidePanel,
                    _ => InspectorPresentation::Popover,
                };
                TestStep::SetChatPresentation { presentation }
            }
            "set_right_dock_tab" => {
                let tab = match item.get("tab").and_then(Value::as_str) {
                    Some("edit") => RightDockTab::Edit,
                    Some("chat") => RightDockTab::Chat,
                    other => {
                        return Err(format!(
                            "set_right_dock_tab invalid 'tab': {other:?} (expected 'edit' or 'chat')"
                        ));
                    }
                };
                TestStep::SetRightDockTab { tab }
            }
            "scroll_chat" => TestStep::ScrollChat {
                offset_y: item.get("offset_y").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            },
            "set_ai_settings_open" => TestStep::SetAiSettingsOpen {
                open: item.get("open").and_then(Value::as_bool).unwrap_or(true),
            },
            "set_input_text" => TestStep::SetInputText {
                target: item
                    .get("target")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "set_input_text missing 'target'".to_string())?
                    .to_string(),
                text: item
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                focus: item.get("focus").and_then(Value::as_bool).unwrap_or(true),
            },
            "send_chat" => TestStep::SendChat {
                prompt: item
                    .get("prompt")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "send_chat missing 'prompt'".to_string())?
                    .to_string(),
            },
            "wait_chat_idle" => TestStep::WaitChatIdle {
                timeout_ms: item
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(8000),
            },
            "wait_settled" => TestStep::WaitSettled {
                min_frames: item.get("min_frames").and_then(Value::as_u64).unwrap_or(15) as u32,
                extra_ms: item.get("extra_ms").and_then(Value::as_u64).unwrap_or(200),
            },
            "wait_variants" => TestStep::WaitVariants {
                active: item.get("active").and_then(Value::as_bool).unwrap_or(true),
                timeout_ms: item
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(8000),
            },
            "capture_sck" => TestStep::CaptureSck {
                capture_bin: item
                    .get("capture_bin")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "capture_sck missing 'capture_bin'".to_string())?
                    .to_string(),
                out_path: item
                    .get("out")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "capture_sck missing 'out'".to_string())?
                    .to_string(),
            },
            "signal_and_wait" => TestStep::SignalAndWait {
                ready_file: PathBuf::from(
                    item.get("ready_file")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "signal_and_wait missing 'ready_file'".to_string())?,
                ),
                continue_file: PathBuf::from(
                    item.get("continue_file")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "signal_and_wait missing 'continue_file'".to_string())?,
                ),
                timeout_ms: item
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(15000),
            },
            "exit" => TestStep::Exit,
            other => return Err(format!("unknown action '{other}'")),
        };
        steps.push(step);
    }
    Ok(steps)
}

fn parse_test_token_category(raw: &str) -> Result<TokenCategory, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "color" => Ok(TokenCategory::Color),
        "space" => Ok(TokenCategory::Space),
        "radius" => Ok(TokenCategory::Radius),
        other => Err(format!("unknown token category '{other}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_studio_ui_test_script() {
        let json = r#"[
            {"action": "wait_connected", "timeout_ms": 5000},
            {"action": "resize_window", "width": 920, "height": 620},
            {"action": "set_theme", "mode": "dark"},
            {"action": "set_edit_mode", "enabled": true},
            {"action": "select_node", "node_id": "memo_input"},
            {"action": "select_category", "category": "appearance"},
            {"action": "expand_color_picker", "prop": "color"},
            {"action": "expand_font_menu", "open": true},
            {"action": "simulate_scroll_font_drawer", "target": "font_drawer", "delta_y": -30.0, "y_fraction": 0.5, "steps": 4},
            {"action": "assert_font_drawer_scroll", "min_font_scroll_y": 100.0, "max_inspector_scroll_y": 0.5},
            {"action": "open_context_menu", "node_id": "inc_btn"},
            {"action": "set_chat_presentation", "mode": "side_panel"},
            {"action": "set_right_dock_tab", "tab": "edit"},
            {"action": "scroll_chat", "offset_y": 120.0},
            {"action": "set_ai_settings_open", "open": false},
            {"action": "set_input_text", "target": "chat", "text": "折り返しテスト", "focus": true},
            {"action": "send_chat", "prompt": "2案比較して"},
            {"action": "wait_chat_idle", "timeout_ms": 5000},
            {"action": "set_presentation", "mode": "side_panel"},
            {"action": "simulate_modifiers", "alt": true},
            {"action": "simulate_click_node", "node_id": "title", "alt": true},
            {"action": "simulate_double_click_node", "node_id": "title", "alt": true},
            {"action": "set_input_text", "target": "inline", "text": "Direct edit"},
            {"action": "focus_inspector_input", "key": "num:title:size"},
            {"action": "simulate_modifiers", "alt": false},
            {"action": "simulate_enter_key"},
            {"action": "assert_state", "is_option_held": false, "is_edit_mode": false, "selected_node_id": "title", "inline_edit_node_id": null, "inline_edit_text": "Direct edit", "tasks_len": 3, "draft_title": "", "input_target": "tf:main:task_input", "input_text": ""},
            {"action": "assert_node_size", "node_id": "task_delete_btn#2", "width": 36.0, "height": 36.0},
            {"action": "select_motion_keyframe", "index": 1},
            {"action": "add_motion_keyframe"},
            {"action": "set_motion_curve", "x1": 0.2, "y1": 0.9, "x2": 0.1, "y2": 1.0},
            {"action": "toggle_animation_pause"},
            {"action": "simulate_click_point", "x": 700.0, "y": 400.0},
            {"action": "simulate_drag_point", "x1": 700.0, "y1": 400.0, "x2": 720.0, "y2": 420.0},
            {"action": "set_viewport_menu_open", "open": true},
            {"action": "set_viewport", "mode": "preset", "preset_id": "iphone_se"},
            {"action": "rotate_viewport"},
            {"action": "assert_state", "animation_paused": true, "viewport_mode": "preset", "viewport_width": 667, "viewport_height": 375, "viewport_menu_open": false, "motion_animate": null, "motion_keyframe_count": 2, "motion_selected_keyframe": 1, "motion_keyframes": "0% opacity=0; 100% opacity=100", "motion_easing": "0.2 0.9 0.1 1"},
            {"action": "exit"}
        ]"#;
        let steps = parse_script(json).expect("valid script");
        assert_eq!(steps.len(), 39);
    }
}
