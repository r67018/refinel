use crate::backend::StudioClientState;
use crate::canvas_view::{
    CanvasCallbacks, CanvasRenderOptions, CanvasSliderDragStart, IntrinsicWidthSpacer,
    action_val, apply_border, apply_element_shadow, apply_motion_and_offset,
    apply_size_constraints, aspect_ratio_val, bool_val, color_val,
    default_text_field_content_width, is_fill_val, keyword_val, number_val, percent_val,
    should_prevent_flex_shrink, state_bind_val, string_val,
};
use crate::fonts::{FontCatalog, RefinelWeight};
use crate::icons::catalog_icon;
use crate::text_input::StudioTextInput;
use crate::theme::ResolvedTheme;
use gpui::{
    AnyElement, Bounds, Entity, Hsla, MouseButton, ObjectFit, PathBuilder, Pixels, SharedString,
    SharedUri, StyledImage, canvas, div, img, point, prelude::*, px, relative,
};
use refinel_core::{RenderNode, ResolvedPropValue, RuntimeValue};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::path::PathBuf;
use std::rc::Rc;

pub(crate) fn string_list_val(val: Option<&ResolvedPropValue>) -> Vec<String> {
    match val {
        Some(ResolvedPropValue::StringList { values }) => values.clone(),
        _ => Vec::new(),
    }
}

pub(crate) fn asset_or_src_path(val: Option<&ResolvedPropValue>) -> Option<String> {
    match val? {
        ResolvedPropValue::Asset { path, .. } => Some(path.clone()),
        ResolvedPropValue::String { value } => Some(value.clone()),
        _ => None,
    }
}

fn resolve_local_image_path(client: &StudioClientState, raw_src: &str) -> Option<PathBuf> {
    if raw_src.starts_with("http://") || raw_src.starts_with("https://") {
        return None;
    }
    let root = client
        .snapshot
        .as_ref()
        .and_then(|s| s.tokens.project_root.as_deref())?;
    let candidate = PathBuf::from(root).join(raw_src);
    candidate.is_file().then_some(candidate)
}

pub(crate) fn apply_leaf_sizing(
    mut d: gpui::Stateful<gpui::Div>,
    kind: &str,
    props: &HashMap<String, ResolvedPropValue>,
    is_root: bool,
    parent_is_hstack: bool,
    default_full_width: bool,
) -> gpui::Stateful<gpui::Div> {
    let explicit_w = number_val(props.get("width"));
    let width_percent = percent_val(props.get("width"));
    let width_fill = is_fill_val(props.get("width"));
    let explicit_h = number_val(props.get("height"));
    let height_percent = percent_val(props.get("height"));
    let height_fill = is_fill_val(props.get("height"));

    if is_root {
        return d.w_full().min_h_full().flex_shrink_0();
    }

    if width_fill {
        if parent_is_hstack {
            d = d.flex_1().min_w_0();
        } else {
            d = d.w_full().max_w_full();
        }
    } else if let Some(pct) = width_percent {
        d = d.w(relative(pct / 100.0)).min_w_0();
    } else if let Some(w) = explicit_w {
        d = d.w(px(w));
    } else if default_full_width {
        if parent_is_hstack {
            d = d.flex_grow().flex_shrink().max_w_full();
        } else {
            d = d.w_full().max_w_full();
        }
    }

    if height_fill {
        if parent_is_hstack {
            d = d.h_full();
        } else {
            d = d.flex_1().min_h_0();
        }
    } else if let Some(pct) = height_percent {
        d = d.h(relative(pct / 100.0)).min_h_0();
    } else if let Some(h) = explicit_h {
        d = d.h(px(h));
    }

    let main_axis_fill = if parent_is_hstack {
        width_fill
    } else {
        height_fill
    };
    if !main_axis_fill
        && should_prevent_flex_shrink(
            kind,
            explicit_w.is_some() || width_percent.is_some() || width_fill,
            explicit_h.is_some() || height_percent.is_some() || height_fill,
            parent_is_hstack,
        )
    {
        d = d.flex_shrink_0();
    }
    apply_size_constraints(d, props, is_root)
}

fn state_is_int(client: &StudioClientState, state_name: &str) -> bool {
    client
        .snapshot
        .as_ref()
        .and_then(|s| s.state.get(state_name))
        .is_some_and(|v| matches!(v, RuntimeValue::Int(_)))
}

fn bound_bool(client: &StudioClientState, state_name: &str, fallback: &str) -> bool {
    if let Some(RuntimeValue::Bool(b)) = client
        .snapshot
        .as_ref()
        .and_then(|s| s.state.get(state_name))
    {
        return *b;
    }
    fallback == "true"
}

fn bound_number(client: &StudioClientState, state_name: &str, fallback: &str) -> f64 {
    if let Some(val) = client
        .snapshot
        .as_ref()
        .and_then(|s| s.state.get(state_name))
        && let Some(n) = val.as_f64()
    {
        return n;
    }
    fallback.parse::<f64>().unwrap_or(0.0)
}

