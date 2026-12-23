use crate::backend::{
    BackendEvent, InspectorPresentation, RightDockTab, StudioBackend, StudioClientState,
    StudioLaunchMode, editable_node_id,
};
use crate::canvas_view::{
    self, CanvasCallbacks, CanvasRenderOptions, DropTargetPreview, NodeBoundsRegistry,
    SpacingHandleKind,
};
use crate::chat_panel::{self, ChatPanelCallbacks, ChatPanelInputs};
use crate::comparison::{self, ComparisonCallbacks};
use crate::fonts::{FontCatalog, ui_font_family};
use crate::hud::{self, HudCallbacks};
use crate::icons::{Icon, lucide_icon};
use crate::inspector::{
    self, ColorTarget, EditPane, InspectorCallbacks, InspectorCategory, InspectorInputs,
    InspectorUiState, KeyframeChannel, SliderTarget, default_custom_keyframes,
    insert_keyframe_at_midpoint, parse_keyframe_input_key, remove_keyframe_at,
    update_keyframe_channel,
};
use crate::layout::{InsetWorkspaceLayout, LayoutRect, RefinelPopoverLayout};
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
use refinel_core::ast::LiteralValue;
use refinel_core::{
    AnimationEasing, AnimationKeyframe, AnimationSpec, CubicBezier, PropProvenance,
    ResolvedPropValue, RewriteOp, RuntimeValue, format_keyframes, parse_keyframes,
};
use refinel_server::{
    AiBackendKind, AiConfig, ApiKeySource, ChatMessage, ChatRole, CliPreset, ClientMessage,
    NodeAiSnapshot, SecretUpdate,
};
use gpui::{
    App, Application, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, KeyBinding,
    ModifiersChangedEvent, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle,
    SharedString, Subscription, TitlebarOptions, Window, WindowAppearance, WindowBounds,
    WindowOptions, actions, div, point, prelude::*, px, size,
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
            KeyBinding::new("escape", StudioEscape, None),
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
    variant_id: Option<String>,
}

struct InlineTextEditState {
    node_id: String,
    edit_node_id: String,
    prop: String,
    input: Entity<StudioTextInput>,
    _sub: Subscription,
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
    studio_state: StudioState,
    studio_state_dirty: bool,
    pending_studio_state_save_at: Option<Instant>,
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
    active_drag: Option<ActivePointerDrag>,
    context_menu: Option<ContextMenuState>,
    last_frame_instant: Instant,
    animation_clock_start: Instant,
    animation_now_ms: f64,
    animation_node_starts: HashMap<String, f64>,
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
        if client.mock_mode {
            backend.send(ClientMessage::SetMockMode { enabled: true });
        }
        let fonts = FontCatalog::from_names(cx.text_system().all_font_names());
        let focus_handle = cx.focus_handle();

        let ai_config_draft = client.ai_config.clone();

