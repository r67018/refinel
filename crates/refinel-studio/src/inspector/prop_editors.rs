use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_literal_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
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
    match prop_name {
        "font" => render_font_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            ui_state,
            theme,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "weight" => render_weight_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            ui_state,
            theme,
            card_inner_w,
            callbacks,
        ),
        "bg" => render_background_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            tokens,
            None,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "color" | "border-color" | "accent" => render_literal_color_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            tokens,
            None,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "src" => render_src_editor(node, effective, tokens, theme, inputs, callbacks),
        "fit" => render_keyword_pills(
            node,
            prop_name,
            effective,
            is_set_or_live,
            &["cover", "contain", "fill"],
            theme,
            callbacks,
        ),
        "orientation" => render_keyword_pills(
            node,
            prop_name,
            effective,
            is_set_or_live,
            &["horizontal", "vertical"],
            theme,
            callbacks,
        ),
        "icon" => render_icon_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            ui_state,
            theme,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "animate" => render_animation_preset_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            theme,
            card_inner_w,
            callbacks,
        ),
        "duration" | "delay" => render_numeric_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            tokens,
            None,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "loop" => render_keyword_pills(
            node,
            prop_name,
            effective,
            is_set_or_live,
            &["once", "infinite", "alternate"],
            theme,
            callbacks,
        ),
        "easing" => render_keyword_pills(
            node,
            prop_name,
            effective,
            is_set_or_live,
            &["linear", "ease-in", "ease-out", "ease-in-out", "spring"],
            theme,
            callbacks,
        ),
        "width" | "height" => render_size_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            node.props.iter().any(|p| p.name == prop_name),
            tokens,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "visible" => {
            let current = match effective {
                ResolvedPropValue::Bool { value } => *value,
                _ => true,
            };
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = editable_node_id(node).to_string();
            widgets::segmented_control(
                "visible_seg",
                &format!("visible:{}", node.id),
                &["非表示", "表示"],
                usize::from(current),
                card_inner_w,
                28.0,
                11.5,
                false,
                SegmentStyle::Accent,
                theme,
                motion,
                move |idx, window, cx| {
                    on_commit(
                        vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: "visible".to_string(),
                            value: LiteralValue::Bool(idx == 1),
                        }],
                        window,
                        cx,
                    );
                },
            )
            .into_any_element()
        }
        "direction" => {
            let is_horizontal = match effective {
                ResolvedPropValue::Keyword { value } => {
                    fonts::normalize_keyword(value).eq_ignore_ascii_case("horizontal")
                }
                _ => node.kind == "hstack",
            };
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = editable_node_id(node).to_string();
            widgets::segmented_control(
                "dir_seg",
                &format!("dir:{}", node.id),
                &["縦並び", "横並び"],
                usize::from(is_horizontal),
                card_inner_w,
                28.0,
                11.5,
                false,
                SegmentStyle::Accent,
                theme,
                motion,
                move |idx, window, cx| {
                    let kw = if idx == 1 { "horizontal" } else { "vertical" };
                    on_commit(
                        vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: "direction".to_string(),
                            value: LiteralValue::Keyword(kw.to_string()),
                        }],
                        window,
                        cx,
                    );
                },
            )
            .into_any_element()
        }
        "min-width" | "max-width" | "min-height" | "max-height" => {
            render_dimension_constraint_editor(
                node,
                prop_name,
                effective,
                is_set_or_live,
                tokens,
                None,
                theme,
                preview_is_dark,
                fonts,
                motion,
                card_inner_w,
                inputs,
                callbacks,
            )
        }
        "aspect-ratio" => render_aspect_ratio_editor(
            node,
            effective,
            is_set_or_live,
            theme,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "size" | "padding" | "padding-x" | "padding-y" | "margin" | "margin-x" | "margin-y"
        | "gap" | "column-gap" | "row-gap" | "columns" | "radius" | "radius-top"
        | "radius-bottom" | "radius-top-left" | "radius-top-right" | "radius-bottom-right"
        | "radius-bottom-left" | "shadow" | "border" | "border-top" | "border-right"
        | "border-bottom" | "border-left" | "thickness" | "rows" | "step" | "opacity" | "scale"
        | "rotate" | "backdrop-blur" | "blur" | "line-height" | "letter-spacing" | "max-lines" => {
            render_numeric_editor(
                node,
                prop_name,
                effective,
                is_set_or_live,
                tokens,
                None,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            )
        }
        "min" | "max" if node.kind == "slider" => render_numeric_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            tokens,
            None,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "align" if matches!(node.kind.as_str(), "vstack" | "hstack" | "zstack" | "box" | "grid") => {
            render_align_editor(
                node,
                prop_name,
                effective,
                theme,
                motion,
                card_inner_w,
                callbacks,
            )
        }
        "align" => render_keyword_pills(
            node,
            prop_name,
            effective,
            is_set_or_live,
            &["leading", "center", "trailing"],
            theme,
            callbacks,
        ),
        "wrap" => render_wrap_editor(
            node,
            prop_name,
            effective,
            theme,
            motion,
            card_inner_w,
            callbacks,
        ),
        _ => match effective {
            ResolvedPropValue::String { .. } => {
                render_literal_string_editor(&node.id, prop_name, theme, inputs)
            }
            ResolvedPropValue::Number { .. } | ResolvedPropValue::Percent { .. } => {
                render_numeric_editor(
                    node,
                    prop_name,
                    effective,
                    is_set_or_live,
                    tokens,
                    None,
                    theme,
                    preview_is_dark,
                    fonts,
                    card_inner_w,
                    inputs,
                    callbacks,
                )
            }
            ResolvedPropValue::Bool { value } => {
                let current = *value;
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = editable_node_id(node).to_string();
                let pname = prop_name.to_string();
                widgets::segmented_control(
                    "bool_seg",
                    &format!("bool:{}:{prop_name}", node.id),
                    &["オフ", "オン"],
                    usize::from(current),
                    card_inner_w,
                    28.0,
                    12.0,
                    false,
                    SegmentStyle::Accent,
                    theme,
                    motion,
                    move |idx, window, cx| {
                        on_commit(
                            vec![RewriteOp::SetNodePropLiteral {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                value: LiteralValue::Bool(idx == 1),
                            }],
                            window,
                            cx,
                        );
                    },
                )
                .into_any_element()
            }
            ResolvedPropValue::Color { .. } => render_literal_color_editor(
                node,
                prop_name,
                effective,
                is_set_or_live,
                tokens,
                None,
                ui_state,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ),
            ResolvedPropValue::Icon { .. } => render_icon_editor(
                node,
                prop_name,
                effective,
                is_set_or_live,
                ui_state,
                theme,
                card_inner_w,
                inputs,
                callbacks,
            ),
            ResolvedPropValue::Keyword { value } => {
                let kw = fonts::normalize_keyword(value).to_string();
                render_keyword_pills(
                    node,
                    prop_name,
                    effective,
                    is_set_or_live,
                    &[kw.as_str()],
                    theme,
                    callbacks,
                )
            }
            ResolvedPropValue::Asset { .. } => {
                render_src_editor(node, effective, tokens, theme, inputs, callbacks)
            }
            ResolvedPropValue::LinearGradient { .. }
            | ResolvedPropValue::StringList { .. }
            | ResolvedPropValue::Action { .. }
            | ResolvedPropValue::StateBind { .. } => {
                render_expression_editor(prop_name, effective, theme, preview_is_dark, fonts)
            }
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_font_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    const PRESETS: [(&str, &str); 4] = [
        ("system", "System"),
        ("rounded", "Rounded"),
        ("serif", "Serif"),
        ("mono", "Mono"),
    ];

    let active_preset = match effective {
        ResolvedPropValue::Keyword { value } => Some(fonts::canonical_preset_design(value)),
        _ => None,
    };
    let active_custom = match effective {
        ResolvedPropValue::String { value } => {
            let t = value.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        _ => None,
    };
    let key = format!("{ui_id}:{prop_name}");
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();

    let preset_font_size = if card_inner_w < 220.0 { 10.5 } else { 11.5 };
    if card_inner_w < 190.0 {
        let gap = 5.0_f32;
        let btn_w = ((card_inner_w - gap) / 2.0).floor().max(40.0);
        for chunk in PRESETS.chunks(2) {
            let mut row = div().flex().flex_row().gap(px(gap)).w_full();
            for &(kw, label) in chunk {
                let is_sel = is_set_or_live && active_preset == Some(kw);
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                row = row.child(widgets::pill_button(
                    format!("font_preset:{key}:{kw}"),
                    label,
                    None,
                    is_sel,
                    true,
                    false,
                    Some(btn_w),
                    27.0,
                    preset_font_size,
                    theme,
                    move |window, cx| {
                        on_commit(
                            vec![RewriteOp::SetNodePropLiteral {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                value: LiteralValue::Keyword(kw.to_string()),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }
            col = col.child(row);
        }
    } else if let Some(preset_kw) = active_preset {
        let sel_idx = PRESETS
            .iter()
            .position(|(k, _)| *k == preset_kw)
            .unwrap_or(0);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let pname = prop_name.to_string();
        col = col.child(widgets::segmented_control(
            "font_seg",
            &format!("font_seg:{key}"),
            &["System", "Rounded", "Serif", "Mono"],
            sel_idx,
            card_inner_w,
            30.0,
            preset_font_size,
            false,
            if is_set_or_live {
                SegmentStyle::Accent
            } else {
                SegmentStyle::Elevated
            },
            theme,
            motion,
            move |idx, window, cx| {
                let chosen = PRESETS[idx].0;
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: pname.clone(),
                        value: LiteralValue::Keyword(chosen.to_string()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    } else {
        let gap = 5.0_f32;
        let btn_w = ((card_inner_w - gap * 3.0) / 4.0).floor().max(40.0);
        let mut row = div().flex().flex_row().gap(px(gap)).w_full();
        for (kw, label) in PRESETS {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.to_string();
            let pname = prop_name.to_string();
            row = row.child(widgets::pill_button(
                format!("font_preset:{key}:{kw}"),
                label,
                None,
                false,
                true,
                false,
                Some(btn_w),
                28.0,
                preset_font_size,
                theme,
                move |window, cx| {
                    on_commit(
                        vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: pname.clone(),
                            value: LiteralValue::Keyword(kw.to_string()),
                        }],
                        window,
                        cx,
                    );
                },
            ));
        }
        col = col.child(row);
    }

    // Custom font picker dropdown button (fixed label, never overflows) + searchable font input
    let on_menu = Rc::clone(&callbacks.on_toggle_font_menu);
    let key_menu = key.clone();
    let input_key = format!("font_custom:{key}");

    let custom_btn_w = if card_inner_w < 190.0 { 74.0 } else { 84.0 };
    let mut custom_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .w_full()
        .child(widgets::pill_button(
            format!("font_custom_menu:{key}"),
            "カスタム",
            Some(Icon::ChevronUpDown),
            active_custom.is_some(),
            true,
            false,
            Some(custom_btn_w),
            28.0,
            if card_inner_w < 190.0 { 10.5 } else { 11.5 },
            theme,
            move |window, cx| on_menu(key_menu.clone(), window, cx),
        ));

    if let Some(entity) = inputs.entities.get(&input_key) {
        let on_open = Rc::clone(&callbacks.on_open_font_menu);
        let key_open = key.clone();
        custom_row = custom_row.child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(28.0))
                .pl(px(8.0))
                .rounded(px(8.0))
                .bg(theme.recessed_fill)
                .flex()
                .flex_row()
                .items_center()
                .overflow_hidden()
                .capture_any_mouse_down(move |_, window, cx| {
                    on_open(key_open.clone(), window, cx);
                })
                .child(lucide_icon(Icon::Search, 12.0, theme.text_tertiary))
                .child(div().flex_1().min_w_0().child(entity.clone())),
        );
    }
    col = col.child(custom_row);

    // Inline borderless searchable curated + system font picker drawer
    if ui_state.font_menu_open_key.as_deref() == Some(key.as_str()) {
        let query = inputs
            .drafts
            .get(&input_key)
            .map(String::as_str)
            .unwrap_or("");
        let choices = fonts.filter_choices(query, active_custom.as_deref());
        let row_w = (card_inner_w - 12.0).max(120.0);

        let mut list = div()
            .id(SharedString::from(format!("font_drawer:{key}")))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(3.0))
            .w_full()
            .max_h(px(156.0))
            .p(px(6.0))
            .rounded(px(10.0))
            .bg(theme.recessed_fill)
            .overflow_y_scroll()
            .track_scroll(&ui_state.font_drawer_scroll)
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

        if choices.is_empty() {
            list = list.child(
                div()
                    .w(px(row_w))
                    .py(px(10.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .text_color(theme.text_tertiary)
                    .child("一致するフォントなし"),
            );
        } else {
            for font_name in choices {
                let selected = active_custom
                    .as_deref()
                    .is_some_and(|cur| cur.eq_ignore_ascii_case(&font_name));
                let on_pick = Rc::clone(&callbacks.on_pick_custom_font);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                let fname = font_name.clone();
                let k_close = key.clone();
                let base_fill = if selected {
                    theme.accent
                } else {
                    theme.control_fill
                };
                let fg = if selected {
                    theme.on_accent
                } else {
                    theme.text_primary
                };

                let mut item = div()
                    .id(SharedString::from(format!("font_pick:{key}:{font_name}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .gap(px(6.0))
                    .w(px(row_w))
                    .h(px(26.0))
                    .px(px(9.0))
                    .rounded(px(8.0))
                    .bg(base_fill)
                    .text_size(px(11.5))
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(fg)
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_pick(
                            nid.clone(),
                            pname.clone(),
                            fname.clone(),
                            k_close.clone(),
                            window,
                            cx,
                        );
                    })
                    .child(div().flex_1().min_w_0().truncate().child(font_name));
                if selected {
                    item =
                        item.shadow(theme.pill_shadows())
                            .child(lucide_icon(Icon::Check, 12.0, fg));
                }
                list = list.child(item);
            }
        }
        col = col.child(list);
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_weight_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let current = match effective {
        ResolvedPropValue::Keyword { value } => {
            RefinelWeight::from_keyword(Some(value), RefinelWeight::Regular)
        }
        _ => RefinelWeight::Regular,
    };
    let key = format!("{ui_id}:{prop_name}");
    let is_custom_active = ui_state.weight_custom_keys.contains(&key)
        || !RefinelWeight::PRIMARY_SIX.contains(&current);
    let menu_open = ui_state.weight_menu_open_key.as_deref() == Some(key.as_str());

    let mut col = div().flex().flex_col().gap(px(6.0)).w_full();
    let on_toggle = Rc::clone(&callbacks.on_toggle_weight_menu);
    let key_toggle = key.clone();
    let trigger_label = if is_custom_active {
        "カスタム".to_string()
    } else {
        current.label().to_string()
    };
    col = col.child(
        div()
            .id(SharedString::from(format!("weight_trigger:{key}")))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(9.0))
            .bg(theme.recessed_fill)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_toggle(key_toggle.clone(), window, cx);
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(if is_set_or_live {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if is_set_or_live {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .whitespace_nowrap()
                    .child(trigger_label),
            )
            .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
    );

    if menu_open {
        let cell_gap = 4.0_f32;
        let row_w = ((card_inner_w - 12.0 - cell_gap) / 2.0)
            .floor()
            .max(96.0);
        let mut list = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(cell_gap))
            .w_full()
            .p(px(6.0))
            .rounded(px(10.0))
            .bg(theme.recessed_fill);
        let options: Vec<Option<RefinelWeight>> = RefinelWeight::PRIMARY_SIX
            .iter()
            .copied()
            .map(Some)
            .chain(std::iter::once(None))
            .collect();
        for option in options {
            let (label, selected, value_kw) = match option {
                Some(weight) => (
                    weight.label().to_string(),
                    !is_custom_active && weight == current,
                    Some(weight.keyword()),
                ),
                None => ("カスタム".to_string(), is_custom_active, None),
            };
            let option_id = match option {
                Some(weight) => format!("weight_pick:{key}:{}", weight.keyword()),
                None => format!("weight_pick:{key}:custom"),
            };
            let on_toggle_close = Rc::clone(&callbacks.on_toggle_weight_menu);
            let on_custom = Rc::clone(&callbacks.on_set_weight_custom);
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let key_close = key.clone();
            let nid = edit_id.to_string();
            let pname = prop_name.to_string();
            list = list.child(render_style_option_row(
                option_id,
                label,
                selected,
                theme,
                row_w,
                move |window, cx| {
                    on_toggle_close(key_close.clone(), window, cx);
                    match value_kw {
                        Some(kw) => {
                            on_custom(key_close.clone(), false, window, cx);
                            on_commit(
                                vec![RewriteOp::SetNodePropLiteral {
                                    node_id: nid.clone(),
                                    prop: pname.clone(),
                                    value: LiteralValue::Keyword(kw.to_string()),
                                }],
                                window,
                                cx,
                            );
                        }
                        None => on_custom(key_close.clone(), true, window, cx),
                    }
                },
            ));
        }
        col = col.child(list);
    }

    if is_custom_active {
        let steps: Vec<RefinelWeight> = RefinelWeight::ALL.to_vec();
        let current_idx = steps.iter().position(|w| *w == current).unwrap_or(3);
        let target = SliderTarget::Weight {
            node_id: edit_id.to_string(),
            prop: prop_name.to_string(),
            steps: steps.clone(),
        };
        let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
        let value_w = 64.0_f32;
        let gap = 8.0_f32;
        let slider_w = (card_inner_w - value_w - gap).max(70.0);
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(gap))
                .w_full()
                .child(widgets::swiftui_slider(
                    format!("weight_slider:{ui_id}:{prop_name}"),
                    slider_w,
                    current_idx as f64,
                    0.0,
                    (steps.len() - 1) as f64,
                    Some(steps.len()),
                    is_set_or_live,
                    theme,
                    move |ev, bounds, window, cx| {
                        on_drag(target.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(
                    div()
                        .w(px(value_w))
                        .flex()
                        .justify_end()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(current.label()),
                ),
        );
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_numeric_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    tokens: &TokensSnapshot,
    active_token: Option<&str>,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let is_percent_dimension = matches!(
        prop_name,
        "width" | "height" | "min-width" | "max-width" | "min-height" | "max-height"
    ) && size_unit_is_percent(effective);
    let (min_v, max_v) = if is_percent_dimension {
        (0.0, 100.0)
    } else {
        slider_range(prop_name)
    };
    let current = match prop_name {
        "opacity" => opacity_as_ui_percent(effective),
        "scale" => scale_as_ui_percent(effective),
        _ => match effective {
            ResolvedPropValue::Number { value } | ResolvedPropValue::Percent { value } => *value,
            _ => 0.0,
        },
    };
    let clamped = current.clamp(min_v, max_v);
    let key = format!("{ui_id}:{prop_name}");
    let is_auto = !is_set_or_live;
    let num_box_w = 68.0_f32;
    let gap = 8.0_f32;
    let slider_w = (card_inner_w - num_box_w - gap).max(70.0);

    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let target = SliderTarget::NodeNumber {
        node_id: edit_id.to_string(),
        prop: prop_name.to_string(),
        min: min_v,
        max: max_v,
        percent: is_percent_dimension,
    };

    let input_key = format!("num:{key}");
    let mut num_box = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(2.0))
        .w(px(num_box_w))
        .h(px(26.0))
        .px(px(6.0))
        .rounded(px(7.0))
        .bg(theme.recessed_fill)
        .flex_shrink_0();

    if let Some(entity) = inputs.entities.get(&input_key) {
        if is_auto {
            num_box = num_box.child(div().flex_1().min_w_0().child(entity.clone()));
        } else {
            num_box = num_box.child(div().w(px(36.0)).child(entity.clone()));
        }
    } else if is_auto {
        num_box = num_box.child(
            div()
                .text_size(px(11.0))
                .text_color(theme.text_tertiary)
                .child(if prop_name == "shadow" { "0" } else { "自動" }),
        );
    } else {
        num_box = num_box.child(
            div()
                .font_family(fonts.mono())
                .text_size(px(11.5))
                .text_color(theme.text_primary)
                .child(format_number(current)),
        );
    }
    if !is_auto || matches!(prop_name, "shadow" | "opacity" | "scale") {
        let unit = if matches!(prop_name, "duration" | "delay") {
            "ms"
        } else if prop_name == "rotate" {
            "°"
        } else if prop_name == "max-lines" {
            "行"
        } else if matches!(prop_name, "shadow" | "opacity" | "scale") || is_percent_dimension {
            "%"
        } else if prop_name == "columns" {
            "列"
        } else if prop_name == "aspect-ratio" {
            ""
        } else {
            "pt"
        };
        if !unit.is_empty() {
            num_box = num_box.child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme.text_secondary)
                    .child(unit),
            );
        }
    }

    let mut col = div().flex().flex_col().gap(px(7.0)).w_full().child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(gap))
            .w_full()
            .child(widgets::swiftui_slider(
                format!("num_slider:{key}"),
                slider_w,
                clamped,
                min_v,
                max_v,
                None,
                is_set_or_live,
                theme,
                move |ev, bounds, window, cx| {
                    on_drag(target.clone(), bounds, ev, window, cx);
                },
            ))
            .child(num_box),
    );

    if let Some(cat) = suggested_token_category(prop_name, tokens)
        && !is_percent_dimension
    {
        col = col.child(render_token_picker_strip(
            node,
            prop_name,
            cat,
            active_token,
            tokens,
            theme,
            preview_is_dark,
            callbacks,
        ));
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_dimension_constraint_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    tokens: &TokensSnapshot,
    active_token: Option<&str>,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node);
    let is_percent = size_unit_is_percent(effective);
    let on_commit_unit = Rc::clone(&callbacks.on_commit_ops);
    let unit_nid = edit_id.to_string();
    let unit_pname = prop_name.to_string();
    let unit_effective = effective.clone();

    div()
        .flex()
        .flex_col()
        .gap(px(7.0))
        .w_full()
        .child(widgets::segmented_control(
            "constraint_unit",
            &format!("constraint_unit:{}:{}", node.id, prop_name),
            &["ポイント", "割合"],
            usize::from(is_percent),
            card_inner_w,
            26.0,
            11.0,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let ops = size_unit_ops(&unit_nid, &unit_pname, idx == 1, &unit_effective);
                if !ops.is_empty() {
                    on_commit_unit(ops, window, cx);
                }
            },
        ))
        .child(render_numeric_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            tokens,
            active_token,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_aspect_ratio_editor(
    node: &RenderNode,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let current = match effective {
        ResolvedPropValue::Number { value } => *value,
        _ => 16.0 / 9.0,
    };
    let active_preset = is_set_or_live
        .then(|| matching_aspect_ratio_preset(current))
        .flatten();

    let mut presets_row = div().flex().flex_row().flex_wrap().gap(px(5.0)).w_full();
    for preset in ASPECT_RATIO_PRESETS {
        let selected = active_preset == Some(preset.label);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let ratio_str = preset.label.to_string();
        presets_row = presets_row.child(widgets::pill_button(
            format!("ar_preset:{ui_id}:{}", preset.label),
            preset.label,
            None,
            selected,
            true,
            true,
            None,
            25.0,
            11.0,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: "aspect-ratio".to_string(),
                        value: LiteralValue::Str(ratio_str.clone()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }

    let (min_v, max_v) = (0.0_f64, 1.0_f64);
    let slider_val = if is_set_or_live {
        aspect_ratio_to_slider_t(current)
    } else {
        aspect_ratio_to_slider_t(1.0)
    };
    let key = format!("{ui_id}:aspect-ratio");
    let input_key = format!("num:{key}");
    let num_box_w = 72.0_f32;
    let gap = 8.0_f32;
    let slider_w = (card_inner_w - num_box_w - gap).max(70.0);
    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let target = SliderTarget::NodeNumber {
        node_id: edit_id.to_string(),
        prop: "aspect-ratio".to_string(),
        min: min_v,
        max: max_v,
        percent: false,
    };

    let mut num_box = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .w(px(num_box_w))
        .h(px(26.0))
        .px(px(6.0))
        .rounded(px(7.0))
        .bg(theme.recessed_fill)
        .flex_shrink_0();
    if let Some(entity) = inputs.entities.get(&input_key) {
        num_box = num_box.child(div().flex_1().min_w_0().child(entity.clone()));
    } else if !is_set_or_live {
        num_box = num_box.child(
            div()
                .text_size(px(11.0))
                .text_color(theme.text_tertiary)
                .child("自動"),
        );
    } else {
        num_box = num_box.child(
            div()
                .font_family(fonts.mono())
                .text_size(px(11.5))
                .text_color(theme.text_primary)
                .child(format_aspect_ratio_display(current)),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w_full()
        .child(presets_row)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(gap))
                .w_full()
                .child(widgets::swiftui_slider(
                    format!("num_slider:{key}"),
                    slider_w,
                    slider_val,
                    min_v,
                    max_v,
                    None,
                    is_set_or_live,
                    theme,
                    move |ev, bounds, window, cx| {
                        on_drag(target.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(num_box),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_grid_gap_editor(
    node: &RenderNode,
    gap_slot: &PropertySlot,
    tokens: &TokensSnapshot,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node);
    let col_prop = node.props.iter().find(|p| p.name == "column-gap").cloned();
    let row_prop = node.props.iter().find(|p| p.name == "row-gap").cloned();
    let has_col_live = live_override_value(client, node, "column-gap").is_some();
    let has_row_live = live_override_value(client, node, "row-gap").is_some();
    let is_split = col_prop.is_some() || row_prop.is_some() || has_col_live || has_row_live;

    let gap_effective = effective_slot_value(client, node, gap_slot, preview_is_dark);
    let gap_val = match &gap_effective {
        ResolvedPropValue::Number { value } => *value,
        _ => 12.0,
    };
    let gap_token = match gap_slot.prop.as_ref().map(|p| &p.provenance) {
        Some(PropProvenance::Token {
            category,
            token_name,
            ..
        }) if category == "space" => Some(token_name.clone()),
        _ => None,
    };
    let col_slot = PropertySlot {
        name: "column-gap".to_string(),
        prop: col_prop.clone(),
    };
    let row_slot = PropertySlot {
        name: "row-gap".to_string(),
        prop: row_prop.clone(),
    };
    let col_effective = effective_slot_value(client, node, &col_slot, preview_is_dark);
    let row_effective = effective_slot_value(client, node, &row_slot, preview_is_dark);
    let col_val = match &col_effective {
        ResolvedPropValue::Number { value } if col_prop.is_some() || has_col_live => *value,
        _ => gap_val,
    };
    let col_token = match col_prop.as_ref().map(|p| &p.provenance) {
        Some(PropProvenance::Token {
            category,
            token_name,
            ..
        }) if category == "space" => Some(token_name.clone()),
        _ => None,
    };

    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = edit_id.to_string();
    let has_gap_prop = gap_slot.prop.is_some();
    let has_col_prop = col_prop.is_some();
    let has_row_prop = row_prop.is_some();

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(9.0))
        .w_full()
        .child(widgets::segmented_control(
            "grid_gap_mode",
            &format!("grid_gap_mode:{}", node.id),
            &["共通", "列・行別"],
            usize::from(is_split),
            card_inner_w,
            26.0,
            11.0,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let want_split = idx == 1;
                if want_split == is_split {
                    return;
                }
                let mut ops = Vec::new();
                if want_split {
                    if has_gap_prop {
                        ops.push(RewriteOp::RemoveNodeProp {
                            node_id: nid.clone(),
                            prop: "gap".to_string(),
                        });
                    }
                    if let Some(tok) = &gap_token {
                        let tref = format!(":space/{tok}");
                        ops.push(RewriteOp::SetNodePropToken {
                            node_id: nid.clone(),
                            prop: "column-gap".to_string(),
                            token_ref: tref.clone(),
                        });
                        ops.push(RewriteOp::SetNodePropToken {
                            node_id: nid.clone(),
                            prop: "row-gap".to_string(),
                            token_ref: tref,
                        });
                    } else {
                        let seed = if has_gap_prop && gap_val > 0.0 {
                            gap_val.round() as i64
                        } else {
                            12
                        };
                        ops.push(RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: "column-gap".to_string(),
                            value: LiteralValue::Int(seed),
                        });
                        ops.push(RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: "row-gap".to_string(),
                            value: LiteralValue::Int(seed),
                        });
                    }
                } else {
                    if has_col_prop {
                        ops.push(RewriteOp::RemoveNodeProp {
                            node_id: nid.clone(),
                            prop: "column-gap".to_string(),
                        });
                    }
                    if has_row_prop {
                        ops.push(RewriteOp::RemoveNodeProp {
                            node_id: nid.clone(),
                            prop: "row-gap".to_string(),
                        });
                    }
                    if let Some(tok) = &col_token {
                        ops.push(RewriteOp::SetNodePropToken {
                            node_id: nid.clone(),
                            prop: "gap".to_string(),
                            token_ref: format!(":space/{tok}"),
                        });
                    } else {
                        ops.push(RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: "gap".to_string(),
                            value: LiteralValue::Int(col_val.round() as i64),
                        });
                    }
                }
                if !ops.is_empty() {
                    on_commit(ops, window, cx);
                }
            },
        ));

    if !is_split {
        let active_token = match gap_slot.prop.as_ref().map(|p| &p.provenance) {
            Some(PropProvenance::Token {
                category,
                token_name,
                ..
            }) if category == "space" => Some(token_name.as_str()),
            _ => None,
        };
        let is_set_or_live =
            gap_slot.prop.is_some() || live_override_value(client, node, "gap").is_some();
        col = col.child(render_numeric_editor(
            node,
            "gap",
            &gap_effective,
            is_set_or_live,
            tokens,
            active_token,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ));
    } else {
        let states_ref = client
            .selected_node()
            .map(|n| n.states.as_slice())
            .unwrap_or(&[]);
        for (label, prop_name, slot_ref, eff_ref, has_live) in [
            ("列間隔", "column-gap", &col_slot, &col_effective, has_col_live),
            ("行間隔", "row-gap", &row_slot, &row_effective, has_row_live),
        ] {
            let editor = if let Some(PropProvenance::Expression { source }) =
                slot_ref.prop.as_ref().map(|p| &p.provenance)
            {
                if let Some(rule) = ResponsiveNumericRule::parse(source) {
                    render_responsive_expression_bridge(
                        node,
                        prop_name,
                        &rule,
                        eff_ref,
                        states_ref,
                        theme,
                        preview_is_dark,
                        fonts,
                        callbacks,
                    )
                } else {
                    render_expression_editor(prop_name, eff_ref, theme, preview_is_dark, fonts)
                }
            } else {
                let active_token = match slot_ref.prop.as_ref().map(|p| &p.provenance) {
                    Some(PropProvenance::Token {
                        category,
                        token_name,
                        ..
                    }) if category == "space" => Some(token_name.as_str()),
                    _ => None,
                };
                render_numeric_editor(
                    node,
                    prop_name,
                    eff_ref,
                    slot_ref.prop.is_some() || has_live,
                    tokens,
                    active_token,
                    theme,
                    preview_is_dark,
                    fonts,
                    card_inner_w,
                    inputs,
                    callbacks,
                )
            };
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .w_full()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .child(label),
                    )
                    .child(editor),
            );
        }
    }

    col.into_any_element()
}

/// Bridge for existing viewport-width conditional expressions (`(if (>= viewport-width ...) ...)`)
/// so all manual responsive editing flows through the single State Bar entry point.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_responsive_expression_bridge(
    node: &RenderNode,
    prop_name: &str,
    rule: &ResponsiveNumericRule,
    effective: &ResolvedPropValue,
    existing_states: &[refinel_core::RenderNodeState],
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node).to_string();
    let convert_ops = rule.to_responsive_state_ops(&edit_id, prop_name, existing_states);
    let target_state = convert_ops.iter().rev().find_map(|op| match op {
        RewriteOp::SetNodeStatePropLiteral { state_name, .. } => Some(state_name.clone()),
        _ => None,
    });
    let target_cond = rule.normalized().tiers.first().map(|tier| match tier.op {
        BreakpointOp::AtLeast => ViewportCondition::AtLeast {
            width: tier.width,
            exclusive: false,
        },
        BreakpointOp::Above => ViewportCondition::AtLeast {
            width: tier.width,
            exclusive: true,
        },
        BreakpointOp::Below => ViewportCondition::Below {
            width: tier.width,
            inclusive: false,
        },
        BreakpointOp::AtMost => ViewportCondition::Below {
            width: tier.width,
            inclusive: true,
        },
    });
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let on_select = Rc::clone(&callbacks.on_select_node_state);
    let on_arm = Rc::clone(&callbacks.on_arm_responsive_state);
    let nid_sel = edit_id.clone();

    let mut col = div().flex().flex_col().gap(px(7.0)).w_full();
    if let Some(preview_row) =
        render_dynamic_value_preview(prop_name, effective, theme, preview_is_dark, fonts)
    {
        col = col.child(preview_row);
    }
    col = col.child(
        div()
            .id(SharedString::from(format!(
                "resp_to_states:{ui_id}:{prop_name}"
            )))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(5.0))
            .w_full()
            .h(px(28.0))
            .rounded(px(8.0))
            .bg(theme.control_fill)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_commit(convert_ops.clone(), window, cx);
                if let Some(sname) = target_state.clone() {
                    if let Some(cond) = target_cond {
                        on_arm(nid_sel.clone(), sname, cond, true, window, cx);
                    } else {
                        on_select(nid_sel.clone(), Some(sname), window, cx);
                    }
                }
            })
            .child("状態タブで編集"),
    );
    col.into_any_element()
}

pub(super) const DEFAULT_FIXED_SIZE: i64 = 100;

pub(super) fn size_mode_index(effective: &ResolvedPropValue, is_set_or_live: bool) -> usize {
    match effective {
        ResolvedPropValue::Keyword { value }
            if value
                .trim()
                .trim_start_matches(':')
                .eq_ignore_ascii_case("fill") =>
        {
            1
        }
        ResolvedPropValue::Number { .. } | ResolvedPropValue::Percent { .. } if is_set_or_live => 2,
        _ => 0,
    }
}

pub(super) fn size_unit_is_percent(effective: &ResolvedPropValue) -> bool {
    matches!(effective, ResolvedPropValue::Percent { .. })
}

pub(super) fn size_unit_ops(
    node_id: &str,
    prop_name: &str,
    to_percent: bool,
    effective: &ResolvedPropValue,
) -> Vec<RewriteOp> {
    if size_unit_is_percent(effective) == to_percent {
        return Vec::new();
    }
    let current = match effective {
        ResolvedPropValue::Number { value } | ResolvedPropValue::Percent { value } => *value,
        _ => {
            if to_percent {
                50.0
            } else {
                DEFAULT_FIXED_SIZE as f64
            }
        }
    };
    let value = if to_percent {
        LiteralValue::Percent(current.clamp(0.0, 100.0))
    } else {
        let clamped = current.clamp(0.0, 1200.0);
        if (clamped - clamped.round()).abs() < 1e-6 {
            LiteralValue::Int(clamped.round() as i64)
        } else {
            LiteralValue::Float(clamped)
        }
    };
    vec![RewriteOp::SetNodePropLiteral {
        node_id: node_id.to_string(),
        prop: prop_name.to_string(),
        value,
    }]
}

pub(super) fn size_mode_ops(
    node_id: &str,
    prop_name: &str,
    target_mode: usize,
    has_source_prop: bool,
    is_set_or_live: bool,
    effective: &ResolvedPropValue,
) -> Vec<RewriteOp> {
    let current_mode = size_mode_index(effective, is_set_or_live);
    if target_mode == current_mode {
        return Vec::new();
    }
    match target_mode {
        0 => {
            if has_source_prop {
                vec![RewriteOp::RemoveNodeProp {
                    node_id: node_id.to_string(),
                    prop: prop_name.to_string(),
                }]
            } else {
                Vec::new()
            }
        }
        1 => vec![RewriteOp::SetNodePropLiteral {
            node_id: node_id.to_string(),
            prop: prop_name.to_string(),
            value: LiteralValue::Keyword("fill".to_string()),
        }],
        2 => vec![RewriteOp::SetNodePropLiteral {
            node_id: node_id.to_string(),
            prop: prop_name.to_string(),
            value: LiteralValue::Int(DEFAULT_FIXED_SIZE),
        }],
        _ => Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_size_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    has_source_prop: bool,
    tokens: &TokensSnapshot,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node);
    let mode = size_mode_index(effective, is_set_or_live);
    let seg_w = ((card_inner_w - 5.0) / 3.0).max(1.0);
    let font_size = ((seg_w - 4.0) / 8.0).clamp(8.0, 10.5);
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = edit_id.to_string();
    let pname = prop_name.to_string();
    let effective_for_cb = effective.clone();
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();
    let auto_label = if prop_name == "height"
        && node.props.iter().any(|p| p.name == "aspect-ratio")
    {
        "比率に合わせる"
    } else {
        "中身に合わせる"
    };
    col = col.child(widgets::segmented_control(
        "size_mode",
        &format!("size_mode:{}:{}", node.id, prop_name),
        &[auto_label, "親要素に合わせる", "サイズ指定"],
        mode,
        card_inner_w,
        29.0,
        font_size,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            let ops = size_mode_ops(
                &nid,
                &pname,
                idx,
                has_source_prop,
                is_set_or_live,
                &effective_for_cb,
            );
            if !ops.is_empty() {
                on_commit(ops, window, cx);
            }
        },
    ));
    if mode == 2 {
        let is_percent = size_unit_is_percent(effective);
        let on_commit_unit = Rc::clone(&callbacks.on_commit_ops);
        let unit_nid = edit_id.to_string();
        let unit_pname = prop_name.to_string();
        let unit_effective = effective.clone();
        col = col.child(widgets::segmented_control(
            "size_unit",
            &format!("size_unit:{}:{}", node.id, prop_name),
            &["ポイント", "割合"],
            usize::from(is_percent),
            card_inner_w,
            27.0,
            11.0,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let ops = size_unit_ops(&unit_nid, &unit_pname, idx == 1, &unit_effective);
                if !ops.is_empty() {
                    on_commit_unit(ops, window, cx);
                }
            },
        ));
        col = col.child(render_numeric_editor(
            node,
            prop_name,
            effective,
            true,
            tokens,
            None,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ));
    }
    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_icon_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let key = format!("{ui_id}:{prop_name}");
    let current = match effective {
        ResolvedPropValue::Icon { name } => refinel_core::canonical_icon_name(name)
            .unwrap_or(name.as_str())
            .to_string(),
        ResolvedPropValue::Keyword { value } if !value.trim().is_empty() => {
            refinel_core::canonical_icon_name(value)
                .unwrap_or(value.trim())
                .to_string()
        }
        _ => String::new(),
    };
    let is_open = ui_state.icon_menu_open_key.as_deref() == Some(key.as_str());

    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();

    // Single searchable field: clicking it opens the list and focuses the same text input.
    let on_open = Rc::clone(&callbacks.on_toggle_icon_menu);
    let key_for_open = key.clone();
    let mut field = div()
        .id(SharedString::from(format!("icon_search_field:{key}")))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .w_full()
        .h(px(34.0))
        .px(px(9.0))
        .rounded(px(9.0))
        .bg(theme.recessed_fill)
        .when(!is_open, |el| {
            el.capture_any_mouse_down(move |_, window, cx| {
                cx.stop_propagation();
                on_open(key_for_open.clone(), window, cx);
            })
        });
    if current.is_empty() {
        field = field.child(lucide_icon(Icon::Search, 14.0, theme.text_tertiary));
    } else {
        field = field.child(catalog_icon(&current, 18.0, theme.text_primary));
    }
    field = field.child(
        div()
            .flex_1()
            .min_w_0()
            .child(inputs.icon_search_input.clone()),
    );
    col = col.child(field);

    if is_open {
        let query = inputs.icon_search_query;
        let matches_owned: Vec<&'static str> = refinel_core::search_icons(query);
        let match_count = matches_owned.len();
        let cell = 36.0_f32;
        let gap = 8.0_f32;
        let row_step = cell + gap;
        let list_pad = 8.0_f32;
        let available_w = (card_inner_w - list_pad * 2.0).max(120.0);
        let per_row = (((available_w + gap) / row_step).floor() as usize).max(3);
        let row_w = per_row as f32 * cell + (per_row.saturating_sub(1) as f32) * gap;
        let total_rows = match_count.div_ceil(per_row);
        let viewport_h = 232.0_f32;
        let scroll_y = (-f32::from(ui_state.icon_drawer_scroll.offset().y)).max(0.0);
        let start_row = ((scroll_y / row_step).floor() as usize).saturating_sub(1);
        let visible_rows = ((viewport_h / row_step).ceil() as usize) + 2;
        let end_row = (start_row + visible_rows).min(total_rows);

        let mut list = div()
            .id(SharedString::from(format!("icon_drawer:{key}")))
            .flex()
            .flex_col()
            .items_center()
            .flex_shrink_0()
            .w_full()
            .max_h(px(viewport_h))
            .p(px(list_pad))
            .rounded(px(10.0))
            .bg(theme.recessed_fill)
            .overflow_y_scroll()
            .track_scroll(&ui_state.icon_drawer_scroll)
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

        if match_count == 0 {
            list = list.child(
                div()
                    .w_full()
                    .py(px(12.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .text_color(theme.text_tertiary)
                    .child("一致するアイコンなし"),
            );
        } else {
            if start_row > 0 {
                list = list.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .h(px(start_row as f32 * row_step)),
                );
            }
            for row_idx in start_row..end_row {
                let mut row_el = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_shrink_0()
                    .gap(px(gap))
                    .w(px(row_w))
                    .h(px(cell))
                    .mb(px(gap));
                let row_start = row_idx * per_row;
                let row_end = (row_start + per_row).min(match_count);
                for name in matches_owned[row_start..row_end].iter().copied() {
                    let selected = current.eq_ignore_ascii_case(name);
                    let on_pick = Rc::clone(&callbacks.on_pick_icon);
                    let nid = edit_id.to_string();
                    let pname = prop_name.to_string();
                    let icon_name = name.to_string();
                    let icon_name_for_closure = icon_name.clone();
                    let k_close = key.clone();
                    let base_fill = if selected {
                        theme.accent
                    } else {
                        theme.control_fill
                    };
                    let fg = if selected {
                        theme.on_accent
                    } else {
                        theme.text_primary
                    };
                    let mut cell_el = div()
                        .id(SharedString::from(format!("icon_pick:{key}:{name}")))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .w(px(cell))
                        .h(px(cell))
                        .rounded(px(9.0))
                        .bg(base_fill)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_pick(
                                nid.clone(),
                                pname.clone(),
                                icon_name_for_closure.clone(),
                                k_close.clone(),
                                window,
                                cx,
                            );
                        })
                        .child(catalog_icon(icon_name.as_str(), 18.0, fg));
                    if selected {
                        cell_el = cell_el.shadow(theme.pill_shadows());
                    }
                    row_el = row_el.child(cell_el);
                }
                list = list.child(row_el);
            }
            if end_row < total_rows {
                list = list.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .h(px((total_rows - end_row) as f32 * row_step)),
                );
            }
        }
        col = col.child(list);
    }

    // Quick curated strip remains visible while closed so choosing a common icon is one click.
    if !is_open && is_set_or_live {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let pname = prop_name.to_string();
        col = col.child(widgets::pill_button(
            format!("icon_clear:{key}"),
            "アイコンを外す",
            Some(Icon::CloseX),
            false,
            true,
            true,
            None,
            24.0,
            10.5,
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

    col.into_any_element()
}


pub(super) fn render_expression_editor(
    prop_name: &str,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
) -> AnyElement {
    if let Some(preview_row) =
        render_dynamic_value_preview(prop_name, effective, theme, preview_is_dark, fonts)
    {
        preview_row
    } else {
        let (left_label, right_label) = match effective {
            ResolvedPropValue::Action { .. } => ("状態", "設定済み"),
            _ => ("現在の表示", "連動中"),
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .bg(theme.recessed_fill)
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.text_secondary)
                    .child(left_label),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.text_tertiary)
                    .child(right_label),
            )
            .into_any_element()
    }
}

pub(super) fn render_dynamic_value_preview(
    prop_name: &str,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
) -> Option<AnyElement> {
    let value_el: AnyElement = match effective {
        ResolvedPropValue::Action { .. } | ResolvedPropValue::StateBind { .. } => return None,
        ResolvedPropValue::String { value } => {
            if value.trim().is_empty() {
                return None;
            }
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_end()
                .overflow_hidden()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(value.clone()),
                )
                .into_any_element()
        }
        ResolvedPropValue::Number { value } => {
            let formatted = match prop_name {
                "columns" => format!("{} 列", format_number(*value)),
                "aspect-ratio" => format_aspect_ratio_display(*value),
                "duration" | "delay" => format!("{} ms", format_number(*value)),
                "shadow" => format!("{}%", format_number(*value)),
                _ => format!("{} pt", format_number(*value)),
            };
            div()
                .font_family(fonts.mono())
                .text_size(px(11.5))
                .text_color(theme.text_primary)
                .whitespace_nowrap()
                .child(formatted)
                .into_any_element()
        }
        ResolvedPropValue::Percent { value } => div()
            .font_family(fonts.mono())
            .text_size(px(11.5))
            .text_color(theme.text_primary)
            .whitespace_nowrap()
            .child(format!("{}%", format_number(*value)))
            .into_any_element(),
        ResolvedPropValue::Bool { value } => div()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .child(if *value { "オン" } else { "オフ" })
            .into_any_element(),
        ResolvedPropValue::Color { light, dark } => {
            let hex = if preview_is_dark { dark } else { light };
            let swatch = theme::parse_hex_hsla(hex).unwrap_or(theme.accent);
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .child(
                    div()
                        .font_family(fonts.mono())
                        .text_size(px(11.5))
                        .text_color(theme.text_badge)
                        .child(hex.clone()),
                )
                .child(
                    div()
                        .w(px(15.0))
                        .h(px(15.0))
                        .rounded_full()
                        .bg(swatch)
                        .shadow(theme.knob_shadows()),
                )
                .into_any_element()
        }
        ResolvedPropValue::Keyword { value } => div()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .child(keyword_display_label(fonts::normalize_keyword(value)).to_string())
            .into_any_element(),
        ResolvedPropValue::Icon { name } => {
            catalog_icon(name, 14.0, theme.text_primary).into_any_element()
        }
        ResolvedPropValue::Asset { name, .. } => div()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .child(name.clone())
            .into_any_element(),
        ResolvedPropValue::LinearGradient { angle, stops } => {
            let first = stops.first();
            let last = stops.last();
            let c0 = first
                .and_then(|s| theme::parse_hex_hsla(if preview_is_dark { &s.dark } else { &s.light }))
                .unwrap_or(theme.accent);
            let c1 = last
                .and_then(|s| theme::parse_hex_hsla(if preview_is_dark { &s.dark } else { &s.light }))
                .unwrap_or(c0);
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .font_family(fonts.mono())
                        .text_size(px(11.5))
                        .text_color(theme.text_badge)
                        .child(format!("{}°", format_number(*angle))),
                )
                .child(
                    div()
                        .w(px(52.0))
                        .h(px(15.0))
                        .rounded(px(5.0))
                        .bg(gpui::linear_gradient(
                            90.0,
                            gpui::linear_color_stop(c0, 0.0),
                            gpui::linear_color_stop(c1, 1.0),
                        ))
                        .shadow(theme.knob_shadows()),
                )
                .into_any_element()
        }
        ResolvedPropValue::StringList { values } => div()
            .text_size(px(11.5))
            .text_color(theme.text_primary)
            .child(values.join(", "))
            .into_any_element(),
    };

    Some(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .w_full()
            .h(px(24.0))
            .px(px(2.0))
            .overflow_hidden()
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.text_secondary)
                    .whitespace_nowrap()
                    .flex_shrink_0()
                    .child("現在の表示"),
            )
            .child(value_el)
            .into_any_element(),
    )
}

