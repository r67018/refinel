mod interactions;
mod render;
mod ui_test_runner;

#[cfg(test)]
use render::collect_animation_targets;
use render::inline_text_edit_target_is_valid;

use crate::backend::{
    BackendEvent, InspectorPresentation, LeftDrawerKind, RightDockTab, StudioBackend,
    StudioClientState, StudioLaunchMode, editable_node_id,
};
use crate::canvas_view::{
    self, CanvasCallbacks, CanvasRenderOptions, DropTargetPreview, LongPressStart,
    NodeBoundsRegistry, SpacingHandleKind,
};
use crate::chat_panel::{self, ChatPanelCallbacks, ChatPanelInputs};
use crate::comparison::{self, ComparisonCallbacks};
use crate::fonts::{FontCatalog, ui_font_family};
use crate::hud::{self, HudCallbacks};
use crate::icons::{Icon, lucide_icon};
use crate::inspector::{
    self, ColorTarget, InspectorCallbacks, InspectorCategory, InspectorInputs, InspectorUiState,
    KeyframeChannel, PendingResponsiveState, SliderTarget, ViewportCondition,
    build_upsert_responsive_state_op, clamp_breakpoint, default_custom_keyframes,
    insert_keyframe_at_midpoint, parse_aspect_ratio_input, parse_keyframe_input_key,
    remove_keyframe_at, slider_t_to_aspect_ratio, snap_aspect_ratio_slider_literal,
    update_keyframe_channel,
};
use crate::layout::{InsetWorkspaceLayout, LayoutRect, RefinelPopoverLayout};
use crate::left_drawer::{self, LeftDrawerCallbacks};
use crate::left_rail::{self, LeftRailCallbacks};
use crate::motion::MotionStore;
use crate::storage::{self, StudioSettings, StudioState, StudioStorage};
use crate::text_input::{
    StudioTextInput, TextHorizontalAlign, TextInputEvent, TextInputStyle, bind_text_input_keys,
};
use crate::theme::{self, ResolvedTheme};
use crate::ui_test::{TestStep, UiTestDriver};
use crate::viewport::{
    self, DEFAULT_RESPONSIVE_HEIGHT, DEFAULT_RESPONSIVE_WIDTH, MAX_VIEWPORT_HEIGHT,
    MAX_VIEWPORT_WIDTH, MIN_VIEWPORT_HEIGHT, MIN_VIEWPORT_WIDTH, ViewportConfig,
    ViewportMenuCallbacks, ViewportResizeAxis, ViewportStageCallbacks, ViewportStageLayout,
    ViewportToolbarCallbacks,
};
use crate::widgets;
use gpui::{
    App, Application, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, KeyBinding,
    KeyDownEvent, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollHandle, SharedString, Subscription, TitlebarOptions, Window,
    WindowAppearance, WindowBounds, WindowOptions, actions, div, point, prelude::*, px, size,
};
use refinel_core::ast::{LiteralValue, TokenCategory};
use refinel_core::{
    AnimationEasing, AnimationKeyframe, AnimationSpec, CubicBezier, PropProvenance,
    ResolvedPropValue, RewriteOp, RuntimeValue, format_keyframes, parse_keyframes,
};
use refinel_server::{
    AiBackendKind, AiConfig, ApiKeySource, ChatMessage, ChatRole, CliPreset, ClientMessage,
    NodeAiSnapshot, SecretUpdate,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

actions!(
    refinel_studio,
    [
        ToggleEditMode,
        StudioUndo,
        StudioRedo,
        StudioEscape,
        DeleteSelectedNode,
        CloseActiveTab,
        StudioQuit,
        StudioRestart,
    ]
);

const DEV_STUDIO_SUPERVISOR_PID_ENV: &str = "REFINEL_DEV_STUDIO_SUPERVISOR_PID";
const DEV_STUDIO_STATUS_FILE_ENV: &str = "REFINEL_DEV_STUDIO_STATUS_FILE";

fn dev_studio_supervisor_pid() -> Option<u32> {
    std::env::var(DEV_STUDIO_SUPERVISOR_PID_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<u32>().ok())
}

fn dev_studio_status_file() -> Option<std::path::PathBuf> {
    std::env::var(DEV_STUDIO_STATUS_FILE_ENV)
        .ok()
        .filter(|raw| !raw.trim().is_empty())
        .map(std::path::PathBuf::from)
}

/// Launches the cross-platform GPUI Refinel Studio window on the OS main thread.
pub fn run_studio(mode: StudioLaunchMode) -> Result<(), String> {
    let storage = StudioStorage::from_env();
    let initial_settings = storage.load_settings();
    let mut initial_state = storage.load_state();
    if let StudioLaunchMode::InProcess { session, .. } = &mode
        && let Some(src_path) = session.source_path()
    {
        initial_state.record_recent_file(src_path);
        let _ = storage.save_state(&initial_state);
    }

    Application::new().run(move |cx: &mut App| {
        bind_text_input_keys(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-e", ToggleEditMode, None),
            KeyBinding::new("ctrl-e", ToggleEditMode, None),
            KeyBinding::new("cmd-r", StudioRestart, Some("StudioRoot")),
            KeyBinding::new("ctrl-r", StudioRestart, Some("StudioRoot")),
            KeyBinding::new("cmd-z", StudioUndo, Some("StudioRoot")),
            KeyBinding::new("ctrl-z", StudioUndo, Some("StudioRoot")),
            KeyBinding::new("cmd-shift-z", StudioRedo, Some("StudioRoot")),
            KeyBinding::new("ctrl-shift-z", StudioRedo, Some("StudioRoot")),
            KeyBinding::new("backspace", DeleteSelectedNode, Some("StudioRoot")),
            KeyBinding::new("delete", DeleteSelectedNode, Some("StudioRoot")),
            KeyBinding::new("escape", StudioEscape, None),
            KeyBinding::new("cmd-w", CloseActiveTab, Some("StudioRoot")),
            KeyBinding::new("ctrl-w", CloseActiveTab, Some("StudioRoot")),
            KeyBinding::new("cmd-q", StudioQuit, None),
        ]);
        cx.on_action(|_: &StudioQuit, cx| {
            for win in cx.windows() {
                if let Some(handle) = win.downcast::<StudioView>() {
                    let _ = handle.update(cx, |view, window, cx| {
                        view.flush_all_pending_saves(Some(window), Some(cx));
                    });
                }
            }
            cx.quit();
        });

        let display_size = cx.primary_display().map(|d| {
            let b = d.bounds();
            (f32::from(b.size.width), f32::from(b.size.height))
        });
        let (open_w, open_h) = storage::clamp_restored_window_size(
            initial_state.window_width,
            initial_state.window_height,
            display_size,
        );

        let bounds = Bounds::centered(None, size(px(open_w), px(open_h)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::from("Refinel Studio")),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            focus: true,
            show: true,
            ..Default::default()
        };

        let launch_mode = mode.clone();
        let view_storage = storage.clone();
        let view_settings = initial_settings.clone();
        let view_state = initial_state.clone();
        if let Err(err) = cx.open_window(options, move |window, cx| {
            window.set_window_title("Refinel Studio");
            cx.new(|cx| {
                StudioView::new(
                    launch_mode,
                    view_storage,
                    view_settings,
                    view_state,
                    window,
                    cx,
                )
            })
        }) {
            eprintln!("error: failed to open Refinel Studio window: {err}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });

    Ok(())
}

#[derive(Debug, Clone)]
struct ContextMenuState {
    node_id: String,
    position: Point<Pixels>,
}

#[derive(Debug, Clone)]
enum ActivePointerDrag {
    Popover {
        start_pos: Point<Pixels>,
        start_offset: (f32, f32),
    },
    ChatPopover {
        start_pos: Point<Pixels>,
        start_offset: (f32, f32),
    },
    Slider {
        target: SliderTarget,
        bounds: Bounds<Pixels>,
        last_value: f64,
    },
    HsvSv {
        target: ColorTarget,
        bounds: Bounds<Pixels>,
        last_hex: String,
    },
    HsvHue {
        target: ColorTarget,
        bounds: Bounds<Pixels>,
        last_hex: String,
    },
    CanvasSpacing {
        node_id: String,
        kind: SpacingHandleKind,
        start_value: f64,
        start_pos: Point<Pixels>,
        current_value: f64,
        changed: bool,
    },
    CanvasReorder {
        node_id: String,
        start_pos: Point<Pixels>,
        engaged: bool,
        drop_preview: Option<DropTargetPreview>,
    },
    MotionCurve {
        node_id: String,
        bounds: Bounds<Pixels>,
        handle: usize,
        last_curve: CubicBezier,
    },
    CanvasSlider {
        state_name: String,
        is_int: bool,
        min: f64,
        max: f64,
        step: Option<f64>,
        bounds: Bounds<Pixels>,
        on_change: Option<(String, Vec<RuntimeValue>)>,
        change_event_source: Option<String>,
    },
    ViewportResize {
        axis: ViewportResizeAxis,
        start_pos: Point<Pixels>,
        start_w: u32,
        start_h: u32,
        centered_x: bool,
    },
}

#[derive(Debug, Clone)]
struct CanvasTextInputMeta {
    state_name: Option<String>,
    source_id: String,
    on_submit: Option<(String, Vec<RuntimeValue>)>,
    on_change: Option<(String, Vec<RuntimeValue>)>,
    variant_id: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingLongPress {
    node_id: String,
    action: String,
    args: Vec<RuntimeValue>,
    start_pos: Point<Pixels>,
    started_at: Instant,
    tap_fallback: Option<(String, Vec<RuntimeValue>)>,
    tap_event_source: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct InlineCharStyle {
    pub bold: bool,
    pub underline: bool,
    pub strikethrough: bool,
    /// Either a token ref (`":color/primary"`) or hex literal (`"#2563EB"`).
    pub color: Option<String>,
    /// Optional highlight background hex literal.
    pub bg: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) enum InlineRichStylePatch {
    ToggleBold,
    ToggleUnderline,
    ToggleStrikethrough,
    ToggleHighlight,
    SetColor(Option<String>),
}

struct InlineTextEditState {
    node_id: String,
    edit_node_id: String,
    prop: String,
    is_text_node: bool,
    was_rich: bool,
    last_text: String,
    char_styles: Vec<InlineCharStyle>,
    input: Entity<StudioTextInput>,
    _sub: Subscription,
}

impl InlineTextEditState {
    pub(super) fn has_any_rich_style(&self) -> bool {
        self.char_styles
            .iter()
            .any(|s| *s != InlineCharStyle::default())
    }
}

fn byte_range_to_char_range(text: &str, range: std::ops::Range<usize>) -> std::ops::Range<usize> {
    let start_b = range.start.min(text.len());
    let end_b = range.end.min(text.len());
    let start_c = text[..start_b].chars().count();
    let end_c = text[..end_b].chars().count();
    start_c..end_c
}

fn sync_char_styles_for_text_change(
    old_text: &str,
    old_styles: &[InlineCharStyle],
    new_text: &str,
) -> Vec<InlineCharStyle> {
    let old_chars: Vec<char> = old_text.chars().collect();
    let new_chars: Vec<char> = new_text.chars().collect();
    let mut prefix = 0usize;
    while prefix < old_chars.len()
        && prefix < new_chars.len()
        && old_chars[prefix] == new_chars[prefix]
    {
        prefix += 1;
    }
    let mut old_tail = old_chars.len();
    let mut new_tail = new_chars.len();
    while old_tail > prefix
        && new_tail > prefix
        && old_chars[old_tail - 1] == new_chars[new_tail - 1]
    {
        old_tail -= 1;
        new_tail -= 1;
    }
    let inherit = if prefix > 0 {
        old_styles.get(prefix - 1).cloned().unwrap_or_default()
    } else if old_tail < old_styles.len() {
        old_styles[old_tail].clone()
    } else {
        InlineCharStyle::default()
    };
    let mut out = Vec::with_capacity(new_chars.len());
    for i in 0..prefix {
        out.push(old_styles.get(i).cloned().unwrap_or_default());
    }
    for _ in prefix..new_tail {
        out.push(inherit.clone());
    }
    for i in old_tail..old_chars.len() {
        out.push(old_styles.get(i).cloned().unwrap_or_default());
    }
    out
}

fn find_node_spec_in_tree<'a>(
    node: &'a refinel_core::document::NodeSpec,
    target_id: &str,
) -> Option<&'a refinel_core::document::NodeSpec> {
    if node.id.as_deref() == Some(target_id) {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_node_spec_in_tree(child, target_id) {
            return Some(found);
        }
    }
    None
}

pub struct StudioView {
    focus_handle: FocusHandle,
    client: StudioClientState,
    backend: StudioBackend,
    fonts: FontCatalog,
    motion: MotionStore,
    inspector_ui: InspectorUiState,
    bounds_reg: Rc<RefCell<NodeBoundsRegistry>>,
    workspace_origin: Rc<RefCell<(f32, f32)>>,
    viewport_menu_open: bool,
    viewport_last_responsive_size: (u32, u32),
    last_sent_viewport: Option<(u32, u32)>,
    viewport_stage_scroll: ScrollHandle,
    viewport_menu_scroll: ScrollHandle,
    viewport_width_input: Entity<StudioTextInput>,
    _viewport_width_sub: Subscription,
    viewport_height_input: Entity<StudioTextInput>,
    _viewport_height_sub: Subscription,
    canvas_text_inputs: HashMap<String, Entity<StudioTextInput>>,
    canvas_input_subs: HashMap<String, Subscription>,
    canvas_input_meta: HashMap<String, CanvasTextInputMeta>,
    inline_text_edit: Option<InlineTextEditState>,
    inspector_inputs: HashMap<String, Entity<StudioTextInput>>,
    inspector_input_subs: HashMap<String, Subscription>,
    inspector_drafts: HashMap<String, String>,
    chat_input: Entity<StudioTextInput>,
    _chat_input_sub: Subscription,
    node_ai_input: Entity<StudioTextInput>,
    _node_ai_input_sub: Subscription,
    _icon_search_sub: Subscription,
    _style_search_sub: Subscription,
    _trigger_target_search_sub: Subscription,
    ai_cli_cmd_input: Entity<StudioTextInput>,
    _ai_cli_cmd_sub: Subscription,
    ai_cli_resume_input: Entity<StudioTextInput>,
    _ai_cli_resume_sub: Subscription,
    ai_model_input: Entity<StudioTextInput>,
    _ai_model_sub: Subscription,
    ai_api_key_input: Entity<StudioTextInput>,
    _ai_api_key_sub: Subscription,
    ai_base_url_input: Entity<StudioTextInput>,
    _ai_base_url_sub: Subscription,
    ai_config_draft: AiConfig,
    ai_api_key_draft: String,
    pending_secret_update: SecretUpdate,
    pending_ai_config_save_at: Option<Instant>,
    ai_key_visible: bool,
    ai_advanced_settings_open: bool,
    initial_models_restored: bool,
    studio_storage: StudioStorage,
    studio_settings: StudioSettings,
    studio_settings_dirty: bool,
    pending_studio_settings_save_at: Option<Instant>,
    studio_state: StudioState,
    studio_state_dirty: bool,
    pending_studio_state_save_at: Option<Instant>,
    storage_write_lock: std::sync::Arc<std::sync::Mutex<()>>,
    last_synced_chrome_key: Option<(bool, LeftDrawerKind)>,
    last_synced_ai_theme_dark: Option<bool>,
    last_synced_viewport_dims: Option<(bool, u32, u32)>,
    last_resolved_is_dark: bool,
    _focus_lost_sub: Subscription,
    _activation_sub: Subscription,
    _appearance_sub: Subscription,
    _window_bounds_sub: Subscription,
    _app_quit_sub: Subscription,
    chat_draft: String,
    node_ai_draft: String,
    inspector_scroll: ScrollHandle,
    chat_scroll: ScrollHandle,
    ai_settings_scroll: ScrollHandle,
    popover_offset: (f32, f32),
    chat_popover_offset: (f32, f32),
    last_selected_node: Option<String>,
    last_selected_property: Option<String>,
    hovered_canvas_node: Option<String>,
    hovered_spacing_handle: Option<SpacingHandleKind>,
    runtime_interaction: refinel_core::InteractionState,
    sent_runtime_interaction: refinel_core::InteractionState,
    active_drag: Option<ActivePointerDrag>,
    pending_long_press: Option<PendingLongPress>,
    open_select_id: Option<String>,
    open_date_picker: Option<(String, i32, u32)>,
    revealed_passwords: std::collections::HashSet<String>,
    context_menu: Option<ContextMenuState>,
    left_drawer_search_input: Entity<StudioTextInput>,
    left_drawer_search_draft: String,
    left_drawer_search_query: String,
    _left_drawer_search_sub: Subscription,
    left_drawer_scroll: ScrollHandle,
    left_drawer_new_component_open: bool,
    hovered_drawer_row: Option<left_drawer::DrawerRowKey>,
    hover_preview_dwell: left_drawer::HoverPreviewDwell,
    last_confirmed_drawer_row: Option<left_drawer::DrawerRowKey>,
    new_component_input: Entity<StudioTextInput>,
    new_component_draft: String,
    _new_component_sub: Subscription,
    last_frame_instant: Instant,
    animation_clock_start: Instant,
    animation_now_ms: f64,
    animation_node_starts: HashMap<String, f64>,
    if_transitions: canvas_view::IfTransitionCache,
    state_transitions: canvas_view::StateTransitionCache,
    animation_paused: bool,
    animation_paused_at_raw_ms: Option<f64>,
    animation_paused_total_ms: f64,
    last_ticks_paused: Option<bool>,
    icon_search_input: Entity<StudioTextInput>,
    icon_search_draft: String,
    icon_search_query: String,
    style_search_input: Entity<StudioTextInput>,
    style_search_draft: String,
    style_search_query: String,
    trigger_target_search_input: Entity<StudioTextInput>,
    trigger_target_search_draft: String,
    trigger_target_search_query: String,
    ui_test: Option<UiTestDriver>,
    ui_test_option_held: bool,
    dev_studio_build_watch: Option<Instant>,
    next_local_chat_id: u64,
}

impl Focusable for StudioView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl StudioView {
    pub fn new(
        mode: StudioLaunchMode,
        studio_storage: StudioStorage,
        studio_settings: StudioSettings,
        studio_state: StudioState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (ws_url, is_in_process) = match &mode {
            StudioLaunchMode::InProcess { ws_url, .. } => (ws_url.clone(), true),
            StudioLaunchMode::RemoteWs { ws_url } => (ws_url.clone(), false),
        };
        let backend = StudioBackend::start(mode);
        let mut client = StudioClientState::new(ws_url, is_in_process);
        if let Some(cache_store) = studio_storage.model_cache_store() {
            client.attach_model_cache_store(cache_store);
        }
        client.color_scheme_pref = studio_settings.color_scheme_pref;
        client.viewport = studio_settings.viewport.clone().sanitized();
        let initial_viewport_size = client
            .viewport
            .active_size()
            .unwrap_or((DEFAULT_RESPONSIVE_WIDTH, DEFAULT_RESPONSIVE_HEIGHT));
        client.presentation = studio_settings.inspector_presentation;
        client.chat_presentation = studio_settings.chat_presentation;
        if client.chat_is_docked() {
            // Docked chat and inspector share the right-hand tabs.
            client.presentation = InspectorPresentation::SidePanel;
            client.right_dock_tab = RightDockTab::Chat;
        }
        client.mock_mode = studio_settings.mock_mode;
        client.left_drawer_pinned = studio_settings.left_drawer_pinned;
        if client.mock_mode {
            backend.send(ClientMessage::SetMockMode { enabled: true });
        }
        let fonts = FontCatalog::from_names(cx.text_system().all_font_names());
        let focus_handle = cx.focus_handle();

        let ai_config_draft = client.ai_config.clone();

        let chat_input = cx.new(|cx| {
            StudioTextInput::new(
                cx,
                "",
                "画面全体のデザイン変更を依頼",
                TextInputStyle::default(),
            )
        });
        let chat_input_sub =
            cx.subscribe(
                &chat_input,
                |this, _entity, ev: &TextInputEvent, cx| match ev {
                    TextInputEvent::Changed(val) => {
                        let started_typing =
                            this.chat_draft.trim().is_empty() && !val.trim().is_empty();
                        this.chat_draft = val.clone();
                        if started_typing {
                            this.backend.warmup_ai_connection();
                        }
                        cx.notify();
                    }
                    TextInputEvent::Submitted(val) => {
                        let trimmed = val.trim().to_string();
                        if !trimmed.is_empty() {
                            this.submit_chat_prompt(trimmed, cx);
                        }
                    }
                    TextInputEvent::Blurred(_) => {}
                },
            );

        let node_ai_input = cx.new(|cx| {
            StudioTextInput::new(cx, "", "この要素をAIで調整", TextInputStyle::default())
        });
        let node_ai_input_sub = cx.subscribe(
            &node_ai_input,
            |this, _entity, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    let started_typing =
                        this.node_ai_draft.trim().is_empty() && !val.trim().is_empty();
                    this.node_ai_draft = val.clone();
                    if started_typing {
                        this.backend.warmup_ai_connection();
                    }
                    cx.notify();
                }
                TextInputEvent::Submitted(val) => {
                    let trimmed = val.trim().to_string();
                    if !trimmed.is_empty()
                        && let Some(node_id) = this.client.selected_node_id.clone()
                    {
                        this.submit_node_ai_prompt(node_id, trimmed, cx);
                    }
                }
                TextInputEvent::Blurred(_) => {}
            },
        );

        let icon_search_input =
            cx.new(|cx| StudioTextInput::new(cx, "", "アイコンを検索", TextInputStyle::default()));
        let icon_search_sub = cx.subscribe(
            &icon_search_input,
            |this, _entity, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.icon_search_draft = val.clone();
                    this.icon_search_query = val.trim().to_string();
                    this.inspector_ui
                        .icon_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    if let Some(node) = this.client.selected_node() {
                        this.inspector_ui.icon_menu_open_key = Some(format!("{}:icon", node.id));
                    }
                    cx.notify();
                }
                TextInputEvent::Submitted(val) => {
                    this.icon_search_draft = val.clone();
                    this.icon_search_query = val.trim().to_string();
                    cx.notify();
                }
                TextInputEvent::Blurred(_) => {}
            },
        );

        let style_search_input =
            cx.new(|cx| StudioTextInput::new(cx, "", "スタイルを検索", TextInputStyle::default()));
        let style_search_sub = cx.subscribe(
            &style_search_input,
            |this, _entity, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.style_search_draft = val.clone();
                    this.style_search_query = val.trim().to_string();
                    this.inspector_ui
                        .style_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    cx.notify();
                }
                TextInputEvent::Submitted(val) => {
                    this.style_search_draft = val.clone();
                    this.style_search_query = val.trim().to_string();
                    cx.notify();
                }
                TextInputEvent::Blurred(_) => {}
            },
        );

        let trigger_target_search_input = cx
            .new(|cx| StudioTextInput::new(cx, "", "ターゲットを検索", TextInputStyle::default()));
        let trigger_target_search_sub = cx.subscribe(
            &trigger_target_search_input,
            |this, _entity, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.trigger_target_search_draft = val.clone();
                    this.trigger_target_search_query = val.trim().to_string();
                    this.inspector_ui
                        .trigger_target_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    cx.notify();
                }
                TextInputEvent::Submitted(val) => {
                    this.trigger_target_search_draft = val.clone();
                    this.trigger_target_search_query = val.trim().to_string();
                    cx.notify();
                }
                TextInputEvent::Blurred(_) => {}
            },
        );

        let init_cli_cmd = ai_config_draft.cli_command.clone();
        let ai_cli_cmd_input = cx.new(|cx| {
            StudioTextInput::new(cx, init_cli_cmd, "claude -p ...", TextInputStyle::default())
        });
        let ai_cli_cmd_sub =
            cx.subscribe(
                &ai_cli_cmd_input,
                |this, _, ev: &TextInputEvent, cx| match ev {
                    TextInputEvent::Changed(val) => {
                        this.ai_config_draft.cli_command = val.clone();
                        if this.ai_config_draft.cli_preset != CliPreset::Custom
                            && val.trim() != this.ai_config_draft.cli_preset.default_command()
                        {
                            this.ai_config_draft.cli_preset = CliPreset::Custom;
                        }
                        this.ai_config_draft.sync_active_profiles();
                        this.schedule_ai_settings_save(400);
                        cx.notify();
                    }
                    TextInputEvent::Submitted(_) | TextInputEvent::Blurred(_) => {
                        this.flush_pending_ai_settings_save(cx);
                    }
                },
            );

        let init_cli_resume = ai_config_draft.cli_resume_command.clone();
        let ai_cli_resume_input = cx
            .new(|cx| StudioTextInput::new(cx, init_cli_resume, "任意", TextInputStyle::default()));
        let ai_cli_resume_sub = cx.subscribe(
            &ai_cli_resume_input,
            |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.ai_config_draft.cli_resume_command = val.clone();
                    this.ai_config_draft.sync_active_profiles();
                    this.schedule_ai_settings_save(400);
                    cx.notify();
                }
                TextInputEvent::Submitted(_) | TextInputEvent::Blurred(_) => {
                    this.flush_pending_ai_settings_save(cx);
                }
            },
        );

        let init_model = ai_config_draft.active_model().to_string();
        let ai_model_input = cx
            .new(|cx| StudioTextInput::new(cx, init_model, "モデル名", TextInputStyle::default()));
        let ai_model_sub = cx.subscribe(
            &ai_model_input,
            |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.ai_config_draft.set_active_model(val.clone());
                    this.ai_config_draft.sync_active_profiles();
                    this.schedule_ai_settings_save(400);
                    cx.notify();
                }
                TextInputEvent::Submitted(_) | TextInputEvent::Blurred(_) => {
                    this.flush_pending_ai_settings_save(cx);
                }
            },
        );

        let ai_api_key_input = cx.new(|cx| {
            StudioTextInput::new(
                cx,
                "",
                chat_panel::api_key_placeholder(&ai_config_draft),
                TextInputStyle::default(),
            )
        });
        let ai_api_key_sub =
            cx.subscribe(
                &ai_api_key_input,
                |this, _, ev: &TextInputEvent, cx| match ev {
                    TextInputEvent::Changed(val) => {
                        this.ai_api_key_draft = val.clone();
                        let trimmed = val.trim();
                        if trimmed.is_empty() {
                            if matches!(this.pending_secret_update, SecretUpdate::Set(_)) {
                                this.pending_secret_update = SecretUpdate::Unchanged;
                            }
                        } else {
                            this.pending_secret_update = SecretUpdate::Set(trimmed.to_string());
                            this.schedule_ai_settings_save(400);
                        }
                        cx.notify();
                    }
                    TextInputEvent::Submitted(_) | TextInputEvent::Blurred(_) => {
                        let saved_new_key = this.flush_pending_ai_settings_save_without_fetch(cx);
                        this.clear_api_key_draft_input(cx);
                        this.request_fetch_ai_models(saved_new_key, cx);
                    }
                },
            );

        let init_base_url = ai_config_draft.api_base_url.clone();
        let ai_base_url_input = cx.new(|cx| {
            StudioTextInput::new(
                cx,
                init_base_url,
                "https://.../v1",
                TextInputStyle::default(),
            )
        });
        let ai_base_url_sub = cx.subscribe(
            &ai_base_url_input,
            |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.ai_config_draft.api_base_url = val.clone();
                    this.ai_config_draft.sync_active_profiles();
                    this.schedule_ai_settings_save(400);
                    cx.notify();
                }
                TextInputEvent::Submitted(_) | TextInputEvent::Blurred(_) => {
                    this.flush_pending_ai_settings_save(cx);
                    this.request_fetch_ai_models(false, cx);
                }
            },
        );

        let left_drawer_search_input = cx.new(|cx| {
            StudioTextInput::new(
                cx,
                String::new(),
                "画面名や文字で検索",
                TextInputStyle::default(),
            )
        });
        let left_drawer_search_sub = cx.subscribe(
            &left_drawer_search_input,
            |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.left_drawer_search_draft = val.clone();
                    this.left_drawer_search_query = val.trim().to_string();
                    this.clear_left_drawer_hover();
                    cx.notify();
                }
                TextInputEvent::Submitted(_) => {
                    this.confirm_highlighted_drawer_target(cx);
                }
                TextInputEvent::Blurred(_) => {}
            },
        );

        let new_component_input =
            cx.new(|cx| StudioTextInput::new(cx, String::new(), "Card", TextInputStyle::default()));
        let new_component_sub = cx.subscribe(
            &new_component_input,
            |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.new_component_draft = val.clone();
                    cx.notify();
                }
                TextInputEvent::Submitted(val) => {
                    this.create_new_component_tab(val.clone(), cx);
                }
                TextInputEvent::Blurred(_) => {}
            },
        );

        let viewport_width_input = cx.new(|cx| {
            StudioTextInput::new(
                cx,
                initial_viewport_size.0.to_string(),
                "幅",
                TextInputStyle::default(),
            )
        });
        let viewport_width_sub = cx.subscribe(
            &viewport_width_input,
            |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.apply_viewport_dimension_input(true, val, false, cx);
                }
                TextInputEvent::Submitted(val) | TextInputEvent::Blurred(val) => {
                    this.apply_viewport_dimension_input(true, val, true, cx);
                }
            },
        );

        let viewport_height_input = cx.new(|cx| {
            StudioTextInput::new(
                cx,
                initial_viewport_size.1.to_string(),
                "高さ",
                TextInputStyle::default(),
            )
        });
        let viewport_height_sub = cx.subscribe(
            &viewport_height_input,
            |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.apply_viewport_dimension_input(false, val, false, cx);
                }
                TextInputEvent::Submitted(val) | TextInputEvent::Blurred(val) => {
                    this.apply_viewport_dimension_input(false, val, true, cx);
                }
            },
        );

        let ui_test = UiTestDriver::from_env();

        // Restore root focus whenever a focused child input (e.g., canvas `text-field` on entering
        // Edit Mode, or an Inspector input on node/tab switch) unmounts from the render tree so
        // `on_modifiers_changed` and studio shortcuts never stop firing.
        let focus_lost_sub = cx.on_focus_lost(window, |this, window, cx| {
            window.focus(&this.focus_handle);
            this.sync_option_modifier(window, cx);
        });

        // Clear momentary Option-hold when the window resigns key status and re-sync on activation,
        // matching SwiftUI `RefinelDevRootView` macOS behavior.
        let activation_sub = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.pending_long_press = None;
                if !this.is_ui_test_active() {
                    this.set_option_held_state(false, cx);
                }
            } else {
                if window.focused(cx).is_none() {
                    window.focus(&this.focus_handle);
                }
                this.sync_option_modifier(window, cx);
            }
        });

        // Re-render immediately whenever the OS or native window updates effective appearance
        // (e.g., live OS theme changes for Studio chrome).
        let appearance_sub = cx.observe_window_appearance(window, |_this, _window, cx| {
            cx.notify();
        });

        let window_bounds_sub = cx.observe_window_bounds(window, |this, window, _cx| {
            this.on_window_bounds_changed(window);
        });

        let weak_close = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = weak_close.update(cx, |view, cx| {
                view.flush_all_pending_saves(Some(window), Some(cx));
            });
            true
        });

        let app_quit_sub = cx.on_app_quit(|this, cx| {
            this.flush_all_pending_saves(None, Some(cx));
            async {}
        });

        // Spawn an event-driven background ticker that wakes GPUI immediately when backend events
        // arrive and uses adaptive idle polling when no timers or UI tests are active.
        let backend_notify = backend.event_notify();
        let weak_self = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let mut sleep_dur = Duration::from_millis(16);
                loop {
                    let _ = futures_util::future::select(
                        std::pin::pin!(backend_notify.notified()),
                        std::pin::pin!(cx.background_executor().timer(sleep_dur)),
                    )
                    .await;
                    let keep_going = cx.update(|window, cx| {
                        weak_self.update(cx, |view, cx| {
                            let mut dirty = view.drain_backend_events(window, cx);
                            let held = view.resolve_option_held(window);
                            if view.apply_option_held(held) {
                                dirty = true;
                            }
                            view.sync_ticks_paused();
                            let now = Instant::now();
                            let prev_toast = view.client.toast.is_some();
                            view.client.expire_toast_if_needed(now);
                            if prev_toast && view.client.toast.is_none() {
                                dirty = true;
                            }
                            let ready = view.client.poll_ready_debounced_commits(now);
                            for ops in ready {
                                view.send_commit_ops(ops);
                                dirty = true;
                            }
                            if let Some(next_poll) = view.dev_studio_build_watch
                                && now >= next_poll
                            {
                                if view.dev_studio_build_status_is_failed() {
                                    view.dev_studio_build_watch = None;
                                    view.client.show_toast_with_duration(
                                        "再ビルドに失敗しました",
                                        Duration::from_secs(6),
                                    );
                                    dirty = true;
                                } else {
                                    view.dev_studio_build_watch =
                                        Some(now + Duration::from_millis(150));
                                }
                            }
                            if view
                                .pending_ai_config_save_at
                                .is_some_and(|deadline| now >= deadline)
                            {
                                view.persist_ai_settings_now(cx);
                                dirty = true;
                            }
                            if view
                                .pending_studio_settings_save_at
                                .is_some_and(|deadline| now >= deadline)
                            {
                                view.spawn_persist_studio_settings(cx);
                            }
                            if view
                                .pending_studio_state_save_at
                                .is_some_and(|deadline| now >= deadline)
                            {
                                view.spawn_persist_studio_state(cx);
                            }
                            if view.poll_pending_hover_preview(now) {
                                dirty = true;
                            }
                            if view.poll_pending_long_press(now) {
                                dirty = true;
                            }
                            let ui_test_active = view.is_ui_test_active();
                            if ui_test_active {
                                dirty = true;
                            }
                            if dirty {
                                cx.notify();
                            }
                            if ui_test_active
                                || view.backend.has_pending_events()
                                || view.client.has_pending_debounced_commits()
                                || view.hover_preview_dwell.is_pending()
                                || view.pending_long_press.is_some()
                            {
                                Duration::from_millis(16)
                            } else if view.client.is_option_held
                                || view.client.toast.is_some()
                                || view.dev_studio_build_watch.is_some()
                                || view.pending_ai_config_save_at.is_some()
                                || view.pending_studio_state_save_at.is_some()
                                || view.pending_studio_settings_save_at.is_some()
                            {
                                Duration::from_millis(50)
                            } else if window.is_window_active() {
                                Duration::from_millis(100)
                            } else {
                                Duration::from_millis(500)
                            }
                        })
                    });
                    match keep_going {
                        Ok(Ok(next_sleep)) => sleep_dur = next_sleep,
                        _ => break,
                    }
                }
            })
            .detach();

        window.focus(&focus_handle);

        let restored_popover_offset = studio_state.popover_offset;
        let restored_chat_popover_offset = studio_state.chat_popover_offset;
        let restored_ai_advanced_open = studio_settings.ai_advanced_settings_open;

        Self {
            focus_handle,
            client,
            backend,
            fonts,
            motion: MotionStore::new(),
            inspector_ui: InspectorUiState::default(),
            bounds_reg: Rc::new(RefCell::new(NodeBoundsRegistry::default())),
            workspace_origin: Rc::new(RefCell::new((0.0, 0.0))),
            viewport_menu_open: false,
            viewport_last_responsive_size: initial_viewport_size,
            last_sent_viewport: None,
            viewport_stage_scroll: ScrollHandle::new(),
            viewport_menu_scroll: ScrollHandle::new(),
            viewport_width_input,
            _viewport_width_sub: viewport_width_sub,
            viewport_height_input,
            _viewport_height_sub: viewport_height_sub,
            canvas_text_inputs: HashMap::new(),
            canvas_input_subs: HashMap::new(),
            canvas_input_meta: HashMap::new(),
            inline_text_edit: None,
            inspector_inputs: HashMap::new(),
            inspector_input_subs: HashMap::new(),
            inspector_drafts: HashMap::new(),
            chat_input,
            _chat_input_sub: chat_input_sub,
            node_ai_input,
            _node_ai_input_sub: node_ai_input_sub,
            _icon_search_sub: icon_search_sub,
            _style_search_sub: style_search_sub,
            _trigger_target_search_sub: trigger_target_search_sub,
            ai_cli_cmd_input,
            _ai_cli_cmd_sub: ai_cli_cmd_sub,
            ai_cli_resume_input,
            _ai_cli_resume_sub: ai_cli_resume_sub,
            ai_model_input,
            _ai_model_sub: ai_model_sub,
            ai_api_key_input,
            _ai_api_key_sub: ai_api_key_sub,
            ai_base_url_input,
            _ai_base_url_sub: ai_base_url_sub,
            ai_config_draft,
            ai_api_key_draft: String::new(),
            pending_secret_update: SecretUpdate::Unchanged,
            pending_ai_config_save_at: None,
            ai_key_visible: false,
            ai_advanced_settings_open: restored_ai_advanced_open,
            initial_models_restored: false,
            studio_storage,
            studio_settings,
            studio_settings_dirty: false,
            pending_studio_settings_save_at: None,
            studio_state,
            studio_state_dirty: false,
            pending_studio_state_save_at: None,
            storage_write_lock: std::sync::Arc::new(std::sync::Mutex::new(())),
            last_synced_chrome_key: None,
            last_synced_ai_theme_dark: None,
            last_synced_viewport_dims: None,
            last_resolved_is_dark: false,
            _focus_lost_sub: focus_lost_sub,
            _activation_sub: activation_sub,
            _appearance_sub: appearance_sub,
            _window_bounds_sub: window_bounds_sub,
            _app_quit_sub: app_quit_sub,
            chat_draft: String::new(),
            node_ai_draft: String::new(),
            inspector_scroll: ScrollHandle::new(),
            chat_scroll: ScrollHandle::new(),
            ai_settings_scroll: ScrollHandle::new(),
            popover_offset: restored_popover_offset,
            chat_popover_offset: restored_chat_popover_offset,
            last_selected_node: None,
            last_selected_property: None,
            hovered_canvas_node: None,
            hovered_spacing_handle: None,
            runtime_interaction: refinel_core::InteractionState::default(),
            sent_runtime_interaction: refinel_core::InteractionState::default(),
            active_drag: None,
            pending_long_press: None,
            open_select_id: None,
            open_date_picker: None,
            revealed_passwords: std::collections::HashSet::new(),
            context_menu: None,
            left_drawer_search_input,
            left_drawer_search_draft: String::new(),
            left_drawer_search_query: String::new(),
            _left_drawer_search_sub: left_drawer_search_sub,
            left_drawer_scroll: ScrollHandle::new(),
            left_drawer_new_component_open: false,
            hovered_drawer_row: None,
            hover_preview_dwell: left_drawer::HoverPreviewDwell::default(),
            last_confirmed_drawer_row: None,
            new_component_input,
            new_component_draft: String::new(),
            _new_component_sub: new_component_sub,
            last_frame_instant: Instant::now(),
            animation_clock_start: Instant::now(),
            animation_now_ms: 0.0,
            animation_node_starts: HashMap::new(),
            if_transitions: canvas_view::IfTransitionCache::default(),
            state_transitions: canvas_view::StateTransitionCache::default(),
            animation_paused: false,
            animation_paused_at_raw_ms: None,
            animation_paused_total_ms: 0.0,
            last_ticks_paused: None,
            icon_search_input,
            icon_search_draft: String::new(),
            icon_search_query: String::new(),
            style_search_input,
            style_search_draft: String::new(),
            style_search_query: String::new(),
            trigger_target_search_input,
            trigger_target_search_draft: String::new(),
            trigger_target_search_query: String::new(),
            ui_test,
            ui_test_option_held: false,
            dev_studio_build_watch: None,
            next_local_chat_id: 1000,
        }
    }

    fn clear_trigger_target_search(&mut self, cx: &mut Context<Self>) {
        self.trigger_target_search_draft.clear();
        self.trigger_target_search_query.clear();
        self.trigger_target_search_input
            .update(cx, |inp, cx| inp.set_text("", cx));
    }

    fn close_trigger_target_menu(&mut self, cx: &mut Context<Self>) {
        self.inspector_ui.trigger_target_menu_open_key = None;
        self.inspector_ui
            .trigger_target_drawer_scroll
            .set_offset(point(px(0.0), px(0.0)));
        self.clear_trigger_target_search(cx);
    }

    fn sync_preview_node_state(&mut self) {
        if self.client.is_edit_mode()
            && let Some(node) = self.client.selected_node().cloned()
            && !node.states.is_empty()
        {
            let active_state = self.inspector_ui.active_node_state(&node);
            if let Some(ref sname) = active_state
                && let Some(st) = node.states.iter().find(|s| &s.name == sname)
            {
                let cond = st.condition_source.trim();
                let mut synthetic = refinel_core::InteractionState::default();
                let is_interaction_state = match cond {
                    "(hovered?)" => {
                        synthetic.hovered.insert(node.id.clone());
                        if let Some(src) = &node.source_id {
                            synthetic.hovered.insert(src.clone());
                        }
                        true
                    }
                    "(pressed?)" => {
                        synthetic.hovered.insert(node.id.clone());
                        synthetic.pressed.insert(node.id.clone());
                        if let Some(src) = &node.source_id {
                            synthetic.hovered.insert(src.clone());
                            synthetic.pressed.insert(src.clone());
                        }
                        true
                    }
                    "(focused?)" => {
                        synthetic.focused = Some(node.id.clone());
                        true
                    }
                    _ => false,
                };
                if is_interaction_state {
                    self.client.set_preview_node_state(None, None);
                    if self.runtime_interaction != synthetic {
                        self.runtime_interaction = synthetic;
                        self.sync_runtime_interaction_state();
                    }
                    return;
                }
            }
            self.clear_runtime_interaction_state();
            self.client
                .set_preview_node_state(Some(node.id), active_state);
        } else {
            self.client.set_preview_node_state(None, None);
            if self.client.is_edit_mode() {
                self.clear_runtime_interaction_state();
            }
        }
    }

    fn drain_backend_events(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        for ev in self.backend.drain_events() {
            changed = true;
            match ev {
                BackendEvent::ConnectionChanged(state) => {
                    self.client.connection_state = state;
                }
                BackendEvent::ServerMessage(msg) => {
                    let is_cfg_sync =
                        matches!(&*msg, refinel_server::ServerMessage::AiConfigSync { .. });
                    let is_models_result =
                        matches!(&*msg, refinel_server::ServerMessage::AiModelsResult { .. });
                    let is_chat_sync =
                        matches!(&*msg, refinel_server::ServerMessage::AiChatState { .. });
                    let is_error = matches!(&*msg, refinel_server::ServerMessage::Error { .. });
                    let stick_chat_bottom = is_chat_sync && self.is_chat_scrolled_near_bottom();
                    let animation_triggers: Vec<String> = match &*msg {
                        refinel_server::ServerMessage::Diff { diff, .. } => diff.animations.clone(),
                        _ => Vec::new(),
                    };

                    // Extract ordered per-message string state transitions before folding into
                    // `self.client.snapshot` so same-frame `SetState` -> `InvokeAction` resets
                    // (e.g. typing then pressing Enter to clear) always reconcile every echo step.
                    let is_snapshot_or_diff = matches!(
                        &*msg,
                        refinel_server::ServerMessage::Snapshot { .. }
                            | refinel_server::ServerMessage::Diff { .. }
                    );
                    if matches!(&*msg, refinel_server::ServerMessage::Snapshot { .. }) {
                        self.last_sent_viewport = None;
                    }
                    let main_str_updates: Vec<(String, String)> = match &*msg {
                        refinel_server::ServerMessage::Diff { diff, .. } => diff
                            .state_changes
                            .iter()
                            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                            .collect(),
                        refinel_server::ServerMessage::Snapshot { snapshot, .. } => snapshot
                            .state
                            .iter()
                            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                            .collect(),
                        _ => Vec::new(),
                    };
                    let prev_variant_strs: HashMap<String, HashMap<String, String>> =
                        if matches!(&*msg, refinel_server::ServerMessage::Variants { .. }) {
                            self.client
                                .variants
                                .iter()
                                .map(|v| {
                                    let strs = v
                                        .snapshot
                                        .state
                                        .iter()
                                        .filter_map(|(k, val)| {
                                            val.as_str().map(|s| (k.clone(), s.to_string()))
                                        })
                                        .collect();
                                    (v.id.clone(), strs)
                                })
                                .collect()
                        } else {
                            HashMap::new()
                        };
                    let is_failed_edit_ack = matches!(
                        &*msg,
                        refinel_server::ServerMessage::EditAck { ok: false, .. }
                    );
                    let is_variants =
                        matches!(&*msg, refinel_server::ServerMessage::Variants { .. });

                    if let Some(reply) = self.client.apply_server_message(*msg) {
                        self.backend.send(reply);
                    }
                    if is_failed_edit_ack
                        && let Some(pending) = self.inspector_ui.pending_responsive_state.as_mut()
                    {
                        pending.upsert_sent = false;
                    }
                    if is_snapshot_or_diff {
                        let dragging_bp = matches!(
                            &self.active_drag,
                            Some(ActivePointerDrag::Slider {
                                target: SliderTarget::StateViewportBreakpoint { .. },
                                ..
                            })
                        );
                        if !dragging_bp {
                            self.inspector_ui.live_state_bp.clear();
                        }
                        if let Some(pending) = self.inspector_ui.pending_responsive_state.as_ref()
                            && self.client.selected_node().is_some_and(|n| {
                                editable_node_id(n) == pending.node_id
                                    && n.states.iter().any(|s| s.name == pending.state_name)
                            })
                        {
                            self.inspector_ui.pending_responsive_state = None;
                        }
                    }
                    for target in animation_triggers {
                        self.trigger_node_animations(&target);
                    }
                    if self.inline_text_edit.is_some() {
                        self.reapply_inline_text_override(cx);
                    }
                    if !main_str_updates.is_empty() {
                        self.reconcile_canvas_text_inputs_for_state_changes(
                            None,
                            &main_str_updates,
                            window,
                            cx,
                        );
                    }
                    if is_variants {
                        let variant_updates: Vec<(String, Vec<(String, String)>)> = self
                            .client
                            .variants
                            .iter()
                            .filter_map(|v| {
                                let prev = prev_variant_strs.get(&v.id);
                                let changes: Vec<(String, String)> = v
                                    .snapshot
                                    .state
                                    .iter()
                                    .filter_map(|(k, val)| {
                                        let s = val.as_str()?;
                                        let changed =
                                            prev.and_then(|m| m.get(k)).is_none_or(|old| old != s);
                                        changed.then(|| (k.clone(), s.to_string()))
                                    })
                                    .collect();
                                (!changes.is_empty()).then(|| (v.id.clone(), changes))
                            })
                            .collect();
                        for (vid, changes) in variant_updates {
                            self.reconcile_canvas_text_inputs_for_state_changes(
                                Some(&vid),
                                &changes,
                                window,
                                cx,
                            );
                        }
                    }
                    if stick_chat_bottom {
                        self.chat_scroll.scroll_to_bottom();
                    }
                    if is_cfg_sync {
                        self.sync_ai_draft_from_server(cx);
                    }
                    if is_models_result {
                        self.maybe_autoselect_fetched_model(cx);
                    }
                    if is_error && self.client.ai_settings_open && !self.client.is_in_process {
                        self.backend.send(ClientMessage::RequestAiState);
                    }
                }
                BackendEvent::ChatStateUpdated(snap) => {
                    let stick_chat_bottom = self.is_chat_scrolled_near_bottom();
                    self.client.apply_chat_snapshot(snap);
                    if stick_chat_bottom {
                        self.chat_scroll.scroll_to_bottom();
                    }
                }
                BackendEvent::NodeAiUpdated(snap) => {
                    self.client.apply_node_ai_snapshot(snap);
                }
                BackendEvent::AiConfigUpdated(cfg) => {
                    self.client.ai_config = cfg;
                    self.sync_ai_draft_from_server(cx);
                }
                BackendEvent::AiModelsLoaded {
                    cache_key,
                    models,
                    error,
                } => {
                    if self.client.finish_models_fetch(
                        &cache_key,
                        &self.ai_config_draft,
                        models,
                        error,
                    ) {
                        self.maybe_autoselect_fetched_model(cx);
                    }
                }
                BackendEvent::Toast(msg) => {
                    self.client.show_toast(msg);
                }
            }
        }
        changed
    }

    fn reconcile_canvas_text_inputs_for_state_changes(
        &self,
        variant_id: Option<&str>,
        changes: &[(String, String)],
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if changes.is_empty() {
            return;
        }
        for (key, meta) in &self.canvas_input_meta {
            if meta.variant_id.as_deref() != variant_id {
                continue;
            }
            let Some(ref bound_state) = meta.state_name else {
                continue;
            };
            let Some(entity) = self.canvas_text_inputs.get(key) else {
                continue;
            };
            for (name, val) in changes {
                if name == bound_state {
                    let is_focused = entity.read(cx).focus_handle(cx).is_focused(window);
                    entity.update(cx, |inp, cx| {
                        inp.apply_external_value(val, is_focused, cx);
                    });
                }
            }
        }
    }

    fn resolve_themes(&self, window: &Window) -> (ResolvedTheme, ResolvedTheme) {
        let os_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        theme::resolve_studio_themes(self.client.color_scheme_pref, os_dark)
    }

    fn on_window_bounds_changed(&mut self, window: &Window) {
        if !self.studio_storage.is_enabled() || self.is_ui_test_active() || window.is_fullscreen() {
            return;
        }
        let vp = window.viewport_size();
        let next_w = storage::saved_window_width(f32::from(vp.width));
        let next_h = storage::saved_window_height(f32::from(vp.height));
        let changed = self
            .studio_state
            .window_width
            .is_none_or(|prev| (prev - next_w).abs() >= 1.0)
            || self
                .studio_state
                .window_height
                .is_none_or(|prev| (prev - next_h).abs() >= 1.0);
        if changed {
            self.studio_state.window_width = Some(next_w);
            self.studio_state.window_height = Some(next_h);
            self.schedule_studio_state_save(300);
        }
    }

    fn current_studio_settings(&self) -> StudioSettings {
        StudioSettings {
            schema_version: storage::STUDIO_SETTINGS_SCHEMA_VERSION,
            color_scheme_pref: self.client.color_scheme_pref,
            viewport: self.client.viewport.clone().sanitized(),
            inspector_presentation: self.client.presentation,
            chat_presentation: self.client.chat_presentation,
            mock_mode: self.client.mock_mode,
            ai_advanced_settings_open: self.ai_advanced_settings_open,
            left_drawer_pinned: self.client.left_drawer_pinned,
        }
    }

    pub(super) fn schedule_studio_settings_save(&mut self, delay_ms: u64) {
        if !self.studio_storage.is_enabled() || self.is_ui_test_active() {
            return;
        }
        let next = self.current_studio_settings();
        if next != self.studio_settings {
            self.studio_settings = next;
            self.studio_settings_dirty = true;
            self.pending_studio_settings_save_at =
                Some(Instant::now() + Duration::from_millis(delay_ms));
        }
    }

    fn spawn_persist_studio_settings(&mut self, cx: &mut Context<Self>) {
        self.pending_studio_settings_save_at = None;
        if !self.studio_storage.is_enabled() || self.is_ui_test_active() {
            self.studio_settings_dirty = false;
            return;
        }
        let next = self.current_studio_settings();
        if !self.studio_settings_dirty && next == self.studio_settings {
            return;
        }
        self.studio_settings = next.clone();
        self.studio_settings_dirty = false;
        let storage = self.studio_storage.clone();
        let lock = std::sync::Arc::clone(&self.storage_write_lock);
        cx.background_executor()
            .spawn(async move {
                let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(err) = storage.save_settings(&next) {
                    tracing::warn!("failed to save studio settings: {err}");
                }
            })
            .detach();
    }

    fn persist_studio_settings_now(&mut self) {
        self.pending_studio_settings_save_at = None;
        if !self.studio_storage.is_enabled() || self.is_ui_test_active() {
            self.studio_settings_dirty = false;
            return;
        }
        let next = self.current_studio_settings();
        if self.studio_settings_dirty || next != self.studio_settings {
            self.studio_settings = next;
            self.studio_settings_dirty = false;
            let _guard = self
                .storage_write_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Err(err) = self.studio_storage.save_settings(&self.studio_settings) {
                tracing::warn!("failed to save studio settings: {err}");
            }
        }
    }

    pub(super) fn set_viewport_config(&mut self, next: ViewportConfig, cx: &mut Context<Self>) {
        let sanitized = next.sanitized();
        let size_changed = self.client.viewport.active_size() != sanitized.active_size();
        if let Some((w, h)) = sanitized.active_size() {
            self.viewport_last_responsive_size = (w, h);
            self.viewport_width_input
                .update(cx, |inp, cx| inp.set_text(w.to_string(), cx));
            self.viewport_height_input
                .update(cx, |inp, cx| inp.set_text(h.to_string(), cx));
            if self.client.snapshot.is_some() && !self.client.canvas_is_component_preview() {
                self.last_sent_viewport = Some((w, h));
                self.client.last_viewport_size = (f64::from(w), f64::from(h));
                self.backend.send(ClientMessage::SetViewport {
                    width: f64::from(w),
                    height: f64::from(h),
                });
            }
        } else {
            self.last_sent_viewport = None;
        }
        self.client.viewport = sanitized;
        if size_changed {
            self.viewport_stage_scroll
                .set_offset(point(px(0.0), px(0.0)));
        }
        self.schedule_studio_settings_save(50);
    }

    fn apply_viewport_dimension_input(
        &mut self,
        is_width: bool,
        raw: &str,
        commit_clamp: bool,
        cx: &mut Context<Self>,
    ) {
        let (cur_w, cur_h) = self
            .client
            .viewport
            .active_size()
            .unwrap_or(self.viewport_last_responsive_size);
        let trimmed = raw.trim();
        let parsed = trimmed.parse::<u32>().ok();
        let (min_v, max_v) = if is_width {
            (MIN_VIEWPORT_WIDTH, MAX_VIEWPORT_WIDTH)
        } else {
            (MIN_VIEWPORT_HEIGHT, MAX_VIEWPORT_HEIGHT)
        };

        if let Some(val) = parsed {
            if (min_v..=max_v).contains(&val) {
                let (next_w, next_h) = if is_width { (val, cur_h) } else { (cur_w, val) };
                if next_w == cur_w && next_h == cur_h && self.client.viewport.is_active() {
                    return;
                }
                self.viewport_last_responsive_size = (next_w, next_h);
                self.client.viewport = self.client.viewport.with_dimensions(next_w, next_h);
                self.schedule_studio_settings_save(200);
                cx.notify();
                return;
            }
            if commit_clamp {
                let clamped = val.clamp(min_v, max_v);
                let (next_w, next_h) = if is_width {
                    (clamped, cur_h)
                } else {
                    (cur_w, clamped)
                };
                if next_w == cur_w && next_h == cur_h && self.client.viewport.is_active() {
                    let target = if is_width {
                        &self.viewport_width_input
                    } else {
                        &self.viewport_height_input
                    };
                    target.update(cx, |inp, cx| inp.set_text(clamped.to_string(), cx));
                    cx.notify();
                    return;
                }
                self.set_viewport_config(
                    ViewportConfig::Responsive {
                        width: next_w,
                        height: next_h,
                    },
                    cx,
                );
                cx.notify();
            }
        } else if commit_clamp {
            let restore = if is_width { cur_w } else { cur_h };
            let target = if is_width {
                &self.viewport_width_input
            } else {
                &self.viewport_height_input
            };
            target.update(cx, |inp, cx| inp.set_text(restore.to_string(), cx));
            cx.notify();
        }
    }

    fn schedule_studio_state_save(&mut self, delay_ms: u64) {
        if !self.studio_storage.is_enabled() || self.is_ui_test_active() {
            return;
        }
        self.studio_state_dirty = true;
        self.pending_studio_state_save_at = Some(Instant::now() + Duration::from_millis(delay_ms));
    }

    fn spawn_persist_studio_state(&mut self, cx: &mut Context<Self>) {
        self.pending_studio_state_save_at = None;
        if !self.studio_storage.is_enabled() || self.is_ui_test_active() {
            self.studio_state_dirty = false;
            return;
        }
        self.studio_state_dirty = false;
        let storage = self.studio_storage.clone();
        let state = self.studio_state.clone();
        let lock = std::sync::Arc::clone(&self.storage_write_lock);
        cx.background_executor()
            .spawn(async move {
                let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(err) = storage.save_state(&state) {
                    tracing::warn!("failed to save studio state: {err}");
                }
            })
            .detach();
    }

    fn persist_studio_state_now(&mut self) {
        self.pending_studio_state_save_at = None;
        if !self.studio_storage.is_enabled() || self.is_ui_test_active() {
            self.studio_state_dirty = false;
            return;
        }
        self.studio_state_dirty = false;
        let _guard = self
            .storage_write_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Err(err) = self.studio_storage.save_state(&self.studio_state) {
            tracing::warn!("failed to save studio state: {err}");
        }
    }

    fn sync_ai_draft_from_server(&mut self, cx: &mut Context<Self>) {
        if !self.client.ai_settings_open {
            self.ai_config_draft = self.client.ai_config.clone();
        } else if self.pending_ai_config_save_at.is_none()
            && matches!(self.pending_secret_update, SecretUpdate::Unchanged)
        {
            self.ai_config_draft.api_key_saved = self.client.ai_config.api_key_saved;
            self.ai_config_draft.api_key_source = self.client.ai_config.api_key_source.clone();
            self.ai_config_draft.active_api_profile_id =
                self.client.ai_config.active_api_profile_id.clone();
            self.ai_config_draft.api_profiles = self.client.ai_config.api_profiles.clone();
        }
        if !self.initial_models_restored {
            self.initial_models_restored = true;
            if self.client.has_cached_models_for(&self.ai_config_draft) {
                self.request_fetch_ai_models(false, cx);
            }
        }
    }

    fn flush_all_pending_saves(&mut self, window: Option<&Window>, cx: Option<&mut Context<Self>>) {
        if let Some(win) = window
            && self.studio_storage.is_enabled()
            && !self.is_ui_test_active()
            && !win.is_fullscreen()
        {
            let vp = win.viewport_size();
            let next_w = storage::saved_window_width(f32::from(vp.width));
            let next_h = storage::saved_window_height(f32::from(vp.height));
            let changed = self
                .studio_state
                .window_width
                .is_none_or(|prev| (prev - next_w).abs() >= 1.0)
                || self
                    .studio_state
                    .window_height
                    .is_none_or(|prev| (prev - next_h).abs() >= 1.0);
            if changed {
                self.studio_state.window_width = Some(next_w);
                self.studio_state.window_height = Some(next_h);
                self.studio_state_dirty = true;
            }
        }

        self.persist_studio_settings_now();
        if self.studio_state_dirty || self.pending_studio_state_save_at.is_some() {
            self.persist_studio_state_now();
        }

        self.flush_pending_ai_settings_save_blocking(cx);
    }

    fn sync_selection_transitions(&mut self, cx: &mut Context<Self>) {
        if self.last_selected_node != self.client.selected_node_id {
            let had_prev_node = self.last_selected_node.is_some();
            self.last_selected_node = self.client.selected_node_id.clone();
            self.last_selected_property = self.client.selected_property.clone();
            if had_prev_node && self.client.selected_node_id.is_some() {
                self.popover_offset = (0.0, 0.0);
            }
            if !self.node_ai_draft.is_empty() {
                self.node_ai_draft.clear();
                self.node_ai_input
                    .update(cx, |inp, cx| inp.set_text("", cx));
            }
            let node = self.client.selected_node().cloned();
            self.inspector_ui
                .on_selection_changed(node.as_ref(), self.client.selected_property.as_deref());
            if self.client.selected_node_id.is_some()
                && !self.client.is_comparing_variants()
                && self.client.presentation == InspectorPresentation::SidePanel
                && !(had_prev_node && self.client.right_dock_tab == RightDockTab::Chat)
            {
                self.client.right_dock_tab = RightDockTab::Edit;
                self.client.edit_panel_open = true;
            }
            self.icon_search_draft.clear();
            self.icon_search_query.clear();
            self.icon_search_input
                .update(cx, |inp, cx| inp.set_text("", cx));
            self.style_search_draft.clear();
            self.style_search_query.clear();
            self.style_search_input
                .update(cx, |inp, cx| inp.set_text("", cx));
            self.close_trigger_target_menu(cx);
            self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
        } else if self.last_selected_property != self.client.selected_property {
            self.last_selected_property = self.client.selected_property.clone();
            if let (Some(node), Some(prop)) = (
                self.client.selected_node(),
                self.client.selected_property.as_deref(),
            ) {
                let cat = InspectorCategory::for_prop(&node.kind, prop);
                self.inspector_ui.set_category(cat);
                self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
            }
        }
    }

    fn select_node(&mut self, node_id: Option<String>, prop: Option<String>, note: Option<String>) {
        if node_id.is_some()
            && !self.client.is_comparing_variants()
            && self.client.presentation == InspectorPresentation::SidePanel
        {
            self.client.right_dock_tab = RightDockTab::Edit;
            self.client.edit_panel_open = true;
        }
        let msg = self.client.select_node(node_id, prop, note);
        if !self.client.is_component_tab_active() {
            self.backend.send(msg);
        }
    }

    fn begin_inline_text_edit(
        &mut self,
        node_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.client.is_edit_mode() || self.client.is_comparing_variants() {
            return;
        }
        if self.inline_text_edit.is_some() {
            self.finish_inline_text_edit(cx);
        }
        let Some(node) = self
            .client
            .snapshot
            .as_ref()
            .and_then(|snap| snap.tree.find_by_id(&node_id))
            .cloned()
        else {
            return;
        };
        let is_rich = canvas_view::inline_editable_rich_text(&node);
        let can_inline_text = is_rich
            || canvas_view::inline_editable_text_prop(&node)
                .and_then(|prop| node.props.iter().find(|p| p.name == prop))
                .is_some_and(|p| matches!(p.provenance, PropProvenance::Literal { .. }));
        if !can_inline_text
            && let Some(comp_name) = node.component_name.as_deref().filter(|name| {
                *name != "__slot" && self.client.active_component_name() != Some(*name)
            })
        {
            self.open_workspace_tab(
                refinel_server::EditTarget::Component {
                    name: comp_name.to_string(),
                },
                cx,
            );
            return;
        }
        let prop = if is_rich {
            "value".to_string()
        } else {
            let Some(p) = canvas_view::inline_editable_text_prop(&node).map(ToOwned::to_owned)
            else {
                return;
            };
            let Some(prop_resolved) = node.props.iter().find(|pr| pr.name == p) else {
                return;
            };
            if !matches!(prop_resolved.provenance, PropProvenance::Literal { .. }) {
                return;
            }
            p
        };
        let (_, preview_theme) = self.resolve_themes(window);
        let Some(style) =
            canvas_view::inline_text_edit_style(&node, &self.client, &preview_theme, &self.fonts)
        else {
            return;
        };
        let mut current_value = String::new();
        let mut char_styles: Vec<InlineCharStyle> = Vec::new();
        let eff_props = self.client.effective_props(&node);
        let parent_bold = canvas_view::keyword_val(eff_props.get("weight")).is_some_and(|w| {
            matches!(
                w.to_ascii_lowercase().as_str(),
                "bold" | "semibold" | "heavy" | "black"
            )
        });
        let parent_underline = canvas_view::bool_val(eff_props.get("underline")).unwrap_or(false);
        let parent_strikethrough =
            canvas_view::bool_val(eff_props.get("strikethrough")).unwrap_or(false);
        let base_style = InlineCharStyle {
            bold: parent_bold,
            underline: parent_underline,
            strikethrough: parent_strikethrough,
            color: None,
            bg: None,
        };
        if is_rich {
            for span in &node.children {
                if span.kind != "span" {
                    continue;
                }
                let stxt = span
                    .props
                    .iter()
                    .find(|p| p.name == "value")
                    .and_then(|p| canvas_view::string_val(Some(&p.value)))
                    .unwrap_or_default();
                let mut st = base_style.clone();
                if let Some(w) = span
                    .props
                    .iter()
                    .find(|p| p.name == "weight")
                    .and_then(|p| canvas_view::keyword_val(Some(&p.value)))
                {
                    st.bold = matches!(
                        w.to_ascii_lowercase().as_str(),
                        "bold" | "semibold" | "heavy" | "black"
                    );
                }
                if let Some(p) = span.props.iter().find(|p| p.name == "underline") {
                    st.underline =
                        canvas_view::bool_val(Some(&p.value)).unwrap_or(parent_underline);
                }
                if let Some(p) = span.props.iter().find(|p| p.name == "strikethrough") {
                    st.strikethrough =
                        canvas_view::bool_val(Some(&p.value)).unwrap_or(parent_strikethrough);
                }
                if let Some(p) = span.props.iter().find(|p| p.name == "color") {
                    st.color = match &p.provenance {
                        PropProvenance::Token { token_ref, .. } => Some(token_ref.clone()),
                        _ => match &p.value {
                            ResolvedPropValue::Color { light, .. } => Some(light.clone()),
                            ResolvedPropValue::String { value } => Some(value.clone()),
                            _ => None,
                        },
                    };
                }
                if let Some(p) = span.props.iter().find(|p| p.name == "bg") {
                    st.bg = match &p.provenance {
                        PropProvenance::Token { token_ref, .. } => Some(token_ref.clone()),
                        _ => match &p.value {
                            ResolvedPropValue::Color { light, .. } => Some(light.clone()),
                            ResolvedPropValue::String { value } => Some(value.clone()),
                            _ => None,
                        },
                    };
                }
                for _ in stxt.chars() {
                    char_styles.push(st.clone());
                }
                current_value.push_str(&stxt);
            }
        } else {
            current_value = eff_props
                .get(&prop)
                .and_then(|value| canvas_view::string_val(Some(value)))
                .unwrap_or_default();
            char_styles = vec![base_style; current_value.chars().count()];
        }
        if self.client.selected_node_id.as_deref() != Some(node_id.as_str()) {
            self.select_node(Some(node_id.clone()), None, None);
        }
        let edit_node_id = editable_node_id(&node).to_string();
        let is_text_node = node.kind == "text";
        let initial_rich_spans = if is_text_node {
            self.resolve_inline_rich_spans(&current_value, &char_styles, preview_theme.is_dark)
        } else {
            Vec::new()
        };
        let input = cx.new(|cx| {
            let mut input = StudioTextInput::new(cx, current_value.clone(), "", style);
            if !initial_rich_spans.is_empty() {
                input.set_rich_spans(initial_rich_spans, cx);
            }
            input.select_all_content(cx);
            input
        });
        let sub_node_id = node_id.clone();
        let sub = cx.subscribe(&input, move |this, _entity, ev: &TextInputEvent, cx| {
            this.handle_inline_text_edit_event(&sub_node_id, ev, cx);
        });
        let handle = input.read(cx).focus_handle(cx);
        self.inline_text_edit = Some(InlineTextEditState {
            node_id,
            edit_node_id,
            prop,
            is_text_node,
            was_rich: is_rich,
            last_text: current_value,
            char_styles,
            input,
            _sub: sub,
        });
        window.focus(&handle);
        cx.notify();
    }

    fn apply_inline_text_live_update(&mut self, edit_node_id: &str, prop: &str, text: &str) {
        self.client.set_live_node_override(
            edit_node_id,
            prop,
            ResolvedPropValue::String {
                value: text.to_string(),
            },
        );
        if let Some(patch) = self.client.take_throttled_preview_patch() {
            self.backend.send(patch);
        }
    }

    fn resolve_inline_color_spec(&self, spec: &str, preview_is_dark: bool) -> Option<gpui::Hsla> {
        if let Some(tok_name) = spec.strip_prefix(":color/") {
            if let Some(pair) = self.client.effective_color_token(tok_name) {
                let hex = if preview_is_dark {
                    &pair.dark
                } else {
                    &pair.light
                };
                return theme::parse_hex_hsla(hex);
            }
            if let Some(tok) = self
                .client
                .snapshot
                .as_ref()
                .and_then(|s| s.tokens.colors.iter().find(|c| c.name == tok_name))
            {
                let hex = if preview_is_dark {
                    &tok.dark
                } else {
                    &tok.light
                };
                return theme::parse_hex_hsla(hex);
            }
            return None;
        }
        theme::parse_hex_hsla(spec)
    }

    fn resolve_inline_rich_spans(
        &self,
        text: &str,
        char_styles: &[InlineCharStyle],
        preview_is_dark: bool,
    ) -> Vec<(std::ops::Range<usize>, crate::text_input::RichSpanStyle)> {
        if text.is_empty() || char_styles.is_empty() {
            return Vec::new();
        }
        let char_indices: Vec<(usize, char)> = text.char_indices().collect();
        let n = char_indices.len();
        let mut out = Vec::new();
        let mut i = 0usize;
        while i < n {
            let st = char_styles.get(i).cloned().unwrap_or_default();
            let mut j = i + 1;
            while j < n && char_styles.get(j).cloned().unwrap_or_default() == st {
                j += 1;
            }
            let start_byte = char_indices[i].0;
            let end_byte = if j < n { char_indices[j].0 } else { text.len() };
            let resolved = crate::text_input::RichSpanStyle {
                bold: st.bold,
                underline: st.underline,
                strikethrough: st.strikethrough,
                color: st
                    .color
                    .as_deref()
                    .and_then(|c| self.resolve_inline_color_spec(c, preview_is_dark)),
                bg: st
                    .bg
                    .as_deref()
                    .and_then(|c| self.resolve_inline_color_spec(c, preview_is_dark)),
            };
            out.push((start_byte..end_byte, resolved));
            i = j;
        }
        out
    }

    fn build_rich_text_replace_op(
        &self,
        edit_node_id: &str,
        text: &str,
        char_styles: &[InlineCharStyle],
    ) -> Option<RewriteOp> {
        let app = refinel_core::parse_app(&self.client.source_code).ok()?;
        let doc = refinel_core::document::DocumentSpec::from_app(&app);
        let bare_id = edit_node_id
            .rsplit_once("::")
            .map(|(_, id)| id)
            .unwrap_or(edit_node_id);
        let active_comp = self.client.active_component_name();
        let active_screen = self
            .client
            .snapshot
            .as_ref()
            .map(|s| s.screen.as_str())
            .unwrap_or("");
        let mut node_spec = active_comp
            .and_then(|cname| doc.components.iter().find(|c| c.name == cname))
            .and_then(|c| find_node_spec_in_tree(&c.view, bare_id))
            .or_else(|| {
                doc.screens
                    .iter()
                    .find(|s| s.name == active_screen)
                    .and_then(|s| find_node_spec_in_tree(&s.view, bare_id))
            })
            .or_else(|| {
                doc.screens
                    .iter()
                    .find_map(|s| find_node_spec_in_tree(&s.view, bare_id))
            })
            .or_else(|| {
                doc.components
                    .iter()
                    .find_map(|c| find_node_spec_in_tree(&c.view, bare_id))
            })?
            .clone();

        let first_style = char_styles.first().cloned().unwrap_or_default();
        let all_uniform = !text.is_empty() && char_styles.iter().all(|s| *s == first_style);
        if text.is_empty() || (all_uniform && first_style.bg.is_none()) {
            node_spec.children.clear();
            node_spec.props.insert(
                "value".to_string(),
                refinel_core::document::PropValueSpec::Literal(LiteralValue::Str(text.to_string())),
            );
            if !text.is_empty() {
                if first_style.bold {
                    node_spec.props.insert(
                        "weight".to_string(),
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Keyword(
                            "bold".to_string(),
                        )),
                    );
                } else if matches!(
                    node_spec.props.get("weight"),
                    Some(refinel_core::document::PropValueSpec::Literal(
                        LiteralValue::Keyword(w)
                    )) if matches!(
                        w.to_ascii_lowercase().as_str(),
                        "bold" | "semibold" | "heavy" | "black"
                    )
                ) {
                    node_spec.props.remove("weight");
                }
                if first_style.underline {
                    node_spec.props.insert(
                        "underline".to_string(),
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Bool(true)),
                    );
                } else {
                    node_spec.props.remove("underline");
                }
                if first_style.strikethrough {
                    node_spec.props.insert(
                        "strikethrough".to_string(),
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Bool(true)),
                    );
                } else {
                    node_spec.props.remove("strikethrough");
                }
                if let Some(ref c) = first_style.color {
                    let val = if let Some(tok) = c.strip_prefix(":color/") {
                        refinel_core::document::PropValueSpec::TokenRef {
                            category: TokenCategory::Color,
                            name: tok.to_string(),
                        }
                    } else {
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Str(c.clone()))
                    };
                    node_spec.props.insert("color".to_string(), val);
                }
            }
        } else {
            node_spec.props.remove("value");
            // Move whole-text bold/underline/strikethrough down to individual spans so partial
            // un-bolding or un-underlining works predictably.
            if matches!(
                node_spec.props.get("weight"),
                Some(refinel_core::document::PropValueSpec::Literal(
                    LiteralValue::Keyword(w)
                )) if matches!(
                    w.to_ascii_lowercase().as_str(),
                    "bold" | "semibold" | "heavy" | "black"
                )
            ) {
                node_spec.props.remove("weight");
            }
            node_spec.props.remove("underline");
            node_spec.props.remove("strikethrough");
            let chars: Vec<char> = text.chars().collect();
            let mut spans: Vec<refinel_core::document::NodeSpec> = Vec::new();
            let mut i = 0usize;
            let mut span_idx = 0usize;
            while i < chars.len() {
                let st = char_styles.get(i).cloned().unwrap_or_default();
                let mut j = i + 1;
                while j < chars.len() && char_styles.get(j).cloned().unwrap_or_default() == st {
                    j += 1;
                }
                let chunk: String = chars[i..j].iter().collect();
                let mut props = std::collections::BTreeMap::new();
                props.insert(
                    "value".to_string(),
                    refinel_core::document::PropValueSpec::Literal(LiteralValue::Str(chunk)),
                );
                if st.bold {
                    props.insert(
                        "weight".to_string(),
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Keyword(
                            "bold".to_string(),
                        )),
                    );
                }
                if st.underline {
                    props.insert(
                        "underline".to_string(),
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Bool(true)),
                    );
                }
                if st.strikethrough {
                    props.insert(
                        "strikethrough".to_string(),
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Bool(true)),
                    );
                }
                if let Some(ref c) = st.color {
                    let val = if let Some(tok) = c.strip_prefix(":color/") {
                        refinel_core::document::PropValueSpec::TokenRef {
                            category: TokenCategory::Color,
                            name: tok.to_string(),
                        }
                    } else {
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Str(c.clone()))
                    };
                    props.insert("color".to_string(), val);
                }
                if let Some(ref bg) = st.bg {
                    let val = if let Some(tok) = bg.strip_prefix(":color/") {
                        refinel_core::document::PropValueSpec::TokenRef {
                            category: TokenCategory::Color,
                            name: tok.to_string(),
                        }
                    } else {
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Str(
                            bg.clone(),
                        ))
                    };
                    props.insert("bg".to_string(), val);
                }
                span_idx += 1;
                spans.push(refinel_core::document::NodeSpec {
                    id: Some(format!("{bare_id}_sp{span_idx}")),
                    kind: "span".to_string(),
                    props,
                    states: Vec::new(),
                    condition: None,
                    for_loop: None,
                    children: Vec::new(),
                });
                i = j;
            }
            node_spec.children = spans;
        }

        Some(RewriteOp::ReplaceNodeTree {
            node_id: edit_node_id.to_string(),
            node: node_spec,
        })
    }

    fn build_uniform_text_prop_ops(
        &self,
        edit_node_id: &str,
        prop: &str,
        text: &str,
        style: &InlineCharStyle,
    ) -> Vec<RewriteOp> {
        let mut ops = Vec::new();
        if !self.is_redundant_literal_string(edit_node_id, prop, text) {
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: edit_node_id.to_string(),
                prop: prop.to_string(),
                value: LiteralValue::Str(text.to_string()),
            });
        }
        let cur_weight_bold = self
            .client
            .committed_node_prop(edit_node_id, "weight")
            .and_then(|p| canvas_view::keyword_val(Some(&p.value)))
            .is_some_and(|w| {
                matches!(
                    w.to_ascii_lowercase().as_str(),
                    "bold" | "semibold" | "heavy" | "black"
                )
            });
        if style.bold && !cur_weight_bold {
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: edit_node_id.to_string(),
                prop: "weight".to_string(),
                value: LiteralValue::Keyword("bold".to_string()),
            });
        } else if !style.bold && cur_weight_bold {
            ops.push(RewriteOp::RemoveNodeProp {
                node_id: edit_node_id.to_string(),
                prop: "weight".to_string(),
            });
        }
        let cur_ul = self
            .client
            .committed_node_prop(edit_node_id, "underline")
            .and_then(|p| canvas_view::bool_val(Some(&p.value)))
            .unwrap_or(false);
        if style.underline && !cur_ul {
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: edit_node_id.to_string(),
                prop: "underline".to_string(),
                value: LiteralValue::Bool(true),
            });
        } else if !style.underline && cur_ul {
            ops.push(RewriteOp::RemoveNodeProp {
                node_id: edit_node_id.to_string(),
                prop: "underline".to_string(),
            });
        }
        let cur_st = self
            .client
            .committed_node_prop(edit_node_id, "strikethrough")
            .and_then(|p| canvas_view::bool_val(Some(&p.value)))
            .unwrap_or(false);
        if style.strikethrough && !cur_st {
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: edit_node_id.to_string(),
                prop: "strikethrough".to_string(),
                value: LiteralValue::Bool(true),
            });
        } else if !style.strikethrough && cur_st {
            ops.push(RewriteOp::RemoveNodeProp {
                node_id: edit_node_id.to_string(),
                prop: "strikethrough".to_string(),
            });
        }
        if let Some(ref c) = style.color {
            if c.starts_with(":color/") {
                ops.push(RewriteOp::SetNodePropToken {
                    node_id: edit_node_id.to_string(),
                    prop: "color".to_string(),
                    token_ref: c.clone(),
                });
            } else {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: edit_node_id.to_string(),
                    prop: "color".to_string(),
                    value: LiteralValue::Str(c.clone()),
                });
            }
        }
        ops
    }

    pub(super) fn apply_inline_rich_format(
        &mut self,
        patch: InlineRichStylePatch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.inline_text_edit.as_mut() else {
            return;
        };
        if !edit.is_text_node {
            return;
        }
        let text = edit.input.read(cx).text().to_string();
        let byte_range = edit.input.read(cx).selected_range();
        let char_range = byte_range_to_char_range(&text, byte_range);
        if char_range.is_empty() {
            return;
        }
        if edit.char_styles.len() != text.chars().count() {
            edit.char_styles =
                sync_char_styles_for_text_change(&edit.last_text, &edit.char_styles, &text);
            edit.last_text = text.clone();
        }
        let slice = &edit.char_styles[char_range.clone()];
        match patch {
            InlineRichStylePatch::ToggleBold => {
                let target = !slice.iter().all(|s| s.bold);
                for s in &mut edit.char_styles[char_range] {
                    s.bold = target;
                }
            }
            InlineRichStylePatch::ToggleUnderline => {
                let target = !slice.iter().all(|s| s.underline);
                for s in &mut edit.char_styles[char_range] {
                    s.underline = target;
                }
            }
            InlineRichStylePatch::ToggleStrikethrough => {
                let target = !slice.iter().all(|s| s.strikethrough);
                for s in &mut edit.char_styles[char_range] {
                    s.strikethrough = target;
                }
            }
            InlineRichStylePatch::ToggleHighlight => {
                let target = if slice.iter().all(|s| s.bg.is_some()) {
                    None
                } else {
                    Some("#FEF08A".to_string())
                };
                for s in &mut edit.char_styles[char_range] {
                    s.bg = target.clone();
                }
            }
            InlineRichStylePatch::SetColor(col) => {
                for s in &mut edit.char_styles[char_range] {
                    s.color = col.clone();
                }
            }
        }
        let first_style = edit.char_styles.first().cloned().unwrap_or_default();
        let all_uniform = !text.is_empty() && edit.char_styles.iter().all(|s| *s == first_style);
        let needs_spans = !text.is_empty() && (!all_uniform || first_style.bg.is_some());
        let had_spans = edit.was_rich;
        edit.was_rich = needs_spans;
        let edit_node_id = edit.edit_node_id.clone();
        let prop = edit.prop.clone();
        let styles_snapshot = edit.char_styles.clone();
        let input_entity = edit.input.clone();
        let input_handle = input_entity.read(cx).focus_handle(cx);
        let (_, preview_theme) = self.resolve_themes(window);
        let rich_spans =
            self.resolve_inline_rich_spans(&text, &styles_snapshot, preview_theme.is_dark);
        input_entity.update(cx, |inp, cx| {
            inp.set_rich_spans(rich_spans, cx);
        });
        if !had_spans && !needs_spans {
            let ops = self.build_uniform_text_prop_ops(&edit_node_id, &prop, &text, &first_style);
            if !ops.is_empty() {
                self.send_commit_ops(ops);
            }
        } else if let Some(op) =
            self.build_rich_text_replace_op(&edit_node_id, &text, &styles_snapshot)
        {
            self.send_commit_ops(vec![op]);
        }
        window.focus(&input_handle);
        cx.notify();
    }

    fn handle_inline_text_edit_event(
        &mut self,
        node_id: &str,
        ev: &TextInputEvent,
        cx: &mut Context<Self>,
    ) {
        let Some((current_node_id, edit_node_id, prop, use_rich_commit)) =
            self.inline_text_edit.as_mut().map(|e| {
                if let TextInputEvent::Changed(val) = ev {
                    e.char_styles =
                        sync_char_styles_for_text_change(&e.last_text, &e.char_styles, val);
                    e.last_text = val.clone();
                }
                (
                    e.node_id.clone(),
                    e.edit_node_id.clone(),
                    e.prop.clone(),
                    e.was_rich || e.has_any_rich_style(),
                )
            })
        else {
            return;
        };
        if current_node_id != node_id {
            return;
        }
        match ev {
            TextInputEvent::Changed(val) => {
                if let Some((input_entity, styles, is_text_node)) = self
                    .inline_text_edit
                    .as_ref()
                    .map(|e| (e.input.clone(), e.char_styles.clone(), e.is_text_node))
                    && is_text_node
                {
                    let is_dark = self.client.color_scheme_pref.is_dark();
                    let spans = self.resolve_inline_rich_spans(val, &styles, is_dark);
                    input_entity.update(cx, |inp, cx| {
                        inp.set_rich_spans(spans, cx);
                    });
                }
                let key = format!("inline:{edit_node_id}:{prop}");
                if use_rich_commit {
                    let styles = self
                        .inline_text_edit
                        .as_ref()
                        .map(|e| e.char_styles.clone())
                        .unwrap_or_default();
                    if let Some(op) = self.build_rich_text_replace_op(&edit_node_id, val, &styles) {
                        self.client.schedule_debounced_commit(key, 350, vec![op]);
                    }
                } else {
                    self.apply_inline_text_live_update(&edit_node_id, &prop, val);
                    if self.is_redundant_literal_string(&edit_node_id, &prop, val) {
                        self.client.cancel_debounced_commit(&key);
                        self.client.clear_live_node_override(&edit_node_id, &prop);
                    } else {
                        self.client.schedule_debounced_commit(
                            key,
                            350,
                            vec![RewriteOp::SetNodePropLiteral {
                                node_id: edit_node_id,
                                prop,
                                value: LiteralValue::Str(val.clone()),
                            }],
                        );
                    }
                }
                cx.notify();
            }
            TextInputEvent::Submitted(_) | TextInputEvent::Blurred(_) => {
                self.finish_inline_text_edit(cx);
            }
        }
    }

    fn finish_inline_text_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.inline_text_edit.take() else {
            return;
        };
        let key = format!("inline:{}:{}", edit.edit_node_id, edit.prop);
        self.client.cancel_debounced_commit(&key);
        let text = edit.input.read(cx).text().to_string();
        let styles = sync_char_styles_for_text_change(&edit.last_text, &edit.char_styles, &text);
        let first_style = styles.first().cloned().unwrap_or_default();
        let all_uniform = !text.is_empty() && styles.iter().all(|s| *s == first_style);
        let needs_spans = !text.is_empty() && (!all_uniform || first_style.bg.is_some());
        if edit.was_rich || needs_spans {
            if let Some(op) = self.build_rich_text_replace_op(&edit.edit_node_id, &text, &styles) {
                self.send_commit_ops(vec![op]);
            }
        } else if edit.is_text_node && !text.is_empty() {
            let ops = self.build_uniform_text_prop_ops(
                &edit.edit_node_id,
                &edit.prop,
                &text,
                &first_style,
            );
            if ops.is_empty() {
                self.client
                    .clear_live_node_override(&edit.edit_node_id, &edit.prop);
            } else {
                self.send_commit_ops(ops);
            }
        } else if self.is_redundant_literal_string(&edit.edit_node_id, &edit.prop, &text) {
            self.client
                .clear_live_node_override(&edit.edit_node_id, &edit.prop);
        } else {
            self.apply_inline_text_live_update(&edit.edit_node_id, &edit.prop, &text);
            self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                node_id: edit.edit_node_id.clone(),
                prop: edit.prop.clone(),
                value: LiteralValue::Str(text),
            }]);
        }
        cx.notify();
    }

    fn sync_inline_text_edit_state(&mut self, cx: &mut Context<Self>) {
        // An active inline edit persists even after the momentary Option key is released
        // (and Edit Mode returns to Run Mode), so the user can select text and type normally.
        let still_valid = {
            let Some(edit) = self.inline_text_edit.as_ref() else {
                return;
            };
            let node_exists = self
                .client
                .snapshot
                .as_ref()
                .is_some_and(|snap| snap.tree.find_by_id(&edit.node_id).is_some());
            inline_text_edit_target_is_valid(
                self.client.is_comparing_variants(),
                self.client.selected_node_id.as_deref(),
                node_exists,
                &edit.node_id,
            )
        };
        if !still_valid {
            self.finish_inline_text_edit(cx);
        }
    }

    fn reapply_inline_text_override(&mut self, cx: &Context<Self>) {
        let Some((node_id, edit_node_id, prop, text)) =
            self.inline_text_edit.as_ref().map(|edit| {
                (
                    edit.node_id.clone(),
                    edit.edit_node_id.clone(),
                    edit.prop.clone(),
                    edit.input.read(cx).text().to_string(),
                )
            })
        else {
            return;
        };
        let node_exists = self
            .client
            .snapshot
            .as_ref()
            .is_some_and(|snap| snap.tree.find_by_id(&node_id).is_some());
        if node_exists {
            self.client.set_live_node_override(
                &edit_node_id,
                &prop,
                ResolvedPropValue::String { value: text },
            );
        }
    }

    /// Shows the always-open chat inside the right-hand dock and makes the inspector share that
    /// dock so both panels remain reachable through the tab bar.
    fn open_chat_docked(&mut self) {
        self.client.chat_presentation = InspectorPresentation::SidePanel;
        if self.client.presentation != InspectorPresentation::SidePanel {
            self.client.presentation = InspectorPresentation::SidePanel;
            self.popover_offset = (0.0, 0.0);
            self.studio_state.popover_offset = (0.0, 0.0);
        }
        self.client.right_dock_tab = RightDockTab::Chat;
        self.chat_popover_offset = (0.0, 0.0);
        self.studio_state.chat_popover_offset = (0.0, 0.0);
        self.schedule_studio_settings_save(50);
        self.schedule_studio_state_save(200);
    }

    fn set_right_dock_tab(&mut self, tab: RightDockTab) {
        match tab {
            RightDockTab::Chat => self.open_chat_docked(),
            RightDockTab::Edit => {
                self.client.right_dock_tab = RightDockTab::Edit;
                self.client.edit_panel_open = true;
                if self.client.presentation != InspectorPresentation::SidePanel {
                    self.client.presentation = InspectorPresentation::SidePanel;
                    self.popover_offset = (0.0, 0.0);
                    self.studio_state.popover_offset = (0.0, 0.0);
                }
                self.schedule_studio_settings_save(50);
                self.schedule_studio_state_save(200);
            }
        }
    }

    fn sync_viewport_to_responsive_condition(&mut self, cond: ViewportCondition) {
        if self.client.canvas_is_component_preview() {
            return;
        }
        let cur_w = self
            .last_sent_viewport
            .map(|(w, _)| w as f64)
            .unwrap_or(self.inspector_ui.preview_viewport_width.max(320.0));
        let already_matches = match cond {
            ViewportCondition::Below { width, inclusive } => {
                if inclusive {
                    cur_w <= width
                } else {
                    cur_w < width
                }
            }
            ViewportCondition::AtLeast { width, exclusive } => {
                if exclusive {
                    cur_w > width
                } else {
                    cur_w >= width
                }
            }
            ViewportCondition::Between {
                min,
                min_exclusive,
                max,
                max_inclusive,
            } => {
                let lo_ok = if min_exclusive {
                    cur_w > min
                } else {
                    cur_w >= min
                };
                let hi_ok = if max_inclusive {
                    cur_w <= max
                } else {
                    cur_w < max
                };
                lo_ok && hi_ok
            }
        };
        if already_matches {
            return;
        }
        let target_w = cond.representative_viewport_width().round() as u32;
        let cur_h = self
            .client
            .viewport
            .active_size()
            .map(|(_, h)| h)
            .or_else(|| self.last_sent_viewport.map(|(_, h)| h))
            .unwrap_or(DEFAULT_RESPONSIVE_HEIGHT);
        let next_vp = ViewportConfig::Responsive {
            width: target_w,
            height: cur_h,
        }
        .sanitized();
        let size_changed = self.client.viewport.active_size() != next_vp.active_size();
        self.client.viewport = next_vp;
        if size_changed {
            self.viewport_stage_scroll
                .set_offset(point(px(0.0), px(0.0)));
        }
        if let Some((w, h)) = self.client.viewport.active_size() {
            self.viewport_last_responsive_size = (w, h);
            self.last_sent_viewport = Some((w, h));
            self.client.last_viewport_size = (w as f64, h as f64);
            self.inspector_ui.preview_viewport_width = w as f64;
            self.backend.send(ClientMessage::SetViewport {
                width: w as f64,
                height: h as f64,
            });
        }
    }

    fn send_commit_ops(&mut self, ops: Vec<RewriteOp>) {
        let mut normalized = self.client.prepare_rewrite_ops(ops);
        if let Some(pending) = self.inspector_ui.pending_responsive_state.clone() {
            let targets_pending = normalized.iter().any(|op| match op {
                RewriteOp::SetNodeStatePropLiteral {
                    node_id,
                    state_name,
                    ..
                }
                | RewriteOp::SetNodeStatePropToken {
                    node_id,
                    state_name,
                    ..
                }
                | RewriteOp::SetNodeStatePropIcon {
                    node_id,
                    state_name,
                    ..
                }
                | RewriteOp::SetNodeStatePropAsset {
                    node_id,
                    state_name,
                    ..
                }
                | RewriteOp::SetNodeStatePropValue {
                    node_id,
                    state_name,
                    ..
                }
                | RewriteOp::SetNodeStateCondition {
                    node_id,
                    state_name,
                    ..
                } => node_id == &pending.node_id && state_name == &pending.state_name,
                _ => false,
            });
            let already_upserts = normalized.iter().any(|op| {
                matches!(
                    op,
                    RewriteOp::UpsertNodeState { node_id, state }
                        if node_id == &pending.node_id && state.name == pending.state_name
                )
            });
            if targets_pending && !already_upserts && !pending.upsert_sent {
                normalized.insert(
                    0,
                    build_upsert_responsive_state_op(
                        &pending.node_id,
                        &pending.state_name,
                        pending.condition,
                    ),
                );
                if let Some(cur) = self.inspector_ui.pending_responsive_state.as_mut() {
                    cur.upsert_sent = true;
                }
            }
        }
        let mut motion_nodes: Vec<String> = Vec::new();
        let mut trigger_nodes: Vec<String> = Vec::new();
        for op in &normalized {
            if let RewriteOp::SetNodePropLiteral { node_id, prop, .. }
            | RewriteOp::RemoveNodeProp { node_id, prop } = op
                && matches!(
                    prop.as_str(),
                    "animate" | "duration" | "delay" | "loop" | "easing" | "keyframes"
                )
                && !motion_nodes.contains(node_id)
            {
                motion_nodes.push(node_id.clone());
            }
            if let RewriteOp::SetNodePropLiteral { node_id, prop, .. }
            | RewriteOp::RemoveNodeProp { node_id, prop } = op
                && prop == "animate-on"
                && !trigger_nodes.contains(node_id)
            {
                trigger_nodes.push(node_id.clone());
            }
            if let RewriteOp::Rename {
                target: refinel_core::RenameTarget::Token,
                from: Some(old_name),
                to: new_name,
                category: Some(category),
                ..
            } = op
            {
                let cur = self.inspector_ui.selected_theme_token(*category);
                let matches_selected = cur == Some(old_name.as_str())
                    || (cur.is_none()
                        && self.active_theme_token_name(*category).as_deref()
                            == Some(old_name.as_str()));
                if matches_selected {
                    self.inspector_ui
                        .set_selected_theme_token(*category, Some(new_name.clone()));
                }
            }
        }
        for nid in motion_nodes {
            self.reset_node_animation(&nid);
        }
        for nid in trigger_nodes {
            self.animation_node_starts.remove(&nid);
        }
        if !normalized.is_empty() {
            let msg = self.client.commit_message_for_active_target(normalized);
            self.backend.send(msg);
        }
    }

    pub(super) fn flush_debounced_commits_now(&mut self) {
        let pending = self.client.drain_all_debounced_commits();
        for ops in pending {
            self.send_commit_ops(ops);
        }
    }

    pub(super) fn set_left_drawer(
        &mut self,
        kind: LeftDrawerKind,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.flush_debounced_commits_now();
        self.context_menu = None;
        self.clear_left_drawer_hover();
        self.left_drawer_new_component_open = false;
        self.left_drawer_search_draft.clear();
        self.left_drawer_search_query.clear();
        self.left_drawer_search_input
            .update(cx, |inp, cx| inp.set_text("", cx));
        self.inspector_ui.font_menu_open_key = None;
        self.inspector_ui.weight_menu_open_key = None;
        self.inspector_ui.icon_menu_open_key = None;
        self.inspector_ui.style_menu_open_key = None;
        self.inspector_ui.theme_token_menu_open = None;
        self.close_trigger_target_menu(cx);
        self.left_drawer_scroll.set_offset(point(px(0.0), px(0.0)));
        self.client.left_drawer = kind;
        if let Some(window) = window {
            if kind.is_navigation() {
                let handle = self.left_drawer_search_input.read(cx).focus_handle(cx);
                window.focus(&handle);
            } else {
                window.focus(&self.focus_handle);
            }
        }
        cx.notify();
    }

    pub(super) fn clear_left_drawer_hover(&mut self) {
        self.hover_preview_dwell.cancel();
        self.hovered_drawer_row = None;
        self.client.clear_hover_preview();
    }

    pub(super) fn clear_left_drawer_search(&mut self, cx: &mut Context<Self>) {
        self.left_drawer_search_draft.clear();
        self.left_drawer_search_query.clear();
        self.left_drawer_search_input
            .update(cx, |inp, cx| inp.set_text("", cx));
        self.clear_left_drawer_hover();
        cx.notify();
    }

    pub(super) fn schedule_hover_left_drawer_row(
        &mut self,
        row: left_drawer::DrawerRowKey,
        cx: &mut Context<Self>,
    ) {
        if self.hovered_drawer_row.as_ref() == Some(&row)
            && (self.hover_preview_dwell.is_pending_for(&row)
                || self.client.hover_preview_target.as_ref() == Some(&row.target))
        {
            return;
        }
        self.hovered_drawer_row = Some(row.clone());
        self.hover_preview_dwell.schedule(row, Instant::now());
        cx.notify();
    }

    pub(super) fn poll_pending_long_press(&mut self, now: Instant) -> bool {
        if self.client.is_edit_mode() || self.client.is_comparing_variants() {
            return self.pending_long_press.take().is_some();
        }
        let ready = self.pending_long_press.as_ref().is_some_and(|lp| {
            now.saturating_duration_since(lp.started_at) >= Duration::from_millis(500)
        });
        if !ready {
            return false;
        }
        if let Some(lp) = self.pending_long_press.take() {
            self.backend.send(ClientMessage::InvokeAction {
                action: lp.action,
                args: lp.args,
            });
            return true;
        }
        false
    }

    pub(super) fn start_pending_long_press(&mut self, start: LongPressStart) {
        if self.client.is_edit_mode() || self.client.is_comparing_variants() {
            return;
        }
        self.pending_long_press = Some(PendingLongPress {
            node_id: start.node_id,
            action: start.action,
            args: start.args,
            start_pos: start.start_pos,
            started_at: Instant::now(),
            tap_fallback: start.tap_fallback,
            tap_event_source: start.tap_event_source,
        });
    }

    pub(super) fn poll_pending_hover_preview(&mut self, now: Instant) -> bool {
        let Some(row) = self.hover_preview_dwell.poll_ready(now) else {
            return false;
        };
        if self.client.left_drawer == LeftDrawerKind::None
            || self.hovered_drawer_row.as_ref() != Some(&row)
        {
            return false;
        }
        if let Some(msg) = self.client.set_hover_preview(Some(row.target)) {
            self.backend.send(msg);
        }
        true
    }

    pub(super) fn hover_left_drawer_row(
        &mut self,
        row: Option<left_drawer::DrawerRowKey>,
        cx: &mut Context<Self>,
    ) {
        self.hover_preview_dwell.cancel();
        let target = row.as_ref().map(|r| r.target.clone());
        self.hovered_drawer_row = row;
        if let Some(msg) = self.client.set_hover_preview(target) {
            self.backend.send(msg);
        }
        cx.notify();
    }

    pub(super) fn hover_left_drawer_target(
        &mut self,
        target: Option<refinel_server::EditTarget>,
        cx: &mut Context<Self>,
    ) {
        let row = target.and_then(|t| {
            let snap = self.client.snapshot.as_ref()?;
            let rows = left_drawer::ordered_drawer_rows(
                self.client.left_drawer,
                &snap.tokens,
                self.client.active_app_screen_name(),
                self.client.active_component_name(),
                &self.left_drawer_search_query,
            );
            rows.into_iter()
                .find(|r| r.target == t)
                .or(Some(left_drawer::DrawerRowKey {
                    section: if t.is_component() {
                        left_drawer::DrawerSection::ComponentAll
                    } else {
                        left_drawer::DrawerSection::ScreenAll
                    },
                    target: t,
                }))
        });
        self.hover_left_drawer_row(row, cx);
    }

    pub(super) fn step_left_drawer_selection(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some(snap) = self.client.snapshot.as_ref() else {
            return;
        };
        let rows = left_drawer::ordered_drawer_rows(
            self.client.left_drawer,
            &snap.tokens,
            self.client.active_app_screen_name(),
            self.client.active_component_name(),
            &self.left_drawer_search_query,
        );
        if rows.is_empty() {
            return;
        }
        let cur_idx = self
            .hovered_drawer_row
            .as_ref()
            .and_then(|cur| rows.iter().position(|r| r == cur))
            .or_else(|| {
                self.client
                    .active_target()
                    .and_then(|t| rows.iter().position(|r| &r.target == t))
            });
        let len = rows.len() as i32;
        let next_idx = match cur_idx {
            Some(idx) => ((idx as i32 + delta).rem_euclid(len)) as usize,
            None if delta >= 0 => 0,
            None => rows.len() - 1,
        };
        let next_row = rows[next_idx].clone();
        self.hover_left_drawer_row(Some(next_row), cx);
    }

    pub(super) fn confirm_left_drawer_row(
        &mut self,
        row: left_drawer::DrawerRowKey,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.last_confirmed_drawer_row = Some(row.clone());
        self.confirm_left_drawer_target(row.target, window, cx);
    }

    pub(super) fn confirm_left_drawer_target(
        &mut self,
        target: refinel_server::EditTarget,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.flush_debounced_commits_now();
        self.finish_inline_text_edit(cx);
        self.context_menu = None;
        self.hovered_canvas_node = None;
        self.hovered_spacing_handle = None;
        self.open_select_id = None;
        self.open_date_picker = None;
        self.clear_left_drawer_hover();

        if !self.client.left_drawer_pinned {
            self.client.left_drawer = LeftDrawerKind::None;
            self.left_drawer_new_component_open = false;
            self.left_drawer_search_draft.clear();
            self.left_drawer_search_query.clear();
            self.left_drawer_search_input
                .update(cx, |inp, cx| inp.set_text("", cx));
        }

        match target {
            refinel_server::EditTarget::Screen { name } => {
                let msg = self.client.select_app_screen(name);
                self.backend.send(msg);
            }
            refinel_server::EditTarget::Component { name } => {
                self.open_workspace_tab(refinel_server::EditTarget::Component { name }, cx);
            }
        }
        if let Some(window) = window {
            window.focus(&self.focus_handle);
        }
        cx.notify();
    }

    pub(super) fn confirm_highlighted_drawer_target(&mut self, cx: &mut Context<Self>) {
        if self.client.left_drawer == LeftDrawerKind::None {
            return;
        }
        let row = self.hovered_drawer_row.clone().or_else(|| {
            let snap = self.client.snapshot.as_ref()?;
            left_drawer::ordered_drawer_rows(
                self.client.left_drawer,
                &snap.tokens,
                self.client.active_app_screen_name(),
                self.client.active_component_name(),
                &self.left_drawer_search_query,
            )
            .into_iter()
            .next()
        });
        if let Some(row) = row {
            self.confirm_left_drawer_row(row, None, cx);
        }
    }

    pub(super) fn on_root_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.client.left_drawer.is_navigation()
            || ev.keystroke.modifiers.control
            || ev.keystroke.modifiers.platform
            || ev.keystroke.modifiers.alt
        {
            return;
        }
        match ev.keystroke.key.as_str() {
            "up" => {
                cx.stop_propagation();
                self.step_left_drawer_selection(-1, cx);
            }
            "down" => {
                cx.stop_propagation();
                self.step_left_drawer_selection(1, cx);
            }
            "enter" => {
                cx.stop_propagation();
                let row = self.hovered_drawer_row.clone().or_else(|| {
                    let snap = self.client.snapshot.as_ref()?;
                    left_drawer::ordered_drawer_rows(
                        self.client.left_drawer,
                        &snap.tokens,
                        self.client.active_app_screen_name(),
                        self.client.active_component_name(),
                        &self.left_drawer_search_query,
                    )
                    .into_iter()
                    .next()
                });
                if let Some(row) = row {
                    self.confirm_left_drawer_row(row, Some(window), cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn open_workspace_tab(
        &mut self,
        target: refinel_server::EditTarget,
        cx: &mut Context<Self>,
    ) {
        self.flush_debounced_commits_now();
        self.finish_inline_text_edit(cx);
        self.context_menu = None;
        self.clear_left_drawer_hover();
        self.open_select_id = None;
        self.open_date_picker = None;
        self.inspector_ui.armed_state_overrides.clear();
        self.inspector_ui.state_prop_menu_open = false;
        let msg = self.client.open_or_focus_tab(target);
        self.backend.send(msg);
        cx.notify();
    }

    pub(super) fn switch_workspace_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.flush_debounced_commits_now();
        self.finish_inline_text_edit(cx);
        self.context_menu = None;
        self.clear_left_drawer_hover();
        self.open_select_id = None;
        self.open_date_picker = None;
        self.inspector_ui.armed_state_overrides.clear();
        self.inspector_ui.state_prop_menu_open = false;
        if let Some(msg) = self.client.switch_to_tab(index) {
            self.backend.send(msg);
        }
        cx.notify();
    }

    pub(super) fn close_workspace_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.flush_debounced_commits_now();
        self.finish_inline_text_edit(cx);
        self.context_menu = None;
        self.clear_left_drawer_hover();
        self.open_select_id = None;
        self.open_date_picker = None;
        self.inspector_ui.armed_state_overrides.clear();
        self.inspector_ui.state_prop_menu_open = false;
        if let Some(msg) = self.client.close_tab(index) {
            self.backend.send(msg);
        }
        cx.notify();
    }

    pub(super) fn create_new_component_tab(&mut self, raw_name: String, cx: &mut Context<Self>) {
        let trimmed = raw_name.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.flush_debounced_commits_now();
        self.left_drawer_new_component_open = false;
        if !self.client.left_drawer_pinned {
            self.client.left_drawer = LeftDrawerKind::None;
        }
        self.clear_left_drawer_hover();
        self.new_component_draft.clear();
        self.new_component_input
            .update(cx, |inp, cx| inp.set_text("", cx));
        self.backend
            .send(ClientMessage::CreateComponent { name: trimmed });
        cx.notify();
    }

    fn is_chat_scrolled_near_bottom(&self) -> bool {
        let max_y = f32::from(self.chat_scroll.max_offset().height);
        let cur_y = -f32::from(self.chat_scroll.offset().y);
        max_y <= 1.0 || cur_y + 28.0 >= max_y
    }

    fn submit_chat_prompt(&mut self, prompt: String, cx: &mut Context<Self>) {
        let trimmed = prompt.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.chat_draft.clear();
        self.chat_input.update(cx, |inp, cx| inp.set_text("", cx));
        self.client.chat_busy = true;
        // Optimistically display user message immediately before backend responds.
        let id = self.next_local_chat_id;
        self.next_local_chat_id += 1;
        self.client.chat_messages.push(ChatMessage {
            id,
            role: ChatRole::User,
            content: trimmed.clone(),
            tool_summary: None,
            tool_calls: Vec::new(),
        });
        self.client.chat_streaming_text.clear();
        self.client.chat_active_tools.clear();
        self.chat_scroll.scroll_to_bottom();
        self.backend.send_chat(trimmed);
        cx.notify();
    }

    fn submit_node_ai_prompt(&mut self, node_id: String, prompt: String, cx: &mut Context<Self>) {
        let trimmed = prompt.trim().to_string();
        if trimmed.is_empty() || node_id.trim().is_empty() {
            return;
        }
        self.node_ai_draft.clear();
        self.node_ai_input
            .update(cx, |inp, cx| inp.set_text("", cx));
        self.client.node_ai = NodeAiSnapshot {
            node_id: Some(node_id.clone()),
            busy: true,
            streaming_text: String::new(),
            active_tools: Vec::new(),
            last_reply: None,
            last_error: None,
        };
        self.backend.send_node_ai(node_id, trimmed);
        cx.notify();
    }

    fn persist_ai_settings_now(&mut self, cx: &mut Context<Self>) {
        let _ = self.persist_ai_settings_internal(true, cx);
    }

    fn persist_ai_settings_internal(&mut self, fetch_models: bool, cx: &mut Context<Self>) -> bool {
        self.pending_ai_config_save_at = None;
        self.ai_config_draft.sync_active_profiles();
        let secret_update =
            std::mem::replace(&mut self.pending_secret_update, SecretUpdate::Unchanged);
        if self.ai_config_draft == self.client.ai_config
            && matches!(secret_update, SecretUpdate::Unchanged)
        {
            return false;
        }
        let secret_was_set = matches!(secret_update, SecretUpdate::Set(_));
        let secret_was_cleared = matches!(secret_update, SecretUpdate::Clear);
        if secret_was_set {
            self.ai_config_draft.api_key_saved = true;
            self.ai_config_draft.api_key_source = ApiKeySource::Keychain;
        } else if secret_was_cleared {
            self.ai_config_draft.api_key_saved = false;
            if self.ai_config_draft.api_key_source.is_keychain() {
                self.ai_config_draft.api_key_source = ApiKeySource::None;
            }
        }
        let next = self.ai_config_draft.clone();
        self.client.ai_config = next.clone();
        self.backend.save_ai_config(next, secret_update);
        if fetch_models {
            if secret_was_set {
                self.request_fetch_ai_models(true, cx);
            } else if secret_was_cleared {
                self.request_fetch_ai_models(false, cx);
            }
        }
        cx.notify();
        secret_was_set
    }

    fn flush_pending_ai_settings_save_blocking(&mut self, cx: Option<&mut Context<Self>>) {
        let had_pending = self.pending_ai_config_save_at.is_some();
        self.pending_ai_config_save_at = None;
        self.ai_config_draft.sync_active_profiles();
        let secret_update =
            std::mem::replace(&mut self.pending_secret_update, SecretUpdate::Unchanged);
        if !had_pending
            && self.ai_config_draft == self.client.ai_config
            && matches!(secret_update, SecretUpdate::Unchanged)
        {
            return;
        }
        if matches!(secret_update, SecretUpdate::Set(_)) {
            self.ai_config_draft.api_key_saved = true;
            self.ai_config_draft.api_key_source = ApiKeySource::Keychain;
        } else if matches!(secret_update, SecretUpdate::Clear) {
            self.ai_config_draft.api_key_saved = false;
            if self.ai_config_draft.api_key_source.is_keychain() {
                self.ai_config_draft.api_key_source = ApiKeySource::None;
            }
        }
        let next = self.ai_config_draft.clone();
        self.client.ai_config = next.clone();
        self.backend
            .save_ai_config_blocking(next, secret_update, Duration::from_millis(800));
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    fn schedule_ai_settings_save(&mut self, delay_ms: u64) {
        self.pending_ai_config_save_at = Some(Instant::now() + Duration::from_millis(delay_ms));
    }

    fn flush_pending_ai_settings_save(&mut self, cx: &mut Context<Self>) {
        if self.pending_ai_config_save_at.is_some()
            || !matches!(self.pending_secret_update, SecretUpdate::Unchanged)
            || self.ai_config_draft != self.client.ai_config
        {
            self.persist_ai_settings_now(cx);
        }
    }

    fn flush_pending_ai_settings_save_without_fetch(&mut self, cx: &mut Context<Self>) -> bool {
        if self.pending_ai_config_save_at.is_some()
            || !matches!(self.pending_secret_update, SecretUpdate::Unchanged)
            || self.ai_config_draft != self.client.ai_config
        {
            self.persist_ai_settings_internal(false, cx)
        } else {
            false
        }
    }

    fn clear_api_key_draft_input(&mut self, cx: &mut Context<Self>) {
        self.ai_api_key_draft.clear();
        self.ai_key_visible = false;
        self.ai_api_key_input
            .update(cx, |inp, cx| inp.set_text("", cx));
    }

    fn push_ai_draft_to_inputs(&mut self, cx: &mut Context<Self>) {
        let cli_cmd = self.ai_config_draft.cli_command.clone();
        let cli_resume = self.ai_config_draft.cli_resume_command.clone();
        let model = self.ai_config_draft.active_model().to_string();
        let api_key_draft = self.ai_api_key_draft.clone();
        let base_url = self.ai_config_draft.api_base_url.clone();

        self.ai_cli_cmd_input
            .update(cx, |inp, cx| inp.set_text(cli_cmd, cx));
        self.ai_cli_resume_input
            .update(cx, |inp, cx| inp.set_text(cli_resume, cx));
        self.ai_model_input
            .update(cx, |inp, cx| inp.set_text(model, cx));
        self.ai_api_key_input
            .update(cx, |inp, cx| inp.set_text(api_key_draft, cx));
        self.ai_base_url_input
            .update(cx, |inp, cx| inp.set_text(base_url, cx));
    }

    fn request_fetch_ai_models(&mut self, force: bool, cx: &mut Context<Self>) {
        if let Some(cache_key) = self.client.begin_models_fetch(&self.ai_config_draft, force) {
            self.backend
                .fetch_ai_models(cache_key, self.ai_config_draft.clone());
        } else {
            self.maybe_autoselect_fetched_model(cx);
        }
        cx.notify();
    }

    fn maybe_autoselect_fetched_model(&mut self, cx: &mut Context<Self>) {
        if self.client.models_error.is_none()
            && self.ai_config_draft.backend == AiBackendKind::OpenAiCompatibleApi
            && self.ai_config_draft.api_model.trim().is_empty()
            && let Some(first) = self.client.available_models.first()
        {
            let first_id = first.id.clone();
            self.ai_config_draft.api_model = first_id.clone();
            self.ai_model_input
                .update(cx, |inp, cx| inp.set_text(first_id, cx));
            self.persist_ai_settings_now(cx);
        }
    }
}

impl Drop for StudioView {
    fn drop(&mut self) {
        self.flush_all_pending_saves(None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::{StudioView, collect_animation_targets, inline_text_edit_target_is_valid};
    use crate::backend::StudioClientState;

    #[test]
    fn token_color_picker_keys_preserve_explicit_theme_mode() {
        assert_eq!(
            StudioView::parse_token_color_picker_key("tok_color:theme:light:primary"),
            Some(("primary".to_string(), Some(false)))
        );
        assert_eq!(
            StudioView::parse_token_color_picker_key("tok_color:theme:dark:primary"),
            Some(("primary".to_string(), Some(true)))
        );
        assert_eq!(
            StudioView::parse_token_color_picker_key("tok_color:title:color:primary"),
            Some(("primary".to_string(), None))
        );
        assert_eq!(
            StudioView::parse_token_color_picker_key("tok_color:invalid"),
            None
        );
    }

    #[test]
    fn inline_text_edit_stays_open_after_edit_mode_ends() {
        // Releasing the momentary Option key returns to Run Mode, but an active inline edit
        // must stay open as long as the target node remains selected and exists.
        assert!(inline_text_edit_target_is_valid(
            false,
            Some("title"),
            true,
            "title"
        ));
        assert!(!inline_text_edit_target_is_valid(
            false,
            Some("other"),
            true,
            "title"
        ));
        assert!(!inline_text_edit_target_is_valid(
            false,
            Some("title"),
            false,
            "title"
        ));
        assert!(!inline_text_edit_target_is_valid(
            true,
            Some("title"),
            true,
            "title"
        ));
    }

    #[test]
    fn animation_triggers_match_static_and_loop_source_nodes() {
        let source = r#"(app MotionTriggerTest
  (record Row (id :int))
  (screen Home
    (state rows (list Row) [(Row :id 1) (Row :id 2)])
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse)
        (for :id "list" [row rows] :key (. row id)
          (button :id "row_btn" :label "Row" :animate :fade-in))))))"#;
        let app = refinel_core::parse_app(source).expect("parse motion trigger app");
        let snapshot = refinel_core::Runtime::new(app)
            .expect("runtime init")
            .snapshot();
        let mut client = StudioClientState::new("ws://localhost:4190/ws".to_string(), true);
        client.snapshot = Some(snapshot);
        let tree = &client.snapshot.as_ref().unwrap().tree;

        let mut card_targets = Vec::new();
        collect_animation_targets(tree, "card", &client, &mut card_targets);
        assert_eq!(card_targets, vec!["card".to_string()]);

        let mut row_targets = Vec::new();
        collect_animation_targets(tree, "row_btn", &client, &mut row_targets);
        assert_eq!(row_targets.len(), 2);
        assert!(row_targets.iter().all(|id| id.starts_with("row_btn#")));

        let mut missing_targets = Vec::new();
        collect_animation_targets(tree, "missing", &client, &mut missing_targets);
        assert!(missing_targets.is_empty());
    }
}
