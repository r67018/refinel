use crate::backend::{LeftDrawerKind, StudioClientState};
use crate::icons::{Icon, catalog_icon, lucide_icon};
use crate::theme::ResolvedTheme;
use gpui::{
    AnyElement, BoxShadow, Context, FontWeight, Hsla, MouseButton, SharedString, Window, div,
    prelude::*, px,
};
use std::rc::Rc;

pub const LEFT_RAIL_WIDTH: f32 = 44.0;

pub struct LeftRailCallbacks {
    pub on_select_operate: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_select_edit: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_screens: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_components: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
}

struct RailTooltip {
    label: &'static str,
    bg: Hsla,
    text: Hsla,
    shadows: Vec<BoxShadow>,
}

impl Render for RailTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(8.0))
            .bg(self.bg)
            .shadow(self.shadows.clone())
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.text)
            .whitespace_nowrap()
            .child(self.label)
    }
}

/// Renders a borderless Studio tooltip view with the given label.
pub fn build_studio_tooltip(
    label: &'static str,
    theme: &ResolvedTheme,
) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let mut bg = theme.popover_surface;
    bg.a = 1.0;
    let text = theme.text_primary;
    let shadows = theme.popover_shadows();
    move |_window, cx| {
        let shadows = shadows.clone();
        cx.new(move |_| RailTooltip {
            label,
            bg,
            text,
            shadows,
        })
        .into()
    }
}

/// Renders the slim 4-icon vertical tool rail anchored at the left edge of Studio.
/// Shows icons only; labels appear in hover tooltips.
/// Zero borders: relies strictly on surface contrast and subtle active fills.
pub fn render_left_tool_rail(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    callbacks: &LeftRailCallbacks,
) -> AnyElement {
    let is_comparing = client.is_comparing_variants();
    let is_edit = client.is_edit_mode();
    let screens_open = !is_comparing && client.left_drawer == LeftDrawerKind::Screens;
    let components_open = !is_comparing && client.left_drawer == LeftDrawerKind::Components;
    let drawer_open = screens_open || components_open;

    let operate_active = !is_comparing && !is_edit;
    let edit_active = !is_comparing && is_edit;

    let on_operate = Rc::clone(&callbacks.on_select_operate);
    let on_edit = Rc::clone(&callbacks.on_select_edit);
    let on_screens = Rc::clone(&callbacks.on_toggle_screens);
    let on_components = Rc::clone(&callbacks.on_toggle_components);

    div()
        .id("refinel_left_tool_rail")
        .w(px(LEFT_RAIL_WIDTH))
        .h_full()
        .flex_shrink_0()
        .py(px(10.0))
        .px(px(4.0))
        .bg(theme.side_panel_surface)
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(rail_button(
            "left_rail_operate",
            "操作",
            lucide_icon(
                Icon::Play,
                16.5,
                rail_fg(operate_active, !drawer_open, !is_comparing, theme),
            )
            .into_any_element(),
            operate_active,
            !drawer_open,
            !is_comparing,
            theme,
            move |w, cx| on_operate(w, cx),
        ))
        .child(rail_button(
            "left_rail_edit",
            "編集",
            lucide_icon(
                Icon::Edit,
                16.5,
                rail_fg(edit_active, !drawer_open, !is_comparing, theme),
            )
            .into_any_element(),
            edit_active,
            !drawer_open,
            !is_comparing,
            theme,
            move |w, cx| on_edit(w, cx),
        ))
        .child(div().h(px(10.0)).flex_shrink_0())
        .child(rail_button(
            "left_rail_screens",
            "画面",
            catalog_icon(
                "smartphone",
                16.5,
                rail_fg(screens_open, true, !is_comparing, theme),
            )
            .into_any_element(),
            screens_open,
            true,
            !is_comparing,
            theme,
            move |w, cx| on_screens(w, cx),
        ))
        .child(rail_button(
            "left_rail_components",
            "部品",
            catalog_icon(
                "component",
                16.5,
                rail_fg(components_open, true, !is_comparing, theme),
            )
            .into_any_element(),
            components_open,
            true,
            !is_comparing,
            theme,
            move |w, cx| on_components(w, cx),
        ))
        .into_any_element()
}

fn rail_fg(active: bool, strong_active: bool, enabled: bool, theme: &ResolvedTheme) -> Hsla {
    if !enabled {
        theme.text_tertiary
    } else if active && strong_active {
        theme.on_accent
    } else if active {
        theme.accent
    } else {
        theme.text_secondary
    }
}

#[allow(clippy::too_many_arguments)]
fn rail_button(
    id: &'static str,
    label: &'static str,
    icon_el: AnyElement,
    active: bool,
    strong_active: bool,
    enabled: bool,
    theme: &ResolvedTheme,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let bg = if active && strong_active && enabled {
        theme.accent
    } else if active && enabled {
        theme.accent.opacity(0.16)
    } else {
        gpui::transparent_black()
    };
    let hover_bg = if active && strong_active && enabled {
        theme.accent
    } else {
        theme.control_fill
    };

    let mut btn = div()
        .id(SharedString::from(id))
        .w(px(36.0))
        .h(px(36.0))
        .rounded(px(10.0))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .tooltip(build_studio_tooltip(label, theme))
        .child(icon_el);

    if enabled {
        btn = btn
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_click(window, cx);
            });
    }

    btn.into_any_element()
}
