use crate::backend::{InspectorPresentation, StudioClientState};
use crate::fonts::FontCatalog;
use crate::icons::{Icon, lucide_icon};
use crate::motion::MotionStore;
use crate::text_input::StudioTextInput;
use crate::theme::ResolvedTheme;
use crate::widgets::{self, SegmentStyle};
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, Entity, FontWeight, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, MouseButton, Pixels, Point, ScrollHandle, SharedString, Size,
    Style, TextAlign, TextRun, Window, WrappedLine, div, point, prelude::*, px, size,
};
use refinel_server::{
    AiBackendKind, AiConfig, ChatRole, CliPreset, STANDARD_EFFORT_LEVELS, ToolExecutionRecord,
    ToolRunStatus,
};
use std::rc::Rc;

pub const CHAT_PANEL_WIDTH: f32 = 356.0;

pub fn clamp_chat_popover_origin(
    canvas_w: f32,
    canvas_h: f32,
    panel_w: f32,
    panel_h: f32,
    offset: (f32, f32),
) -> (f32, f32) {
    const MARGIN: f32 = 12.0;
    const DEFAULT_TOP: f32 = 54.0;
    let max_x = (canvas_w - panel_w - MARGIN).max(MARGIN);
    let max_y = (canvas_h - panel_h - MARGIN).max(MARGIN);
    let x = (MARGIN + offset.0).clamp(MARGIN, max_x);
    let y = (DEFAULT_TOP + offset.1).clamp(MARGIN, max_y);
    (x, y)
}

pub struct ChatPanelInputs<'a> {
    pub chat_input: &'a Entity<StudioTextInput>,
    pub cli_command: &'a Entity<StudioTextInput>,
    pub cli_resume: &'a Entity<StudioTextInput>,
    pub model: &'a Entity<StudioTextInput>,
    pub api_key: &'a Entity<StudioTextInput>,
    pub api_base_url: &'a Entity<StudioTextInput>,
}

pub struct ChatPanelCallbacks {
    pub on_toggle_presentation: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_start_popover_drag: Rc<dyn Fn(Point<Pixels>, &mut Window, &mut gpui::App)>,
    pub on_clear: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_cancel: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_send_prompt: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_settings: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_select_backend: Rc<dyn Fn(AiBackendKind, &mut Window, &mut gpui::App)>,
    pub on_select_cli_preset: Rc<dyn Fn(CliPreset, &mut Window, &mut gpui::App)>,
    pub on_select_model_preset: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_select_effort: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_refresh_models: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_key_visibility: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_clear_api_key: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_advanced_settings: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_tool_log: Rc<dyn Fn(u64, &mut Window, &mut gpui::App)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChatHeaderAction {
    Clear,
    Settings,
    TogglePresentation,
}

fn chat_header_actions(has_clear: bool) -> &'static [ChatHeaderAction] {
    if has_clear {
        &[
            ChatHeaderAction::Clear,
            ChatHeaderAction::Settings,
            ChatHeaderAction::TogglePresentation,
        ]
    } else {
        &[
            ChatHeaderAction::Settings,
            ChatHeaderAction::TogglePresentation,
        ]
    }
}

/// Returns a concise, designer-friendly placeholder for the API key field without exposing
/// raw secrets or internal storage/environment variable names.
pub fn api_key_placeholder(draft: &AiConfig) -> &'static str {
    if draft.api_key_saved || draft.api_key_source.is_keychain() {
        "保存済み"
    } else if !draft.api_requires_key() {
        "不要"
    } else if draft.api_key_source.env_var().is_some() {
        "環境変数を使用中"
    } else {
        "APIキーを入力"
    }
}

