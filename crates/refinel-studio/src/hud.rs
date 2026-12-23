use crate::backend::{ConnectionState, InspectorPresentation, RightDockTab, StudioClientState};
use crate::icons::Icon;
use crate::motion::{MotionStore, SpringSpec};
use crate::theme::ResolvedTheme;
use crate::widgets::{self, SegmentStyle};
use gpui::{AnyElement, FontWeight, MouseButton, Window, div, prelude::*, px};
use std::rc::Rc;

pub struct ScreenSwitcherCallbacks {
    pub on_select_screen: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_navigate_back: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
}

/// Renders the floating screen switcher pill when an app defines multiple screens.
/// Follows the zero-border soft-surface HUD design language.
pub fn render_screen_switcher(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    available_width: f32,
    callbacks: &ScreenSwitcherCallbacks,
) -> Option<AnyElement> {
    if client.is_comparing_variants() {
        return None;
    }
    let snap = client.snapshot.as_ref()?;
    if snap.screens.len() <= 1 {
        return None;
    }

    let compact = available_width < 420.0;
    let item_gap = if compact { 4.0 } else { 6.0 };
    let pad_x = if compact { 7.0 } else { 9.0 };
    let pad_y = if compact { 5.0 } else { 6.0 };
    let btn_h = if compact { 23.0 } else { 25.0 };
    let btn_font = if compact { 11.0 } else { 11.5 };
    let icon_btn_size = if compact { 22.0 } else { 24.0 };

    let mut pill = div()
        .id("refinel_screen_switcher")
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(item_gap))
        .px(px(pad_x))
        .py(px(pad_y))
        .rounded(px(18.0))
        .bg(theme.hud_surface)
        .shadow(theme.hud_shadows())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

    if snap.can_go_back {
        let on_back = Rc::clone(&callbacks.on_navigate_back);
        pill = pill.child(widgets::icon_circle_button(
            "hud_screen_back",
            Icon::ArrowLeft,
            icon_btn_size,
            false,
            true,
            theme,
            move |window, cx| on_back(window, cx),
        ));
    }

    for (idx, screen_name) in snap.screens.iter().enumerate() {
        let is_active = *screen_name == snap.screen;
        let on_select = Rc::clone(&callbacks.on_select_screen);
        let target_name = screen_name.clone();
        pill = pill.child(widgets::pill_button(
            format!("hud_screen_tab_{idx}"),
            screen_name.clone(),
            None,
            is_active,
            true,
            true,
            None,
            btn_h,
            btn_font,
            theme,
            move |window, cx| on_select(target_name.clone(), window, cx),
        ));
    }

    Some(pill.into_any_element())
}

pub struct HudCallbacks {
    pub on_set_edit_mode: Rc<dyn Fn(bool, &mut Window, &mut gpui::App)>,
    pub on_dismiss_comparison: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_undo: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_redo: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_cycle_theme: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_mock: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_workspace_picker: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_edit_panel: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
}

/// Renders the floating translucent corner HUD pill (ZERO borders, soft multi-layer shadow).
pub fn render_floating_hud(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    available_width: f32,
    workspace_picker_open: bool,
    callbacks: &HudCallbacks,
) -> AnyElement {
    let is_comparing = client.is_comparing_variants();
    let compact = available_width < 332.0;
    let item_gap = if compact { 4.5 } else { 7.0 };
    let pad_x = if compact { 7.0 } else { 10.0 };
    let pad_y = if compact { 5.0 } else { 6.0 };
    let icon_btn_size = if compact { 22.0 } else { 24.0 };
    let mode_w = if compact { 78.0 } else { 96.0 };
    let mode_h = if compact { 23.0 } else { 25.0 };
    let mode_font = if compact { 11.0 } else { 11.5 };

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
        .gap(px(item_gap))
        .px(px(pad_x))
        .py(px(pad_y))
        .rounded(px(18.0))
        .bg(theme.hud_surface)
        .shadow(theme.hud_shadows())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .w(px(if compact { 7.0 } else { 8.0 }))
                .h(px(if compact { 7.0 } else { 8.0 }))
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
            mode_h,
            mode_font,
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
            mode_w,
            mode_h,
            mode_font,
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

    let on_workspace_picker = Rc::clone(&callbacks.on_toggle_workspace_picker);
    pill = pill.child(widgets::icon_circle_button(
        "hud_workspace_picker",
        Icon::Columns,
        icon_btn_size,
        workspace_picker_open,
        !is_comparing,
        theme,
        move |window, cx| on_workspace_picker(window, cx),
    ));

    // Edit panel toggle: opens the docked `要素 / スタイル / テーマ` editor even without a selection.
    let edit_panel_active = !is_comparing
        && client.presentation == InspectorPresentation::SidePanel
        && client.right_dock_tab == RightDockTab::Edit
        && client.inspector_is_docked(false);
    let on_edit_panel = Rc::clone(&callbacks.on_toggle_edit_panel);
    pill = pill.child(widgets::icon_circle_button(
        "hud_edit_panel",
        Icon::Edit,
        icon_btn_size,
        edit_panel_active,
        !is_comparing,
        theme,
        move |window, cx| on_edit_panel(window, cx),
    ));

    pill.into_any_element()
}
