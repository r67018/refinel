use crate::backend::{
    BackendEvent, InspectorPresentation, StudioBackend, StudioClientState, StudioLaunchMode,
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
    self, ColorTarget, InspectorCallbacks, InspectorCategory, InspectorInputs, InspectorUiState,
    SliderTarget,
};
use crate::layout::{RefinelPopoverLayout, LayoutRect};
use crate::motion::MotionStore;
use crate::text_input::{
    StudioTextInput, TextHorizontalAlign, TextInputEvent, TextInputStyle, bind_text_input_keys,
};
use crate::theme::{self, ColorSchemePreference, ResolvedTheme};
use crate::ui_test::{TestStep, UiTestDriver};
use crate::widgets;
use refinel_core::ast::LiteralValue;
use refinel_core::{PropProvenance, ResolvedPropValue, RewriteOp, RuntimeValue};
use refinel_server::{AiBackendKind, AiConfig, ChatMessage, ChatRole, CliPreset, ClientMessage};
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

const DEFAULT_WINDOW_WIDTH: f32 = 920.0;
const DEFAULT_WINDOW_HEIGHT: f32 = 620.0;
const MIN_WINDOW_WIDTH: f32 = 360.0;

actions!(
    refinel_studio,
    [
        ToggleEditMode,
        StudioUndo,
        StudioRedo,
        StudioEscape,
        StudioQuit,
    ]
);