/// Built-in In-App AI Chat panel rendered either as a draggable floating Popover
/// or as an inset Side Panel integrated into the right-hand dock.
#[allow(clippy::too_many_arguments)]
pub fn render_chat_panel(
    client: &StudioClientState,
    config_draft: &AiConfig,
    has_api_key_draft: bool,
    api_key_visible: bool,
    advanced_settings_open: bool,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    presentation: InspectorPresentation,
    panel_width: f32,
    inputs: &ChatPanelInputs<'_>,
    scroll_handle: &ScrollHandle,
    settings_scroll: &ScrollHandle,
    height: f32,
    can_send: bool,
    current_draft: String,
    callbacks: &ChatPanelCallbacks,
) -> AnyElement {
    let expanded_tool_logs = &client.chat_tool_logs_expanded;
    let is_popover = presentation == InspectorPresentation::Popover;
    let panel_surface = if is_popover {
        theme.popover_surface
    } else {
        theme.side_panel_surface
    };

    let on_toggle_presentation = Rc::clone(&callbacks.on_toggle_presentation);
    let on_clear = Rc::clone(&callbacks.on_clear);
    let on_toggle_settings_btn = Rc::clone(&callbacks.on_toggle_settings);

    let configured = client.ai_config.is_active_backend_configured();
    let has_clear = !client.ai_settings_open
        && (!client.chat_messages.is_empty() || client.chat_session_active);

    let mut header_col = div().flex().flex_col().w_full().flex_shrink_0();

    if is_popover {
        let on_drag = Rc::clone(&callbacks.on_start_popover_drag);
        header_col = header_col.child(
            div()
                .id("chat_popover_grabber")
                .w_full()
                .h(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_grab()
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    cx.stop_propagation();
                    on_drag(ev.position, window, cx);
                })
                .child(
                    div()
                        .w(px(34.0))
                        .h(px(4.0))
                        .rounded_full()
                        .bg(theme.grabber_fill),
                ),
        );
    }

    let mut title_area = div()
        .id("chat_header_title")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .flex_1()
        .min_w_0()
        .h(px(30.0))
        .overflow_hidden()
        .child(lucide_icon(Icon::Sparkles, 14.0, theme.accent))
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .whitespace_nowrap()
                .child(if client.ai_settings_open {
                    "AI接続設定"
                } else {
                    "AI編集"
                }),
        );

    if is_popover {
        let on_drag_title = Rc::clone(&callbacks.on_start_popover_drag);
        title_area =
            title_area
                .cursor_grab()
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    cx.stop_propagation();
                    on_drag_title(ev.position, window, cx);
                });
    }

    let mut header_actions = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .flex_shrink_0();

    let toggle_icon = if is_popover {
        Icon::SidebarRight
    } else {
        Icon::FloatPanel
    };

    for action in chat_header_actions(has_clear) {
        header_actions = match action {
            ChatHeaderAction::Clear => {
                let on_clear = Rc::clone(&on_clear);
                header_actions.child(widgets::icon_circle_button(
                    "chat_clear",
                    Icon::Trash,
                    26.0,
                    false,
                    true,
                    theme,
                    move |window, cx| on_clear(window, cx),
                ))
            }
            ChatHeaderAction::Settings => {
                let on_toggle_settings_btn = Rc::clone(&on_toggle_settings_btn);
                header_actions.child(widgets::icon_circle_button(
                    "chat_settings_toggle",
                    Icon::Settings,
                    26.0,
                    client.ai_settings_open,
                    true,
                    theme,
                    move |window, cx| on_toggle_settings_btn(window, cx),
                ))
            }
            ChatHeaderAction::TogglePresentation => {
                let on_toggle_presentation = Rc::clone(&on_toggle_presentation);
                header_actions.child(widgets::icon_circle_button(
                    "chat_toggle_presentation",
                    toggle_icon,
                    26.0,
                    false,
                    true,
                    theme,
                    move |window, cx| on_toggle_presentation(window, cx),
                ))
            }
        };
    }

    let header = header_col.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .px(px(12.0))
            .pt(px(if is_popover { 2.0 } else { 10.0 }))
            .pb(px(8.0))
            .child(title_area)
            .child(header_actions),
    );

    let mut panel = div()
        .id("refinel_ai_chat_panel")
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(px(panel_width))
        .bg(panel_surface)
        .when(is_popover, |el| {
            el.h(px(height))
                .rounded(px(16.0))
                .shadow(theme.popover_shadows())
        })
        .when(!is_popover, |el| el.flex_1().min_h_0())
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(header);

    if client.ai_settings_open {
        panel = panel.child(render_settings_body(
            client,
            config_draft,
            has_api_key_draft,
            api_key_visible,
            advanced_settings_open,
            panel_width,
            panel_surface,
            theme,
            fonts,
            motion,
            inputs,
            settings_scroll,
            callbacks,
        ));
        return panel.into_any_element();
    }

    // Scrollable message history (explicit panel width + wrapped text layout prevents Taffy clipping)
    let inner_max_w = (panel_width - 24.0).max(80.0);
    let user_bubble_max_w = (panel_width - 94.0).max(120.0).min(inner_max_w);
    let user_text_max_w = (user_bubble_max_w - 22.0).max(60.0);
    let assistant_card_w = (panel_width - 52.0).max(120.0).min(inner_max_w);
    let assistant_text_w = (assistant_card_w - 22.0).max(80.0);
    let is_empty_state = client.chat_messages.is_empty() && !client.chat_busy;
    let mut messages_inner = div()
        .flex()
        .flex_col()
        .w(px(panel_width))
        .max_w(px(panel_width))
        .min_w_0()
        .px(px(12.0))
        .pt(px(6.0))
        .pb(px(10.0))
        .gap(px(8.0));

    if is_empty_state {
        let mut empty = div()
            .w_full()
            .py(px(28.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .child(lucide_icon(Icon::Sparkles, 22.0, theme.text_secondary))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme.text_secondary)
                    .child("画面全体のデザインを指示"),
            );

        if !configured {
            let open_settings = Rc::clone(&callbacks.on_toggle_settings);
            empty = empty.child(widgets::pill_button(
                "chat_empty_open_settings",
                "接続設定を開く",
                Some(Icon::Settings),
                true,
                true,
                true,
                None,
                28.0,
                11.5,
                theme,
                move |window, cx| open_settings(window, cx),
            ));
        }
        messages_inner = messages_inner.child(empty);
    } else {
        for msg in &client.chat_messages {
            let is_user = msg.role == ChatRole::User;
            let bubble = if is_user {
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .max_w(px(user_bubble_max_w))
                            .px(px(11.0))
                            .py(px(8.0))
                            .rounded(px(12.0))
                            .bg(theme.accent)
                            .shadow(theme.pill_shadows())
                            .child(WrappedMessageText::new(
                                &msg.content,
                                px(12.5),
                                px(17.5),
                                theme.on_accent,
                                px(user_text_max_w),
                                false,
                            )),
                    )
            } else {
                let mut card = div()
                    .w(px(assistant_card_w))
                    .max_w(px(assistant_card_w))
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .px(px(11.0))
                    .py(px(9.0))
                    .rounded(px(12.0))
                    .bg(theme.card_surface)
                    .shadow(theme.card_shadows(false));

                if !msg.tool_calls.is_empty() {
                    let expanded = expanded_tool_logs.contains(&msg.id);
                    let on_toggle = Rc::clone(&callbacks.on_toggle_tool_log);
                    let msg_id = msg.id;
                    card = card.child(render_tool_log_accordion(
                        msg_id,
                        &msg.tool_calls,
                        expanded,
                        fonts,
                        theme,
                        move |window, cx| on_toggle(msg_id, window, cx),
                    ));
                } else if let Some(ref summary) = msg.tool_summary {
                    let display_summary = format_designer_tool_summary(summary);
                    if !display_summary.is_empty() {
                        card = card.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .flex_row()
                                .child(widgets::status_dot_pill(
                                    theme.status_green,
                                    truncate_badge(&display_summary, 28),
                                    false,
                                    fonts.mono(),
                                    theme,
                                )),
                        );
                    }
                }

                card = card.child(WrappedMessageText::new(
                    &msg.content,
                    px(12.5),
                    px(17.5),
                    theme.text_primary,
                    px(assistant_text_w),
                    true,
                ));

                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .justify_start()
                    .child(card)
            };
            messages_inner = messages_inner.child(bubble);
        }
    }

    // Live streaming card with real-time text & active tool status pills
    if client.chat_busy {
        let mut live_card = div()
            .w(px(assistant_card_w))
            .max_w(px(assistant_card_w))
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(11.0))
            .py(px(9.0))
            .rounded(px(12.0))
            .bg(theme.card_surface)
            .shadow(theme.card_shadows(false));

        let live_text = if client.chat_streaming_text.trim().is_empty() {
            if client.chat_active_tools.is_empty() {
                "応答を待機中..."
            } else {
                "デザインを更新中..."
            }
        } else {
            client.chat_streaming_text.as_str()
        };

        live_card = live_card.child(WrappedMessageText::new(
            live_text,
            px(12.5),
            px(17.5),
            if client.chat_streaming_text.trim().is_empty() {
                theme.text_secondary
            } else {
                theme.text_primary
            },
            px(assistant_text_w),
            true,
        ));

        if !client.chat_active_tools.is_empty() {
            live_card = live_card.child(render_live_tool_log(
                &client.chat_active_tools,
                fonts,
                theme,
            ));
        }

        messages_inner = messages_inner.child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .justify_start()
                .child(live_card),
        );
    }

    let messages_col = div()
        .id("ai_chat_messages_scroll")
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .overflow_y_scroll()
        .when(is_empty_state, |el| el.flex().flex_col().justify_center())
        .track_scroll(scroll_handle)
        .child(messages_inner);

    // Composer row + icon-only Send / Stop circular button
    let on_send_btn = Rc::clone(&callbacks.on_send_prompt);
    let on_cancel_btn = Rc::clone(&callbacks.on_cancel);

    let action_btn = if client.chat_busy && !can_send {
        div()
            .id("chat_cancel_btn")
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .w(px(28.0))
            .h(px(28.0))
            .rounded_full()
            .bg(theme.status_red)
            .shadow(theme.pill_shadows())
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_cancel_btn(window, cx);
            })
            .child(lucide_icon(Icon::StopSquare, 13.0, theme.on_accent))
            .into_any_element()
    } else {
        let mut btn = div()
            .id("chat_send_btn")
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .w(px(28.0))
            .h(px(28.0))
            .rounded_full()
            .bg(if can_send {
                theme.accent
            } else {
                theme.control_disabled
            })
            .child(lucide_icon(
                Icon::ArrowUp,
                14.5,
                if can_send {
                    theme.on_accent
                } else {
                    theme.text_tertiary
                },
            ));
        if can_send {
            btn = btn
                .shadow(theme.pill_shadows())
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    let trimmed = current_draft.trim().to_string();
                    if !trimmed.is_empty() {
                        on_send_btn(trimmed, window, cx);
                    }
                });
        }
        btn.into_any_element()
    };

    let send_row = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_end()
        .gap(px(6.0))
        .w_full()
        .px(px(12.0))
        .pt(px(8.0))
        .pb(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h(px(28.0))
                .rounded(px(9.0))
                .bg(input_surface(theme))
                .child(inputs.chat_input.clone()),
        )
        .child(action_btn);

    panel.child(messages_col).child(send_row).into_any_element()
}

