use crate::icons::{Icon, lucide_icon};
use crate::motion::{MotionStore, SpringSpec};
use crate::theme::{self, ResolvedTheme};
use gpui::{
    Bounds, ColorSpace, Corners, FontWeight, Hsla, MouseButton, MouseDownEvent, PathBuilder,
    Pixels, SharedString, Window, canvas, div, fill, linear_color_stop, linear_gradient, point,
    prelude::*, px, size,
};
use refinel_core::{AnimationKeyframe, CubicBezier};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentStyle {
    /// Solid Apple Blue thumb with pure white text (HUD `操作`/`編集`, font presets).
    Accent,
    /// Subtle elevated neutral thumb (3-way token switch).
    Elevated,
}

/// SwiftUI-faithful borderless segmented control with spring-sliding pill thumb.
#[allow(clippy::too_many_arguments)]
pub fn segmented_control(
    id_prefix: &'static str,
    anim_key: &str,
    labels: &[&str],
    selected_index: usize,
    width: f32,
    height: f32,
    font_size: f32,
    capsule: bool,
    style: SegmentStyle,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    on_select: impl Fn(usize, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let count = labels.len().max(1);
    let clamped = selected_index.min(count - 1);
    let animated_idx = motion.animate(anim_key, clamped as f32, SpringSpec::swiftui_default());
    let pad = 2.5_f32;
    let inner_w = (width - pad * 2.0).max(20.0);
    let inner_h = (height - pad * 2.0).max(14.0);
    let seg_w = inner_w / count as f32;
    let thumb_left = pad + animated_idx * seg_w;

    let track_r = if capsule { height * 0.5 } else { 9.0 };
    let thumb_r = if capsule { inner_h * 0.5 } else { 7.0 };
    let thumb_fill = match style {
        SegmentStyle::Accent => theme.accent,
        SegmentStyle::Elevated => theme.segment_thumb,
    };

    let cb = Rc::new(on_select);

    let mut row = div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .w(px(width))
        .h(px(height))
        .px(px(pad))
        .bg(theme.recessed_fill)
        .rounded(px(track_r))
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .left(px(thumb_left))
                .top(px(pad))
                .w(px(seg_w))
                .h(px(inner_h))
                .bg(thumb_fill)
                .rounded(px(thumb_r))
                .shadow(theme.segment_thumb_shadows()),
        );

    for (idx, &label) in labels.iter().enumerate() {
        let is_selected = idx == clamped;
        let text_color = if is_selected {
            match style {
                SegmentStyle::Accent => theme.on_accent,
                SegmentStyle::Elevated => {
                    if theme.is_dark {
                        theme.on_accent
                    } else {
                        theme.text_primary
                    }
                }
            }
        } else {
            theme.text_secondary
        };
        let cb_clone = Rc::clone(&cb);
        let hover_color = theme.text_primary;
        row = row.child(
            div()
                .id((SharedString::from(format!("{id_prefix}:{anim_key}")), idx))
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .w(px(seg_w))
                .h(px(inner_h))
                .px(px(4.0))
                .overflow_hidden()
                .cursor_pointer()
                .text_size(px(font_size))
                .font_weight(if is_selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(text_color)
                .when(!is_selected, |el| {
                    el.hover(move |s| s.text_color(hover_color))
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    cb_clone(idx, window, cx);
                })
                .child(div().min_w_0().truncate().child(label.to_string())),
        );
    }

    row
}

/// Borderless icon+label segmented tab bar with spring-sliding pill thumb for Inspector categories.
#[allow(clippy::too_many_arguments)]
pub fn icon_segmented_control(
    id_prefix: &'static str,
    anim_key: &str,
    items: &[(Icon, &'static str)],
    selected_index: usize,
    width: f32,
    height: f32,
    font_size: f32,
    style: SegmentStyle,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    on_select: impl Fn(usize, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let count = items.len().max(1);
    let clamped = selected_index.min(count - 1);
    let animated_idx = motion.animate(anim_key, clamped as f32, SpringSpec::swiftui_default());
    let pad = 3.0_f32;
    let inner_w = (width - pad * 2.0).max(20.0);
    let inner_h = (height - pad * 2.0).max(16.0);
    let seg_w = inner_w / count as f32;
    let thumb_left = pad + animated_idx * seg_w;

    let thumb_fill = match style {
        SegmentStyle::Accent => theme.accent,
        SegmentStyle::Elevated => theme.segment_thumb,
    };

    let cb = Rc::new(on_select);
    let compact = seg_w < 68.0;
    let icon_only = seg_w < 50.0;
    let effective_font = if compact {
        (font_size - 0.8).max(9.5)
    } else {
        font_size
    };
    let icon_size = if compact {
        (effective_font + 1.0).clamp(10.5, 13.0)
    } else {
        (font_size + 1.5).clamp(11.0, 14.0)
    };
    let item_gap = if compact { 2.5 } else { 4.5 };
    let max_label_chars = items
        .iter()
        .map(|(_, label)| label.chars().count())
        .max()
        .unwrap_or(0) as f32;
    let show_icons =
        icon_only || seg_w >= max_label_chars * effective_font + icon_size + item_gap + 2.0;

    let mut row = div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .w(px(width))
        .h(px(height))
        .px(px(pad))
        .bg(theme.recessed_fill)
        .rounded(px(10.0))
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .left(px(thumb_left))
                .top(px(pad))
                .w(px(seg_w))
                .h(px(inner_h))
                .bg(thumb_fill)
                .rounded(px(7.5))
                .shadow(theme.segment_thumb_shadows()),
        );

    for (idx, &(icon, label)) in items.iter().enumerate() {
        let is_selected = idx == clamped;
        let fg = if is_selected {
            match style {
                SegmentStyle::Accent => theme.on_accent,
                SegmentStyle::Elevated => {
                    if theme.is_dark {
                        theme.on_accent
                    } else {
                        theme.text_primary
                    }
                }
            }
        } else {
            theme.text_secondary
        };
        let cb_clone = Rc::clone(&cb);
        let hover_color = theme.text_primary;
        let mut seg = div()
            .id((SharedString::from(format!("{id_prefix}:{anim_key}")), idx))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(item_gap))
            .w(px(seg_w))
            .h(px(inner_h))
            .overflow_hidden()
            .cursor_pointer()
            .text_size(px(effective_font))
            .font_weight(if is_selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(fg)
            .when(!is_selected, |el| {
                el.hover(move |s| s.text_color(hover_color))
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                cb_clone(idx, window, cx);
            });
        if show_icons {
            seg = seg.child(lucide_icon(icon, icon_size, fg));
        }
        if !icon_only {
            seg = seg.child(div().whitespace_nowrap().child(label));
        }
        row = row.child(seg);
    }

    row
}

/// Borderless circular icon button matching SwiftUI HUD & Inspector header buttons.
#[allow(clippy::too_many_arguments)]
pub fn icon_circle_button(
    id: impl Into<SharedString>,
    icon: Icon,
    diameter: f32,
    active_accent: bool,
    enabled: bool,
    theme: &ResolvedTheme,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let base_fill = if !enabled {
        theme.control_disabled
    } else if active_accent {
        theme.accent
    } else {
        theme.control_fill
    };
    let hover_fill = if active_accent {
        theme.accent_hover
    } else {
        theme.control_hover
    };
    let fg = if !enabled {
        theme.text_tertiary
    } else if active_accent {
        theme.on_accent
    } else {
        theme.text_primary
    };
    let icon_size = (diameter * 0.54).clamp(11.0, 18.0);

    let mut el = div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(diameter))
        .h(px(diameter))
        .rounded_full()
        .bg(base_fill)
        .child(lucide_icon(icon, icon_size, fg));

    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(hover_fill))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_click(window, cx);
            });
    }
    el
}