/// Launches the cross-platform GPUI Refinel Studio window on the OS main thread.
pub fn run_studio(mode: StudioLaunchMode) -> Result<(), String> {
    Application::new().run(move |cx: &mut App| {
        bind_text_input_keys(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-e", ToggleEditMode, None),
            KeyBinding::new("ctrl-e", ToggleEditMode, None),
            KeyBinding::new("cmd-z", StudioUndo, Some("StudioRoot")),
            KeyBinding::new("ctrl-z", StudioUndo, Some("StudioRoot")),
            KeyBinding::new("cmd-shift-z", StudioRedo, Some("StudioRoot")),
            KeyBinding::new("ctrl-shift-z", StudioRedo, Some("StudioRoot")),
            KeyBinding::new("escape", StudioEscape, None),
            KeyBinding::new("cmd-q", StudioQuit, None),
        ]);
        cx.on_action(|_: &StudioQuit, cx| cx.quit());

        let bounds = Bounds::centered(
            None,
            size(px(DEFAULT_WINDOW_WIDTH), px(DEFAULT_WINDOW_HEIGHT)),
            cx,
        );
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
        if let Err(err) = cx.open_window(options, move |window, cx| {
            window.set_window_title("Refinel Studio");
            cx.new(|cx| StudioView::new(launch_mode, window, cx))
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
    },
    CanvasReorder {
        node_id: String,
        start_pos: Point<Pixels>,
        engaged: bool,
        drop_preview: Option<DropTargetPreview>,
    },
}

pub struct StudioView {
    focus_handle: FocusHandle,
    client: StudioClientState,
    backend: StudioBackend,
    fonts: FontCatalog,
    motion: MotionStore,
    inspector_ui: InspectorUiState,
    bounds_reg: Rc<RefCell<NodeBoundsRegistry>>,
    canvas_text_inputs: HashMap<String, Entity<StudioTextInput>>,
    canvas_input_subs: HashMap<String, Subscription>,
    inspector_inputs: HashMap<String, Entity<StudioTextInput>>,
    inspector_input_subs: HashMap<String, Subscription>,
    inspector_drafts: HashMap<String, String>,
    chat_input: Entity<StudioTextInput>,
    _chat_input_sub: Subscription,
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
    ai_key_visible: bool,
    _focus_lost_sub: Subscription,
    _activation_sub: Subscription,
    _appearance_sub: Subscription,
    chat_draft: String,
    inspector_scroll: ScrollHandle,
    hierarchy_scroll: ScrollHandle,
    chat_scroll: ScrollHandle,
    ai_settings_scroll: ScrollHandle,
    popover_offset: (f32, f32),
    chat_popover_offset: (f32, f32),
    last_selected_node: Option<String>,
    last_selected_property: Option<String>,
    applied_side_panel_extra_w: f32,
    last_synced_theme_pref: Option<ColorSchemePreference>,
    hovered_canvas_node: Option<String>,
    active_drag: Option<ActivePointerDrag>,
    context_menu: Option<ContextMenuState>,
    last_frame_instant: Instant,
    ui_test: Option<UiTestDriver>,
    next_local_chat_id: u64,
}

impl Focusable for StudioView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl StudioView {
    pub fn new(mode: StudioLaunchMode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (ws_url, is_in_process) = match &mode {
            StudioLaunchMode::InProcess { ws_url, .. } => (ws_url.clone(), true),
            StudioLaunchMode::RemoteWs { ws_url } => (ws_url.clone(), false),
        };
        let backend = StudioBackend::start(mode);
        let client = StudioClientState::new(ws_url, is_in_process);
        let fonts = FontCatalog::from_names(cx.text_system().all_font_names());
        let focus_handle = cx.focus_handle();

        let ai_config_draft = client.ai_config.clone();

        let chat_input = cx.new(|cx| {
            StudioTextInput::new(cx, "", "AIにデザイン変更を依頼", TextInputStyle::default())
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
                    cx.notify();
                }
                TextInputEvent::Submitted(_) => {
                    this.save_ai_settings(cx);
                }
                TextInputEvent::Blurred(_) => {}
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
                    cx.notify();
                }
                TextInputEvent::Submitted(_) => {
                    this.save_ai_settings(cx);
                }
                TextInputEvent::Blurred(_) => {}
            });

        let init_model = ai_config_draft.active_model().to_string();
        let ai_model_input = cx.new(|cx| {
            StudioTextInput::new(cx, init_model, "モデル名", TextInputStyle::default())
        });
        let ai_model_sub =
            cx.subscribe(&ai_model_input, |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.ai_config_draft.set_active_model(val.clone());
                    cx.notify();
                }
                TextInputEvent::Submitted(_) => {
                    this.save_ai_settings(cx);
                }
                TextInputEvent::Blurred(_) => {}
            });

        let init_key = ai_config_draft.api_key.clone();
        let ai_api_key_input = cx.new(|cx| {
            StudioTextInput::new(cx, init_key, "APIキーを入力", TextInputStyle::default())
        });
        let ai_api_key_sub =
            cx.subscribe(&ai_api_key_input, |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.ai_config_draft.api_key = val.clone();
                    cx.notify();
                }
                TextInputEvent::Submitted(_) => {
                    this.save_ai_settings(cx);
                }
                TextInputEvent::Blurred(_) => {
                    this.request_fetch_ai_models(false, cx);
                }
            });

        let init_base_url = ai_config_draft.api_base_url.clone();
        let ai_base_url_input = cx.new(|cx| {
            StudioTextInput::new(
                cx,
                init_base_url,
                "https://api.openai.com/v1",
                TextInputStyle::default(),
            )
        });
        let ai_base_url_sub =
            cx.subscribe(&ai_base_url_input, |this, _, ev: &TextInputEvent, cx| match ev {
                TextInputEvent::Changed(val) => {
                    this.ai_config_draft.api_base_url = val.clone();
                    cx.notify();
                }
                TextInputEvent::Submitted(_) => {
                    this.save_ai_settings(cx);
                }
                TextInputEvent::Blurred(_) => {
                    this.request_fetch_ai_models(false, cx);
                }
            });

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
                this.set_option_held_state(false, cx);
            } else {
                if window.focused(cx).is_none() {
                    window.focus(&this.focus_handle);
                }
                this.sync_option_modifier(window, cx);
            }
        });

        // Re-render immediately whenever the OS or native window updates effective appearance
        // (e.g., returning to System mode after Light/Dark override, or live OS theme changes).
        let appearance_sub = cx.observe_window_appearance(window, |_this, _window, cx| {
            cx.notify();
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
                        let mut dirty = view.drain_backend_events(cx);
                        let held = view.resolve_option_held(window);
                        if view.apply_option_held(held) {
                            dirty = true;
                        }
                        let now = Instant::now();
                        let prev_toast = view.client.toast.is_some();
                        view.client.expire_toast_if_needed(now);
                        if prev_toast && view.client.toast.is_none() {
                            dirty = true;
                        }
                        let ready = view.client.poll_ready_debounced_commits(now);
                        for ops in ready {
                            view.backend.send(ClientMessage::CommitEdit { ops });
                            dirty = true;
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

        Self {
            focus_handle,
            client,
            backend,
            fonts,
            motion: MotionStore::new(),
            inspector_ui: InspectorUiState::default(),
            bounds_reg: Rc::new(RefCell::new(NodeBoundsRegistry::default())),
            canvas_text_inputs: HashMap::new(),
            canvas_input_subs: HashMap::new(),
            inspector_inputs: HashMap::new(),
            inspector_input_subs: HashMap::new(),
            inspector_drafts: HashMap::new(),
            chat_input,
            _chat_input_sub: chat_input_sub,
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
            ai_key_visible: false,
            _focus_lost_sub: focus_lost_sub,
            _activation_sub: activation_sub,
            _appearance_sub: appearance_sub,
            chat_draft: String::new(),
            inspector_scroll: ScrollHandle::new(),
            hierarchy_scroll: ScrollHandle::new(),
            chat_scroll: ScrollHandle::new(),
            ai_settings_scroll: ScrollHandle::new(),
            popover_offset: (0.0, 0.0),
            chat_popover_offset: (0.0, 0.0),
            last_selected_node: None,
            last_selected_property: None,
            applied_side_panel_extra_w: 0.0,
            last_synced_theme_pref: None,
            hovered_canvas_node: None,
            active_drag: None,
            context_menu: None,
            last_frame_instant: Instant::now(),
            ui_test,
            next_local_chat_id: 1000,
        }
    }

    fn drain_backend_events(&mut self, cx: &mut Context<Self>) -> bool {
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
                    if let Some(reply) = self.client.apply_server_message(*msg) {
                        self.backend.send(reply);
                    }
                    if is_cfg_sync && !self.client.ai_settings_open {
                        self.ai_config_draft = self.client.ai_config.clone();
                    }
                    if is_models_result {
                        self.maybe_autoselect_fetched_model(cx);
                    }
                }
                BackendEvent::ChatStateUpdated(snap) => {
                    self.client.apply_chat_snapshot(snap);
                }
                BackendEvent::AiConfigUpdated(cfg) => {
                    self.client.ai_config = cfg.clone();
                    if !self.client.ai_settings_open {
                        self.ai_config_draft = cfg;
                    }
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

    fn resolve_theme(&self, window: &Window) -> ResolvedTheme {
        let os_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let is_dark = self.client.color_scheme_pref.is_dark(os_dark);
        ResolvedTheme::for_dark(is_dark)
    }

    fn sync_window_appearance(&mut self, cx: &mut Context<Self>) {
        if self.last_synced_theme_pref != Some(self.client.color_scheme_pref) {
            let pref = self.client.color_scheme_pref;
            self.last_synced_theme_pref = Some(pref);
            cx.foreground_executor()
                .spawn(async move {
                    theme::sync_native_window_appearance(pref);
                })
                .detach();
        }
    }

    fn sync_outward_side_panel_window(
        &mut self,
        window: &mut Window,
        left_chat_panel_visible: bool,
        right_inspector_panel_visible: bool,
    ) {
        let desired_extra = if left_chat_panel_visible {
            chat_panel::CHAT_PANEL_WIDTH
        } else {
            0.0
        } + if right_inspector_panel_visible {
            RefinelPopoverLayout::DEFAULT_WIDTH
        } else {
            0.0
        };
        let delta = desired_extra - self.applied_side_panel_extra_w;
        if delta.abs() <= 0.5 {
            return;
        }
        let vp = window.viewport_size();
        let next_w = (f32::from(vp.width) + delta).max(MIN_WINDOW_WIDTH);
        window.resize(size(px(next_w), vp.height));
        self.applied_side_panel_extra_w = desired_extra;
    }

    fn sync_selection_transitions(&mut self) {
        if self.last_selected_node != self.client.selected_node_id {
            self.last_selected_node = self.client.selected_node_id.clone();
            self.last_selected_property = self.client.selected_property.clone();
            self.popover_offset = (0.0, 0.0);
            let node = self.client.selected_node().cloned();
            self.inspector_ui.on_selection_changed(
                node.as_ref(),
                self.client.selected_property.as_deref(),
            );
            self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
            self.scroll_hierarchy_to_selected();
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

    fn scroll_hierarchy_to_selected(&self) {
        let (Some(sel_id), Some(snap)) = (
            self.client.selected_node_id.as_deref(),
            self.client.snapshot.as_ref(),
        ) else {
            return;
        };
        let mut flat = Vec::new();
        inspector::flatten_nodes(&snap.tree, &mut flat);
        if let Some(idx) = flat.iter().position(|n| n.id == sel_id) {
            self.hierarchy_scroll.scroll_to_item(idx);
        }
    }

    fn select_node(&mut self, node_id: Option<String>, prop: Option<String>, note: Option<String>) {
        let msg = self.client.select_node(node_id, prop, note);
        self.backend.send(msg);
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
        self.backend.send_chat(trimmed);
        cx.notify();
    }

    fn save_ai_settings(&mut self, cx: &mut Context<Self>) {
        let next = self.ai_config_draft.clone();
        self.client.ai_config = next.clone();
        self.client.ai_settings_open = false;
        self.backend.save_ai_config(next);
        cx.notify();
    }

    fn push_ai_draft_to_inputs(&mut self, cx: &mut Context<Self>) {
        let cli_cmd = self.ai_config_draft.cli_command.clone();
        let cli_resume = self.ai_config_draft.cli_resume_command.clone();
        let model = self.ai_config_draft.active_model().to_string();
        let api_key = self.ai_config_draft.api_key.clone();
        let base_url = self.ai_config_draft.api_base_url.clone();

        self.ai_cli_cmd_input
            .update(cx, |inp, cx| inp.set_text(cli_cmd, cx));
        self.ai_cli_resume_input
            .update(cx, |inp, cx| inp.set_text(cli_resume, cx));
        self.ai_model_input
            .update(cx, |inp, cx| inp.set_text(model, cx));
        self.ai_api_key_input
            .update(cx, |inp, cx| inp.set_text(api_key, cx));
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
        }
    }

    fn sync_text_inputs(&mut self, theme: &ResolvedTheme, window: &Window, cx: &mut Context<Self>) {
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
        };
        self.chat_input.update(cx, |inp, _| {
            inp.update_style_and_placeholder("AIにデザイン変更を依頼", chat_style);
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
        let key_val = self.ai_config_draft.api_key.clone();
        let key_ph: String = if !self.ai_config_draft.api_requires_key() {
            "不要".to_string()
        } else if self.ai_config_draft.effective_api_key().is_some() && key_val.trim().is_empty() {
            format!("{} を使用中", self.ai_config_draft.inferred_api_key_env_name())
        } else {
            "APIキーを入力".to_string()
        };
        self.ai_api_key_input.update(cx, |inp, _| {
            inp.sync_external(&key_val, &key_ph, ai_key_style, key_focused);
        });

        let url_focused = self.ai_base_url_input.read(cx).focus_handle(cx).is_focused(window);
        let url_val = self.ai_config_draft.api_base_url.clone();
        self.ai_base_url_input.update(cx, |inp, _| {
            inp.sync_external(
                &url_val,
                "https://api.openai.com/v1",
                ai_mono_style,
                url_focused,
            );
        });

        // 2) Sync canvas `text-field` inputs (main screen + active comparison variants)
        let mut specs = Vec::new();
        if let Some(ref snap) = self.client.snapshot {
            canvas_view::collect_text_field_specs(
                &snap.tree,
                "main",
                &self.client,
                theme,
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
                    theme,
                    &self.fonts,
                    false,
                    &mut specs,
                );
            }
        }

        for spec in specs {
            let key = spec.key;
            let state_name = spec.state_name;
            let variant_id = key
                .strip_prefix("tf:variant:")
                .and_then(|rest| rest.split(':').next())
                .map(ToOwned::to_owned);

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
                let sub = cx.subscribe(&entity, move |this, _e, ev: &TextInputEvent, _cx| {
                    if let TextInputEvent::Changed(next_text) = ev
                        && let Some(ref name) = state_name
                    {
                        if let Some(ref vid) = variant_id {
                            this.backend.send(ClientMessage::SetVariantState {
                                variant_id: vid.clone(),
                                name: name.clone(),
                                value: RuntimeValue::Str(next_text.clone()),
                            });
                        } else {
                            this.backend.send(ClientMessage::SetState {
                                name: name.clone(),
                                value: RuntimeValue::Str(next_text.clone()),
                            });
                        }
                    }
                });
                self.canvas_text_inputs.insert(key.clone(), entity);
                self.canvas_input_subs.insert(key, sub);
            }
        }

        // 3) Sync Inspector inputs for the currently selected node
        let insp_specs = inspector::collect_inspector_input_specs(
            &self.client,
            &self.inspector_ui,
            theme.is_dark,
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
                pad_x: if spec.align_right { 2.0 } else { 9.0 },
                pad_y: if spec.multiline { 5.5 } else { 4.0 },
                align: if spec.align_right {
                    TextHorizontalAlign::Trailing
                } else {
                    TextHorizontalAlign::Leading
                },
                masked: false,
                multiline: spec.multiline,
                max_lines: spec.max_lines,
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

    fn handle_inspector_input_event(
        &mut self,
        key: &str,
        ev: &TextInputEvent,
        cx: &mut Context<Self>,
    ) {
        match ev {
            TextInputEvent::Changed(val) => {
                self.inspector_drafts.insert(key.to_string(), val.clone());
                // Live preview string edits immediately
                if let Some(rest) = key.strip_prefix("str:")
                    && let Some((nid, prop)) = rest.split_once(':')
                {
                    self.client.set_live_node_override(
                        nid,
                        prop,
                        ResolvedPropValue::String { value: val.clone() },
                    );
                    if let Some(patch) = self.client.take_throttled_preview_patch() {
                        self.backend.send(patch);
                    }
                }
                cx.notify();
            }
            TextInputEvent::Submitted(val) | TextInputEvent::Blurred(val) => {
                let is_submit = matches!(ev, TextInputEvent::Submitted(_));
                let trimmed = val.trim().to_string();
                if let Some(rest) = key.strip_prefix("font_custom:")
                    && let Some((nid, prop)) = rest.split_once(':')
                    && !trimmed.is_empty()
                {
                    self.backend.send(ClientMessage::CommitEdit {
                        ops: vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.to_string(),
                            prop: prop.to_string(),
                            value: LiteralValue::Str(trimmed),
                        }],
                    });
                } else if let Some(rest) = key.strip_prefix("num:")
                    && let Some((nid, prop)) = rest.split_once(':')
                    && let Ok(parsed) = trimmed.parse::<f64>()
                {
                    let (lo, hi) = if prop == "size" {
                        (1.0, 240.0)
                    } else {
                        (0.0, 1200.0)
                    };
                    let clamped = parsed.clamp(lo, hi);
                    let lit = if (clamped - clamped.round()).abs() < 1e-6 {
                        LiteralValue::Int(clamped.round() as i64)
                    } else {
                        LiteralValue::Float(clamped)
                    };
                    self.backend.send(ClientMessage::CommitEdit {
                        ops: vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.to_string(),
                            prop: prop.to_string(),
                            value: lit,
                        }],
                    });
                } else if let Some(rest) = key.strip_prefix("str:")
                    && is_submit
                    && let Some((nid, prop)) = rest.split_once(':')
                {
                    self.backend.send(ClientMessage::CommitEdit {
                        ops: vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.to_string(),
                            prop: prop.to_string(),
                            value: LiteralValue::Str(val.clone()),
                        }],
                    });
                } else if let Some(pk) = key.strip_prefix("hex:")
                    && let Some(parsed) = theme::parse_hex_rgba(&trimmed)
                {
                    let norm = theme::rgba_to_hex(parsed);
                    self.commit_hex_for_picker_key(pk, norm);
                } else if is_submit && key == "node_ai" && !trimmed.is_empty() {
                    if let Some(nid) = self.client.selected_node_id.clone() {
                        self.send_ai_handoff(nid, None, trimmed, cx);
                    }
                } else if is_submit
                    && let Some(rest) = key.strip_prefix("prop_ai:")
                    && let Some((nid, prop)) = rest.split_once(':')
                    && !trimmed.is_empty()
                {
                    self.send_ai_handoff(nid.to_string(), Some(prop.to_string()), trimmed, cx);
                }
                cx.notify();
            }
        }
    }

    fn commit_hex_for_picker_key(&mut self, picker_key: &str, hex: String) {
        if let Some(rest) = picker_key.strip_prefix("lit_color:")
            && let Some((nid, prop)) = rest.split_once(':')
        {
            self.backend.send(ClientMessage::CommitEdit {
                ops: vec![RewriteOp::SetNodePropLiteral {
                    node_id: nid.to_string(),
                    prop: prop.to_string(),
                    value: LiteralValue::Str(hex),
                }],
            });
        } else if let Some(rest) = picker_key.strip_prefix("detach_color:")
            && let Some((nid, prop)) = rest.split_once(':')
        {
            self.backend.send(ClientMessage::CommitEdit {
                ops: vec![RewriteOp::SetNodePropLiteral {
                    node_id: nid.to_string(),
                    prop: prop.to_string(),
                    value: LiteralValue::Str(hex),
                }],
            });
        } else if let Some(rest) = picker_key.strip_prefix("tok_color:") {
            let parts: Vec<&str> = rest.splitn(3, ':').collect();
            if parts.len() == 3 {
                let token_name = parts[2];
                let is_dark = matches!(
                    self.client.color_scheme_pref,
                    ColorSchemePreference::Dark
                ) || (self.client.color_scheme_pref == ColorSchemePreference::System
                    && self
                        .client
                        .effective_color_token(token_name)
                        .is_some());
                self.backend.send(ClientMessage::CommitEdit {
                    ops: vec![RewriteOp::UpdateColorToken {
                        name: token_name.to_string(),
                        light: (!is_dark).then(|| hex.clone()),
                        dark: is_dark.then_some(hex),
                    }],
                });
            }
        }
    }

    fn send_ai_handoff(
        &mut self,
        node_id: String,
        prop: Option<String>,
        note: String,
        cx: &mut Context<Self>,
    ) {
        let msg = self
            .client
            .select_node(Some(node_id.clone()), prop.clone(), Some(note.clone()));
        self.backend.send(msg);
        self.client.show_toast("AIへ依頼を送信しました");

        let input_key = match prop {
            Some(p) => format!("prop_ai:{node_id}:{p}"),
            None => "node_ai".to_string(),
        };
        self.inspector_drafts.insert(input_key.clone(), String::new());
        if let Some(ent) = self.inspector_inputs.get(&input_key) {
            ent.update(cx, |inp, cx| inp.set_text("", cx));
        }

        // Execute directly through the built-in AI Chat Engine in both InProcess and RemoteWs modes.
        self.client.chat_open = true;
        self.client.ai_settings_open = false;
        self.submit_chat_prompt(note, cx);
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
        };
        self.backend.send(ClientMessage::CommitEdit { ops });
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
        self.backend.send(ClientMessage::CommitEdit { ops });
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
                    let next_val = (start_value + delta * 0.5).round().clamp(0.0, 64.0);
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
                    self.active_drag = Some(ActivePointerDrag::CanvasSpacing {
                        node_id,
                        kind,
                        start_value,
                        start_pos,
                        current_value: next_val,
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
            }
        }

        // Hover tracking in Edit Mode
        if self.client.is_edit_mode() && !self.client.is_comparing_variants() {
            let hit = self
                .bounds_reg
                .borrow()
                .hit_test_deepest(event.position)
                .map(|g| g.id.clone());
            if hit != self.hovered_canvas_node {
                self.hovered_canvas_node = hit;
                cx.notify();
            }
        } else if self.hovered_canvas_node.is_some() {
            self.hovered_canvas_node = None;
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
            ActivePointerDrag::Popover { .. } | ActivePointerDrag::ChatPopover { .. } => {}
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
                ..
            } => {
                let prop = match kind {
                    SpacingHandleKind::Padding => "padding",
                    SpacingHandleKind::Gap => "gap",
                };
                self.backend.send(ClientMessage::CommitEdit {
                    ops: vec![RewriteOp::SetNodePropLiteral {
                        node_id,
                        prop: prop.to_string(),
                        value: LiteralValue::Int(current_value.round() as i64),
                    }],
                });
                self.backend.send(ClientMessage::SetDragLock { active: false });
            }
            ActivePointerDrag::CanvasReorder {
                node_id,
                engaged,
                drop_preview,
                ..
            } => {
                if engaged && let Some(drop) = drop_preview {
                    self.backend.send(ClientMessage::CommitEdit {
                        ops: vec![RewriteOp::MoveNode {
                            node_id,
                            target_parent_id: drop.target_parent_id,
                            index: drop.index,
                        }],
                    });
                }
            }
        }
        cx.notify();
    }

    fn is_ui_test_active(&self) -> bool {
        self.ui_test.as_ref().is_some_and(UiTestDriver::is_active)
    }

    fn resolve_option_held(&self, window: &Window) -> bool {
        if self.is_ui_test_active() {
            return window.modifiers().alt;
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
            event.modifiers.alt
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

    fn action_escape(&mut self, _: &StudioEscape, _window: &mut Window, cx: &mut Context<Self>) {
        if self.context_menu.is_some() {
            self.context_menu = None;
        } else if self.client.ai_settings_open {
            self.client.ai_settings_open = false;
        } else if self.client.chat_open {
            self.client.chat_open = false;
        } else if self.client.selected_node_id.is_some() {
            self.select_node(None, None, None);
        }
        cx.notify();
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
                    self.backend.send(ClientMessage::CommitEdit { ops });
                    driver.advance();
                }
                TestStep::SetEditMode { enabled } => {
                    self.client.is_pinned_edit_mode = enabled;
                    driver.advance();
                }
                TestStep::SimulateModifiers { alt } => {
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1))
                            .await;
                        theme::dispatch_ui_test_option_modifier(alt);
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::SimulateClickNode { node_id, alt } => {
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
                    count,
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
                TestStep::SetTheme { pref } => {
                    self.client.color_scheme_pref = pref;
                    self.sync_window_appearance(cx);
                    driver.advance();
                }
                TestStep::SetPresentation { presentation } => {
                    if self.client.presentation != presentation {
                        self.client.presentation = presentation;
                        self.popover_offset = (0.0, 0.0);
                    }
                    driver.advance();
                }
                TestStep::SelectNode { node_id } => {
                    self.select_node(node_id, None, None);
                    self.last_selected_node = self.client.selected_node_id.clone();
                    self.last_selected_property = self.client.selected_property.clone();
                    let node = self.client.selected_node().cloned();
                    self.inspector_ui.on_selection_changed(node.as_ref(), None);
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
                                PropProvenance::Token { token_name, .. } => format!(
                                    "tok_color:{}:{}:{}",
                                    node.id, resolved_prop.name, token_name
                                ),
                                _ => format!("lit_color:{}:{}", node.id, resolved_prop.name),
                            },
                            None => format!("lit_color:{}:{}", node.id, prop),
                        };
                        self.inspector_ui.expand_color_picker(picker_key);
                    }
                    driver.advance();
                }
                TestStep::ScrollInspector { offset_y } => {
                    // GPUI ScrollHandle uses negative y offset to scroll down.
                    self.inspector_scroll.set_offset(point(px(0.0), px(-offset_y)));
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
                TestStep::SetChatOpen { open } => {
                    self.client.chat_open = open;
                    driver.advance();
                }
                TestStep::SetAiSettingsOpen { open } => {
                    self.client.ai_settings_open = open;
                    if open {
                        self.client.chat_open = true;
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
                        "cli_command" => Some(self.ai_cli_cmd_input.clone()),
                        "cli_resume" => Some(self.ai_cli_resume_input.clone()),
                        "ai_model" => Some(self.ai_model_input.clone()),
                        "ai_api_key" => Some(self.ai_api_key_input.clone()),
                        "ai_base_url" => Some(self.ai_base_url_input.clone()),
                        other if other.starts_with("tf:") => {
                            self.canvas_text_inputs.get(other).cloned()
                        }
                        other => self.inspector_inputs.get(other).cloned(),
                    };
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
        canvas_w: f32,
        canvas_h: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let menu_w = 188.0_f32;
        let menu_h = 74.0_f32;
        let x = f32::from(menu.position.x).clamp(12.0, (canvas_w - menu_w - 12.0).max(12.0));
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
                            .child(menu.node_id.clone()),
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

impl Render for StudioView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_instant)
            .as_secs_f32()
            .min(0.05);
        self.last_frame_instant = now;
        self.motion.begin_frame(dt);

        self.drain_backend_events(cx);
        self.sync_window_appearance(cx);
        self.sync_selection_transitions();
        let held = self.resolve_option_held(window);
        self.apply_option_held(held);
        self.step_ui_test(window, cx);

        let theme = self.resolve_theme(window);
        self.sync_text_inputs(&theme, window, cx);

        let is_comparing = self.client.is_comparing_variants();
        let inspector_visible = !is_comparing && self.client.selected_node_id.is_some();
        let side_panel_visible =
            inspector_visible && self.client.presentation == InspectorPresentation::SidePanel;
        let popover_visible =
            inspector_visible && self.client.presentation == InspectorPresentation::Popover;
        let chat_side_panel_visible =
            self.client.chat_open && self.client.chat_presentation == InspectorPresentation::SidePanel;
        let chat_popover_visible =
            self.client.chat_open && self.client.chat_presentation == InspectorPresentation::Popover;

        self.sync_outward_side_panel_window(window, chat_side_panel_visible, side_panel_visible);

        let vp = window.viewport_size();
        let total_w = f32::from(vp.width).max(320.0);
        let total_h = f32::from(vp.height).max(240.0);
        let left_side_w = if chat_side_panel_visible {
            chat_panel::CHAT_PANEL_WIDTH
        } else {
            0.0
        };
        let right_side_w = if side_panel_visible {
            RefinelPopoverLayout::DEFAULT_WIDTH
        } else {
            0.0
        };
        let canvas_w = (total_w - left_side_w - right_side_w).max(240.0);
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
                &theme,
                &self.fonts,
                &self.canvas_text_inputs,
                &comp_cbs,
            )
        } else if let Some(ref snap) = self.client.snapshot {
            let vh_act = view_handle.clone();
            let vh_sel = view_handle.clone();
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

            let cbs = CanvasCallbacks {
                on_invoke_action: Rc::new(move |action, args, _w, cx| {
                    vh_act.update(cx, |this, _| {
                        this.backend.send(ClientMessage::InvokeAction { action, args });
                    });
                }),
                on_select_node: Rc::new(move |nid, window, cx| {
                    vh_sel.update(cx, |this, cx| {
                        this.context_menu = None;
                        window.focus(&this.focus_handle);
                        this.select_node(Some(nid), None, None);
                        this.sync_option_modifier(window, cx);
                        cx.notify();
                    });
                }),
                on_right_click_node: Rc::new(move |nid, pos, _w, cx| {
                    vh_rc.update(cx, |this, cx| {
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
                    vh_space.update(cx, |this, _| {
                        this.backend.send(ClientMessage::SetDragLock { active: true });
                        this.active_drag = Some(ActivePointerDrag::CanvasSpacing {
                            node_id: nid,
                            kind,
                            start_value: cur_val,
                            start_pos: pos,
                            current_value: cur_val,
                        });
                    });
                }),
            };

            let opts = CanvasRenderOptions {
                scope_id: "main",
                allow_editing: true,
                apply_live_overrides: true,
                root_corner_radius: 0.0,
                hovered_node_id: self.hovered_canvas_node.as_deref(),
                active_drop_preview: active_drop,
            };

            canvas_view::render_canvas_tree(
                &snap.tree,
                &self.client,
                &theme,
                &self.fonts,
                &self.canvas_text_inputs,
                Rc::clone(&self.bounds_reg),
                &opts,
                &cbs,
            )
        } else {
            div()
                .w_full()
                .h_full()
                .bg(theme.canvas_bg)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(lucide_icon(Icon::Wifi, 28.0, theme.text_secondary))
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(theme.text_secondary)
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
                        this.sync_window_appearance(cx);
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
                        cx.notify();
                    });
                })
            },
            on_toggle_chat: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.chat_open = !this.client.chat_open;
                        cx.notify();
                    });
                })
            },
        };

        let hud_el = hud::render_floating_hud(&self.client, &theme, &mut self.motion, &hud_cbs);

        // Inspector callbacks (shared between Floating Popover and Outward Side Panel)
        let insp_cbs = InspectorCallbacks {
            on_toggle_presentation: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.presentation = this.client.presentation.toggle();
                        this.popover_offset = (0.0, 0.0);
                        cx.notify();
                    });
                })
            },
            on_close: {
                let vh = view_handle.clone();
                Rc::new(move |window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.select_node(None, None, None);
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
            on_select_node: {
                let vh = view_handle.clone();
                Rc::new(move |nid, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.select_node(Some(nid), None, None);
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
                        cx.notify();
                    });
                })
            },
            on_set_token_mode: {
                let vh = view_handle.clone();
                Rc::new(move |key, mode, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.token_modes.insert(key, mode);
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
                Rc::new(move |ops, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::CommitEdit { ops });
                        cx.notify();
                    });
                })
            },
            on_start_slider_drag: {
                let vh = view_handle.clone();
                Rc::new(move |target, bounds, ev, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::SetDragLock { active: true });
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
            on_send_ai_request: {
                let vh = view_handle.clone();
                Rc::new(move |nid, prop, note, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.send_ai_handoff(nid, prop, note, cx);
                        cx.notify();
                    });
                })
            },
        };

        let insp_inputs = InspectorInputs {
            entities: &self.inspector_inputs,
            drafts: &self.inspector_drafts,
        };

        // Build Canvas Column (preserving exact canvas width even when Side Panel expands!)
        let mut canvas_col = div()
            .relative()
            .flex_1()
            .min_w(px(240.0))
            .h_full()
            .bg(theme.canvas_bg)
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.context_menu = None;
                    window.focus(&this.focus_handle);
                    cx.notify();
                }),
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

        // Floating Inspector Popover (default non-shrinking presentation)
        if popover_visible {
            let anchor_rect = self
                .client
                .selected_node_id
                .as_deref()
                .and_then(|id| {
                    let reg = self.bounds_reg.borrow();
                    let cb = reg.canvas_bounds?;
                    let g = reg.nodes.get(id)?;
                    Some(LayoutRect::from_gpui_bounds(
                        g.bounds,
                        f32::from(cb.origin.x),
                        f32::from(cb.origin.y),
                    ))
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
                &theme,
                &self.fonts,
                &mut self.motion,
                InspectorPresentation::Popover,
                placed.width,
                &self.inspector_scroll,
                &self.hierarchy_scroll,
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

        // In-App AI Chat Panel: draggable floating Popover OR left-docked outward Side Panel
        let mut left_chat_side_el: Option<gpui::AnyElement> = None;
        if self.client.chat_open {
            let chat_w = if chat_popover_visible {
                chat_panel::CHAT_PANEL_WIDTH.min((canvas_w - 24.0).max(220.0))
            } else {
                chat_panel::CHAT_PANEL_WIDTH
            };
            let chat_h = (canvas_h - 66.0).clamp(280.0, 560.0);
            let chat_cbs = ChatPanelCallbacks {
                on_close: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.client.chat_open = false;
                            this.client.ai_settings_open = false;
                            cx.notify();
                        });
                    })
                },
                on_toggle_presentation: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.client.chat_presentation = this.client.chat_presentation.toggle();
                            this.chat_popover_offset = (0.0, 0.0);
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
                            this.client.chat_session_active = false;
                            this.client.chat_busy = false;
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
                            this.client.ai_settings_open = opening;
                            if opening {
                                this.ai_config_draft = this.client.ai_config.clone();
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
                            this.request_fetch_ai_models(false, cx);
                            cx.notify();
                        });
                    })
                },
                on_select_cli_preset: {
                    let vh = view_handle.clone();
                    Rc::new(move |preset, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_config_draft.apply_cli_preset(preset);
                            this.push_ai_draft_to_inputs(cx);
                            this.request_fetch_ai_models(false, cx);
                            cx.notify();
                        });
                    })
                },
                on_select_api_endpoint: {
                    let vh = view_handle.clone();
                    Rc::new(move |preset, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_config_draft.apply_api_endpoint_preset(preset);
                            this.push_ai_draft_to_inputs(cx);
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
                            cx.notify();
                        });
                    })
                },
                on_select_effort: {
                    let vh = view_handle.clone();
                    Rc::new(move |effort, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_config_draft.set_active_effort(effort);
                            cx.notify();
                        });
                    })
                },
                on_refresh_models: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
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
                on_save_settings: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.save_ai_settings(cx);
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
                self.ai_key_visible,
                &theme,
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
                left_chat_side_el = Some(chat_el);
            }
        }

        // Right-Click Context Menu (`この要素を編集`)
        if let Some(ref menu) = self.context_menu {
            canvas_col = canvas_col.child(self.render_context_menu(menu, &theme, canvas_w, canvas_h, cx));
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
                            .bg(theme.hud_surface)
                            .shadow(theme.hud_shadows())
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(toast.message.clone()),
                    ),
            );
        }

        // Root Row: Optional Left AI Side Panel + Canvas Column + Optional Right Inspector Side Panel
        let mut root = div()
            .id("refinel_studio_root")
            .key_context("StudioRoot")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_row()
            .w_full()
            .h_full()
            .font_family(ui_font_family())
            .bg(theme.canvas_bg)
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_mouse_move(cx.listener(Self::on_root_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_action(cx.listener(Self::action_toggle_edit_mode))
            .on_action(cx.listener(Self::action_undo))
            .on_action(cx.listener(Self::action_redo))
            .on_action(cx.listener(Self::action_escape));

        if let Some(chat_side_el) = left_chat_side_el {
            root = root.child(chat_side_el);
        }

        root = root.child(canvas_col);

        if side_panel_visible {
            let side_el = inspector::render_inspector(
                &self.client,
                &mut self.inspector_ui,
                &theme,
                &self.fonts,
                &mut self.motion,
                InspectorPresentation::SidePanel,
                RefinelPopoverLayout::DEFAULT_WIDTH,
                &self.inspector_scroll,
                &self.hierarchy_scroll,
                &insp_inputs,
                &insp_cbs,
            );
            root = root.child(side_el);
        }

        // Request next animation frame at 120fps only while springs are active (0% idle CPU!)
        if self.motion.should_repaint() {
            window.request_animation_frame();
        }

        root
    }
}