pub(crate) fn render_tool_log(
    tools: &[ToolExecutionRecord],
    fonts: &FontCatalog,
    theme: &ResolvedTheme,
) -> AnyElement {
    render_tool_pills(tools, fonts, theme)
}

fn render_tool_log_accordion(
    message_id: u64,
    tools: &[ToolExecutionRecord],
    expanded: bool,
    fonts: &FontCatalog,
    theme: &ResolvedTheme,
    on_toggle: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let label = format!("作業ログ {}件", tools.len());
    let mut header = div()
        .id(("chat_tool_log_toggle", message_id))
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .py(px(1.0))
        .cursor_pointer()
        .child(lucide_icon(
            if expanded {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            12.0,
            theme.text_secondary,
        ))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_secondary)
                .whitespace_nowrap()
                .child(label),
        );
    header = header.on_mouse_down(MouseButton::Left, move |_, window, cx| {
        cx.stop_propagation();
        on_toggle(window, cx);
    });

    let mut container = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(header);
    if expanded {
        container = container.child(render_tool_pills(tools, fonts, theme));
    }
    container.into_any_element()
}

fn render_live_tool_log(
    tools: &[ToolExecutionRecord],
    fonts: &FontCatalog,
    theme: &ResolvedTheme,
) -> AnyElement {
    render_tool_pills(tools, fonts, theme)
}

fn render_tool_pills(
    tools: &[ToolExecutionRecord],
    fonts: &FontCatalog,
    theme: &ResolvedTheme,
) -> AnyElement {
    let mut log = div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(4.0));
    for tool in tools {
        log = log.child(render_tool_pill(tool, fonts, theme));
    }
    log.into_any_element()
}

fn tool_log_dot_color(status: ToolRunStatus, theme: &ResolvedTheme) -> gpui::Hsla {
    let muted = |c: gpui::Hsla| gpui::hsla(c.h, c.s * 0.55, c.l * 0.82, 0.78);
    match status {
        ToolRunStatus::Running => muted(theme.status_orange),
        ToolRunStatus::Success => muted(theme.status_green),
        ToolRunStatus::Error => muted(theme.status_red),
    }
}

fn render_tool_pill(
    tool: &ToolExecutionRecord,
    fonts: &FontCatalog,
    theme: &ResolvedTheme,
) -> AnyElement {
    let dot = tool_log_dot_color(tool.status, theme);
    let base_label = format_designer_tool_label(tool);
    let label = match tool.status {
        ToolRunStatus::Running => format!("{base_label} 実行中"),
        ToolRunStatus::Success => base_label,
        ToolRunStatus::Error => format!("{base_label} 再試行"),
    };
    div()
        .max_w_full()
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(dot),
        )
        .child(
            div()
                .min_w_0()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .font_family(fonts.mono())
                .text_color(theme.text_badge)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(truncate_badge(&label, 26)),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_settings_body(
    client: &StudioClientState,
    draft: &AiConfig,
    has_api_key_draft: bool,
    api_key_visible: bool,
    advanced_settings_open: bool,
    panel_width: f32,
    panel_surface: gpui::Hsla,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    inputs: &ChatPanelInputs<'_>,
    scroll_handle: &ScrollHandle,
    callbacks: &ChatPanelCallbacks,
) -> AnyElement {
    let on_backend = Rc::clone(&callbacks.on_select_backend);
    let backend_seg = widgets::segmented_control(
        "ai_backend",
        "ai_backend_seg",
        &["CLI", "API"],
        draft.backend.index(),
        (panel_width - 28.0).max(120.0),
        28.0,
        11.5,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| on_backend(AiBackendKind::from_index(idx), window, cx),
    );

    let mut content = div()
        .flex()
        .flex_col()
        .w(px(panel_width))
        .max_w(px(panel_width))
        .min_w_0()
        .overflow_hidden()
        .px(px(14.0))
        .pt(px(4.0))
        .pb(px(12.0))
        .gap(px(12.0))
        .child(backend_seg);

    match draft.backend {
        AiBackendKind::CustomCli => {
            let mut preset_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0));
            for preset in CliPreset::ALL {
                let on_preset = Rc::clone(&callbacks.on_select_cli_preset);
                let active = draft.cli_preset == preset;
                preset_row = preset_row.child(widgets::pill_button(
                    format!("cli_preset:{}", preset.label()),
                    preset.label(),
                    None,
                    active,
                    true,
                    true,
                    None,
                    24.0,
                    11.0,
                    theme,
                    move |window, cx| on_preset(preset, window, cx),
                ));
            }
            let on_toggle_adv = Rc::clone(&callbacks.on_toggle_advanced_settings);
            let mut advanced_section = div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .w_full()
                .min_w_0()
                .pt(px(2.0))
                .child(
                    div()
                        .id("ai_advanced_settings_toggle")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .w_full()
                        .py(px(2.0))
                        .cursor_pointer()
                        .text_color(if advanced_settings_open {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_toggle_adv(window, cx);
                        })
                        .child(lucide_icon(
                            if advanced_settings_open {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            },
                            12.0,
                            theme.text_secondary,
                        ))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child("高度な設定"),
                        ),
                );

            if advanced_settings_open {
                advanced_section = advanced_section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .w_full()
                        .min_w_0()
                        .pl(px(17.0))
                        .child(setting_field(
                            "コマンド",
                            input_box(inputs.cli_command, theme),
                            theme,
                        ))
                        .child(setting_field(
                            "継続コマンド",
                            input_box(inputs.cli_resume, theme),
                            theme,
                        )),
                );
            }

            content = content
                .child(setting_field("テンプレート", preset_row, theme))
                .child(render_model_section(
                    client,
                    draft,
                    has_api_key_draft,
                    inputs.model,
                    fonts,
                    theme,
                    callbacks,
                ))
                .child(render_effort_section(client, draft, theme, callbacks))
                .child(advanced_section);
        }
        AiBackendKind::OpenAiCompatibleApi => {
            let show_clear = !has_api_key_draft && draft.api_key_saved;
            let action_btn = if show_clear {
                let on_clear = Rc::clone(&callbacks.on_clear_api_key);
                widgets::pill_button(
                    "ai_key_clear",
                    "削除",
                    None,
                    false,
                    true,
                    false,
                    Some(46.0),
                    26.0,
                    11.0,
                    theme,
                    move |window, cx| on_clear(window, cx),
                )
                .into_any_element()
            } else {
                let toggle_vis = Rc::clone(&callbacks.on_toggle_key_visibility);
                widgets::pill_button(
                    "ai_key_vis_toggle",
                    if api_key_visible { "隠す" } else { "表示" },
                    None,
                    false,
                    true,
                    false,
                    Some(46.0),
                    26.0,
                    11.0,
                    theme,
                    move |window, cx| toggle_vis(window, cx),
                )
                .into_any_element()
            };
            let key_row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(input_box(inputs.api_key, theme)),
                )
                .child(action_btn);

            content = content
                .child(setting_field(
                    "URL",
                    input_box(inputs.api_base_url, theme),
                    theme,
                ))
                .child(setting_field("APIキー", key_row, theme))
                .child(render_model_section(
                    client,
                    draft,
                    has_api_key_draft,
                    inputs.model,
                    fonts,
                    theme,
                    callbacks,
                ))
                .child(render_effort_section(client, draft, theme, callbacks));
        }
    }

    let scroll_col = div()
        .id("ai_settings_scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .track_scroll(scroll_handle)
        .child(content);

    let ready = draft.is_active_backend_configured();
    let status_dot = if ready {
        theme.status_green
    } else {
        theme.status_orange
    };
    let status_text = if ready { "接続可能" } else { "未設定" };

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_start()
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .bg(panel_surface)
        .child(widgets::status_dot_pill(
            status_dot,
            status_text,
            false,
            fonts.mono(),
            theme,
        ));

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(scroll_col)
        .child(footer)
        .into_any_element()
}

