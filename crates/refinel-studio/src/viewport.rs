use crate::icons::{Icon, lucide_icon};
use crate::text_input::StudioTextInput;
use crate::theme::{self, ResolvedTheme};
use crate::widgets;
use gpui::{
    AnyElement, Bounds, BoxShadow, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent, Pixels,
    Point, ScrollHandle, SharedString, Window, canvas, div, fill, hsla, point, prelude::*, px,
    size,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;

pub const MIN_VIEWPORT_WIDTH: u32 = 240;
pub const MAX_VIEWPORT_WIDTH: u32 = 2560;
pub const MIN_VIEWPORT_HEIGHT: u32 = 240;
pub const MAX_VIEWPORT_HEIGHT: u32 = 2560;
pub const DEFAULT_RESPONSIVE_WIDTH: u32 = 390;
pub const DEFAULT_RESPONSIVE_HEIGHT: u32 = 844;
pub const VIEWPORT_FRAME_RADIUS: f32 = 14.0;
pub const VIEWPORT_MENU_WIDTH: f32 = 248.0;

const STAGE_PAD_X: f32 = 28.0;
const STAGE_PAD_BOTTOM: f32 = 28.0;
const STAGE_HANDLE_GUTTER: f32 = 18.0;
const STAGE_DOT_STEP: f32 = 20.0;
const STAGE_DOT_SIZE: f32 = 1.5;
const TOOLBAR_SINGLE_ROW_MIN_CANVAS_W: f32 = 540.0;
const TOOLBAR_LABEL_MIN_CANVAS_W: f32 = 670.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ViewportStagePalette {
    pub backdrop: Hsla,
    pub dot: Hsla,
    pub handle: Hsla,
    pub handle_hover: Hsla,
}

/// Dedicated studio mat palette for the responsive viewport stage.
/// Separates the surrounding workspace clearly from both light and dark app backgrounds
/// without drawing borders around the preview frame.
pub(crate) fn viewport_stage_palette(chrome_is_dark: bool) -> ViewportStagePalette {
    if chrome_is_dark {
        ViewportStagePalette {
            backdrop: theme::rgb_u8(50, 56, 70),        // #323846
            dot: theme::rgba_u8(226, 232, 240, 30),
            handle: theme::rgb_u8(122, 130, 148),
            handle_hover: theme::rgba_u8(255, 255, 255, 22),
        }
    } else {
        ViewportStagePalette {
            backdrop: theme::rgb_u8(216, 222, 233),     // #D8DEE9
            dot: theme::rgba_u8(15, 23, 42, 34),
            handle: theme::rgb_u8(136, 146, 164),
            handle_hover: theme::rgba_u8(15, 23, 42, 16),
        }
    }
}

fn viewport_frame_shadows(chrome_is_dark: bool) -> Vec<BoxShadow> {
    if chrome_is_dark {
        vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.56),
                offset: point(px(0.0), px(14.0)),
                blur_radius: px(36.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, 0.36),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(10.0),
                spread_radius: px(0.0),
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: hsla(0.6, 0.25, 0.12, 0.18),
                offset: point(px(0.0), px(12.0)),
                blur_radius: px(32.0),
                spread_radius: px(0.0),
            },
            BoxShadow {
                color: hsla(0.6, 0.25, 0.12, 0.12),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(8.0),
                spread_radius: px(0.0),
            },
        ]
    }
}