pub(super) fn render_src_editor(
    node: &RenderNode,
    effective: &ResolvedPropValue,
    tokens: &TokensSnapshot,
    theme: &ResolvedTheme,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let active_asset = match effective {
        ResolvedPropValue::Asset { name, .. } => Some(name.as_str()),
        _ => None,
    };
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();
    if !tokens.assets.is_empty() {
        let mut strip = div().flex().flex_row().flex_wrap().gap(px(6.0)).w_full();
        let edit_id = editable_node_id(node).to_string();
        for asset in &tokens.assets {
            let selected = active_asset == Some(asset.name.as_str());
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.clone();
            let aname = asset.name.clone();
            let pill = div()
                .id(SharedString::from(format!("asset_pick:{}:{}", node.id, asset.name)))
                .px(px(9.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .bg(if selected {
                    theme.accent
                } else {
                    theme.recessed_fill
                })
                .text_size(px(11.5))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if selected {
                    gpui::white()
                } else {
                    theme.text_primary
                })
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_commit(
                        vec![RewriteOp::SetNodePropAsset {
                            node_id: nid.clone(),
                            prop: "src".to_string(),
                            asset_ref: format!(":asset/{aname}"),
                        }],
                        window,
                        cx,
                    );
                })
                .child(asset.name.clone());
            strip = strip.child(pill);
        }
        col = col.child(strip);
    }
    col = col.child(render_literal_string_editor(&node.id, "src", theme, inputs));
    col.into_any_element()
}