fn render_model_section(
    client: &StudioClientState,
    draft: &AiConfig,
    has_api_key_draft: bool,
    model_input: &Entity<StudioTextInput>,
    fonts: &FontCatalog,
    theme: &ResolvedTheme,
    callbacks: &ChatPanelCallbacks,
) -> AnyElement {
    let active_model = draft.active_model().trim();
    let query_lower = active_model.to_ascii_lowercase();
    let all_candidates: Vec<&str> = if !client.available_models.is_empty() {
        client
            .available_models
            .iter()
            .map(|m| m.id.as_str())
            .collect()
    } else if draft.backend == AiBackendKind::CustomCli {
        draft.cli_preset.official_model_aliases().to_vec()
    } else {
        Vec::new()
    };

    let is_exact_selection = !query_lower.is_empty()
        && all_candidates
            .iter()
            .any(|m| m.eq_ignore_ascii_case(&query_lower));

    let mut matched: Vec<&str> = if query_lower.is_empty() || is_exact_selection {
        all_candidates
    } else {
        all_candidates
            .into_iter()
            .filter(|m| m.to_ascii_lowercase().contains(&query_lower))
            .collect()
    };

    if is_exact_selection
        && let Some(pos) = matched
            .iter()
            .position(|m| m.eq_ignore_ascii_case(&query_lower))
        && pos >= 12
    {
        let chosen = matched.remove(pos);
        matched.insert(0, chosen);
    }
    matched.truncate(12);

    let can_refresh = !client.models_loading
        && (draft.can_fetch_models()
            || (draft.backend == AiBackendKind::OpenAiCompatibleApi
                && !draft.api_base_url.trim().is_empty()
                && has_api_key_draft));
    let on_refresh = Rc::clone(&callbacks.on_refresh_models);

    let mut header_right = div().flex().flex_row().items_center().gap(px(5.0));
    if client.models_loading {
        header_right = header_right.child(widgets::status_dot_pill(
            theme.status_orange,
            "取得中",
            false,
            fonts.mono(),
            theme,
        ));
    } else if client.models_error.is_some() {
        let (dot, label) = if draft.backend == AiBackendKind::CustomCli {
            (theme.status_orange, "候補未取得")
        } else {
            (theme.status_red, "取得失敗")
        };
        header_right = header_right.child(widgets::status_dot_pill(
            dot,
            label,
            false,
            fonts.mono(),
            theme,
        ));
    } else if !client.available_models.is_empty() {
        header_right = header_right.child(widgets::status_dot_pill(
            theme.status_green,
            format!("{}件", client.available_models.len()),
            false,
            fonts.mono(),
            theme,
        ));
    }
    header_right = header_right.child(widgets::icon_circle_button(
        "ai_models_refresh",
        Icon::Refresh,
        22.0,
        false,
        can_refresh,
        theme,
        move |window, cx| on_refresh(window, cx),
    ));

    let label_row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_secondary)
                .child("モデル"),
        )
        .child(header_right);

    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w_full()
        .min_w_0()
        .child(input_box(model_input, theme));

    let show_default_chip = draft.backend == AiBackendKind::CustomCli;
    if show_default_chip || !matched.is_empty() {
        let mut chips = div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(5.0));

        if show_default_chip {
            let on_pick = Rc::clone(&callbacks.on_select_model_preset);
            let selected = active_model.is_empty();
            chips = chips.child(widgets::pill_button(
                "ai_model_chip:default",
                "既定",
                None,
                selected,
                true,
                true,
                None,
                22.0,
                10.5,
                theme,
                move |window, cx| on_pick(String::new(), window, cx),
            ));
        }

        for model in matched {
            let on_pick = Rc::clone(&callbacks.on_select_model_preset);
            let value = model.to_string();
            let label = truncate_badge(model, 28);
            let selected = active_model.eq_ignore_ascii_case(model);
            chips = chips.child(widgets::pill_button(
                format!("ai_model_chip:{model}"),
                label,
                None,
                selected,
                true,
                true,
                None,
                22.0,
                10.5,
                theme,
                move |window, cx| on_pick(value.clone(), window, cx),
            ));
        }
        body = body.child(chips);
    }

    if !client.models_loading
        && let Some(ref err) = client.models_error
    {
        body = body.child(
            div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .whitespace_normal()
                .px(px(9.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(theme.card_surface)
                .text_size(px(11.0))
                .line_height(px(15.5))
                .text_color(theme.text_secondary)
                .child(err.clone()),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .w_full()
        .min_w_0()
        .child(label_row)
        .child(body)
        .into_any_element()
}

fn render_effort_section(
    client: &StudioClientState,
    draft: &AiConfig,
    theme: &ResolvedTheme,
    callbacks: &ChatPanelCallbacks,
) -> AnyElement {
    let active_model = draft.active_model().trim();
    let active_effort = draft.active_effort().trim();

    let model_efforts: Vec<&str> = match client
        .available_models
        .iter()
        .find(|m| !active_model.is_empty() && m.id.eq_ignore_ascii_case(active_model))
        .filter(|m| !m.efforts.is_empty())
    {
        Some(m) => m.efforts.iter().map(String::as_str).collect(),
        None => STANDARD_EFFORT_LEVELS.to_vec(),
    };

    let mut chips = div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(5.0));

    let on_default = Rc::clone(&callbacks.on_select_effort);
    chips = chips.child(widgets::pill_button(
        "ai_effort_chip:default",
        "既定",
        None,
        active_effort.is_empty(),
        true,
        true,
        None,
        22.0,
        10.5,
        theme,
        move |window, cx| on_default(String::new(), window, cx),
    ));

    for level in model_efforts {
        let on_pick = Rc::clone(&callbacks.on_select_effort);
        let value = level.to_string();
        let label = value.clone();
        let selected = active_effort.eq_ignore_ascii_case(level);
        chips = chips.child(widgets::pill_button(
            format!("ai_effort_chip:{level}"),
            label,
            None,
            selected,
            true,
            true,
            None,
            22.0,
            10.5,
            theme,
            move |window, cx| on_pick(value.clone(), window, cx),
        ));
    }

    setting_field("Effort", chips, theme)
}

fn setting_field(label: &'static str, body: impl IntoElement, theme: &ResolvedTheme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .w_full()
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_secondary)
                .child(label),
        )
        .child(body)
        .into_any_element()
}

