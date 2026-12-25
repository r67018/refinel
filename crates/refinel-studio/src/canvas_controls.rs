use crate::backend::StudioClientState;
use crate::canvas_view::{
    CanvasCallbacks, CanvasRenderOptions, CanvasSliderDragStart, IfTransitionFrame,
    IntrinsicWidthSpacer, NodeBoundsRegistry, action_val, apply_backdrop_and_border_with_rotation,
    apply_border_with_rotation, apply_corner_radii, apply_div_typography_flags,
    apply_element_shadow, apply_flex_prop, apply_margin_edges, apply_motion_and_transition,
    apply_node_text_transform, apply_padding_edges, apply_plain_div_typography_flags,
    apply_run_mode_gestures, apply_size_constraints, aspect_ratio_val, bool_val, color_val,
    default_text_field_content_width, effective_node_rotate_deg, effective_node_scale, flex_val,
    icon_name_val, is_fill_val, keyword_val, layout_visible_children_with_transitions,
    make_child_bounds_tracker, number_val, percent_val, render_node, resolved_corner_radii,
    resolved_margin_edges, resolved_padding_edges, should_open_link_url,
    should_prevent_flex_shrink, state_bind_val, string_val, wrap_child_interactive,
};
use crate::fonts::{FontCatalog, RefinelWeight};
use crate::icons::{catalog_icon, catalog_icon_transformed};
use crate::text_input::StudioTextInput;
use crate::theme::ResolvedTheme;
use gpui::{
    AnyElement, Bounds, Entity, Hsla, MouseButton, ObjectFit, PathBuilder, Pixels, SharedString,
    SharedUri, StyledImage, canvas, div, img, point, prelude::*, px, relative,
};
use refinel_core::ast::ViewKind;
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
    client.resolve_cached_local_image_path(raw_src)
}