pub(super) fn render_literal_string_editor(
    node_id: &str,
    prop_name: &str,
    theme: &ResolvedTheme,
    inputs: &InspectorInputs<'_>,
) -> AnyElement {
    let key = format!("str:{node_id}:{prop_name}");
    let mut box_el = div()
        .w_full()
        .h(px(28.0))
        .rounded(px(8.0))
        .bg(theme.recessed_fill)
        .flex()
        .items_center();
    if let Some(entity) = inputs.entities.get(&key) {
        box_el = box_el.child(entity.clone());
    }
    box_el.into_any_element()
}

pub(super) fn render_keyword_pills(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    options: &[&str],
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let current = match effective {
        ResolvedPropValue::Keyword { value } => fonts::normalize_keyword(value).to_string(),
        _ => options.first().copied().unwrap_or("center").to_string(),
    };
    let mut wrap = div().flex().flex_row().flex_wrap().gap(px(5.0)).w_full();
    for &opt in options {
        let is_sel = is_set_or_live && opt.eq_ignore_ascii_case(&current);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let pname = prop_name.to_string();
        let opt_s = opt.to_string();
        wrap = wrap.child(widgets::pill_button(
            format!("kw:{ui_id}:{prop_name}:{opt}"),
            keyword_display_label(opt).to_string(),
            None,
            is_sel,
            true,
            false,
            None,
            26.0,
            11.5,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: pname.clone(),
                        value: LiteralValue::Keyword(opt_s.clone()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }
    wrap.into_any_element()
}

pub(super) fn render_wrap_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let current = match TextWrap::from_resolved(Some(effective)) {
        TextWrap::Wrap => 0,
        TextWrap::NoWrap => 1,
        TextWrap::Ellipsis => 2,
    };
    let font_size = (((card_inner_w - 6.0) / 3.0 - 6.0) / 6.0).clamp(9.5, 11.5);
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = editable_node_id(node).to_string();
    let pname = prop_name.to_string();
    widgets::segmented_control(
        "wrap_mode",
        &format!("wrap_mode:{}:{}", node.id, prop_name),
        &["折り返す", "折り返さない", "省略"],
        current,
        card_inner_w,
        29.0,
        font_size,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            let keyword = match idx {
                1 => "nowrap",
                2 => "ellipsis",
                _ => "wrap",
            };
            on_commit(
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: nid.clone(),
                    prop: pname.clone(),
                    value: LiteralValue::Keyword(keyword.to_string()),
                }],
                window,
                cx,
            );
        },
    )
    .into_any_element()
}