fn input_box(entity: &Entity<StudioTextInput>, theme: &ResolvedTheme) -> AnyElement {
    div()
        .w_full()
        .rounded(px(8.0))
        .bg(input_surface(theme))
        .child(entity.clone())
        .into_any_element()
}

fn input_surface(theme: &ResolvedTheme) -> gpui::Hsla {
    if theme.is_dark {
        theme.card_surface
    } else {
        theme.recessed_fill
    }
}

pub(crate) fn format_designer_tool_label(tool: &ToolExecutionRecord) -> String {
    let trimmed = tool.detail.trim();
    if trimmed.starts_with("update_node:")
        || trimmed.starts_with("propose_variants:")
        || trimmed.starts_with("verify:")
        || trimmed.starts_with("compile:")
        || trimmed.starts_with("replace_screen:")
    {
        return format_designer_tool_summary(trimmed);
    }
    match tool.name.as_str() {
        "get_source" | "get_document" | "get_selection" | "get_state" => "画面を確認".to_string(),
        "list_components" | "get_component" => "コンポーネントを確認".to_string(),
        "list_assets" => "画像を確認".to_string(),
        "upsert_component" => {
            if let Some(name) = trimmed.strip_prefix("コンポーネント · ")
                && !name.is_empty()
            {
                format!("コンポーネント · {name}")
            } else {
                "コンポーネントを更新".to_string()
            }
        }
        "remove_component" => {
            if let Some(name) = trimmed.strip_prefix("コンポーネント · ")
                && !name.is_empty()
            {
                format!("コンポーネントを削除 · {name}")
            } else {
                "コンポーネントを削除".to_string()
            }
        }
        "replace_screen" => "画面を更新".to_string(),
        "propose_variants" => {
            if trimmed.starts_with("比較案") {
                trimmed.to_string()
            } else {
                "比較案を作成".to_string()
            }
        }
        "verify" => "整合性を確認".to_string(),
        "compile" => "出力を確認".to_string(),
        "update_node" => {
            if trimmed.is_empty() || trimmed == "update_node" {
                "デザインを変更".to_string()
            } else if let Some((left, right)) = trimmed.split_once(" · ") {
                let l = strip_internal_syntax(left);
                let r = clean_update_summary(right);
                if r.is_empty() {
                    l
                } else {
                    format!("{l} · {r}")
                }
            } else {
                clean_update_summary(trimmed)
            }
        }
        "upsert" => {
            if !trimmed.is_empty() && trimmed != "upsert" {
                trimmed.to_string()
            } else {
                "構成を変更".to_string()
            }
        }
        "rename" => {
            if !trimmed.is_empty() && trimmed != "rename" {
                trimmed.to_string()
            } else {
                "名前を変更".to_string()
            }
        }
        "remove" => {
            if !trimmed.is_empty() && trimmed != "remove" {
                trimmed.to_string()
            } else {
                "削除".to_string()
            }
        }
        other => designer_label_for_tool_name(other)
            .unwrap_or("デザインを変更")
            .to_string(),
    }
}

fn format_designer_tool_summary(summary: &str) -> String {
    let trimmed = summary.trim();
    if let Some(cleaned) = format_structured_tool_summary(trimmed) {
        return cleaned;
    }
    if let Some(rest) = trimmed.strip_prefix("propose_variants:") {
        let rest = rest.trim();
        return if rest.is_empty() {
            "比較案を作成".to_string()
        } else {
            rest.to_string()
        };
    }
    if trimmed.starts_with("verify:") {
        return "整合性を確認".to_string();
    }
    if trimmed.starts_with("compile:") {
        return "出力を確認".to_string();
    }
    if trimmed.starts_with("replace_screen:") {
        return "画面を更新".to_string();
    }
    if let Some(rest) = trimmed.strip_prefix("update_node:") {
        let cleaned = clean_update_summary(rest.trim());
        return if cleaned.is_empty() {
            "デザインを変更".to_string()
        } else {
            cleaned
        };
    }
    let cleaned = clean_update_summary(trimmed);
    if cleaned.is_empty() {
        "変更を適用".to_string()
    } else {
        cleaned
    }
}

fn designer_label_for_tool_name(name: &str) -> Option<&'static str> {
    match name {
        "get_source" | "get_document" | "get_selection" | "get_state" => Some("画面を確認"),
        "list_components" | "get_component" => Some("コンポーネントを確認"),
        "upsert_component" => Some("コンポーネントを更新"),
        "remove_component" => Some("コンポーネントを削除"),
        "list_assets" => Some("画像を確認"),
        "upsert_asset" => Some("画像を更新"),
        "remove_asset" => Some("画像を削除"),
        "get_language_reference" => Some("仕様を確認"),
        "replace_screen" => Some("画面を更新"),
        "propose_variants" => Some("比較案を作成"),
        "verify" => Some("整合性を確認"),
        "compile" => Some("出力を確認"),
        "update_node" | "insert_node" | "replace_node" | "remove_node" | "apply_edits" => {
            Some("デザインを変更")
        }
        "upsert" => Some("構成を変更"),
        "upsert_token" | "remove_token" => Some("配色を変更"),
        "upsert_style" | "remove_style" => Some("スタイルを変更"),
        "upsert_record" | "remove_record" | "upsert_enum" | "remove_enum" => {
            Some("データ構成を変更")
        }
        "upsert_function" | "remove_function" => Some("処理を変更"),
        "upsert_state" | "remove_state" => Some("状態を変更"),
        "upsert_action"
        | "remove_action"
        | "upsert_tick"
        | "remove_tick"
        | "upsert_on_appear"
        | "remove_on_appear"
        | "upsert_on_disappear"
        | "remove_on_disappear"
        | "upsert_on_change"
        | "remove_on_change" => Some("動きを変更"),
        "set_capabilities" => Some("機能を更新"),
        "rename" | "rename_app" => Some("名前を変更"),
        "remove" => Some("削除"),
        _ => None,
    }
}