/// Borderless SwiftUI-style pill/rounded button with optional leading icon.
#[allow(clippy::too_many_arguments)]
pub fn pill_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    icon: Option<Icon>,
    primary: bool,
    enabled: bool,
    capsule: bool,
    fixed_width: Option<f32>,
    height: f32,
    font_size: f32,
    theme: &ResolvedTheme,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let base_fill = if !enabled {
        theme.control_disabled
    } else if primary {
        theme.accent
    } else {
        theme.control_fill
    };
    let hover_fill = if primary {
        theme.accent_hover
    } else {
        theme.control_hover
    };
    let fg = if !enabled {
        theme.text_tertiary
    } else if primary {
        theme.on_accent
    } else {
        theme.text_primary
    };
    let radius = if capsule { height * 0.5 } else { 8.0 };

    let mut el = div()
        .id(id.into())
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .gap(px(5.0))
        .h(px(height))
        .px(px(10.0))
        .rounded(px(radius))
        .bg(base_fill)
        .text_size(px(font_size))
        .font_weight(if primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .overflow_hidden();

    if let Some(w) = fixed_width {
        el = el.w(px(w)).px(px(6.0));
    }
    if primary && enabled {
        el = el.shadow(theme.pill_shadows());
    }
    if let Some(ic) = icon {
        el = el.child(lucide_icon(ic, (font_size + 0.5).clamp(10.5, 14.0), fg));
    }
    el = el.child(div().whitespace_nowrap().child(label.into()));

    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(hover_fill))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_click(window, cx);
            });
    }
    el
}