pub(super) fn render_align_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let current = match effective {
        ResolvedPropValue::Keyword { value } => fonts::normalize_keyword(value).to_string(),
        _ if node.kind == "hstack" => "leading".to_string(),
        _ => "top-leading".to_string(),
    };
    let anchor = AlignAnchor::from_keyword(Some(current.as_str()));
    let edit_id = editable_node_id(node).to_string();
    let label_w = 24.0;
    let gap = 8.0;
    let control_w = (card_inner_w - label_w - gap).max(80.0);

    let make_axis_row = |label: &'static str, control: AnyElement| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(gap))
            .w_full()
            .child(
                div()
                    .w(px(label_w))
                    .flex_shrink_0()
                    .text_size(px(11.5))
                    .text_color(theme.text_secondary)
                    .child(label),
            )
            .child(control)
    };

    let on_commit_h = Rc::clone(&callbacks.on_commit_ops);
    let nid_h = edit_id.clone();
    let pname_h = prop_name.to_string();
    let current_for_h = current.clone();
    let horizontal_control = widgets::segmented_control(
        "align_h",
        &format!("align_h:{}:{}", node.id, prop_name),
        &["左揃え", "中央", "右揃え"],
        axis_align_index(anchor.horizontal),
        control_w,
        29.0,
        11.5,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            let horizontal = match idx {
                0 => AxisAlign::Start,
                2 => AxisAlign::End,
                _ => AxisAlign::Center,
            };
            let keyword =
                align_axis_keyword(Some(current_for_h.as_str()), Some(horizontal), None);
            on_commit_h(
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: nid_h.clone(),
                    prop: pname_h.clone(),
                    value: LiteralValue::Keyword(keyword.to_string()),
                }],
                window,
                cx,
            );
        },
    )
    .into_any_element();

    let on_commit_v = Rc::clone(&callbacks.on_commit_ops);
    let nid_v = edit_id;
    let pname_v = prop_name.to_string();
    let current_for_v = current;
    let vertical_control = widgets::segmented_control(
        "align_v",
        &format!("align_v:{}:{}", node.id, prop_name),
        &["上揃え", "中央", "下揃え"],
        axis_align_index(anchor.vertical),
        control_w,
        29.0,
        11.5,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            let vertical = match idx {
                0 => AxisAlign::Start,
                2 => AxisAlign::End,
                _ => AxisAlign::Center,
            };
            let keyword =
                align_axis_keyword(Some(current_for_v.as_str()), None, Some(vertical));
            on_commit_v(
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: nid_v.clone(),
                    prop: pname_v.clone(),
                    value: LiteralValue::Keyword(keyword.to_string()),
                }],
                window,
                cx,
            );
        },
    )
    .into_any_element();

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w_full()
        .child(make_axis_row("左右", horizontal_control))
        .child(make_axis_row("上下", vertical_control))
        .into_any_element()
}