fn paint_stage_backdrop(window: &mut Window, bounds: Bounds<Pixels>, palette: ViewportStagePalette) {
    let x0 = f32::from(bounds.origin.x);
    let y0 = f32::from(bounds.origin.y);
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w <= 0.0 || h <= 0.0 {
        return;
    }

    window.paint_quad(fill(bounds, palette.backdrop));

    let x_end = x0 + w - STAGE_DOT_SIZE;
    let y_end = y0 + h - STAGE_DOT_SIZE;
    let mut y = y0 + STAGE_DOT_STEP * 0.5;
    while y < y_end {
        let mut x = x0 + STAGE_DOT_STEP * 0.5;
        while x < x_end {
            window.paint_quad(fill(
                Bounds::new(
                    point(px(x.round()), px(y.round())),
                    size(px(STAGE_DOT_SIZE), px(STAGE_DOT_SIZE)),
                ),
                palette.dot,
            ));
            x += STAGE_DOT_STEP;
        }
        y += STAGE_DOT_STEP;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceCategory {
    Mobile,
    Tablet,
    Desktop,
}

impl DeviceCategory {
    pub const ALL: [Self; 3] = [Self::Mobile, Self::Tablet, Self::Desktop];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mobile => "モバイル",
            Self::Tablet => "タブレット",
            Self::Desktop => "デスクトップ",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Mobile => Icon::Smartphone,
            Self::Tablet => Icon::Tablet,
            Self::Desktop => Icon::Monitor,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewportPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub category: DeviceCategory,
    pub width: u32,
    pub height: u32,
}

pub const VIEWPORT_PRESETS: &[ViewportPreset] = &[
    ViewportPreset {
        id: "iphone_se",
        name: "iPhone SE",
        category: DeviceCategory::Mobile,
        width: 375,
        height: 667,
    },
    ViewportPreset {
        id: "iphone_16",
        name: "iPhone 16",
        category: DeviceCategory::Mobile,
        width: 393,
        height: 852,
    },
    ViewportPreset {
        id: "iphone_16_pro_max",
        name: "iPhone 16 Pro Max",
        category: DeviceCategory::Mobile,
        width: 440,
        height: 956,
    },
    ViewportPreset {
        id: "pixel_9",
        name: "Pixel 9",
        category: DeviceCategory::Mobile,
        width: 412,
        height: 915,
    },
    ViewportPreset {
        id: "ipad_mini",
        name: "iPad mini",
        category: DeviceCategory::Tablet,
        width: 744,
        height: 1133,
    },
    ViewportPreset {
        id: "ipad_air",
        name: "iPad Air",
        category: DeviceCategory::Tablet,
        width: 820,
        height: 1180,
    },
    ViewportPreset {
        id: "desktop_hd",
        name: "デスクトップ",
        category: DeviceCategory::Desktop,
        width: 1280,
        height: 800,
    },
    ViewportPreset {
        id: "desktop_wide",
        name: "ワイド",
        category: DeviceCategory::Desktop,
        width: 1440,
        height: 900,
    },
];

pub fn find_preset(id: &str) -> Option<&'static ViewportPreset> {
    VIEWPORT_PRESETS.iter().find(|p| p.id == id)
}

pub fn clamp_viewport_width(width: u32) -> u32 {
    width.clamp(MIN_VIEWPORT_WIDTH, MAX_VIEWPORT_WIDTH)
}

pub fn clamp_viewport_height(height: u32) -> u32 {
    height.clamp(MIN_VIEWPORT_HEIGHT, MAX_VIEWPORT_HEIGHT)
}

/// Active preview viewport configuration persisted in `StudioSettings`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ViewportConfig {
    /// Default full-canvas preview with no device framing.
    #[default]
    Full,
    /// Free resizable responsive preview frame.
    Responsive { width: u32, height: u32 },
    /// Named device preset, optionally rotated to landscape orientation.
    Preset {
        id: String,
        #[serde(default)]
        landscape: bool,
    },
}

