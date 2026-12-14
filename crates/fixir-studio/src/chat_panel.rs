use crate::backend::StudioClientState;
use crate::fonts::FontCatalog;
use crate::icons::{Icon, lucide_icon};
use crate::text_input::StudioTextInput;
use crate::theme::ResolvedTheme;
use crate::widgets;
use fixir_server::ChatRole;
use gpui::{
    AnyElement, Entity, FontWeight, MouseButton, ScrollHandle, Window, div, prelude::*, px,
};
use std::rc::Rc;

pub const CHAT_PANEL_WIDTH: f32 = 336.0;

pub struct ChatPanelCallbacks {
    pub on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_clear: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_send_prompt: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
}

/// Built-in In-App AI Chat floating panel (borderless elevated surface, NEVER shrinks app canvas).
#[allow(clippy::too_many_arguments)]
pub fn render_chat_panel(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    chat_input: &Entity<StudioTextInput>,
    scroll_handle: &ScrollHandle,
    height: f32,
    can_send: bool,
    current_draft: String,
    callbacks: &ChatPanelCallbacks,
) -> AnyElement {
    let on_close = Rc::clone(&callbacks.on_close);
    let on_clear = Rc::clone(&callbacks.on_clear);
    let on_send_btn = Rc::clone(&callbacks.on_send_prompt);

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
                        .child("AIチャット"),
                ),
        );

    let mut header_actions = div().flex().flex_row().items_center().gap(px(5.0));
    if !client.chat_messages.is_empty() {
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

    // Selected element context pill (clean neutral pill with node icon — zero stacked subtext!)
    let selected_pill = client.selected_node().map(|node| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(14.0))
            .pb(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .h(px(22.0))
                    .px(px(9.0))
                    .rounded_full()
                    .bg(theme.badge_fill)
                    .child(lucide_icon(
                        Icon::for_node_kind(&node.kind),
                        11.5,
                        theme.text_secondary,
                    ))
                    .child(
                        div()
                            .font_family(fonts.mono())
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(node.id.clone()),
                    ),
            )
    });

    // Scrollable chat message history (inner flex_col prevents vertical flex-shrink!)
    let mut messages_inner = div()
        .flex()
        .flex_col()
        .w_full()
        .px(px(12.0))
        .py(px(6.0))
        .gap(px(8.0));

    if client.chat_messages.is_empty() {
        messages_inner = messages_inner.child(
            div()
                .w_full()
                .py(px(28.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(lucide_icon(Icon::Sparkles, 22.0, theme.text_secondary))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(theme.text_secondary)
                        .child("デザイン変更を指示"),
                ),
        );
    } else {
        for msg in &client.chat_messages {
            let is_user = msg.role == ChatRole::User;
            let bubble = if is_user {
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .child(
                        div()
                            .max_w(px(250.0))
                            .px(px(11.0))
                            .py(px(8.0))
                            .rounded(px(12.0))
                            .bg(theme.accent)
                            .shadow(theme.pill_shadows())
                            .text_size(px(12.5))
                            .line_height(px(17.5))
                            .text_color(theme.on_accent)
                            .child(msg.content.clone()),
                    )
            } else {
                let mut card = div()
                    .max_w(px(278.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .px(px(11.0))
                    .py(px(9.0))
                    .rounded(px(12.0))
                    .bg(theme.card_surface)
                    .shadow(theme.card_shadows(false))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(17.5))
                            .text_color(theme.text_primary)
                            .child(msg.content.clone()),
                    );
                if let Some(ref summary) = msg.tool_summary {
                    card = card.child(
                        div().flex().flex_row().child(widgets::status_dot_pill(
                            theme.status_green,
                            summary.clone(),
                            false,
                            fonts.mono(),
                            theme,
                        )),
                    );
                }
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .justify_start()
                    .child(card)
            };
            messages_inner = messages_inner.child(bubble);
        }
    }

    if client.chat_busy {
        messages_inner = messages_inner.child(
            div()
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .justify_start()
                .child(
                    div()
                        .px(px(11.0))
                        .py(px(8.0))
                        .rounded(px(12.0))
                        .bg(theme.card_surface)
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("処理中..."),
                ),
        );
    }

    let messages_col = div()
        .id("ai_chat_messages_scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .track_scroll(scroll_handle)
        .child(messages_inner);

    // Quick-action suggestion chips (`大きく`, `2案比較`, `検証`)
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

    // Prompt input row + solid accent `送信` button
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
                .bg(if theme.is_dark {
                    theme.card_surface
                } else {
                    theme.recessed_fill
                })
                .child(chat_input.clone()),
        )
        .child(widgets::pill_button(
            "chat_send_btn",
            "送信",
            None,
            can_send && !client.chat_busy,
            can_send && !client.chat_busy,
            false,
            Some(52.0),
            28.0,
            11.5,
            theme,
            move |window, cx| {
                let trimmed = current_draft.trim().to_string();
                if !trimmed.is_empty() {
                    on_send_btn(trimmed, window, cx);
                }
            },
        ));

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

    if let Some(pill) = selected_pill {
        panel = panel.child(pill);
    }

    panel
        .child(messages_col)
        .child(chip_row)
        .child(send_row)
        .into_any_element()
}