fn trigger_change_side_effects(
    on_change: &Option<(String, Vec<RuntimeValue>)>,
    has_change_trigger: bool,
    source_id: &str,
    callbacks: &CanvasCallbacks,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    if let Some((action, args)) = on_change {
        (callbacks.on_invoke_action)(action.clone(), args.clone(), window, cx);
    }
    if has_change_trigger {
        (callbacks.on_invoke_event)("change".to_string(), source_id.to_string(), window, cx);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_extended_node(
    node: &RenderNode,
    elem_id: SharedString,
    props: &HashMap<String, ResolvedPropValue>,
    radius: f32,
    is_root: bool,
    parent_is_hstack: bool,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    text_inputs: &HashMap<String, Entity<StudioTextInput>>,
    opts: &CanvasRenderOptions<'_>,
    callbacks: &CanvasCallbacks,
    is_edit_mode: bool,
    bounds_tracker: AnyElement,
    wrap_interactive: impl FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div>,
) -> Option<AnyElement> {
    let source_id = node
        .source_id
        .clone()
        .unwrap_or_else(|| node.id.clone());
    let disabled = bool_val(props.get("disabled")).unwrap_or(false);
    let margin = number_val(props.get("margin")).unwrap_or(0.0);
    let on_change = action_val(props.get("on-change"))
        .map(|(name, args)| (name.to_string(), args.to_vec()));
    let has_change_trigger = client.has_animation_trigger("change", &source_id);

    match node.kind.as_str() {
        "image" => {
            let raw_src = asset_or_src_path(props.get("src")).unwrap_or_default();
            let alt = string_val(props.get("alt")).unwrap_or_default();
            let fit = match keyword_val(props.get("fit"))
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
            {
                Some("contain") => ObjectFit::Contain,
                Some("fill") => ObjectFit::Fill,
                _ => ObjectFit::Cover,
            };
            let bg = color_val(props.get("bg"), theme);
            let pad = number_val(props.get("padding")).unwrap_or(0.0);
            let explicit_w = number_val(props.get("width"));
            let explicit_h = number_val(props.get("height"));
            let has_w = explicit_w.is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"));
            let has_h = explicit_h.is_some()
                || percent_val(props.get("height")).is_some()
                || is_fill_val(props.get("height"));

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .when(margin > 0.0, |el| el.m(px(margin)))
                .when(pad > 0.0, |el| el.p(px(pad)))
                .rounded(px(radius));

            d = apply_leaf_sizing(d, "image", props, is_root, parent_is_hstack, false);
            let has_aspect_ratio = aspect_ratio_val(props.get("aspect-ratio")).is_some();
            if !is_root && !has_w && (!has_aspect_ratio || !has_h) {
                d = d.w(px(200.0));
            }
            if !is_root && !has_h && !has_aspect_ratio {
                d = d.h(px(140.0));
            }
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            } else {
                d = d.bg(theme.recessed_fill);
            }
            d = apply_border(d, props, theme);
            d = apply_element_shadow(d, props);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            let placeholder_bg = theme.recessed_fill;
            let placeholder_fg = theme.text_tertiary;
            let alt_for_fallback = alt.clone();
            let make_placeholder = move || {
                let mut ph = div()
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .bg(placeholder_bg)
                    .child(catalog_icon("image", 24.0, placeholder_fg));
                if !alt_for_fallback.is_empty() {
                    ph = ph.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(placeholder_fg)
                            .child(alt_for_fallback.clone()),
                    );
                }
                ph.into_any_element()
            };

            let inner_radius = (radius - pad).max(0.0);
            if raw_src.starts_with("http://") || raw_src.starts_with("https://") {
                d = d.child(
                    img(SharedUri::from(raw_src))
                        .w_full()
                        .h_full()
                        .when(inner_radius > 0.0, |el| el.rounded(px(inner_radius)))
                        .object_fit(fit)
                        .with_fallback(make_placeholder),
                );
            } else if let Some(local_path) = resolve_local_image_path(client, &raw_src) {
                d = d.child(
                    img(local_path)
                        .w_full()
                        .h_full()
                        .when(inner_radius > 0.0, |el| el.rounded(px(inner_radius)))
                        .object_fit(fit)
                        .with_fallback(make_placeholder),
                );
            } else {
                d = d.child(make_placeholder());
            }

            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        "toggle" => {
            let label = string_val(props.get("label")).unwrap_or_default();
            let bound = state_bind_val(props.get("bind"));
            let checked = bound
                .as_ref()
                .map(|(n, v)| bound_bool(client, n, v))
                .unwrap_or(false);
            let size_pt = number_val(props.get("size")).unwrap_or(15.0).clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = number_val(props.get("padding")).unwrap_or(0.0);

            let track_h = (size_pt * 1.6).clamp(22.0, 32.0);
            let track_w = (track_h * 1.82).round();
            let thumb_d = (track_h - 4.0).max(14.0);
            let thumb_offset = if checked { track_w - thumb_d - 2.0 } else { 2.0 };
            let track_bg = if checked {
                accent
            } else if theme.is_dark {
                gpui::hsla(0.0, 0.0, 1.0, 0.16)
            } else {
                gpui::hsla(0.0, 0.0, 0.0, 0.14)
            };

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .when(margin > 0.0, |el| el.m(px(margin)))
                .when(pad > 0.0, |el| el.p(px(pad)))
                .rounded(px(radius))
                .when(disabled, |el| el.opacity(0.45))
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());

            d = apply_leaf_sizing(d, "toggle", props, is_root, parent_is_hstack, false);
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border(d, props, theme);
            d = apply_element_shadow(d, props);
            d = wrap_interactive(d);

            if !is_edit_mode && !disabled
                && let Some((state_name, _)) = bound
            {
                let on_set_state = Rc::clone(&callbacks.on_set_state);
                let on_act = Rc::clone(&callbacks.on_invoke_action);
                let on_evt = Rc::clone(&callbacks.on_invoke_event);
                let on_change_cb = on_change.clone();
                let src_for_evt = source_id.clone();
                d = d.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_set_state(state_name.clone(), RuntimeValue::Bool(!checked), window, cx);
                    if let Some((action, args)) = &on_change_cb {
                        on_act(action.clone(), args.clone(), window, cx);
                    }
                    if has_change_trigger {
                        on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                    }
                });
            }

            let track = div()
                .relative()
                .w(px(track_w))
                .h(px(track_h))
                .rounded_full()
                .bg(track_bg)
                .flex_shrink_0()
                .child(
                    div()
                        .absolute()
                        .top(px(2.0))
                        .left(px(thumb_offset))
                        .w(px(thumb_d))
                        .h(px(thumb_d))
                        .rounded_full()
                        .bg(gpui::white())
                        .shadow(theme.knob_shadows()),
                );

            d = d.child(bounds_tracker);
            if !label.is_empty() {
                d = d.justify_between().child(
                    div()
                        .font_family(family)
                        .font_weight(weight.to_gpui())
                        .text_size(px(size_pt))
                        .text_color(fg)
                        .child(label),
                );
            }
            d = d.child(track);
            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        "checkbox" => {
            let label = string_val(props.get("label")).unwrap_or_default();
            let bound = state_bind_val(props.get("bind"));
            let checked = bound
                .as_ref()
                .map(|(n, v)| bound_bool(client, n, v))
                .unwrap_or(false);
            let size_pt = number_val(props.get("size")).unwrap_or(15.0).clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = number_val(props.get("padding")).unwrap_or(0.0);

            let box_dim = (size_pt * 1.25).clamp(18.0, 26.0);
            let box_bg = if checked {
                accent
            } else if theme.is_dark {
                gpui::hsla(0.0, 0.0, 1.0, 0.14)
            } else {
                gpui::hsla(0.0, 0.0, 0.0, 0.09)
            };

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(9.0))
                .when(margin > 0.0, |el| el.m(px(margin)))
                .when(pad > 0.0, |el| el.p(px(pad)))
                .rounded(px(radius))
                .when(disabled, |el| el.opacity(0.45))
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());

            d = apply_leaf_sizing(d, "checkbox", props, is_root, parent_is_hstack, false);
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border(d, props, theme);
            d = apply_element_shadow(d, props);
            d = wrap_interactive(d);

            if !is_edit_mode && !disabled
                && let Some((state_name, _)) = bound
            {
                let on_set_state = Rc::clone(&callbacks.on_set_state);
                let on_act = Rc::clone(&callbacks.on_invoke_action);
                let on_evt = Rc::clone(&callbacks.on_invoke_event);
                let on_change_cb = on_change.clone();
                let src_for_evt = source_id.clone();
                d = d.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_set_state(state_name.clone(), RuntimeValue::Bool(!checked), window, cx);
                    if let Some((action, args)) = &on_change_cb {
                        on_act(action.clone(), args.clone(), window, cx);
                    }
                    if has_change_trigger {
                        on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                    }
                });
            }

            let mut box_el = div()
                .w(px(box_dim))
                .h(px(box_dim))
                .rounded(px(5.0))
                .bg(box_bg)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0();
            if checked {
                box_el = box_el.child(catalog_icon("check", (box_dim * 0.68).max(11.0), gpui::white()));
            }

            d = d.child(bounds_tracker).child(box_el);
            if !label.is_empty() {
                d = d.child(
                    div()
                        .font_family(family)
                        .font_weight(weight.to_gpui())
                        .text_size(px(size_pt))
                        .text_color(fg)
                        .child(label),
                );
            }
            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        "slider" => {
            let bound = state_bind_val(props.get("bind"));
            let min = number_val(props.get("min")).unwrap_or(0.0) as f64;
            let max = number_val(props.get("max")).unwrap_or(100.0) as f64;
            let span = (max - min).max(1e-6);
            let step = number_val(props.get("step")).map(|v| v as f64);
            let current = bound
                .as_ref()
                .map(|(n, v)| bound_number(client, n, v))
                .unwrap_or(min)
                .clamp(min, max);
            let frac = ((current - min) / span).clamp(0.0, 1.0) as f32;
            let accent = color_val(props.get("accent"), theme)
                .or_else(|| color_val(props.get("color"), theme))
                .unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = number_val(props.get("padding")).unwrap_or(0.0);
            let track_bg = if theme.is_dark {
                gpui::hsla(0.0, 0.0, 1.0, 0.16)
            } else {
                gpui::hsla(0.0, 0.0, 0.0, 0.12)
            };

            let track_bounds_cell: Rc<RefCell<Option<Bounds<Pixels>>>> =
                Rc::new(RefCell::new(None));
            let track_bounds_paint = Rc::clone(&track_bounds_cell);
            let track_bounds_down = Rc::clone(&track_bounds_cell);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .justify_center()
                .min_h(px(28.0))
                .when(margin > 0.0, |el| el.m(px(margin)))
                .when(pad > 0.0, |el| el.p(px(pad)))
                .rounded(px(radius))
                .when(disabled, |el| el.opacity(0.45))
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());

            d = apply_leaf_sizing(d, "slider", props, is_root, parent_is_hstack, true);
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border(d, props, theme);
            d = apply_element_shadow(d, props);
            d = wrap_interactive(d);

            if !is_edit_mode && !disabled
                && let Some((state_name, _)) = bound
            {
                let is_int = state_is_int(client, &state_name);
                let on_start = Rc::clone(&callbacks.on_start_canvas_slider_drag);
                let on_change_cb = on_change.clone();
                let src_for_evt = source_id.clone();
                d = d.on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    cx.stop_propagation();
                    let Some(bounds) = *track_bounds_down.borrow() else {
                        return;
                    };
                    on_start(
                        CanvasSliderDragStart {
                            state_name: state_name.clone(),
                            is_int,
                            min,
                            max,
                            step,
                            bounds,
                            pointer_x: ev.position.x,
                            on_change: on_change_cb.clone(),
                            change_event_source: has_change_trigger
                                .then(|| src_for_evt.clone()),
                        },
                        window,
                        cx,
                    );
                });
            }

            let knob_shadow = theme.knob_shadows();
            let slider_canvas = canvas(
                move |bounds, _, _| {
                    *track_bounds_paint.borrow_mut() = Some(bounds);
                },
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let w = f32::from(bounds.size.width).max(16.0);
                    let h = f32::from(bounds.size.height);
                    let knob_r = 8.0_f32;
                    let track_x0 = ox + knob_r;
                    let track_w = (w - knob_r * 2.0).max(1.0);
                    let cy = oy + h * 0.5;
                    let track_h = 4.0_f32;

                    // Inactive track
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            point(px(track_x0), px(cy - track_h * 0.5)),
                            gpui::size(px(track_w), px(track_h)),
                        ),
                        track_bg,
                    ).corner_radii(gpui::Corners::all(px(track_h * 0.5))));

                    // Active fill
                    let fill_w = (track_w * frac).max(0.0);
                    if fill_w > 0.5 {
                        window.paint_quad(gpui::fill(
                            Bounds::new(
                                point(px(track_x0), px(cy - track_h * 0.5)),
                                gpui::size(px(fill_w), px(track_h)),
                            ),
                            accent,
                        ).corner_radii(gpui::Corners::all(px(track_h * 0.5))));
                    }

                    // Thumb
                    let cx_pos = track_x0 + track_w * frac;
                    let knob_bounds = Bounds::new(
                        point(px(cx_pos - knob_r), px(cy - knob_r)),
                        gpui::size(px(knob_r * 2.0), px(knob_r * 2.0)),
                    );
                    window.paint_shadows(
                        knob_bounds,
                        gpui::Corners::all(px(knob_r)),
                        &knob_shadow,
                    );
                    window.paint_quad(
                        gpui::fill(knob_bounds, gpui::white())
                            .corner_radii(gpui::Corners::all(px(knob_r))),
                    );
                },
            )
            .w_full()
            .h(px(28.0));

            d = d.child(bounds_tracker).child(slider_canvas);
            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        "select" => {
            let bound = state_bind_val(props.get("bind"));
            let current_val = bound.as_ref().map(|(_, v)| v.clone()).unwrap_or_default();
            let options = string_list_val(props.get("options"));
            let placeholder = string_val(props.get("placeholder"))
                .unwrap_or_else(|| "選択してください".to_string());
            let size_pt = number_val(props.get("size")).unwrap_or(15.0).clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme).unwrap_or(theme.recessed_fill);
            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None => (12.0, 9.0),
            };
            let eff_radius = if radius > 0.0 { radius } else { 8.0 };
            let is_open = !is_edit_mode && opts.open_select_id == Some(node.id.as_str());

            let display_text = if current_val.is_empty() {
                placeholder
            } else {
                current_val.clone()
            };
            let text_col = if current_val.is_empty() {
                fg.opacity(0.45)
            } else {
                fg
            };

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .when(margin > 0.0, |el| el.m(px(margin)))
                .when(disabled, |el| el.opacity(0.45));

            d = apply_leaf_sizing(d, "select", props, is_root, parent_is_hstack, true);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            let mut trigger = div()
                .id(SharedString::from(format!("sel_trig:{}", node.id)))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(pad_x))
                .py(px(pad_y))
                .rounded(px(eff_radius))
                .bg(bg)
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());
            trigger = apply_border(trigger, props, theme);
            trigger = apply_element_shadow(trigger, props);

            if !is_edit_mode && !disabled {
                let on_toggle = Rc::clone(&callbacks.on_toggle_select);
                let nid = node.id.clone();
                trigger = trigger.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle(nid.clone(), window, cx);
                });
            }

            trigger = trigger
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .font_family(family.clone())
                        .font_weight(weight.to_gpui())
                        .text_size(px(size_pt))
                        .text_color(text_col)
                        .child(display_text),
                )
                .child(catalog_icon("chevron-down", 15.0, fg.opacity(0.65)));

            d = d.child(trigger);

            if is_open {
                let mut menu_bg = theme.popover_surface;
                menu_bg.a = 1.0;
                let mut menu = div()
                    .absolute()
                    .top(relative(1.0))
                    .left_0()
                    .w_full()
                    .min_w(px(140.0))
                    .mt(px(4.0))
                    .p(px(4.0))
                    .rounded(px(10.0))
                    .bg(menu_bg)
                    .shadow(theme.popover_shadows())
                    .flex()
                    .flex_col()
                    .gap(px(2.0));

                for (idx, opt) in options.iter().enumerate() {
                    let selected = *opt == current_val;
                    let opt_text = opt.clone();
                    let mut row = div()
                        .id(SharedString::from(format!("sel_opt:{}:{idx}", node.id)))
                        .w_full()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(7.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .when(selected, |el| el.bg(accent.opacity(0.14)))
                        .child(
                            div()
                                .font_family(family.clone())
                                .text_size(px(size_pt.min(15.0)))
                                .text_color(if selected { accent } else { theme.text_primary })
                                .child(opt_text.clone()),
                        );
                    if selected {
                        row = row.child(catalog_icon("check", 14.0, accent));
                    }
                    if let Some((state_name, _)) = &bound {
                        let sname = state_name.clone();
                        let on_set = Rc::clone(&callbacks.on_set_state);
                        let on_toggle = Rc::clone(&callbacks.on_toggle_select);
                        let on_act = Rc::clone(&callbacks.on_invoke_action);
                        let on_evt = Rc::clone(&callbacks.on_invoke_event);
                        let on_change_cb = on_change.clone();
                        let src_for_evt = source_id.clone();
                        let nid = node.id.clone();
                        row = row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_set(sname.clone(), RuntimeValue::Str(opt_text.clone()), window, cx);
                            if let Some((action, args)) = &on_change_cb {
                                on_act(action.clone(), args.clone(), window, cx);
                            }
                            if has_change_trigger {
                                on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                            }
                            on_toggle(nid.clone(), window, cx);
                        });
                    }
                    menu = menu.child(row);
                }
                d = d.child(gpui::deferred(menu).with_priority(10));
            }

            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        "date-picker" => {
            let bound = state_bind_val(props.get("bind"));
            let current_val = bound.as_ref().map(|(_, v)| v.clone()).unwrap_or_default();
            let min_date = string_val(props.get("min"));
            let max_date = string_val(props.get("max"));
            let placeholder = string_val(props.get("placeholder"))
                .unwrap_or_else(|| "日付を選択".to_string());
            let size_pt = number_val(props.get("size")).unwrap_or(15.0).clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme).unwrap_or(theme.recessed_fill);
            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None => (12.0, 9.0),
            };
            let eff_radius = if radius > 0.0 { radius } else { 8.0 };

            let (init_y, init_m) = parse_iso_date(&current_val)
                .map(|(y, m, _)| (y, m))
                .unwrap_or((2026, 12));
            let open_ym = if !is_edit_mode {
                opts.open_date_picker.and_then(|(id, y, m)| {
                    (id == node.id.as_str()).then_some((y, m))
                })
            } else {
                None
            };

            let display_text = if current_val.is_empty() {
                placeholder
            } else {
                current_val.clone()
            };
            let text_col = if current_val.is_empty() {
                fg.opacity(0.45)
            } else {
                fg
            };

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .when(margin > 0.0, |el| el.m(px(margin)))
                .when(disabled, |el| el.opacity(0.45));

            d = apply_leaf_sizing(d, "date-picker", props, is_root, parent_is_hstack, true);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            let mut trigger = div()
                .id(SharedString::from(format!("dp_trig:{}", node.id)))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(pad_x))
                .py(px(pad_y))
                .rounded(px(eff_radius))
                .bg(bg)
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());
            trigger = apply_border(trigger, props, theme);
            trigger = apply_element_shadow(trigger, props);

            if !is_edit_mode && !disabled {
                let on_toggle = Rc::clone(&callbacks.on_toggle_date_picker);
                let nid = node.id.clone();
                trigger = trigger.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle(nid.clone(), init_y, init_m, window, cx);
                });
            }

            trigger = trigger
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .font_family(family.clone())
                        .font_weight(weight.to_gpui())
                        .text_size(px(size_pt))
                        .text_color(text_col)
                        .child(display_text),
                )
                .child(catalog_icon("calendar", 15.0, fg.opacity(0.7)));

            d = d.child(trigger);

            if let Some((cal_year, cal_month)) = open_ym {
                let (prev_y, prev_m) = prev_year_month(cal_year, cal_month);
                let (next_y, next_m) = next_year_month(cal_year, cal_month);
                let on_prev = Rc::clone(&callbacks.on_navigate_date_picker);
                let on_next = Rc::clone(&callbacks.on_navigate_date_picker);

                let header = div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pb(px(6.0))
                    .child(
                        div()
                            .id(SharedString::from(format!("dp_prev:{}", node.id)))
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .bg(theme.recessed_fill)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                on_prev(prev_y, prev_m, window, cx);
                            })
                            .child(catalog_icon("chevron-left", 14.0, theme.text_primary)),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(format!("{cal_year}年 {cal_month}月")),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("dp_next:{}", node.id)))
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .bg(theme.recessed_fill)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                on_next(next_y, next_m, window, cx);
                            })
                            .child(catalog_icon("chevron-right", 14.0, theme.text_primary)),
                    );

                let mut weekday_row = div().w_full().flex().flex_row().pb(px(4.0));
                for wd in ["日", "月", "火", "水", "木", "金", "土"] {
                    weekday_row = weekday_row.child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.5))
                            .text_color(theme.text_tertiary)
                            .child(wd),
                    );
                }

                let first_wd = weekday_of(cal_year, cal_month, 1) as usize;
                let total_days = days_in_month(cal_year, cal_month) as usize;
                let total_cells = (first_wd + total_days).div_ceil(7) * 7;

                let mut cal_bg = theme.popover_surface;
                cal_bg.a = 1.0;
                let mut cal = div()
                    .absolute()
                    .top(relative(1.0))
                    .left_0()
                    .w(px(252.0))
                    .mt(px(6.0))
                    .p(px(10.0))
                    .rounded(px(12.0))
                    .bg(cal_bg)
                    .shadow(theme.popover_shadows())
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(header)
                    .child(weekday_row);

                for week in 0..(total_cells / 7) {
                    let mut row = div().w_full().flex().flex_row().gap(px(2.0));
                    for col in 0..7 {
                        let cell_idx = week * 7 + col;
                        if cell_idx < first_wd || cell_idx >= first_wd + total_days {
                            row = row.child(div().flex_1().h(px(28.0)));
                            continue;
                        }
                        let day = (cell_idx - first_wd + 1) as u32;
                        let iso = format!("{cal_year:04}-{cal_month:02}-{day:02}");
                        let in_range = min_date.as_deref().is_none_or(|m| iso.as_str() >= m)
                            && max_date.as_deref().is_none_or(|m| iso.as_str() <= m);
                        let selected = iso == current_val;

                        let mut cell = div()
                            .id(SharedString::from(format!("dp_day:{}:{iso}", node.id)))
                            .flex_1()
                            .h(px(28.0))
                            .rounded(px(7.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .when(selected, |el| el.bg(accent).text_color(gpui::white()))
                            .when(!selected && in_range, |el| {
                                el.text_color(theme.text_primary).cursor_pointer()
                            })
                            .when(!in_range, |el| el.text_color(theme.text_tertiary).opacity(0.4))
                            .child(format!("{day}"));

                        if in_range
                            && let Some((state_name, _)) = &bound
                        {
                            let sname = state_name.clone();
                            let on_set = Rc::clone(&callbacks.on_set_state);
                            let on_toggle = Rc::clone(&callbacks.on_toggle_date_picker);
                            let on_act = Rc::clone(&callbacks.on_invoke_action);
                            let on_evt = Rc::clone(&callbacks.on_invoke_event);
                            let on_change_cb = on_change.clone();
                            let src_for_evt = source_id.clone();
                            let nid = node.id.clone();
                            cell = cell.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                on_set(sname.clone(), RuntimeValue::Str(iso.clone()), window, cx);
                                if let Some((action, args)) = &on_change_cb {
                                    on_act(action.clone(), args.clone(), window, cx);
                                }
                                if has_change_trigger {
                                    on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                                }
                                on_toggle(nid.clone(), cal_year, cal_month, window, cx);
                            });
                        }
                        row = row.child(cell);
                    }
                    cal = cal.child(row);
                }

                d = d.child(gpui::deferred(cal).with_priority(10));
            }

            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        "text-area" => {
            let placeholder = string_val(props.get("placeholder")).unwrap_or_default();
            let bound = state_bind_val(props.get("bind"));
            let rows = number_val(props.get("rows")).unwrap_or(4.0).clamp(1.0, 24.0);
            let size_pt = number_val(props.get("size")).unwrap_or(15.0).clamp(8.0, 72.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let bg = color_val(props.get("bg"), theme).unwrap_or(theme.recessed_fill);
            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None => (12.0, 10.0),
            };
            let eff_radius = if radius > 0.0 { radius } else { 8.0 };
            let ext_value = bound.as_ref().map(|(_, v)| v.as_str()).unwrap_or("");
            let input_key = format!("tf:{}:{}", opts.scope_id, node.id);
            let line_h = (size_pt * 1.38).max(20.0);
            let min_h = rows * line_h + pad_y * 2.0;

            let explicit_width = number_val(props.get("width"));
            let has_explicit_width = explicit_width.is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"));
            let ideal_content_w = default_text_field_content_width(&placeholder, size_pt, pad_x);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .min_w_0()
                .min_h(px(min_h))
                .when(margin > 0.0, |el| el.m(px(margin)))
                .rounded(px(eff_radius))
                .bg(bg)
                .when(disabled, |el| el.opacity(0.45));

            d = apply_leaf_sizing(d, "text-area", props, is_root, parent_is_hstack, true);
            d = apply_border(d, props, theme);
            d = apply_element_shadow(d, props);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            if is_edit_mode || disabled {
                let display = if ext_value.is_empty() {
                    placeholder
                } else {
                    ext_value.to_string()
                };
                let mut inner = div()
                    .w_full()
                    .min_w_0()
                    .px(px(pad_x))
                    .py(px(pad_y))
                    .font_family(family)
                    .font_weight(weight.to_gpui())
                    .text_size(px(size_pt))
                    .line_height(px(line_h))
                    .text_color(if ext_value.is_empty() {
                        fg.opacity(0.38)
                    } else {
                        fg
                    })
                    .child(display);
                if !has_explicit_width {
                    inner = inner.child(IntrinsicWidthSpacer::new(ideal_content_w));
                }
                d = d.child(inner);
            } else if let Some(input_entity) = text_inputs.get(&input_key) {
                d = d.child(input_entity.clone());
            }

            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        "password-field" => {
            let placeholder = string_val(props.get("placeholder")).unwrap_or_default();
            let bound = state_bind_val(props.get("bind"));
            let size_pt = number_val(props.get("size")).unwrap_or(16.0).clamp(8.0, 72.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let bg = color_val(props.get("bg"), theme).unwrap_or(theme.recessed_fill);
            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None => (12.0, 10.0),
            };
            let eff_radius = if radius > 0.0 { radius } else { 8.0 };
            let ext_value = bound.as_ref().map(|(_, v)| v.as_str()).unwrap_or("");
            let input_key = format!("tf:{}:{}", opts.scope_id, node.id);
            let revealed = opts
                .revealed_passwords
                .is_some_and(|set| set.contains(&node.id));

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .min_w_0()
                .when(margin > 0.0, |el| el.m(px(margin)))
                .rounded(px(eff_radius))
                .bg(bg)
                .when(disabled, |el| el.opacity(0.45));

            d = apply_leaf_sizing(d, "password-field", props, is_root, parent_is_hstack, true);
            d = apply_border(d, props, theme);
            d = apply_element_shadow(d, props);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            if is_edit_mode || disabled {
                let display = if ext_value.is_empty() {
                    placeholder
                } else if revealed {
                    ext_value.to_string()
                } else {
                    "•".repeat(ext_value.chars().count())
                };
                d = d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .px(px(pad_x))
                        .py(px(pad_y))
                        .font_family(family)
                        .font_weight(weight.to_gpui())
                        .text_size(px(size_pt))
                        .text_color(if ext_value.is_empty() {
                            fg.opacity(0.38)
                        } else {
                            fg
                        })
                        .child(display),
                );
            } else if let Some(input_entity) = text_inputs.get(&input_key) {
                d = d.child(div().flex_1().min_w_0().child(input_entity.clone()));
            }

            let eye_icon = if revealed { "eye-off" } else { "eye" };
            let mut eye_btn = div()
                .id(SharedString::from(format!("pw_eye:{}", node.id)))
                .mr(px(8.0))
                .w(px(26.0))
                .h(px(26.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer())
                .child(catalog_icon(eye_icon, 15.0, fg.opacity(0.6)));
            if !is_edit_mode && !disabled {
                let on_toggle_pw = Rc::clone(&callbacks.on_toggle_password_visibility);
                let nid = node.id.clone();
                eye_btn = eye_btn.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle_pw(nid.clone(), window, cx);
                });
            }
            d = d.child(eye_btn);
            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        "spinner" => {
            let dim = number_val(props.get("size")).unwrap_or(24.0).clamp(10.0, 128.0);
            let color = color_val(props.get("color"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = number_val(props.get("padding")).unwrap_or(0.0);
            let now_ms = opts.animation_now_ms.unwrap_or(0.0);
            let phase = ((now_ms / 900.0) % 1.0) as f32 * TAU;

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .when(margin > 0.0, |el| el.m(px(margin)))
                .when(pad > 0.0, |el| el.p(px(pad)))
                .rounded(px(radius));

            d = apply_leaf_sizing(d, "spinner", props, is_root, parent_is_hstack, false);
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border(d, props, theme);
            d = apply_element_shadow(d, props);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            let stroke_w = (dim * 0.11).clamp(2.0, 6.0);
            let track_col = color.opacity(0.2);
            let spinner_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);
                    let cx_p = ox + bw * 0.5;
                    let cy_p = oy + bh * 0.5;
                    let r = (bw.min(bh) * 0.5 - stroke_w * 0.6).max(3.0);

                    // Faint full ring
                    paint_arc_stroke(
                        window,
                        ArcStroke {
                            cx: cx_p,
                            cy: cy_p,
                            radius: r,
                            start: 0.0,
                            end: TAU,
                            stroke_w,
                            color: track_col,
                            steps: 32,
                        },
                    );
                    // Rotating 250-deg sweep
                    paint_arc_stroke(
                        window,
                        ArcStroke {
                            cx: cx_p,
                            cy: cy_p,
                            radius: r,
                            start: phase,
                            end: phase + PI * 1.4,
                            stroke_w,
                            color,
                            steps: 28,
                        },
                    );
                },
            )
            .w(px(dim))
            .h(px(dim))
            .flex_shrink_0();

            d = d.child(spinner_canvas);
            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        "divider" => {
            let vertical = keyword_val(props.get("orientation"))
                .is_some_and(|kw| kw.eq_ignore_ascii_case("vertical"));
            let thickness = number_val(props.get("thickness")).unwrap_or(1.0).clamp(0.5, 32.0);
            let color = color_val(props.get("color"), theme)
                .unwrap_or_else(|| theme.text_tertiary.opacity(0.32));
            let explicit_w = number_val(props.get("width"));
            let explicit_h = number_val(props.get("height"));

            let mut d = div()
                .id(elem_id)
                .relative()
                .bg(color)
                .flex_shrink_0()
                .when(margin > 0.0, |el| el.m(px(margin)));

            if vertical {
                d = d.w(px(explicit_w.unwrap_or(thickness)));
                if let Some(h) = explicit_h {
                    d = d.h(px(h));
                } else if let Some(pct) = percent_val(props.get("height")) {
                    d = d.h(relative(pct / 100.0));
                } else {
                    d = d.h_full().min_h(px(20.0));
                }
            } else {
                d = d.h(px(explicit_h.unwrap_or(thickness)));
                if let Some(w) = explicit_w {
                    d = d.w(px(w));
                } else if let Some(pct) = percent_val(props.get("width")) {
                    d = d.w(relative(pct / 100.0));
                } else {
                    d = d.w_full();
                }
            }

            d = apply_size_constraints(d, props, is_root);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);
            d = apply_motion_and_offset(d, node, props, opts);
            Some(d.into_any_element())
        }

        _ => None,
    }
}