impl ViewportConfig {
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Full)
    }

    pub fn active_preset(&self) -> Option<&'static ViewportPreset> {
        match self {
            Self::Preset { id, .. } => find_preset(id),
            Self::Full | Self::Responsive { .. } => None,
        }
    }

    pub fn active_size(&self) -> Option<(u32, u32)> {
        match self {
            Self::Full => None,
            Self::Responsive { width, height } => {
                Some((clamp_viewport_width(*width), clamp_viewport_height(*height)))
            }
            Self::Preset { id, landscape } => {
                let preset = find_preset(id)?;
                if *landscape {
                    Some((preset.height, preset.width))
                } else {
                    Some((preset.width, preset.height))
                }
            }
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Full => "ウィンドウに合わせる",
            Self::Responsive { .. } => "レスポンシブ",
            Self::Preset { id, .. } => find_preset(id).map_or("レスポンシブ", |p| p.name),
        }
    }

    pub fn hud_icon(&self) -> Icon {
        match self {
            Self::Full => Icon::Devices,
            Self::Responsive { .. } => Icon::Proportions,
            Self::Preset { id, .. } => find_preset(id).map_or(Icon::Devices, |p| {
                if p.id == "desktop_hd" {
                    Icon::Laptop
                } else {
                    p.category.icon()
                }
            }),
        }
    }

    pub fn mode_tag(&self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Responsive { .. } => "responsive",
            Self::Preset { .. } => "preset",
        }
    }

    pub fn rotated(&self) -> Self {
        match self {
            Self::Full => Self::Full,
            Self::Responsive { width, height } => Self::Responsive {
                width: clamp_viewport_width(*height),
                height: clamp_viewport_height(*width),
            },
            Self::Preset { id, landscape } => Self::Preset {
                id: id.clone(),
                landscape: !landscape,
            },
        }
    }

    pub fn with_dimensions(&self, width: u32, height: u32) -> Self {
        Self::Responsive {
            width: clamp_viewport_width(width),
            height: clamp_viewport_height(height),
        }
    }

    pub fn sanitized(self) -> Self {
        match self {
            Self::Full => Self::Full,
            Self::Responsive { width, height } => Self::Responsive {
                width: clamp_viewport_width(width),
                height: clamp_viewport_height(height),
            },
            Self::Preset { id, landscape } => {
                if find_preset(&id).is_some() {
                    Self::Preset { id, landscape }
                } else {
                    Self::Full
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportResizeAxis {
    Width,
    Height,
    Both,
}

/// Resolved geometry for the responsive stage and floating viewport toolbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportStageLayout {
    pub toolbar_on_second_row: bool,
    pub show_toolbar_label: bool,
    pub stage_top_pad: f32,
    pub left_margin: f32,
    pub centered_x: bool,
}

impl ViewportStageLayout {
    pub fn compute(canvas_w: f32, vp_w: u32) -> Self {
        let toolbar_on_second_row = canvas_w < TOOLBAR_SINGLE_ROW_MIN_CANVAS_W;
        let show_toolbar_label =
            toolbar_on_second_row || canvas_w >= TOOLBAR_LABEL_MIN_CANVAS_W;
        let stage_top_pad = if toolbar_on_second_row { 100.0 } else { 58.0 };
        let frame_w = vp_w as f32;
        let inner_avail_w = (canvas_w - STAGE_PAD_X * 2.0).max(0.0);
        let centered_x = frame_w <= inner_avail_w;
        let left_margin = if centered_x {
            ((canvas_w - frame_w) * 0.5).max(STAGE_PAD_X)
        } else {
            STAGE_PAD_X
        };
        Self {
            toolbar_on_second_row,
            show_toolbar_label,
            stage_top_pad,
            left_margin,
            centered_x,
        }
    }
}

pub fn compute_resized_dimensions(
    axis: ViewportResizeAxis,
    start_w: u32,
    start_h: u32,
    dx: f32,
    dy: f32,
    centered_x: bool,
) -> (u32, u32) {
    let x_scale = if centered_x { 2.0 } else { 1.0 };
    let next_w = match axis {
        ViewportResizeAxis::Width | ViewportResizeAxis::Both => {
            let raw = (start_w as f32 + dx * x_scale).round();
            clamp_viewport_width(raw.max(0.0) as u32)
        }
        ViewportResizeAxis::Height => clamp_viewport_width(start_w),
    };
    let next_h = match axis {
        ViewportResizeAxis::Height | ViewportResizeAxis::Both => {
            let raw = (start_h as f32 + dy).round();
            clamp_viewport_height(raw.max(0.0) as u32)
        }
        ViewportResizeAxis::Width => clamp_viewport_height(start_h),
    };
    (next_w, next_h)
}

pub struct ViewportStageCallbacks {
    pub on_start_resize:
        Rc<dyn Fn(ViewportResizeAxis, Point<Pixels>, bool, &mut Window, &mut gpui::App)>,
}

/// Renders the Chrome DevTools-style responsive preview stage around the live canvas tree,
/// complete with borderless elevated device frame and right/bottom/corner drag handles.
#[allow(clippy::too_many_arguments)]
pub fn render_viewport_stage(
    canvas_tree: AnyElement,
    vp_w: u32,
    vp_h: u32,
    layout: ViewportStageLayout,
    active_resize_axis: Option<ViewportResizeAxis>,
    chrome_theme: &ResolvedTheme,
    preview_theme: &ResolvedTheme,
    stage_scroll: &ScrollHandle,
    callbacks: &ViewportStageCallbacks,
) -> AnyElement {
    let right_active = matches!(
        active_resize_axis,
        Some(ViewportResizeAxis::Width | ViewportResizeAxis::Both)
    );
    let bottom_active = matches!(
        active_resize_axis,
        Some(ViewportResizeAxis::Height | ViewportResizeAxis::Both)
    );
    let corner_active = matches!(active_resize_axis, Some(ViewportResizeAxis::Both));

    let on_resize_right = Rc::clone(&callbacks.on_start_resize);
    let on_resize_bottom = Rc::clone(&callbacks.on_start_resize);
    let on_resize_corner = Rc::clone(&callbacks.on_start_resize);
    let centered_x = layout.centered_x;
    let palette = viewport_stage_palette(chrome_theme.is_dark);
    let accent = chrome_theme.accent;
    let grabber = palette.handle;
    let handle_hover = palette.handle_hover;

    let frame = div()
        .id("viewport_device_frame")
        .relative()
        .w(px(vp_w as f32))
        .h(px(vp_h as f32))
        .flex_shrink_0()
        .rounded(px(VIEWPORT_FRAME_RADIUS))
        .bg(preview_theme.canvas_bg)
        .shadow(viewport_frame_shadows(chrome_theme.is_dark))
        .overflow_hidden()
        .child(canvas_tree);

    let right_handle = div()
        .id("viewport_resize_right")
        .flex()
        .items_center()
        .justify_center()
        .w(px(STAGE_HANDLE_GUTTER))
        .h(px(vp_h as f32))
        .flex_shrink_0()
        .cursor_col_resize()
        .rounded(px(6.0))
        .hover(move |s| s.bg(handle_hover))
        .on_mouse_down(
            MouseButton::Left,
            move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_resize_right(ViewportResizeAxis::Width, ev.position, centered_x, window, cx);
            },
        )
        .child(
            div()
                .w(px(4.0))
                .h(px(42.0))
                .rounded_full()
                .bg(if right_active { accent } else { grabber }),
        );

    let bottom_handle = div()
        .id("viewport_resize_bottom")
        .flex()
        .items_center()
        .justify_center()
        .w(px(vp_w as f32))
        .h(px(STAGE_HANDLE_GUTTER))
        .flex_shrink_0()
        .cursor_row_resize()
        .rounded(px(6.0))
        .hover(move |s| s.bg(handle_hover))
        .on_mouse_down(
            MouseButton::Left,
            move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_resize_bottom(
                    ViewportResizeAxis::Height,
                    ev.position,
                    centered_x,
                    window,
                    cx,
                );
            },
        )
        .child(
            div()
                .w(px(42.0))
                .h(px(4.0))
                .rounded_full()
                .bg(if bottom_active { accent } else { grabber }),
        );

    let corner_handle = div()
        .id("viewport_resize_corner")
        .flex()
        .items_center()
        .justify_center()
        .w(px(STAGE_HANDLE_GUTTER))
        .h(px(STAGE_HANDLE_GUTTER))
        .flex_shrink_0()
        .cursor_nwse_resize()
        .rounded(px(6.0))
        .hover(move |s| s.bg(handle_hover))
        .on_mouse_down(
            MouseButton::Left,
            move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_resize_corner(ViewportResizeAxis::Both, ev.position, centered_x, window, cx);
            },
        )
        .child(
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded_full()
                .bg(if corner_active { accent } else { grabber }),
        );

    let stage_content = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .pt(px(layout.stage_top_pad))
        .pb(px(STAGE_PAD_BOTTOM))
        .pl(px(layout.left_margin))
        .pr(px(STAGE_PAD_X))
        .child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .flex_shrink_0()
                .child(frame)
                .child(right_handle),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .child(bottom_handle)
                .child(corner_handle),
        );

    div()
        .relative()
        .w_full()
        .h_full()
        .bg(palette.backdrop)
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    paint_stage_backdrop(window, bounds, palette);
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .id("viewport_stage_scroll")
                .relative()
                .w_full()
                .h_full()
                .overflow_scroll()
                .track_scroll(stage_scroll)
                .child(stage_content),
        )
        .into_any_element()
}