        let chat_input = cx.new(|cx| {
            StudioTextInput::new(cx, "", "画面全体のデザイン変更を依頼", TextInputStyle::default())
        });
        let chat_input_sub = cx.subscribe(&chat_input, |this, _entity, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Changed(val) => {
                    this.chat_draft = val.clone();
                    cx.notify();
                }
                TextInputEvent::Submitted(val) => {
                    let trimmed = val.trim().to_string();
                    if !trimmed.is_empty() && !this.client.chat_busy {
                        this.submit_chat_prompt(trimmed, cx);
                    }
                }
                TextInputEvent::Blurred(_) => {}
            }
        });

        let node_ai_input = cx.new(|cx| {
            StudioTextInput::new(cx, "", "この要素をAIで調整", TextInputStyle::default())
        });
        let node_ai_input_sub =
            cx.subscribe(&node_ai_input, |this, _entity, ev: &TextInputEvent, cx| {
                match ev {
                    TextInputEvent::Changed(val) => {
                        this.node_ai_draft = val.clone();
                        cx.notify();
                    }
                    TextInputEvent::Submitted(val) => {
                        let trimmed = val.trim().to_string();
                        if !trimmed.is_empty()
                            && !this.client.node_ai.busy
                            && let Some(node_id) = this.client.selected_node_id.clone()
                        {
                            this.submit_node_ai_prompt(node_id, trimmed, cx);
                        }
                    }
                    TextInputEvent::Blurred(_) => {}
                }
            });

        let icon_search_input = cx.new(|cx| {
            StudioTextInput::new(cx, "", "アイコンを検索", TextInputStyle::default())
        });
        let icon_search_sub = cx.subscribe(&icon_search_input, |this, _entity, ev: &TextInputEvent, cx| {
            match ev {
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
            }
        });

        let style_search_input = cx.new(|cx| {
            StudioTextInput::new(cx, "", "スタイルを検索", TextInputStyle::default())
        });
        let style_search_sub = cx.subscribe(&style_search_input, |this, _entity, ev: &TextInputEvent, cx| {
            match ev {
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
            }
        });

        let trigger_target_search_input = cx.new(|cx| {
            StudioTextInput::new(cx, "", "ターゲットを検索", TextInputStyle::default())
        });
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
        let ai_cli_cmd_sub = cx.subscribe(&ai_cli_cmd_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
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
            }
        });

        let init_cli_resume = ai_config_draft.cli_resume_command.clone();
        let ai_cli_resume_input = cx.new(|cx| {
            StudioTextInput::new(cx, init_cli_resume, "任意", TextInputStyle::default())
        });
        let ai_cli_resume_sub =
            cx.subscribe(&ai_cli_resume_input, |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.ai_config_draft.cli_resume_command = val.clone();
                    this.ai_config_draft.sync_active_profiles();
                    this.schedule_ai_settings_save(400);
                    cx.notify();
                }
                TextInputEvent::Submitted(_) | TextInputEvent::Blurred(_) => {
                    this.flush_pending_ai_settings_save(cx);
                }
            });

        let init_model = ai_config_draft.active_model().to_string();
        let ai_model_input = cx.new(|cx| {
            StudioTextInput::new(cx, init_model, "モデル名", TextInputStyle::default())
        });
        let ai_model_sub =
            cx.subscribe(&ai_model_input, |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.ai_config_draft.set_active_model(val.clone());
                    this.ai_config_draft.sync_active_profiles();
                    this.schedule_ai_settings_save(400);
                    cx.notify();
                }
                TextInputEvent::Submitted(_) | TextInputEvent::Blurred(_) => {
                    this.flush_pending_ai_settings_save(cx);
                }
            });

        let ai_api_key_input = cx.new(|cx| {
            StudioTextInput::new(
                cx,
                "",
                chat_panel::api_key_placeholder(&ai_config_draft),
                TextInputStyle::default(),
            )
        });
        let ai_api_key_sub =
            cx.subscribe(&ai_api_key_input, |this, _, ev: &TextInputEvent, cx| match ev {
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
            });

        let init_base_url = ai_config_draft.api_base_url.clone();
        let ai_base_url_input = cx.new(|cx| {
            StudioTextInput::new(
                cx,
                init_base_url,
                "https://.../v1",
                TextInputStyle::default(),
            )
        });
        let ai_base_url_sub =
            cx.subscribe(&ai_base_url_input, |this, _, ev: &TextInputEvent, cx| match ev {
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
            });

        let ui_test = UiTestDriver::from_env();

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
        // (e.g., live OS theme changes for Studio chrome or the preview's System mode).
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

        // Spawn a lightweight background ticker that wakes GPUI immediately when backend events
        // arrive, debounced commits become ready, toasts expire, Option modifier state changes, or
        // UI test steps advance.
        let weak_self = cx.weak_entity();
        window
            .spawn(cx, async move |cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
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
                            .pending_studio_state_save_at
                            .is_some_and(|deadline| now >= deadline)
                        {
                            view.persist_studio_state_now();
                        }
                        if view.ui_test.as_ref().is_some_and(UiTestDriver::is_active) {
                            dirty = true;
                        }
                        if dirty {
                            cx.notify();
                        }
                    })
                });
                if !matches!(keep_going, Ok(Ok(()))) {
                    break;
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
            studio_state,
            studio_state_dirty: false,
            pending_studio_state_save_at: None,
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
            active_drag: None,
            context_menu: None,
            last_frame_instant: Instant::now(),
            animation_clock_start: Instant::now(),
            animation_now_ms: 0.0,
            animation_node_starts: HashMap::new(),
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

    fn drain_backend_events(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        for ev in self.backend.drain_events() {
            changed = true;
            match ev {
                BackendEvent::ConnectionChanged(state) => {
                    self.client.connection_state = state;
                }
                BackendEvent::ServerMessage(msg) => {
                    let is_cfg_sync = matches!(&*msg, refinel_server::ServerMessage::AiConfigSync { .. });
                    let is_models_result =
                        matches!(&*msg, refinel_server::ServerMessage::AiModelsResult { .. });
                    let is_chat_sync = matches!(&*msg, refinel_server::ServerMessage::AiChatState { .. });
                    let is_error = matches!(&*msg, refinel_server::ServerMessage::Error { .. });
                    let stick_chat_bottom = is_chat_sync && self.is_chat_scrolled_near_bottom();
                    let animation_triggers: Vec<String> = match &*msg {
                        refinel_server::ServerMessage::Diff { diff, .. } => diff.animations.clone(),
                        _ => Vec::new(),
                    };

                    // Extract ordered per-message string state transitions before folding into
                    // `self.client.snapshot` so same-frame `SetState` -> `InvokeAction` resets
                    // (e.g. typing then pressing Enter to clear) always reconcile every echo step.
                    let main_str_updates: Vec<(String, String)> = match &*msg {
                        refinel_server::ServerMessage::Diff { diff, .. } => diff
                            .state_changes
                            .iter()
                            .filter_map(|(k, v)| {
                                v.as_str().map(|s| (k.clone(), s.to_string()))
                            })
                            .collect(),
                        refinel_server::ServerMessage::Snapshot { snapshot, .. } => snapshot
                            .state
                            .iter()
                            .filter_map(|(k, v)| {
                                v.as_str().map(|s| (k.clone(), s.to_string()))
                            })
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
                    let is_variants =
                        matches!(&*msg, refinel_server::ServerMessage::Variants { .. });

                    if let Some(reply) = self.client.apply_server_message(*msg) {
                        self.backend.send(reply);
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
                                        let changed = prev
                                            .and_then(|m| m.get(k))
                                            .is_none_or(|old| old != s);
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

    fn persist_studio_settings_now(&mut self) {
        if !self.studio_storage.is_enabled() || self.is_ui_test_active() {
            return;
        }
        let next = StudioSettings {
            schema_version: storage::STUDIO_SETTINGS_SCHEMA_VERSION,
            color_scheme_pref: self.client.color_scheme_pref,
            viewport: self.client.viewport.clone().sanitized(),
            inspector_presentation: self.client.presentation,
            chat_presentation: self.client.chat_presentation,
            mock_mode: self.client.mock_mode,
            ai_advanced_settings_open: self.ai_advanced_settings_open,
        };
        if next != self.studio_settings {
            self.studio_settings = next;
            if let Err(err) = self.studio_storage.save_settings(&self.studio_settings) {
                tracing::warn!("failed to save studio settings: {err}");
            }
        }
    }

    fn set_viewport_config(&mut self, next: ViewportConfig, cx: &mut Context<Self>) {
        let sanitized = next.sanitized();
        let size_changed = self.client.viewport.active_size() != sanitized.active_size();
        if let Some((w, h)) = sanitized.active_size() {
            self.viewport_last_responsive_size = (w, h);
            self.viewport_width_input
                .update(cx, |inp, cx| inp.set_text(w.to_string(), cx));
            self.viewport_height_input
                .update(cx, |inp, cx| inp.set_text(h.to_string(), cx));
        }
        self.client.viewport = sanitized;
        if size_changed {
            self.viewport_stage_scroll
                .set_offset(point(px(0.0), px(0.0)));
        }
        self.persist_studio_settings_now();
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
                self.persist_studio_settings_now();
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
                self.set_viewport_config(ViewportConfig::Responsive {
                    width: next_w,
                    height: next_h,
                }, cx);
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

    fn persist_studio_state_now(&mut self) {
        self.pending_studio_state_save_at = None;
        if !self.studio_storage.is_enabled() || self.is_ui_test_active() {
            self.studio_state_dirty = false;
            return;
        }
        self.studio_state_dirty = false;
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

    fn flush_all_pending_saves(
        &mut self,
        window: Option<&Window>,
        cx: Option<&mut Context<Self>>,
    ) {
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
                self.node_ai_input.update(cx, |inp, cx| inp.set_text("", cx));
            }
            let node = self.client.selected_node().cloned();
            self.inspector_ui.on_selection_changed(
                node.as_ref(),
                self.client.selected_property.as_deref(),
            );
            if self.client.selected_node_id.is_some()
                && !self.client.is_comparing_variants()
                && self.client.presentation == InspectorPresentation::SidePanel
            {
                self.client.right_dock_tab = RightDockTab::Edit;
                self.client.edit_panel_open = true;
            }
            self.icon_search_draft.clear();
            self.icon_search_query.clear();
            self.icon_search_input.update(cx, |inp, cx| inp.set_text("", cx));
            self.style_search_draft.clear();
            self.style_search_query.clear();
            self.style_search_input.update(cx, |inp, cx| inp.set_text("", cx));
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
        if node_id.is_some() && !self.client.is_comparing_variants() {
            if self.client.presentation == InspectorPresentation::SidePanel {
                self.client.right_dock_tab = RightDockTab::Edit;
                self.client.edit_panel_open = true;
            }
            self.inspector_ui.edit_pane = EditPane::Element;
        }
        let msg = self.client.select_node(node_id, prop, note);
        self.backend.send(msg);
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
        let Some(prop) = canvas_view::inline_editable_text_prop(&node).map(ToOwned::to_owned)
        else {
            return;
        };
        let Some(prop_resolved) = node.props.iter().find(|p| p.name == prop) else {
            return;
        };
        if !matches!(prop_resolved.provenance, PropProvenance::Literal { .. }) {
            return;
        }
        let (_, preview_theme) = self.resolve_themes(window);
        let Some(style) =
            canvas_view::inline_text_edit_style(&node, &self.client, &preview_theme, &self.fonts)
        else {
            return;
        };
        let current_value = self
            .client
            .effective_props(&node)
            .get(&prop)
            .and_then(|value| canvas_view::string_val(Some(value)))
            .unwrap_or_default();
        if self.client.selected_node_id.as_deref() != Some(node_id.as_str()) {
            self.select_node(Some(node_id.clone()), None, None);
        }
        let edit_node_id = editable_node_id(&node).to_string();
        let input = cx.new(|cx| {
            let mut input = StudioTextInput::new(cx, current_value, "", style);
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

    fn handle_inline_text_edit_event(
        &mut self,
        node_id: &str,
        ev: &TextInputEvent,
        cx: &mut Context<Self>,
    ) {
        let Some((current_node_id, edit_node_id, prop)) = self
            .inline_text_edit
            .as_ref()
            .map(|e| (e.node_id.clone(), e.edit_node_id.clone(), e.prop.clone()))
        else {
            return;
        };
        if current_node_id != node_id {
            return;
        }
        match ev {
            TextInputEvent::Changed(val) => {
                let key = format!("inline:{edit_node_id}:{prop}");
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
        if self.is_redundant_literal_string(&edit.edit_node_id, &edit.prop, &text) {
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
        self.persist_studio_settings_now();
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
                self.persist_studio_settings_now();
                self.schedule_studio_state_save(200);
            }
        }
    }

    fn send_commit_ops(&mut self, ops: Vec<RewriteOp>) {
        let normalized = self.client.prepare_rewrite_ops(ops);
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
        }
        for nid in motion_nodes {
            self.reset_node_animation(&nid);
        }
        for nid in trigger_nodes {
            self.animation_node_starts.remove(&nid);
        }
        if !normalized.is_empty() {
            self.backend
                .send(ClientMessage::CommitEdit { ops: normalized });
        }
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
        self.node_ai_input.update(cx, |inp, cx| inp.set_text("", cx));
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

    fn persist_ai_settings_internal(
        &mut self,
        fetch_models: bool,
        cx: &mut Context<Self>,
    ) -> bool {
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
        if let Some(cache_key) = self
            .client
            .begin_models_fetch(&self.ai_config_draft, force)
        {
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

    fn sync_text_inputs(
        &mut self,
        theme: &ResolvedTheme,
        preview_theme: &ResolvedTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // 1) Sync chat input styling
        let chat_style = TextInputStyle {
            font_family: ui_font_family(),
            font_weight: FontWeight::NORMAL,
            font_size: 12.0,
            text_color: theme.text_primary,
            placeholder_color: theme.text_tertiary,
            selection_bg: theme.accent.opacity(0.28),
            caret_color: theme.accent,
            bg_color: None,
            radius: 8.0,
            pad_x: 9.0,
            pad_y: 5.5,
            align: TextHorizontalAlign::Leading,
            masked: false,
            multiline: true,
            max_lines: 5,
            line_height: None,
            intrinsic_content_width: None,
        };
        self.chat_input.update(cx, |inp, _| {
            inp.update_style_and_placeholder("画面全体のデザイン変更を依頼", chat_style.clone());
        });

        let mut node_ai_style = chat_style.clone();
        node_ai_style.max_lines = 3;
        self.node_ai_input.update(cx, |inp, _| {
            inp.update_style_and_placeholder("この要素をAIで調整", node_ai_style);
        });
        let mut search_style = chat_style;
        search_style.font_size = 12.0;
        search_style.pad_x = 2.0;
        search_style.pad_y = 3.5;
        search_style.radius = 7.0;
        search_style.multiline = false;
        search_style.max_lines = 1;
        self.icon_search_input.update(cx, |inp, _| {
            inp.update_style_and_placeholder("アイコンを検索", search_style.clone());
        });
        self.style_search_input.update(cx, |inp, _| {
            inp.update_style_and_placeholder("スタイルを検索", search_style.clone());
        });
        self.trigger_target_search_input.update(cx, |inp, _| {
            inp.update_style_and_placeholder("ターゲットを検索", search_style);
        });

        let ai_mono_style = TextInputStyle {
            font_family: self.fonts.mono(),
            font_weight: FontWeight::NORMAL,
            font_size: 11.5,
            text_color: theme.text_primary,
            placeholder_color: theme.text_tertiary,
            selection_bg: theme.accent.opacity(0.28),
            caret_color: theme.accent,
            bg_color: None,
            radius: 8.0,
            pad_x: 9.0,
            pad_y: 5.0,
            align: TextHorizontalAlign::Leading,
            masked: false,
            multiline: false,
            max_lines: 1,
            line_height: None,
            intrinsic_content_width: None,
        };
        let mut ai_key_style = ai_mono_style.clone();
        ai_key_style.masked = !self.ai_key_visible;

        let cmd_focused = self.ai_cli_cmd_input.read(cx).focus_handle(cx).is_focused(window);
        let cmd_val = self.ai_config_draft.cli_command.clone();
        self.ai_cli_cmd_input.update(cx, |inp, _| {
            inp.sync_external(&cmd_val, "claude -p ...", ai_mono_style.clone(), cmd_focused);
        });

        let res_focused = self.ai_cli_resume_input.read(cx).focus_handle(cx).is_focused(window);
        let res_val = self.ai_config_draft.cli_resume_command.clone();
        self.ai_cli_resume_input.update(cx, |inp, _| {
            inp.sync_external(&res_val, "任意", ai_mono_style.clone(), res_focused);
        });

        let model_focused = self.ai_model_input.read(cx).focus_handle(cx).is_focused(window);
        let model_val = self.ai_config_draft.active_model().to_string();
        let model_ph = if self.ai_config_draft.backend == AiBackendKind::CustomCli {
            "既定"
        } else {
            "モデル名を入力または検索"
        };
        self.ai_model_input.update(cx, |inp, _| {
            inp.sync_external(&model_val, model_ph, ai_mono_style.clone(), model_focused);
        });

        let key_focused = self.ai_api_key_input.read(cx).focus_handle(cx).is_focused(window);
        let key_val = self.ai_api_key_draft.clone();
        let key_ph = chat_panel::api_key_placeholder(&self.ai_config_draft);
        self.ai_api_key_input.update(cx, |inp, _| {
            inp.sync_external(&key_val, key_ph, ai_key_style, key_focused);
        });

        let url_focused = self.ai_base_url_input.read(cx).focus_handle(cx).is_focused(window);
        let url_val = self.ai_config_draft.api_base_url.clone();
        self.ai_base_url_input.update(cx, |inp, _| {
            inp.sync_external(
                &url_val,
                "https://.../v1",
                ai_mono_style,
                url_focused,
            );
        });

        // 1b) Sync responsive viewport dimension inputs
        let vp_dim_style = TextInputStyle {
            font_family: self.fonts.mono(),
            font_weight: FontWeight::MEDIUM,
            font_size: 11.5,
            text_color: theme.text_primary,
            placeholder_color: theme.text_tertiary,
            selection_bg: theme.accent.opacity(0.28),
            caret_color: theme.accent,
            bg_color: None,
            radius: 7.0,
            pad_x: 4.0,
            pad_y: 3.5,
            align: TextHorizontalAlign::Center,
            masked: false,
            multiline: false,
            max_lines: 1,
            line_height: None,
            intrinsic_content_width: None,
        };
        let (vp_w, vp_h) = self
            .client
            .viewport
            .active_size()
            .unwrap_or(self.viewport_last_responsive_size);
        let vp_w_focused = self
            .viewport_width_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let vp_w_str = vp_w.to_string();
        self.viewport_width_input.update(cx, |inp, _| {
            inp.sync_external(&vp_w_str, "幅", vp_dim_style.clone(), vp_w_focused);
        });
        let vp_h_focused = self
            .viewport_height_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let vp_h_str = vp_h.to_string();
        self.viewport_height_input.update(cx, |inp, _| {
            inp.sync_external(&vp_h_str, "高さ", vp_dim_style, vp_h_focused);
        });

        // 2) Sync canvas `text-field` inputs (main screen + active comparison variants)
        let mut specs = Vec::new();
        if let Some(ref snap) = self.client.snapshot {
            canvas_view::collect_text_field_specs(
                &snap.tree,
                "main",
                &self.client,
                preview_theme,
                &self.fonts,
                true,
                &mut specs,
            );
        }
        if self.client.is_comparing_variants() {
            for variant in &self.client.variants {
                let scope = format!("variant:{}", variant.id);
                canvas_view::collect_text_field_specs(
                    &variant.snapshot.tree,
                    &scope,
                    &self.client,
                    preview_theme,
                    &self.fonts,
                    false,
                    &mut specs,
                );
            }
        }

        for spec in specs {
            let key = spec.key;
            let variant_id = key
                .strip_prefix("tf:variant:")
                .and_then(|rest| rest.split(':').next())
                .map(ToOwned::to_owned);
            self.canvas_input_meta.insert(
                key.clone(),
                CanvasTextInputMeta {
                    state_name: spec.state_name,
                    source_id: spec.source_id,
                    on_submit: spec.on_submit,
                    variant_id,
                },
            );

            if let Some(entity) = self.canvas_text_inputs.get(&key) {
                let is_focused = entity.read(cx).focus_handle(cx).is_focused(window);
                entity.update(cx, |inp, _| {
                    inp.sync_external(&spec.external_value, &spec.placeholder, spec.style, is_focused);
                });
            } else {
                let init_val = spec.external_value.clone();
                let placeholder = spec.placeholder.clone();
                let style = spec.style;
                let entity = cx.new(|cx| StudioTextInput::new(cx, init_val, placeholder, style));
                let key_for_sub = key.clone();
                let sub = cx.subscribe(&entity, move |this, _e, ev: &TextInputEvent, _cx| {
                    let Some(meta) = this.canvas_input_meta.get(&key_for_sub).cloned() else {
                        return;
                    };
                    match ev {
                        TextInputEvent::Changed(next_text) => {
                            if let Some(name) = meta.state_name {
                                if let Some(vid) = meta.variant_id {
                                    this.backend.send(ClientMessage::SetVariantState {
                                        variant_id: vid,
                                        name,
                                        value: RuntimeValue::Str(next_text.clone()),
                                    });
                                } else {
                                    this.backend.send(ClientMessage::SetState {
                                        name,
                                        value: RuntimeValue::Str(next_text.clone()),
                                    });
                                }
                            }
                        }
                        TextInputEvent::Submitted(_) => {
                            let allow_submit =
                                meta.variant_id.is_some() || !this.client.is_edit_mode();
                            if allow_submit {
                                let has_submit_trigger = meta.variant_id.is_none()
                                    && this.client.has_animation_trigger("submit", &meta.source_id);
                                if let Some((action, args)) = meta.on_submit.clone() {
                                    if let Some(vid) = meta.variant_id.clone() {
                                        this.backend.send(ClientMessage::InvokeVariantAction {
                                            variant_id: vid,
                                            action,
                                            args,
                                        });
                                    } else {
                                        this.backend.send(ClientMessage::InvokeAction { action, args });
                                    }
                                }
                                if has_submit_trigger {
                                    this.backend.send(ClientMessage::InvokeEvent {
                                        event: "submit".to_string(),
                                        source_id: meta.source_id.clone(),
                                    });
                                }
                            }
                        }
                        TextInputEvent::Blurred(_) => {}
                    }
                });
                self.canvas_text_inputs.insert(key.clone(), entity);
                self.canvas_input_subs.insert(key, sub);
            }
        }

        // Keep the active on-canvas text editor's appearance aligned with theme/prop updates.
        if let Some((node_id, input)) = self
            .inline_text_edit
            .as_ref()
            .map(|edit| (edit.node_id.clone(), edit.input.clone()))
            && let Some(node) = self
                .client
                .snapshot
                .as_ref()
                .and_then(|snap| snap.tree.find_by_id(&node_id))
                .cloned()
            && let Some(style) =
                canvas_view::inline_text_edit_style(
                    &node,
                    &self.client,
                    preview_theme,
                    &self.fonts,
                )
        {
            input.update(cx, |inp, _| {
                inp.update_style_and_placeholder("", style);
            });
        }

        // 3) Sync Inspector inputs for the currently selected node
        let insp_specs = inspector::collect_inspector_input_specs(
            &self.client,
            &self.inspector_ui,
            preview_theme.is_dark,
        );
        for spec in insp_specs {
            let style = TextInputStyle {
                font_family: if spec.monospace {
                    self.fonts.mono()
                } else {
                    ui_font_family()
                },
                font_weight: FontWeight::NORMAL,
                font_size: if spec.monospace { 11.5 } else { 12.0 },
                text_color: theme.text_primary,
                placeholder_color: theme.text_tertiary,
                selection_bg: theme.accent.opacity(0.28),
                caret_color: theme.accent,
                bg_color: None,
                radius: 7.0,
                pad_x: if spec.align_right {
                    2.0
                } else if spec.key.starts_with("font_custom:") {
                    6.0
                } else if spec.key.starts_with("icon_search:") {
                    0.0
                } else {
                    9.0
                },
                pad_y: if spec.multiline { 5.5 } else { 4.0 },
                align: if spec.align_right {
                    TextHorizontalAlign::Trailing
                } else {
                    TextHorizontalAlign::Leading
                },
                masked: false,
                multiline: spec.multiline,
                max_lines: spec.max_lines,
                line_height: None,
                intrinsic_content_width: None,
            };

            let key = spec.key;
            if let Some(entity) = self.inspector_inputs.get(&key) {
                let is_focused = entity.read(cx).focus_handle(cx).is_focused(window);
                if spec.sync_from_external {
                    entity.update(cx, |inp, _| {
                        inp.sync_external(&spec.initial_value, &spec.placeholder, style, is_focused);
                    });
                    if !is_focused {
                        self.inspector_drafts
                            .insert(key.clone(), spec.initial_value);
                    }
                } else {
                    entity.update(cx, |inp, _| {
                        inp.update_style_and_placeholder(&spec.placeholder, style);
                    });
                }
            } else {
                self.inspector_drafts
                    .insert(key.clone(), spec.initial_value.clone());
                let entity = cx.new(|cx| {
                    StudioTextInput::new(cx, spec.initial_value, spec.placeholder, style)
                });
                let key_for_sub = key.clone();
                let sub = cx.subscribe(&entity, move |this, _e, ev: &TextInputEvent, cx| {
                    this.handle_inspector_input_event(&key_for_sub, ev, cx);
                });
                self.inspector_inputs.insert(key.clone(), entity);
                self.inspector_input_subs.insert(key, sub);
            }
        }
    }

    fn is_redundant_literal_string(&self, node_id: &str, prop: &str, val: &str) -> bool {
        match self.client.committed_node_prop(node_id, prop) {
            Some(existing) => {
                matches!(existing.provenance, PropProvenance::Literal { .. })
                    && matches!(&existing.value, ResolvedPropValue::String { value } if value == val)
            }
            None => val.is_empty(),
        }
    }

    fn is_redundant_literal_number(&self, node_id: &str, prop: &str, clamped: f64) -> bool {
        match self.client.committed_node_prop(node_id, prop) {
            Some(existing) => {
                matches!(existing.provenance, PropProvenance::Literal { .. })
                    && matches!(existing.value, ResolvedPropValue::Number { value } if (value - clamped).abs() < 1e-6)
            }
            None => false,
        }
    }

    fn is_redundant_keyframes(&self, edit_id: &str, encoded: &str) -> bool {
        self.client
            .committed_node_prop(edit_id, "keyframes")
            .is_some_and(|existing| {
                matches!(&existing.value, ResolvedPropValue::String { value } if value == encoded)
            })
    }

    /// Applies a keyframe text field edit to the node's current timeline and returns
    /// `(editable_node_id, encoded_keyframes)` when the input is a valid number.
    fn edited_keyframes_for_input(
        &self,
        nid: &str,
        index: usize,
        channel: KeyframeChannel,
        raw: &str,
    ) -> Option<(String, String)> {
        let value = raw.trim().parse::<f64>().ok()?;
        if !value.is_finite() {
            return None;
        }
        let edit_id = self.client.resolve_editable_node_id(nid);
        let mut keyframes = self
            .current_motion_keyframes_for_node(&edit_id)
            .unwrap_or_else(default_custom_keyframes);
        if index >= keyframes.len() {
            return None;
        }
        update_keyframe_channel(&mut keyframes, index, channel, value);
        Some((edit_id, format_keyframes(&keyframes)))
    }

    fn parse_clamped_inspector_number(prop: &str, raw: &str) -> Option<(f64, LiteralValue)> {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed == "-"
            || trimmed == "."
            || trimmed == "-."
            || trimmed.ends_with('.')
        {
            return None;
        }
        let parsed = trimmed.parse::<f64>().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        let (lo, hi) = match prop {
            "size" => (1.0, 240.0),
            "duration" => (50.0, 5000.0),
            "delay" => (0.0, 3000.0),
            "shadow" => (0.0, 100.0),
            _ => (0.0, 1200.0),
        };
        let clamped = parsed.clamp(lo, hi);
        let lit = if (clamped - clamped.round()).abs() < 1e-6 {
            LiteralValue::Int(clamped.round() as i64)
        } else {
            LiteralValue::Float(clamped)
        };
        Some((clamped, lit))
    }

    fn apply_live_hex_for_picker_key(&mut self, picker_key: &str, hex: &str) {
        if let Some(rest) = picker_key
            .strip_prefix("lit_color:")
            .or_else(|| picker_key.strip_prefix("detach_color:"))
            && let Some((nid, prop)) = rest.rsplit_once(':')
        {
            self.client.set_live_node_override(
                nid,
                prop,
                ResolvedPropValue::Color {
                    light: hex.to_string(),
                    dark: hex.to_string(),
                },
            );
            self.inspector_ui.sync_color_picker_external(picker_key, hex);
            if let Some(patch) = self.client.take_throttled_preview_patch() {
                self.backend.send(patch);
            }
        } else if let Some((token_name, mode_is_dark)) =
            Self::parse_token_color_picker_key(picker_key)
        {
            let is_dark = mode_is_dark.unwrap_or(self.last_resolved_is_dark);
            let existing = self.client.effective_color_token(&token_name);
            let (light, dark) = if is_dark {
                (
                    existing
                        .as_ref()
                        .map(|p| p.light.clone())
                        .unwrap_or_else(|| hex.to_string()),
                    hex.to_string(),
                )
            } else {
                (
                    hex.to_string(),
                    existing
                        .as_ref()
                        .map(|p| p.dark.clone())
                        .unwrap_or_else(|| hex.to_string()),
                )
            };
            self.client
                .set_live_color_token_override(&token_name, light, dark);
            self.inspector_ui.sync_color_picker_external(picker_key, hex);
            if let Some(patch) = self.client.take_throttled_preview_patch() {
                self.backend.send(patch);
            }
        }
    }

    fn hex_commit_ops_for_picker_key(
        &self,
        picker_key: &str,
        hex: &str,
    ) -> Option<(Vec<RewriteOp>, bool)> {
        if let Some(rest) = picker_key
            .strip_prefix("lit_color:")
            .or_else(|| picker_key.strip_prefix("detach_color:"))
            && let Some((nid, prop)) = rest.rsplit_once(':')
        {
            let redundant = self
                .client
                .committed_node_prop(nid, prop)
                .is_some_and(|existing| {
                    matches!(existing.provenance, PropProvenance::Literal { .. })
                        && match &existing.value {
                            ResolvedPropValue::Color { light, dark } => {
                                light.eq_ignore_ascii_case(hex) && dark.eq_ignore_ascii_case(hex)
                            }
                            ResolvedPropValue::String { value } => value.eq_ignore_ascii_case(hex),
                            _ => false,
                        }
                });
            return Some((
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: self.client.resolve_editable_node_id(nid),
                    prop: prop.to_string(),
                    value: LiteralValue::Str(hex.to_string()),
                }],
                redundant,
            ));
        }
        if let Some((token_name, mode_is_dark)) =
            Self::parse_token_color_picker_key(picker_key)
        {
            let is_dark = mode_is_dark.unwrap_or(self.last_resolved_is_dark);
            let redundant = self
                .client
                .committed_color_token(&token_name)
                .is_some_and(|pair| {
                    let current = if is_dark { &pair.dark } else { &pair.light };
                    current.eq_ignore_ascii_case(hex)
                });
            return Some((
                vec![RewriteOp::UpdateColorToken {
                    name: token_name,
                    light: (!is_dark).then(|| hex.to_string()),
                    dark: is_dark.then(|| hex.to_string()),
                }],
                redundant,
            ));
        }
        None
    }

    fn parse_token_color_picker_key(picker_key: &str) -> Option<(String, Option<bool>)> {
        let rest = picker_key.strip_prefix("tok_color:")?;
        if let Some(themed) = rest.strip_prefix("theme:") {
            let (mode, token_name) = themed.split_once(':')?;
            if token_name.is_empty() {
                return None;
            }
            return Some((token_name.to_string(), Some(mode == "dark")));
        }
        let parts: Vec<&str> = rest.rsplitn(3, ':').collect();
        if parts.len() == 3 {
            Some((parts[0].to_string(), None))
        } else {
            None
        }
    }

    fn handle_inspector_input_event(
        &mut self,
        key: &str,
        ev: &TextInputEvent,
        cx: &mut Context<Self>,
    ) {
        match ev {
            TextInputEvent::Changed(val) => {
                self.inspector_drafts.insert(key.to_string(), val.clone());
                if let Some(rest) = key.strip_prefix("str:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                {
                    self.client.set_live_node_override(
                        nid,
                        prop,
                        ResolvedPropValue::String { value: val.clone() },
                    );
                    if let Some(patch) = self.client.take_throttled_preview_patch() {
                        self.backend.send(patch);
                    }
                    if self.is_redundant_literal_string(nid, prop, val) {
                        self.client.cancel_debounced_commit(key);
                    } else {
                        self.client.schedule_debounced_commit(
                            key,
                            350,
                            vec![RewriteOp::SetNodePropLiteral {
                                node_id: nid.to_string(),
                                prop: prop.to_string(),
                                value: LiteralValue::Str(val.clone()),
                            }],
                        );
                    }
                } else if let Some(rest) = key.strip_prefix("num:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                {
                    if let Some((clamped, lit)) = Self::parse_clamped_inspector_number(prop, val) {
                        self.client.set_live_node_override(
                            nid,
                            prop,
                            ResolvedPropValue::Number { value: clamped },
                        );
                        if let Some(patch) = self.client.take_throttled_preview_patch() {
                            self.backend.send(patch);
                        }
                        if self.is_redundant_literal_number(nid, prop, clamped) {
                            self.client.cancel_debounced_commit(key);
                        } else {
                            self.client.schedule_debounced_commit(
                                key,
                                350,
                                vec![RewriteOp::SetNodePropLiteral {
                                    node_id: nid.to_string(),
                                    prop: prop.to_string(),
                                    value: lit,
                                }],
                            );
                        }
                    } else {
                        self.client.cancel_debounced_commit(key);
                    }
                } else if let Some((nid, kf_index, channel)) = parse_keyframe_input_key(key) {
                    let edit_id = self.client.resolve_editable_node_id(&nid);
                    let draft_key = format!("motion_kf:{edit_id}");
                    if let Some((edit_id, encoded)) =
                        self.edited_keyframes_for_input(&nid, kf_index, channel, val)
                    {
                        self.client.set_live_node_override(
                            &edit_id,
                            "keyframes",
                            ResolvedPropValue::String {
                                value: encoded.clone(),
                            },
                        );
                        if let Some(patch) = self.client.take_throttled_preview_patch() {
                            self.backend.send(patch);
                        }
                        if self.is_redundant_keyframes(&edit_id, &encoded) {
                            self.client.cancel_debounced_commit(&draft_key);
                        } else {
                            self.client.schedule_debounced_commit(
                                draft_key,
                                350,
                                vec![RewriteOp::SetNodePropLiteral {
                                    node_id: edit_id,
                                    prop: "keyframes".to_string(),
                                    value: LiteralValue::Str(encoded),
                                }],
                            );
                        }
                    } else {
                        self.client.cancel_debounced_commit(&draft_key);
                    }
                } else if let Some(rest) = key.strip_prefix("font_custom:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                {
                    let menu_key = format!("{nid}:{prop}");
                    self.inspector_ui.font_menu_open_key = Some(menu_key);
                    self.inspector_ui
                        .font_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    let trimmed = val.trim();
                    if let Some(exact) = self.fonts.find_exact(trimmed).map(str::to_string) {
                        self.client.set_live_node_override(
                            nid,
                            prop,
                            ResolvedPropValue::String {
                                value: exact.clone(),
                            },
                        );
                        if let Some(patch) = self.client.take_throttled_preview_patch() {
                            self.backend.send(patch);
                        }
                        if self.is_redundant_literal_string(nid, prop, &exact) {
                            self.client.cancel_debounced_commit(key);
                        } else {
                            self.client.schedule_debounced_commit(
                                key,
                                450,
                                vec![RewriteOp::SetNodePropLiteral {
                                    node_id: nid.to_string(),
                                    prop: prop.to_string(),
                                    value: LiteralValue::Str(exact),
                                }],
                            );
                        }
                    } else {
                        self.client.cancel_debounced_commit(key);
                    }
                } else if let Some(pk) = key.strip_prefix("hex:") {
                    let trimmed = val.trim();
                    if let Some(parsed) = theme::parse_hex_rgba(trimmed) {
                        let norm = theme::rgba_to_hex(parsed);
                        self.apply_live_hex_for_picker_key(pk, &norm);
                        if let Some((ops, redundant)) = self.hex_commit_ops_for_picker_key(pk, &norm)
                        {
                            if redundant {
                                self.client.cancel_debounced_commit(key);
                            } else {
                                self.client.schedule_debounced_commit(key, 350, ops);
                            }
                        }
                    } else {
                        self.client.cancel_debounced_commit(key);
                    }
                }
                cx.notify();
            }
            TextInputEvent::Submitted(val) | TextInputEvent::Blurred(val) => {
                let is_submit = matches!(ev, TextInputEvent::Submitted(_));
                self.client.cancel_debounced_commit(key);
                let trimmed = val.trim().to_string();
                if let Some(rest) = key.strip_prefix("font_custom:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                {
                    if is_submit {
                        if !trimmed.is_empty() {
                            let resolved = self
                                .fonts
                                .find_exact(&trimmed)
                                .map(str::to_string)
                                .or_else(|| {
                                    self.fonts
                                        .filter_choices(&trimmed, None)
                                        .into_iter()
                                        .next()
                                })
                                .unwrap_or(trimmed);
                            self.inspector_drafts
                                .insert(key.to_string(), resolved.clone());
                            if let Some(entity) = self.inspector_inputs.get(key).cloned() {
                                entity.update(cx, |inp, cx| inp.set_text(resolved.clone(), cx));
                            }
                            if !self.is_redundant_literal_string(nid, prop, &resolved) {
                                self.client.set_live_node_override(
                                    nid,
                                    prop,
                                    ResolvedPropValue::String {
                                        value: resolved.clone(),
                                    },
                                );
                                self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                                    node_id: nid.to_string(),
                                    prop: prop.to_string(),
                                    value: LiteralValue::Str(resolved),
                                }]);
                            }
                        }
                        self.inspector_ui.font_menu_open_key = None;
                        self.inspector_ui
                            .font_drawer_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                    } else if let Some(exact) = self.fonts.find_exact(&trimmed).map(str::to_string)
                        && !self.is_redundant_literal_string(nid, prop, &exact)
                    {
                        self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.to_string(),
                            prop: prop.to_string(),
                            value: LiteralValue::Str(exact),
                        }]);
                    }
                } else if let Some(rest) = key.strip_prefix("num:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                    && let Some((clamped, lit)) = Self::parse_clamped_inspector_number(prop, val)
                    && !self.is_redundant_literal_number(nid, prop, clamped)
                {
                    self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.to_string(),
                        prop: prop.to_string(),
                        value: lit,
                    }]);
                } else if let Some((nid, kf_index, channel)) = parse_keyframe_input_key(key) {
                    let edit_id = self.client.resolve_editable_node_id(&nid);
                    let draft_key = format!("motion_kf:{edit_id}");
                    self.client.cancel_debounced_commit(&draft_key);
                    if let Some((edit_id, encoded)) =
                        self.edited_keyframes_for_input(&nid, kf_index, channel, val)
                        && !self.is_redundant_keyframes(&edit_id, &encoded)
                    {
                        self.client.set_live_node_override(
                            &edit_id,
                            "keyframes",
                            ResolvedPropValue::String {
                                value: encoded.clone(),
                            },
                        );
                        if let Some(patch) = self.client.take_throttled_preview_patch() {
                            self.backend.send(patch);
                        }
                        self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                            node_id: edit_id,
                            prop: "keyframes".to_string(),
                            value: LiteralValue::Str(encoded),
                        }]);
                    }
                } else if let Some(rest) = key.strip_prefix("str:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                    && !self.is_redundant_literal_string(nid, prop, val)
                {
                    self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.to_string(),
                        prop: prop.to_string(),
                        value: LiteralValue::Str(val.clone()),
                    }]);
                } else if let Some(pk) = key.strip_prefix("hex:")
                    && let Some(parsed) = theme::parse_hex_rgba(&trimmed)
                {
                    let norm = theme::rgba_to_hex(parsed);
                    if let Some((ops, redundant)) = self.hex_commit_ops_for_picker_key(pk, &norm)
                        && !redundant
                    {
                        self.send_commit_ops(ops);
                    }
                }
                cx.notify();
            }
        }
    }

    fn apply_slider_drag(&mut self, target: &SliderTarget, bounds: Bounds<Pixels>, pointer_x: Pixels) -> f64 {
        let frac = widgets::slider_fraction_from_x(bounds, pointer_x);
        match target {
            SliderTarget::Weight {
                node_id,
                prop,
                steps,
            } => {
                let max_idx = steps.len().saturating_sub(1) as f64;
                let idx = ((frac * max_idx).round() as usize).min(steps.len().saturating_sub(1));
                let chosen = steps[idx];
                self.client.set_live_node_override(
                    node_id,
                    prop,
                    ResolvedPropValue::Keyword {
                        value: chosen.keyword().to_string(),
                    },
                );
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
                idx as f64
            }
            SliderTarget::NodeNumber {
                node_id,
                prop,
                min,
                max,
            } => {
                let val = (min + frac * (max - min)).round().clamp(*min, *max);
                self.client.set_live_node_override(
                    node_id,
                    prop,
                    ResolvedPropValue::Number { value: val },
                );
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
                val
            }
            SliderTarget::TokenNumber {
                category,
                token_name,
                min,
                max,
            } => {
                let val = (min + frac * (max - min)).round().clamp(*min, *max);
                self.client
                    .set_live_number_token_override(*category, token_name, val);
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
                val
            }
            SliderTarget::MotionKeyframe {
                node_id,
                keyframe_index,
                channel,
                min,
                max,
            } => {
                let val = (min + frac * (max - min)).round().clamp(*min, *max);
                let mut keyframes = self
                    .current_motion_keyframes_for_node(node_id)
                    .unwrap_or_else(default_custom_keyframes);
                let applied = if *keyframe_index < keyframes.len() {
                    update_keyframe_channel(&mut keyframes, *keyframe_index, *channel, val)
                } else {
                    val
                };
                let encoded = format_keyframes(&keyframes);
                self.client.set_live_node_override(
                    node_id,
                    "keyframes",
                    ResolvedPropValue::String { value: encoded },
                );
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
                applied
            }
        }
    }

    fn commit_slider_target(&mut self, target: SliderTarget, final_value: f64) {
        let ops = match target {
            SliderTarget::Weight {
                node_id,
                prop,
                steps,
            } => {
                let idx = (final_value.round() as usize).min(steps.len().saturating_sub(1));
                vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Keyword(steps[idx].keyword().to_string()),
                }]
            }
            SliderTarget::NodeNumber { node_id, prop, .. } => {
                vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Int(final_value.round() as i64),
                }]
            }
            SliderTarget::TokenNumber {
                category,
                token_name,
                ..
            } => vec![RewriteOp::UpdateNumberToken {
                category,
                name: token_name,
                value: final_value.round(),
            }],
            SliderTarget::MotionKeyframe { node_id, .. } => {
                let keyframes = self
                    .current_motion_keyframes_for_node(&node_id)
                    .unwrap_or_else(default_custom_keyframes);
                vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop: "keyframes".to_string(),
                    value: LiteralValue::Str(format_keyframes(&keyframes)),
                }]
            }
        };
        self.send_commit_ops(ops);
    }

    fn apply_hsv_update(
        &mut self,
        target: &ColorTarget,
        next_hsv: (f32, f32, f32),
    ) -> String {
        let (h, s, v) = next_hsv;
        let rgba = theme::hsv_to_rgba(h, s, v, 1.0);
        let hex = theme::rgba_to_hex(rgba);
        match target {
            ColorTarget::LiteralNodeProp {
                picker_key,
                node_id,
                prop,
            } => {
                self.inspector_ui
                    .hsv_cache
                    .insert(picker_key.clone(), (h, s, v));
                self.inspector_ui
                    .color_last_synced_hex
                    .insert(picker_key.clone(), hex.clone());
                self.client.set_live_node_override(
                    node_id,
                    prop,
                    ResolvedPropValue::Color {
                        light: hex.clone(),
                        dark: hex.clone(),
                    },
                );
            }
            ColorTarget::TokenColor {
                picker_key,
                token_name,
                is_dark,
                other_hex,
            } => {
                self.inspector_ui
                    .hsv_cache
                    .insert(picker_key.clone(), (h, s, v));
                self.inspector_ui
                    .color_last_synced_hex
                    .insert(picker_key.clone(), hex.clone());
                let (light, dark) = if *is_dark {
                    (other_hex.clone(), hex.clone())
                } else {
                    (hex.clone(), other_hex.clone())
                };
                self.client
                    .set_live_color_token_override(token_name, light, dark);
            }
        }
        if let Some(patch) = self.client.take_throttled_preview_patch() {
            self.backend.send(patch);
        }
        hex
    }

    fn commit_color_target(&mut self, target: ColorTarget, final_hex: String) {
        let ops = match target {
            ColorTarget::LiteralNodeProp { node_id, prop, .. } => {
                vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Str(final_hex),
                }]
            }
            ColorTarget::TokenColor {
                token_name,
                is_dark,
                ..
            } => vec![RewriteOp::UpdateColorToken {
                name: token_name,
                light: (!is_dark).then(|| final_hex.clone()),
                dark: is_dark.then_some(final_hex),
            }],
        };
        self.send_commit_ops(ops);
    }

    fn on_root_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_option_modifier(window, cx);

        if let Some(drag) = self.active_drag.clone() {
            match drag {
                ActivePointerDrag::Popover {
                    start_pos,
                    start_offset,
                } => {
                    let dx = f32::from(event.position.x) - f32::from(start_pos.x);
                    let dy = f32::from(event.position.y) - f32::from(start_pos.y);
                    self.popover_offset = (start_offset.0 + dx, start_offset.1 + dy);
                    cx.notify();
                    return;
                }
                ActivePointerDrag::ChatPopover {
                    start_pos,
                    start_offset,
                } => {
                    let dx = f32::from(event.position.x) - f32::from(start_pos.x);
                    let dy = f32::from(event.position.y) - f32::from(start_pos.y);
                    self.chat_popover_offset = (start_offset.0 + dx, start_offset.1 + dy);
                    cx.notify();
                    return;
                }
                ActivePointerDrag::Slider { target, bounds, .. } => {
                    let next_val = self.apply_slider_drag(&target, bounds, event.position.x);
                    self.active_drag = Some(ActivePointerDrag::Slider {
                        target,
                        bounds,
                        last_value: next_val,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::HsvSv { target, bounds, .. } => {
                    let pk = match &target {
                        ColorTarget::LiteralNodeProp { picker_key, .. }
                        | ColorTarget::TokenColor { picker_key, .. } => picker_key.as_str(),
                    };
                    let (h, _, _) = *self.inspector_ui.hsv_cache.get(pk).unwrap_or(&(0.6, 0.7, 0.9));
                    let s = ((f32::from(event.position.x) - f32::from(bounds.origin.x))
                        / f32::from(bounds.size.width).max(1.0))
                    .clamp(0.0, 1.0);
                    let v = (1.0
                        - (f32::from(event.position.y) - f32::from(bounds.origin.y))
                            / f32::from(bounds.size.height).max(1.0))
                    .clamp(0.0, 1.0);
                    let hex = self.apply_hsv_update(&target, (h, s, v));
                    self.active_drag = Some(ActivePointerDrag::HsvSv {
                        target,
                        bounds,
                        last_hex: hex,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::HsvHue { target, bounds, .. } => {
                    let pk = match &target {
                        ColorTarget::LiteralNodeProp { picker_key, .. }
                        | ColorTarget::TokenColor { picker_key, .. } => picker_key.as_str(),
                    };
                    let (_, s, v) = *self.inspector_ui.hsv_cache.get(pk).unwrap_or(&(0.6, 0.7, 0.9));
                    let h = ((f32::from(event.position.x) - f32::from(bounds.origin.x))
                        / f32::from(bounds.size.width).max(1.0))
                    .clamp(0.0, 0.9999);
                    let hex = self.apply_hsv_update(&target, (h, s, v));
                    self.active_drag = Some(ActivePointerDrag::HsvHue {
                        target,
                        bounds,
                        last_hex: hex,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::CanvasSpacing {
                    node_id,
                    kind,
                    start_value,
                    start_pos,
                    changed,
                    ..
                } => {
                    let delta = match kind {
                        SpacingHandleKind::Padding => {
                            (f32::from(start_pos.x) - f32::from(event.position.x)) as f64
                        }
                        SpacingHandleKind::Gap => {
                            let reg = self.bounds_reg.borrow();
                            let is_h = reg.nodes.get(&node_id).is_some_and(|g| g.is_hstack);
                            if is_h {
                                (f32::from(event.position.x) - f32::from(start_pos.x)) as f64
                            } else {
                                (f32::from(event.position.y) - f32::from(start_pos.y)) as f64
                            }
                        }
                    };
                    let max_val = start_value.max(64.0);
                    let next_val = (start_value + delta * 0.5).round().clamp(0.0, max_val);
                    let now_changed = changed || (next_val - start_value).abs() > 1e-6;
                    if now_changed {
                        let prop_name = match kind {
                            SpacingHandleKind::Padding => "padding",
                            SpacingHandleKind::Gap => "gap",
                        };
                        self.client.set_live_node_override(
                            &node_id,
                            prop_name,
                            ResolvedPropValue::Number { value: next_val },
                        );
                        if let Some(patch) = self.client.take_throttled_preview_patch() {
                            self.backend.send(patch);
                        }
                    }
                    self.active_drag = Some(ActivePointerDrag::CanvasSpacing {
                        node_id,
                        kind,
                        start_value,
                        start_pos,
                        current_value: next_val,
                        changed: now_changed,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::CanvasReorder {
                    node_id,
                    start_pos,
                    engaged,
                    ..
                } => {
                    if !engaged && !self.client.is_edit_mode() {
                        self.active_drag = None;
                        cx.notify();
                        return;
                    }
                    let dx = f32::from(event.position.x) - f32::from(start_pos.x);
                    let dy = f32::from(event.position.y) - f32::from(start_pos.y);
                    let now_engaged = engaged || (dx * dx + dy * dy).sqrt() > 6.0;
                    let drop_preview = if now_engaged {
                        self.bounds_reg
                            .borrow()
                            .compute_drop_target(&node_id, event.position)
                    } else {
                        None
                    };
                    self.active_drag = Some(ActivePointerDrag::CanvasReorder {
                        node_id,
                        start_pos,
                        engaged: now_engaged,
                        drop_preview,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::MotionCurve {
                    node_id,
                    bounds,
                    handle,
                    ..
                } => {
                    let curve = self.apply_curve_drag(&node_id, handle, bounds, event.position);
                    self.active_drag = Some(ActivePointerDrag::MotionCurve {
                        node_id,
                        bounds,
                        handle,
                        last_curve: curve,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::ViewportResize {
                    axis,
                    start_pos,
                    start_w,
                    start_h,
                    centered_x,
                } => {
                    let dx = f32::from(event.position.x) - f32::from(start_pos.x);
                    let dy = f32::from(event.position.y) - f32::from(start_pos.y);
                    let (next_w, next_h) = viewport::compute_resized_dimensions(
                        axis, start_w, start_h, dx, dy, centered_x,
                    );
                    self.viewport_last_responsive_size = (next_w, next_h);
                    self.client.viewport = ViewportConfig::Responsive {
                        width: next_w,
                        height: next_h,
                    };
                    self.viewport_width_input
                        .update(cx, |inp, cx| inp.set_text(next_w.to_string(), cx));
                    self.viewport_height_input
                        .update(cx, |inp, cx| inp.set_text(next_h.to_string(), cx));
                    cx.notify();
                    return;
                }
            }
        }

        // Hover tracking in Edit Mode
        if self.client.is_edit_mode() && !self.client.is_comparing_variants() {
            let (hit_handle, hit_node) = {
                let reg = self.bounds_reg.borrow();
                let handle = reg.hit_test_spacing_handle(event.position);
                let node = if handle.is_some() {
                    None
                } else {
                    reg.hit_test_deepest(event.position).map(|g| g.id.clone())
                };
                (handle, node)
            };
            if hit_handle != self.hovered_spacing_handle || hit_node != self.hovered_canvas_node {
                self.hovered_spacing_handle = hit_handle;
                self.hovered_canvas_node = hit_node;
                cx.notify();
            }
        } else if self.hovered_canvas_node.is_some() || self.hovered_spacing_handle.is_some() {
            self.hovered_canvas_node = None;
            self.hovered_spacing_handle = None;
            cx.notify();
        }
    }

    fn on_root_mouse_up(
        &mut self,
        _: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_option_modifier(window, cx);

        let Some(drag) = self.active_drag.take() else {
            return;
        };
        match drag {
            ActivePointerDrag::Popover { .. } => {
                self.studio_state.popover_offset = self.popover_offset;
                self.schedule_studio_state_save(200);
            }
            ActivePointerDrag::ChatPopover { .. } => {
                self.studio_state.chat_popover_offset = self.chat_popover_offset;
                self.schedule_studio_state_save(200);
            }
            ActivePointerDrag::Slider {
                target,
                last_value,
                ..
            } => {
                self.commit_slider_target(target, last_value);
                self.backend.send(ClientMessage::SetDragLock { active: false });
            }
            ActivePointerDrag::HsvSv {
                target, last_hex, ..
            }
            | ActivePointerDrag::HsvHue {
                target, last_hex, ..
            } => {
                self.commit_color_target(target, last_hex);
                self.backend.send(ClientMessage::SetDragLock { active: false });
            }
            ActivePointerDrag::CanvasSpacing {
                node_id,
                kind,
                current_value,
                changed,
                ..
            } => {
                if changed {
                    let prop = match kind {
                        SpacingHandleKind::Padding => "padding",
                        SpacingHandleKind::Gap => "gap",
                    };
                    self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                        node_id,
                        prop: prop.to_string(),
                        value: LiteralValue::Int(current_value.round() as i64),
                    }]);
                }
                self.backend.send(ClientMessage::SetDragLock { active: false });
            }
            ActivePointerDrag::CanvasReorder {
                node_id,
                engaged,
                drop_preview,
                ..
            } => {
                if engaged && let Some(drop) = drop_preview {
                    self.send_commit_ops(vec![RewriteOp::MoveNode {
                        node_id,
                        target_parent_id: drop.target_parent_id,
                        index: drop.index,
                    }]);
                }
            }
            ActivePointerDrag::MotionCurve {
                node_id,
                last_curve,
                ..
            } => {
                self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop: "easing".to_string(),
                    value: LiteralValue::Str(last_curve.encode()),
                }]);
                self.backend.send(ClientMessage::SetDragLock { active: false });
            }
            ActivePointerDrag::ViewportResize { .. } => {
                self.persist_studio_settings_now();
            }
        }
        cx.notify();
    }

    fn is_ui_test_active(&self) -> bool {
        self.ui_test.as_ref().is_some_and(UiTestDriver::is_active)
    }

    fn resolve_option_held(&self, window: &Window) -> bool {
        if self.is_ui_test_active() {
            return self.ui_test_option_held;
        }
        if !window.is_window_active() {
            return false;
        }
        if let Some(os_alt) = theme::live_os_option_key_pressed() {
            return os_alt;
        }
        window.modifiers().alt
    }

    fn apply_option_held(&mut self, held: bool) -> bool {
        if self.client.is_option_held != held {
            self.client.set_option_held(held);
            if !self.client.is_edit_mode() {
                self.hovered_canvas_node = None;
                self.hovered_spacing_handle = None;
                if matches!(
                    self.active_drag,
                    Some(ActivePointerDrag::CanvasReorder { engaged: false, .. })
                ) {
                    self.active_drag = None;
                }
            }
            true
        } else {
            false
        }
    }

    fn set_option_held_state(&mut self, held: bool, cx: &mut Context<Self>) -> bool {
        if self.apply_option_held(held) {
            cx.notify();
            true
        } else {
            false
        }
    }

    fn sync_option_modifier(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let held = self.resolve_option_held(window);
        self.set_option_held_state(held, cx)
    }

    fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = if self.is_ui_test_active() {
            self.ui_test_option_held
        } else if !window.is_window_active() {
            false
        } else if let Some(os_alt) = theme::live_os_option_key_pressed() {
            event.modifiers.alt && os_alt
        } else {
            event.modifiers.alt
        };
        self.set_option_held_state(held, cx);
    }

    fn action_toggle_edit_mode(
        &mut self,
        _: &ToggleEditMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.client.toggle_pinned_edit_mode();
        cx.notify();
    }

    fn action_undo(&mut self, _: &StudioUndo, _window: &mut Window, cx: &mut Context<Self>) {
        if self.client.can_undo {
            self.client.cancel_pending_debounced_commits();
            self.backend.send(ClientMessage::Undo);
            cx.notify();
        }
    }

    fn action_redo(&mut self, _: &StudioRedo, _window: &mut Window, cx: &mut Context<Self>) {
        if self.client.can_redo {
            self.client.cancel_pending_debounced_commits();
            self.backend.send(ClientMessage::Redo);
            cx.notify();
        }
    }

    fn action_escape(&mut self, _: &StudioEscape, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline_text_edit.is_some() {
            self.finish_inline_text_edit(cx);
            window.focus(&self.focus_handle);
        } else if self.viewport_menu_open {
            self.viewport_menu_open = false;
            window.focus(&self.focus_handle);
        } else if self.context_menu.is_some() {
            self.context_menu = None;
        } else if self.inspector_ui.font_menu_open_key.is_some() {
            self.inspector_ui.font_menu_open_key = None;
            self.inspector_ui
                .font_drawer_scroll
                .set_offset(point(px(0.0), px(0.0)));
            window.focus(&self.focus_handle);
        } else if self.inspector_ui.icon_menu_open_key.is_some() {
            self.inspector_ui.icon_menu_open_key = None;
            self.inspector_ui
                .icon_drawer_scroll
                .set_offset(point(px(0.0), px(0.0)));
            self.icon_search_draft.clear();
            self.icon_search_query.clear();
            self.icon_search_input.update(cx, |inp, cx| inp.set_text("", cx));
            window.focus(&self.focus_handle);
        } else if self.inspector_ui.style_menu_open_key.is_some() {
            self.inspector_ui.style_menu_open_key = None;
            self.inspector_ui
                .style_drawer_scroll
                .set_offset(point(px(0.0), px(0.0)));
            self.style_search_draft.clear();
            self.style_search_query.clear();
            self.style_search_input.update(cx, |inp, cx| inp.set_text("", cx));
            window.focus(&self.focus_handle);
        } else if self.inspector_ui.trigger_target_menu_open_key.is_some() {
            self.close_trigger_target_menu(cx);
            window.focus(&self.focus_handle);
        } else if self.client.ai_settings_open {
            self.flush_pending_ai_settings_save(cx);
            self.clear_api_key_draft_input(cx);
            self.client.ai_settings_open = false;
        } else if self.client.selected_node_id.is_some() {
            self.select_node(None, None, None);
        }
        cx.notify();
    }

    fn action_quit(&mut self, _: &StudioQuit, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_all_pending_saves(Some(window), Some(cx));
        cx.quit();
    }

    fn prepare_for_restart(&mut self, window: &Window, cx: &mut Context<Self>) {
        let pending = self.client.drain_all_debounced_commits();
        for ops in pending {
            self.send_commit_ops(ops);
        }
        self.flush_all_pending_saves(Some(window), Some(cx));
        self.backend.flush_edits_blocking(Duration::from_secs(5));
    }

    fn dev_studio_build_status_is_failed(&self) -> bool {
        let Some(path) = dev_studio_status_file() else {
            return false;
        };
        std::fs::read_to_string(path).is_ok_and(|status| status.trim() == "failed")
    }

    fn request_dev_studio_restart(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some(supervisor_pid) = dev_studio_supervisor_pid() else {
            self.client
                .show_toast("再起動は開発用ランチャーから起動したときに使えます");
            cx.notify();
            return false;
        };
        self.dev_studio_build_watch = None;
        self.prepare_for_restart(window, cx);
        let status_file = dev_studio_status_file();
        if let Some(path) = &status_file {
            // Remove any result left over from a previous build so the watcher only reacts
            // to the outcome of this request. Clear it before signaling the supervisor.
            let _ = std::fs::remove_file(path);
        }
        let sent = std::process::Command::new("kill")
            .arg("-USR1")
            .arg(supervisor_pid.to_string())
            .status()
            .is_ok_and(|status| status.success());
        if sent {
            if status_file.is_some() {
                self.dev_studio_build_watch = Some(Instant::now() + Duration::from_millis(150));
            }
            self.client.show_toast("再ビルドしています…");
        } else {
            self.client
                .show_toast("再ビルドをランチャーに通知できませんでした");
        }
        cx.notify();
        sent
    }

    fn action_restart(&mut self, _: &StudioRestart, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.request_dev_studio_restart(window, cx);
    }

    fn step_ui_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut driver) = self.ui_test.take() else {
            return;
        };
        if let Some(step) = driver.current_step() {
            match step {
                TestStep::WaitConnected { timeout_ms } => {
                    let ok = self.client.snapshot.is_some();
                    driver.poll_wait_condition(ok, timeout_ms, "snapshot");
                }
                TestStep::ResizeWindow { width, height } => {
                    window.resize(size(px(width), px(height)));
                    driver.advance();
                }
                TestStep::SetState { name, value } => {
                    self.backend.send(ClientMessage::SetState { name, value });
                    driver.advance();
                }
                TestStep::InvokeAction { name, times } => {
                    for _ in 0..times {
                        self.backend.send(ClientMessage::InvokeAction {
                            action: name.clone(),
                            args: Vec::new(),
                        });
                    }
                    driver.advance();
                }
                TestStep::CommitEdit { ops } => {
                    self.send_commit_ops(ops);
                    driver.advance();
                }
                TestStep::SetEditMode { enabled } => {
                    self.client.is_pinned_edit_mode = enabled;
                    driver.advance();
                }
                TestStep::SimulateModifiers { alt } => {
                    self.ui_test_option_held = alt;
                    self.set_option_held_state(alt, cx);
                    driver.advance();
                }
                TestStep::SimulateClickNode { node_id, alt } => {
                    self.ui_test_option_held = alt;
                    self.set_option_held_state(alt, cx);
                    let maybe_pos = self.bounds_reg.borrow().nodes.get(&node_id).map(|g| {
                        (
                            f32::from(g.bounds.origin.x + g.bounds.size.width * 0.5) as f64,
                            f32::from(g.bounds.origin.y + g.bounds.size.height * 0.5) as f64,
                        )
                    });
                    if let Some((x, y)) = maybe_pos {
                        let win_h = f32::from(window.viewport_size().height) as f64;
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1))
                                .await;
                            theme::dispatch_ui_test_left_click(x, y, win_h, alt);
                        })
                        .detach();
                    } else {
                        eprintln!("[ui-test] node '{node_id}' not found in bounds registry");
                    }
                    driver.advance();
                }
                TestStep::SimulateDoubleClickNode { node_id, alt } => {
                    self.ui_test_option_held = alt;
                    self.set_option_held_state(alt, cx);
                    let maybe_pos = self.bounds_reg.borrow().nodes.get(&node_id).map(|g| {
                        (
                            f32::from(g.bounds.origin.x + g.bounds.size.width * 0.5) as f64,
                            f32::from(g.bounds.origin.y + g.bounds.size.height * 0.5) as f64,
                        )
                    });
                    if let Some((x, y)) = maybe_pos {
                        let win_h = f32::from(window.viewport_size().height) as f64;
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1))
                                .await;
                            theme::dispatch_ui_test_double_click(x, y, win_h, alt);
                        })
                        .detach();
                    } else {
                        eprintln!("[ui-test] node '{node_id}' not found in bounds registry");
                    }
                    driver.advance();
                }
                TestStep::SimulateClickPoint { x, y } => {
                    let win_h = f32::from(window.viewport_size().height) as f64;
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1))
                            .await;
                        theme::dispatch_ui_test_left_click(x, y, win_h, false);
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::SimulateDragPoint { x1, y1, x2, y2 } => {
                    let win_h = f32::from(window.viewport_size().height) as f64;
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1))
                            .await;
                        theme::dispatch_ui_test_pointer(
                            theme::UiTestPointerEvent::Move,
                            x1,
                            y1,
                            win_h,
                        );
                        cx.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                        theme::dispatch_ui_test_pointer(
                            theme::UiTestPointerEvent::LeftDown,
                            x1,
                            y1,
                            win_h,
                        );
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                        let steps = 12usize;
                        for i in 1..=steps {
                            let t = i as f64 / steps as f64;
                            theme::dispatch_ui_test_pointer(
                                theme::UiTestPointerEvent::LeftDrag,
                                x1 + (x2 - x1) * t,
                                y1 + (y2 - y1) * t,
                                win_h,
                            );
                            cx.background_executor()
                                .timer(Duration::from_millis(16))
                                .await;
                        }
                        theme::dispatch_ui_test_pointer(
                            theme::UiTestPointerEvent::LeftUp,
                            x2,
                            y2,
                            win_h,
                        );
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::SimulateSpacingHandle { kind, mode, dx, dy } => {
                    let target_kind = if kind.eq_ignore_ascii_case("gap") {
                        SpacingHandleKind::Gap
                    } else {
                        SpacingHandleKind::Padding
                    };
                    let maybe_pos = self
                        .bounds_reg
                        .borrow()
                        .spacing_handles
                        .iter()
                        .find(|(k, _)| *k == target_kind)
                        .map(|(_, b)| {
                            (
                                f32::from(b.origin.x + b.size.width * 0.5) as f64,
                                f32::from(b.origin.y + b.size.height * 0.5) as f64,
                            )
                        });
                    if let Some((x, y)) = maybe_pos {
                        let win_h = f32::from(window.viewport_size().height) as f64;
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1))
                                .await;
                            match mode.as_str() {
                                "hover" => {
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::Move,
                                        x,
                                        y,
                                        win_h,
                                    );
                                }
                                "drag_hold" => {
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::Move,
                                        x,
                                        y,
                                        win_h,
                                    );
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::LeftDown,
                                        x,
                                        y,
                                        win_h,
                                    );
                                    cx.background_executor()
                                        .timer(Duration::from_millis(16))
                                        .await;
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::LeftDrag,
                                        x + dx,
                                        y + dy,
                                        win_h,
                                    );
                                }
                                "release" => {
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::LeftUp,
                                        x + dx,
                                        y + dy,
                                        win_h,
                                    );
                                }
                                _ => {}
                            }
                        })
                        .detach();
                    } else {
                        eprintln!("[ui-test] spacing handle '{kind}' not found in bounds registry");
                    }
                    driver.advance();
                }
                TestStep::FocusInspectorInput { key } => {
                    if let Some(entity) = self.inspector_inputs.get(&key) {
                        let handle = entity.read(cx).focus_handle(cx);
                        window.focus(&handle);
                    } else {
                        eprintln!("[ui-test] inspector input '{key}' not found");
                    }
                    driver.advance();
                }
                TestStep::AssertState {
                    is_option_held,
                    is_edit_mode,
                    selected_node_id,
                    inline_edit_node_id,
                    inline_edit_text,
                    count,
                    tasks_len,
                    draft_title,
                    error_message,
                    input_target,
                    input_text,
                    window_width,
                    window_height,
                    viewport_mode,
                    viewport_width,
                    viewport_height,
                    viewport_menu_open,
                    toast,
                    animation_paused,
                    motion_keyframe_count,
                    motion_selected_keyframe,
                    motion_animate,
                    motion_keyframes,
                    motion_easing,
                } => {
                    let mut failures = Vec::new();
                    if let Some(expected) = is_option_held
                        && self.client.is_option_held != expected
                    {
                        failures.push(format!(
                            "is_option_held expected {expected}, got {}",
                            self.client.is_option_held
                        ));
                    }
                    if let Some(expected) = is_edit_mode
                        && self.client.is_edit_mode() != expected
                    {
                        failures.push(format!(
                            "is_edit_mode expected {expected}, got {}",
                            self.client.is_edit_mode()
                        ));
                    }
                    if let Some(ref expected) = selected_node_id
                        && &self.client.selected_node_id != expected
                    {
                        failures.push(format!(
                            "selected_node_id expected {expected:?}, got {:?}",
                            self.client.selected_node_id
                        ));
                    }
                    if let Some(ref expected) = inline_edit_node_id {
                        let actual = self
                            .inline_text_edit
                            .as_ref()
                            .map(|edit| edit.node_id.clone());
                        if &actual != expected {
                            failures.push(format!(
                                "inline_edit_node_id expected {expected:?}, got {actual:?}"
                            ));
                        }
                    }
                    if let Some(ref expected) = inline_edit_text {
                        let actual = self
                            .inline_text_edit
                            .as_ref()
                            .map(|edit| edit.input.read(cx).text().to_string());
                        if actual.as_deref() != Some(expected.as_str()) {
                            failures.push(format!(
                                "inline_edit_text expected Some({expected:?}), got {actual:?}"
                            ));
                        }
                    }
                    if let Some(expected_count) = count {
                        let actual_count = self
                            .client
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.state.get("count"))
                            .and_then(|v| match v {
                                RuntimeValue::Int(n) => Some(*n),
                                _ => None,
                            });
                        if actual_count != Some(expected_count) {
                            failures.push(format!(
                                "count expected Some({expected_count}), got {actual_count:?}"
                            ));
                        }
                    }
                    if let Some(expected_len) = tasks_len {
                        let actual_len = self
                            .client
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.state.get("tasks"))
                            .and_then(|v| match v {
                                RuntimeValue::List(items) => Some(items.len()),
                                _ => None,
                            });
                        if actual_len != Some(expected_len) {
                            failures.push(format!(
                                "tasks_len expected Some({expected_len}), got {actual_len:?}"
                            ));
                        }
                    }
                    if let Some(ref expected_draft) = draft_title {
                        let actual_draft = self
                            .client
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.state.get("draft-title"))
                            .and_then(RuntimeValue::as_str);
                        if actual_draft != Some(expected_draft.as_str()) {
                            failures.push(format!(
                                "draft_title expected Some({expected_draft:?}), got {actual_draft:?}"
                            ));
                        }
                    }
                    if let Some(ref expected_err) = error_message {
                        let actual_err = self
                            .client
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.state.get("error-message"))
                            .and_then(RuntimeValue::as_str);
                        if actual_err != Some(expected_err.as_str()) {
                            failures.push(format!(
                                "error_message expected Some({expected_err:?}), got {actual_err:?}"
                            ));
                        }
                    }
                    if let (Some(target), Some(expected_text)) = (&input_target, &input_text)
                    {
                        let actual_text = if target.starts_with("tf:") {
                            self.canvas_text_inputs
                                .get(target)
                                .map(|e| e.read(cx).text().to_string())
                        } else {
                            self.inspector_inputs
                                .get(target)
                                .map(|e| e.read(cx).text().to_string())
                        };
                        if actual_text.as_deref() != Some(expected_text.as_str()) {
                            failures.push(format!(
                                "input '{target}' expected Some({expected_text:?}), got {actual_text:?}"
                            ));
                        }
                    }
                    let vp = window.viewport_size();
                    if let Some(expected_w) = window_width {
                        let actual_w = f32::from(vp.width);
                        if (actual_w - expected_w).abs() > 1.5 {
                            failures.push(format!(
                                "window_width expected {expected_w:.1}, got {actual_w:.1}"
                            ));
                        }
                    }
                    if let Some(expected_h) = window_height {
                        let actual_h = f32::from(vp.height);
                        if (actual_h - expected_h).abs() > 1.5 {
                            failures.push(format!(
                                "window_height expected {expected_h:.1}, got {actual_h:.1}"
                            ));
                        }
                    }
                    if let Some(ref expected_mode) = viewport_mode {
                        let actual_mode = self.client.viewport.mode_tag();
                        if actual_mode != expected_mode.as_str() {
                            failures.push(format!(
                                "viewport_mode expected {expected_mode:?}, got {actual_mode:?}"
                            ));
                        }
                    }
                    if let Some(expected_vw) = viewport_width {
                        let actual_vw = self.client.viewport.active_size().map(|(w, _)| w);
                        if actual_vw != Some(expected_vw) {
                            failures.push(format!(
                                "viewport_width expected Some({expected_vw}), got {actual_vw:?}"
                            ));
                        }
                    }
                    if let Some(expected_vh) = viewport_height {
                        let actual_vh = self.client.viewport.active_size().map(|(_, h)| h);
                        if actual_vh != Some(expected_vh) {
                            failures.push(format!(
                                "viewport_height expected Some({expected_vh}), got {actual_vh:?}"
                            ));
                        }
                    }
                    if let Some(expected_open) = viewport_menu_open
                        && self.viewport_menu_open != expected_open
                    {
                        failures.push(format!(
                            "viewport_menu_open expected {expected_open}, got {}",
                            self.viewport_menu_open
                        ));
                    }
                    if let Some(ref expected_toast) = toast {
                        let actual_toast = self.client.toast.as_ref().map(|t| t.message.as_str());
                        if actual_toast != Some(expected_toast.as_str()) {
                            failures.push(format!(
                                "toast expected Some({expected_toast:?}), got {actual_toast:?}"
                            ));
                        }
                    }
                    if let Some(expected) = animation_paused
                        && self.animation_paused != expected
                    {
                        failures.push(format!(
                            "animation_paused expected {expected}, got {}",
                            self.animation_paused
                        ));
                    }
                    let selected_props = self
                        .client
                        .selected_node()
                        .map(|node| self.client.effective_props(node));
                    let actual_keyframes = selected_props.as_ref().and_then(|props| {
                        if let Some(spec) = AnimationSpec::from_resolved_props(props)
                            && spec.is_custom()
                        {
                            return Some(format_keyframes(&spec.keyframes));
                        }
                        props.get("keyframes").and_then(|value| match value {
                            ResolvedPropValue::String { value } => Some(value.clone()),
                            _ => None,
                        })
                    });
                    let actual_kf_count = actual_keyframes
                        .as_deref()
                        .and_then(|raw| parse_keyframes(raw).ok())
                        .map(|kfs| kfs.len())
                        .unwrap_or(0);
                    if let Some(expected) = motion_keyframe_count
                        && actual_kf_count != expected
                    {
                        failures.push(format!(
                            "motion_keyframe_count expected {expected}, got {actual_kf_count}"
                        ));
                    }
                    if let Some(expected) = motion_selected_keyframe {
                        let actual_selected = self
                            .client
                            .selected_node()
                            .map(|node| {
                                self.inspector_ui
                                    .selected_keyframe(&node.id, actual_kf_count)
                            })
                            .unwrap_or(0);
                        if actual_selected != expected {
                            failures.push(format!(
                                "motion_selected_keyframe expected {expected}, got {actual_selected}"
                            ));
                        }
                    }
                    if let Some(expected) = motion_animate {
                        let actual_animate = selected_props.as_ref().and_then(|props| {
                            match props.get("animate") {
                                Some(ResolvedPropValue::Keyword { value }) => {
                                    Some(value.trim().trim_start_matches(':').to_ascii_lowercase())
                                }
                                Some(ResolvedPropValue::String { value }) => {
                                    Some(value.trim().trim_start_matches(':').to_ascii_lowercase())
                                }
                                _ => None,
                            }
                        });
                        if actual_animate != expected {
                            failures.push(format!(
                                "motion_animate expected {expected:?}, got {actual_animate:?}"
                            ));
                        }
                    }
                    if let Some(ref expected) = motion_keyframes
                        && actual_keyframes.as_deref() != Some(expected.as_str())
                    {
                        failures.push(format!(
                            "motion_keyframes expected Some({expected:?}), got {actual_keyframes:?}"
                        ));
                    }
                    if let Some(ref expected) = motion_easing {
                        let actual_easing = selected_props.as_ref().and_then(|props| {
                            match props.get("easing") {
                                Some(ResolvedPropValue::Keyword { value }) => {
                                    Some(value.trim().trim_start_matches(':').to_string())
                                }
                                Some(ResolvedPropValue::String { value }) => Some(value.clone()),
                                _ => None,
                            }
                        });
                        if actual_easing.as_deref() != Some(expected.as_str()) {
                            failures.push(format!(
                                "motion_easing expected Some({expected:?}), got {actual_easing:?}"
                            ));
                        }
                    }
                    if !failures.is_empty() {
                        eprintln!("[ui-test] ASSERTION FAILED: {}", failures.join("; "));
                        std::process::exit(1);
                    }
                    eprintln!(
                        "[ui-test] assert_state OK (option_held={}, edit_mode={}, selected={:?})",
                        self.client.is_option_held,
                        self.client.is_edit_mode(),
                        self.client.selected_node_id
                    );
                    driver.advance();
                }
                TestStep::AssertNodeSize {
                    node_id,
                    width,
                    height,
                    tolerance,
                } => {
                    let bounds = self
                        .bounds_reg
                        .borrow()
                        .nodes
                        .get(&node_id)
                        .map(|g| g.bounds);
                    let Some(bounds) = bounds else {
                        eprintln!("[ui-test] ASSERTION FAILED: node '{node_id}' missing from bounds registry");
                        std::process::exit(1);
                    };
                    let actual_w = f32::from(bounds.size.width);
                    let actual_h = f32::from(bounds.size.height);
                    let mut failures = Vec::new();
                    if let Some(exp_w) = width
                        && (actual_w - exp_w).abs() > tolerance
                    {
                        failures.push(format!(
                            "width expected {exp_w} +/- {tolerance}, got {actual_w}"
                        ));
                    }
                    if let Some(exp_h) = height
                        && (actual_h - exp_h).abs() > tolerance
                    {
                        failures.push(format!(
                            "height expected {exp_h} +/- {tolerance}, got {actual_h}"
                        ));
                    }
                    if !failures.is_empty() {
                        eprintln!(
                            "[ui-test] ASSERTION FAILED for '{node_id}': {}",
                            failures.join("; ")
                        );
                        std::process::exit(1);
                    }
                    eprintln!(
                        "[ui-test] assert_node_size OK (node_id={node_id}, w={actual_w:.2}, h={actual_h:.2})"
                    );
                    driver.advance();
                }
                TestStep::SimulateEnterKey => {
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                        theme::dispatch_ui_test_enter_key();
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::RestartStudio => {
                    let _ = self.request_dev_studio_restart(window, cx);
                    driver.advance();
                }
                TestStep::SetTheme { pref } => {
                    self.client.color_scheme_pref = pref;
                    driver.advance();
                }
                TestStep::SetViewport { config } => {
                    window.focus(&self.focus_handle);
                    self.set_viewport_config(config, cx);
                    self.viewport_menu_open = false;
                    driver.advance();
                }
                TestStep::SetViewportMenuOpen { open } => {
                    self.viewport_menu_open = open;
                    driver.advance();
                }
                TestStep::RotateViewport => {
                    let rotated = self.client.viewport.rotated();
                    self.set_viewport_config(rotated, cx);
                    driver.advance();
                }
                TestStep::SetPresentation { presentation } => {
                    if self.client.presentation != presentation {
                        self.client.presentation = presentation;
                        self.popover_offset = (0.0, 0.0);
                    }
                    if presentation == InspectorPresentation::SidePanel {
                        self.client.right_dock_tab = RightDockTab::Edit;
                        self.client.edit_panel_open = true;
                    }
                    driver.advance();
                }
                TestStep::SelectNode { node_id } => {
                    self.select_node(node_id, None, None);
                    self.last_selected_node = self.client.selected_node_id.clone();
                    self.last_selected_property = self.client.selected_property.clone();
                    let node = self.client.selected_node().cloned();
                    self.inspector_ui.on_selection_changed(node.as_ref(), None);
                    self.icon_search_draft.clear();
                    self.icon_search_query.clear();
                    self.icon_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                    self.style_search_draft.clear();
                    self.style_search_query.clear();
                    self.style_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                    self.close_trigger_target_menu(cx);
                    self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                    driver.advance();
                }
                TestStep::SelectEditPane { pane } => {
                    if let Some(pane) = EditPane::parse(&pane) {
                        self.inspector_ui.edit_pane = pane;
                        if pane != EditPane::Element {
                            self.client.edit_panel_open = true;
                            if self.client.presentation != InspectorPresentation::SidePanel {
                                self.client.presentation = InspectorPresentation::SidePanel;
                                self.popover_offset = (0.0, 0.0);
                            }
                            self.client.right_dock_tab = RightDockTab::Edit;
                        }
                        self.close_trigger_target_menu(cx);
                        self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                    }
                    driver.advance();
                }
                TestStep::SelectStyle { style } => {
                    self.inspector_ui.edit_pane = EditPane::Style;
                    self.inspector_ui.selected_style = Some(style);
                    self.client.edit_panel_open = true;
                    if self.client.presentation != InspectorPresentation::SidePanel {
                        self.client.presentation = InspectorPresentation::SidePanel;
                        self.popover_offset = (0.0, 0.0);
                    }
                    self.client.right_dock_tab = RightDockTab::Edit;
                    self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                    driver.advance();
                }
                TestStep::SelectCategory { category } => {
                    if let Some(cat) = InspectorCategory::parse(&category) {
                        self.inspector_ui.set_category(cat);
                        self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                    }
                    driver.advance();
                }
                TestStep::ExpandColorPicker { prop } => {
                    if let Some(node) = self.client.selected_node() {
                        let picker_key = match node.props.iter().find(|p| p.name == prop) {
                            Some(resolved_prop) => match &resolved_prop.provenance {
                                PropProvenance::Token { category, .. } if category == "color" => {
                                    format!("detach_color:{}:{}", node.id, resolved_prop.name)
                                }
                                _ => format!("lit_color:{}:{}", node.id, resolved_prop.name),
                            },
                            None => format!("lit_color:{}:{}", node.id, prop),
                        };
                        self.inspector_ui.expand_color_picker(picker_key);
                    }
                    driver.advance();
                }
                TestStep::ExpandThemeColor { token, mode } => {
                    let mode_key = if mode == "dark" { "dark" } else { "light" };
                    self.inspector_ui
                        .expand_color_picker(format!("tok_color:theme:{mode_key}:{token}"));
                    driver.advance();
                }
                TestStep::ExpandIconMenu { open } => {
                    if open && let Some(node) = self.client.selected_node() {
                        self.inspector_ui.icon_menu_open_key = Some(format!("{}:icon", node.id));
                        let handle = self.icon_search_input.read(cx).focus_handle(cx);
                        window.focus(&handle);
                    } else {
                        self.inspector_ui.icon_menu_open_key = None;
                        self.icon_search_draft.clear();
                        self.icon_search_query.clear();
                        self.icon_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                    }
                    self.inspector_ui
                        .icon_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    driver.advance();
                }
                TestStep::ExpandFontMenu { open } => {
                    if open && let Some(node) = self.client.selected_node() {
                        self.inspector_ui.font_menu_open_key = Some(format!("{}:font", node.id));
                    } else {
                        self.inspector_ui.font_menu_open_key = None;
                    }
                    self.inspector_ui
                        .font_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    driver.advance();
                }
                TestStep::SimulateScrollFontDrawer {
                    target,
                    delta_y,
                    y_fraction,
                    steps,
                } => {
                    let bounds = if target == "inspector" {
                        self.inspector_scroll.bounds()
                    } else {
                        self.inspector_ui.font_drawer_scroll.bounds()
                    };
                    let pos = point(
                        bounds.origin.x + bounds.size.width * 0.5,
                        bounds.origin.y + bounds.size.height * y_fraction.clamp(0.05, 0.95),
                    );
                    let steps = steps.max(1);
                    let win_h = f32::from(window.viewport_size().height) as f64;
                    let sx = f32::from(pos.x) as f64;
                    let sy = f32::from(pos.y) as f64;
                    cx.spawn(async move |_, cx| {
                        for _ in 0..steps {
                            cx.background_executor()
                                .timer(Duration::from_millis(20))
                                .await;
                            theme::dispatch_ui_test_scroll_wheel(sx, sy, win_h, delta_y);
                        }
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::AssertFontDrawerScroll {
                    min_font_scroll_y,
                    max_font_scroll_y,
                    min_inspector_scroll_y,
                    max_inspector_scroll_y,
                } => {
                    let font_scroll_y = -f32::from(self.inspector_ui.font_drawer_scroll.offset().y);
                    let insp_scroll_y = -f32::from(self.inspector_scroll.offset().y);
                    eprintln!(
                        "[ui-test] assert_font_drawer_scroll: node={:?} font_scroll_y={:.1} insp_scroll_y={:.1}",
                        self.client.selected_node_id,
                        font_scroll_y,
                        insp_scroll_y,
                    );
                    let mut failures = Vec::new();
                    if let Some(min_f) = min_font_scroll_y
                        && font_scroll_y < min_f
                    {
                        failures.push(format!(
                            "font_scroll_y expected >= {min_f:.1}, got {font_scroll_y:.1}"
                        ));
                    }
                    if let Some(max_f) = max_font_scroll_y
                        && font_scroll_y > max_f
                    {
                        failures.push(format!(
                            "font_scroll_y expected <= {max_f:.1}, got {font_scroll_y:.1}"
                        ));
                    }
                    if let Some(min_i) = min_inspector_scroll_y
                        && insp_scroll_y < min_i
                    {
                        failures.push(format!(
                            "inspector_scroll_y expected >= {min_i:.1}, got {insp_scroll_y:.1}"
                        ));
                    }
                    if let Some(max_i) = max_inspector_scroll_y
                        && insp_scroll_y > max_i
                    {
                        failures.push(format!(
                            "inspector_scroll_y expected <= {max_i:.1}, got {insp_scroll_y:.1}"
                        ));
                    }
                    if !failures.is_empty() {
                        eprintln!("[ui-test] ASSERTION FAILED: {}", failures.join("; "));
                        std::process::exit(1);
                    }
                    driver.advance();
                }
                TestStep::ScrollInspector { offset_y } => {
                    // GPUI ScrollHandle uses negative y offset to scroll down.
                    self.inspector_scroll.set_offset(point(px(0.0), px(-offset_y)));
                    driver.advance();
                }
                TestStep::MotionSelectKeyframe { index } => {
                    if let Some(selected) = self.client.selected_node() {
                        let edit_id = editable_node_id(selected).to_string();
                        let ui_id = selected.id.clone();
                        self.inspector_ui.set_selected_keyframe(&ui_id, index);
                        self.inspector_ui.set_selected_keyframe(&edit_id, index);
                    }
                    driver.advance();
                }
                TestStep::MotionAddKeyframe => {
                    let keyframes = self.selected_motion_keyframes();
                    let selected = self
                        .client
                        .selected_node()
                        .map(|n| self.inspector_ui.selected_keyframe(&n.id, keyframes.len()))
                        .unwrap_or(0);
                    if let Some((next, next_selected)) =
                        insert_keyframe_at_midpoint(&keyframes, selected)
                    {
                        self.update_selected_node_keyframes(next, Some(next_selected));
                    }
                    driver.advance();
                }
                TestStep::MotionRemoveKeyframe => {
                    let keyframes = self.selected_motion_keyframes();
                    let selected = self
                        .client
                        .selected_node()
                        .map(|n| self.inspector_ui.selected_keyframe(&n.id, keyframes.len()))
                        .unwrap_or(0);
                    if let Some((next, next_selected)) =
                        remove_keyframe_at(&keyframes, selected)
                    {
                        self.update_selected_node_keyframes(next, Some(next_selected));
                    }
                    driver.advance();
                }
                TestStep::MotionConvertCustom => {
                    if let Some(selected) = self.client.selected_node() {
                        let edit_id = editable_node_id(selected).to_string();
                        let props = self.client.effective_props(selected);
                        let spec = AnimationSpec::from_resolved_props(&props);
                        let ops = inspector::motion_custom_conversion_ops(
                            &edit_id,
                            spec.as_ref(),
                            selected.props.iter().any(|p| p.name == "duration"),
                            selected.props.iter().any(|p| p.name == "loop"),
                        );
                        self.inspector_ui.set_selected_keyframe(&selected.id, 0);
                        self.inspector_ui.set_selected_keyframe(&edit_id, 0);
                        self.send_commit_ops(ops);
                    }
                    driver.advance();
                }
                TestStep::MotionSetCurve { x1, y1, x2, y2 } => {
                    if let Some(selected) = self.client.selected_node() {
                        let edit_id = editable_node_id(selected).to_string();
                        if let Some(curve) = CubicBezier::new(x1, y1, x2, y2) {
                            let encoded = curve.encode();
                            self.client.set_live_node_override(
                                &edit_id,
                                "easing",
                                ResolvedPropValue::String {
                                    value: encoded.clone(),
                                },
                            );
                            if let Some(patch) = self.client.take_throttled_preview_patch() {
                                self.backend.send(patch);
                            }
                            self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                                node_id: edit_id,
                                prop: "easing".to_string(),
                                value: LiteralValue::Str(encoded),
                            }]);
                        }
                    }
                    driver.advance();
                }
                TestStep::MotionTogglePause => {
                    if self.animation_paused {
                        self.resume_animation();
                    } else {
                        self.pause_animation();
                    }
                    driver.advance();
                }
                TestStep::MotionReplay => {
                    if let Some(node_id) = self.client.selected_node_id.clone() {
                        self.replay_node_animation(&node_id);
                    }
                    driver.advance();
                }
                TestStep::OpenContextMenu { node_id } => {
                    let pos = self
                        .bounds_reg
                        .borrow()
                        .nodes
                        .get(&node_id)
                        .map(|g| {
                            point(
                                g.bounds.origin.x + g.bounds.size.width * 0.5,
                                g.bounds.origin.y + g.bounds.size.height * 0.5,
                            )
                        })
                        .unwrap_or_else(|| point(px(420.0), px(360.0)));
                    self.context_menu = Some(ContextMenuState {
                        node_id,
                        position: pos,
                    });
                    driver.advance();
                }
                TestStep::CloseContextMenu => {
                    self.context_menu = None;
                    driver.advance();
                }
                TestStep::SetChatPresentation { presentation } => {
                    if self.client.chat_presentation != presentation {
                        if presentation == InspectorPresentation::SidePanel {
                            self.open_chat_docked();
                        } else {
                            self.client.chat_presentation = presentation;
                            if presentation == InspectorPresentation::Popover
                                && self.client.right_dock_tab == RightDockTab::Chat
                            {
                                self.client.right_dock_tab = RightDockTab::Edit;
                            }
                        }
                        self.chat_popover_offset = (0.0, 0.0);
                    }
                    driver.advance();
                }
                TestStep::SetRightDockTab { tab } => {
                    self.set_right_dock_tab(tab);
                    driver.advance();
                }
                TestStep::ScrollChat { offset_y } => {
                    self.chat_scroll.set_offset(point(px(0.0), px(-offset_y)));
                    driver.advance();
                }
                TestStep::SetAiSettingsOpen { open } => {
                    if !open {
                        self.flush_pending_ai_settings_save(cx);
                        self.clear_api_key_draft_input(cx);
                    }
                    self.client.ai_settings_open = open;
                    if open {
                        if self.client.chat_presentation == InspectorPresentation::SidePanel {
                            self.open_chat_docked();
                        }
                        self.client.right_dock_tab = RightDockTab::Chat;
                        self.ai_config_draft = self.client.ai_config.clone();
                        self.pending_secret_update = SecretUpdate::Unchanged;
                        self.clear_api_key_draft_input(cx);
                        self.push_ai_draft_to_inputs(cx);
                    }
                    driver.advance();
                }
                TestStep::SetInputText {
                    target,
                    text,
                    focus,
                } => {
                    let entity = match target.as_str() {
                        "chat" => Some(self.chat_input.clone()),
                        "node_ai" => Some(self.node_ai_input.clone()),
                        "cli_command" => Some(self.ai_cli_cmd_input.clone()),
                        "cli_resume" => Some(self.ai_cli_resume_input.clone()),
                        "ai_model" => Some(self.ai_model_input.clone()),
                        "ai_api_key" => Some(self.ai_api_key_input.clone()),
                        "ai_base_url" => Some(self.ai_base_url_input.clone()),
                        "style_search" => Some(self.style_search_input.clone()),
                        "trigger_target_search" => {
                            Some(self.trigger_target_search_input.clone())
                        }
                        "viewport_width" => Some(self.viewport_width_input.clone()),
                        "viewport_height" => Some(self.viewport_height_input.clone()),
                        "inline" => self.inline_text_edit.as_ref().map(|edit| edit.input.clone()),
                        other if other.starts_with("tf:") => {
                            self.canvas_text_inputs.get(other).cloned()
                        }
                        other if other.starts_with("icon_search:") => {
                            self.inspector_inputs.get(other).cloned()
                        }
                        other => self.inspector_inputs.get(other).cloned(),
                    };
                    if target.starts_with("icon_search:") && entity.is_none() {
                        self.icon_search_draft = text.clone();
                        self.icon_search_query = text.trim().to_string();
                        self.icon_search_input.update(cx, |inp, cx| inp.set_text(text.clone(), cx));
                        if let Some(node) = self.client.selected_node() {
                            self.inspector_ui.icon_menu_open_key = Some(format!("{}:icon", node.id));
                        }
                        driver.advance();
                        return;
                    }
                    if let Some(entity) = entity {
                        if focus {
                            let handle = entity.read(cx).focus_handle(cx);
                            window.focus(&handle);
                        }
                        entity.update(cx, |inp, cx| {
                            inp.set_user_text(text, cx);
                        });
                    } else {
                        eprintln!("[ui-test] input target '{target}' not found");
                    }
                    driver.advance();
                }
                TestStep::SendChat { prompt } => {
                    self.submit_chat_prompt(prompt, cx);
                    driver.advance();
                }
                TestStep::WaitChatIdle { timeout_ms } => {
                    let idle = !self.client.chat_busy;
                    driver.poll_wait_condition(idle, timeout_ms, "chat_idle");
                }
                TestStep::WaitSettled {
                    min_frames,
                    extra_ms,
                } => {
                    driver.poll_wait_settled(self.motion.should_repaint(), min_frames, extra_ms);
                }
                TestStep::WaitVariants { active, timeout_ms } => {
                    let ok = self.client.is_comparing_variants() == active;
                    driver.poll_wait_condition(ok, timeout_ms, "variants");
                }
                TestStep::CaptureSck {
                    capture_bin,
                    out_path,
                } => {
                    driver.poll_capture(capture_bin, out_path);
                }
                TestStep::SignalAndWait {
                    ready_file,
                    continue_file,
                    timeout_ms,
                } => {
                    driver.poll_signal_and_wait(&ready_file, &continue_file, timeout_ms);
                }
                TestStep::Exit => {
                    driver.advance();
                    window.remove_window();
                    cx.quit();
                }
            }
        }
        self.ui_test = Some(driver);
    }

    fn render_context_menu(
        &self,
        menu: &ContextMenuState,
        theme: &ResolvedTheme,
        canvas_origin_x: f32,
        canvas_w: f32,
        canvas_h: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let menu_w = 188.0_f32;
        let menu_h = 74.0_f32;
        let local_x = f32::from(menu.position.x) - canvas_origin_x;
        let x = local_x.clamp(12.0, (canvas_w - menu_w - 12.0).max(12.0));
        let y = f32::from(menu.position.y).clamp(52.0, (canvas_h - menu_h - 12.0).max(52.0));
        let nid = menu.node_id.clone();

        div()
            .id("refinel_context_menu")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(menu_w))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(6.0))
            .rounded(px(12.0))
            .bg(theme.popover_surface)
            .shadow(theme.popover_shadows())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .child(self.client.display_label_for_node_id(&menu.node_id)),
                    ),
            )
            .child(
                div()
                    .id("ctx_edit_element")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .w_full()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(8.0))
                    .bg(theme.accent)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.on_accent)
                    .cursor_pointer()
                    .hover({
                        let hover_bg = theme.accent_hover;
                        move |s| s.bg(hover_bg)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            this.client.is_pinned_edit_mode = true;
                            this.select_node(Some(nid.clone()), None, None);
                            cx.notify();
                        }),
                    )
                    .child(lucide_icon(Icon::Edit, 12.5, theme.on_accent))
                    .child("この要素を編集"),
            )
    }
}

