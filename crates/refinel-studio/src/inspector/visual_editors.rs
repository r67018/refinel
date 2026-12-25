use super::*;
use crate::canvas_view::paint_multi_stop_gradient_in_polygon_pub;
use refinel_core::ResolvedGradientStop;
use refinel_core::ast::GradientColor;
use refinel_core::document::{GradientStopSpec, PropValueSpec};

/// Builds a `PropValueSpec::LinearGradient` or `PropValueSpec::RadialGradient`
/// from resolved stops, preserving color tokens and omitted stop positions.
pub(crate) fn gradient_kind_to_prop_value_spec(
    angle: Option<f64>,
    stops: &[ResolvedGradientStop],
) -> PropValueSpec {
    let mut sorted = stops.to_vec();
    sorted.sort_by(|a, b| a.position.total_cmp(&b.position));
    let spec_stops: Vec<GradientStopSpec> = sorted
        .into_iter()
        .map(|s| {
            let color = match s.token {
                Some(ref name) if !name.is_empty() => GradientColor::Token {
                    name: name.clone(),
                    raw: format!(":color/{name}"),
                },
                _ => GradientColor::Hex(s.light.clone()),
            };
            let position = if s.explicit_position {
                Some((s.position * 100.0).round().clamp(0.0, 100.0) / 100.0)
            } else {
                None
            };
            GradientStopSpec { color, position }
        })
        .collect();
    match angle {
        Some(deg) => PropValueSpec::LinearGradient {
            angle: deg.round().rem_euclid(360.0),
            stops: spec_stops,
        },
        None => PropValueSpec::RadialGradient { stops: spec_stops },
    }
}

/// Builds a `PropValueSpec::LinearGradient` from resolved stops, preserving color tokens
/// and omitted stop positions while keeping stops sorted by position.
pub(crate) fn gradient_to_prop_value_spec(
    angle: f64,
    stops: &[ResolvedGradientStop],
) -> PropValueSpec {
    gradient_kind_to_prop_value_spec(Some(angle), stops)
}

/// Converts a solid color/token into a 2-stop default gradient, or restores a cached gradient.
fn default_gradient_for_node(
    node: &RenderNode,
    effective: &ResolvedPropValue,
    tokens: &TokensSnapshot,
    ui_state: &InspectorUiState,
    preview_is_dark: bool,
) -> (f64, Vec<ResolvedGradientStop>) {
    let grad_key = format!("{}:bg", node.id);
    if let Some((angle, stops)) = ui_state.last_gradients.get(&grad_key)
        && stops.len() >= 2
    {
        return (*angle, stops.clone());
    }
    let existing_token = node.props.iter().find_map(|p| {
        if p.name == "bg"
            && let PropProvenance::Token {
                category,
                token_name,
                ..
            } = &p.provenance
            && category == "color"
        {
            Some(token_name.clone())
        } else {
            None
        }
    });
    let first_stop = match effective {
        ResolvedPropValue::Color { light, dark } => ResolvedGradientStop {
            light: light.clone(),
            dark: dark.clone(),
            position: 0.0,
            token: existing_token,
            explicit_position: false,
        },
        _ => {
            if let Some(tok) = tokens.colors.first() {
                ResolvedGradientStop {
                    light: tok.light.clone(),
                    dark: tok.dark.clone(),
                    position: 0.0,
                    token: Some(tok.name.clone()),
                    explicit_position: false,
                }
            } else {
                ResolvedGradientStop {
                    light: "#2563EB".to_string(),
                    dark: "#60A5FA".to_string(),
                    position: 0.0,
                    token: None,
                    explicit_position: false,
                }
            }
        }
    };
    let second_stop = tokens
        .colors
        .iter()
        .find(|c| Some(c.name.as_str()) != first_stop.token.as_deref())
        .map(|tok| ResolvedGradientStop {
            light: tok.light.clone(),
            dark: tok.dark.clone(),
            position: 1.0,
            token: Some(tok.name.clone()),
            explicit_position: false,
        })
        .unwrap_or_else(|| {
            let _ = preview_is_dark;
            ResolvedGradientStop {
                light: "#7C3AED".to_string(),
                dark: "#A78BFA".to_string(),
                position: 1.0,
                token: None,
                explicit_position: false,
            }
        });
    (135.0, vec![first_stop, second_stop])
}

