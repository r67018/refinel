use crate::backend::StudioClientState;
use crate::fonts::FontCatalog;
use crate::icons::{Icon, lucide_icon};
use crate::motion::MotionStore;
use crate::text_input::StudioTextInput;
use crate::theme::ResolvedTheme;
use crate::widgets::{self, SegmentStyle};
use fixir_server::{AiBackendKind, AiConfig, ChatRole, CliPreset, ToolExecutionRecord, ToolRunStatus};
use gpui::{
    AnyElement, Entity, FontWeight, MouseButton, ScrollHandle, Window, div, prelude::*, px,
};
use std::rc::Rc;

pub const CHAT_PANEL_WIDTH: f32 = 356.0;

pub struct ChatPanelInputs<'a> {
    pub chat_input: &'a Entity<StudioTextInput>,
    pub cli_command: &'a Entity<StudioTextInput>,
    pub cli_resume: &'a Entity<StudioTextInput>,
    pub model: &'a Entity<StudioTextInput>,
    pub api_key: &'a Entity<StudioTextInput>,
    pub openai_base_url: &'a Entity<StudioTextInput>,
}

pub struct ChatPanelCallbacks {
    pub on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_clear: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_cancel: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_send_prompt: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_settings: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_select_backend: Rc<dyn Fn(AiBackendKind, &mut Window, &mut gpui::App)>,
    pub on_select_cli_preset: Rc<dyn Fn(CliPreset, &mut Window, &mut gpui::App)>,
    pub on_select_model_preset: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_key_visibility: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_save_settings: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
}