impl StudioView {
    fn raw_animation_ms(&self) -> f64 {
        self.animation_clock_start.elapsed().as_secs_f64() * 1000.0
    }

    fn effective_animation_ms(&self, raw_ms: f64) -> f64 {
        let base = if self.animation_paused {
            self.animation_paused_at_raw_ms.unwrap_or(raw_ms)
        } else {
            raw_ms
        };
        (base - self.animation_paused_total_ms).max(0.0)
    }

    fn sync_animation_clock_now(&mut self) {
        let raw = self.raw_animation_ms();
        self.animation_now_ms = self.effective_animation_ms(raw);
    }

    fn sync_ticks_paused(&mut self) {
        let paused = self.client.is_edit_mode() || self.animation_paused;
        if self.last_ticks_paused != Some(paused) {
            self.last_ticks_paused = Some(paused);
            self.backend.send(ClientMessage::SetTickPaused { paused });
        }
    }

    fn pause_animation(&mut self) {
        if !self.animation_paused {
            let raw = self.raw_animation_ms();
            self.animation_paused = true;
            self.animation_paused_at_raw_ms = Some(raw);
            self.animation_now_ms = self.effective_animation_ms(raw);
        }
    }

    fn resume_animation(&mut self) {
        if self.animation_paused {
            let raw = self.raw_animation_ms();
            if let Some(paused_at) = self.animation_paused_at_raw_ms.take() {
                self.animation_paused_total_ms += (raw - paused_at).max(0.0);
            }
            self.animation_paused = false;
            self.animation_now_ms = self.effective_animation_ms(raw);
        }
    }