/// Neutral pill badge with tiny colored status dot (obeys Rule 3: NEVER colored text on same-color tint!).
pub fn status_dot_pill(
    dot_color: Hsla,
    label: impl Into<SharedString>,
    monospace: bool,
    mono_family: SharedString,
    theme: &ResolvedTheme,
) -> impl IntoElement {
    let mut text_div = div()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_badge)
        .whitespace_nowrap()
        .child(label.into());
    if monospace {
        text_div = text_div.font_family(mono_family);
    }

    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(5.0))
        .h(px(20.0))
        .px(px(8.0))
        .rounded_full()
        .bg(theme.badge_fill)
        .child(
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(dot_color),
        )
        .child(text_div)
}

/// Pure neutral pill badge (e.g. `Dark`, `Light`, `3箇所`) with zero borders and high legibility.
pub fn neutral_badge_pill(
    label: impl Into<SharedString>,
    emphasized: bool,
    theme: &ResolvedTheme,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(px(20.0))
        .px(px(8.0))
        .rounded_full()
        .bg(if emphasized {
            theme.control_hover
        } else {
            theme.badge_fill
        })
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if emphasized {
            theme.text_primary
        } else {
            theme.text_badge
        })
        .whitespace_nowrap()
        .child(label.into())
}

/// SwiftUI-faithful tick-free slider with optional subtle discrete dots (for 6-step weight slider),
/// solid Apple-blue active fill, and elevated white circular knob.
/// Captures its exact `Bounds<Pixels>` via `bounds_slot` so root pointer-drag moves work smoothly!
#[allow(clippy::too_many_arguments)]
pub fn swiftui_slider(
    id: impl Into<SharedString>,
    width: f32,
    value: f64,
    min: f64,
    max: f64,
    discrete_steps: Option<usize>,
    emphasized: bool,
    theme: &ResolvedTheme,
    on_start_drag: impl Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let span = (max - min).max(1e-6);
    let frac = ((value - min) / span).clamp(0.0, 1.0) as f32;
    let track_color = theme.slider_track;
    let active_fill = if emphasized {
        theme.accent
    } else {
        theme.text_tertiary.opacity(0.45)
    };
    let is_dark = theme.is_dark;
    let knob_fill = if emphasized {
        theme.knob_fill
    } else if is_dark {
        theme::lerp_hsla(theme.card_surface, theme.knob_fill, 0.56)
    } else {
        theme::lerp_hsla(theme.recessed_fill, theme.knob_fill, 0.82)
    };
    let knob_shadow_alpha = if emphasized {
        if is_dark { 0.34 } else { 0.16 }
    } else if is_dark {
        0.20
    } else {
        0.10
    };
    let captured_bounds: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    let captured_for_paint = Rc::clone(&captured_bounds);
    let captured_for_click = Rc::clone(&captured_bounds);

    div()
        .id(id.into())
        .w(px(width))
        .h(px(24.0))
        .flex_shrink_0()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            if let Some(bounds) = *captured_for_click.borrow() {
                on_start_drag(event, bounds, window, cx);
            }
        })
        .child(
            canvas(
                move |bounds, _, _| {
                    *captured_for_paint.borrow_mut() = Some(bounds);
                    bounds
                },
                move |bounds, _, window, _| {
                    let pad_x = 9.0_f32;
                    let left = f32::from(bounds.origin.x) + pad_x;
                    let right = (f32::from(bounds.origin.x) + f32::from(bounds.size.width) - pad_x)
                        .max(left + 1.0);
                    let track_w = right - left;
                    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let track_h = 4.0_f32;

                    // Full background track
                    let bg_bounds = Bounds::new(
                        point(px(left), px(cy - track_h * 0.5)),
                        size(px(track_w), px(track_h)),
                    );
                    let mut bg_quad = fill(bg_bounds, track_color);
                    bg_quad.corner_radii = Corners::all(px(2.0));
                    window.paint_quad(bg_quad);

                    // Optional subtle dots for discrete stepped controls (e.g. Weight 6 steps)
                    if let Some(steps) = discrete_steps
                        && (2..=8).contains(&steps)
                    {
                        for i in 0..steps {
                            let t = i as f32 / (steps - 1) as f32;
                            let tx = left + t * track_w;
                            let dot_b = Bounds::new(
                                point(px(tx - 2.0), px(cy - 2.0)),
                                size(px(4.0), px(4.0)),
                            );
                            let mut dot = fill(
                                dot_b,
                                if t <= frac + 0.001 {
                                    active_fill
                                } else {
                                    track_color
                                },
                            );
                            dot.corner_radii = Corners::all(px(2.0));
                            window.paint_quad(dot);
                        }
                    }

                    // Active track fill (accent blue when explicitly set, muted neutral when unset)
                    let thumb_x = left + frac * track_w;
                    if frac > 0.004 {
                        let active_w = (thumb_x - left).max(2.0);
                        let active_bounds = Bounds::new(
                            point(px(left), px(cy - track_h * 0.5)),
                            size(px(active_w), px(track_h)),
                        );
                        let mut active_quad = fill(active_bounds, active_fill);
                        active_quad.corner_radii = Corners::all(px(2.0));
                        window.paint_quad(active_quad);
                    }

                    // Soft shadow + elevated circular knob (ZERO border stroke!)
                    let knob_r = 7.75_f32;
                    let shadow_bounds = Bounds::new(
                        point(px(thumb_x - knob_r - 1.0), px(cy - knob_r + 0.5)),
                        size(px((knob_r + 1.0) * 2.0), px((knob_r + 1.0) * 2.0)),
                    );
                    let mut shadow_quad =
                        fill(shadow_bounds, gpui::hsla(0.0, 0.0, 0.0, knob_shadow_alpha));
                    shadow_quad.corner_radii = Corners::all(px(knob_r + 1.0));
                    window.paint_quad(shadow_quad);

                    let knob_bounds = Bounds::new(
                        point(px(thumb_x - knob_r), px(cy - knob_r)),
                        size(px(knob_r * 2.0), px(knob_r * 2.0)),
                    );
                    let mut knob_quad = fill(knob_bounds, knob_fill);
                    knob_quad.corner_radii = Corners::all(px(knob_r));
                    window.paint_quad(knob_quad);
                },
            )
            .size_full(),
        )
}

