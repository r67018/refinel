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
        "bg" if matches!(
            effective,
            ResolvedPropValue::LinearGradient { .. } | ResolvedPropValue::RadialGradient { .. }
        ) =>
        {
            let bg_prop = node.props.iter().find(|p| p.name == "bg");
            render_gradient_editor(
                node,
                bg_prop,
                effective,
                tokens,
                ui_state,
                theme,
                preview_is_dark,
                fonts,
                motion,
                card_inner_w,
                callbacks,
            )
        }
        "bg" | "color" | "border-color" | "accent" | "shadow-color" => render_literal_color_editor(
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
        "layout-direction" => render_layout_direction_editor(
            node,
            effective,
            theme,
            motion,
            card_inner_w,
            callbacks,
        ),
        "border-style" => render_border_style_control(
            node,
            effective,
            theme,
            motion,
            card_inner_w,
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
        "size" | "padding" | "padding-x" | "padding-y" | "padding-top" | "padding-right"
        | "padding-bottom" | "padding-left" | "margin" | "margin-x" | "margin-y" | "margin-top"
        | "margin-right" | "margin-bottom" | "margin-left" | "z-index" | "gap" | "column-gap"
        | "row-gap" | "columns" | "radius" | "radius-top" | "radius-bottom"
        | "radius-top-left" | "radius-top-right" | "radius-bottom-right" | "radius-bottom-left"
        | "shadow" | "shadow-x" | "shadow-y" | "shadow-blur" | "flex" | "border"
        | "border-top" | "border-right" | "border-bottom" | "border-left"
        | "thickness" | "rows" | "step" | "opacity" | "scale" | "rotate" | "backdrop-blur"
        | "blur" | "line-height" | "letter-spacing" | "max-lines" => {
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
        "align"
            if matches!(
                node.kind.as_str(),
                "vstack" | "hstack" | "zstack" | "box" | "grid" | "sheet" | "dialog"
            ) =>
        {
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
            | ResolvedPropValue::RadialGradient { .. }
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
    let current = match effective {
        ResolvedPropValue::Number { value } | ResolvedPropValue::Percent { value } => *value,
        _ => 0.0,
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
        let placeholder_text = match prop_name {
            "shadow" | "shadow-x" => "0",
            "shadow-y" => "4",
            "shadow-blur" => "12",
            _ => "自動",
        };
        num_box = num_box.child(
            div()
                .text_size(px(11.0))
                .text_color(theme.text_tertiary)
                .child(placeholder_text),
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
    if !is_auto || matches!(prop_name, "shadow" | "shadow-x" | "shadow-y" | "shadow-blur") {
        let unit = if matches!(prop_name, "duration" | "delay") {
            "ms"
        } else if prop_name == "rotate" {
            "°"
        } else if prop_name == "scale" {
            "×"
        } else if prop_name == "max-lines" {
            "行"
        } else if prop_name == "opacity" && !is_percent_dimension {
            ""
        } else if prop_name == "shadow" || is_percent_dimension {
            "%"
        } else if prop_name == "columns" {
            "列"
        } else if matches!(prop_name, "aspect-ratio" | "z-index" | "flex") {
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

/// 4-sided padding property names in clockwise order (top, right, bottom, left).
pub const PADDING_EDGE_PROPS: [&str; 4] = [
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
];

/// 4-sided margin property names in clockwise order (top, right, bottom, left).
pub const MARGIN_EDGE_PROPS: [&str; 4] = [
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
];

pub(super) fn spacing_edge_props(prefix: &str) -> ([&'static str; 4], &'static str, &'static str) {
    if prefix == "margin" {
        (MARGIN_EDGE_PROPS, "margin-x", "margin-y")
    } else {
        (PADDING_EDGE_PROPS, "padding-x", "padding-y")
    }
}

pub(super) fn spacing_family_props(prefix: &str) -> [&'static str; 7] {
    if prefix == "margin" {
        [
            "margin",
            "margin-x",
            "margin-y",
            "margin-top",
            "margin-right",
            "margin-bottom",
            "margin-left",
        ]
    } else {
        [
            "padding",
            "padding-x",
            "padding-y",
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ]
    }
}

/// Returns `true` when any axis or per-side prop for `prefix` (`"padding"` or `"margin"`)
/// is set on the node or active as a live override.
pub fn is_per_side_spacing(
    client: &StudioClientState,
    node: &RenderNode,
    prefix: &str,
) -> bool {
    let (sides, axis_x, axis_y) = spacing_edge_props(prefix);
    let keys = [sides[0], sides[1], sides[2], sides[3], axis_x, axis_y];
    keys.iter().any(|name| {
        node.props.iter().any(|p| p.name == *name)
            || live_override_value(client, node, name).is_some()
    })
}

fn spacing_number_for_prop(
    client: &StudioClientState,
    node: &RenderNode,
    prop_name: &str,
) -> Option<f64> {
    if let Some(live) = live_override_value(client, node, prop_name) {
        return match live {
            ResolvedPropValue::Number { value } => Some(value.max(0.0)),
            _ => None,
        };
    }
    let prop = node.props.iter().find(|p| p.name == prop_name)?;
    match client.effective_value_for_node(node, prop) {
        ResolvedPropValue::Number { value } => Some(value.max(0.0)),
        _ => None,
    }
}

/// Resolves `[top, right, bottom, left]` spacing values using Refinel precedence:
/// specific side > axis (`-x`/`-y`) > uniform (`padding`/`margin`) > `0`.
pub fn resolve_spacing_side_values(
    client: &StudioClientState,
    node: &RenderNode,
    prefix: &str,
) -> [f64; 4] {
    let (sides, axis_x, axis_y) = spacing_edge_props(prefix);
    let base = spacing_number_for_prop(client, node, prefix);
    let x = spacing_number_for_prop(client, node, axis_x)
        .or(base)
        .unwrap_or(0.0);
    let y = spacing_number_for_prop(client, node, axis_y)
        .or(base)
        .unwrap_or(0.0);
    [
        spacing_number_for_prop(client, node, sides[0]).unwrap_or(y),
        spacing_number_for_prop(client, node, sides[1]).unwrap_or(x),
        spacing_number_for_prop(client, node, sides[2]).unwrap_or(y),
        spacing_number_for_prop(client, node, sides[3]).unwrap_or(x),
    ]
}

fn space_token_name_for_prop(node: &RenderNode, prop_name: &str) -> Option<String> {
    node.props
        .iter()
        .find(|p| p.name == prop_name)
        .and_then(|p| match &p.provenance {
            PropProvenance::Token {
                category,
                token_name,
                ..
            } if category == "space" => Some(token_name.clone()),
            _ => None,
        })
}

/// Builds atomic rewrite ops to switch a spacing card between uniform (`すべて`) and 4-sided (`各辺`).
pub fn spacing_mode_switch_ops(
    node: &RenderNode,
    edit_id: &str,
    prefix: &str,
    to_per_side: bool,
    client: &StudioClientState,
) -> Vec<RewriteOp> {
    let (sides, axis_x, axis_y) = spacing_edge_props(prefix);
    let has_local = |name: &str| {
        node.props
            .iter()
            .any(|p| p.name == name && !prop_is_inherited_style(p))
    };
    let resolved = resolve_spacing_side_values(client, node, prefix);
    let mut ops = Vec::new();
    if to_per_side {
        for name in [prefix, axis_x, axis_y] {
            if has_local(name) {
                ops.push(RewriteOp::RemoveNodeProp {
                    node_id: edit_id.to_string(),
                    prop: name.to_string(),
                });
            }
        }
        let uniform_tok = space_token_name_for_prop(node, prefix);
        let x_tok = space_token_name_for_prop(node, axis_x);
        let y_tok = space_token_name_for_prop(node, axis_y);
        for (idx, side) in sides.into_iter().enumerate() {
            let axis_tok = if idx == 0 || idx == 2 { &y_tok } else { &x_tok };
            let tok = space_token_name_for_prop(node, side)
                .or_else(|| axis_tok.clone())
                .or_else(|| uniform_tok.clone());
            if let Some(tok_name) = tok {
                ops.push(RewriteOp::SetNodePropToken {
                    node_id: edit_id.to_string(),
                    prop: side.to_string(),
                    token_ref: format!(":space/{tok_name}"),
                });
            } else {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: edit_id.to_string(),
                    prop: side.to_string(),
                    value: number_to_literal(side, resolved[idx]),
                });
            }
        }
    } else {
        for name in [sides[0], sides[1], sides[2], sides[3], axis_x, axis_y] {
            if has_local(name) {
                ops.push(RewriteOp::RemoveNodeProp {
                    node_id: edit_id.to_string(),
                    prop: name.to_string(),
                });
            }
        }
        let representative_tok = sides
            .iter()
            .find_map(|s| space_token_name_for_prop(node, s))
            .or_else(|| space_token_name_for_prop(node, axis_y))
            .or_else(|| space_token_name_for_prop(node, axis_x));
        if let Some(tok_name) = representative_tok {
            ops.push(RewriteOp::SetNodePropToken {
                node_id: edit_id.to_string(),
                prop: prefix.to_string(),
                token_ref: format!(":space/{tok_name}"),
            });
        } else {
            let seed = resolved
                .iter()
                .copied()
                .find(|v| *v > 0.0)
                .unwrap_or(resolved[0]);
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: edit_id.to_string(),
                prop: prefix.to_string(),
                value: number_to_literal(prefix, seed),
            });
        }
    }
    ops
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_spacing_edges_editor(
    node: &RenderNode,
    uniform_slot: &PropertySlot,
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
    let prefix = uniform_slot.name.as_str();
    let edit_id = editable_node_id(node).to_string();
    let is_split = is_per_side_spacing(client, node, prefix);
    let switch_to_split_ops = spacing_mode_switch_ops(node, &edit_id, prefix, true, client);
    let switch_to_uniform_ops = spacing_mode_switch_ops(node, &edit_id, prefix, false, client);
    let on_commit = Rc::clone(&callbacks.on_commit_ops);

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(9.0))
        .w_full()
        .child(widgets::segmented_control(
            "spacing_mode",
            &format!("spacing_mode:{}:{prefix}", node.id),
            &["すべて", "各辺"],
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
                let ops = if want_split {
                    switch_to_split_ops.clone()
                } else {
                    switch_to_uniform_ops.clone()
                };
                if !ops.is_empty() {
                    on_commit(ops, window, cx);
                }
            },
        ));

    if !is_split {
        let active_token = match uniform_slot.prop.as_ref().map(|p| &p.provenance) {
            Some(PropProvenance::Token {
                category,
                token_name,
                ..
            }) if category == "space" => Some(token_name.as_str()),
            _ => None,
        };
        let effective = effective_slot_value(client, node, uniform_slot, preview_is_dark);
        let is_set_or_live =
            uniform_slot.prop.is_some() || live_override_value(client, node, prefix).is_some();
        col = col.child(render_numeric_editor(
            node,
            prefix,
            &effective,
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
        return col.into_any_element();
    }

    let (sides, _, _) = spacing_edge_props(prefix);
    let resolved = resolve_spacing_side_values(client, node, prefix);
    let side_labels = ["上", "右", "下", "左"];
    let states_ref = client
        .selected_node()
        .map(|n| n.states.as_slice())
        .unwrap_or(&[]);
    let label_w = 18.0_f32;
    let num_box_w = 60.0_f32;
    let row_gap = 6.0_f32;
    let slider_w = (card_inner_w - label_w - num_box_w - row_gap * 2.0).max(64.0);

    let mut rows = div().flex().flex_col().gap(px(6.0)).w_full();
    for idx in 0..4 {
        let side_prop = sides[idx];
        let side_label = side_labels[idx];
        let existing = node.props.iter().find(|p| p.name == side_prop);
        if let Some(PropProvenance::Expression { source }) = existing.map(|p| &p.provenance) {
            let eff = existing
                .map(|p| client.effective_value_for_node(node, p))
                .unwrap_or(ResolvedPropValue::Number {
                    value: resolved[idx],
                });
            let expr_el = if let Some(rule) = ResponsiveNumericRule::parse(source) {
                render_responsive_expression_bridge(
                    node,
                    side_prop,
                    &rule,
                    &eff,
                    states_ref,
                    theme,
                    preview_is_dark,
                    fonts,
                    callbacks,
                )
            } else {
                render_expression_editor(side_prop, &eff, theme, preview_is_dark, fonts)
            };
            rows = rows.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .w_full()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .child(side_label),
                    )
                    .child(expr_el),
            );
            continue;
        }

        let current = resolved[idx];
        let (min_v, max_v) = slider_range(side_prop);
        let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
        let target = SliderTarget::NodeNumber {
            node_id: edit_id.clone(),
            prop: side_prop.to_string(),
            min: min_v,
            max: max_v,
            percent: false,
        };
        let input_key = format!("num:{}:{side_prop}", node.id);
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
            num_box = num_box.child(div().flex_1().min_w_0().child(entity.clone()));
        } else {
            num_box = num_box.child(
                div()
                    .font_family(fonts.mono())
                    .text_size(px(11.5))
                    .text_color(theme.text_primary)
                    .child(format_number(current)),
            );
        }
        num_box = num_box.child(
            div()
                .text_size(px(10.5))
                .text_color(theme.text_secondary)
                .child("pt"),
        );

        rows = rows.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(row_gap))
                .w_full()
                .min_h(px(26.0))
                .child(
                    div()
                        .w(px(label_w))
                        .flex_shrink_0()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .whitespace_nowrap()
                        .child(side_label),
                )
                .child(widgets::swiftui_slider(
                    format!("num_slider:{}:{side_prop}", node.id),
                    slider_w,
                    current.clamp(min_v, max_v),
                    min_v,
                    max_v,
                    None,
                    true,
                    theme,
                    move |ev, bounds, window, cx| {
                        on_drag(target.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(num_box),
        );
    }

    col.child(rows).into_any_element()
}

/// Builds the real-time rewrite op for toggling a boolean typography property (`italic`, `tabular-nums`).
pub fn text_bool_toggle_ops(
    edit_id: &str,
    prop_name: &str,
    current_value: bool,
    is_inherited_style: bool,
) -> Vec<RewriteOp> {
    if !current_value {
        vec![RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: prop_name.to_string(),
            value: LiteralValue::Bool(true),
        }]
    } else if is_inherited_style {
        vec![RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: prop_name.to_string(),
            value: LiteralValue::Bool(false),
        }]
    } else {
        vec![RewriteOp::RemoveNodeProp {
            node_id: edit_id.to_string(),
            prop: prop_name.to_string(),
        }]
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_text_style_card(
    node: &RenderNode,
    italic_slot: &PropertySlot,
    tabular_slot: &PropertySlot,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    card_outer_w: f32,
    card_inner_w: f32,
    focused: bool,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let italic_eff = effective_slot_value(client, node, italic_slot, preview_is_dark);
    let tabular_eff = effective_slot_value(client, node, tabular_slot, preview_is_dark);
    let italic_on = matches!(italic_eff, ResolvedPropValue::Bool { value: true });
    let tabular_on = matches!(tabular_eff, ResolvedPropValue::Bool { value: true });
    let italic_inherited = italic_slot
        .prop
        .as_ref()
        .is_some_and(prop_is_inherited_style);
    let tabular_inherited = tabular_slot
        .prop
        .as_ref()
        .is_some_and(prop_is_inherited_style);
    let italic_local = italic_slot.prop.is_some() && !italic_inherited;
    let tabular_local = tabular_slot.prop.is_some() && !tabular_inherited;
    let any_local = italic_local || tabular_local;
    let any_active = italic_on || tabular_on || any_local;

    inspector_card(theme, card_outer_w, focused, |mut card| {
        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .w_full()
            .min_h(px(24.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(if any_active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if any_active {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .whitespace_nowrap()
                    .child("書体"),
            );
        if any_local {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.clone();
            header = header.child(widgets::icon_circle_button(
                format!("del:{}:text_style", node.id),
                Icon::RotateCcw,
                24.0,
                false,
                true,
                theme,
                move |window, cx| {
                    let mut ops = Vec::new();
                    if italic_local {
                        ops.push(RewriteOp::RemoveNodeProp {
                            node_id: nid.clone(),
                            prop: "italic".to_string(),
                        });
                    }
                    if tabular_local {
                        ops.push(RewriteOp::RemoveNodeProp {
                            node_id: nid.clone(),
                            prop: "tabular-nums".to_string(),
                        });
                    }
                    if !ops.is_empty() {
                        on_commit(ops, window, cx);
                    }
                },
            ));
        }

        let gap = 6.0_f32;
        let italic_ops = text_bool_toggle_ops(&edit_id, "italic", italic_on, italic_inherited);
        let tabular_ops =
            text_bool_toggle_ops(&edit_id, "tabular-nums", tabular_on, tabular_inherited);
        let on_commit_italic = Rc::clone(&callbacks.on_commit_ops);
        let on_commit_tabular = Rc::clone(&callbacks.on_commit_ops);

        let toggles = div()
            .flex()
            .flex_row()
            .gap(px(gap))
            .w_full()
            .child(widgets::pill_button(
                format!("text_toggle:{}:italic", node.id),
                "斜体",
                None,
                italic_on,
                true,
                false,
                Some(cell_inner_width(card_inner_w, 2, gap, 0)),
                28.0,
                11.5,
                theme,
                move |window, cx| {
                    on_commit_italic(italic_ops.clone(), window, cx);
                },
            ))
            .child(widgets::pill_button(
                format!("text_toggle:{}:tabular-nums", node.id),
                "等幅数字",
                None,
                tabular_on,
                true,
                false,
                Some(cell_inner_width(card_inner_w, 2, gap, 1)),
                28.0,
                11.5,
                theme,
                move |window, cx| {
                    on_commit_tabular(tabular_ops.clone(), window, cx);
                },
            ));

        card = card.child(header).child(toggles);
        card
    })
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
                "z-index" | "flex" => format_number(*value),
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
        ResolvedPropValue::RadialGradient { stops } => {
            let mut dots = div().flex().flex_row().items_center().gap(px(4.0));
            for stop in stops.iter().take(4) {
                let hex = if preview_is_dark { &stop.dark } else { &stop.light };
                let swatch = theme::parse_hex_hsla(hex).unwrap_or(theme.accent);
                dots = dots.child(
                    div()
                        .w(px(11.0))
                        .h(px(11.0))
                        .rounded_full()
                        .bg(swatch)
                        .shadow(theme.knob_shadows()),
                );
            }
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .px(px(8.0))
                .h(px(22.0))
                .rounded_full()
                .bg(theme.recessed_fill)
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child("放射グラデーション"),
                )
                .child(dots)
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
        .items_center()
        .gap(px(5.0))
        .w_full()
        .overflow_x_scroll();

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

pub const STRUCTURED_SHADOW_PROPS: [&str; 4] =
    ["shadow-color", "shadow-x", "shadow-y", "shadow-blur"];

/// Returns `true` when structured shadow controls (`shadow-color`, `shadow-x`, `shadow-y`,
/// `shadow-blur`) should be revealed inside the `shadow` card.
pub fn has_active_shadow(client: &StudioClientState, node: &RenderNode) -> bool {
    let shadow_val = live_override_value(client, node, "shadow").or_else(|| {
        node.props
            .iter()
            .find(|p| p.name == "shadow")
            .map(|p| client.effective_value_for_node(node, p))
    });
    if matches!(shadow_val, Some(ResolvedPropValue::Number { value }) if value > 0.0) {
        return true;
    }
    STRUCTURED_SHADOW_PROPS.iter().any(|prop| {
        node.props.iter().any(|p| p.name == *prop)
            || live_override_value(client, node, prop).is_some()
    })
}

/// Builds the real-time rewrite op for `:layout-direction` (`:ltr` / `:rtl`).
pub fn layout_direction_ops(node_id: &str, is_rtl: bool) -> Vec<RewriteOp> {
    vec![RewriteOp::SetNodePropLiteral {
        node_id: node_id.to_string(),
        prop: "layout-direction".to_string(),
        value: LiteralValue::Keyword(if is_rtl { "rtl" } else { "ltr" }.to_string()),
    }]
}

/// Builds the real-time rewrite op for `:border-style` (`:solid` / `:dashed` / `:dotted`).
pub fn border_style_ops(node_id: &str, style_kw: &str) -> Vec<RewriteOp> {
    let canonical = match style_kw.trim().trim_start_matches(':') {
        "dashed" => "dashed",
        "dotted" => "dotted",
        _ => "solid",
    };
    vec![RewriteOp::SetNodePropLiteral {
        node_id: node_id.to_string(),
        prop: "border-style".to_string(),
        value: LiteralValue::Keyword(canonical.to_string()),
    }]
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_layout_direction_editor(
    node: &RenderNode,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let is_rtl = match effective {
        ResolvedPropValue::Keyword { value } => {
            fonts::normalize_keyword(value).eq_ignore_ascii_case("rtl")
        }
        _ => false,
    };
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = editable_node_id(node).to_string();
    widgets::segmented_control(
        "layout_dir_seg",
        &format!("layout_dir:{}", node.id),
        &["左から右", "右から左"],
        usize::from(is_rtl),
        card_inner_w,
        28.0,
        11.5,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            on_commit(layout_direction_ops(&nid, idx == 1), window, cx);
        },
    )
    .into_any_element()
}

pub(super) fn render_border_style_control(
    node: &RenderNode,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let selected_idx = match effective {
        ResolvedPropValue::Keyword { value } => {
            match fonts::normalize_keyword(value).to_ascii_lowercase().as_str() {
                "dashed" => 1,
                "dotted" => 2,
                _ => 0,
            }
        }
        _ => 0,
    };
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = editable_node_id(node).to_string();
    widgets::segmented_control(
        "border_style_seg",
        &format!("border_style:{}", node.id),
        &["実線", "破線", "点線"],
        selected_idx,
        card_inner_w,
        27.0,
        11.5,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            let kw = match idx {
                1 => "dashed",
                2 => "dotted",
                _ => "solid",
            };
            on_commit(border_style_ops(&nid, kw), window, cx);
        },
    )
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_border_style_section(
    node: &RenderNode,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let existing = node.props.iter().find(|p| p.name == "border-style").cloned();
    let inherited = existing.as_ref().is_some_and(prop_is_inherited_style);
    let slot = PropertySlot {
        name: "border-style".to_string(),
        prop: existing.clone(),
    };
    let effective = effective_slot_value(client, node, &slot, preview_is_dark);
    let edit_id = editable_node_id(node).to_string();

    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_secondary)
                .child("線の種類"),
        );
    if !inherited && existing.is_some() {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id;
        header = header.child(widgets::icon_circle_button(
            format!("del:{}:border-style", node.id),
            Icon::RotateCcw,
            20.0,
            false,
            true,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::RemoveNodeProp {
                        node_id: nid.clone(),
                        prop: "border-style".to_string(),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }

    let control = match existing.as_ref().map(|p| &p.provenance) {
        Some(PropProvenance::Expression { .. }) => {
            render_expression_editor("border-style", &effective, theme, preview_is_dark, fonts)
        }
        _ => render_border_style_control(node, &effective, theme, motion, card_inner_w, callbacks),
    };

    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w_full()
        .pt(px(2.0))
        .child(header)
        .child(control)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_structured_shadow_controls(
    node: &RenderNode,
    tokens: &TokensSnapshot,
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let mut section = div().flex().flex_col().gap(px(8.0)).w_full().pt(px(2.0));

    // 1. Shadow color
    {
        let existing = node.props.iter().find(|p| p.name == "shadow-color").cloned();
        let has_live = live_override_value(client, node, "shadow-color").is_some();
        let inherited = existing.as_ref().is_some_and(prop_is_inherited_style);
        let slot = PropertySlot {
            name: "shadow-color".to_string(),
            prop: existing.clone(),
        };
        let effective = effective_slot_value(client, node, &slot, preview_is_dark);

        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_secondary)
                    .child("影の色"),
            );
        if !inherited && existing.is_some() {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.clone();
            header = header.child(widgets::icon_circle_button(
                format!("del:{}:shadow-color", node.id),
                Icon::RotateCcw,
                20.0,
                false,
                true,
                theme,
                move |window, cx| {
                    on_commit(
                        vec![RewriteOp::RemoveNodeProp {
                            node_id: nid.clone(),
                            prop: "shadow-color".to_string(),
                        }],
                        window,
                        cx,
                    );
                },
            ));
        }
        let body = match existing.as_ref().map(|p| &p.provenance) {
            Some(PropProvenance::Token {
                category,
                token_name,
                ..
            }) if category == "color" => render_token_editor(
                node,
                "shadow-color",
                &effective,
                category,
                token_name,
                tokens,
                ui_state,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ),
            Some(PropProvenance::Expression { .. }) => {
                render_expression_editor("shadow-color", &effective, theme, preview_is_dark, fonts)
            }
            _ => render_literal_color_editor(
                node,
                "shadow-color",
                &effective,
                existing.is_some() || has_live,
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
        };
        section = section.child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .w_full()
                .child(header)
                .child(body),
        );
    }

    // 2. Shadow X, Y, Blur
    for (prop_name, label) in [
        ("shadow-x", "影 X"),
        ("shadow-y", "影 Y"),
        ("shadow-blur", "影のぼかし"),
    ] {
        let existing = node.props.iter().find(|p| p.name == prop_name).cloned();
        let has_live = live_override_value(client, node, prop_name).is_some();
        let inherited = existing.as_ref().is_some_and(prop_is_inherited_style);
        let slot = PropertySlot {
            name: prop_name.to_string(),
            prop: existing.clone(),
        };
        let effective = effective_slot_value(client, node, &slot, preview_is_dark);

        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_secondary)
                    .child(label),
            );
        if !inherited && existing.is_some() {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.clone();
            let pname = prop_name.to_string();
            header = header.child(widgets::icon_circle_button(
                format!("del:{}:{prop_name}", node.id),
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

        let body = match existing.as_ref().map(|p| &p.provenance) {
            Some(PropProvenance::Expression { .. }) => {
                render_expression_editor(prop_name, &effective, theme, preview_is_dark, fonts)
            }
            _ => render_numeric_editor(
                node,
                prop_name,
                &effective,
                existing.is_some() || has_live,
                tokens,
                None,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ),
        };

        section = section.child(
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .w_full()
                .child(header)
                .child(body),
        );
    }

    section.into_any_element()
}

fn parse_gradient_stop_sexpr(
    sexpr: &refinel_core::SExpr,
) -> Option<refinel_core::document::GradientStopSpec> {
    use refinel_core::SExprKind;
    use refinel_core::ast::GradientColor;
    use refinel_core::document::GradientStopSpec;

    let parse_color = |item: &refinel_core::SExpr| -> Option<GradientColor> {
        match &item.kind {
            SExprKind::Str(hex) => Some(GradientColor::Hex(hex.clone())),
            SExprKind::Keyword(kw) => {
                let raw = if kw.starts_with(':') {
                    kw.clone()
                } else {
                    format!(":{kw}")
                };
                let name = raw.strip_prefix(":color/")?.to_string();
                Some(GradientColor::Token { name, raw })
            }
            _ => None,
        }
    };

    if let Some(color) = parse_color(sexpr) {
        return Some(GradientStopSpec {
            color,
            position: None,
        });
    }
    if let SExprKind::List(items) = &sexpr.kind
        && items.len() == 2
    {
        let color = parse_color(&items[0])?;
        let position = match &items[1].kind {
            SExprKind::Int(i) => Some(*i as f64),
            SExprKind::Float(f) => Some(*f),
            _ => None,
        }?;
        return Some(GradientStopSpec {
            color,
            position: Some(position),
        });
    }
    None
}

fn parse_gradient_stops_from_prop(
    prop: Option<&ResolvedProp>,
    resolved_stops: &[refinel_core::ResolvedGradientStop],
    preview_is_dark: bool,
) -> Vec<refinel_core::document::GradientStopSpec> {
    use refinel_core::SExprKind;
    use refinel_core::ast::GradientColor;
    use refinel_core::document::GradientStopSpec;

    if let Some(PropProvenance::Literal { source }) = prop.map(|p| &p.provenance)
        && let Ok(sexpr) = refinel_core::parse_sexpr(source)
        && let SExprKind::List(items) = &sexpr.kind
        && let Some(SExprKind::Symbol(head)) = items.first().map(|i| &i.kind)
    {
        let start_idx = match head.as_str() {
            "linear-gradient" => 2,
            "radial-gradient" => 1,
            _ => usize::MAX,
        };
        if start_idx < items.len() {
            let parsed: Vec<GradientStopSpec> = items[start_idx..]
                .iter()
                .filter_map(parse_gradient_stop_sexpr)
                .collect();
            if parsed.len() >= 2 && parsed.len() == items.len() - start_idx {
                return parsed;
            }
        }
    }

    resolved_stops
        .iter()
        .map(|s| GradientStopSpec {
            color: GradientColor::Hex(if preview_is_dark {
                s.dark.clone()
            } else {
                s.light.clone()
            }),
            position: Some(s.position),
        })
        .collect()
}

fn resolved_gradient_stops(
    effective: &ResolvedPropValue,
) -> Option<(Option<f64>, &[refinel_core::ResolvedGradientStop])> {
    match effective {
        ResolvedPropValue::LinearGradient { angle, stops } => Some((Some(*angle), stops.as_slice())),
        ResolvedPropValue::RadialGradient { stops } => Some((None, stops.as_slice())),
        _ => None,
    }
}

/// Switches a node's `:bg` gradient between `(linear-gradient ...)` and `(radial-gradient ...)`
/// while preserving all existing stops (including `:color/<token>` references).
pub fn gradient_mode_switch_ops(
    node_id: &str,
    prop: Option<&ResolvedProp>,
    effective: &ResolvedPropValue,
    to_radial: bool,
    preview_is_dark: bool,
) -> Vec<RewriteOp> {
    use refinel_core::document::PropValueSpec;

    let Some((current_angle, resolved)) = resolved_gradient_stops(effective) else {
        return Vec::new();
    };
    let is_currently_radial = current_angle.is_none();
    if is_currently_radial == to_radial || resolved.len() < 2 {
        return Vec::new();
    }
    let stops = parse_gradient_stops_from_prop(prop, resolved, preview_is_dark);
    if stops.len() < 2 {
        return Vec::new();
    }
    let value = if to_radial {
        PropValueSpec::RadialGradient { stops }
    } else {
        PropValueSpec::LinearGradient {
            angle: 135.0,
            stops,
        }
    };
    vec![RewriteOp::SetNodePropValue {
        node_id: node_id.to_string(),
        prop: "bg".to_string(),
        value,
    }]
}

/// Updates the angle of a `:bg` linear gradient in real time.
pub fn gradient_angle_ops(
    node_id: &str,
    prop: Option<&ResolvedProp>,
    effective: &ResolvedPropValue,
    angle: f64,
    preview_is_dark: bool,
) -> Vec<RewriteOp> {
    use refinel_core::document::PropValueSpec;

    let Some((Some(_), resolved)) = resolved_gradient_stops(effective) else {
        return Vec::new();
    };
    let stops = parse_gradient_stops_from_prop(prop, resolved, preview_is_dark);
    if stops.len() < 2 {
        return Vec::new();
    }
    vec![RewriteOp::SetNodePropValue {
        node_id: node_id.to_string(),
        prop: "bg".to_string(),
        value: PropValueSpec::LinearGradient {
            angle: angle.rem_euclid(360.0),
            stops,
        },
    }]
}

/// Replaces one stop's color in a linear or radial `:bg` gradient in real time.
pub fn gradient_replace_stop_color_ops(
    node_id: &str,
    prop: Option<&ResolvedProp>,
    effective: &ResolvedPropValue,
    stop_index: usize,
    new_color: refinel_core::ast::GradientColor,
    preview_is_dark: bool,
) -> Vec<RewriteOp> {
    use refinel_core::document::PropValueSpec;

    let Some((angle, resolved)) = resolved_gradient_stops(effective) else {
        return Vec::new();
    };
    let mut stops = parse_gradient_stops_from_prop(prop, resolved, preview_is_dark);
    if stop_index >= stops.len() || stops.len() < 2 {
        return Vec::new();
    }
    stops[stop_index].color = new_color;
    let value = match angle {
        Some(a) => PropValueSpec::LinearGradient { angle: a, stops },
        None => PropValueSpec::RadialGradient { stops },
    };
    vec![RewriteOp::SetNodePropValue {
        node_id: node_id.to_string(),
        prop: "bg".to_string(),
        value,
    }]
}

/// Reverses stop colors while preserving stop positions on a linear or radial `:bg` gradient.
pub fn gradient_reverse_stops_ops(
    node_id: &str,
    prop: Option<&ResolvedProp>,
    effective: &ResolvedPropValue,
    preview_is_dark: bool,
) -> Vec<RewriteOp> {
    use refinel_core::document::PropValueSpec;

    let Some((angle, resolved)) = resolved_gradient_stops(effective) else {
        return Vec::new();
    };
    let mut stops = parse_gradient_stops_from_prop(prop, resolved, preview_is_dark);
    if stops.len() < 2 {
        return Vec::new();
    }
    let colors: Vec<_> = stops.iter().rev().map(|s| s.color.clone()).collect();
    for (stop, color) in stops.iter_mut().zip(colors) {
        stop.color = color;
    }
    let value = match angle {
        Some(a) => PropValueSpec::LinearGradient { angle: a, stops },
        None => PropValueSpec::RadialGradient { stops },
    };
    vec![RewriteOp::SetNodePropValue {
        node_id: node_id.to_string(),
        prop: "bg".to_string(),
        value,
    }]
}

const GRADIENT_QUICK_SWATCHES: [&str; 8] = [
    "#2563EB", "#7C3AED", "#EC4899", "#EF4444", "#F59E0B", "#10B981", "#0F172A", "#FFFFFF",
];

#[allow(clippy::too_many_arguments)]
pub(super) fn render_gradient_editor(
    node: &RenderNode,
    prop: Option<&ResolvedProp>,
    effective: &ResolvedPropValue,
    tokens: &TokensSnapshot,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let Some((angle_opt, stops)) = resolved_gradient_stops(effective) else {
        return render_expression_editor("bg", effective, theme, preview_is_dark, fonts);
    };
    let is_radial = angle_opt.is_none();
    let edit_id = editable_node_id(node).to_string();
    let ui_id = node.id.as_str();
    let is_style_node = crate::backend::style_target_name(&node.id).is_some();

    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();

    // 1. Swatch pill with non-DSL label + color stop dots
    let first_hex = stops
        .first()
        .map(|s| if preview_is_dark { &s.dark } else { &s.light })
        .map(String::as_str)
        .unwrap_or("#2563EB");
    let last_hex = stops
        .last()
        .map(|s| if preview_is_dark { &s.dark } else { &s.light })
        .map(String::as_str)
        .unwrap_or(first_hex);
    let c0 = theme::parse_hex_hsla(first_hex).unwrap_or(theme.accent);
    let c1 = theme::parse_hex_hsla(last_hex).unwrap_or(c0);

    let mut stop_dots = div().flex().flex_row().items_center().gap(px(4.0));
    for stop in stops.iter().take(5) {
        let hex = if preview_is_dark { &stop.dark } else { &stop.light };
        let swatch = theme::parse_hex_hsla(hex).unwrap_or(theme.accent);
        stop_dots = stop_dots.child(
            div()
                .w(px(12.0))
                .h(px(12.0))
                .rounded_full()
                .bg(swatch)
                .shadow(theme.knob_shadows()),
        );
    }

    let badge_label = match angle_opt {
        Some(angle) => format!("線形グラデーション {}°", format_number(angle)),
        None => "放射グラデーション".to_string(),
    };
    col = col.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .h(px(30.0))
            .px(px(9.0))
            .rounded(px(8.0))
            .bg(theme.recessed_fill)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(stop_dots)
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(badge_label),
                    ),
            )
            .child(
                div()
                    .w(px(46.0))
                    .h(px(14.0))
                    .rounded(px(5.0))
                    .bg(gpui::linear_gradient(
                        90.0,
                        gpui::linear_color_stop(c0, 0.0),
                        gpui::linear_color_stop(c1, 1.0),
                    ))
                    .shadow(theme.knob_shadows()),
            ),
    );

    if is_style_node {
        return col.into_any_element();
    }

    // 2. Linear / Radial mode switcher
    {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.clone();
        let prop_clone = prop.cloned();
        let eff_clone = effective.clone();
        col = col.child(widgets::segmented_control(
            "grad_kind",
            &format!("grad_kind:{ui_id}"),
            &["線形", "放射"],
            usize::from(is_radial),
            card_inner_w,
            27.0,
            11.5,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let ops = gradient_mode_switch_ops(
                    &nid,
                    prop_clone.as_ref(),
                    &eff_clone,
                    idx == 1,
                    preview_is_dark,
                );
                if !ops.is_empty() {
                    on_commit(ops, window, cx);
                }
            },
        ));
    }

    // 3. Linear angle presets
    if let Some(current_angle) = angle_opt {
        let mut angles_row = div().flex().flex_row().flex_wrap().gap(px(5.0)).w_full();
        for angle in [0.0_f64, 45.0, 90.0, 135.0, 180.0] {
            let selected = (current_angle.rem_euclid(360.0) - angle).abs() < 1.0;
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.clone();
            let prop_clone = prop.cloned();
            let eff_clone = effective.clone();
            angles_row = angles_row.child(widgets::pill_button(
                format!("grad_angle:{ui_id}:{}", angle as i64),
                format!("{}°", angle as i64),
                None,
                selected,
                true,
                true,
                None,
                24.0,
                11.0,
                theme,
                move |window, cx| {
                    let ops = gradient_angle_ops(
                        &nid,
                        prop_clone.as_ref(),
                        &eff_clone,
                        angle,
                        preview_is_dark,
                    );
                    if !ops.is_empty() {
                        on_commit(ops, window, cx);
                    }
                },
            ));
        }
        col = col.child(angles_row);
    }

    // 4. Live stop list + reverse action
    let mut stops_header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_secondary)
                .child("色の構成"),
        );
    {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.clone();
        let prop_clone = prop.cloned();
        let eff_clone = effective.clone();
        stops_header = stops_header.child(widgets::pill_button(
            format!("grad_rev:{ui_id}"),
            "反転",
            None,
            false,
            true,
            true,
            None,
            22.0,
            10.5,
            theme,
            move |window, cx| {
                let ops = gradient_reverse_stops_ops(
                    &nid,
                    prop_clone.as_ref(),
                    &eff_clone,
                    preview_is_dark,
                );
                if !ops.is_empty() {
                    on_commit(ops, window, cx);
                }
            },
        ));
    }
    col = col.child(stops_header);

    let parsed_specs = parse_gradient_stops_from_prop(prop, stops, preview_is_dark);
    for (idx, stop) in stops.iter().enumerate() {
        let hex = if preview_is_dark { &stop.dark } else { &stop.light };
        let swatch = theme::parse_hex_hsla(hex).unwrap_or(theme.accent);
        let stop_key = format!("grad_stop:{ui_id}:{idx}");
        let is_open = ui_state.expanded_color_pickers.contains(&stop_key);
        let on_toggle = Rc::clone(&callbacks.on_toggle_color_picker);
        let toggle_key = stop_key.clone();
        let display_name = match parsed_specs.get(idx).map(|s| &s.color) {
            Some(refinel_core::ast::GradientColor::Token { name, .. }) => name.clone(),
            _ => hex.clone(),
        };

        let mut stop_block = div().flex().flex_col().gap(px(6.0)).w_full().child(
            div()
                .id(SharedString::from(format!("grad_stop_row:{ui_id}:{idx}")))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .h(px(28.0))
                .px(px(9.0))
                .rounded(px(8.0))
                .bg(theme.recessed_fill)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle(toggle_key.clone(), window, cx);
                })
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.text_secondary)
                        .child(format!("色 {}", idx + 1)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .child(
                            div()
                                .font_family(fonts.mono())
                                .text_size(px(11.0))
                                .text_color(theme.text_badge)
                                .child(display_name),
                        )
                        .child(
                            div()
                                .w(px(15.0))
                                .h(px(15.0))
                                .rounded_full()
                                .bg(swatch)
                                .shadow(theme.knob_shadows()),
                        ),
                ),
        );

        if is_open {
            let mut palette = div().flex().flex_row().flex_wrap().gap(px(6.0)).w_full();
            for tok in &tokens.colors {
                let tok_hex = if preview_is_dark { &tok.dark } else { &tok.light };
                let tok_col = theme::parse_hex_hsla(tok_hex).unwrap_or(theme.accent);
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.clone();
                let prop_clone = prop.cloned();
                let eff_clone = effective.clone();
                let color_spec = refinel_core::ast::GradientColor::Token {
                    name: tok.name.clone(),
                    raw: format!(":color/{}", tok.name),
                };
                palette = palette.child(
                    div()
                        .id(SharedString::from(format!(
                            "grad_tok:{ui_id}:{idx}:{}",
                            tok.name
                        )))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .h(px(23.0))
                        .px(px(8.0))
                        .rounded(px(7.0))
                        .bg(theme.control_fill)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            let ops = gradient_replace_stop_color_ops(
                                &nid,
                                prop_clone.as_ref(),
                                &eff_clone,
                                idx,
                                color_spec.clone(),
                                preview_is_dark,
                            );
                            if !ops.is_empty() {
                                on_commit(ops, window, cx);
                            }
                        })
                        .child(
                            div()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded_full()
                                .bg(tok_col),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.text_primary)
                                .child(tok.name.clone()),
                        ),
                );
            }
            for &quick_hex in &GRADIENT_QUICK_SWATCHES {
                let sw_col = theme::parse_hex_hsla(quick_hex).unwrap_or(theme.accent);
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.clone();
                let prop_clone = prop.cloned();
                let eff_clone = effective.clone();
                let color_spec = refinel_core::ast::GradientColor::Hex(quick_hex.to_string());
                palette = palette.child(
                    div()
                        .id(SharedString::from(format!(
                            "grad_sw:{ui_id}:{idx}:{quick_hex}"
                        )))
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded_full()
                        .bg(sw_col)
                        .shadow(theme.knob_shadows())
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            let ops = gradient_replace_stop_color_ops(
                                &nid,
                                prop_clone.as_ref(),
                                &eff_clone,
                                idx,
                                color_spec.clone(),
                                preview_is_dark,
                            );
                            if !ops.is_empty() {
                                on_commit(ops, window, cx);
                            }
                        }),
                );
            }
            stop_block = stop_block.child(palette);
        }

        col = col.child(stop_block);
    }

    col.into_any_element()
}