const STRUCTURED_TOOL_NAMES: &[&str] = &[
    "get_source",
    "get_document",
    "get_selection",
    "get_state",
    "get_language_reference",
    "list_components",
    "get_component",
    "upsert_component",
    "remove_component",
    "list_assets",
    "upsert_asset",
    "remove_asset",
    "insert_node",
    "replace_node",
    "apply_edits",
    "set_capabilities",
    "upsert",
    "rename",
    "remove",
    "upsert_token",
    "remove_token",
    "upsert_style",
    "remove_style",
    "upsert_record",
    "remove_record",
    "upsert_enum",
    "remove_enum",
    "upsert_function",
    "remove_function",
    "upsert_state",
    "remove_state",
    "upsert_action",
    "remove_action",
    "upsert_tick",
    "remove_tick",
    "upsert_on_appear",
    "remove_on_appear",
    "upsert_on_disappear",
    "remove_on_disappear",
    "upsert_on_change",
    "remove_on_change",
    "rename_app",
];

fn format_structured_tool_summary(summary: &str) -> Option<String> {
    let contains_structured = summary.split(',').any(|part| {
        let part = part.trim();
        STRUCTURED_TOOL_NAMES
            .iter()
            .any(|name| part == *name || part.starts_with(&format!("{name}:")))
    });
    if !contains_structured {
        return None;
    }
    let mut labels: Vec<String> = Vec::new();
    for part in summary.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, detail) = match part.split_once(':') {
            Some((name, detail)) => (name.trim(), detail.trim()),
            None => (part, ""),
        };
        let label = match name {
            "propose_variants" => {
                if detail.is_empty() {
                    "比較案を作成".to_string()
                } else {
                    detail.to_string()
                }
            }
            "update_node" => {
                let cleaned = clean_update_summary(detail);
                if cleaned.is_empty() {
                    "デザインを変更".to_string()
                } else {
                    cleaned
                }
            }
            "upsert" => {
                if detail.is_empty() || detail == "upsert" {
                    "構成を変更".to_string()
                } else {
                    detail.to_string()
                }
            }
            "rename" => {
                if detail.is_empty() || detail == "rename" {
                    "名前を変更".to_string()
                } else {
                    detail.to_string()
                }
            }
            "remove" => {
                if detail.is_empty() || detail == "remove" {
                    "削除".to_string()
                } else {
                    detail.to_string()
                }
            }
            other => designer_label_for_tool_name(other)
                .map(str::to_string)
                .unwrap_or_else(|| clean_update_summary(part)),
        };
        if !label.is_empty() && !labels.contains(&label) {
            labels.push(label);
        }
    }
    if labels.is_empty() {
        Some("変更を適用".to_string())
    } else {
        Some(labels.join("・"))
    }
}

fn clean_update_summary(raw: &str) -> String {
    let parts: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|part| {
            let tokens: Vec<String> = part
                .split_whitespace()
                .filter(|t| *t != "update_node")
                .map(|t| humanize_prop_token(&strip_internal_syntax(t)))
                .filter(|t| !t.is_empty())
                .collect();
            tokens.join(" ")
        })
        .filter(|p| !p.is_empty())
        .collect();
    parts.join("・")
}

fn strip_internal_syntax(raw: &str) -> String {
    let s = raw.trim();
    for prefix in [":color/", ":space/", ":radius/", ":icon/"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    s.strip_prefix(':').unwrap_or(s).to_string()
}

fn humanize_prop_token(token: &str) -> String {
    match token {
        "toggle_stack_axis" => "並び方向".to_string(),
        "size" => "文字サイズ".to_string(),
        "font" => "フォント".to_string(),
        "weight" => "ウェイト".to_string(),
        "color" => "文字色".to_string(),
        "bg" => "背景色".to_string(),
        "border" => "外枠".to_string(),
        "border-color" => "外枠の色".to_string(),
        "padding" => "パディング".to_string(),
        "margin" => "マージン".to_string(),
        "gap" => "要素間隔".to_string(),
        "radius" => "角丸".to_string(),
        "shadow" => "影の濃さ".to_string(),
        "width" => "幅".to_string(),
        "height" => "高さ".to_string(),
        "align" => "揃え".to_string(),
        "icon" => "アイコン".to_string(),
        "id" => "名前".to_string(),
        "label" => "ラベル".to_string(),
        "value" => "テキスト".to_string(),
        "placeholder" => "プレースホルダ".to_string(),
        other => other.to_string(),
    }
}

/// Multi-line wrapped message text element that shapes and sizes text directly against its
/// known `max_width` so Taffy intermediate probes (`MaxContent` or zero-width passes) never
/// clip wrapped lines or inflate bubble heights.
struct WrappedMessageText {
    text: SharedString,
    font_size: Pixels,
    line_height: Pixels,
    color: Hsla,
    max_width: Pixels,
    fill_width: bool,
}

struct WrappedMessageLayout {
    lines: Vec<WrappedLine>,
    size: Size<Pixels>,
}

impl WrappedMessageText {
    fn new(
        text: impl AsRef<str>,
        font_size: Pixels,
        line_height: Pixels,
        color: Hsla,
        max_width: Pixels,
        fill_width: bool,
    ) -> Self {
        Self {
            text: normalize_message_text(text.as_ref()),
            font_size,
            line_height,
            color,
            max_width: px(f32::from(max_width).max(16.0)),
            fill_width,
        }
    }
}

impl IntoElement for WrappedMessageText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for WrappedMessageText {
    type RequestLayoutState = Option<WrappedMessageLayout>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let font = window.text_style().font();
        let layout = measure_wrapped_message_lines(
            window,
            &self.text,
            &font,
            self.font_size,
            self.line_height,
            self.color,
            self.max_width,
            self.fill_width,
        );

        let mut style = Style::default();
        style.size.width = layout.size.width.into();
        style.size.height = layout.size.height.into();
        style.min_size.width = layout.size.width.into();
        style.min_size.height = layout.size.height.into();
        style.flex_shrink = 0.0;

        let layout_id = window.request_layout(style, [], cx);
        (layout_id, Some(layout))
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let needs_remeasure = match state.as_ref() {
            None => true,
            Some(layout) => {
                bounds.size.width > px(16.0) && bounds.size.width + px(0.5) < layout.size.width
            }
        };
        if needs_remeasure {
            let wrap_w = px(f32::from(bounds.size.width)
                .min(f32::from(self.max_width))
                .max(16.0));
            let font = window.text_style().font();
            *state = Some(measure_wrapped_message_lines(
                window,
                &self.text,
                &font,
                self.font_size,
                self.line_height,
                self.color,
                wrap_w,
                self.fill_width,
            ));
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(layout) = state.as_ref() else {
            return;
        };
        let mut y_offset = bounds.origin.y;
        for line in &layout.lines {
            let _ = line.paint(
                point(bounds.origin.x, y_offset),
                self.line_height,
                TextAlign::Left,
                Some(bounds),
                window,
                cx,
            );
            y_offset += line.size(self.line_height).height;
        }
    }
}

fn normalize_message_text(raw: &str) -> SharedString {
    if raw.contains('\r') {
        SharedString::from(raw.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        SharedString::from(raw.to_string())
    }
}

fn build_message_text_runs(text: &str, font: &gpui::Font, color: Hsla) -> Vec<TextRun> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![TextRun {
            len: text.len(),
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }]
    }
}

