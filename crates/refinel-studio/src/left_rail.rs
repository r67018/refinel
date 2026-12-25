use crate::backend::{LeftDrawerKind, StudioClientState};
use crate::icons::catalog_icon;
use crate::theme::ResolvedTheme;
use gpui::{
    AnyElement, BoxShadow, Context, FontWeight, Hsla, MouseButton, SharedString, Window, div,
    prelude::*, px,
};
use std::rc::Rc;

pub const LEFT_RAIL_WIDTH: f32 = 44.0;

pub struct LeftRailCallbacks {
    pub on_toggle_drawer: Rc<dyn Fn(LeftDrawerKind, &mut Window, &mut gpui::App)>,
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

/// Renders the slim vertical tool rail anchored at the left edge of Studio.
/// Shows icons only; labels appear in hover tooltips.
/// Zero borders: relies strictly on surface contrast and subtle active fills.
pub fn render_left_tool_rail(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    callbacks: &LeftRailCallbacks,
) -> AnyElement {
    let is_comparing = client.is_comparing_variants();
    let enabled = !is_comparing;
    let active_drawer = if is_comparing {
        LeftDrawerKind::None
    } else {
        client.left_drawer
    };

    let make_btn = |id: &'static str, kind: LeftDrawerKind, icon_name: &'static str| {
        let active = active_drawer == kind;
        let on_toggle = Rc::clone(&callbacks.on_toggle_drawer);
        rail_button(
            id,
            kind.title(),
            catalog_icon(icon_name, 16.5, rail_fg(active, enabled, theme)).into_any_element(),
            active,
            enabled,
            theme,
            move |w, cx| on_toggle(kind, w, cx),
        )
    };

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
        .child(make_btn(
            "left_rail_screens",
            LeftDrawerKind::Screens,
            "smartphone",
        ))
        .child(make_btn(
            "left_rail_components",
            LeftDrawerKind::Components,
            "component",
        ))
        .child(div().h(px(6.0)).flex_shrink_0())
        .child(make_btn(
            "left_rail_styles",
            LeftDrawerKind::Styles,
            "paintbrush",
        ))
        .child(make_btn(
            "left_rail_theme",
            LeftDrawerKind::Theme,
            "palette",
        ))
        .child(make_btn(
            "left_rail_assets",
            LeftDrawerKind::Assets,
            "images",
        ))
        .into_any_element()
}

fn rail_fg(active: bool, enabled: bool, theme: &ResolvedTheme) -> Hsla {
    if !enabled {
        theme.text_tertiary
    } else if active {
        theme.on_accent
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
    enabled: bool,
    theme: &ResolvedTheme,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let bg = if active && enabled {
        theme.accent
    } else {
        gpui::transparent_black()
    };
    let hover_bg = if active && enabled {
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