pub struct ViewportToolbarCallbacks {
    pub on_toggle_menu: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_rotate: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_reset_full: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
}

/// Renders the slim floating viewport control pill (`[Device ▾] [W] × [H] [Rotate] [Close]`).
#[allow(clippy::too_many_arguments)]
pub fn render_viewport_toolbar(
    config: &ViewportConfig,
    layout: ViewportStageLayout,
    menu_open: bool,
    width_input: &Entity<StudioTextInput>,
    height_input: &Entity<StudioTextInput>,
    theme: &ResolvedTheme,
    callbacks: &ViewportToolbarCallbacks,
) -> AnyElement {
    let mut bar = div()
        .id("refinel_viewport_toolbar")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .px(px(9.0))
        .py(px(6.0))
        .rounded(px(18.0))
        .bg(theme.hud_surface)
        .shadow(theme.hud_shadows())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

    if layout.show_toolbar_label {
        let on_menu = Rc::clone(&callbacks.on_toggle_menu);
        let fill = if menu_open {
            theme.control_hover
        } else {
            theme.control_fill
        };
        let hover_fill = theme.control_hover;
        bar = bar.child(
            div()
                .id("viewport_toolbar_preset")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .h(px(25.0))
                .px(px(8.5))
                .rounded_full()
                .bg(fill)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_fill))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_menu(window, cx);
                })
                .child(lucide_icon(config.hud_icon(), 12.5, theme.text_primary))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .whitespace_nowrap()
                        .child(config.label()),
                )
                .child(lucide_icon(Icon::ChevronDown, 10.5, theme.text_secondary)),
        );
    }

    let dim_fill = theme.control_fill;
    let dim_hover = theme.control_hover;
    let dim_box = |id: &'static str, input: &Entity<StudioTextInput>| {
        div()
            .id(id)
            .w(px(50.0))
            .h(px(25.0))
            .rounded(px(8.0))
            .bg(dim_fill)
            .hover(move |s| s.bg(dim_hover))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .child(input.clone())
    };

    bar = bar
        .child(dim_box("viewport_width_box", width_input))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_tertiary)
                .child("×"),
        )
        .child(dim_box("viewport_height_box", height_input));

    let on_rotate = Rc::clone(&callbacks.on_rotate);
    bar = bar.child(widgets::icon_circle_button(
        "viewport_rotate",
        Icon::RotateDevice,
        24.0,
        false,
        true,
        theme,
        move |window, cx| on_rotate(window, cx),
    ));

    let on_reset = Rc::clone(&callbacks.on_reset_full);
    bar = bar.child(widgets::icon_circle_button(
        "viewport_reset_full",
        Icon::CloseX,
        24.0,
        false,
        true,
        theme,
        move |window, cx| on_reset(window, cx),
    ));

    bar.into_any_element()
}