/// Renders the unified `背景` editor (`単色` / `グラデーション` + solid alpha slider).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_background_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    tokens: &TokensSnapshot,
    active_token: Option<&str>,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let supports_grad = prop_name == "bg" && node_supports_gradient_bg(&node.kind);
    let is_gradient = matches!(
        effective,
        ResolvedPropValue::LinearGradient { .. } | ResolvedPropValue::RadialGradient { .. }
    );

    if !supports_grad && !is_gradient {
        return render_literal_color_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            tokens,
            active_token,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        );
    }

    let edit_id = editable_node_id(node).to_string();
    let grad_key = format!("{}:{prop_name}", node.id);
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();

    // Mode toggle: 単色 / グラデーション
    if supports_grad {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let on_cache = Rc::clone(&callbacks.on_cache_gradient);
        let nid = edit_id.clone();
        let pname = prop_name.to_string();
        let gkey_cache = grad_key.clone();
        let cur_effective = effective.clone();
        let (fallback_angle, fallback_stops) =
            default_gradient_for_node(node, effective, tokens, ui_state, preview_is_dark);

        col = col.child(widgets::segmented_control(
            "bg_mode",
            &format!("bg_mode:{grad_key}"),
            &["単色", "グラデーション"],
            usize::from(is_gradient),
            card_inner_w,
            28.0,
            11.5,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let want_grad = idx == 1;
                if want_grad == is_gradient {
                    return;
                }
                if want_grad {
                    let spec = gradient_to_prop_value_spec(fallback_angle, &fallback_stops);
                    on_commit(
                        vec![RewriteOp::SetNodePropValue {
                            node_id: nid.clone(),
                            prop: pname.clone(),
                            value: spec,
                        }],
                        window,
                        cx,
                    );
                } else if let ResolvedPropValue::LinearGradient { angle, stops } = &cur_effective {
                    on_cache(gkey_cache.clone(), *angle, stops.clone(), window, cx);
                    if let Some(first) = stops.first() {
                        let op = if let Some(tok) = &first.token {
                            RewriteOp::SetNodePropToken {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                token_ref: format!(":color/{tok}"),
                            }
                        } else {
                            RewriteOp::SetNodePropLiteral {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                value: LiteralValue::Str(first.light.clone()),
                            }
                        };
                        on_commit(vec![op], window, cx);
                    }
                } else if let ResolvedPropValue::RadialGradient { stops } = &cur_effective {
                    on_cache(
                        gkey_cache.clone(),
                        fallback_angle,
                        stops.clone(),
                        window,
                        cx,
                    );
                    if let Some(first) = stops.first() {
                        let op = if let Some(tok) = &first.token {
                            RewriteOp::SetNodePropToken {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                token_ref: format!(":color/{tok}"),
                            }
                        } else {
                            RewriteOp::SetNodePropLiteral {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                value: LiteralValue::Str(first.light.clone()),
                            }
                        };
                        on_commit(vec![op], window, cx);
                    }
                }
            },
        ));
    }

    let grad_body_data = match effective {
        ResolvedPropValue::LinearGradient { angle, stops } => {
            Some((Some(*angle), stops.as_slice()))
        }
        ResolvedPropValue::RadialGradient { stops } => Some((None, stops.as_slice())),
        _ => None,
    };
    if let Some((angle_opt, stops)) = grad_body_data {
        col = col.child(render_gradient_editor_body(
            node,
            prop_name,
            angle_opt,
            stops,
            tokens,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ));
    } else {
        col = col.child(render_literal_color_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            tokens,
            active_token,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ));
        // Background alpha slider for literal hex backgrounds so backdrop-blur pairs cleanly.
        if prop_name == "bg"
            && is_set_or_live
            && active_token.is_none()
            && let Some(hex) = extract_hex(effective, preview_is_dark)
            && let Some(rgba) = theme::parse_hex_rgba(hex)
        {
            let alpha_pct = (f64::from(rgba.a) * 100.0).round().clamp(0.0, 100.0);
            let slider_w = (card_inner_w - 58.0).max(52.0);
            let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
            let target = SliderTarget::BgAlpha {
                node_id: edit_id,
                prop: prop_name.to_string(),
                base_hex: hex.to_string(),
            };
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_secondary)
                                    .child("背景の透明度"),
                            )
                            .child(
                                div()
                                    .font_family(fonts.mono())
                                    .text_size(px(11.0))
                                    .text_color(theme.text_primary)
                                    .child(format!("{}%", format_number(alpha_pct))),
                            ),
                    )
                    .child(widgets::swiftui_slider(
                        format!("bg_alpha_slider:{}", node.id),
                        slider_w + 58.0,
                        alpha_pct,
                        0.0,
                        100.0,
                        None,
                        true,
                        theme,
                        move |ev, bounds, window, cx| {
                            on_drag(target.clone(), bounds, ev, window, cx);
                        },
                    )),
            );
        }
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_gradient_editor_body(
    node: &RenderNode,
    prop_name: &str,
    angle_opt: Option<f64>,
    stops: &[ResolvedGradientStop],
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let grad_key = format!("{}:{prop_name}", node.id);
    let is_radial = angle_opt.is_none();
    let sel_idx = ui_state
        .selected_gradient_stop
        .get(&grad_key)
        .copied()
        .unwrap_or(0)
        .min(stops.len().saturating_sub(1));

    let mut col = div().flex().flex_col().gap(px(9.0)).w_full();

    // 0) Linear / Radial switcher (single entry point inside the gradient editor)
    {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.clone();
        let pname = prop_name.to_string();
        let stops_c = stops.to_vec();
        let cached_angle = ui_state
            .last_gradients
            .get(&grad_key)
            .map(|(a, _)| *a)
            .unwrap_or(135.0);
        col = col.child(widgets::segmented_control(
            "grad_kind",
            &format!("grad_kind:{grad_key}"),
            &["線形", "放射"],
            usize::from(is_radial),
            card_inner_w,
            26.0,
            11.0,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let want_radial = idx == 1;
                if want_radial == is_radial {
                    return;
                }
                let next_angle = if want_radial {
                    None
                } else {
                    Some(cached_angle)
                };
                on_commit(
                    vec![RewriteOp::SetNodePropValue {
                        node_id: nid.clone(),
                        prop: pname.clone(),
                        value: gradient_kind_to_prop_value_spec(next_angle, &stops_c),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }

    // 1) Interactive multi-stop gradient bar with draggable thumbs + add/delete buttons
    let bar_w = (card_inner_w - 58.0).max(100.0);
    let resolved_stops: Vec<(gpui::Hsla, f32)> = stops
        .iter()
        .map(|s| {
            let c = theme::parse_hex_hsla(if preview_is_dark { &s.dark } else { &s.light })
                .unwrap_or(theme.accent);
            (c, (s.position as f32).clamp(0.0, 1.0))
        })
        .collect();
    let bar_bounds_cell = Rc::new(std::cell::RefCell::new(gpui::Bounds::default()));
    let bar_bounds_capture = Rc::clone(&bar_bounds_cell);
    let mut bar_stack = div()
        .relative()
        .w(px(bar_w))
        .h(px(26.0))
        .rounded(px(8.0))
        .child(
            gpui::canvas(
                move |bounds, _, _| {
                    *bar_bounds_capture.borrow_mut() = bounds;
                },
                move |bounds, _, window, _| {
                    paint_multi_stop_gradient_in_polygon_pub(
                        window,
                        bounds,
                        (7.0, 7.0, 7.0, 7.0),
                        90.0,
                        &resolved_stops,
                    );
                },
            )
            .size_full(),
        );

    for (idx, stop) in stops.iter().enumerate() {
        let is_sel = idx == sel_idx;
        let thumb_d = if is_sel { 18.0_f32 } else { 14.0_f32 };
        let cx_px = ((stop.position as f32).clamp(0.0, 1.0) * (bar_w - thumb_d)).max(0.0);
        let cy_px = (26.0 - thumb_d) * 0.5;
        let swatch = theme::parse_hex_hsla(if preview_is_dark {
            &stop.dark
        } else {
            &stop.light
        })
        .unwrap_or(theme.accent);
        let on_select = Rc::clone(&callbacks.on_select_gradient_stop);
        let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
        let gk = grad_key.clone();
        let target = SliderTarget::GradientStopPosition {
            node_id: edit_id.clone(),
            prop: prop_name.to_string(),
            stop_index: idx,
        };
        let bounds_for_drag = Rc::clone(&bar_bounds_cell);
        bar_stack = bar_stack.child(
            div()
                .id(SharedString::from(format!("grad_thumb:{grad_key}:{idx}")))
                .absolute()
                .left(px(cx_px))
                .top(px(cy_px))
                .w(px(thumb_d))
                .h(px(thumb_d))
                .rounded_full()
                .bg(if is_sel {
                    theme.on_accent
                } else {
                    theme.card_surface
                })
                .shadow(theme.knob_shadows())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    cx.stop_propagation();
                    on_select(gk.clone(), idx, window, cx);
                    let b = *bounds_for_drag.borrow();
                    if f32::from(b.size.width) > 1.0 {
                        on_drag(target.clone(), b, ev, window, cx);
                    }
                })
                .child(
                    div()
                        .w(px(thumb_d - 5.0))
                        .h(px(thumb_d - 5.0))
                        .rounded_full()
                        .bg(swatch),
                ),
        );
    }

    let can_add_stop = stops.len() < 6;
    let can_del_stop = stops.len() > 2;
    let on_commit_add = Rc::clone(&callbacks.on_commit_ops);
    let on_sel_add = Rc::clone(&callbacks.on_select_gradient_stop);
    let nid_add = edit_id.clone();
    let pname_add = prop_name.to_string();
    let gk_add = grad_key.clone();
    let stops_add = stops.to_vec();
    let add_btn = widgets::icon_circle_button(
        format!("grad_add_stop:{grad_key}"),
        Icon::Plus,
        24.0,
        false,
        can_add_stop,
        theme,
        move |window, cx| {
            if stops_add.len() >= 6 {
                return;
            }
            let a_idx = sel_idx.min(stops_add.len() - 1);
            let b_idx = if a_idx + 1 < stops_add.len() {
                a_idx + 1
            } else {
                a_idx.saturating_sub(1)
            };
            let a = &stops_add[a_idx];
            let b = &stops_add[b_idx];
            let mid_pos = ((a.position + b.position) * 0.5).clamp(0.05, 0.95);
            let ca = theme::parse_hex_rgba(&a.light).unwrap_or(gpui::Rgba {
                r: 0.2,
                g: 0.4,
                b: 0.9,
                a: 1.0,
            });
            let cb = theme::parse_hex_rgba(&b.light).unwrap_or(ca);
            let mid_rgba = gpui::Rgba {
                r: (ca.r + cb.r) * 0.5,
                g: (ca.g + cb.g) * 0.5,
                b: (ca.b + cb.b) * 0.5,
                a: (ca.a + cb.a) * 0.5,
            };
            let mid_hex = theme::rgba_to_hex(mid_rgba);
            let mut next_stops = stops_add.clone();
            next_stops.push(ResolvedGradientStop {
                light: mid_hex.clone(),
                dark: mid_hex,
                position: mid_pos,
                token: None,
                explicit_position: true,
            });
            next_stops.sort_by(|x, y| x.position.total_cmp(&y.position));
            let new_idx = next_stops
                .iter()
                .position(|s| (s.position - mid_pos).abs() < 1e-4)
                .unwrap_or(next_stops.len() - 1);
            on_sel_add(gk_add.clone(), new_idx, window, cx);
            on_commit_add(
                vec![RewriteOp::SetNodePropValue {
                    node_id: nid_add.clone(),
                    prop: pname_add.clone(),
                    value: gradient_kind_to_prop_value_spec(angle_opt, &next_stops),
                }],
                window,
                cx,
            );
        },
    );

    let on_commit_del = Rc::clone(&callbacks.on_commit_ops);
    let on_sel_del = Rc::clone(&callbacks.on_select_gradient_stop);
    let nid_del = edit_id.clone();
    let pname_del = prop_name.to_string();
    let gk_del = grad_key.clone();
    let stops_del = stops.to_vec();
    let del_btn = widgets::icon_circle_button(
        format!("grad_del_stop:{grad_key}"),
        Icon::Trash,
        24.0,
        false,
        can_del_stop,
        theme,
        move |window, cx| {
            if stops_del.len() <= 2 || sel_idx >= stops_del.len() {
                return;
            }
            let mut next_stops = stops_del.clone();
            next_stops.remove(sel_idx);
            let next_sel = sel_idx.min(next_stops.len() - 1);
            on_sel_del(gk_del.clone(), next_sel, window, cx);
            on_commit_del(
                vec![RewriteOp::SetNodePropValue {
                    node_id: nid_del.clone(),
                    prop: pname_del.clone(),
                    value: gradient_kind_to_prop_value_spec(angle_opt, &next_stops),
                }],
                window,
                cx,
            );
        },
    );

    col = col.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .w_full()
            .child(bar_stack)
            .child(add_btn)
            .child(del_btn),
    );

    // 2) Angle 8-direction presets + angle slider (linear gradients only)
    if let Some(angle) = angle_opt {
        const DIR_PRESETS: [(&str, f64); 8] = [
            ("↑", 0.0),
            ("↗", 45.0),
            ("→", 90.0),
            ("↘", 135.0),
            ("↓", 180.0),
            ("↙", 225.0),
            ("←", 270.0),
            ("↖", 315.0),
        ];
        let norm_angle = angle.rem_euclid(360.0);
        let mut dir_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(3.0))
            .w_full();
        for (arrow, deg) in DIR_PRESETS {
            let active = (norm_angle - deg).abs() < 1.0 || (norm_angle - 360.0 - deg).abs() < 1.0;
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.clone();
            let pname = prop_name.to_string();
            let stops_c = stops.to_vec();
            dir_row = dir_row.child(
                div()
                    .id(SharedString::from(format!("grad_dir:{grad_key}:{deg}")))
                    .flex_1()
                    .h(px(24.0))
                    .rounded(px(6.0))
                    .bg(if active {
                        theme.accent
                    } else {
                        theme.recessed_fill
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .text_color(if active {
                        theme.on_accent
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_commit(
                            vec![RewriteOp::SetNodePropValue {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                value: gradient_kind_to_prop_value_spec(Some(deg), &stops_c),
                            }],
                            window,
                            cx,
                        );
                    })
                    .child(arrow),
            );
        }
        col = col.child(dir_row);

        let angle_slider_w = (card_inner_w - 50.0).max(70.0);
        let on_drag_angle = Rc::clone(&callbacks.on_start_slider_drag);
        let angle_target = SliderTarget::GradientAngle {
            node_id: edit_id.clone(),
            prop: prop_name.to_string(),
        };
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .child(widgets::swiftui_slider(
                    format!("grad_angle_slider:{grad_key}"),
                    angle_slider_w,
                    norm_angle,
                    0.0,
                    360.0,
                    None,
                    true,
                    theme,
                    move |ev, bounds, window, cx| {
                        on_drag_angle(angle_target.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(
                    div()
                        .w(px(42.0))
                        .h(px(24.0))
                        .rounded(px(6.0))
                        .bg(theme.recessed_fill)
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(fonts.mono())
                        .text_size(px(11.0))
                        .text_color(theme.text_primary)
                        .child(format!("{}°", format_number(norm_angle.round()))),
                ),
        );
    }

    // 3) Selected stop color editor (token strip first + inline HSV picker)
    if let Some(sel_stop) = stops.get(sel_idx) {
        let stop_pct = (sel_stop.position * 100.0).round();
        let stop_label = format!("色 {} · {}%", sel_idx + 1, format_number(stop_pct));
        if !tokens.colors.is_empty() {
            let mut tok_strip = div().flex().flex_row().flex_wrap().gap(px(4.0)).w_full();
            for tok in &tokens.colors {
                let is_active = sel_stop.token.as_deref() == Some(tok.name.as_str());
                let swatch_hex = if preview_is_dark {
                    &tok.dark
                } else {
                    &tok.light
                };
                let swatch = theme::parse_hex_hsla(swatch_hex).unwrap_or(theme.accent);
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.clone();
                let pname = prop_name.to_string();
                let mut next_stops = stops.to_vec();
                next_stops[sel_idx].token = Some(tok.name.clone());
                next_stops[sel_idx].light = tok.light.clone();
                next_stops[sel_idx].dark = tok.dark.clone();
                tok_strip = tok_strip.child(
                    div()
                        .id(SharedString::from(format!(
                            "grad_tok:{grad_key}:{sel_idx}:{}",
                            tok.name
                        )))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .h(px(24.0))
                        .px(px(7.0))
                        .rounded(px(7.0))
                        .bg(if is_active {
                            theme.accent
                        } else {
                            theme.recessed_fill
                        })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_commit(
                                vec![RewriteOp::SetNodePropValue {
                                    node_id: nid.clone(),
                                    prop: pname.clone(),
                                    value: gradient_kind_to_prop_value_spec(angle_opt, &next_stops),
                                }],
                                window,
                                cx,
                            );
                        })
                        .child(div().w(px(11.0)).h(px(11.0)).rounded_full().bg(swatch))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(if is_active {
                                    theme.on_accent
                                } else {
                                    theme.text_primary
                                })
                                .child(tok.name.clone()),
                        ),
                );
            }
            col = col.child(tok_strip);
        }

        let picker_key = format!("grad_stop:{}:{prop_name}:{sel_idx}", node.id);
        let current_hex = if preview_is_dark {
            &sel_stop.dark
        } else {
            &sel_stop.light
        };
        let target = ColorTarget::GradientStop {
            picker_key: picker_key.clone(),
            node_id: edit_id,
            prop: prop_name.to_string(),
            stop_index: sel_idx,
        };
        col = col.child(render_inline_color_picker(
            &picker_key,
            &stop_label,
            current_hex,
            true,
            false,
            target,
            ui_state,
            theme,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ));
    }

    col.into_any_element()
}

/// Renders a 2×2 compact numeric grid cell (`上/右/下/左` or `左上/右上/左下/右下`).
#[allow(clippy::too_many_arguments)]
fn render_edge_grid_cell(
    node_id: &str,
    prop_name: &str,
    short_label: &str,
    effective: &ResolvedPropValue,
    is_set: bool,
    focused: bool,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let input_key = format!("num:{node_id}:{prop_name}");
    let val_str = match effective {
        ResolvedPropValue::Number { value } => format_number(*value),
        _ => "0".to_string(),
    };
    let on_focus = Rc::clone(&callbacks.on_set_focused_edge_prop);
    let pname = prop_name.to_string();

    let mut cell = div()
        .id(SharedString::from(format!(
            "edge_cell:{node_id}:{prop_name}"
        )))
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(4.0))
        .h(px(28.0))
        .px(px(8.0))
        .rounded(px(7.0))
        .bg(if focused {
            theme.control_fill
        } else {
            theme.recessed_fill
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            on_focus(pname.clone(), window, cx);
        })
        .child(
            div()
                .text_size(px(10.5))
                .text_color(theme.text_secondary)
                .flex_shrink_0()
                .child(short_label.to_string()),
        );

    let mut right = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .min_w_0();
    if let Some(entity) = inputs.entities.get(&input_key) {
        right = right.child(div().w(px(34.0)).child(entity.clone()));
    } else {
        right = right.child(
            div()
                .font_family(fonts.mono())
                .text_size(px(11.5))
                .text_color(if is_set {
                    theme.text_primary
                } else {
                    theme.text_tertiary
                })
                .child(val_str),
        );
    }
    right = right.child(
        div()
            .text_size(px(10.0))
            .text_color(theme.text_tertiary)
            .child("pt"),
    );
    cell = cell.child(right);
    cell.into_any_element()
}

/// Renders the unified `外枠` card (width + `全体`/`個別` 2×2 + border color in one card).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_unified_border_card(
    node: &RenderNode,
    tokens: &TokensSnapshot,
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    focused: bool,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let individual = is_border_individual_mode(node, ui_state);

    let get_val = |prop: &str| -> (Option<ResolvedProp>, ResolvedPropValue, bool) {
        let existing = node.props.iter().find(|p| p.name == prop).cloned();
        let has_live = live_override_value(client, node, prop).is_some();
        let is_set = existing.is_some() || has_live;
        let eff = effective_slot_value(
            client,
            node,
            &PropertySlot {
                name: prop.to_string(),
                prop: existing.clone(),
            },
            preview_is_dark,
        );
        (existing, eff, is_set)
    };

    let (base_prop, base_eff, base_set) = get_val("border");
    let (_, top_eff, top_set) = get_val("border-top");
    let (_, right_eff, right_set) = get_val("border-right");
    let (_, bottom_eff, bottom_set) = get_val("border-bottom");
    let (_, left_eff, left_set) = get_val("border-left");
    let (color_prop, color_eff, color_set) = get_val("border-color");
    let (_, style_eff, style_set) = get_val("border-style");
    let any_set =
        base_set || top_set || right_set || bottom_set || left_set || color_set || style_set;

    let base_num = match &base_eff {
        ResolvedPropValue::Number { value } => *value,
        _ => 0.0,
    };
    let side_num = |eff: &ResolvedPropValue, set: bool| -> f64 {
        if set {
            match eff {
                ResolvedPropValue::Number { value } => *value,
                _ => base_num,
            }
        } else {
            base_num
        }
    };
    let t_v = side_num(&top_eff, top_set);
    let r_v = side_num(&right_eff, right_set);
    let b_v = side_num(&bottom_eff, bottom_set);
    let l_v = side_num(&left_eff, left_set);

    let focused_side = ui_state
        .focused_edge_prop
        .as_deref()
        .filter(|p| {
            matches!(
                *p,
                "border-top" | "border-right" | "border-bottom" | "border-left"
            )
        })
        .unwrap_or("border-top")
        .to_string();

    inspector_card(theme, card_outer_w, focused, |mut card| {
        let mut actions = div().flex().flex_row().items_center().gap(px(4.0));
        if any_set {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let on_mode = Rc::clone(&callbacks.on_set_individual_mode);
            let nid = edit_id.clone();
            let ui_id = node.id.clone();
            let remove_props: Vec<String> = [
                "border",
                "border-top",
                "border-right",
                "border-bottom",
                "border-left",
                "border-color",
                "border-style",
            ]
            .into_iter()
            .filter(|p| node.props.iter().any(|np| np.name == *p))
            .map(str::to_string)
            .collect();
            actions = actions.child(widgets::icon_circle_button(
                format!("reset_border:{}", node.id),
                Icon::RotateCcw,
                22.0,
                false,
                true,
                theme,
                move |window, cx| {
                    on_mode(ui_id.clone(), true, false, window, cx);
                    let ops: Vec<RewriteOp> = remove_props
                        .iter()
                        .map(|p| RewriteOp::RemoveNodeProp {
                            node_id: nid.clone(),
                            prop: p.clone(),
                        })
                        .collect();
                    if !ops.is_empty() {
                        on_commit(ops, window, cx);
                    }
                },
            ));
        }

        // Compact 全体 / 個別 pill toggle
        for (label, want_ind) in [("全体", false), ("個別", true)] {
            let active = individual == want_ind;
            let on_mode = Rc::clone(&callbacks.on_set_individual_mode);
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let ui_id = node.id.clone();
            let nid = edit_id.clone();
            let has_base = node.props.iter().any(|p| p.name == "border");
            let present_sides: Vec<String> =
                ["border-top", "border-right", "border-bottom", "border-left"]
                    .into_iter()
                    .filter(|p| node.props.iter().any(|np| np.name == *p))
                    .map(str::to_string)
                    .collect();
            actions = actions.child(
                div()
                    .id(SharedString::from(format!(
                        "border_mode:{}:{label}",
                        node.id
                    )))
                    .h(px(22.0))
                    .px(px(7.0))
                    .rounded(px(6.0))
                    .bg(if active {
                        theme.accent
                    } else {
                        theme.recessed_fill
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        theme.on_accent
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_mode(ui_id.clone(), true, want_ind, window, cx);
                        if want_ind {
                            // Normalize shorthand :border into 4 explicit sides if set.
                            if has_base && present_sides.is_empty() && base_num > 0.0 {
                                let val = LiteralValue::Int(base_num.round() as i64);
                                on_commit(
                                    vec![
                                        RewriteOp::RemoveNodeProp {
                                            node_id: nid.clone(),
                                            prop: "border".to_string(),
                                        },
                                        RewriteOp::SetNodePropLiteral {
                                            node_id: nid.clone(),
                                            prop: "border-top".to_string(),
                                            value: val.clone(),
                                        },
                                        RewriteOp::SetNodePropLiteral {
                                            node_id: nid.clone(),
                                            prop: "border-right".to_string(),
                                            value: val.clone(),
                                        },
                                        RewriteOp::SetNodePropLiteral {
                                            node_id: nid.clone(),
                                            prop: "border-bottom".to_string(),
                                            value: val.clone(),
                                        },
                                        RewriteOp::SetNodePropLiteral {
                                            node_id: nid.clone(),
                                            prop: "border-left".to_string(),
                                            value: val,
                                        },
                                    ],
                                    window,
                                    cx,
                                );
                            }
                        } else if !present_sides.is_empty() {
                            // Normalize 4 sides back into single :border atomically.
                            let unified = [t_v, r_v, b_v, l_v]
                                .into_iter()
                                .find(|&v| v > 0.0)
                                .unwrap_or(0.0);
                            let mut ops: Vec<RewriteOp> = present_sides
                                .iter()
                                .map(|p| RewriteOp::RemoveNodeProp {
                                    node_id: nid.clone(),
                                    prop: p.clone(),
                                })
                                .collect();
                            if unified > 0.0 {
                                ops.push(RewriteOp::SetNodePropLiteral {
                                    node_id: nid.clone(),
                                    prop: "border".to_string(),
                                    value: LiteralValue::Int(unified.round() as i64),
                                });
                            }
                            on_commit(ops, window, cx);
                        }
                    })
                    .child(label),
            );
        }

        card = card.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .min_h(px(24.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(if any_set {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if any_set {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .child("外枠"),
                )
                .child(actions),
        );

        if individual {
            card = card
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .w_full()
                        .child(render_edge_grid_cell(
                            &node.id,
                            "border-top",
                            "上",
                            &ResolvedPropValue::Number { value: t_v },
                            top_set || base_set,
                            focused_side == "border-top",
                            theme,
                            fonts,
                            inputs,
                            callbacks,
                        ))
                        .child(render_edge_grid_cell(
                            &node.id,
                            "border-right",
                            "右",
                            &ResolvedPropValue::Number { value: r_v },
                            right_set || base_set,
                            focused_side == "border-right",
                            theme,
                            fonts,
                            inputs,
                            callbacks,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .w_full()
                        .child(render_edge_grid_cell(
                            &node.id,
                            "border-bottom",
                            "下",
                            &ResolvedPropValue::Number { value: b_v },
                            bottom_set || base_set,
                            focused_side == "border-bottom",
                            theme,
                            fonts,
                            inputs,
                            callbacks,
                        ))
                        .child(render_edge_grid_cell(
                            &node.id,
                            "border-left",
                            "左",
                            &ResolvedPropValue::Number { value: l_v },
                            left_set || base_set,
                            focused_side == "border-left",
                            theme,
                            fonts,
                            inputs,
                            callbacks,
                        )),
                );
            if !tokens.spaces.is_empty() {
                let active_side_tok = node.props.iter().find_map(|p| {
                    if p.name == focused_side
                        && let PropProvenance::Token {
                            category,
                            token_name,
                            ..
                        } = &p.provenance
                        && category == "space"
                    {
                        Some(token_name.as_str())
                    } else {
                        None
                    }
                });
                card = card.child(render_token_picker_strip(
                    node,
                    &focused_side,
                    TokenCategory::Space,
                    active_side_tok,
                    tokens,
                    theme,
                    preview_is_dark,
                    callbacks,
                ));
            }
        } else {
            let active_tok = base_prop.as_ref().and_then(|p| match &p.provenance {
                PropProvenance::Token {
                    category,
                    token_name,
                    ..
                } if category == "space" => Some(token_name.as_str()),
                _ => None,
            });
            card = card.child(render_numeric_editor(
                node,
                "border",
                &base_eff,
                base_set,
                tokens,
                active_tok,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ));
        }

        // Unified border color picker inside the same card
        let active_color_tok = color_prop.as_ref().and_then(|p| match &p.provenance {
            PropProvenance::Token {
                category,
                token_name,
                ..
            } if category == "color" => Some(token_name.as_str()),
            _ => None,
        });
        card = card.child(render_literal_color_editor(
            node,
            "border-color",
            &color_eff,
            color_set,
            tokens,
            active_color_tok,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ));
        let style_kw = match &style_eff {
            ResolvedPropValue::Keyword { value } => value.as_str(),
            _ => "solid",
        };
        let style_idx = match style_kw {
            "dashed" => 1,
            "dotted" => 2,
            _ => 0,
        };
        let on_style = Rc::clone(&callbacks.on_commit_ops);
        let nid_style = edit_id.clone();
        card = card.child(widgets::segmented_control(
            "border_style",
            &format!("border_style:{}", node.id),
            &["実線", "破線", "点線"],
            style_idx,
            card_inner_w,
            26.0,
            11.0,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let target = match idx {
                    1 => "dashed",
                    2 => "dotted",
                    _ => "solid",
                };
                on_style(border_style_ops(&nid_style, target), window, cx);
            },
        ));
        card
    })
}

/// Renders the unified `角丸` card (`全体` / `個別` 2×2 corner grid with atomic normalization).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_unified_radius_card(
    node: &RenderNode,
    tokens: &TokensSnapshot,
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_outer_w: f32,
    card_inner_w: f32,
    focused: bool,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let individual = is_radius_individual_mode(node, ui_state);

    let get_val = |prop: &str| -> (Option<ResolvedProp>, ResolvedPropValue, bool) {
        let existing = node.props.iter().find(|p| p.name == prop).cloned();
        let has_live = live_override_value(client, node, prop).is_some();
        let is_set = existing.is_some() || has_live;
        let eff = effective_slot_value(
            client,
            node,
            &PropertySlot {
                name: prop.to_string(),
                prop: existing.clone(),
            },
            preview_is_dark,
        );
        (existing, eff, is_set)
    };

    let (base_prop, base_eff, base_set) = get_val("radius");
    let (_, rtop_eff, rtop_set) = get_val("radius-top");
    let (_, rbot_eff, rbot_set) = get_val("radius-bottom");
    let (_, tl_eff, tl_set) = get_val("radius-top-left");
    let (_, tr_eff, tr_set) = get_val("radius-top-right");
    let (_, br_eff, br_set) = get_val("radius-bottom-right");
    let (_, bl_eff, bl_set) = get_val("radius-bottom-left");
    let any_set = base_set || rtop_set || rbot_set || tl_set || tr_set || br_set || bl_set;

    let num_of = |v: &ResolvedPropValue| match v {
        ResolvedPropValue::Number { value } => *value,
        _ => 0.0,
    };
    let base_v = num_of(&base_eff);
    let top_v = if rtop_set { num_of(&rtop_eff) } else { base_v };
    let bot_v = if rbot_set { num_of(&rbot_eff) } else { base_v };
    let tl_v = if tl_set { num_of(&tl_eff) } else { top_v };
    let tr_v = if tr_set { num_of(&tr_eff) } else { top_v };
    let br_v = if br_set { num_of(&br_eff) } else { bot_v };
    let bl_v = if bl_set { num_of(&bl_eff) } else { bot_v };

    let focused_corner = ui_state
        .focused_edge_prop
        .as_deref()
        .filter(|p| {
            matches!(
                *p,
                "radius-top-left"
                    | "radius-top-right"
                    | "radius-bottom-right"
                    | "radius-bottom-left"
            )
        })
        .unwrap_or("radius-top-left")
        .to_string();

    inspector_card(theme, card_outer_w, focused, |mut card| {
        let mut actions = div().flex().flex_row().items_center().gap(px(4.0));
        if any_set {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let on_mode = Rc::clone(&callbacks.on_set_individual_mode);
            let nid = edit_id.clone();
            let ui_id = node.id.clone();
            let remove_props: Vec<String> = [
                "radius",
                "radius-top",
                "radius-bottom",
                "radius-top-left",
                "radius-top-right",
                "radius-bottom-right",
                "radius-bottom-left",
            ]
            .into_iter()
            .filter(|p| node.props.iter().any(|np| np.name == *p))
            .map(str::to_string)
            .collect();
            actions = actions.child(widgets::icon_circle_button(
                format!("reset_radius:{}", node.id),
                Icon::RotateCcw,
                22.0,
                false,
                true,
                theme,
                move |window, cx| {
                    on_mode(ui_id.clone(), false, false, window, cx);
                    let ops: Vec<RewriteOp> = remove_props
                        .iter()
                        .map(|p| RewriteOp::RemoveNodeProp {
                            node_id: nid.clone(),
                            prop: p.clone(),
                        })
                        .collect();
                    if !ops.is_empty() {
                        on_commit(ops, window, cx);
                    }
                },
            ));
        }

        for (label, want_ind) in [("全体", false), ("個別", true)] {
            let active = individual == want_ind;
            let on_mode = Rc::clone(&callbacks.on_set_individual_mode);
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let ui_id = node.id.clone();
            let nid = edit_id.clone();
            let shorthand_present: Vec<String> = ["radius", "radius-top", "radius-bottom"]
                .into_iter()
                .filter(|p| node.props.iter().any(|np| np.name == *p))
                .map(str::to_string)
                .collect();
            let all_ind_present: Vec<String> = [
                "radius-top",
                "radius-bottom",
                "radius-top-left",
                "radius-top-right",
                "radius-bottom-right",
                "radius-bottom-left",
            ]
            .into_iter()
            .filter(|p| node.props.iter().any(|np| np.name == *p))
            .map(str::to_string)
            .collect();
            actions = actions.child(
                div()
                    .id(SharedString::from(format!(
                        "radius_mode:{}:{label}",
                        node.id
                    )))
                    .h(px(22.0))
                    .px(px(7.0))
                    .rounded(px(6.0))
                    .bg(if active {
                        theme.accent
                    } else {
                        theme.recessed_fill
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        theme.on_accent
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_mode(ui_id.clone(), false, want_ind, window, cx);
                        if want_ind {
                            if !shorthand_present.is_empty() {
                                let mut ops: Vec<RewriteOp> = shorthand_present
                                    .iter()
                                    .map(|p| RewriteOp::RemoveNodeProp {
                                        node_id: nid.clone(),
                                        prop: p.clone(),
                                    })
                                    .collect();
                                for (cname, cval) in [
                                    ("radius-top-left", tl_v),
                                    ("radius-top-right", tr_v),
                                    ("radius-bottom-right", br_v),
                                    ("radius-bottom-left", bl_v),
                                ] {
                                    ops.push(RewriteOp::SetNodePropLiteral {
                                        node_id: nid.clone(),
                                        prop: cname.to_string(),
                                        value: LiteralValue::Int(cval.round() as i64),
                                    });
                                }
                                on_commit(ops, window, cx);
                            }
                        } else if !all_ind_present.is_empty() {
                            let mut ops: Vec<RewriteOp> = all_ind_present
                                .iter()
                                .map(|p| RewriteOp::RemoveNodeProp {
                                    node_id: nid.clone(),
                                    prop: p.clone(),
                                })
                                .collect();
                            if tl_v > 0.0 {
                                ops.push(RewriteOp::SetNodePropLiteral {
                                    node_id: nid.clone(),
                                    prop: "radius".to_string(),
                                    value: LiteralValue::Int(tl_v.round() as i64),
                                });
                            }
                            on_commit(ops, window, cx);
                        }
                    })
                    .child(label),
            );
        }

        card = card.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .min_h(px(24.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(if any_set {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if any_set {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .child("角丸"),
                )
                .child(actions),
        );

        if individual {
            card = card
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .w_full()
                        .child(render_edge_grid_cell(
                            &node.id,
                            "radius-top-left",
                            "左上",
                            &ResolvedPropValue::Number { value: tl_v },
                            any_set,
                            focused_corner == "radius-top-left",
                            theme,
                            fonts,
                            inputs,
                            callbacks,
                        ))
                        .child(render_edge_grid_cell(
                            &node.id,
                            "radius-top-right",
                            "右上",
                            &ResolvedPropValue::Number { value: tr_v },
                            any_set,
                            focused_corner == "radius-top-right",
                            theme,
                            fonts,
                            inputs,
                            callbacks,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .w_full()
                        .child(render_edge_grid_cell(
                            &node.id,
                            "radius-bottom-left",
                            "左下",
                            &ResolvedPropValue::Number { value: bl_v },
                            any_set,
                            focused_corner == "radius-bottom-left",
                            theme,
                            fonts,
                            inputs,
                            callbacks,
                        ))
                        .child(render_edge_grid_cell(
                            &node.id,
                            "radius-bottom-right",
                            "右下",
                            &ResolvedPropValue::Number { value: br_v },
                            any_set,
                            focused_corner == "radius-bottom-right",
                            theme,
                            fonts,
                            inputs,
                            callbacks,
                        )),
                );
            if !tokens.radii.is_empty() {
                let active_tok = node.props.iter().find_map(|p| {
                    if p.name == focused_corner
                        && let PropProvenance::Token {
                            category,
                            token_name,
                            ..
                        } = &p.provenance
                        && category == "radius"
                    {
                        Some(token_name.as_str())
                    } else {
                        None
                    }
                });
                card = card.child(render_token_picker_strip(
                    node,
                    &focused_corner,
                    TokenCategory::Radius,
                    active_tok,
                    tokens,
                    theme,
                    preview_is_dark,
                    callbacks,
                ));
            }
        } else {
            let active_tok = base_prop.as_ref().and_then(|p| match &p.provenance {
                PropProvenance::Token {
                    category,
                    token_name,
                    ..
                } if category == "radius" => Some(token_name.as_str()),
                _ => None,
            });
            card = card.child(render_numeric_editor(
                node,
                "radius",
                &base_eff,
                base_set,
                tokens,
                active_tok,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ));
        }

        card
    })
}

/// Renders one compact labeled slider row inside a composite card (Effects / Transform).
#[allow(clippy::too_many_arguments)]
fn render_compact_slider_row(
    node: &RenderNode,
    prop_name: &str,
    label: &str,
    unit: &str,
    current_ui_val: f64,
    is_set: bool,
    min_v: f64,
    max_v: f64,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let input_key = format!("num:{}:{prop_name}", node.id);
    let num_box_w = 58.0_f32;
    let slider_w = (card_inner_w - num_box_w - 8.0).max(60.0);
    let clamped = current_ui_val.clamp(min_v, max_v);
    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let target = SliderTarget::NodeNumber {
        node_id: edit_id.clone(),
        prop: prop_name.to_string(),
        min: min_v,
        max: max_v,
        percent: false,
    };

    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(if is_set {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if is_set {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .child(label.to_string()),
        );
    if is_set {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id;
        let pname = prop_name.to_string();
        header = header.child(widgets::icon_circle_button(
            format!("reset_eff:{}:{prop_name}", node.id),
            Icon::RotateCcw,
            20.0,
            false,
            true,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::RemoveNodeProp {
                        node_id: nid.clone(),
                        prop: pname.clone(),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }

    let mut num_box = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(2.0))
        .w(px(num_box_w))
        .h(px(24.0))
        .px(px(6.0))
        .rounded(px(6.0))
        .bg(theme.recessed_fill)
        .flex_shrink_0();
    if let Some(entity) = inputs.entities.get(&input_key) {
        num_box = num_box.child(div().w(px(34.0)).child(entity.clone()));
    } else {
        num_box = num_box.child(
            div()
                .font_family(fonts.mono())
                .text_size(px(11.0))
                .text_color(if is_set {
                    theme.text_primary
                } else {
                    theme.text_tertiary
                })
                .child(format_number(clamped.round())),
        );
    }
    num_box = num_box.child(
        div()
            .text_size(px(10.0))
            .text_color(theme.text_secondary)
            .child(unit.to_string()),
    );

    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .w_full()
        .child(header)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .child(widgets::swiftui_slider(
                    format!("compact_slider:{}:{prop_name}", node.id),
                    slider_w,
                    clamped,
                    min_v,
                    max_v,
                    None,
                    is_set,
                    theme,
                    move |ev, bounds, window, cx| {
                        on_drag(target.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(num_box),
        )
        .into_any_element()
}

/// Renders the `効果` card in `見た目` tab (`不透明度`, `背景ぼかし`, `ぼかし`).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_effects_card(
    node: &RenderNode,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let read_prop = |name: &str| -> (ResolvedPropValue, bool) {
        let existing = node.props.iter().find(|p| p.name == name).cloned();
        let has_live = live_override_value(client, node, name).is_some();
        let is_set = existing.is_some() || has_live;
        let eff = effective_slot_value(
            client,
            node,
            &PropertySlot {
                name: name.to_string(),
                prop: existing,
            },
            preview_is_dark,
        );
        (eff, is_set)
    };
    let (op_eff, op_set) = read_prop("opacity");
    let (bb_eff, bb_set) = read_prop("backdrop-blur");
    let (bl_eff, bl_set) = read_prop("blur");
    let any_set = op_set || bb_set || bl_set;

    let op_pct = opacity_as_ui_percent(&op_eff);
    let bb_val = match bb_eff {
        ResolvedPropValue::Number { value } => value,
        _ => 0.0,
    };
    let bl_val = match bl_eff {
        ResolvedPropValue::Number { value } => value,
        _ => 0.0,
    };

    inspector_card(theme, card_outer_w, false, |mut card| {
        card = card
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(if any_set {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if any_set {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .child("効果"),
            )
            .child(render_compact_slider_row(
                node,
                "opacity",
                "不透明度",
                "%",
                op_pct,
                op_set,
                0.0,
                100.0,
                theme,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ));
        if node_supports_backdrop_blur(&node.kind) {
            card = card.child(render_compact_slider_row(
                node,
                "backdrop-blur",
                "背景ぼかし",
                "pt",
                bb_val,
                bb_set,
                0.0,
                48.0,
                theme,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ));
        }
        card.child(render_compact_slider_row(
            node,
            "blur",
            "ぼかし",
            "pt",
            bl_val,
            bl_set,
            0.0,
            32.0,
            theme,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ))
    })
}

/// Renders the `変形` card in `レイアウト` tab (`拡大率`, `回転`).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_transform_card(
    node: &RenderNode,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let read_prop = |name: &str| -> (ResolvedPropValue, bool) {
        let existing = node.props.iter().find(|p| p.name == name).cloned();
        let has_live = live_override_value(client, node, name).is_some();
        let is_set = existing.is_some() || has_live;
        let eff = effective_slot_value(
            client,
            node,
            &PropertySlot {
                name: name.to_string(),
                prop: existing,
            },
            preview_is_dark,
        );
        (eff, is_set)
    };
    let (sc_eff, sc_set) = read_prop("scale");
    let (rot_eff, rot_set) = read_prop("rotate");
    let any_set = sc_set || rot_set;

    let sc_pct = scale_as_ui_percent(&sc_eff);
    let rot_deg = match rot_eff {
        ResolvedPropValue::Number { value } => value,
        _ => 0.0,
    };

    inspector_card(theme, card_outer_w, false, |card| {
        card.child(
            div()
                .text_size(px(13.0))
                .font_weight(if any_set {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if any_set {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .child("変形"),
        )
        .child(render_compact_slider_row(
            node,
            "scale",
            "拡大率",
            "%",
            sc_pct,
            sc_set,
            10.0,
            300.0,
            theme,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ))
        .child(render_compact_slider_row(
            node,
            "rotate",
            "回転",
            "°",
            rot_deg,
            rot_set,
            -180.0,
            180.0,
            theme,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ))
    })
}

/// Renders the compact `字組・装飾` card (`行間` + `文字間隔` 2 columns, line-height presets,
/// and 1-row `下線`/`取り消し線` icon toggle buttons).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_typography_details_card(
    node: &RenderNode,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_outer_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let read_prop = |name: &str| -> (ResolvedPropValue, bool) {
        let existing = node.props.iter().find(|p| p.name == name).cloned();
        let has_live = live_override_value(client, node, name).is_some();
        let is_set = existing.is_some() || has_live;
        let eff = effective_slot_value(
            client,
            node,
            &PropertySlot {
                name: name.to_string(),
                prop: existing,
            },
            preview_is_dark,
        );
        (eff, is_set)
    };
    let (lh_eff, lh_set) = read_prop("line-height");
    let (ls_eff, ls_set) = read_prop("letter-spacing");
    let (ul_eff, ul_set) = read_prop("underline");
    let (st_eff, st_set) = read_prop("strikethrough");
    let (it_eff, it_set) = read_prop("italic");
    let (tn_eff, tn_set) = read_prop("tabular-nums");
    let (tt_eff, tt_set) = read_prop("text-transform");
    let ul_on = matches!(ul_eff, ResolvedPropValue::Bool { value: true });
    let st_on = matches!(st_eff, ResolvedPropValue::Bool { value: true });
    let it_on = matches!(it_eff, ResolvedPropValue::Bool { value: true });
    let tn_on = matches!(tn_eff, ResolvedPropValue::Bool { value: true });
    let tt_mode = match &tt_eff {
        ResolvedPropValue::Keyword { value } => {
            fonts::normalize_keyword(value).to_ascii_lowercase()
        }
        _ => "none".to_string(),
    };
    let it_inherited = node
        .props
        .iter()
        .find(|p| p.name == "italic")
        .is_some_and(prop_is_inherited_style);
    let tn_inherited = node
        .props
        .iter()
        .find(|p| p.name == "tabular-nums")
        .is_some_and(prop_is_inherited_style);
    let any_set = lh_set
        || ls_set
        || (ul_set && ul_on)
        || (st_set && st_on)
        || (it_set && it_on)
        || (tn_set && tn_on)
        || (tt_set && tt_mode != "none");

    let lh_pct_active = match &lh_eff {
        ResolvedPropValue::Percent { value } if lh_set => Some(value.round() as i64),
        _ => None,
    };

    inspector_card(theme, card_outer_w, false, |mut card| {
        card = card.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(if any_set {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if any_set {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .child("字組・装飾"),
                ),
        );

        // Compact 2-column 行間 / 文字間隔 numeric inputs
        let lh_unit = if matches!(lh_eff, ResolvedPropValue::Percent { .. }) {
            "%"
        } else {
            "pt"
        };
        let make_box = |prop: &str, label: &str, unit: &str, set: bool, val_str: String| {
            let input_key = format!("num:{}:{prop}", node.id);
            let mut inner = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .min_w_0();
            if let Some(entity) = inputs.entities.get(&input_key) {
                inner = inner.child(div().w(px(34.0)).child(entity.clone()));
            } else {
                inner = inner.child(
                    div()
                        .font_family(fonts.mono())
                        .text_size(px(11.0))
                        .text_color(if set {
                            theme.text_primary
                        } else {
                            theme.text_tertiary
                        })
                        .child(val_str),
                );
            }
            if set {
                inner = inner.child(
                    div()
                        .text_size(px(10.0))
                        .text_color(theme.text_tertiary)
                        .child(unit.to_string()),
                );
            }
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(7.0))
                .bg(theme.recessed_fill)
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(theme.text_secondary)
                        .flex_shrink_0()
                        .child(label.to_string()),
                )
                .child(inner)
        };
        let lh_str = if lh_set {
            match lh_eff {
                ResolvedPropValue::Number { value } | ResolvedPropValue::Percent { value } => {
                    format_number(value)
                }
                _ => "自動".to_string(),
            }
        } else {
            "自動".to_string()
        };
        let ls_str = if ls_set {
            match ls_eff {
                ResolvedPropValue::Number { value } => format_number(value),
                _ => "0".to_string(),
            }
        } else {
            "0".to_string()
        };
        card = card.child(
            div()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .w_full()
                .child(make_box("line-height", "行間", lh_unit, lh_set, lh_str))
                .child(make_box("letter-spacing", "字間", "pt", ls_set, ls_str)),
        );

        // Line-height quick presets: 自動 / 100% / 120% / 150%
        let mut presets = div().flex().flex_row().gap(px(4.0)).w_full();
        for (label, pct_opt) in [
            ("自動", None),
            ("100%", Some(100i64)),
            ("120%", Some(120i64)),
            ("150%", Some(150i64)),
        ] {
            let active = match pct_opt {
                None => !lh_set,
                Some(p) => lh_pct_active == Some(p),
            };
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.clone();
            presets = presets.child(
                div()
                    .id(SharedString::from(format!("lh_preset:{}:{label}", node.id)))
                    .flex_1()
                    .h(px(23.0))
                    .rounded(px(6.0))
                    .bg(if active {
                        theme.accent
                    } else {
                        theme.recessed_fill
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.5))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        theme.on_accent
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        let op = match pct_opt {
                            None => RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "line-height".to_string(),
                            },
                            Some(p) => RewriteOp::SetNodePropLiteral {
                                node_id: nid.clone(),
                                prop: "line-height".to_string(),
                                value: LiteralValue::Percent(p as f64),
                            },
                        };
                        on_commit(vec![op], window, cx);
                    })
                    .child(label),
            );
        }
        card = card.child(presets);

        // 1-row decoration icon toggle buttons: 下線 (U) & 取り消し線 (S)
        let on_ul = Rc::clone(&callbacks.on_commit_ops);
        let nid_ul = edit_id.clone();
        let ul_btn = div()
            .id(SharedString::from(format!("deco_ul:{}", node.id)))
            .flex_1()
            .h(px(28.0))
            .rounded(px(7.0))
            .bg(if ul_on {
                theme.accent
            } else {
                theme.recessed_fill
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                let op = if ul_on {
                    RewriteOp::RemoveNodeProp {
                        node_id: nid_ul.clone(),
                        prop: "underline".to_string(),
                    }
                } else {
                    RewriteOp::SetNodePropLiteral {
                        node_id: nid_ul.clone(),
                        prop: "underline".to_string(),
                        value: LiteralValue::Bool(true),
                    }
                };
                on_ul(vec![op], window, cx);
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .underline()
                    .text_color(if ul_on {
                        theme.on_accent
                    } else {
                        theme.text_primary
                    })
                    .child("U"),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(if ul_on {
                        theme.on_accent
                    } else {
                        theme.text_secondary
                    })
                    .child("下線"),
            );

        let on_st = Rc::clone(&callbacks.on_commit_ops);
        let nid_st = edit_id.clone();
        let st_btn = div()
            .id(SharedString::from(format!("deco_st:{}", node.id)))
            .flex_1()
            .h(px(28.0))
            .rounded(px(7.0))
            .bg(if st_on {
                theme.accent
            } else {
                theme.recessed_fill
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                let op = if st_on {
                    RewriteOp::RemoveNodeProp {
                        node_id: nid_st.clone(),
                        prop: "strikethrough".to_string(),
                    }
                } else {
                    RewriteOp::SetNodePropLiteral {
                        node_id: nid_st.clone(),
                        prop: "strikethrough".to_string(),
                        value: LiteralValue::Bool(true),
                    }
                };
                on_st(vec![op], window, cx);
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_through()
                    .text_color(if st_on {
                        theme.on_accent
                    } else {
                        theme.text_primary
                    })
                    .child("S"),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(if st_on {
                        theme.on_accent
                    } else {
                        theme.text_secondary
                    })
                    .child("取り消し線"),
            );

        let on_it = Rc::clone(&callbacks.on_commit_ops);
        let it_ops = text_bool_toggle_ops(&edit_id, "italic", it_on, it_inherited);
        let it_btn = div()
            .id(SharedString::from(format!("deco_it:{}", node.id)))
            .flex_1()
            .h(px(28.0))
            .rounded(px(7.0))
            .bg(if it_on {
                theme.accent
            } else {
                theme.recessed_fill
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_it(it_ops.clone(), window, cx);
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .italic()
                    .text_color(if it_on {
                        theme.on_accent
                    } else {
                        theme.text_primary
                    })
                    .child("I"),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(if it_on {
                        theme.on_accent
                    } else {
                        theme.text_secondary
                    })
                    .child("斜体"),
            );

        let on_tn = Rc::clone(&callbacks.on_commit_ops);
        let tn_ops = text_bool_toggle_ops(&edit_id, "tabular-nums", tn_on, tn_inherited);
        let tn_btn = div()
            .id(SharedString::from(format!("deco_tn:{}", node.id)))
            .flex_1()
            .h(px(28.0))
            .rounded(px(7.0))
            .bg(if tn_on {
                theme.accent
            } else {
                theme.recessed_fill
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_tn(tn_ops.clone(), window, cx);
            })
            .child(
                div()
                    .font_family(fonts.mono())
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if tn_on {
                        theme.on_accent
                    } else {
                        theme.text_primary
                    })
                    .child("01"),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(if tn_on {
                        theme.on_accent
                    } else {
                        theme.text_secondary
                    })
                    .child("等幅数字"),
            );

        let mut tt_row = div().flex().flex_row().gap(px(4.0)).w_full();
        for (kw, label) in [
            ("none", "そのまま"),
            ("uppercase", "大文字"),
            ("lowercase", "小文字"),
            ("capitalize", "先頭大文字"),
        ] {
            let active = tt_mode == kw;
            let on_tt = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.clone();
            tt_row = tt_row.child(
                div()
                    .id(SharedString::from(format!("tt_btn:{}:{kw}", node.id)))
                    .flex_1()
                    .h(px(25.0))
                    .rounded(px(6.0))
                    .bg(if active {
                        theme.accent
                    } else {
                        theme.recessed_fill
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(10.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        theme.on_accent
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        let op = if kw == "none" {
                            RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "text-transform".to_string(),
                            }
                        } else {
                            RewriteOp::SetNodePropLiteral {
                                node_id: nid.clone(),
                                prop: "text-transform".to_string(),
                                value: LiteralValue::Keyword(kw.to_string()),
                            }
                        };
                        on_tt(vec![op], window, cx);
                    })
                    .child(label),
            );
        }

        card.child(
            div()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .w_full()
                .child(ul_btn)
                .child(st_btn),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .w_full()
                .child(it_btn)
                .child(tn_btn),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .w_full()
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(theme.text_secondary)
                        .child("大文字・小文字"),
                )
                .child(tt_row),
        )
    })
}

/// Renders the unified `折り返し` editor combining `:wrap` and `:max-lines` (`折り返す / 省略して N 行 / 折り返さない`).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_unified_wrap_editor(
    node: &RenderNode,
    effective_wrap: &ResolvedPropValue,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let max_lines_prop = node.props.iter().find(|p| p.name == "max-lines");
    let max_lines_live = live_override_value(client, node, "max-lines");
    let has_max_lines = max_lines_prop.is_some() || max_lines_live.is_some();
    let cur_max_lines: i64 = max_lines_live
        .as_ref()
        .or_else(|| max_lines_prop.map(|p| &p.value))
        .and_then(|v| match v {
            ResolvedPropValue::Number { value } => Some((value.round() as i64).clamp(1, 12)),
            _ => None,
        })
        .unwrap_or(1);

    let wrap_mode = TextWrap::from_resolved(Some(effective_wrap));
    let selected_idx = if has_max_lines || wrap_mode == TextWrap::Ellipsis {
        1
    } else if wrap_mode == TextWrap::NoWrap {
        2
    } else {
        0
    };

    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = edit_id.clone();
    let had_max = max_lines_prop.is_some();
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w_full()
        .child(widgets::segmented_control(
            "wrap_seg",
            &format!("wrap_seg:{}", node.id),
            &["折り返す", "省略", "折り返さない"],
            selected_idx,
            card_inner_w,
            28.0,
            11.0,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let mut ops = Vec::new();
                match idx {
                    0 => {
                        ops.push(RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: "wrap".to_string(),
                            value: LiteralValue::Keyword("wrap".to_string()),
                        });
                        if had_max {
                            ops.push(RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "max-lines".to_string(),
                            });
                        }
                    }
                    1 => {
                        ops.push(RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: "wrap".to_string(),
                            value: LiteralValue::Keyword("ellipsis".to_string()),
                        });
                        ops.push(RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: "max-lines".to_string(),
                            value: LiteralValue::Int(cur_max_lines.max(1)),
                        });
                    }
                    _ => {
                        ops.push(RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: "wrap".to_string(),
                            value: LiteralValue::Keyword("nowrap".to_string()),
                        });
                        if had_max {
                            ops.push(RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "max-lines".to_string(),
                            });
                        }
                    }
                }
                on_commit(ops, window, cx);
            },
        ));

    if selected_idx == 1 {
        let on_dec = Rc::clone(&callbacks.on_commit_ops);
        let nid_dec = edit_id.clone();
        let on_inc = Rc::clone(&callbacks.on_commit_ops);
        let nid_inc = edit_id;
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(7.0))
                .bg(theme.recessed_fill)
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.text_secondary)
                        .child("最大行数"),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id(SharedString::from(format!("ml_dec:{}", node.id)))
                                .w(px(22.0))
                                .h(px(20.0))
                                .rounded(px(5.0))
                                .bg(theme.control_fill)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.0))
                                .text_color(if cur_max_lines > 1 {
                                    theme.text_primary
                                } else {
                                    theme.text_tertiary
                                })
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    cx.stop_propagation();
                                    if cur_max_lines > 1 {
                                        on_dec(
                                            vec![RewriteOp::SetNodePropLiteral {
                                                node_id: nid_dec.clone(),
                                                prop: "max-lines".to_string(),
                                                value: LiteralValue::Int(cur_max_lines - 1),
                                            }],
                                            window,
                                            cx,
                                        );
                                    }
                                })
                                .child("−"),
                        )
                        .child(
                            div()
                                .min_w(px(30.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_family(fonts.mono())
                                .text_size(px(11.5))
                                .text_color(theme.text_primary)
                                .child(format!("{cur_max_lines} 行")),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("ml_inc:{}", node.id)))
                                .w(px(22.0))
                                .h(px(20.0))
                                .rounded(px(5.0))
                                .bg(theme.control_fill)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.0))
                                .text_color(if cur_max_lines < 12 {
                                    theme.text_primary
                                } else {
                                    theme.text_tertiary
                                })
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    cx.stop_propagation();
                                    if cur_max_lines < 12 {
                                        on_inc(
                                            vec![RewriteOp::SetNodePropLiteral {
                                                node_id: nid_inc.clone(),
                                                prop: "max-lines".to_string(),
                                                value: LiteralValue::Int(cur_max_lines + 1),
                                            }],
                                            window,
                                            cx,
                                        );
                                    }
                                })
                                .child("+"),
                        ),
                ),
        );
    }

    col.into_any_element()
}