/// Borderless GPU-painted 2D Saturation / Value plane for the HSV color picker.
#[allow(clippy::too_many_arguments)]
pub fn hsv_sv_plane(
    id: impl Into<SharedString>,
    width: f32,
    height: f32,
    hue: f32,
    sat: f32,
    val: f32,
    is_dark: bool,
    on_start_drag: impl Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let captured: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    let cap_paint = Rc::clone(&captured);
    let cap_click = Rc::clone(&captured);

    div()
        .id(id.into())
        .w(px(width))
        .h(px(height))
        .rounded(px(8.0))
        .overflow_hidden()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            if let Some(bounds) = *cap_click.borrow() {
                on_start_drag(event, bounds, window, cx);
            }
        })
        .child(
            canvas(
                move |bounds, _, _| {
                    *cap_paint.borrow_mut() = Some(bounds);
                    bounds
                },
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);

                    // Silky-smooth GPU-shader 2D Saturation / Value plane (2 layered linear gradients!)
                    let pure_hue = theme::hsv_to_hsla(hue, 1.0, 1.0, 1.0);
                    let mut sat_quad = fill(
                        bounds,
                        linear_gradient(
                            90.0,
                            linear_color_stop(gpui::white(), 0.0),
                            linear_color_stop(pure_hue, 1.0),
                        )
                        .color_space(ColorSpace::Srgb),
                    );
                    sat_quad.corner_radii = Corners::all(px(8.0));
                    window.paint_quad(sat_quad);

                    let mut val_quad = fill(
                        bounds,
                        linear_gradient(
                            180.0,
                            linear_color_stop(gpui::black().opacity(0.0), 0.0),
                            linear_color_stop(gpui::black(), 1.0),
                        )
                        .color_space(ColorSpace::Srgb),
                    );
                    val_quad.corner_radii = Corners::all(px(8.0));
                    window.paint_quad(val_quad);

                    // Concentric white + preview-color thumb (ZERO border stroke!)
                    let tx = ox + sat.clamp(0.0, 1.0) * bw;
                    let ty = oy + (1.0 - val.clamp(0.0, 1.0)) * bh;
                    let preview = theme::hsv_to_hsla(hue, sat, val, 1.0);
                    paint_concentric_knob(window, tx, ty, 7.5, 4.8, preview, is_dark);
                },
            )
            .size_full(),
        )
}