    fn replay_node_animation(&mut self, node_id: &str) {
        self.resume_animation();
        self.reset_node_animation(node_id);
    }

    fn update_animation_clock(&mut self, _cx: &mut Context<Self>) {
        let raw_ms = self.raw_animation_ms();
        let now_ms = self.effective_animation_ms(raw_ms);
        self.animation_now_ms = now_ms;
        let Some(snapshot) = self.client.snapshot.as_ref() else {
            return;
        };
        let mut animated_active = false;
        let mut stack: Vec<&refinel_core::RenderNode> = vec![&snapshot.tree];
        let mut seen: Vec<String> = Vec::new();
        while let Some(node) = stack.pop() {
            let props = self.client.effective_props(node);
            if let Some(spec) = canvas_view::animation_spec_from_props(&props) {
                let triggered = props.contains_key("animate-on");
                let start = if triggered && !self.animation_node_starts.contains_key(&node.id) {
                    None
                } else {
                    Some(
                        *self
                            .animation_node_starts
                            .entry(node.id.clone())
                            .or_insert(now_ms),
                    )
                };
                seen.push(node.id.clone());
                if !self.animation_paused
                    && let Some(start) = start
                {
                    let elapsed = (now_ms - start).max(0.0) as f32;
                    if !spec.evaluate(elapsed).finished {
                        animated_active = true;
                    }
                }
            }
            for child in &node.children {
                stack.push(child);
            }
        }
        // Drop entries for nodes that disappeared (e.g. loop items removed or animation removed)
        self.animation_node_starts.retain(|k, _| seen.contains(k));
        let _ = animated_active;
    }

