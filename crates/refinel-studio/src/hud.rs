use crate::backend::StudioClientState;
use crate::icons::{Icon, catalog_icon};
use crate::motion::{MotionStore, SpringSpec};
use crate::theme::ResolvedTheme;
use crate::widgets::{self, SegmentStyle};
use gpui::{AnyElement, FontWeight, MouseButton, Window, div, prelude::*, px};
use refinel_server::EditTarget;
use std::rc::Rc;

/// Renders a compact floating back button at top-left during Operate mode when the
/// runtime navigation stack can go back.
pub fn render_back_button_pill(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    on_navigate_back: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
) -> Option<AnyElement> {
    if client.is_comparing_variants()
        || client.is_edit_mode()
        || client.is_component_tab_active()
        || client.is_hover_preview_active()
    {
        return None;
    }
    let snap = client.snapshot.as_ref()?;
    if !snap.can_go_back {
        return None;
    }

    Some(
        div()
            .id("refinel_back_pill")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .px(px(10.0))
            .py(px(6.0))
            .rounded_full()
            .bg(theme.hud_surface)
            .shadow(theme.hud_shadows())
            .cursor_pointer()
            .hover(|s| s.bg(theme.control_hover))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_navigate_back(window, cx);
            })
            .child(crate::icons::lucide_icon(
                Icon::ArrowLeft,
                13.0,
                theme.text_primary,
            ))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_primary)
                    .child("戻る"),
            )
            .into_any_element(),
    )
}

/// Renders a subtle non-intrusive badge while a hover preview is temporarily displayed on the canvas.
pub fn render_hover_preview_badge(target: &EditTarget, theme: &ResolvedTheme) -> AnyElement {
    let icon_name = if target.is_component() {
        "component"
    } else {
        "smartphone"
    };
    div()
        .id("refinel_hover_preview_badge")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .px(px(10.0))
        .py(px(5.5))
        .rounded_full()
        .bg(theme.hud_surface)
        .shadow(theme.hud_shadows())
        .child(catalog_icon(icon_name, 12.0, theme.accent))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_primary)
                .child(format!("プレビュー · {}", target.name())),
        )
        .into_any_element()
}

pub struct HudCallbacks {
    pub on_set_edit_mode: Rc<dyn Fn(bool, &mut Window, &mut gpui::App)>,
    pub on_dismiss_comparison: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_undo: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_redo: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_cycle_theme: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_viewport_menu: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_mock: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
}

/// Renders the floating translucent corner HUD pill (ZERO borders, soft multi-layer shadow).
/// Screen and component drawers live in the left tool rail.
pub fn render_floating_hud(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    available_width: f32,
    viewport_menu_open: bool,
    callbacks: &HudCallbacks,
) -> AnyElement {
    let is_comparing = client.is_comparing_variants();
    let compact = available_width < 368.0;
    let item_gap = if compact { 4.5 } else { 7.0 };
    let pad_x = if compact { 7.0 } else { 10.0 };
    let pad_y = if compact { 5.0 } else { 6.0 };
    let icon_btn_size = if compact { 22.0 } else { 24.0 };
    let mode_w = if compact { 78.0 } else { 96.0 };
    let mode_h = if compact { 23.0 } else { 25.0 };
    let mode_font = if compact { 11.0 } else { 11.5 };

    let mut pill = div()
        .id("refinel_floating_hud")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(item_gap))
        .px(px(pad_x))
        .py(px(pad_y))
        .rounded(px(18.0))
        .bg(theme.hud_surface)
        .shadow(theme.hud_shadows())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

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
            mode_h,
            mode_font,
            theme,
            move |window, cx| on_dismiss(window, cx),
        ));
    } else {
        // Spring-animated Option/Alt momentary badge at the leftmost edge of the HUD pill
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

        let mode_idx = usize::from(client.is_edit_mode());
        let on_mode = Rc::clone(&callbacks.on_set_edit_mode);
        pill = pill.child(widgets::segmented_control(
            "hud_mode",
            "hud_mode_seg",
            &["操作", "編集"],
            mode_idx,
            mode_w,
            mode_h,
            mode_font,
            true,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| on_mode(idx == 1, window, cx),
        ));
    }

    let on_undo = Rc::clone(&callbacks.on_undo);
    pill = pill.child(widgets::icon_circle_button(
        "hud_undo",
        Icon::Undo,
        icon_btn_size,
        false,
        client.can_undo,
        theme,
        move |window, cx| on_undo(window, cx),
    ));

    let on_redo = Rc::clone(&callbacks.on_redo);
    pill = pill.child(widgets::icon_circle_button(
        "hud_redo",
        Icon::Redo,
        icon_btn_size,
        false,
        client.can_redo,
        theme,
        move |window, cx| on_redo(window, cx),
    ));

    let on_theme = Rc::clone(&callbacks.on_cycle_theme);
    pill = pill.child(widgets::icon_circle_button(
        "hud_theme",
        client.color_scheme_pref.icon(),
        icon_btn_size,
        false,
        true,
        theme,
        move |window, cx| on_theme(window, cx),
    ));

    let viewport_enabled = !is_comparing && !client.canvas_is_component_preview();
    let viewport_active =
        viewport_enabled && (client.viewport.is_active() || viewport_menu_open);
    let on_viewport = Rc::clone(&callbacks.on_toggle_viewport_menu);
    pill = pill.child(widgets::icon_circle_button(
        "hud_viewport",
        client.viewport.hud_icon(),
        icon_btn_size,
        viewport_active,
        viewport_enabled,
        theme,
        move |window, cx| on_viewport(window, cx),
    ));

    let on_mock = Rc::clone(&callbacks.on_toggle_mock);
    pill = pill.child(widgets::icon_circle_button(
        "hud_mock",
        if client.mock_mode {
            Icon::MockFlask
        } else {
            Icon::OsCube
        },
        icon_btn_size,
        client.mock_mode,
        true,
        theme,
        move |window, cx| on_mock(window, cx),
    ));

    pill.into_any_element()
}