/// Borderless GPU-painted horizontal rainbow Hue bar for the HSV color picker.
pub fn hsv_hue_bar(
    id: impl Into<SharedString>,
    width: f32,
    hue: f32,
    is_dark: bool,
    on_start_drag: impl Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let captured: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    let cap_paint = Rc::clone(&captured);
    let cap_click = Rc::clone(&captured);

    div()
        .id(id.into())
        .w(px(width))
        .h(px(18.0))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            if let Some(bounds) = *cap_click.borrow() {
                on_start_drag(event, bounds, window, cx);
            }
        })
        .child(
            canvas(
                move |bounds, _, _| {
                    *cap_paint.borrow_mut() = Some(bounds);
                    bounds
                },
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);
                    let bar_h = 10.0_f32;
                    let bar_y = oy + (bh - bar_h) * 0.5;
                    let segs = 6usize;
                    let seg_w = bw / segs as f32;

                    for i in 0..segs {
                        let h0 = i as f32 / segs as f32;
                        let h1 = ((i + 1) as f32 / segs as f32).min(0.9999);
                        let c0 = theme::hsv_to_hsla(h0, 1.0, 1.0, 1.0);
                        let c1 = theme::hsv_to_hsla(h1, 1.0, 1.0, 1.0);
                        let mut q = fill(
                            Bounds::new(
                                point(px(ox + i as f32 * seg_w), px(bar_y)),
                                size(px(seg_w + 0.5), px(bar_h)),
                            ),
                            linear_gradient(
                                90.0,
                                linear_color_stop(c0, 0.0),
                                linear_color_stop(c1, 1.0),
                            )
                            .color_space(ColorSpace::Srgb),
                        );
                        if i == 0 {
                            q.corner_radii = Corners {
                                top_left: px(5.0),
                                bottom_left: px(5.0),
                                top_right: px(0.0),
                                bottom_right: px(0.0),
                            };
                        } else if i + 1 == segs {
                            q.corner_radii = Corners {
                                top_left: px(0.0),
                                bottom_left: px(0.0),
                                top_right: px(5.0),
                                bottom_right: px(5.0),
                            };
                        }
                        window.paint_quad(q);
                    }

                    let tx = ox + hue.clamp(0.0, 0.9999) * bw;
                    let ty = oy + bh * 0.5;
                    let h_col = theme::hsv_to_hsla(hue, 1.0, 1.0, 1.0);
                    paint_concentric_knob(window, tx, ty, 8.2, 5.2, h_col, is_dark);
                },
            )
            .size_full(),
        )
}