    fn reset_node_animation(&mut self, node_id: &str) {
        self.sync_animation_clock_now();
        let now_ms = self.animation_now_ms;
        self.animation_node_starts
            .insert(node_id.to_string(), now_ms);
    }

    fn trigger_node_animations(&mut self, target: &str) {
        let mut node_ids = Vec::new();
        if let Some(snapshot) = self.client.snapshot.as_ref() {
            collect_animation_targets(&snapshot.tree, target, &self.client, &mut node_ids);
        }
        for node_id in node_ids {
            self.reset_node_animation(&node_id);
        }
    }

    fn effective_motion_props_for_node(
        &self,
        node_id: &str,
    ) -> Option<HashMap<String, ResolvedPropValue>> {
        let editable = self.client.resolve_editable_node_id(node_id);
        if let Some(selected) = self.client.selected_node()
            && (selected.id == node_id || editable_node_id(selected) == editable)
        {
            return Some(self.client.effective_props(selected));
        }
        let tree = &self.client.snapshot.as_ref()?.tree;
        let node = tree
            .find_by_id(&editable)
            .or_else(|| find_render_node_by_source(tree, &editable))?;
        Some(self.client.effective_props(node))
    }

    fn current_motion_keyframes_for_node(&self, node_id: &str) -> Option<Vec<AnimationKeyframe>> {
        let props = self.effective_motion_props_for_node(node_id)?;
        if let Some(spec) = AnimationSpec::from_resolved_props(&props)
            && spec.is_custom()
        {
            return Some(spec.keyframes);
        }
        let raw = match props.get("keyframes") {
            Some(ResolvedPropValue::String { value }) => Some(value.as_str()),
            _ => None,
        };
        raw.and_then(|s| parse_keyframes(s).ok())
    }