pub struct ViewportMenuCallbacks {
    pub on_select_config: Rc<dyn Fn(ViewportConfig, &mut Window, &mut gpui::App)>,
}

/// Renders the floating device preset switcher popover anchored below the top-right HUD.
pub fn render_viewport_menu(
    current: &ViewportConfig,
    last_responsive_size: (u32, u32),
    max_height: f32,
    mono_family: SharedString,
    theme: &ResolvedTheme,
    menu_scroll: &ScrollHandle,
    callbacks: &ViewportMenuCallbacks,
) -> AnyElement {
    let menu_item = |id: String,
                     icon: Icon,
                     label: &'static str,
                     size_text: Option<String>,
                     selected: bool,
                     target: ViewportConfig| {
        let on_sel = Rc::clone(&callbacks.on_select_config);
        let base_bg = if selected {
            theme.accent
        } else {
            gpui::transparent_black()
        };
        let hover_bg = if selected {
            theme.accent_hover
        } else {
            theme.control_fill
        };
        let fg = if selected {
            theme.on_accent
        } else {
            theme.text_primary
        };
        let dim_fg = if selected {
            theme.on_accent.opacity(0.84)
        } else {
            theme.text_secondary
        };

        let mut row = div()
            .id(SharedString::from(id))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .h(px(30.0))
            .px(px(9.0))
            .rounded(px(9.0))
            .bg(base_bg)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_sel(target.clone(), window, cx);
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .min_w_0()
                    .child(lucide_icon(icon, 13.5, fg))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(fg)
                            .whitespace_nowrap()
                            .child(label),
                    ),
            );

        if let Some(dim) = size_text {
            row = row.child(
                div()
                    .font_family(mono_family.clone())
                    .text_size(px(11.0))
                    .text_color(dim_fg)
                    .whitespace_nowrap()
                    .child(dim),
            );
        }
        row
    };

    let (resp_w, resp_h) = match current {
        ViewportConfig::Responsive { width, height } => (
            clamp_viewport_width(*width),
            clamp_viewport_height(*height),
        ),
        _ => (
            clamp_viewport_width(last_responsive_size.0),
            clamp_viewport_height(last_responsive_size.1),
        ),
    };

    let mut list = div()
        .id("viewport_menu_list")
        .flex()
        .flex_col()
        .gap(px(2.0))
        .w_full()
        .max_h(px((max_height - 16.0).max(160.0)))
        .overflow_y_scroll()
        .track_scroll(menu_scroll)
        .child(menu_item(
            "vp_mode_full".to_string(),
            Icon::Maximize,
            "ウィンドウに合わせる",
            None,
            matches!(current, ViewportConfig::Full),
            ViewportConfig::Full,
        ))
        .child(menu_item(
            "vp_mode_responsive".to_string(),
            Icon::Proportions,
            "レスポンシブ",
            Some(format!("{resp_w} × {resp_h}")),
            matches!(current, ViewportConfig::Responsive { .. }),
            ViewportConfig::Responsive {
                width: resp_w,
                height: resp_h,
            },
        ));

    for category in DeviceCategory::ALL {
        list = list.child(
            div()
                .pt(px(8.0))
                .pb(px(2.0))
                .px(px(9.0))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_tertiary)
                .child(category.label()),
        );
        for preset in VIEWPORT_PRESETS
            .iter()
            .filter(|p| p.category == category)
        {
            let selected = matches!(current, ViewportConfig::Preset { id, .. } if id == preset.id);
            let icon = if preset.id == "desktop_hd" {
                Icon::Laptop
            } else {
                preset.category.icon()
            };
            list = list.child(menu_item(
                format!("vp_preset:{}", preset.id),
                icon,
                preset.name,
                Some(format!("{} × {}", preset.width, preset.height)),
                selected,
                ViewportConfig::Preset {
                    id: preset.id.to_string(),
                    landscape: false,
                },
            ));
        }
    }

    div()
        .id("refinel_viewport_menu")
        .w(px(VIEWPORT_MENU_WIDTH))
        .p(px(8.0))
        .rounded(px(14.0))
        .bg(theme.popover_surface)
        .shadow(theme.popover_shadows())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(list)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_resolution_and_rotation_work() {
        let cfg = ViewportConfig::Preset {
            id: "iphone_se".to_string(),
            landscape: false,
        };
        assert!(cfg.is_active());
        assert_eq!(cfg.active_size(), Some((375, 667)));
        assert_eq!(cfg.label(), "iPhone SE");
        assert_eq!(cfg.hud_icon(), Icon::Smartphone);

        let rotated = cfg.rotated();
        assert_eq!(rotated.active_size(), Some((667, 375)));
        assert_eq!(rotated.label(), "iPhone SE");

        let back = rotated.rotated();
        assert_eq!(back.active_size(), Some((375, 667)));
    }

    #[test]
    fn responsive_clamps_and_sanitizes_unknown_presets() {
        let tiny = ViewportConfig::Responsive {
            width: 50,
            height: 9999,
        }
        .sanitized();
        assert_eq!(
            tiny.active_size(),
            Some((MIN_VIEWPORT_WIDTH, MAX_VIEWPORT_HEIGHT))
        );

        let unknown = ViewportConfig::Preset {
            id: "unknown_device".to_string(),
            landscape: false,
        }
        .sanitized();
        assert_eq!(unknown, ViewportConfig::Full);
        assert_eq!(unknown.active_size(), None);
    }

    #[test]
    fn stage_layout_centers_fitting_frames_and_left_aligns_overflowing_frames() {
        let mobile = ViewportStageLayout::compute(920.0, 375);
        assert!(!mobile.toolbar_on_second_row);
        assert!(mobile.show_toolbar_label);
        assert!(mobile.centered_x);
        assert!((mobile.left_margin - 272.5).abs() < 1e-3);

        let desktop = ViewportStageLayout::compute(920.0, 1280);
        assert!(!desktop.centered_x);
        assert_eq!(desktop.left_margin, STAGE_PAD_X);

        let narrow = ViewportStageLayout::compute(460.0, 375);
        assert!(narrow.toolbar_on_second_row);
        assert!(narrow.show_toolbar_label);
        assert_eq!(narrow.stage_top_pad, 100.0);
    }

    #[test]
    fn resize_drag_accounts_for_centered_vs_left_aligned_frames() {
        // Centered: dragging right edge +20px widens symmetrically by +40px so handle tracks cursor
        assert_eq!(
            compute_resized_dimensions(ViewportResizeAxis::Width, 400, 700, 20.0, 15.0, true),
            (440, 700)
        );
        // Left-aligned: dragging right edge +20px widens by +20px
        assert_eq!(
            compute_resized_dimensions(ViewportResizeAxis::Width, 1000, 700, 20.0, 15.0, false),
            (1020, 700)
        );
        // Both axes with clamping
        assert_eq!(
            compute_resized_dimensions(ViewportResizeAxis::Both, 300, 300, -200.0, -200.0, false),
            (MIN_VIEWPORT_WIDTH, MIN_VIEWPORT_HEIGHT)
        );
    }

    #[test]
    fn stage_palette_separates_backdrop_from_light_and_dark_app_canvases() {
        let dark_stage = viewport_stage_palette(true);
        let dark_bg: gpui::Rgba = dark_stage.backdrop.into();
        let dark_app: gpui::Rgba = theme::ResolvedTheme::for_dark(true).canvas_bg.into();
        // Distinct mid-dark studio mat stays visibly lighter than dark app canvases (#0F172A / #202124)
        // and visibly darker than light app canvases (#F8FAFC / #FFFFFF).
        assert!(dark_bg.r > dark_app.r + 0.08);
        assert!(dark_bg.r < 0.35);

        let light_stage = viewport_stage_palette(false);
        let light_bg: gpui::Rgba = light_stage.backdrop.into();
        let light_app: gpui::Rgba = theme::ResolvedTheme::for_dark(false).canvas_bg.into();
        // Recessed light studio mat stays visibly darker than light app canvases (#F8FAFC / #FFFFFF).
        assert!(light_bg.r < light_app.r - 0.08);
        assert!(light_bg.r > 0.75);
    }

    #[test]
    fn viewport_config_serde_roundtrip() {
        let cases = [
            ViewportConfig::Full,
            ViewportConfig::Responsive {
                width: 480,
                height: 720,
            },
            ViewportConfig::Preset {
                id: "ipad_air".to_string(),
                landscape: true,
            },
        ];
        for cfg in cases {
            let json = serde_json::to_string(&cfg).expect("serialize viewport config");
            let parsed: ViewportConfig =
                serde_json::from_str(&json).expect("deserialize viewport config");
            assert_eq!(parsed, cfg);
        }
    }
}