fn wrapped_line_max_row_width(line: &WrappedLine) -> Pixels {
    let unwrapped = &line.unwrapped_layout;
    let boundaries = &line.wrap_boundaries;
    if boundaries.is_empty() {
        return unwrapped.width;
    }

    let mut max_w = px(0.0);
    let mut start_x = px(0.0);
    for boundary in boundaries {
        let end_x = unwrapped
            .runs
            .get(boundary.run_ix)
            .and_then(|run| run.glyphs.get(boundary.glyph_ix))
            .map(|glyph| glyph.position.x)
            .unwrap_or(unwrapped.width);
        let row_w = (end_x - start_x).max(px(0.0));
        if row_w > max_w {
            max_w = row_w;
        }
        start_x = end_x;
    }
    let last_row_w = (unwrapped.width - start_x).max(px(0.0));
    if last_row_w > max_w {
        max_w = last_row_w;
    }
    max_w
}

fn max_wrapped_lines_width(lines: &[WrappedLine]) -> Pixels {
    lines
        .iter()
        .map(wrapped_line_max_row_width)
        .fold(px(0.0), Pixels::max)
}

fn resolve_wrapped_message_width(actual_w: Pixels, wrap_limit: Pixels, fill_width: bool) -> Pixels {
    let limit = f32::from(wrap_limit).max(16.0);
    let measured = f32::from(actual_w);
    if fill_width {
        px(limit.max(measured).ceil())
    } else {
        let fitted = if measured > 0.0 {
            (measured + 0.5).ceil()
        } else {
            1.0
        };
        px(fitted.clamp(1.0, limit.ceil()))
    }
}

#[allow(clippy::too_many_arguments)]
fn measure_wrapped_message_lines(
    window: &Window,
    text: &SharedString,
    font: &gpui::Font,
    font_size: Pixels,
    line_height: Pixels,
    color: Hsla,
    max_wrap_w: Pixels,
    fill_width: bool,
) -> WrappedMessageLayout {
    let wrap_limit = px(f32::from(max_wrap_w).max(16.0));
    let runs = build_message_text_runs(text, font, color);

    let shape = |wrap_w: Pixels| -> Vec<WrappedLine> {
        window
            .text_system()
            .shape_text(text.clone(), font_size, &runs, Some(wrap_w), None)
            .map(|v| v.into_iter().collect())
            .unwrap_or_default()
    };

    let mut lines = shape(wrap_limit);
    let mut actual_w = max_wrapped_lines_width(&lines);

    if actual_w > wrap_limit + px(0.5) {
        let overflow = f32::from(actual_w) - f32::from(wrap_limit);
        let tightened = px((f32::from(wrap_limit) - overflow - 1.0).max(16.0));
        let retried = shape(tightened);
        let retried_w = max_wrapped_lines_width(&retried);
        if retried_w < actual_w {
            lines = retried;
            actual_w = retried_w;
        }
    }

    let total_h = lines
        .iter()
        .fold(px(0.0), |acc, l| acc + l.size(line_height).height)
        .max(line_height);
    let width = resolve_wrapped_message_width(actual_w, wrap_limit, fill_width);

    WrappedMessageLayout {
        lines,
        size: size(width, total_h),
    }
}