/// Built-in In-App AI Chat floating panel (borderless elevated surface, NEVER shrinks app canvas).
#[allow(clippy::too_many_arguments)]
pub fn render_chat_panel(
    client: &StudioClientState,
    config_draft: &AiConfig,
    api_key_visible: bool,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    inputs: &ChatPanelInputs<'_>,
    scroll_handle: &ScrollHandle,
    settings_scroll: &ScrollHandle,
    height: f32,
    can_send: bool,
    current_draft: String,
    callbacks: &ChatPanelCallbacks,
) -> AnyElement {
    let on_close = Rc::clone(&callbacks.on_close);
    let on_clear = Rc::clone(&callbacks.on_clear);
    let on_toggle_settings_btn = Rc::clone(&callbacks.on_toggle_settings);
    let on_toggle_settings_pill = Rc::clone(&callbacks.on_toggle_settings);

    let configured = client.ai_config.is_active_backend_configured();
    let provider_dot = if configured {
        theme.status_green
    } else {
        theme.status_orange
    };
    let provider_label = truncate_badge(&client.ai_config.active_badge_label(), 22);

    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .px(px(14.0))
        .pt(px(12.0))
        .pb(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .child(lucide_icon(Icon::Sparkles, 14.0, theme.accent))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(if client.ai_settings_open {
                            "AI接続設定"
                        } else {
                            "AI編集"
                        }),
                ),
        );

    let mut header_actions = div().flex().flex_row().items_center().gap(px(5.0));

    if !client.ai_settings_open {
        let hover_bg = theme.control_hover;
        header_actions = header_actions.child(
            div()
                .id("chat_provider_badge")
                .rounded_full()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle_settings_pill(window, cx);
                })
                .child(widgets::status_dot_pill(
                    provider_dot,
                    provider_label,
                    false,
                    fonts.mono(),
                    theme,
                )),
        );
    }

    header_actions = header_actions.child(widgets::icon_circle_button(
        "chat_settings_toggle",
        Icon::Settings,
        24.0,
        client.ai_settings_open,
        true,
        theme,
        move |window, cx| on_toggle_settings_btn(window, cx),
    ));

    if !client.ai_settings_open && (!client.chat_messages.is_empty() || client.chat_session_active)
    {
        header_actions = header_actions.child(widgets::icon_circle_button(
            "chat_clear",
            Icon::Trash,
            24.0,
            false,
            true,
            theme,
            move |window, cx| on_clear(window, cx),
        ));
    }

    header_actions = header_actions.child(widgets::icon_circle_button(
        "chat_close",
        Icon::CloseX,
        24.0,
        false,
        true,
        theme,
        move |window, cx| on_close(window, cx),
    ));
    header = header.child(header_actions);

    let mut panel = div()
        .id("fixir_ai_chat_panel")
        .flex()
        .flex_col()
        .w(px(CHAT_PANEL_WIDTH))
        .h(px(height))
        .rounded(px(16.0))
        .bg(theme.popover_surface)
        .shadow(theme.popover_shadows())
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(header);

    if client.ai_settings_open {
        panel = panel.child(render_settings_body(
            config_draft,
            api_key_visible,
            theme,
            fonts,
            motion,
            inputs,
            settings_scroll,
            callbacks,
        ));
        return panel.into_any_element();
    }

    // Selected element & active session context strip (single clean horizontal row)
    let has_selected = client.selected_node().is_some();
    if has_selected || client.chat_session_active {
        let mut ctx_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .px(px(14.0))
            .pb(px(8.0));

        if let Some(node) = client.selected_node() {
            ctx_row = ctx_row.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .h(px(20.0))
                    .px(px(8.0))
                    .rounded_full()
                    .bg(theme.badge_fill)
                    .child(lucide_icon(
                        Icon::for_node_kind(&node.kind),
                        11.0,
                        theme.text_secondary,
                    ))
                    .child(
                        div()
                            .font_family(fonts.mono())
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(node.id.clone()),
                    ),
            );
        }

        if client.chat_session_active {
            ctx_row = ctx_row.child(widgets::status_dot_pill(
                theme.accent,
                "会話継続中",
                false,
                fonts.mono(),
                theme,
            ));
        }

        panel = panel.child(ctx_row);
    }

    // Scrollable message history (explicit panel width + min_w_0 prevents Taffy MinContent text overflow)
    let mut messages_inner = div()
        .flex()
        .flex_col()
        .w(px(CHAT_PANEL_WIDTH))
        .max_w(px(CHAT_PANEL_WIDTH))
        .min_w_0()
        .overflow_hidden()
        .px(px(12.0))
        .py(px(6.0))
        .gap(px(8.0));

    if client.chat_messages.is_empty() && !client.chat_busy {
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
                    .child("デザイン変更を指示"),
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
                            .flex_shrink()
                            .max_w(px(262.0))
                            .min_w_0()
                            .overflow_hidden()
                            .px(px(11.0))
                            .py(px(8.0))
                            .rounded(px(12.0))
                            .bg(theme.accent)
                            .shadow(theme.pill_shadows())
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_normal()
                                    .text_size(px(12.5))
                                    .line_height(px(17.5))
                                    .text_color(theme.on_accent)
                                    .child(msg.content.clone()),
                            ),
                    )
            } else {
                let mut card = div()
                    .w(px(304.0))
                    .max_w(px(304.0))
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .px(px(11.0))
                    .py(px(9.0))
                    .rounded(px(12.0))
                    .bg(theme.card_surface)
                    .shadow(theme.card_shadows(false));

                if !msg.tool_calls.is_empty() {
                    card = card.child(render_tool_pills(&msg.tool_calls, fonts, theme));
                } else if let Some(ref summary) = msg.tool_summary {
                    card = card.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .flex_row()
                            .child(widgets::status_dot_pill(
                                theme.status_green,
                                truncate_badge(summary, 28),
                                false,
                                fonts.mono(),
                                theme,
                            )),
                    );
                }

                card = card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_normal()
                        .text_size(px(12.5))
                        .line_height(px(17.5))
                        .text_color(theme.text_primary)
                        .child(msg.content.clone()),
                );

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
            .w(px(304.0))
            .max_w(px(304.0))
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(11.0))
            .py(px(9.0))
            .rounded(px(12.0))
            .bg(theme.card_surface)
            .shadow(theme.card_shadows(false));

        if !client.chat_active_tools.is_empty() {
            live_card = live_card.child(render_tool_pills(&client.chat_active_tools, fonts, theme));
        }

        let live_text = if client.chat_streaming_text.trim().is_empty() {
            if client.chat_active_tools.is_empty() {
                "応答を待機中..."
            } else {
                "ツールを実行中..."
            }
        } else {
            client.chat_streaming_text.as_str()
        };

        live_card = live_card.child(
            div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .whitespace_normal()
                .text_size(px(12.5))
                .line_height(px(17.5))
                .text_color(if client.chat_streaming_text.trim().is_empty() {
                    theme.text_secondary
                } else {
                    theme.text_primary
                })
                .child(live_text.to_string()),
        );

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
        .track_scroll(scroll_handle)
        .child(messages_inner);

    // Quick-action suggestion chips
    let quick_chips: [(&str, &str); 3] = [
        ("大きく", "サイズを大きくして"),
        ("2案比較", "2案比較して"),
        ("検証", "検証して"),
    ];
    let mut chip_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .px(px(12.0))
        .pt(px(6.0))
        .pb(px(8.0));

    for (label, prompt) in quick_chips {
        let on_chip = Rc::clone(&callbacks.on_send_prompt);
        let p = prompt.to_string();
        chip_row = chip_row.child(widgets::pill_button(
            format!("chat_chip:{label}"),
            label,
            None,
            false,
            !client.chat_busy,
            true,
            None,
            24.0,
            11.0,
            theme,
            move |window, cx| on_chip(p.clone(), window, cx),
        ));
    }

    // Composer row + icon-only Send / Stop circular button
    let on_send_btn = Rc::clone(&callbacks.on_send_prompt);
    let on_cancel_btn = Rc::clone(&callbacks.on_cancel);

    let action_btn = if client.chat_busy {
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
            let hover_bg = theme.accent_hover;
            btn = btn
                .shadow(theme.pill_shadows())
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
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
        .items_center()
        .gap(px(6.0))
        .w_full()
        .px(px(12.0))
        .pb(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .rounded(px(9.0))
                .bg(input_surface(theme))
                .child(inputs.chat_input.clone()),
        )
        .child(action_btn);

    panel
        .child(messages_col)
        .child(chip_row)
        .child(send_row)
        .into_any_element()
}