pub(crate) fn paint_concentric_knob(
    window: &mut Window,
    cx: f32,
    cy: f32,
    outer_r: f32,
    inner_r: f32,
    inner_color: Hsla,
    is_dark: bool,
) {
    let sr = outer_r + 1.0;
    let mut sh = fill(
        Bounds::new(
            point(px(cx - sr), px(cy - sr + 0.8)),
            size(px(sr * 2.0), px(sr * 2.0)),
        ),
        gpui::hsla(0.0, 0.0, 0.0, if is_dark { 0.42 } else { 0.22 }),
    );
    sh.corner_radii = Corners::all(px(sr));
    window.paint_quad(sh);

    let mut outer = fill(
        Bounds::new(
            point(px(cx - outer_r), px(cy - outer_r)),
            size(px(outer_r * 2.0), px(outer_r * 2.0)),
        ),
        gpui::white(),
    );
    outer.corner_radii = Corners::all(px(outer_r));
    window.paint_quad(outer);

    let mut inner = fill(
        Bounds::new(
            point(px(cx - inner_r), px(cy - inner_r)),
            size(px(inner_r * 2.0), px(inner_r * 2.0)),
        ),
        inner_color,
    );
    inner.corner_radii = Corners::all(px(inner_r));
    window.paint_quad(inner);
}

/// Vertical value range shown by the easing curve editor. Extra headroom above 1 and
/// below 0 lets overshoot curves (such as spring-like easing) stay visible and editable.
pub const CURVE_GRAPH_Y_MIN: f32 = -0.35;
pub const CURVE_GRAPH_Y_MAX: f32 = 1.65;

const CURVE_GRAPH_PAD_X: f32 = 16.0;
const CURVE_GRAPH_PAD_Y: f32 = 14.0;

/// Returns the plot rectangle (left, top, right, bottom) inside curve graph bounds.
fn curve_plot_rect(bounds: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let left = ox + CURVE_GRAPH_PAD_X;
    let right = (ox + w - CURVE_GRAPH_PAD_X).max(left + 1.0);
    let top = oy + CURVE_GRAPH_PAD_Y;
    let bottom = (oy + h - CURVE_GRAPH_PAD_Y).max(top + 1.0);
    (left, top, right, bottom)
}

/// Maps normalized curve coordinates (x, y) into pixel coordinates inside graph bounds.
pub fn curve_graph_point(bounds: Bounds<Pixels>, x: f32, y: f32) -> (f32, f32) {
    let (left, top, right, bottom) = curve_plot_rect(bounds);
    let clamped_y = y.clamp(CURVE_GRAPH_Y_MIN, CURVE_GRAPH_Y_MAX);
    let px_x = left + x.clamp(0.0, 1.0) * (right - left);
    let y_frac = (clamped_y - CURVE_GRAPH_Y_MIN) / (CURVE_GRAPH_Y_MAX - CURVE_GRAPH_Y_MIN);
    let px_y = bottom - y_frac * (bottom - top);
    (px_x, px_y)
}

/// Maps a pointer position over the graph to normalized curve coordinates (x, y).
pub fn curve_graph_value_from_pointer(
    bounds: Bounds<Pixels>,
    pointer_x: Pixels,
    pointer_y: Pixels,
) -> (f32, f32) {
    let (left, top, right, bottom) = curve_plot_rect(bounds);
    let x = ((f32::from(pointer_x) - left) / (right - left)).clamp(0.0, 1.0);
    let y_frac = ((bottom - f32::from(pointer_y)) / (bottom - top)).clamp(0.0, 1.0);
    let y = (CURVE_GRAPH_Y_MIN + y_frac * (CURVE_GRAPH_Y_MAX - CURVE_GRAPH_Y_MIN))
        .clamp(CURVE_GRAPH_Y_MIN, CURVE_GRAPH_Y_MAX);
    (x, y)
}

/// Picks the nearer of the two cubic-bezier handles for a pointer position.
pub fn nearest_curve_handle(
    bounds: Bounds<Pixels>,
    curve: CubicBezier,
    pointer: gpui::Point<Pixels>,
) -> usize {
    let (x1, y1) = curve_graph_point(bounds, curve.x1, curve.y1);
    let (x2, y2) = curve_graph_point(bounds, curve.x2, curve.y2);
    let px_x = f32::from(pointer.x);
    let px_y = f32::from(pointer.y);
    let d1 = (px_x - x1).powi(2) + (px_y - y1).powi(2);
    let d2 = (px_x - x2).powi(2) + (px_y - y2).powi(2);
    if d1 <= d2 { 0 } else { 1 }
}