struct ArcStroke {
    cx: f32,
    cy: f32,
    radius: f32,
    start: f32,
    end: f32,
    stroke_w: f32,
    color: Hsla,
    steps: usize,
}

fn paint_arc_stroke(window: &mut gpui::Window, arc: ArcStroke) {
    let mut builder = PathBuilder::stroke(px(arc.stroke_w));
    for i in 0..=arc.steps {
        let t = i as f32 / arc.steps as f32;
        let angle = arc.start + (arc.end - arc.start) * t;
        let pt = point(
            px(arc.cx + arc.radius * angle.cos()),
            px(arc.cy + arc.radius * angle.sin()),
        );
        if i == 0 {
            builder.move_to(pt);
        } else {
            builder.line_to(pt);
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, arc.color);
    }
}

pub(crate) fn parse_iso_date(raw: &str) -> Option<(i32, u32, u32)> {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let y = raw[0..4].parse::<i32>().ok()?;
    let m = raw[5..7].parse::<u32>().ok()?;
    let d = raw[8..10].parse::<u32>().ok()?;
    if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
        return None;
    }
    Some((y, m, d))
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 30,
    }
}

/// Sakamoto's algorithm: returns 0 = Sunday .. 6 = Saturday.
fn weekday_of(year: i32, month: u32, day: u32) -> u32 {
    const OFFSETS: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let w = (y + y / 4 - y / 100 + y / 400 + OFFSETS[(month - 1) as usize] + day as i32) % 7;
    w.rem_euclid(7) as u32
}

fn prev_year_month(year: i32, month: u32) -> (i32, u32) {
    if month <= 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    }
}

fn next_year_month(year: i32, month: u32) -> (i32, u32) {
    if month >= 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    }
}

#[allow(dead_code)]
fn _keep_trigger_helper_used(
    a: &Option<(String, Vec<RuntimeValue>)>,
    b: bool,
    c: &str,
    d: &CanvasCallbacks,
    w: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    trigger_change_side_effects(a, b, c, d, w, cx);
}