    fn update_selected_node_keyframes(
        &mut self,
        keyframes: Vec<AnimationKeyframe>,
        selected: Option<usize>,
    ) {
        let Some(selected_node) = self.client.selected_node() else {
            return;
        };
        let edit_id = editable_node_id(selected_node).to_string();
        let ui_id = selected_node.id.clone();
        let encoded = format_keyframes(&keyframes);
        self.client.set_live_node_override(
            &edit_id,
            "keyframes",
            ResolvedPropValue::String {
                value: encoded.clone(),
            },
        );
        if let Some(patch) = self.client.take_throttled_preview_patch() {
            self.backend.send(patch);
        }
        if let Some(index) = selected {
            self.inspector_ui.set_selected_keyframe(&ui_id, index);
            self.inspector_ui.set_selected_keyframe(&edit_id, index);
        }
        self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
            node_id: edit_id,
            prop: "keyframes".to_string(),
            value: LiteralValue::Str(encoded),
        }]);
    }

    fn selected_motion_keyframes(&self) -> Vec<AnimationKeyframe> {
        let Some(selected) = self.client.selected_node() else {
            return default_custom_keyframes();
        };
        let edit_id = editable_node_id(selected);
        self.current_motion_keyframes_for_node(edit_id)
            .unwrap_or_else(default_custom_keyframes)
    }

    fn current_motion_curve_for_node(&self, node_id: &str) -> CubicBezier {
        let Some(props) = self.effective_motion_props_for_node(node_id) else {
            return AnimationEasing::EaseOut.to_bezier();
        };
        if let Some(spec) = AnimationSpec::from_resolved_props(&props) {
            return spec.easing_curve();
        }
        match props.get("easing") {
            Some(ResolvedPropValue::String { value }) => CubicBezier::parse(value)
                .unwrap_or_else(|_| AnimationEasing::EaseOut.to_bezier()),
            Some(ResolvedPropValue::Keyword { value }) => AnimationEasing::from_keyword(value)
                .map(AnimationEasing::to_bezier)
                .unwrap_or_else(|| AnimationEasing::EaseOut.to_bezier()),
            _ => AnimationEasing::EaseOut.to_bezier(),
        }
    }

    fn apply_curve_drag(
        &mut self,
        node_id: &str,
        handle: usize,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
    ) -> CubicBezier {
        let mut curve = self.current_motion_curve_for_node(node_id);
        let (nx, ny) = widgets::curve_graph_value_from_pointer(bounds, position.x, position.y);
        let nx = nx.clamp(0.0, 1.0);
        let ny = ny.clamp(widgets::CURVE_GRAPH_Y_MIN, widgets::CURVE_GRAPH_Y_MAX);
        if handle == 0 {
            curve.x1 = nx;
            curve.y1 = ny;
        } else {
            curve.x2 = nx;
            curve.y2 = ny;
        }
        let curve = CubicBezier::new(curve.x1, curve.y1, curve.x2, curve.y2).unwrap_or(curve);
        self.client.set_live_node_override(
            node_id,
            "easing",
            ResolvedPropValue::String {
                value: curve.encode(),
            },
        );
        if let Some(patch) = self.client.take_throttled_preview_patch() {
            self.backend.send(patch);
        }
        curve
    }
}

fn find_render_node_by_source<'a>(
    node: &'a refinel_core::RenderNode,
    source_id: &str,
) -> Option<&'a refinel_core::RenderNode> {
    if node.source_id.as_deref() == Some(source_id) {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_render_node_by_source(child, source_id) {
            return Some(found);
        }
    }
    None
}

fn collect_animation_targets(
    node: &refinel_core::RenderNode,
    target: &str,
    client: &StudioClientState,
    out: &mut Vec<String>,
) {
    if node.id == target || node.source_id.as_deref() == Some(target) {
        let props = client.effective_props(node);
        if canvas_view::animation_spec_from_props(&props).is_some() {
            out.push(node.id.clone());
        }
    }
    for child in &node.children {
        collect_animation_targets(child, target, client, out);
    }
}

fn inline_text_edit_target_is_valid(
    comparing_variants: bool,
    selected_node_id: Option<&str>,
    node_exists: bool,
    node_id: &str,
) -> bool {
    !comparing_variants && selected_node_id == Some(node_id) && node_exists
}