/// Borderless GPU-painted easing curve editor. Dragging either handle calls on_start_drag
/// with the handle index; StudioView owns live updates and commits through the root pointer loop.
pub fn motion_curve_graph(
    id: impl Into<SharedString>,
    width: f32,
    height: f32,
    curve: CubicBezier,
    theme: &ResolvedTheme,
    on_start_drag: impl Fn(usize, Bounds<Pixels>, &MouseDownEvent, &mut Window, &mut gpui::App)
    + 'static,
) -> impl IntoElement {
    let captured_bounds: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    let cap_paint = Rc::clone(&captured_bounds);
    let cap_click = Rc::clone(&captured_bounds);
    let bg = theme.recessed_fill;
    let accent = theme.accent;
    let is_dark = theme.is_dark;
    let grid = theme
        .text_tertiary
        .opacity(if is_dark { 0.20 } else { 0.16 });

    div()
        .id(id.into())
        .relative()
        .w(px(width))
        .h(px(height))
        .rounded(px(10.0))
        .bg(bg)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            if let Some(bounds) = *cap_click.borrow() {
                let handle = nearest_curve_handle(bounds, curve, event.position);
                on_start_drag(handle, bounds, event, window, cx);
            }
        })
        .child(
            canvas(
                move |bounds, _, _| {
                    *cap_paint.borrow_mut() = Some(bounds);
                    bounds
                },
                move |bounds, _, window, _| {
                    let (left, top, right, bottom) = curve_plot_rect(bounds);
                    let mut paint_guide = |x0: f32, y0: f32, x1: f32, y1: f32, color: Hsla| {
                        let guide_bounds = Bounds::new(
                            point(px(x0), px(y0)),
                            size(px((x1 - x0).max(0.5)), px((y1 - y0).max(0.5))),
                        );
                        let mut q = fill(guide_bounds, color);
                        q.corner_radii = Corners::all(px(0.5));
                        window.paint_quad(q);
                    };
                    // Subtle grid: three horizontal and three vertical guides, never a frame.
                    for frac in [0.25_f32, 0.5, 0.75] {
                        let gx = left + frac * (right - left);
                        paint_guide(gx, top, gx + 1.0, bottom, grid);
                    }
                    for value in [0.0_f32, 0.5, 1.0] {
                        let y_frac =
                            (value - CURVE_GRAPH_Y_MIN) / (CURVE_GRAPH_Y_MAX - CURVE_GRAPH_Y_MIN);
                        let gy = bottom - y_frac * (bottom - top);
                        paint_guide(left, gy, right, gy + 1.0, grid);
                    }

                    // Fixed start/end dots.
                    for (fx, fy) in [(0.0_f32, 0.0_f32), (1.0_f32, 1.0_f32)] {
                        let (px_x, px_y) = curve_graph_point(bounds, fx, fy);
                        let mut dot = fill(
                            Bounds::new(
                                point(px(px_x - 2.6), px(px_y - 2.6)),
                                size(px(5.2), px(5.2)),
                            ),
                            accent,
                        );
                        dot.corner_radii = Corners::all(px(2.6));
                        window.paint_quad(dot);
                    }

                    // Eased curve path.
                    let samples = 64usize;
                    let mut builder = PathBuilder::stroke(px(2.2));
                    for i in 0..=samples {
                        let t = i as f32 / samples as f32;
                        let eased = curve.evaluate(t);
                        let (px_x, px_y) = curve_graph_point(bounds, t, eased);
                        if i == 0 {
                            builder.move_to(point(px(px_x), px(px_y)));
                        } else {
                            builder.line_to(point(px(px_x), px(px_y)));
                        }
                    }
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, accent);
                    }

                    // Draggable control handles.
                    for (hx, hy) in [(curve.x1, curve.y1), (curve.x2, curve.y2)] {
                        let (px_x, px_y) = curve_graph_point(bounds, hx, hy);
                        paint_concentric_knob(window, px_x, px_y, 7.4, 4.7, accent, is_dark);
                    }
                },
            )
            .size_full(),
        )
}