pub(super) fn axis_align_index(align: AxisAlign) -> usize {
    match align {
        AxisAlign::Start => 0,
        AxisAlign::Center => 1,
        AxisAlign::End => 2,
    }
}

pub(super) fn align_axis_keyword(
    current_keyword: Option<&str>,
    horizontal: Option<AxisAlign>,
    vertical: Option<AxisAlign>,
) -> &'static str {
    let mut anchor = AlignAnchor::from_keyword(current_keyword);
    if let Some(horizontal) = horizontal {
        anchor.horizontal = horizontal;
    }
    if let Some(vertical) = vertical {
        anchor.vertical = vertical;
    }
    anchor.keyword()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_token_picker_strip(
    node: &RenderNode,
    prop_name: &str,
    category: TokenCategory,
    active_token: Option<&str>,
    tokens: &TokensSnapshot,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let mut row = div()
        .id(SharedString::from(format!("tok_strip:{ui_id}:{prop_name}")))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(5.0))
        .w_full();

    match category {
        TokenCategory::Color => {
            for tok in &tokens.colors {
                let is_cur = active_token == Some(tok.name.as_str());
                let hex = if preview_is_dark { &tok.dark } else { &tok.light };
                let swatch = theme::parse_hex_hsla(hex).unwrap_or(theme.text_secondary);
                let fill = if is_cur {
                    theme.accent
                } else {
                    theme.control_fill
                };
                let fg = if is_cur {
                    theme.on_accent
                } else {
                    theme.text_primary
                };
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                let tref = format!(":color/{}", tok.name);

                row = row.child(
                    div()
                        .id(SharedString::from(format!(
                            "ctok:{ui_id}:{prop_name}:{}",
                            tok.name
                        )))
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_shrink_0()
                        .gap(px(6.0))
                        .h(px(23.0))
                        .px(px(9.0))
                        .rounded_full()
                        .bg(fill)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_commit(
                                vec![RewriteOp::SetNodePropToken {
                                    node_id: nid.clone(),
                                    prop: pname.clone(),
                                    token_ref: tref.clone(),
                                }],
                                window,
                                cx,
                            );
                        })
                        .child(
                            div()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded_full()
                                .bg(swatch)
                                .shadow(theme.pill_shadows()),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(fg)
                                .whitespace_nowrap()
                                .child(tok.name.clone()),
                        ),
                );
            }
        }
        TokenCategory::Space => {
            for tok in &tokens.spaces {
                let is_cur = active_token == Some(tok.name.as_str());
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                let tref = format!(":space/{}", tok.name);
                row = row.child(widgets::pill_button(
                    format!("stok:{ui_id}:{prop_name}:{}", tok.name),
                    format!("{} {}", tok.name, tok.value.round() as i64),
                    None,
                    is_cur,
                    true,
                    true,
                    None,
                    23.0,
                    11.0,
                    theme,
                    move |window, cx| {
                        on_commit(
                            vec![RewriteOp::SetNodePropToken {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                token_ref: tref.clone(),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }
        }
        TokenCategory::Radius => {
            for tok in &tokens.radii {
                let is_cur = active_token == Some(tok.name.as_str());
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                let tref = format!(":radius/{}", tok.name);
                row = row.child(widgets::pill_button(
                    format!("rtok:{ui_id}:{prop_name}:{}", tok.name),
                    format!("{} {}", tok.name, tok.value.round() as i64),
                    None,
                    is_cur,
                    true,
                    true,
                    None,
                    23.0,
                    11.0,
                    theme,
                    move |window, cx| {
                        on_commit(
                            vec![RewriteOp::SetNodePropToken {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                token_ref: tref.clone(),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }
        }
    }

    row.into_any_element()
}