impl Render for StudioView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_instant)
            .as_secs_f32()
            .min(0.05);
        self.last_frame_instant = now;
        self.motion.begin_frame(dt);

        self.drain_backend_events(window, cx);
        self.sync_selection_transitions(cx);
        self.update_animation_clock(cx);
        let held = self.resolve_option_held(window);
        self.apply_option_held(held);
        self.sync_ticks_paused();
        self.sync_inline_text_edit_state(cx);
        self.step_ui_test(window, cx);

        let (chrome_theme, preview_theme) = self.resolve_themes(window);
        self.last_resolved_is_dark = preview_theme.is_dark;
        self.sync_text_inputs(&chrome_theme, &preview_theme, window, cx);

        let is_comparing = self.client.is_comparing_variants();
        if is_comparing && self.viewport_menu_open {
            self.viewport_menu_open = false;
        }
        let active_viewport_size = (!is_comparing)
            .then(|| self.client.viewport.active_size())
            .flatten();
        let inspector_visible = !is_comparing && self.client.selected_node_id.is_some();
        let popover_visible =
            inspector_visible && self.client.presentation == InspectorPresentation::Popover;
        let chat_docked = self.client.chat_is_docked();
        let inspector_docked = self.client.inspector_is_docked(is_comparing);
        let right_dock_visible = chat_docked || inspector_docked;
        let right_dock_has_tabs = self.client.right_dock_has_tabs(is_comparing);
        let active_right_dock_tab = self.client.active_right_dock_tab(is_comparing);
        let chat_popover_visible =
            self.client.chat_presentation == InspectorPresentation::Popover;

        let vp = window.viewport_size();
        let total_w = f32::from(vp.width).max(320.0);
        let total_h = f32::from(vp.height).max(240.0);
        let layout = InsetWorkspaceLayout::compute(
            total_w,
            0.0,
            if right_dock_visible {
                if chat_docked {
                    chat_panel::CHAT_PANEL_WIDTH
                } else {
                    RefinelPopoverLayout::DEFAULT_WIDTH
                }
            } else {
                0.0
            },
        );
        let right_side_w = layout.right_width;
        let canvas_w = layout.canvas_width;
        let canvas_h = total_h;

        let view_handle = cx.entity();

        // Build Canvas or Comparison workspace
        let main_workspace = if is_comparing {
            let vh_adopt = view_handle.clone();
            let vh_act = view_handle.clone();
            let comp_cbs = ComparisonCallbacks {
                on_adopt_variant: Rc::new(move |vid, _w, cx| {
                    vh_adopt.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::AdoptVariant { variant_id: vid });
                        cx.notify();
                    });
                }),
                on_invoke_variant_action: Rc::new(move |vid, action, args, _w, cx| {
                    vh_act.update(cx, |this, _| {
                        this.backend.send(ClientMessage::InvokeVariantAction {
                            variant_id: vid,
                            action,
                            args,
                        });
                    });
                }),
            };
            comparison::render_comparison_workspace(
                &self.client,
                &chrome_theme,
                &preview_theme,
                &self.fonts,
                &self.canvas_text_inputs,
                &comp_cbs,
            )
        } else if let Some(ref snap) = self.client.snapshot {
            let vh_act = view_handle.clone();
            let vh_sel = view_handle.clone();
            let vh_edit = view_handle.clone();
            let vh_rc = view_handle.clone();
            let vh_drag = view_handle.clone();
            let vh_space = view_handle.clone();

            let active_drop = match &self.active_drag {
                Some(ActivePointerDrag::CanvasReorder {
                    engaged: true,
                    drop_preview: Some(dp),
                    ..
                }) => Some(dp),
                _ => None,
            };

            let active_spacing = match &self.active_drag {
                Some(ActivePointerDrag::CanvasSpacing {
                    node_id,
                    kind,
                    current_value,
                    ..
                }) if self.client.selected_node_id.as_deref() == Some(node_id.as_str()) => {
                    Some((*kind, *current_value))
                }
                _ => None,
            };

            let cbs = CanvasCallbacks {
                on_invoke_action: Rc::new(move |action, args, _w, cx| {
                    vh_act.update(cx, |this, cx| {
                        this.finish_inline_text_edit(cx);
                        this.backend.send(ClientMessage::InvokeAction { action, args });
                    });
                }),
                on_invoke_event: {
                    let vh_evt = view_handle.clone();
                    Rc::new(move |event, source_id, _w, cx| {
                        vh_evt.update(cx, |this, _| {
                            this.backend.send(ClientMessage::InvokeEvent { event, source_id });
                        });
                    })
                },
                on_select_node: Rc::new(move |nid, window, cx| {
                    vh_sel.update(cx, |this, cx| {
                        this.context_menu = None;
                        this.finish_inline_text_edit(cx);
                        window.focus(&this.focus_handle);
                        this.select_node(Some(nid), None, None);
                        this.sync_option_modifier(window, cx);
                        cx.notify();
                    });
                }),
                on_edit_text_node: Rc::new(move |nid, window, cx| {
                    vh_edit.update(cx, |this, cx| {
                        this.begin_inline_text_edit(nid, window, cx);
                    });
                }),
                on_right_click_node: Rc::new(move |nid, pos, _w, cx| {
                    vh_rc.update(cx, |this, cx| {
                        this.finish_inline_text_edit(cx);
                        this.context_menu = Some(ContextMenuState {
                            node_id: nid,
                            position: pos,
                        });
                        cx.notify();
                    });
                }),
                on_start_node_drag: Rc::new(move |nid, pos, _w, cx| {
                    vh_drag.update(cx, |this, _| {
                        this.active_drag = Some(ActivePointerDrag::CanvasReorder {
                            node_id: nid,
                            start_pos: pos,
                            engaged: false,
                            drop_preview: None,
                        });
                    });
                }),
                on_start_spacing_drag: Rc::new(move |nid, kind, cur_val, pos, _w, cx| {
                    vh_space.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::SetDragLock { active: true });
                        this.active_drag = Some(ActivePointerDrag::CanvasSpacing {
                            node_id: nid,
                            kind,
                            start_value: cur_val,
                            start_pos: pos,
                            current_value: cur_val,
                            changed: false,
                        });
                        cx.notify();
                    });
                }),
            };

            let opts = CanvasRenderOptions {
                scope_id: "main",
                allow_editing: true,
                apply_live_overrides: true,
                root_corner_radius: if active_viewport_size.is_some() {
                    viewport::VIEWPORT_FRAME_RADIUS
                } else {
                    0.0
                },
                hovered_node_id: self.hovered_canvas_node.as_deref(),
                hovered_spacing_handle: self.hovered_spacing_handle,
                active_spacing_drag: active_spacing,
                active_drop_preview: active_drop,
                animation_now_ms: Some(self.animation_now_ms),
                animation_starts: Some(&self.animation_node_starts),
                inline_text_edit: self.inline_text_edit.as_ref().map(|edit| {
                    canvas_view::InlineTextEditRender {
                        node_id: edit.node_id.as_str(),
                        input: &edit.input,
                    }
                }),
            };

            let canvas_tree = canvas_view::render_canvas_tree(
                &snap.tree,
                &self.client,
                &preview_theme,
                &chrome_theme,
                &self.fonts,
                &self.canvas_text_inputs,
                Rc::clone(&self.bounds_reg),
                &opts,
                &cbs,
            );
            if let Some((vp_w, vp_h)) = active_viewport_size {
                let stage_layout = ViewportStageLayout::compute(canvas_w, vp_w);
                let active_resize_axis = match &self.active_drag {
                    Some(ActivePointerDrag::ViewportResize { axis, .. }) => Some(*axis),
                    _ => None,
                };
                let vh_resize = view_handle.clone();
                let stage_cbs = ViewportStageCallbacks {
                    on_start_resize: Rc::new(move |axis, pos, centered_x, window, cx| {
                        vh_resize.update(cx, |this, cx| {
                            window.focus(&this.focus_handle);
                            this.viewport_menu_open = false;
                            let (cur_w, cur_h) = this
                                .client
                                .viewport
                                .active_size()
                                .unwrap_or(this.viewport_last_responsive_size);
                            this.active_drag = Some(ActivePointerDrag::ViewportResize {
                                axis,
                                start_pos: pos,
                                start_w: cur_w,
                                start_h: cur_h,
                                centered_x,
                            });
                            cx.notify();
                        });
                    }),
                };
                viewport::render_viewport_stage(
                    canvas_tree,
                    vp_w,
                    vp_h,
                    stage_layout,
                    active_resize_axis,
                    &chrome_theme,
                    &preview_theme,
                    &self.viewport_stage_scroll,
                    &stage_cbs,
                )
            } else {
                canvas_tree
            }
        } else {
            div()
                .w_full()
                .h_full()
                .bg(chrome_theme.canvas_bg)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(lucide_icon(Icon::Wifi, 28.0, chrome_theme.text_secondary))
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(chrome_theme.text_secondary)
                        .child(self.client.connection_state.label()),
                )
                .into_any_element()
        };

        // Floating HUD callbacks
        let hud_cbs = HudCallbacks {
            on_set_edit_mode: {
                let vh = view_handle.clone();
                Rc::new(move |enabled, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.client.is_pinned_edit_mode = enabled;
                        this.sync_option_modifier(window, cx);
                        if !this.client.is_edit_mode() {
                            this.hovered_canvas_node = None;
                            this.hovered_spacing_handle = None;
                        }
                        cx.notify();
                    });
                })
            },
            on_dismiss_comparison: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::DismissVariants);
                        cx.notify();
                    });
                })
            },
            on_undo: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.cancel_pending_debounced_commits();
                        this.backend.send(ClientMessage::Undo);
                        cx.notify();
                    });
                })
            },
            on_redo: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.cancel_pending_debounced_commits();
                        this.backend.send(ClientMessage::Redo);
                        cx.notify();
                    });
                })
            },
            on_cycle_theme: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.color_scheme_pref = this.client.color_scheme_pref.next();
                        this.persist_studio_settings_now();
                        cx.notify();
                    });
                })
            },
            on_toggle_viewport_menu: {
                let vh = view_handle.clone();
                Rc::new(move |window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        if !this.client.is_comparing_variants() {
                            this.viewport_menu_open = !this.viewport_menu_open;
                            if this.viewport_menu_open {
                                this.context_menu = None;
                                this.viewport_menu_scroll
                                    .set_offset(point(px(0.0), px(0.0)));
                            }
                        }
                        cx.notify();
                    });
                })
            },
            on_toggle_mock: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.mock_mode = !this.client.mock_mode;
                        this.backend.send(ClientMessage::SetMockMode {
                            enabled: this.client.mock_mode,
                        });
                        this.persist_studio_settings_now();
                        cx.notify();
                    });
                })
            },
            on_toggle_edit_panel: {
                let vh = view_handle.clone();
                Rc::new(move |window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        if this.client.is_comparing_variants() {
                            cx.notify();
                            return;
                        }
                        let active = this.client.right_dock_tab == RightDockTab::Edit
                            && this.client.inspector_is_docked(false);
                        if active {
                            this.client.edit_panel_open = false;
                            if this.client.chat_is_docked() {
                                this.client.right_dock_tab = RightDockTab::Chat;
                            } else {
                                this.select_node(None, None, None);
                            }
                        } else {
                            this.client.edit_panel_open = true;
                            if this.client.presentation != InspectorPresentation::SidePanel {
                                this.client.presentation = InspectorPresentation::SidePanel;
                                this.popover_offset = (0.0, 0.0);
                                this.studio_state.popover_offset = (0.0, 0.0);
                            }
                            this.client.right_dock_tab = RightDockTab::Edit;
                            this.persist_studio_settings_now();
                            this.schedule_studio_state_save(200);
                        }
                        cx.notify();
                    });
                })
            },
        };

        let hud_el = hud::render_floating_hud(
            &self.client,
            &chrome_theme,
            &mut self.motion,
            canvas_w,
            self.viewport_menu_open,
            &hud_cbs,
        );

        // Inspector callbacks (shared between Floating Popover and Outward Side Panel)
        let insp_cbs = InspectorCallbacks {
            on_toggle_presentation: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.presentation = this.client.presentation.toggle();
                        this.popover_offset = (0.0, 0.0);
                        this.studio_state.popover_offset = (0.0, 0.0);
                        if this.client.presentation == InspectorPresentation::SidePanel {
                            this.client.right_dock_tab = RightDockTab::Edit;
                            this.client.edit_panel_open = true;
                        }
                        this.persist_studio_settings_now();
                        this.schedule_studio_state_save(200);
                        cx.notify();
                    });
                })
            },
            on_start_popover_drag: {
                let vh = view_handle.clone();
                Rc::new(move |pos, _w, cx| {
                    vh.update(cx, |this, _| {
                        this.active_drag = Some(ActivePointerDrag::Popover {
                            start_pos: pos,
                            start_offset: this.popover_offset,
                        });
                    });
                })
            },
            on_select_edit_pane: {
                let vh = view_handle.clone();
                Rc::new(move |pane, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.inspector_ui.edit_pane = pane;
                        this.inspector_ui.font_menu_open_key = None;
                        this.inspector_ui.weight_menu_open_key = None;
                        this.inspector_ui.icon_menu_open_key = None;
                        this.inspector_ui.style_menu_open_key = None;
                        this.close_trigger_target_menu(cx);
                        if pane != EditPane::Element {
                            this.client.edit_panel_open = true;
                            if this.client.presentation != InspectorPresentation::SidePanel {
                                this.client.presentation = InspectorPresentation::SidePanel;
                                this.popover_offset = (0.0, 0.0);
                                this.studio_state.popover_offset = (0.0, 0.0);
                            }
                            this.client.right_dock_tab = RightDockTab::Edit;
                            this.persist_studio_settings_now();
                            this.schedule_studio_state_save(200);
                        }
                        this.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                    });
                })
            },
            on_edit_style: {
                let vh = view_handle.clone();
                Rc::new(move |style_name, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.inspector_ui.edit_pane = EditPane::Style;
                        this.inspector_ui.selected_style = Some(style_name);
                        this.inspector_ui.style_menu_open_key = None;
                        this.style_search_draft.clear();
                        this.style_search_query.clear();
                        this.style_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                        this.close_trigger_target_menu(cx);
                        this.client.edit_panel_open = true;
                        if this.client.presentation != InspectorPresentation::SidePanel {
                            this.client.presentation = InspectorPresentation::SidePanel;
                            this.popover_offset = (0.0, 0.0);
                            this.studio_state.popover_offset = (0.0, 0.0);
                        }
                        this.client.right_dock_tab = RightDockTab::Edit;
                        this.persist_studio_settings_now();
                        this.schedule_studio_state_save(200);
                        this.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                    });
                })
            },
            on_select_style: {
                let vh = view_handle.clone();
                Rc::new(move |style_name, _window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.selected_style = Some(style_name);
                        cx.notify();
                    });
                })
            },
            on_select_theme_color_mode: {
                let vh = view_handle.clone();
                Rc::new(move |is_dark, _window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.theme_color_is_dark = Some(is_dark);
                        cx.notify();
                    });
                })
            },
            on_toggle_weight_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, _window, cx| {
                    vh.update(cx, |this, cx| {
                        if this.inspector_ui.weight_menu_open_key.as_deref()
                            == Some(key.as_str())
                        {
                            this.inspector_ui.weight_menu_open_key = None;
                        } else {
                            this.inspector_ui.weight_menu_open_key = Some(key);
                        }
                        cx.notify();
                    });
                })
            },
            on_set_weight_custom: {
                let vh = view_handle.clone();
                Rc::new(move |key, custom, _window, cx| {
                    vh.update(cx, |this, cx| {
                        if custom {
                            this.inspector_ui.weight_custom_keys.insert(key);
                        } else {
                            this.inspector_ui.weight_custom_keys.remove(&key);
                        }
                        cx.notify();
                    });
                })
            },
            on_select_category: {
                let vh = view_handle.clone();
                Rc::new(move |cat, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.inspector_ui.set_category(cat);
                        this.style_search_draft.clear();
                        this.style_search_query.clear();
                        this.style_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                        this.close_trigger_target_menu(cx);
                        this.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                    });
                })
            },
            on_toggle_font_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, _w, cx| {
                    vh.update(cx, |this, cx| {
                        if this.inspector_ui.font_menu_open_key.as_deref() == Some(key.as_str()) {
                            this.inspector_ui.font_menu_open_key = None;
                        } else {
                            this.inspector_ui.font_menu_open_key = Some(key);
                        }
                        this.inspector_ui
                            .font_drawer_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                    });
                })
            },
            on_open_font_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, _w, cx| {
                    vh.update(cx, |this, cx| {
                        if this.inspector_ui.font_menu_open_key.as_deref() != Some(key.as_str()) {
                            this.inspector_ui.font_menu_open_key = Some(key);
                            this.inspector_ui
                                .font_drawer_scroll
                                .set_offset(point(px(0.0), px(0.0)));
                            cx.notify();
                        }
                    });
                })
            },
            on_toggle_icon_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.toggle_icon_menu(&key);
                        if this.inspector_ui.icon_menu_open_key.as_deref() == Some(key.as_str()) {
                            let handle = this.icon_search_input.read(cx).focus_handle(cx);
                            window.focus(&handle);
                        } else {
                            this.icon_search_draft.clear();
                            this.icon_search_query.clear();
                            this.icon_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                        }
                        cx.notify();
                    });
                })
            },
            on_toggle_style_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.toggle_style_menu(&key);
                        if this.inspector_ui.style_menu_open_key.as_deref() == Some(key.as_str()) {
                            let handle = this.style_search_input.read(cx).focus_handle(cx);
                            window.focus(&handle);
                        } else {
                            this.style_search_draft.clear();
                            this.style_search_query.clear();
                            this.style_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                        }
                        cx.notify();
                    });
                })
            },
            on_toggle_trigger_target_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.toggle_trigger_target_menu(&key);
                        if this.inspector_ui.trigger_target_menu_open_key.as_deref()
                            == Some(key.as_str())
                        {
                            let handle =
                                this.trigger_target_search_input.read(cx).focus_handle(cx);
                            window.focus(&handle);
                        } else {
                            this.clear_trigger_target_search(cx);
                        }
                        cx.notify();
                    });
                })
            },
            on_pick_icon: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, prop, icon_name, key, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.set_live_node_override(
                            &node_id,
                            &prop,
                            ResolvedPropValue::Icon {
                                name: icon_name.clone(),
                            },
                        );
                        if let Some(patch) = this.client.take_throttled_preview_patch() {
                            this.backend.send(patch);
                        }
                        this.send_commit_ops(vec![RewriteOp::SetNodePropIcon {
                            node_id,
                            prop,
                            icon_ref: format!(":icon/{icon_name}"),
                        }]);
                        this.inspector_ui.icon_menu_open_key = None;
                        this.inspector_ui
                            .icon_drawer_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                        this.icon_search_draft.clear();
                        this.icon_search_query.clear();
                        this.icon_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                        let _ = key;
                        window.focus(&this.focus_handle);
                        cx.notify();
                    });
                })
            },
            on_pick_custom_font: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, prop, font_name, key, window, cx| {
                    vh.update(cx, |this, cx| {
                        let input_key = format!("font_custom:{key}");
                        this.client.cancel_debounced_commit(&input_key);
                        this.client.set_live_node_override(
                            &node_id,
                            &prop,
                            ResolvedPropValue::String {
                                value: font_name.clone(),
                            },
                        );
                        this.inspector_drafts
                            .insert(input_key.clone(), font_name.clone());
                        if let Some(entity) = this.inspector_inputs.get(&input_key).cloned() {
                            entity.update(cx, |inp, cx| inp.set_text(font_name.clone(), cx));
                        }
                        this.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                            node_id,
                            prop,
                            value: LiteralValue::Str(font_name),
                        }]);
                        this.inspector_ui.font_menu_open_key = None;
                        this.inspector_ui
                            .font_drawer_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                        window.focus(&this.focus_handle);
                        cx.notify();
                    });
                })
            },
            on_toggle_color_picker: {
                let vh = view_handle.clone();
                Rc::new(move |pk, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.toggle_color_picker(&pk);
                        cx.notify();
                    });
                })
            },
            on_commit_ops: {
                let vh = view_handle.clone();
                Rc::new(move |ops, window, cx| {
                    vh.update(cx, |this, cx| {
                        let touches_font = ops.iter().any(|op| {
                            matches!(
                                op,
                                RewriteOp::SetNodePropLiteral { prop, .. }
                                    | RewriteOp::RemoveNodeProp { prop, .. }
                                    if prop == "font"
                            )
                        });
                        if touches_font {
                            this.inspector_ui.font_menu_open_key = None;
                            this.inspector_ui
                                .font_drawer_scroll
                                .set_offset(point(px(0.0), px(0.0)));
                            window.focus(&this.focus_handle);
                        }
                        this.send_commit_ops(ops);
                        cx.notify();
                    });
                })
            },
            on_start_slider_drag: {
                let vh = view_handle.clone();
                Rc::new(move |target, bounds, ev, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::SetDragLock { active: true });
                        if let SliderTarget::MotionKeyframe { node_id, .. } = &target {
                            this.reset_node_animation(node_id);
                        }
                        let val = this.apply_slider_drag(&target, bounds, ev.position.x);
                        this.active_drag = Some(ActivePointerDrag::Slider {
                            target,
                            bounds,
                            last_value: val,
                        });
                        cx.notify();
                    });
                })
            },
            on_start_hsv_sv_drag: {
                let vh = view_handle.clone();
                Rc::new(move |target, bounds, ev, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::SetDragLock { active: true });
                        let pk = match &target {
                            ColorTarget::LiteralNodeProp { picker_key, .. }
                            | ColorTarget::TokenColor { picker_key, .. } => picker_key.as_str(),
                        };
                        let (h, _, _) = *this.inspector_ui.hsv_cache.get(pk).unwrap_or(&(0.6, 0.7, 0.9));
                        let s = ((f32::from(ev.position.x) - f32::from(bounds.origin.x))
                            / f32::from(bounds.size.width).max(1.0))
                        .clamp(0.0, 1.0);
                        let v = (1.0
                            - (f32::from(ev.position.y) - f32::from(bounds.origin.y))
                                / f32::from(bounds.size.height).max(1.0))
                        .clamp(0.0, 1.0);
                        let hex = this.apply_hsv_update(&target, (h, s, v));
                        this.active_drag = Some(ActivePointerDrag::HsvSv {
                            target,
                            bounds,
                            last_hex: hex,
                        });
                        cx.notify();
                    });
                })
            },
            on_start_hsv_hue_drag: {
                let vh = view_handle.clone();
                Rc::new(move |target, bounds, ev, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::SetDragLock { active: true });
                        let pk = match &target {
                            ColorTarget::LiteralNodeProp { picker_key, .. }
                            | ColorTarget::TokenColor { picker_key, .. } => picker_key.as_str(),
                        };
                        let (_, s, v) = *this.inspector_ui.hsv_cache.get(pk).unwrap_or(&(0.6, 0.7, 0.9));
                        let h = ((f32::from(ev.position.x) - f32::from(bounds.origin.x))
                            / f32::from(bounds.size.width).max(1.0))
                        .clamp(0.0, 0.9999);
                        let hex = this.apply_hsv_update(&target, (h, s, v));
                        this.active_drag = Some(ActivePointerDrag::HsvHue {
                            target,
                            bounds,
                            last_hex: hex,
                        });
                        cx.notify();
                    });
                })
            },
            on_start_curve_drag: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, handle, bounds, ev, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::SetDragLock { active: true });
                        this.reset_node_animation(&node_id);
                        let curve = this.apply_curve_drag(&node_id, handle, bounds, ev.position);
                        this.active_drag = Some(ActivePointerDrag::MotionCurve {
                            node_id,
                            bounds,
                            handle,
                            last_curve: curve,
                        });
                        cx.notify();
                    });
                })
            },
            on_replay_animation: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.replay_node_animation(&node_id);
                        cx.notify();
                    });
                })
            },
            on_toggle_animation_pause: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        if this.animation_paused {
                            this.resume_animation();
                        } else {
                            this.pause_animation();
                        }
                        cx.notify();
                    });
                })
            },
            on_motion_select_keyframe: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, index, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.set_selected_keyframe(&node_id, index);
                        if let Some(sel) = this.client.selected_node() {
                            this.inspector_ui.set_selected_keyframe(&sel.id, index);
                        }
                        cx.notify();
                    });
                })
            },
            on_motion_update_keyframes: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, keyframes, selected, _w, cx| {
                    vh.update(cx, |this, cx| {
                        let encoded = format_keyframes(&keyframes);
                        this.client.set_live_node_override(
                            &node_id,
                            "keyframes",
                            ResolvedPropValue::String {
                                value: encoded.clone(),
                            },
                        );
                        if let Some(patch) = this.client.take_throttled_preview_patch() {
                            this.backend.send(patch);
                        }
                        if let Some(index) = selected {
                            this.inspector_ui.set_selected_keyframe(&node_id, index);
                            if let Some(sel) = this.client.selected_node() {
                                this.inspector_ui.set_selected_keyframe(&sel.id, index);
                            }
                        }
                        this.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                            node_id,
                            prop: "keyframes".to_string(),
                            value: LiteralValue::Str(encoded),
                        }]);
                        cx.notify();
                    });
                })
            },
            on_send_node_ai: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, prompt, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.submit_node_ai_prompt(node_id, prompt, cx);
                    });
                })
            },
            on_cancel_node_ai: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.cancel_node_ai();
                        cx.notify();
                    });
                })
            },
            on_clear_node_ai: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.clear_node_ai();
                        if !this.client.node_ai.busy {
                            this.client.node_ai = NodeAiSnapshot::default();
                        }
                        cx.notify();
                    });
                })
            },
            on_open_ai_settings: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        if this.client.chat_presentation == InspectorPresentation::SidePanel {
                            this.open_chat_docked();
                        }
                        this.client.ai_settings_open = true;
                        this.client.right_dock_tab = RightDockTab::Chat;
                        this.ai_config_draft = this.client.ai_config.clone();
                        this.pending_secret_update = SecretUpdate::Unchanged;
                        this.clear_api_key_draft_input(cx);
                        this.push_ai_draft_to_inputs(cx);
                        this.persist_studio_settings_now();
                        this.request_fetch_ai_models(false, cx);
                        cx.notify();
                    });
                })
            },
        };

        let insp_inputs = InspectorInputs {
            entities: &self.inspector_inputs,
            drafts: &self.inspector_drafts,
            node_ai_input: &self.node_ai_input,
            node_ai_draft: &self.node_ai_draft,
            icon_search_input: &self.icon_search_input,
            icon_search_query: &self.icon_search_query,
            style_search_input: &self.style_search_input,
            style_search_query: &self.style_search_query,
            trigger_target_search_input: &self.trigger_target_search_input,
            trigger_target_search_query: &self.trigger_target_search_query,
        };

        // Build Canvas Column (inset inside fixed window size alongside any docked side panels)
        let ws_origin_track = Rc::clone(&self.workspace_origin);
        let mut canvas_col = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(chrome_theme.canvas_bg)
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.context_menu = None;
                    this.viewport_menu_open = false;
                    this.inspector_ui.font_menu_open_key = None;
                    this.inspector_ui.style_menu_open_key = None;
                    this.style_search_draft.clear();
                    this.style_search_query.clear();
                    this.style_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                    this.close_trigger_target_menu(cx);
                    this.finish_inline_text_edit(cx);
                    window.focus(&this.focus_handle);
                    cx.notify();
                }),
            )
            .child(
                gpui::canvas(
                    move |bounds, _, _| {
                        *ws_origin_track.borrow_mut() =
                            (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(main_workspace)
            // Floating HUD pinned cleanly at top-right of canvas
            .child(
                div()
                    .absolute()
                    .top(px(12.0))
                    .right(px(12.0))
                    .child(hud_el),
            );

        // Floating Responsive Viewport Control Bar (shown only while a device/custom size is active)
        if let Some((vp_w, _)) = active_viewport_size {
            let stage_layout = ViewportStageLayout::compute(canvas_w, vp_w);
            let vh_menu = view_handle.clone();
            let vh_rot = view_handle.clone();
            let vh_reset = view_handle.clone();
            let tb_cbs = ViewportToolbarCallbacks {
                on_toggle_menu: Rc::new(move |window, cx| {
                    vh_menu.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.viewport_menu_open = !this.viewport_menu_open;
                        if this.viewport_menu_open {
                            this.context_menu = None;
                            this.viewport_menu_scroll
                                .set_offset(point(px(0.0), px(0.0)));
                        }
                        cx.notify();
                    });
                }),
                on_rotate: Rc::new(move |window, cx| {
                    vh_rot.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        let next = this.client.viewport.rotated();
                        this.set_viewport_config(next, cx);
                        cx.notify();
                    });
                }),
                on_reset_full: Rc::new(move |window, cx| {
                    vh_reset.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.viewport_menu_open = false;
                        this.set_viewport_config(ViewportConfig::Full, cx);
                        cx.notify();
                    });
                }),
            };
            let toolbar_el = viewport::render_viewport_toolbar(
                &self.client.viewport,
                stage_layout,
                self.viewport_menu_open,
                &self.viewport_width_input,
                &self.viewport_height_input,
                &chrome_theme,
                &tb_cbs,
            );
            let top_y = if stage_layout.toolbar_on_second_row {
                54.0
            } else {
                12.0
            };
            canvas_col = canvas_col.child(
                div()
                    .absolute()
                    .top(px(top_y))
                    .left(px(12.0))
                    .child(toolbar_el),
            );
        }

        // Floating Inspector Popover (default non-shrinking presentation)
        if popover_visible {
            let (ws_ox, ws_oy) = *self.workspace_origin.borrow();
            let anchor_rect = self
                .client
                .selected_node_id
                .as_deref()
                .and_then(|id| {
                    let reg = self.bounds_reg.borrow();
                    let g = reg.nodes.get(id)?;
                    Some(LayoutRect::from_gpui_bounds(g.bounds, ws_ox, ws_oy))
                });
            let (pop_w, pop_h) = RefinelPopoverLayout::popover_size(
                canvas_w,
                canvas_h,
                RefinelPopoverLayout::DEFAULT_WIDTH,
                RefinelPopoverLayout::DEFAULT_MAX_HEIGHT,
                RefinelPopoverLayout::DEFAULT_MARGIN,
                Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
            );
            let placed = RefinelPopoverLayout::placement(
                anchor_rect,
                canvas_w,
                canvas_h,
                pop_w,
                pop_h,
                self.popover_offset,
                RefinelPopoverLayout::DEFAULT_SPACING,
                RefinelPopoverLayout::DEFAULT_MARGIN,
                Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
            );
            let popover_el = inspector::render_inspector(
                &self.client,
                &mut self.inspector_ui,
                &chrome_theme,
                preview_theme.is_dark,
                &self.fonts,
                &mut self.motion,
                self.animation_paused,
                InspectorPresentation::Popover,
                placed.width,
                &self.inspector_scroll,
                &insp_inputs,
                &insp_cbs,
            );
            canvas_col = canvas_col.child(
                div()
                    .absolute()
                    .left(px(placed.origin_x))
                    .top(px(placed.origin_y))
                    .w(px(placed.width))
                    .h(px(placed.height))
                    .child(popover_el),
            );
        }

        // In-App AI Chat Panel: draggable floating Popover OR right-docked tabbed Side Panel
        let mut chat_dock_el: Option<gpui::AnyElement> = None;
        if chat_popover_visible || active_right_dock_tab == Some(RightDockTab::Chat) {
            let chat_w = if chat_popover_visible {
                chat_panel::CHAT_PANEL_WIDTH.min((canvas_w - 24.0).max(220.0))
            } else {
                right_side_w
            };
            let chat_h = (canvas_h - 66.0).clamp(280.0, 560.0);
            let chat_cbs = ChatPanelCallbacks {
                on_toggle_presentation: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            if this.client.chat_presentation == InspectorPresentation::Popover {
                                this.open_chat_docked();
                            } else {
                                this.client.chat_presentation = InspectorPresentation::Popover;
                                this.chat_popover_offset = (0.0, 0.0);
                                this.studio_state.chat_popover_offset = (0.0, 0.0);
                                if this.client.right_dock_tab == RightDockTab::Chat {
                                    this.client.right_dock_tab = RightDockTab::Edit;
                                }
                                this.persist_studio_settings_now();
                                this.schedule_studio_state_save(200);
                            }
                            cx.notify();
                        });
                    })
                },
                on_start_popover_drag: {
                    let vh = view_handle.clone();
                    Rc::new(move |pos, _w, cx| {
                        vh.update(cx, |this, _| {
                            this.active_drag = Some(ActivePointerDrag::ChatPopover {
                                start_pos: pos,
                                start_offset: this.chat_popover_offset,
                            });
                        });
                    })
                },
                on_clear: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.backend.clear_chat();
                            this.client.chat_messages.clear();
                            this.client.chat_streaming_text.clear();
                            this.client.chat_active_tools.clear();
                            this.client.chat_tool_logs_expanded.clear();
                            this.client.chat_session_active = false;
                            this.client.chat_busy = false;
                            this.chat_scroll.set_offset(point(px(0.0), px(0.0)));
                            cx.notify();
                        });
                    })
                },
                on_cancel: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.backend.cancel_chat();
                            cx.notify();
                        });
                    })
                },
                on_send_prompt: {
                    let vh = view_handle.clone();
                    Rc::new(move |prompt, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.submit_chat_prompt(prompt, cx);
                        });
                    })
                },
                on_toggle_settings: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            let opening = !this.client.ai_settings_open;
                            if !opening {
                                this.flush_pending_ai_settings_save(cx);
                                this.clear_api_key_draft_input(cx);
                            }
                            this.client.ai_settings_open = opening;
                            if opening {
                                this.ai_config_draft = this.client.ai_config.clone();
                                this.pending_secret_update = SecretUpdate::Unchanged;
                                this.clear_api_key_draft_input(cx);
                                this.push_ai_draft_to_inputs(cx);
                                this.request_fetch_ai_models(false, cx);
                            }
                            cx.notify();
                        });
                    })
                },
                on_select_backend: {
                    let vh = view_handle.clone();
                    Rc::new(move |kind, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_config_draft.backend = kind;
                            this.push_ai_draft_to_inputs(cx);
                            this.persist_ai_settings_now(cx);
                            this.request_fetch_ai_models(false, cx);
                            cx.notify();
                        });
                    })
                },
                on_select_cli_preset: {
                    let vh = view_handle.clone();
                    Rc::new(move |preset, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_config_draft.sync_active_profiles();
                            this.ai_config_draft.apply_cli_preset(preset);
                            this.push_ai_draft_to_inputs(cx);
                            this.persist_ai_settings_now(cx);
                            this.request_fetch_ai_models(false, cx);
                            cx.notify();
                        });
                    })
                },
                on_select_model_preset: {
                    let vh = view_handle.clone();
                    Rc::new(move |model, _w, cx| {
                        vh.update(cx, |this, cx| {
                            let cur_effort = this.ai_config_draft.active_effort().trim().to_string();
                            if !cur_effort.is_empty()
                                && let Some(entry) = this
                                    .client
                                    .available_models
                                    .iter()
                                    .find(|m| m.id.eq_ignore_ascii_case(model.trim()))
                                && !entry.efforts.is_empty()
                                && !entry
                                    .efforts
                                    .iter()
                                    .any(|e| e.eq_ignore_ascii_case(&cur_effort))
                            {
                                this.ai_config_draft.set_active_effort(String::new());
                            }
                            this.ai_config_draft.set_active_model(model);
                            this.push_ai_draft_to_inputs(cx);
                            this.persist_ai_settings_now(cx);
                            cx.notify();
                        });
                    })
                },
                on_select_effort: {
                    let vh = view_handle.clone();
                    Rc::new(move |effort, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_config_draft.set_active_effort(effort);
                            this.persist_ai_settings_now(cx);
                            cx.notify();
                        });
                    })
                },
                on_refresh_models: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            let _ = this.flush_pending_ai_settings_save_without_fetch(cx);
                            this.clear_api_key_draft_input(cx);
                            this.request_fetch_ai_models(true, cx);
                        });
                    })
                },
                on_toggle_key_visibility: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_key_visible = !this.ai_key_visible;
                            cx.notify();
                        });
                    })
                },
                on_clear_api_key: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.clear_api_key_draft_input(cx);
                            this.pending_secret_update = SecretUpdate::Clear;
                            this.persist_ai_settings_now(cx);
                            cx.notify();
                        });
                    })
                },
                on_toggle_advanced_settings: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_advanced_settings_open = !this.ai_advanced_settings_open;
                            this.persist_studio_settings_now();
                            cx.notify();
                        });
                    })
                },
                on_toggle_tool_log: {
                    let vh = view_handle.clone();
                    Rc::new(move |message_id, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.client.toggle_chat_tool_log(message_id);
                            cx.notify();
                        });
                    })
                },
            };
            let chat_inputs = ChatPanelInputs {
                chat_input: &self.chat_input,
                cli_command: &self.ai_cli_cmd_input,
                cli_resume: &self.ai_cli_resume_input,
                model: &self.ai_model_input,
                api_key: &self.ai_api_key_input,
                api_base_url: &self.ai_base_url_input,
            };
            let chat_el = chat_panel::render_chat_panel(
                &self.client,
                &self.ai_config_draft,
                !self.ai_api_key_draft.trim().is_empty(),
                self.ai_key_visible,
                self.ai_advanced_settings_open,
                &chrome_theme,
                &self.fonts,
                &mut self.motion,
                self.client.chat_presentation,
                chat_w,
                &chat_inputs,
                &self.chat_scroll,
                &self.ai_settings_scroll,
                chat_h,
                !self.chat_draft.trim().is_empty(),
                self.chat_draft.clone(),
                &chat_cbs,
            );
            if chat_popover_visible {
                let (chat_x, chat_y) = chat_panel::clamp_chat_popover_origin(
                    canvas_w,
                    canvas_h,
                    chat_w,
                    chat_h,
                    self.chat_popover_offset,
                );
                canvas_col = canvas_col.child(
                    div()
                        .absolute()
                        .left(px(chat_x))
                        .top(px(chat_y))
                        .w(px(chat_w))
                        .h(px(chat_h))
                        .child(chat_el),
                );
            } else {
                chat_dock_el = Some(chat_el);
            }
        }

        // Floating Device Size Switcher Menu anchored below top-right HUD (above popovers)
        if self.viewport_menu_open && !is_comparing {
            let vh_pick = view_handle.clone();
            let menu_cbs = ViewportMenuCallbacks {
                on_select_config: Rc::new(move |cfg, window, cx| {
                    vh_pick.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.viewport_menu_open = false;
                        this.set_viewport_config(cfg, cx);
                        cx.notify();
                    });
                }),
            };
            let menu_el = viewport::render_viewport_menu(
                &self.client.viewport,
                self.viewport_last_responsive_size,
                (canvas_h - 68.0).max(200.0),
                self.fonts.mono(),
                &chrome_theme,
                &self.viewport_menu_scroll,
                &menu_cbs,
            );
            canvas_col = canvas_col.child(
                div()
                    .absolute()
                    .top(px(54.0))
                    .right(px(12.0))
                    .child(menu_el),
            );
        }

        // Right-Click Context Menu (`この要素を編集`)
        if let Some(ref menu) = self.context_menu {
            let (canvas_origin_x, _) = *self.workspace_origin.borrow();
            canvas_col = canvas_col.child(self.render_context_menu(
                menu,
                &chrome_theme,
                canvas_origin_x,
                canvas_w,
                canvas_h,
                cx,
            ));
        }

        // Toast Pill at bottom-center of canvas
        if let Some(ref toast) = self.client.toast {
            canvas_col = canvas_col.child(
                div()
                    .absolute()
                    .bottom(px(16.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded_full()
                            .bg(chrome_theme.hud_surface)
                            .shadow(chrome_theme.hud_shadows())
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(chrome_theme.text_primary)
                            .child(toast.message.clone()),
                    ),
            );
        }

        // Root Row: Canvas Column + Optional Right-Hand Tabbed Dock
        let mut root = div()
            .id("refinel_studio_root")
            .key_context("StudioRoot")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_row()
            .w_full()
            .h_full()
            .font_family(ui_font_family())
            .bg(chrome_theme.canvas_bg)
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_mouse_move(cx.listener(Self::on_root_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_action(cx.listener(Self::action_toggle_edit_mode))
            .on_action(cx.listener(Self::action_undo))
            .on_action(cx.listener(Self::action_redo))
            .on_action(cx.listener(Self::action_escape))
            .on_action(cx.listener(Self::action_quit))
            .on_action(cx.listener(Self::action_restart));

        root = root.child(canvas_col);

        if right_dock_visible {
            let mut dock = div()
                .id("refinel_right_dock")
                .flex()
                .flex_col()
                .w(px(right_side_w))
                .h_full()
                .flex_shrink_0()
                .bg(chrome_theme.side_panel_surface)
                .shadow(chrome_theme.side_panel_shadows())
                .overflow_hidden();
            if right_dock_has_tabs {
                let vh_tab = view_handle.clone();
                let active_idx = usize::from(active_right_dock_tab == Some(RightDockTab::Chat));
                let tabs_w = (right_side_w - 24.0).max(120.0);
                dock = dock.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .pt(px(10.0))
                        .pb(px(6.0))
                        .child(widgets::icon_segmented_control(
                            "right_dock_tabs",
                            "right_dock_tab",
                            &[(Icon::Edit, "編集"), (Icon::Sparkles, "AI")],
                            active_idx,
                            tabs_w,
                            34.0,
                            11.0,
                            widgets::SegmentStyle::Accent,
                            &chrome_theme,
                            &mut self.motion,
                            move |idx, window, cx| {
                                let tab = if idx == 0 {
                                    RightDockTab::Edit
                                } else {
                                    RightDockTab::Chat
                                };
                                vh_tab.update(cx, |this, cx| {
                                    window.focus(&this.focus_handle);
                                    this.set_right_dock_tab(tab);
                                    cx.notify();
                                });
                            },
                        )),
                );
            }
            match active_right_dock_tab {
                Some(RightDockTab::Edit) => {
                    let side_el = inspector::render_inspector(
                        &self.client,
                        &mut self.inspector_ui,
                        &chrome_theme,
                        preview_theme.is_dark,
                        &self.fonts,
                        &mut self.motion,
                        self.animation_paused,
                        InspectorPresentation::SidePanel,
                        right_side_w,
                        &self.inspector_scroll,
                        &insp_inputs,
                        &insp_cbs,
                    );
                    dock = dock.child(side_el);
                }
                Some(RightDockTab::Chat) => {
                    if let Some(chat_el) = chat_dock_el {
                        dock = dock.child(chat_el);
                    }
                }
                None => {}
            }
            root = root.child(dock);
        }

        let has_live_animations = if self.animation_paused {
            false
        } else {
            self.client
                .snapshot
                .as_ref()
                .is_some_and(|snap| {
                    let mut stack = vec![&snap.tree];
                    let mut active = false;
                    while let Some(node) = stack.pop() {
                        let props = self.client.effective_props(node);
                        if let Some(spec) = canvas_view::animation_spec_from_props(&props) {
                            let triggered = props.contains_key("animate-on");
                            let start = match self.animation_node_starts.get(&node.id).copied() {
                                Some(start) => start,
                                None if triggered => {
                                    for child in &node.children {
                                        stack.push(child);
                                    }
                                    continue;
                                }
                                None => self.animation_now_ms,
                            };
                            let elapsed = (self.animation_now_ms - start).max(0.0) as f32;
                            if !spec.evaluate(elapsed).finished {
                                active = true;
                                break;
                            }
                        }
                        for child in &node.children {
                            stack.push(child);
                        }
                    }
                    active
                })
        };
        // Request next animation frame only while springs or canvas animations are active (0% idle CPU!)
        if self.motion.should_repaint() || has_live_animations {
            window.request_animation_frame();
        }

        root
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