pub(crate) fn apply_leaf_sizing(
    mut d: gpui::Stateful<gpui::Div>,
    kind: &str,
    props: &HashMap<String, ResolvedPropValue>,
    is_root: bool,
    parent_is_hstack: bool,
    default_full_width: bool,
    scale: f32,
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

    let flex_weight = flex_val(props);
    if let Some(weight) = flex_weight {
        d = apply_flex_prop(d, weight, parent_is_hstack);
    }

    if !(parent_is_hstack && flex_weight.is_some()) {
        if width_fill {
            if parent_is_hstack {
                d = d.flex_1().min_w_0();
            } else {
                d = d.w_full().max_w_full();
            }
        } else if let Some(pct) = width_percent {
            d = d.w(relative(pct / 100.0)).min_w_0();
        } else if let Some(w) = explicit_w {
            d = d.w(px(w * scale));
        } else if default_full_width {
            if parent_is_hstack {
                d = d.flex_grow().flex_shrink().max_w_full();
            } else {
                d = d.w_full().max_w_full();
            }
        }
    }

    if !(!parent_is_hstack && flex_weight.is_some()) {
        if height_fill {
            if parent_is_hstack {
                d = d.h_full();
            } else {
                d = d.flex_1().min_h_0();
            }
        } else if let Some(pct) = height_percent {
            d = d.h(relative(pct / 100.0)).min_h_0();
        } else if let Some(h) = explicit_h {
            d = d.h(px(h * scale));
        }
    }

    let main_axis_fill = flex_weight.is_some()
        || if parent_is_hstack {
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

fn state_is_int(client: &StudioClientState, state_name: &str, fallback: &str) -> bool {
    if let Some(val) = client
        .snapshot
        .as_ref()
        .and_then(|s| s.state.get(state_name))
    {
        return matches!(val, RuntimeValue::Int(_));
    }
    fallback.parse::<i64>().is_ok()
}

pub(crate) fn compute_stepper_next_value(
    current: f64,
    delta: f64,
    min: f64,
    max: f64,
    is_int: bool,
) -> Option<RuntimeValue> {
    let clamped = (current + delta).clamp(min, max);
    if is_int {
        let cur_i = current.round() as i64;
        let next_i = clamped.round() as i64;
        (next_i != cur_i).then_some(RuntimeValue::Int(next_i))
    } else {
        let next_f = (clamped * 1_000_000.0).round() / 1_000_000.0;
        let cur_f = (current * 1_000_000.0).round() / 1_000_000.0;
        ((next_f - cur_f).abs() > 1e-9).then_some(RuntimeValue::Float(next_f))
    }
}

pub(crate) fn format_stepper_value(value: f64, is_int: bool) -> String {
    if is_int {
        format!("{}", value.round() as i64)
    } else {
        let rounded = (value * 10_000.0).round() / 10_000.0;
        let s = format!("{rounded:.4}");
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" {
            "0".to_string()
        } else {
            trimmed.to_string()
        }
    }
}

fn contrasting_label_on(bg: Hsla) -> Hsla {
    // High-contrast label guaranteed never to match background hue/lightness.
    if bg.l > 0.68 {
        gpui::hsla(0.0, 0.0, 0.08, 1.0)
    } else {
        gpui::white()
    }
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
    kind: ViewKind,
    node: &RenderNode,
    elem_id: SharedString,
    props: &HashMap<String, ResolvedPropValue>,
    radius: f32,
    is_root: bool,
    parent_is_hstack: bool,
    is_rtl: bool,
    transition_frame: Option<IfTransitionFrame>,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    text_inputs: &HashMap<String, Entity<StudioTextInput>>,
    bounds_reg: &Rc<RefCell<NodeBoundsRegistry>>,
    opts: &CanvasRenderOptions<'_>,
    callbacks: &CanvasCallbacks,
    is_edit_mode: bool,
    bounds_tracker: AnyElement,
    wrap_interactive: impl FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div>,
) -> Option<AnyElement> {
    let source_id = node.source_id.clone().unwrap_or_else(|| node.id.clone());
    let disabled = bool_val(props.get("disabled")).unwrap_or(false);
    let margin = resolved_margin_edges(props);
    let eff_scale = (effective_node_scale(node, props, opts)
        * transition_frame.map(|f| f.scale).unwrap_or(1.0))
    .clamp(0.0, 10.0);
    let eff_rotate_deg = effective_node_rotate_deg(node, props, opts);
    let on_change =
        action_val(props.get("on-change")).map(|(name, args)| (name.to_string(), args.to_vec()));
    let has_change_trigger = opts.has_animation_trigger(client, "change", &source_id);

    match kind {
        ViewKind::Image => {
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
            let pad = resolved_padding_edges(props, 0.0, 0.0);
            let explicit_w = number_val(props.get("width"));
            let explicit_h = number_val(props.get("height"));
            let has_w = explicit_w.is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"));
            let has_h = explicit_h.is_some()
                || percent_val(props.get("height")).is_some()
                || is_fill_val(props.get("height"));

            let corner_radii = resolved_corner_radii(props, 0.0);
            let max_radius = corner_radii
                .0
                .max(corner_radii.1)
                .max(corner_radii.2)
                .max(corner_radii.3);
            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden();
            d = apply_corner_radii(d, corner_radii);
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);

            d = apply_leaf_sizing(
                d,
                "image",
                props,
                is_root,
                parent_is_hstack,
                false,
                eff_scale,
            );
            let has_aspect_ratio = aspect_ratio_val(props.get("aspect-ratio")).is_some();
            if !is_root && !has_w && (!has_aspect_ratio || !has_h) {
                d = d.w(px(200.0 * eff_scale));
            }
            if !is_root && !has_h && !has_aspect_ratio {
                d = d.h(px(140.0 * eff_scale));
            }
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            } else {
                d = d.bg(theme.recessed_fill);
            }
            d = apply_element_shadow(d, props, theme);
            d = wrap_interactive(d);
            d = apply_run_mode_gestures(d, node, props, client, opts, callbacks, is_edit_mode);
            d = apply_backdrop_and_border_with_rotation(
                d,
                props,
                corner_radii,
                eff_rotate_deg,
                theme,
            );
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

            let inner_radius = (max_radius - pad.min_side()).max(0.0);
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

            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Toggle => {
            let label = apply_node_text_transform(
                &string_val(props.get("label")).unwrap_or_default(),
                props,
            );
            let bound = state_bind_val(props.get("bind"));
            let checked = bound
                .as_ref()
                .map(|(n, v)| bound_bool(client, n, v))
                .unwrap_or(false);
            let size_pt = number_val(props.get("size"))
                .unwrap_or(15.0)
                .clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = resolved_padding_edges(props, 0.0, 0.0);

            let track_h = (size_pt * 1.6).clamp(22.0, 32.0);
            let track_w = (track_h * 1.82).round();
            let thumb_d = (track_h - 4.0).max(14.0);
            let thumb_offset = if checked {
                track_w - thumb_d - 2.0
            } else {
                2.0
            };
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
                .rounded(px(radius))
                .when(disabled, |el| el.opacity(0.45))
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);

            d = apply_leaf_sizing(
                d,
                "toggle",
                props,
                is_root,
                parent_is_hstack,
                false,
                eff_scale,
            );
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
            d = wrap_interactive(d);

            if !is_edit_mode
                && !disabled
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
            if !node.children.is_empty() {
                let mut label_row = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(is_rtl, |el| el.flex_row_reverse())
                    .when(!is_rtl, |el| el.flex_row())
                    .items_center()
                    .gap(px(6.0));
                let visible_children = layout_visible_children_with_transitions(
                    &node.children,
                    client,
                    opts.apply_live_overrides,
                    opts,
                    is_rtl,
                );
                for (child, child_frame) in &visible_children {
                    label_row = label_row.child(render_node(
                        child,
                        Some(&node.id),
                        false,
                        true,
                        is_rtl,
                        *child_frame,
                        client,
                        theme,
                        fonts,
                        text_inputs,
                        bounds_reg,
                        opts,
                        callbacks,
                        is_edit_mode,
                    ));
                }
                d = d.justify_between().child(label_row);
            } else if !label.is_empty() {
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
            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Checkbox => {
            let label = apply_node_text_transform(
                &string_val(props.get("label")).unwrap_or_default(),
                props,
            );
            let bound = state_bind_val(props.get("bind"));
            let checked = bound
                .as_ref()
                .map(|(n, v)| bound_bool(client, n, v))
                .unwrap_or(false);
            let size_pt = number_val(props.get("size"))
                .unwrap_or(15.0)
                .clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = resolved_padding_edges(props, 0.0, 0.0);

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
                .rounded(px(radius))
                .when(disabled, |el| el.opacity(0.45))
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);

            d = apply_leaf_sizing(
                d,
                "checkbox",
                props,
                is_root,
                parent_is_hstack,
                false,
                eff_scale,
            );
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
            d = wrap_interactive(d);

            if !is_edit_mode
                && !disabled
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
                box_el = box_el.child(catalog_icon(
                    "check",
                    (box_dim * 0.68).max(11.0),
                    gpui::white(),
                ));
            }

            d = d.child(bounds_tracker).child(box_el);
            if !node.children.is_empty() {
                let mut label_row = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(is_rtl, |el| el.flex_row_reverse())
                    .when(!is_rtl, |el| el.flex_row())
                    .items_center()
                    .gap(px(6.0));
                let visible_children = layout_visible_children_with_transitions(
                    &node.children,
                    client,
                    opts.apply_live_overrides,
                    opts,
                    is_rtl,
                );
                for (child, child_frame) in &visible_children {
                    label_row = label_row.child(render_node(
                        child,
                        Some(&node.id),
                        false,
                        true,
                        is_rtl,
                        *child_frame,
                        client,
                        theme,
                        fonts,
                        text_inputs,
                        bounds_reg,
                        opts,
                        callbacks,
                        is_edit_mode,
                    ));
                }
                d = d.child(label_row);
            } else if !label.is_empty() {
                d = d.child(
                    div()
                        .font_family(family)
                        .font_weight(weight.to_gpui())
                        .text_size(px(size_pt))
                        .text_color(fg)
                        .child(label),
                );
            }
            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Slider => {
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
            let pad = resolved_padding_edges(props, 0.0, 0.0);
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
                .rounded(px(radius))
                .when(disabled, |el| el.opacity(0.45))
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);

            d = apply_leaf_sizing(
                d,
                "slider",
                props,
                is_root,
                parent_is_hstack,
                true,
                eff_scale,
            );
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
            d = wrap_interactive(d);

            if !is_edit_mode
                && !disabled
                && let Some((state_name, fallback)) = bound
            {
                let is_int = state_is_int(client, &state_name, &fallback);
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
                            change_event_source: has_change_trigger.then(|| src_for_evt.clone()),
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
                    window.paint_quad(
                        gpui::fill(
                            Bounds::new(
                                point(px(track_x0), px(cy - track_h * 0.5)),
                                gpui::size(px(track_w), px(track_h)),
                            ),
                            track_bg,
                        )
                        .corner_radii(gpui::Corners::all(px(track_h * 0.5))),
                    );

                    // Active fill
                    let fill_w = (track_w * frac).max(0.0);
                    if fill_w > 0.5 {
                        window.paint_quad(
                            gpui::fill(
                                Bounds::new(
                                    point(px(track_x0), px(cy - track_h * 0.5)),
                                    gpui::size(px(fill_w), px(track_h)),
                                ),
                                accent,
                            )
                            .corner_radii(gpui::Corners::all(px(track_h * 0.5))),
                        );
                    }

                    // Thumb
                    let cx_pos = track_x0 + track_w * frac;
                    let knob_bounds = Bounds::new(
                        point(px(cx_pos - knob_r), px(cy - knob_r)),
                        gpui::size(px(knob_r * 2.0), px(knob_r * 2.0)),
                    );
                    window.paint_shadows(knob_bounds, gpui::Corners::all(px(knob_r)), &knob_shadow);
                    window.paint_quad(
                        gpui::fill(knob_bounds, gpui::white())
                            .corner_radii(gpui::Corners::all(px(knob_r))),
                    );
                },
            )
            .w_full()
            .h(px(28.0));

            d = d.child(bounds_tracker).child(slider_canvas);
            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Select => {
            let bound = state_bind_val(props.get("bind"));
            let current_val = bound.as_ref().map(|(_, v)| v.clone()).unwrap_or_default();
            let options = string_list_val(props.get("options"));
            let placeholder = string_val(props.get("placeholder"))
                .unwrap_or_else(|| "選択してください".to_string());
            let size_pt = number_val(props.get("size"))
                .unwrap_or(15.0)
                .clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme).unwrap_or(theme.recessed_fill);
            let pad = resolved_padding_edges(props, 12.0, 9.0);
            let eff_radius = if radius > 0.0 { radius } else { 8.0 };
            let option_nodes: Vec<&RenderNode> = node
                .children
                .iter()
                .filter(|c| c.kind == "option")
                .collect();
            let has_selected_option_child = is_edit_mode
                && client.selected_node_id.as_deref().is_some_and(|sel| {
                    option_nodes
                        .iter()
                        .any(|opt| opt.id == sel || opt.find_by_id(sel).is_some())
                });
            let is_open = (!is_edit_mode && opts.open_select_id == Some(node.id.as_str()))
                || has_selected_option_child;

            let display_text = if current_val.is_empty() {
                placeholder
            } else if !option_nodes.is_empty() {
                option_nodes
                    .iter()
                    .find_map(|opt_node| {
                        let op = opts.node_props(opt_node, client);
                        let val = string_val(op.get("value")).unwrap_or_default();
                        if val == current_val {
                            let raw = string_val(op.get("label")).unwrap_or(val);
                            Some(apply_node_text_transform(&raw, &op))
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| current_val.clone())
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
                .when(disabled, |el| el.opacity(0.45));
            d = apply_margin_edges(d, margin);

            d = apply_leaf_sizing(
                d,
                "select",
                props,
                is_root,
                parent_is_hstack,
                true,
                eff_scale,
            );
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
                .rounded(px(eff_radius))
                .bg(bg)
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());
            trigger = apply_padding_edges(trigger, pad);
            trigger = apply_border_with_rotation(trigger, props, eff_rotate_deg, theme);
            trigger = apply_element_shadow(trigger, props, theme);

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

                if !option_nodes.is_empty() {
                    for (idx, opt_node) in option_nodes.iter().enumerate() {
                        let op = opts.node_props(opt_node, client);
                        let opt_value = string_val(op.get("value")).unwrap_or_default();
                        let opt_label = string_val(op.get("label")).unwrap_or_default();
                        let opt_icon = icon_name_val(op.get("icon"));
                        let opt_disabled = bool_val(op.get("disabled")).unwrap_or(false);
                        let opt_accent = color_val(op.get("accent"), theme).unwrap_or(accent);
                        let opt_fg =
                            color_val(op.get("color"), theme).unwrap_or(theme.text_primary);
                        let opt_family = if op.contains_key("font") {
                            fonts.resolve(op.get("font"))
                        } else {
                            family.clone()
                        };
                        let opt_weight = RefinelWeight::from_keyword(
                            keyword_val(op.get("weight")),
                            RefinelWeight::Regular,
                        );
                        let opt_size_pt = number_val(op.get("size"))
                            .unwrap_or(size_pt.min(15.0))
                            .clamp(9.0, 36.0);
                        let selected = opt_value == current_val;
                        let item_color = if selected { opt_accent } else { opt_fg };

                        let mut row = div()
                            .id(SharedString::from(format!("sel_opt:{}:{idx}", node.id)))
                            .relative()
                            .w_full()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .when(opt_disabled, |el| el.opacity(0.4))
                            .when(!opt_disabled && !is_edit_mode, |el| el.cursor_pointer())
                            .when(selected, |el| el.bg(opt_accent.opacity(0.14)))
                            .child(make_child_bounds_tracker(
                                opt_node,
                                Some(&node.id),
                                7.0,
                                !opt_node.children.is_empty(),
                                true,
                                bounds_reg,
                            ));
                        row = wrap_child_interactive(row, opt_node, opts, callbacks, is_edit_mode);

                        if !opt_node.children.is_empty() {
                            let mut content = div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .when(is_rtl, |el| el.flex_row_reverse())
                                .when(!is_rtl, |el| el.flex_row())
                                .items_center()
                                .gap(px(6.0));
                            let visible_children = layout_visible_children_with_transitions(
                                &opt_node.children,
                                client,
                                opts.apply_live_overrides,
                                opts,
                                is_rtl,
                            );
                            for (child, child_frame) in &visible_children {
                                content = content.child(render_node(
                                    child,
                                    Some(&opt_node.id),
                                    false,
                                    true,
                                    is_rtl,
                                    *child_frame,
                                    client,
                                    theme,
                                    fonts,
                                    text_inputs,
                                    bounds_reg,
                                    opts,
                                    callbacks,
                                    is_edit_mode,
                                ));
                            }
                            row = row.child(content);
                        } else {
                            let mut content = div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .when(is_rtl, |el| el.flex_row_reverse())
                                .when(!is_rtl, |el| el.flex_row())
                                .items_center()
                                .gap(px(6.0));
                            if let Some(ref icon_name) = opt_icon {
                                content = content.child(catalog_icon_transformed(
                                    icon_name, 14.0, item_color, 1.0, 0.0,
                                ));
                            }
                            let raw_label_to_show = if opt_label.is_empty() {
                                opt_value.clone()
                            } else {
                                opt_label
                            };
                            let label_to_show = apply_node_text_transform(&raw_label_to_show, &op);
                            if !label_to_show.is_empty() || opt_icon.is_none() {
                                content = content.child(
                                    div()
                                        .font_family(opt_family)
                                        .font_weight(opt_weight.to_gpui())
                                        .text_size(px(opt_size_pt))
                                        .text_color(item_color)
                                        .child(label_to_show),
                                );
                            }
                            row = row.child(content);
                        }
                        if selected {
                            row = row.child(catalog_icon("check", 14.0, opt_accent));
                        }
                        if !is_edit_mode
                            && !opt_disabled
                            && let Some((state_name, _)) = &bound
                        {
                            let sname = state_name.clone();
                            let opt_text = opt_value;
                            let on_set = Rc::clone(&callbacks.on_set_state);
                            let on_toggle = Rc::clone(&callbacks.on_toggle_select);
                            let on_act = Rc::clone(&callbacks.on_invoke_action);
                            let on_evt = Rc::clone(&callbacks.on_invoke_event);
                            let on_change_cb = on_change.clone();
                            let src_for_evt = source_id.clone();
                            let nid = node.id.clone();
                            row = row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                on_set(
                                    sname.clone(),
                                    RuntimeValue::Str(opt_text.clone()),
                                    window,
                                    cx,
                                );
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
                } else {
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
                                on_set(
                                    sname.clone(),
                                    RuntimeValue::Str(opt_text.clone()),
                                    window,
                                    cx,
                                );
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
                }
                d = d.child(gpui::deferred(menu).with_priority(10));
            }

            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::DatePicker => {
            let bound = state_bind_val(props.get("bind"));
            let current_val = bound.as_ref().map(|(_, v)| v.clone()).unwrap_or_default();
            let min_date = string_val(props.get("min"));
            let max_date = string_val(props.get("max"));
            let placeholder =
                string_val(props.get("placeholder")).unwrap_or_else(|| "日付を選択".to_string());
            let size_pt = number_val(props.get("size"))
                .unwrap_or(15.0)
                .clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme).unwrap_or(theme.recessed_fill);
            let pad = resolved_padding_edges(props, 12.0, 9.0);
            let eff_radius = if radius > 0.0 { radius } else { 8.0 };

            let (init_y, init_m) = parse_iso_date(&current_val)
                .map(|(y, m, _)| (y, m))
                .unwrap_or((2026, 12));
            let open_ym = if !is_edit_mode {
                opts.open_date_picker
                    .and_then(|(id, y, m)| (id == node.id.as_str()).then_some((y, m)))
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
                .when(disabled, |el| el.opacity(0.45));
            d = apply_margin_edges(d, margin);

            d = apply_leaf_sizing(
                d,
                "date-picker",
                props,
                is_root,
                parent_is_hstack,
                true,
                eff_scale,
            );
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
                .rounded(px(eff_radius))
                .bg(bg)
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());
            trigger = apply_padding_edges(trigger, pad);
            trigger = apply_border_with_rotation(trigger, props, eff_rotate_deg, theme);
            trigger = apply_element_shadow(trigger, props, theme);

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
                            .when(!in_range, |el| {
                                el.text_color(theme.text_tertiary).opacity(0.4)
                            })
                            .child(format!("{day}"));

                        if in_range && let Some((state_name, _)) = &bound {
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

            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::TextArea => {
            let placeholder = string_val(props.get("placeholder")).unwrap_or_default();
            let bound = state_bind_val(props.get("bind"));
            let rows = number_val(props.get("rows"))
                .unwrap_or(4.0)
                .clamp(1.0, 24.0);
            let size_pt = number_val(props.get("size"))
                .unwrap_or(15.0)
                .clamp(8.0, 72.0);
            let italic = bool_val(props.get("italic")).unwrap_or(false);
            let tabular_nums = bool_val(props.get("tabular-nums")).unwrap_or(false);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let bg = color_val(props.get("bg"), theme).unwrap_or(theme.recessed_fill);
            let pad = resolved_padding_edges(props, 12.0, 10.0);
            let eff_radius = if radius > 0.0 { radius } else { 8.0 };
            let ext_value = bound.as_ref().map(|(_, v)| v.as_str()).unwrap_or("");
            let input_key = format!("tf:{}:{}", opts.scope_id, node.id);
            let line_h = (size_pt * 1.38).max(20.0);
            let min_h = rows * line_h + pad.top + pad.bottom;

            let explicit_width = number_val(props.get("width"));
            let has_explicit_width = explicit_width.is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"));
            let ideal_content_w = default_text_field_content_width(
                &placeholder,
                size_pt,
                (pad.left + pad.right) * 0.5,
            );

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .min_w_0()
                .min_h(px(min_h))
                .rounded(px(eff_radius))
                .bg(bg)
                .when(disabled, |el| el.opacity(0.45));
            d = apply_margin_edges(d, margin);

            d = apply_leaf_sizing(
                d,
                "text-area",
                props,
                is_root,
                parent_is_hstack,
                true,
                eff_scale,
            );
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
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
                    .pt(px(pad.top))
                    .pr(px(pad.right))
                    .pb(px(pad.bottom))
                    .pl(px(pad.left))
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
                inner = apply_plain_div_typography_flags(inner, italic, tabular_nums);
                if !has_explicit_width {
                    inner = inner.child(IntrinsicWidthSpacer::new(ideal_content_w));
                }
                d = d.child(inner);
            } else if let Some(input_entity) = text_inputs.get(&input_key) {
                d = d.child(input_entity.clone());
            }

            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::PasswordField => {
            let placeholder = string_val(props.get("placeholder")).unwrap_or_default();
            let bound = state_bind_val(props.get("bind"));
            let size_pt = number_val(props.get("size"))
                .unwrap_or(16.0)
                .clamp(8.0, 72.0);
            let italic = bool_val(props.get("italic")).unwrap_or(false);
            let tabular_nums = bool_val(props.get("tabular-nums")).unwrap_or(false);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let bg = color_val(props.get("bg"), theme).unwrap_or(theme.recessed_fill);
            let pad = resolved_padding_edges(props, 12.0, 10.0);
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
                .rounded(px(eff_radius))
                .bg(bg)
                .when(disabled, |el| el.opacity(0.45));
            d = apply_margin_edges(d, margin);

            d = apply_leaf_sizing(
                d,
                "password-field",
                props,
                is_root,
                parent_is_hstack,
                true,
                eff_scale,
            );
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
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
                let mut display_div = div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .pt(px(pad.top))
                    .pr(px(pad.right))
                    .pb(px(pad.bottom))
                    .pl(px(pad.left))
                    .font_family(family)
                    .font_weight(weight.to_gpui())
                    .text_size(px(size_pt))
                    .text_color(if ext_value.is_empty() {
                        fg.opacity(0.38)
                    } else {
                        fg
                    })
                    .child(display);
                display_div = apply_plain_div_typography_flags(display_div, italic, tabular_nums);
                d = d.child(display_div);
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
            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Spinner => {
            let dim =
                (number_val(props.get("size")).unwrap_or(24.0) * eff_scale).clamp(10.0, 128.0);
            let color = color_val(props.get("color"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = resolved_padding_edges(props, 0.0, 0.0);
            let now_ms = opts.animation_now_ms.unwrap_or(0.0);
            let phase = ((now_ms / 900.0) % 1.0) as f32 * TAU;

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius));
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);

            d = apply_leaf_sizing(
                d,
                "spinner",
                props,
                is_root,
                parent_is_hstack,
                false,
                eff_scale,
            );
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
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
            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Divider => {
            let vertical = keyword_val(props.get("orientation"))
                .is_some_and(|kw| kw.eq_ignore_ascii_case("vertical"));
            let thickness = number_val(props.get("thickness"))
                .unwrap_or(1.0)
                .clamp(0.5, 32.0);
            let color = color_val(props.get("color"), theme)
                .unwrap_or_else(|| theme.text_tertiary.opacity(0.32));
            let explicit_w = number_val(props.get("width"));
            let explicit_h = number_val(props.get("height"));

            let mut d = div().id(elem_id).relative().bg(color).flex_shrink_0();
            d = apply_margin_edges(d, margin);

            if vertical {
                d = d.w(px(explicit_w.unwrap_or(thickness)));
                if let Some(h) = explicit_h {
                    d = d.h(px(h * eff_scale));
                } else if let Some(pct) = percent_val(props.get("height")) {
                    d = d.h(relative(pct / 100.0));
                } else {
                    d = d.h_full().min_h(px(20.0));
                }
            } else {
                d = d.h(px(explicit_h.unwrap_or(thickness)));
                if let Some(w) = explicit_w {
                    d = d.w(px(w * eff_scale));
                } else if let Some(pct) = percent_val(props.get("width")) {
                    d = d.w(relative(pct / 100.0));
                } else {
                    d = d.w_full();
                }
            }

            d = apply_size_constraints(d, props, is_root);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);
            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Progress => {
            // `progress` intentionally has NO `:bg`; track uses a neutral theme fill and bar uses `:color`.
            let color = color_val(props.get("color"), theme).unwrap_or(theme.accent);
            let pad = resolved_padding_edges(props, 0.0, 0.0);
            let bar_h = number_val(props.get("height"))
                .unwrap_or(6.0)
                .clamp(2.0, 48.0);
            let track_r = if radius > 0.0 { radius } else { bar_h * 0.5 };
            let track_bg = if theme.is_dark {
                gpui::hsla(0.0, 0.0, 1.0, 0.16)
            } else {
                gpui::hsla(0.0, 0.0, 0.0, 0.10)
            };

            let value_opt = number_val(props.get("value")).filter(|v| v.is_finite());
            let max_val = number_val(props.get("max"))
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(1.0);
            let now_ms = opts.animation_now_ms.unwrap_or(0.0);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .justify_center()
                .rounded(px(track_r));
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);
            d = apply_leaf_sizing(
                d,
                "progress",
                props,
                is_root,
                parent_is_hstack,
                true,
                eff_scale,
            );
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            let progress_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width).max(1.0);
                    let bh = f32::from(bounds.size.height).max(2.0);
                    let r = track_r.min(bh * 0.5);
                    let radii = gpui::Corners::all(px(r));

                    // Track
                    window.paint_quad(gpui::fill(bounds, track_bg).corner_radii(radii));

                    // Fill bar (determinate or indeterminate sweep)
                    if let Some(val) = value_opt {
                        let frac = (val / max_val).clamp(0.0, 1.0);
                        let fill_w = (bw * frac).max(0.0);
                        if fill_w > 0.5 {
                            window.paint_quad(
                                gpui::fill(
                                    Bounds::new(
                                        point(px(ox), px(oy)),
                                        gpui::size(px(fill_w), px(bh)),
                                    ),
                                    color,
                                )
                                .corner_radii(radii),
                            );
                        }
                    } else {
                        let phase = ((now_ms / 1200.0) % 1.0) as f32;
                        let seg_w = (bw * 0.36).max(12.0).min(bw);
                        let travel = bw + seg_w;
                        let seg_x0 = (ox - seg_w + travel * phase).max(ox);
                        let seg_x1 = (ox - seg_w + travel * phase + seg_w).min(ox + bw);
                        let draw_w = (seg_x1 - seg_x0).max(0.0);
                        if draw_w > 0.5 {
                            window.paint_quad(
                                gpui::fill(
                                    Bounds::new(
                                        point(px(seg_x0), px(oy)),
                                        gpui::size(px(draw_w), px(bh)),
                                    ),
                                    color,
                                )
                                .corner_radii(radii),
                            );
                        }
                    }
                },
            )
            .w_full()
            .h(px(bar_h));

            d = d.child(progress_canvas);
            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Segmented => {
            let bound = state_bind_val(props.get("bind"));
            let current_val = bound
                .as_ref()
                .and_then(|(name, fallback)| {
                    client
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.state.get(name))
                        .and_then(|v| v.as_str().map(ToOwned::to_owned))
                        .or_else(|| Some(fallback.clone()))
                })
                .unwrap_or_default();
            let options = string_list_val(props.get("options"));
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let track_bg = color_val(props.get("bg"), theme).unwrap_or(theme.recessed_fill);
            let pad = resolved_padding_edges(props, 3.0, 3.0);
            let eff_radius = if radius > 0.0 { radius } else { 9.0 };
            let seg_radius = (eff_radius - 2.0).max(4.0);
            let active_fg = contrasting_label_on(accent);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .rounded(px(eff_radius))
                .bg(track_bg)
                .when(disabled, |el| el.opacity(0.45));
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);
            d = apply_leaf_sizing(
                d,
                "segmented",
                props,
                is_root,
                parent_is_hstack,
                true,
                eff_scale,
            );
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            let option_nodes: Vec<&RenderNode> = node
                .children
                .iter()
                .filter(|c| c.kind == "option")
                .collect();
            if !option_nodes.is_empty() {
                for (idx, opt_node) in option_nodes.iter().enumerate() {
                    let op = opts.node_props(opt_node, client);
                    let opt_value = string_val(op.get("value")).unwrap_or_default();
                    let opt_label = string_val(op.get("label")).unwrap_or_default();
                    let opt_icon = icon_name_val(op.get("icon"));
                    let opt_disabled = disabled || bool_val(op.get("disabled")).unwrap_or(false);
                    let opt_accent = color_val(op.get("accent"), theme).unwrap_or(accent);
                    let opt_fg = color_val(op.get("color"), theme).unwrap_or(fg);
                    let opt_active_fg = if op.contains_key("color") {
                        opt_fg
                    } else {
                        contrasting_label_on(opt_accent)
                    };
                    let opt_family = fonts.resolve(op.get("font"));
                    let opt_size_pt = number_val(op.get("size")).unwrap_or(13.0).clamp(9.0, 36.0);
                    let selected = opt_value == current_val;
                    let opt_weight = RefinelWeight::from_keyword(
                        keyword_val(op.get("weight")),
                        if selected {
                            RefinelWeight::Semibold
                        } else {
                            RefinelWeight::Medium
                        },
                    );
                    let item_color = if selected {
                        opt_active_fg
                    } else {
                        opt_fg.opacity(0.78)
                    };

                    let mut seg = div()
                        .id(SharedString::from(format!("seg_opt:{}:{idx}", node.id)))
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(seg_radius))
                        .flex()
                        .when(is_rtl, |el| el.flex_row_reverse())
                        .when(!is_rtl, |el| el.flex_row())
                        .items_center()
                        .justify_center()
                        .gap(px(5.0))
                        .when(selected, |el| el.bg(opt_accent))
                        .when(opt_disabled && !disabled, |el| el.opacity(0.4))
                        .when(!opt_disabled && !is_edit_mode, |el| el.cursor_pointer())
                        .child(make_child_bounds_tracker(
                            opt_node,
                            Some(&node.id),
                            seg_radius,
                            !opt_node.children.is_empty(),
                            true,
                            bounds_reg,
                        ));
                    seg = wrap_child_interactive(seg, opt_node, opts, callbacks, is_edit_mode);

                    if !opt_node.children.is_empty() {
                        let visible_children = layout_visible_children_with_transitions(
                            &opt_node.children,
                            client,
                            opts.apply_live_overrides,
                            opts,
                            is_rtl,
                        );
                        for (child, child_frame) in &visible_children {
                            seg = seg.child(render_node(
                                child,
                                Some(&opt_node.id),
                                false,
                                true,
                                is_rtl,
                                *child_frame,
                                client,
                                theme,
                                fonts,
                                text_inputs,
                                bounds_reg,
                                opts,
                                callbacks,
                                is_edit_mode,
                            ));
                        }
                    } else {
                        if let Some(ref icon_name) = opt_icon {
                            seg = seg.child(catalog_icon_transformed(
                                icon_name, 14.0, item_color, 1.0, 0.0,
                            ));
                        }
                        if !opt_label.is_empty() || opt_icon.is_none() {
                            seg = seg.child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .font_family(opt_family)
                                    .font_weight(opt_weight.to_gpui())
                                    .text_size(px(opt_size_pt))
                                    .text_color(item_color)
                                    .child(apply_node_text_transform(
                                        if opt_label.is_empty() {
                                            opt_value.as_str()
                                        } else {
                                            opt_label.as_str()
                                        },
                                        &op,
                                    )),
                            );
                        }
                    }

                    if !is_edit_mode
                        && !opt_disabled
                        && let Some((state_name, _)) = &bound
                    {
                        let sname = state_name.clone();
                        let on_set = Rc::clone(&callbacks.on_set_state);
                        let on_act = Rc::clone(&callbacks.on_invoke_action);
                        let on_evt = Rc::clone(&callbacks.on_invoke_event);
                        let on_change_cb = on_change.clone();
                        let src_for_evt = source_id.clone();
                        let opt_val = opt_value;
                        seg = seg.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_set(
                                sname.clone(),
                                RuntimeValue::Str(opt_val.clone()),
                                window,
                                cx,
                            );
                            if let Some((action, args)) = &on_change_cb {
                                on_act(action.clone(), args.clone(), window, cx);
                            }
                            if has_change_trigger {
                                on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                            }
                        });
                    }
                    d = d.child(seg);
                }
            } else {
                for (idx, opt) in options.iter().enumerate() {
                    let selected = *opt == current_val;
                    let opt_label = opt.clone();
                    let mut seg = div()
                        .id(SharedString::from(format!("seg_opt:{}:{idx}", node.id)))
                        .flex_1()
                        .min_w_0()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(seg_radius))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(selected, |el| el.bg(accent))
                        .when(!disabled && !is_edit_mode, |el| el.cursor_pointer())
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .font_family(fonts.resolve(None))
                                .font_weight(if selected {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::MEDIUM
                                })
                                .text_size(px(13.0))
                                .text_color(if selected {
                                    active_fg
                                } else {
                                    fg.opacity(0.78)
                                })
                                .child(opt_label.clone()),
                        );

                    if !is_edit_mode
                        && !disabled
                        && let Some((state_name, _)) = &bound
                    {
                        let sname = state_name.clone();
                        let on_set = Rc::clone(&callbacks.on_set_state);
                        let on_act = Rc::clone(&callbacks.on_invoke_action);
                        let on_evt = Rc::clone(&callbacks.on_invoke_event);
                        let on_change_cb = on_change.clone();
                        let src_for_evt = source_id.clone();
                        let opt_val = opt.clone();
                        seg = seg.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_set(
                                sname.clone(),
                                RuntimeValue::Str(opt_val.clone()),
                                window,
                                cx,
                            );
                            if let Some((action, args)) = &on_change_cb {
                                on_act(action.clone(), args.clone(), window, cx);
                            }
                            if has_change_trigger {
                                on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                            }
                        });
                    }
                    d = d.child(seg);
                }
            }

            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Stepper => {
            let label = apply_node_text_transform(
                &string_val(props.get("label")).unwrap_or_default(),
                props,
            );
            let bound = state_bind_val(props.get("bind"));
            let min = number_val(props.get("min")).unwrap_or(0.0) as f64;
            let max = number_val(props.get("max")).unwrap_or(100.0) as f64;
            let step = number_val(props.get("step"))
                .map(|v| (v as f64).max(1e-6))
                .unwrap_or(1.0);
            let is_int = bound
                .as_ref()
                .map(|(n, f)| state_is_int(client, n, f))
                .unwrap_or(true);
            let current = bound
                .as_ref()
                .map(|(n, v)| bound_number(client, n, v))
                .unwrap_or(min)
                .clamp(min, max);
            let value_text = format_stepper_value(current, is_int);

            let size_pt = number_val(props.get("size"))
                .unwrap_or(15.0)
                .clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = resolved_padding_edges(props, 0.0, 0.0);

            let can_dec = !disabled && current > min + 1e-9;
            let can_inc = !disabled && current < max - 1e-9;

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .rounded(px(radius))
                .when(disabled, |el| el.opacity(0.45));
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);
            d = apply_leaf_sizing(
                d,
                "stepper",
                props,
                is_root,
                parent_is_hstack,
                false,
                eff_scale,
            );
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            if !node.children.is_empty() {
                let mut label_row = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(is_rtl, |el| el.flex_row_reverse())
                    .when(!is_rtl, |el| el.flex_row())
                    .items_center()
                    .gap(px(6.0));
                let visible_children = layout_visible_children_with_transitions(
                    &node.children,
                    client,
                    opts.apply_live_overrides,
                    opts,
                    is_rtl,
                );
                for (child, child_frame) in &visible_children {
                    label_row = label_row.child(render_node(
                        child,
                        Some(&node.id),
                        false,
                        true,
                        is_rtl,
                        *child_frame,
                        client,
                        theme,
                        fonts,
                        text_inputs,
                        bounds_reg,
                        opts,
                        callbacks,
                        is_edit_mode,
                    ));
                }
                d = d.child(label_row);
            } else if !label.is_empty() {
                d = d.child(
                    div()
                        .font_family(family.clone())
                        .font_weight(weight.to_gpui())
                        .text_size(px(size_pt))
                        .text_color(fg)
                        .child(label),
                );
            }

            let mut dec_btn = div()
                .id(SharedString::from(format!("step_dec:{}", node.id)))
                .w(px(30.0))
                .h(px(28.0))
                .rounded(px(7.0))
                .bg(theme.recessed_fill)
                .flex()
                .items_center()
                .justify_center()
                .when(!can_dec, |el| el.opacity(0.4))
                .when(can_dec && !is_edit_mode, |el| el.cursor_pointer())
                .child(catalog_icon("minus", 14.0, accent));
            if !is_edit_mode
                && can_dec
                && let Some((state_name, _)) = &bound
                && let Some(next_val) = compute_stepper_next_value(current, -step, min, max, is_int)
            {
                let sname = state_name.clone();
                let on_set = Rc::clone(&callbacks.on_set_state);
                let on_act = Rc::clone(&callbacks.on_invoke_action);
                let on_evt = Rc::clone(&callbacks.on_invoke_event);
                let on_change_cb = on_change.clone();
                let src_for_evt = source_id.clone();
                dec_btn = dec_btn.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_set(sname.clone(), next_val.clone(), window, cx);
                    if let Some((action, args)) = &on_change_cb {
                        on_act(action.clone(), args.clone(), window, cx);
                    }
                    if has_change_trigger {
                        on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                    }
                });
            }

            let mut val_el = div()
                .min_w(px(32.0))
                .px(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .font_family(family)
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_size(px(size_pt))
                .text_color(fg)
                .child(value_text);
            val_el = apply_plain_div_typography_flags(val_el, false, true);

            let mut inc_btn = div()
                .id(SharedString::from(format!("step_inc:{}", node.id)))
                .w(px(30.0))
                .h(px(28.0))
                .rounded(px(7.0))
                .bg(theme.recessed_fill)
                .flex()
                .items_center()
                .justify_center()
                .when(!can_inc, |el| el.opacity(0.4))
                .when(can_inc && !is_edit_mode, |el| el.cursor_pointer())
                .child(catalog_icon("plus", 14.0, accent));
            if !is_edit_mode
                && can_inc
                && let Some((state_name, _)) = &bound
                && let Some(next_val) = compute_stepper_next_value(current, step, min, max, is_int)
            {
                let sname = state_name.clone();
                let on_set = Rc::clone(&callbacks.on_set_state);
                let on_act = Rc::clone(&callbacks.on_invoke_action);
                let on_evt = Rc::clone(&callbacks.on_invoke_event);
                let on_change_cb = on_change.clone();
                let src_for_evt = source_id.clone();
                inc_btn = inc_btn.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_set(sname.clone(), next_val.clone(), window, cx);
                    if let Some((action, args)) = &on_change_cb {
                        on_act(action.clone(), args.clone(), window, cx);
                    }
                    if has_change_trigger {
                        on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                    }
                });
            }

            let controls = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .flex_shrink_0()
                .child(dec_btn)
                .child(val_el)
                .child(inc_btn);

            d = d.child(controls);
            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::Link => {
            let url = string_val(props.get("url")).unwrap_or_default();
            let label = apply_node_text_transform(
                &string_val(props.get("label")).unwrap_or_default(),
                props,
            );
            let icon_name = icon_name_val(props.get("icon"));
            let base_size_pt = number_val(props.get("size"))
                .unwrap_or(15.0)
                .clamp(6.0, 240.0);
            let size_pt = (base_size_pt * eff_scale).clamp(4.0, 360.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Medium,
            );
            let family = fonts.resolve(props.get("font"));
            let italic = bool_val(props.get("italic")).unwrap_or(false);
            let tabular_nums = bool_val(props.get("tabular-nums")).unwrap_or(false);
            let underline = bool_val(props.get("underline")).unwrap_or(true);
            let strikethrough = bool_val(props.get("strikethrough")).unwrap_or(false);
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = resolved_padding_edges(props, 0.0, 0.0);
            let has_label = !label.is_empty();

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .when(icon_name.is_some() && has_label, |el| el.gap(px(6.0)))
                .rounded(px(radius))
                .font_family(family)
                .font_weight(weight.to_gpui())
                .text_size(px(size_pt))
                .text_color(fg)
                .when(underline, |el| el.underline())
                .when(strikethrough, |el| el.line_through())
                .when(disabled, |el| el.opacity(0.45))
                .when(!disabled || is_edit_mode, |el| el.cursor_pointer());
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);
            d = apply_div_typography_flags(d, italic, tabular_nums);
            d = apply_leaf_sizing(
                d,
                "link",
                props,
                is_root,
                parent_is_hstack,
                false,
                eff_scale,
            );
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
            d = wrap_interactive(d);

            if !disabled && should_open_link_url(&url, is_edit_mode, opts.is_ui_test_active) {
                let target_url = url.clone();
                d = d.on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                    cx.stop_propagation();
                    cx.open_url(&target_url);
                });
            }

            d = d.child(bounds_tracker);
            if !node.children.is_empty() {
                let visible_children = layout_visible_children_with_transitions(
                    &node.children,
                    client,
                    opts.apply_live_overrides,
                    opts,
                    is_rtl,
                );
                for (child, child_frame) in &visible_children {
                    d = d.child(render_node(
                        child,
                        Some(&node.id),
                        false,
                        true,
                        is_rtl,
                        *child_frame,
                        client,
                        theme,
                        fonts,
                        text_inputs,
                        bounds_reg,
                        opts,
                        callbacks,
                        is_edit_mode,
                    ));
                }
            } else {
                if let Some(ref name) = icon_name {
                    d = d.child(catalog_icon_transformed(
                        name,
                        (base_size_pt * 0.92).clamp(12.0, 28.0),
                        fg,
                        eff_scale,
                        eff_rotate_deg,
                    ));
                }
                if has_label || icon_name.is_none() {
                    d = d.child(div().whitespace_nowrap().child(label));
                }
            }
            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::RadioGroup => {
            let bound = state_bind_val(props.get("bind"));
            let current_val = bound
                .as_ref()
                .and_then(|(name, fallback)| {
                    client
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.state.get(name))
                        .and_then(|v| v.as_str().map(ToOwned::to_owned))
                        .or_else(|| Some(fallback.clone()))
                })
                .unwrap_or_default();
            let options = string_list_val(props.get("options"));
            let horizontal = keyword_val(props.get("direction"))
                .is_some_and(|kw| kw.eq_ignore_ascii_case("horizontal"));
            let gap = number_val(props.get("gap")).unwrap_or(8.0).max(0.0);
            let size_pt = number_val(props.get("size"))
                .unwrap_or(15.0)
                .clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let bg = color_val(props.get("bg"), theme);
            let pad = resolved_padding_edges(props, 0.0, 0.0);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .when(horizontal && is_rtl, |el| el.flex_row_reverse())
                .when(horizontal && !is_rtl, |el| el.flex_row())
                .when(!horizontal, |el| el.flex_col())
                .gap(px(gap))
                .rounded(px(radius))
                .when(disabled, |el| el.opacity(0.45));
            d = apply_margin_edges(d, margin);
            d = apply_padding_edges(d, pad);
            d = apply_leaf_sizing(
                d,
                "radio-group",
                props,
                is_root,
                parent_is_hstack,
                false,
                eff_scale,
            );
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border_with_rotation(d, props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, props, theme);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            let option_nodes: Vec<&RenderNode> = node
                .children
                .iter()
                .filter(|c| c.kind == "option")
                .collect();
            if !option_nodes.is_empty() {
                for (idx, opt_node) in option_nodes.iter().enumerate() {
                    let op = opts.node_props(opt_node, client);
                    let opt_value = string_val(op.get("value")).unwrap_or_default();
                    let opt_label = string_val(op.get("label")).unwrap_or_default();
                    let opt_icon = icon_name_val(op.get("icon"));
                    let opt_disabled = disabled || bool_val(op.get("disabled")).unwrap_or(false);
                    let opt_accent = color_val(op.get("accent"), theme).unwrap_or(accent);
                    let opt_fg = color_val(op.get("color"), theme).unwrap_or(fg);
                    let opt_family = if op.contains_key("font") {
                        fonts.resolve(op.get("font"))
                    } else {
                        family.clone()
                    };
                    let opt_weight =
                        RefinelWeight::from_keyword(keyword_val(op.get("weight")), weight);
                    let opt_size_pt = number_val(op.get("size"))
                        .unwrap_or(size_pt)
                        .clamp(10.0, 48.0);
                    let selected = opt_value == current_val;
                    let ring_color = if selected {
                        opt_accent
                    } else {
                        opt_fg.opacity(0.45)
                    };

                    let mut ring = div()
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded_full()
                        .border_2()
                        .border_color(ring_color)
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0();
                    if selected {
                        ring =
                            ring.child(div().w(px(10.0)).h(px(10.0)).rounded_full().bg(opt_accent));
                    }

                    let mut row = div()
                        .id(SharedString::from(format!(
                            "radio_opt:{}:{}:{idx}",
                            opts.scope_id, node.id
                        )))
                        .relative()
                        .flex()
                        .when(is_rtl, |el| el.flex_row_reverse())
                        .when(!is_rtl, |el| el.flex_row())
                        .items_center()
                        .gap(px(8.0))
                        .when(opt_disabled && !disabled, |el| el.opacity(0.4))
                        .when(!opt_disabled && !is_edit_mode, |el| el.cursor_pointer())
                        .child(make_child_bounds_tracker(
                            opt_node,
                            Some(&node.id),
                            0.0,
                            !opt_node.children.is_empty(),
                            true,
                            bounds_reg,
                        ))
                        .child(ring);
                    row = wrap_child_interactive(row, opt_node, opts, callbacks, is_edit_mode);

                    if !opt_node.children.is_empty() {
                        let visible_children = layout_visible_children_with_transitions(
                            &opt_node.children,
                            client,
                            opts.apply_live_overrides,
                            opts,
                            is_rtl,
                        );
                        for (child, child_frame) in &visible_children {
                            row = row.child(render_node(
                                child,
                                Some(&opt_node.id),
                                false,
                                true,
                                is_rtl,
                                *child_frame,
                                client,
                                theme,
                                fonts,
                                text_inputs,
                                bounds_reg,
                                opts,
                                callbacks,
                                is_edit_mode,
                            ));
                        }
                    } else {
                        if let Some(ref icon_name) = opt_icon {
                            row = row
                                .child(catalog_icon_transformed(icon_name, 16.0, opt_fg, 1.0, 0.0));
                        }
                        if !opt_label.is_empty() || opt_icon.is_none() {
                            row = row.child(
                                div()
                                    .font_family(opt_family)
                                    .font_weight(opt_weight.to_gpui())
                                    .text_size(px(opt_size_pt))
                                    .text_color(opt_fg)
                                    .child(apply_node_text_transform(
                                        if opt_label.is_empty() {
                                            opt_value.as_str()
                                        } else {
                                            opt_label.as_str()
                                        },
                                        &op,
                                    )),
                            );
                        }
                    }

                    if !is_edit_mode
                        && !opt_disabled
                        && let Some((state_name, _)) = &bound
                    {
                        let sname = state_name.clone();
                        let next_val = opt_value;
                        let on_set = Rc::clone(&callbacks.on_set_state);
                        let on_act = Rc::clone(&callbacks.on_invoke_action);
                        let on_evt = Rc::clone(&callbacks.on_invoke_event);
                        let on_change_cb = on_change.clone();
                        let src_for_evt = source_id.clone();
                        row = row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_set(
                                sname.clone(),
                                RuntimeValue::Str(next_val.clone()),
                                window,
                                cx,
                            );
                            if let Some((action, args)) = &on_change_cb {
                                on_act(action.clone(), args.clone(), window, cx);
                            }
                            if has_change_trigger {
                                on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                            }
                        });
                    }
                    d = d.child(row);
                }
            } else {
                for (idx, opt) in options.iter().enumerate() {
                    let selected = *opt == current_val;
                    let ring_color = if selected { accent } else { fg.opacity(0.45) };

                    // Custom-drawn 20px outer ring (2px stroke) + 10px filled inner dot (Plan M6)
                    let mut ring = div()
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded_full()
                        .border_2()
                        .border_color(ring_color)
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0();
                    if selected {
                        ring = ring.child(div().w(px(10.0)).h(px(10.0)).rounded_full().bg(accent));
                    }

                    let mut row = div()
                        .id(SharedString::from(format!(
                            "radio_opt:{}:{}:{idx}",
                            opts.scope_id, node.id
                        )))
                        .flex()
                        .when(is_rtl, |el| el.flex_row_reverse())
                        .when(!is_rtl, |el| el.flex_row())
                        .items_center()
                        .gap(px(8.0))
                        .when(!disabled && !is_edit_mode, |el| el.cursor_pointer())
                        .child(ring)
                        .child(
                            div()
                                .font_family(family.clone())
                                .font_weight(weight.to_gpui())
                                .text_size(px(size_pt))
                                .text_color(fg)
                                .child(opt.clone()),
                        );

                    if !is_edit_mode
                        && !disabled
                        && let Some((state_name, _)) = &bound
                    {
                        let sname = state_name.clone();
                        let next_val = opt.clone();
                        let on_set = Rc::clone(&callbacks.on_set_state);
                        let on_act = Rc::clone(&callbacks.on_invoke_action);
                        let on_evt = Rc::clone(&callbacks.on_invoke_event);
                        let on_change_cb = on_change.clone();
                        let src_for_evt = source_id.clone();
                        row = row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_set(
                                sname.clone(),
                                RuntimeValue::Str(next_val.clone()),
                                window,
                                cx,
                            );
                            if let Some((action, args)) = &on_change_cb {
                                on_act(action.clone(), args.clone(), window, cx);
                            }
                            if has_change_trigger {
                                on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                            }
                        });
                    }
                    d = d.child(row);
                }
            }

            d = apply_motion_and_transition(d, node, props, opts, transition_frame);
            Some(d.into_any_element())
        }

        ViewKind::VStack
        | ViewKind::HStack
        | ViewKind::ZStack
        | ViewKind::Box
        | ViewKind::Grid
        | ViewKind::Text
        | ViewKind::Span
        | ViewKind::Button
        | ViewKind::TextField
        | ViewKind::Icon
        | ViewKind::Spacer
        | ViewKind::Tabs
        | ViewKind::Disclosure
        | ViewKind::Alert
        | ViewKind::Sheet
        | ViewKind::Dialog
        | ViewKind::Tab
        | ViewKind::DisclosureHeader
        | ViewKind::Option
        | ViewKind::If
        | ViewKind::For => None,
    }
}

pub(crate) struct ArcStroke {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub start: f32,
    pub end: f32,
    pub stroke_w: f32,
    pub color: Hsla,
    pub steps: usize,
}

pub(crate) fn paint_arc_stroke(window: &mut gpui::Window, arc: ArcStroke) {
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