/// Interactive keyframe strip: markers are directly selectable and show timeline position.
#[allow(clippy::too_many_arguments)]
pub fn motion_keyframe_timeline(
    id_prefix: &'static str,
    node_key: &str,
    width: f32,
    keyframes: &[AnimationKeyframe],
    selected: usize,
    theme: &ResolvedTheme,
    on_select: impl Fn(usize, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let track_bg = theme.recessed_fill;
    let track_line = theme.slider_track;
    let accent = theme.accent;
    let knob = theme.knob_fill;
    let shadows = theme.knob_shadows();
    let callbacks = Rc::new(on_select);
    let usable_w = (width - 28.0).max(20.0);
    let mut timeline = div()
        .relative()
        .w(px(width))
        .h(px(44.0))
        .rounded(px(10.0))
        .bg(track_bg)
        .child(
            div()
                .absolute()
                .left(px(14.0))
                .top(px(20.0))
                .w(px(usable_w))
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(track_line),
        );
    for (idx, kf) in keyframes.iter().enumerate() {
        let frac = (kf.at_percent / 100.0).clamp(0.0, 1.0);
        let cx = 14.0 + frac * usable_w;
        let is_selected = idx == selected;
        let dot_size = if is_selected { 16.0 } else { 12.0 };
        let cb = Rc::clone(&callbacks);
        let marker = div()
            .id((SharedString::from(format!("{id_prefix}:{node_key}")), idx))
            .absolute()
            .left(px(cx - 13.0))
            .top(px(9.0))
            .w(px(26.0))
            .h(px(26.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                cb(idx, window, cx);
            })
            .child(
                div()
                    .w(px(dot_size))
                    .h(px(dot_size))
                    .rounded_full()
                    .bg(if is_selected { accent } else { knob })
                    .shadow(shadows.clone()),
            );
        timeline = timeline.child(marker);
    }
    timeline
}

/// Computes slider fraction `[0, 1]` from a horizontal pointer coordinate inside `bounds`.
pub fn slider_fraction_from_x(bounds: Bounds<Pixels>, pointer_x: Pixels) -> f64 {
    let pad_x = 9.0_f32;
    let left = f32::from(bounds.origin.x) + pad_x;
    let right = (f32::from(bounds.origin.x) + f32::from(bounds.size.width) - pad_x).max(left + 1.0);
    let x = f32::from(pointer_x);
    ((x - left) / (right - left)).clamp(0.0, 1.0) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph_bounds() -> Bounds<Pixels> {
        Bounds::new(point(px(0.0), px(0.0)), size(px(200.0), px(100.0)))
    }

    #[test]
    fn curve_graph_maps_pointer_and_handles_consistently() {
        let bounds = graph_bounds();
        let (x, y) = curve_graph_value_from_pointer(
            bounds,
            px(100.0),
            px(50.0),
        );
        assert!((x - 0.5).abs() < 0.01);
        assert!((y - 0.65).abs() < 0.01);
        let (hx, hy) = curve_graph_point(bounds, 0.0, CURVE_GRAPH_Y_MIN);
        assert!((hx - 16.0).abs() < 0.01);
        assert!((hy - 86.0).abs() < 0.01);
        let (tx, ty) = curve_graph_point(bounds, 0.5, 1.0);
        let (bx, by) = curve_graph_value_from_pointer(bounds, px(tx), px(ty));
        assert!((bx - 0.5).abs() < 0.01);
        assert!((by - 1.0).abs() < 0.01);
    }

    #[test]
    fn nearest_curve_handle_picks_closest_control_point() {
        let bounds = graph_bounds();
        let (h1x, h1y) = curve_graph_point(bounds, 0.33, 1.0);
        let (h2x, h2y) = curve_graph_point(bounds, 0.68, 1.0);
        let curve = CubicBezier {
            x1: 0.33,
            y1: 1.0,
            x2: 0.68,
            y2: 1.0,
        };
        assert_eq!(
            nearest_curve_handle(bounds, curve, point(px(h1x), px(h1y))),
            0
        );
        assert_eq!(
            nearest_curve_handle(bounds, curve, point(px(h2x + 4.0), px(h2y - 2.0))),
            1
        );
    }
}