pub(crate) fn truncate_badge(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_log_accordion_toggles_per_assistant_message() {
        use refinel_server::{ChatMessage, ChatSnapshot, ToolExecutionRecord, ToolRunStatus};

        let tool_calls = vec![ToolExecutionRecord {
            id: "tc-1".to_string(),
            name: "update_node".to_string(),
            detail: "title · size".to_string(),
            status: ToolRunStatus::Success,
        }];
        let assistant = ChatMessage {
            id: 10,
            role: ChatRole::Assistant,
            content: "変更しました。".to_string(),
            tool_summary: Some("update_node: title".to_string()),
            tool_calls,
        };
        let user = ChatMessage {
            id: 11,
            role: ChatRole::User,
            content: "大きくして".to_string(),
            tool_summary: None,
            tool_calls: Vec::new(),
        };
        let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
        client.apply_chat_snapshot(ChatSnapshot {
            messages: vec![assistant, user.clone()],
            busy: false,
            streaming_text: String::new(),
            active_tools: Vec::new(),
            session_active: true,
        });
        assert!(!client.chat_tool_logs_expanded.contains(&10));

        client.toggle_chat_tool_log(10);
        assert!(client.chat_tool_logs_expanded.contains(&10));

        client.toggle_chat_tool_log(10);
        assert!(!client.chat_tool_logs_expanded.contains(&10));

        // Snapshot updates without this message prune stale expansion state.
        client.toggle_chat_tool_log(10);
        client.apply_chat_snapshot(ChatSnapshot {
            messages: vec![user],
            busy: false,
            streaming_text: String::new(),
            active_tools: Vec::new(),
            session_active: false,
        });
        assert!(client.chat_tool_logs_expanded.is_empty());
    }

    #[test]
    fn designer_tool_labels_hide_internal_names_and_dsl_syntax() {
        let rec = ToolExecutionRecord {
            id: "1".to_string(),
            name: "update_node".to_string(),
            detail: "title · size".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(format_designer_tool_label(&rec), "title · 文字サイズ");

        let icon_rec = ToolExecutionRecord {
            id: "2".to_string(),
            name: "update_node".to_string(),
            detail: "copy_btn · :icon/copy".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(format_designer_tool_label(&icon_rec), "copy_btn · copy");

        let multi_prop_rec = ToolExecutionRecord {
            id: "2b".to_string(),
            name: "update_node".to_string(),
            detail: "title · size, color".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(
            format_designer_tool_label(&multi_prop_rec),
            "title · 文字サイズ・文字色"
        );

        let batch_rec = ToolExecutionRecord {
            id: "2c".to_string(),
            name: "apply_edits".to_string(),
            detail: "update_node / insert_node · 一括編集".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(format_designer_tool_label(&batch_rec), "デザインを変更");

        let src_rec = ToolExecutionRecord {
            id: "3".to_string(),
            name: "get_source".to_string(),
            detail: "get_source".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(format_designer_tool_label(&src_rec), "画面を確認");

        let offline_rec = ToolExecutionRecord {
            id: "4".to_string(),
            name: "update_node".to_string(),
            detail: "update_node: title :icon :icon/copy".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(
            format_designer_tool_label(&offline_rec),
            "title アイコン copy"
        );

        assert_eq!(
            format_designer_tool_summary("update_node: title :size 24"),
            "title 文字サイズ 24"
        );
        assert_eq!(
            format_designer_tool_summary("propose_variants: エメラルド案 / バイオレット案"),
            "エメラルド案 / バイオレット案"
        );
        assert_eq!(
            format_designer_tool_summary("verify: valid"),
            "整合性を確認"
        );
        assert_eq!(
            format_designer_tool_summary("upsert: 動きを変更"),
            "動きを変更"
        );
        assert_eq!(
            format_designer_tool_summary("upsert: 状態を変更, insert_node: extra_btn · 追加"),
            "状態を変更・デザインを変更"
        );
        assert_eq!(
            format_designer_tool_summary("apply_edits: 2件 · 一括編集"),
            "デザインを変更"
        );
        assert_eq!(
            format_designer_tool_summary("apply_edits: update_node / insert_node · 一括編集"),
            "デザインを変更"
        );
        assert_eq!(
            format_designer_tool_summary("get_document: get_document"),
            "画面を確認"
        );
        assert_eq!(
            format_designer_tool_summary("get_source: get_source"),
            "画面を確認"
        );
        assert_eq!(
            format_designer_tool_summary("get_language_reference: 仕様確認 · ticks"),
            "仕様を確認"
        );
        assert_eq!(
            format_designer_tool_summary("upsert_tick: step"),
            "動きを変更"
        );
        assert_eq!(
            format_designer_tool_summary("remove_tick: step"),
            "動きを変更"
        );
        let logic_rec = ToolExecutionRecord {
            id: "5".to_string(),
            name: "upsert".to_string(),
            detail: "処理を変更".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(format_designer_tool_label(&logic_rec), "処理を変更");

        let screen_rename_rec = ToolExecutionRecord {
            id: "6".to_string(),
            name: "rename".to_string(),
            detail: "画面名 · Settings".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(
            format_designer_tool_label(&screen_rename_rec),
            "画面名 · Settings"
        );
        assert_eq!(
            format_designer_tool_summary("rename: 画面名 · Settings"),
            "画面名 · Settings"
        );

        let node_rename_rec = ToolExecutionRecord {
            id: "7".to_string(),
            name: "rename".to_string(),
            detail: "title → hero_title".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(
            format_designer_tool_label(&node_rename_rec),
            "title → hero_title"
        );
        assert_eq!(
            format_designer_tool_summary("rename: title → hero_title"),
            "title → hero_title"
        );

        let remove_rec = ToolExecutionRecord {
            id: "8".to_string(),
            name: "remove".to_string(),
            detail: "inc_btn · 削除".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(format_designer_tool_label(&remove_rec), "inc_btn · 削除");
        assert_eq!(
            format_designer_tool_summary("remove: inc_btn · 削除"),
            "inc_btn · 削除"
        );

        let comp_upsert = ToolExecutionRecord {
            id: "9".to_string(),
            name: "upsert_component".to_string(),
            detail: "コンポーネント · AppNavBar".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(
            format_designer_tool_label(&comp_upsert),
            "コンポーネント · AppNavBar"
        );
        let comp_remove = ToolExecutionRecord {
            id: "10".to_string(),
            name: "remove_component".to_string(),
            detail: "コンポーネント · AppNavBar".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(
            format_designer_tool_label(&comp_remove),
            "コンポーネントを削除 · AppNavBar"
        );
        let comp_list = ToolExecutionRecord {
            id: "11".to_string(),
            name: "list_components".to_string(),
            detail: "コンポーネント一覧".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(
            format_designer_tool_label(&comp_list),
            "コンポーネントを確認"
        );
        let asset_list = ToolExecutionRecord {
            id: "12".to_string(),
            name: "list_assets".to_string(),
            detail: "画像一覧".to_string(),
            status: ToolRunStatus::Success,
        };
        assert_eq!(format_designer_tool_label(&asset_list), "画像を確認");
        assert_eq!(
            format_designer_tool_summary(
                "upsert_component: コンポーネント · Card, list_assets: 画像一覧"
            ),
            "コンポーネントを更新・画像を確認"
        );
    }

    #[test]
    fn api_key_placeholder_hides_secrets_and_internal_env_names() {
        use refinel_server::ApiKeySource;

        let empty = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "https://api.openai.com/v1".to_string(),
            ..Default::default()
        };
        assert_eq!(api_key_placeholder(&empty), "APIキーを入力");

        let saved = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "https://api.openai.com/v1".to_string(),
            api_key_saved: true,
            api_key_source: ApiKeySource::Keychain,
            ..Default::default()
        };
        assert_eq!(api_key_placeholder(&saved), "保存済み");

        let from_env = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "https://api.openai.com/v1".to_string(),
            api_key_saved: false,
            api_key_source: ApiKeySource::Env {
                env_var: "OPENAI_API_KEY".to_string(),
            },
            ..Default::default()
        };
        assert_eq!(api_key_placeholder(&from_env), "環境変数を使用中");

        let local = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "http://127.0.0.1:11434/v1".to_string(),
            ..Default::default()
        };
        assert_eq!(api_key_placeholder(&local), "不要");
    }

    #[test]
    fn clamps_chat_popover_origin_within_canvas_bounds() {
        assert_eq!(
            clamp_chat_popover_origin(920.0, 620.0, 356.0, 500.0, (0.0, 0.0)),
            (12.0, 54.0)
        );
        assert_eq!(
            clamp_chat_popover_origin(920.0, 620.0, 356.0, 500.0, (120.0, 30.0)),
            (132.0, 84.0)
        );
        assert_eq!(
            clamp_chat_popover_origin(920.0, 620.0, 356.0, 500.0, (-500.0, -500.0)),
            (12.0, 12.0)
        );
        assert_eq!(
            clamp_chat_popover_origin(920.0, 620.0, 356.0, 500.0, (2000.0, 2000.0)),
            (552.0, 108.0)
        );
    }

    #[test]
    fn resolve_wrapped_message_width_fits_short_and_caps_long() {
        assert_eq!(
            resolve_wrapped_message_width(px(25.3), px(240.0), false),
            px(26.0)
        );
        assert_eq!(
            resolve_wrapped_message_width(px(239.8), px(240.0), false),
            px(240.0)
        );
        assert_eq!(
            resolve_wrapped_message_width(px(0.0), px(240.0), false),
            px(1.0)
        );
        assert_eq!(
            resolve_wrapped_message_width(px(80.0), px(282.0), true),
            px(282.0)
        );
    }

    #[test]
    fn chat_header_places_trash_button_leftmost_when_visible() {
        assert_eq!(
            chat_header_actions(true),
            &[
                ChatHeaderAction::Clear,
                ChatHeaderAction::Settings,
                ChatHeaderAction::TogglePresentation,
            ]
        );
        assert_eq!(
            chat_header_actions(false),
            &[
                ChatHeaderAction::Settings,
                ChatHeaderAction::TogglePresentation,
            ]
        );
    }

    #[test]
    fn normalize_message_text_converts_crlf_and_cr() {
        assert_eq!(
            normalize_message_text("a\r\nb\rc\nd").as_ref(),
            "a\nb\nc\nd"
        );
        assert_eq!(
            normalize_message_text("そのまま\nテキスト").as_ref(),
            "そのまま\nテキスト"
        );
    }
}