fn render_tool_pills(
    tools: &[ToolExecutionRecord],
    fonts: &FontCatalog,
    theme: &ResolvedTheme,
) -> AnyElement {
    let mut row = div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(5.0));
    for tool in tools {
        let dot = match tool.status {
            ToolRunStatus::Running => theme.status_orange,
            ToolRunStatus::Success => theme.status_green,
            ToolRunStatus::Error => theme.status_red,
        };
        let label = match tool.status {
            ToolRunStatus::Running => format!("{} 実行中", tool.detail),
            ToolRunStatus::Success => tool.detail.clone(),
            ToolRunStatus::Error => format!("{} 再試行", tool.detail),
        };
        row = row.child(
            div()
                .max_w_full()
                .overflow_hidden()
                .child(widgets::status_dot_pill(
                    dot,
                    truncate_badge(&label, 26),
                    true,
                    fonts.mono(),
                    theme,
                )),
        );
    }
    row.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_settings_body(
    draft: &AiConfig,
    api_key_visible: bool,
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
        &["CLI", "Anthropic", "OpenAI", "Gemini"],
        draft.backend.index(),
        CHAT_PANEL_WIDTH - 28.0,
        28.0,
        11.0,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| on_backend(AiBackendKind::from_index(idx), window, cx),
    );

    let mut content = div()
        .flex()
        .flex_col()
        .w(px(CHAT_PANEL_WIDTH))
        .max_w(px(CHAT_PANEL_WIDTH))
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
            content = content
                .child(setting_field("テンプレート", preset_row, theme))
                .child(setting_field(
                    "コマンド",
                    input_box(inputs.cli_command, theme),
                    theme,
                ))
                .child(setting_field(
                    "継続コマンド",
                    input_box(inputs.cli_resume, theme),
                    theme,
                ))
                .child(render_model_section(draft, inputs.model, theme, callbacks));
        }
        AiBackendKind::AnthropicApi | AiBackendKind::OpenAiApi | AiBackendKind::GeminiApi => {
            let toggle_vis = Rc::clone(&callbacks.on_toggle_key_visibility);
            let key_row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .w_full()
                .child(div().flex_1().min_w_0().child(input_box(inputs.api_key, theme)))
                .child(widgets::pill_button(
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
                ));

            content = content
                .child(render_model_section(draft, inputs.model, theme, callbacks))
                .child(setting_field("APIキー", key_row, theme));

            if draft.backend == AiBackendKind::OpenAiApi {
                content = content.child(setting_field(
                    "エンドポイント",
                    input_box(inputs.openai_base_url, theme),
                    theme,
                ));
            }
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
    let on_save = Rc::clone(&callbacks.on_save_settings);

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .bg(theme.popover_surface)
        .child(widgets::status_dot_pill(
            status_dot,
            status_text,
            false,
            fonts.mono(),
            theme,
        ))
        .child(widgets::pill_button(
            "ai_settings_save_btn",
            "保存",
            Some(Icon::Check),
            true,
            true,
            false,
            Some(74.0),
            28.0,
            11.5,
            theme,
            move |window, cx| on_save(window, cx),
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
    draft: &AiConfig,
    model_input: &Entity<StudioTextInput>,
    theme: &ResolvedTheme,
    callbacks: &ChatPanelCallbacks,
) -> AnyElement {
    let suggestions = draft.model_suggestions_for_active();
    let active_model = draft.active_model().trim();

    let mut chips = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(5.0));

    for &preset in suggestions {
        let on_pick = Rc::clone(&callbacks.on_select_model_preset);
        let label = if preset.is_empty() { "既定" } else { preset };
        let value = preset.to_string();
        let selected = active_model == preset;
        chips = chips.child(widgets::pill_button(
            format!("ai_model_chip:{label}"),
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

    let body = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w_full()
        .child(chips)
        .child(input_box(model_input, theme));

    setting_field("モデル", body, theme)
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

fn truncate_badge(text: &str, max_chars: usize) -> String {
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
