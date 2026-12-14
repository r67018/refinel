use crate::backend::{ConnectionState, StudioClientState};
use crate::icons::{Icon, lucide_icon};
use crate::motion::{MotionStore, SpringSpec};
use crate::theme::ResolvedTheme;
use crate::widgets::{self, SegmentStyle};
use gpui::{AnyElement, FontWeight, MouseButton, Window, div, prelude::*, px};
use std::rc::Rc;

pub struct HudCallbacks {
    pub on_set_edit_mode: Rc<dyn Fn(bool, &mut Window, &mut gpui::App)>,
    pub on_dismiss_comparison: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_undo: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_redo: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_cycle_theme: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_mock: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_chat: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
}

/// Renders the floating translucent corner HUD pill (ZERO borders, soft multi-layer shadow).
pub fn render_floating_hud(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    callbacks: &HudCallbacks,
) -> AnyElement {
    let is_comparing = client.is_comparing_variants();
    let dot_color = match client.connection_state {
        ConnectionState::Connected => theme.status_green,
        ConnectionState::Connecting | ConnectionState::Reconnecting { .. } => theme.status_orange,
        ConnectionState::Disconnected => theme.status_red,
    };

    let mut pill = div()
        .id("refinel_floating_hud")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(18.0))
        .bg(theme.hud_surface)
        .shadow(theme.hud_shadows())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .w(px(8.0))
                .h(px(8.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(dot_color),
        );

    if is_comparing {
        let on_dismiss = Rc::clone(&callbacks.on_dismiss_comparison);
        pill = pill.child(widgets::pill_button(
            "hud_dismiss_comp",
            "比較を閉じる",
            None,
            false,
            true,
            true,
            None,
            25.0,
            11.5,
            theme,
            move |window, cx| on_dismiss(window, cx),
        ));
    } else {
        let mode_idx = usize::from(client.is_edit_mode());
        let on_mode = Rc::clone(&callbacks.on_set_edit_mode);
        pill = pill.child(widgets::segmented_control(
            "hud_mode",
            "hud_mode_seg",
            &["操作", "編集"],
            mode_idx,
            96.0,
            25.0,
            11.5,
            true,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| on_mode(idx == 1, window, cx),
        ));

        // Spring-animated Option/Alt momentary badge
        let opt_t = motion.animate(
            "hud_option_badge",
            if client.is_option_held { 1.0 } else { 0.0 },
            SpringSpec::snappy(),
        );
        if opt_t > 0.05 {
            pill = pill.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(4.0))
                    .w(px((30.0 * opt_t).max(1.0)))
                    .h(px(22.0))
                    .rounded_full()
                    .bg(theme.control_fill.opacity(opt_t))
                    .overflow_hidden()
                    .when(opt_t > 0.45, |el| {
                        el.child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded_full()
                                .bg(theme.accent.opacity(opt_t)),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary.opacity(opt_t))
                                .child("⌥"),
                        )
                    }),
            );
        }
    }

    let on_undo = Rc::clone(&callbacks.on_undo);
    pill = pill.child(widgets::icon_circle_button(
        "hud_undo",
        Icon::Undo,
        24.0,
        false,
        client.can_undo,
        theme,
        move |window, cx| on_undo(window, cx),
    ));

    let on_redo = Rc::clone(&callbacks.on_redo);
    pill = pill.child(widgets::icon_circle_button(
        "hud_redo",
        Icon::Redo,
        24.0,
        false,
        client.can_redo,
        theme,
        move |window, cx| on_redo(window, cx),
    ));

    let on_theme = Rc::clone(&callbacks.on_cycle_theme);
    pill = pill.child(widgets::icon_circle_button(
        "hud_theme",
        client.color_scheme_pref.icon(),
        24.0,
        false,
        true,
        theme,
        move |window, cx| on_theme(window, cx),
    ));

    let on_mock = Rc::clone(&callbacks.on_toggle_mock);
    pill = pill.child(widgets::icon_circle_button(
        "hud_mock",
        if client.mock_mode {
            Icon::MockFlask
        } else {
            Icon::OsCube
        },
        24.0,
        client.mock_mode,
        true,
        theme,
        move |window, cx| on_mock(window, cx),
    ));

    // In-App AI Chat toggle pill (`AI` + sparkles icon)
    let on_chat = Rc::clone(&callbacks.on_toggle_chat);
    let chat_active = client.chat_open;
    let chat_bg = if chat_active {
        theme.accent
    } else {
        theme.control_fill
    };
    let chat_hover = if chat_active {
        theme.accent_hover
    } else {
        theme.control_hover
    };
    let chat_fg = if chat_active {
        theme.on_accent
    } else {
        theme.text_primary
    };
    pill = pill.child(
        div()
            .id("hud_ai_chat")
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .h(px(24.0))
            .px(px(9.0))
            .rounded_full()
            .bg(chat_bg)
            .when(chat_active, |el| el.shadow(theme.pill_shadows()))
            .cursor_pointer()
            .hover(move |s| s.bg(chat_hover))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_chat(window, cx);
            })
            .child(lucide_icon(Icon::Sparkles, 12.0, chat_fg))
            .child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(chat_fg)
                    .child("AI"),
            ),
    );

    pill.into_any_element()
}
