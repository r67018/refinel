use super::*;

pub(super) fn cell_inner_width(card_inner_w: f32, cols: usize, gap: f32, _idx: usize) -> f32 {
    ((card_inner_w - gap * (cols as f32 - 1.0)) / cols as f32)
        .floor()
        .max(58.0)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_literal_color_editor(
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
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();
    if !tokens.colors.is_empty() {
        col = col.child(render_token_picker_strip(
            node,
            prop_name,
            TokenCategory::Color,
            active_token,
            tokens,
            theme,
            preview_is_dark,
            callbacks,
        ));
    }
    let current_hex = extract_hex(effective, preview_is_dark)
        .unwrap_or("#2563EB")
        .to_string();
    let picker_key = format!("lit_color:{ui_id}:{prop_name}");
    let target = ColorTarget::LiteralNodeProp {
        picker_key: picker_key.clone(),
        node_id: edit_id.to_string(),
        prop: prop_name.to_string(),
    };
    col = col.child(render_inline_color_picker(
        &picker_key,
        "カスタム",
        &current_hex,
        is_set_or_live,
        prop_name == "bg",
        target,
        ui_state,
        theme,
        fonts,
        card_inner_w,
        inputs,
        callbacks,
    ));
    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_inline_color_picker(
    picker_key: &str,
    label: &str,
    current_hex: &str,
    is_set_or_live: bool,
    is_transparent_when_unset: bool,
    target: ColorTarget,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let swatch_col = theme::parse_hex_hsla(current_hex).unwrap_or(theme.accent);
    let is_expanded = ui_state.expanded_color_pickers.contains(picker_key);
    let on_toggle = Rc::clone(&callbacks.on_toggle_color_picker);
    let pk_toggle = picker_key.to_string();

    let swatch_el: AnyElement = if !is_set_or_live && is_transparent_when_unset {
        let slash_color = theme.text_tertiary;
        div()
            .w(px(17.0))
            .h(px(17.0))
            .rounded_full()
            .bg(theme.control_fill)
            .flex()
            .items_center()
            .justify_center()
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let ox = f32::from(bounds.origin.x);
                        let oy = f32::from(bounds.origin.y);
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height);
                        let mut b = gpui::PathBuilder::stroke(px(1.5));
                        b.move_to(gpui::point(px(ox + w * 0.24), px(oy + h * 0.76)));
                        b.line_to(gpui::point(px(ox + w * 0.76), px(oy + h * 0.24)));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, slash_color);
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    } else {
        div()
            .w(px(17.0))
            .h(px(17.0))
            .rounded_full()
            .bg(swatch_col)
            .shadow(theme.knob_shadows())
            .into_any_element()
    };

    let value_label: AnyElement = if is_set_or_live {
        div()
            .font_family(fonts.mono())
            .text_size(px(11.5))
            .text_color(theme.text_badge)
            .child(current_hex.to_string())
            .into_any_element()
    } else {
        div()
            .text_size(px(11.0))
            .text_color(theme.text_tertiary)
            .child("未設定")
            .into_any_element()
    };

    let trigger_row = div()
        .id(SharedString::from(format!("color_row:{picker_key}")))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .bg(theme.recessed_fill)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_toggle(pk_toggle.clone(), window, cx);
        })
        .child(
            div()
                .text_size(px(11.5))
                .text_color(theme.text_secondary)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(value_label)
                .child(swatch_el),
        );

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(7.0))
        .w_full()
        .child(trigger_row);

    if !is_expanded {
        return col.into_any_element();
    }

    let (h, s, v) = ui_state.sync_color_picker_external(picker_key, current_hex);
    let on_sv = Rc::clone(&callbacks.on_start_hsv_sv_drag);
    let target_sv = target.clone();
    let on_hue = Rc::clone(&callbacks.on_start_hsv_hue_drag);
    let target_hue = target;

    col = col
        .child(widgets::hsv_sv_plane(
            format!("hsv_sv:{picker_key}"),
            card_inner_w,
            112.0,
            h,
            s,
            v,
            theme.is_dark,
            move |ev, bounds, window, cx| {
                on_sv(target_sv.clone(), bounds, ev, window, cx);
            },
        ))
        .child(widgets::hsv_hue_bar(
            format!("hsv_hue:{picker_key}"),
            card_inner_w,
            h,
            theme.is_dark,
            move |ev, bounds, window, cx| {
                on_hue(target_hue.clone(), bounds, ev, window, cx);
            },
        ));

    let hex_key = format!("hex:{picker_key}");
    if let Some(entity) = inputs.entities.get(&hex_key) {
        col = col.child(
            div()
                .w_full()
                .h(px(28.0))
                .rounded(px(8.0))
                .bg(theme.recessed_fill)
                .flex()
                .items_center()
                .child(entity.clone()),
        );
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_token_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    category: &str,
    token_name: &str,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node);
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();
    if let Some(cat) = parse_token_category(category) {
        col = col.child(render_token_picker_strip(
            node,
            prop_name,
            cat,
            Some(token_name),
            tokens,
            theme,
            preview_is_dark,
            callbacks,
        ));
    }
    if category == "color" {
        let current_hex = extract_hex(effective, preview_is_dark)
            .unwrap_or("#2563EB")
            .to_string();
        let picker_key = format!("detach_color:{}:{}", node.id, prop_name);
        let target = ColorTarget::LiteralNodeProp {
            picker_key: picker_key.clone(),
            node_id: edit_id.to_string(),
            prop: prop_name.to_string(),
        };
        col = col.child(render_inline_color_picker(
            &picker_key,
            "カスタム",
            &current_hex,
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
    } else {
        let (min_v, max_v) = slider_range(prop_name);
        let current_val = match effective {
            ResolvedPropValue::Number { value } => *value,
            _ => 12.0,
        }
        .clamp(min_v, max_v);
        let label_w = 46.0_f32;
        let gap = 8.0_f32;
        let slider_w = (card_inner_w - label_w - gap).max(70.0);
        let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
        let target = SliderTarget::NodeNumber {
            node_id: edit_id.to_string(),
            prop: prop_name.to_string(),
            min: min_v,
            max: max_v,
            percent: false,
        };
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(gap))
                .w_full()
                .child(widgets::swiftui_slider(
                    format!("detach_num:{}:{}", node.id, prop_name),
                    slider_w,
                    current_val,
                    min_v,
                    max_v,
                    None,
                    true,
                    theme,
                    move |ev, bounds, window, cx| {
                        on_drag(target.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(
                    div()
                        .w(px(label_w))
                        .flex()
                        .justify_end()
                        .font_family(fonts.mono())
                        .text_size(px(11.5))
                        .text_color(theme.text_secondary)
                        .child(format!("{} pt", current_val.round() as i64)),
                ),
        );
    }
    col.into_any_element()
}

pub(super) fn parse_style_defs(client: &StudioClientState) -> Vec<StyleDef> {
    if client.source_code.trim().is_empty() {
        return Vec::new();
    }
    refinel_core::parse_styles_from_source(&client.source_code).unwrap_or_default()
}

pub(super) fn resolve_style_prop(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    style_name: &str,
    prop: &PropEntry,
) -> ResolvedPropValue {
    if let Some(value) = client
        .live_style_overrides
        .get(style_name)
        .and_then(|props| props.get(&prop.name))
    {
        return value.clone();
    }
    let is_color_prop = matches!(
        prop.name.as_str(),
        "bg" | "color" | "border-color" | "accent" | "shadow-color"
    );
    match &prop.value {
        PropValue::Literal(lit) => match lit {
            LiteralValue::Str(s) if is_color_prop => ResolvedPropValue::Color {
                light: s.clone(),
                dark: s.clone(),
            },
            LiteralValue::Str(s) => ResolvedPropValue::String { value: s.clone() },
            LiteralValue::Int(i) => ResolvedPropValue::Number { value: *i as f64 },
            LiteralValue::Float(f) => ResolvedPropValue::Number { value: *f },
            LiteralValue::Percent(p) => ResolvedPropValue::Percent { value: *p },
            LiteralValue::Bool(b) => ResolvedPropValue::Bool { value: *b },
            LiteralValue::Keyword(kw) => ResolvedPropValue::Keyword { value: kw.clone() },
        },
        PropValue::LinearGradient(grad) => {
            let positions = grad.resolved_positions();
            let stops = grad
                .stops
                .iter()
                .zip(positions)
                .map(|(stop, position)| {
                    let (light, dark, token) = match &stop.color {
                        refinel_core::ast::GradientColor::Hex(hex) => {
                            (hex.clone(), hex.clone(), None)
                        }
                        refinel_core::ast::GradientColor::Token { name, .. } => {
                            let (l, d) = client
                                .effective_color_token(name)
                                .map(|pair| (pair.light, pair.dark))
                                .or_else(|| {
                                    tokens
                                        .colors
                                        .iter()
                                        .find(|c| c.name == *name)
                                        .map(|c| (c.light.clone(), c.dark.clone()))
                                })
                                .unwrap_or_else(|| ("#2563EB".to_string(), "#60A5FA".to_string()));
                            (l, d, Some(name.clone()))
                        }
                    };
                    refinel_core::ResolvedGradientStop {
                        light,
                        dark,
                        position,
                        token,
                        explicit_position: stop.position.is_some(),
                    }
                })
                .collect();
            ResolvedPropValue::LinearGradient {
                angle: grad.angle,
                stops,
            }
        }
        PropValue::RadialGradient(grad) => {
            let positions = grad.resolved_positions();
            let stops = grad
                .stops
                .iter()
                .zip(positions)
                .map(|(stop, position)| {
                    let (light, dark, token) = match &stop.color {
                        refinel_core::ast::GradientColor::Hex(hex) => {
                            (hex.clone(), hex.clone(), None)
                        }
                        refinel_core::ast::GradientColor::Token { name, .. } => {
                            let (l, d) = client
                                .effective_color_token(name)
                                .map(|pair| (pair.light, pair.dark))
                                .or_else(|| {
                                    tokens
                                        .colors
                                        .iter()
                                        .find(|c| c.name == *name)
                                        .map(|c| (c.light.clone(), c.dark.clone()))
                                })
                                .unwrap_or_else(|| ("#2563EB".to_string(), "#60A5FA".to_string()));
                            (l, d, Some(name.clone()))
                        }
                    };
                    refinel_core::ResolvedGradientStop {
                        light,
                        dark,
                        position,
                        token,
                        explicit_position: stop.position.is_some(),
                    }
                })
                .collect();
            ResolvedPropValue::RadialGradient { stops }
        }
        PropValue::TokenRef { category, name, .. } => match category {
            TokenCategory::Color => {
                if let Some(pair) = client.effective_color_token(name) {
                    ResolvedPropValue::Color {
                        light: pair.light,
                        dark: pair.dark,
                    }
                } else if let Some(tok) = tokens.colors.iter().find(|c| c.name == *name) {
                    ResolvedPropValue::Color {
                        light: tok.light.clone(),
                        dark: tok.dark.clone(),
                    }
                } else {
                    ResolvedPropValue::Color {
                        light: "#2563EB".to_string(),
                        dark: "#60A5FA".to_string(),
                    }
                }
            }
            TokenCategory::Space | TokenCategory::Radius => {
                let value = client
                    .effective_number_token(*category, name)
                    .or_else(|| match category {
                        TokenCategory::Space => {
                            tokens.spaces.iter().find(|s| s.name == *name).map(|s| s.value)
                        }
                        TokenCategory::Radius => {
                            tokens.radii.iter().find(|r| r.name == *name).map(|r| r.value)
                        }
                        TokenCategory::Color => None,
                    })
                    .unwrap_or(0.0);
                ResolvedPropValue::Number { value }
            }
        },
        PropValue::IconRef { name, .. } => ResolvedPropValue::Icon { name: name.clone() },
        _ => ResolvedPropValue::String {
            value: String::new(),
        },
    }
}

pub(super) fn editor_section_title(title: &'static str, theme: &ResolvedTheme) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title),
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_style_editor(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .w(px(card_outer_w))
        .flex_shrink_0();
    if tokens.styles.is_empty() {
        return column
            .child(inspector_card(theme, card_outer_w, false, |card| {
                card.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("スタイルなし"),
                )
            }))
            .into_any_element();
    }
    if !ui_state
        .selected_style
        .as_ref()
        .is_some_and(|selected| tokens.styles.iter().any(|name| name == selected))
    {
        ui_state.selected_style = Some(tokens.styles[0].clone());
    }
    let selected = ui_state.selected_style.clone().unwrap_or_default();
    const STYLE_EDITOR_MENU_KEY: &str = "@style_editor";
    let menu_open = ui_state.style_menu_open_key.as_deref() == Some(STYLE_EDITOR_MENU_KEY);
    let on_toggle = Rc::clone(&callbacks.on_toggle_style_menu);
    let trigger_key = STYLE_EDITOR_MENU_KEY.to_string();
    let mut picker = div().flex().flex_col().gap(px(6.0)).w_full();
    if menu_open {
        let on_close = Rc::clone(&callbacks.on_toggle_style_menu);
        let close_key = STYLE_EDITOR_MENU_KEY.to_string();
        picker = picker.child(
            div()
                .id("style_editor_search_trigger")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .h(px(34.0))
                .px(px(10.0))
                .rounded(px(9.0))
                .bg(theme.recessed_fill)
                .child(lucide_icon(Icon::Search, 13.0, theme.text_tertiary))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(inputs.style_search_input.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_close(close_key.clone(), window, cx);
                        })
                        .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
                ),
        );
    } else {
        let trigger_fg = theme.text_primary;
        picker = picker.child(
            div()
                .id("style_editor_trigger")
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .w_full()
                .h(px(34.0))
                .px(px(10.0))
                .rounded(px(9.0))
                .bg(theme.recessed_fill)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle(trigger_key.clone(), window, cx);
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(trigger_fg)
                        .child(selected.clone()),
                )
                .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
        );
    }
    if menu_open {
        let query = inputs.style_search_query.trim();
        let query_lower = query.to_ascii_lowercase();
        let row_w = (card_inner_w - 12.0).max(120.0);
        let mut list = div()
            .id("style_editor_drawer")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(3.0))
            .w_full()
            .max_h(px(180.0))
            .overflow_y_scroll()
            .track_scroll(&ui_state.style_drawer_scroll)
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());
        let matching: Vec<&String> = tokens
            .styles
            .iter()
            .filter(|name| {
                query.is_empty() || name.to_ascii_lowercase().contains(query_lower.as_str())
            })
            .collect();
        if matching.is_empty() {
            list = list.child(
                div()
                    .w(px(row_w))
                    .py(px(10.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .text_color(theme.text_tertiary)
                    .child("一致するスタイルなし"),
            );
        } else {
            for style_name in matching {
                let on_select = Rc::clone(&callbacks.on_select_style);
                let on_close = Rc::clone(&callbacks.on_toggle_style_menu);
                let picked = style_name.clone();
                let close_key = STYLE_EDITOR_MENU_KEY.to_string();
                list = list.child(render_style_option_row(
                    format!("style_editor_pick:{style_name}"),
                    style_name.clone(),
                    selected == *style_name,
                    theme,
                    row_w,
                    move |window, cx| {
                        on_select(picked.clone(), window, cx);
                        on_close(close_key.clone(), window, cx);
                    },
                ));
            }
        }
        picker = picker.child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .w_full()
                .p(px(6.0))
                .rounded(px(10.0))
                .bg(theme.recessed_fill)
                .child(list),
        );
    }
    column = column.child(inspector_card(theme, card_outer_w, false, |card| {
        card.child(picker)
    }));

    let defs = parse_style_defs(client);
    let Some(def) = defs.iter().find(|style| style.name == selected) else {
        return column
            .child(inspector_card(theme, card_outer_w, false, |card| {
                card.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("スタイル定義を読み込めません"),
                )
            }))
            .into_any_element();
    };
    if def.props.is_empty() {
        column = column.child(inspector_card(theme, card_outer_w, false, |card| {
            card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text_secondary)
                    .child("編集項目なし"),
            )
        }));
        return column.into_any_element();
    }
    let style_node = RenderNode {
        id: style_target_node_id(&selected),
        source_id: None,
        component_name: None,
        kind: "box".to_string(),
        props: Vec::new(),
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: Vec::new(),
    };
    for prop in &def.props {
        let effective = resolve_style_prop(client, tokens, &selected, prop);
        let active_token = match &prop.value {
            PropValue::TokenRef { name, .. } => Some(name.as_str()),
            _ => None,
        };
        column = column.child(render_style_property_card(
            &style_node,
            &selected,
            prop,
            &effective,
            active_token,
            tokens,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_outer_w,
            card_inner_w,
            inputs,
            callbacks,
        ));
    }
    column.into_any_element()
}
#[allow(clippy::too_many_arguments)]
pub(super) fn render_style_property_card(
    style_node: &RenderNode,
    style_name: &str,
    prop: &PropEntry,
    effective: &ResolvedPropValue,
    active_token: Option<&str>,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let prop_name = prop.name.as_str();
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let style_for_delete = style_name.to_string();
    let prop_for_delete = prop_name.to_string();
    let header = div()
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
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .whitespace_nowrap()
                .child(prop_display_title("box", prop_name).to_string()),
        )
        .child(widgets::icon_circle_button(
            format!("style_del:{style_name}:{prop_name}"),
            Icon::Trash,
            24.0,
            false,
            true,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::RemoveStyleProp {
                        style_name: style_for_delete.clone(),
                        prop: prop_for_delete.clone(),
                    }],
                    window,
                    cx,
                );
            },
        ));
    let body = match prop_name {
        "font" => render_font_editor(
            style_node,
            prop_name,
            effective,
            true,
            ui_state,
            theme,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "weight" => render_weight_editor(
            style_node,
            prop_name,
            effective,
            true,
            ui_state,
            theme,
            card_inner_w,
            callbacks,
        ),
        "bg" => render_background_editor(
            style_node,
            prop_name,
            effective,
            true,
            tokens,
            active_token,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "color" | "border-color" | "accent" | "shadow-color" => render_literal_color_editor(
            style_node,
            prop_name,
            effective,
            true,
            tokens,
            active_token,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "icon" => render_icon_editor(
            style_node,
            prop_name,
            effective,
            true,
            ui_state,
            theme,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "align" => render_align_editor(
            style_node,
            prop_name,
            effective,
            theme,
            motion,
            card_inner_w,
            callbacks,
        ),
        "wrap" => render_wrap_editor(
            style_node,
            prop_name,
            effective,
            theme,
            motion,
            card_inner_w,
            callbacks,
        ),
        "width" | "height" => render_size_editor(
            style_node,
            prop_name,
            effective,
            true,
            true,
            tokens,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "visible" | "direction" => render_literal_editor(
            style_node,
            prop_name,
            effective,
            true,
            tokens,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "min-width" | "max-width" | "min-height" | "max-height" => {
            render_dimension_constraint_editor(
                style_node,
                prop_name,
                effective,
                true,
                tokens,
                active_token,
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
            style_node,
            effective,
            true,
            theme,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "size" | "padding" | "padding-x" | "padding-y" | "padding-top" | "padding-right"
        | "padding-bottom" | "padding-left" | "margin" | "margin-x" | "margin-y"
        | "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "z-index"
        | "gap" | "column-gap" | "row-gap" | "columns" | "radius" | "shadow" | "shadow-x"
        | "shadow-y" | "shadow-blur" | "flex" | "border" => {
            render_numeric_editor(
                style_node,
                prop_name,
                effective,
                true,
                tokens,
                active_token,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            )
        }
        _ => render_literal_editor(
            style_node,
            prop_name,
            effective,
            true,
            tokens,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
    };
    inspector_card(theme, card_outer_w, false, |card| {
        card.child(header).child(body)
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_theme_editor(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .w(px(card_outer_w))
        .flex_shrink_0();

    // Color tokens card
    {
        let selected_is_dark = ui_state.theme_color_is_dark.unwrap_or(preview_is_dark);
        let selected_color = ui_state
            .selected_theme_color
            .as_deref()
            .and_then(|name| tokens.colors.iter().find(|c| c.name == name))
            .or_else(|| tokens.colors.first());
        let menu_open = ui_state.theme_token_menu_open == Some(TokenCategory::Color);
        let on_toggle = Rc::clone(&callbacks.on_toggle_theme_token_menu);

        let trigger = if let Some(tok) = selected_color {
            let pair = client
                .effective_color_token(&tok.name)
                .unwrap_or(ColorPair {
                    light: tok.light.clone(),
                    dark: tok.dark.clone(),
                });
            let hex = if selected_is_dark {
                &pair.dark
            } else {
                &pair.light
            };
            let swatch = theme::parse_hex_hsla(hex).unwrap_or(theme.accent);
            let name_el: AnyElement = if let Some(entity) = inputs.entities.get("tok_name:color") {
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(entity.clone())
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(tok.name.clone())
                    .into_any_element()
            };
            div()
                .id("theme_color_trigger")
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .w_full()
                .h(px(34.0))
                .pl(px(10.0))
                .pr(px(4.0))
                .rounded(px(9.0))
                .bg(theme.recessed_fill)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(
                            div()
                                .w(px(14.0))
                                .h(px(14.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(swatch)
                                .shadow(theme.knob_shadows()),
                        )
                        .child(name_el),
                )
                .child(
                    div()
                        .id("theme_color_menu_btn")
                        .w(px(28.0))
                        .h(px(26.0))
                        .flex_shrink_0()
                        .rounded(px(7.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_toggle(TokenCategory::Color, window, cx);
                        })
                        .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
                )
        } else {
            div()
                .id("theme_color_trigger")
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .w_full()
                .h(px(34.0))
                .px(px(10.0))
                .rounded(px(9.0))
                .bg(theme.recessed_fill)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle(TokenCategory::Color, window, cx);
                })
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_tertiary)
                        .child("未追加"),
                )
                .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary))
        };

        let mode_labels = ["ライト", "ダーク"];
        let on_mode = Rc::clone(&callbacks.on_select_theme_color_mode);
        let mode_control = widgets::segmented_control(
            "theme_color_mode",
            "theme_color_mode_seg",
            &mode_labels,
            usize::from(selected_is_dark),
            card_inner_w,
            29.0,
            11.5,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                on_mode(idx == 1, window, cx);
            },
        );

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w_full()
            .child(mode_control)
            .child(trigger);

        if menu_open {
            let row_w = (card_inner_w - 8.0).max(120.0);
            let mut list = div()
                .id("theme_color_drawer")
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(3.0))
                .w_full()
                .max_h(px(180.0))
                .overflow_y_scroll()
                .track_scroll(&ui_state.theme_token_drawer_scroll)
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation());
            let active_name = selected_color.map(|c| c.name.as_str());
            for tok in &tokens.colors {
                let is_cur = active_name == Some(tok.name.as_str());
                let pair = client
                    .effective_color_token(&tok.name)
                    .unwrap_or(ColorPair {
                        light: tok.light.clone(),
                        dark: tok.dark.clone(),
                    });
                let hex = if selected_is_dark {
                    pair.dark
                } else {
                    pair.light
                };
                let swatch = theme::parse_hex_hsla(&hex).unwrap_or(theme.accent);
                let on_pick = Rc::clone(&callbacks.on_select_theme_token);
                let on_del = Rc::clone(&callbacks.on_delete_theme_token);
                let pick_name = tok.name.clone();
                let del_name = tok.name.clone();
                list = list.child(render_theme_token_option_row(
                    format!("theme_color_opt:{}", tok.name),
                    tok.name.clone(),
                    hex,
                    Some(swatch),
                    is_cur,
                    theme,
                    fonts,
                    row_w,
                    move |window, cx| {
                        on_pick(TokenCategory::Color, pick_name.clone(), window, cx);
                    },
                    move |window, cx| {
                        on_del(TokenCategory::Color, del_name.clone(), window, cx);
                    },
                ));
            }
            let on_add = Rc::clone(&callbacks.on_add_theme_token);
            body = body.child(render_theme_token_dropdown_shell(
                list,
                "theme_color_add",
                "カラーを追加",
                theme,
                move |window, cx| {
                    on_add(TokenCategory::Color, window, cx);
                },
            ));
        }

        if let Some(tok) = selected_color {
            let pair = client
                .effective_color_token(&tok.name)
                .unwrap_or(ColorPair {
                    light: tok.light.clone(),
                    dark: tok.dark.clone(),
                });
            let (mode_key, hex, other_hex) = if selected_is_dark {
                ("dark", pair.dark.clone(), pair.light.clone())
            } else {
                ("light", pair.light.clone(), pair.dark.clone())
            };
            let picker_key = format!("tok_color:theme:{mode_key}:{}", tok.name);
            let target = ColorTarget::TokenColor {
                picker_key: picker_key.clone(),
                token_name: tok.name.clone(),
                is_dark: selected_is_dark,
                other_hex,
            };
            let (h, s, v) = ui_state.sync_color_picker_external(&picker_key, &hex);
            let on_sv = Rc::clone(&callbacks.on_start_hsv_sv_drag);
            let target_sv = target.clone();
            let on_hue = Rc::clone(&callbacks.on_start_hsv_hue_drag);
            let target_hue = target;

            body = body
                .child(widgets::hsv_sv_plane(
                    format!("hsv_sv:{picker_key}"),
                    card_inner_w,
                    112.0,
                    h,
                    s,
                    v,
                    theme.is_dark,
                    move |ev, bounds, window, cx| {
                        on_sv(target_sv.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(widgets::hsv_hue_bar(
                    format!("hsv_hue:{picker_key}"),
                    card_inner_w,
                    h,
                    theme.is_dark,
                    move |ev, bounds, window, cx| {
                        on_hue(target_hue.clone(), bounds, ev, window, cx);
                    },
                ));

            let hex_key = format!("hex:{picker_key}");
            if let Some(entity) = inputs.entities.get(&hex_key) {
                body = body.child(
                    div()
                        .w_full()
                        .h(px(28.0))
                        .rounded(px(8.0))
                        .bg(theme.recessed_fill)
                        .flex()
                        .items_center()
                        .child(entity.clone()),
                );
            }
        }

        column = column.child(inspector_card(theme, card_outer_w, false, |card| {
            card.child(editor_section_title("カラー", theme))
                .child(body)
        }));
    }

    // Space & Radius token cards
    for (title, add_label, category, items) in [
        ("余白", "余白を追加", TokenCategory::Space, tokens.spaces.as_slice()),
        ("角丸", "角丸を追加", TokenCategory::Radius, tokens.radii.as_slice()),
    ] {
        let (min_v, max_v) = match category {
            TokenCategory::Space => (0.0, 64.0),
            TokenCategory::Radius => (0.0, 40.0),
            TokenCategory::Color => (0.0, 64.0),
        };
        let id_category = category.as_str();
        let selected_tok = ui_state
            .selected_theme_token(category)
            .and_then(|name| items.iter().find(|t| t.name == name))
            .or_else(|| items.first());
        let menu_open = ui_state.theme_token_menu_open == Some(category);
        let on_toggle = Rc::clone(&callbacks.on_toggle_theme_token_menu);

        let trigger = if let Some(tok) = selected_tok {
            let input_key = format!("tok_name:{id_category}");
            let name_el: AnyElement = if let Some(entity) = inputs.entities.get(&input_key) {
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(entity.clone())
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(tok.name.clone())
                    .into_any_element()
            };
            div()
                .id(SharedString::from(format!("theme_{id_category}_trigger")))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .w_full()
                .h(px(34.0))
                .pl(px(10.0))
                .pr(px(4.0))
                .rounded(px(9.0))
                .bg(theme.recessed_fill)
                .child(name_el)
                .child(
                    div()
                        .id(SharedString::from(format!("theme_{id_category}_menu_btn")))
                        .w(px(28.0))
                        .h(px(26.0))
                        .flex_shrink_0()
                        .rounded(px(7.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_toggle(category, window, cx);
                        })
                        .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
                )
        } else {
            div()
                .id(SharedString::from(format!("theme_{id_category}_trigger")))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .w_full()
                .h(px(34.0))
                .px(px(10.0))
                .rounded(px(9.0))
                .bg(theme.recessed_fill)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle(category, window, cx);
                })
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_tertiary)
                        .child("未追加"),
                )
                .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary))
        };

        let mut body = div().flex().flex_col().gap(px(8.0)).w_full().child(trigger);

        if menu_open {
            let row_w = (card_inner_w - 8.0).max(120.0);
            let mut list = div()
                .id(SharedString::from(format!("theme_{id_category}_drawer")))
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(3.0))
                .w_full()
                .max_h(px(180.0))
                .overflow_y_scroll()
                .track_scroll(&ui_state.theme_token_drawer_scroll)
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation());
            let active_name = selected_tok.map(|t| t.name.as_str());
            for tok in items {
                let is_cur = active_name == Some(tok.name.as_str());
                let val = client
                    .effective_number_token(category, &tok.name)
                    .unwrap_or(tok.value)
                    .clamp(min_v, max_v);
                let on_pick = Rc::clone(&callbacks.on_select_theme_token);
                let on_del = Rc::clone(&callbacks.on_delete_theme_token);
                let pick_name = tok.name.clone();
                let del_name = tok.name.clone();
                list = list.child(render_theme_token_option_row(
                    format!("theme_{id_category}_opt:{}", tok.name),
                    tok.name.clone(),
                    format!("{} pt", val.round() as i64),
                    None,
                    is_cur,
                    theme,
                    fonts,
                    row_w,
                    move |window, cx| {
                        on_pick(category, pick_name.clone(), window, cx);
                    },
                    move |window, cx| {
                        on_del(category, del_name.clone(), window, cx);
                    },
                ));
            }
            let on_add = Rc::clone(&callbacks.on_add_theme_token);
            body = body.child(render_theme_token_dropdown_shell(
                list,
                format!("theme_{id_category}_add"),
                add_label,
                theme,
                move |window, cx| {
                    on_add(category, window, cx);
                },
            ));
        }

        if let Some(tok) = selected_tok {
            let value = client
                .effective_number_token(category, &tok.name)
                .unwrap_or(tok.value)
                .clamp(min_v, max_v);
            let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
            let target = SliderTarget::TokenNumber {
                category,
                token_name: tok.name.clone(),
                min: min_v,
                max: max_v,
            };
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .w_full()
                    .child(widgets::swiftui_slider(
                        format!("theme_num:{id_category}:{}", tok.name),
                        (card_inner_w - 50.0).max(70.0),
                        value,
                        min_v,
                        max_v,
                        None,
                        true,
                        theme,
                        move |ev, bounds, window, cx| {
                            on_drag(target.clone(), bounds, ev, window, cx);
                        },
                    ))
                    .child(
                        div()
                            .w(px(42.0))
                            .flex()
                            .justify_end()
                            .font_family(fonts.mono())
                            .text_size(px(11.5))
                            .text_color(theme.text_secondary)
                            .child(format!("{} pt", value.round() as i64)),
                    ),
            );
        }

        column = column.child(inspector_card(theme, card_outer_w, false, |card| {
            card.child(editor_section_title(title, theme))
                .child(body)
        }));
    }

    column.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_theme_token_option_row(
    id: String,
    label: String,
    value_text: String,
    swatch: Option<gpui::Hsla>,
    selected: bool,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    row_w: f32,
    on_pick: impl Fn(&mut Window, &mut gpui::App) + 'static,
    on_delete: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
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
    let val_fg = if selected {
        gpui::Hsla {
            a: 0.85,
            ..theme.on_accent
        }
    } else {
        theme.text_secondary
    };
    let del_fg = if selected {
        gpui::Hsla {
            a: 0.82,
            ..theme.on_accent
        }
    } else {
        theme.text_tertiary
    };
    let del_id = format!("{id}:del");

    let mut left = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .flex_1()
        .min_w_0();
    if let Some(color) = swatch {
        left = left.child(
            div()
                .w(px(11.0))
                .h(px(11.0))
                .flex_shrink_0()
                .rounded_full()
                .bg(color)
                .shadow(theme.pill_shadows()),
        );
    }
    left = left.child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(11.5))
            .font_weight(if selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(fg)
            .child(label),
    );

    let mut row = div()
        .id(SharedString::from(id))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .flex_shrink_0()
        .gap(px(6.0))
        .w(px(row_w))
        .h(px(29.0))
        .pl(px(9.0))
        .pr(px(4.0))
        .rounded(px(8.0))
        .bg(base_fill)
        .overflow_hidden()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_pick(window, cx);
        })
        .child(left)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .flex_shrink_0()
                .child(
                    div()
                        .font_family(fonts.mono())
                        .text_size(px(10.5))
                        .text_color(val_fg)
                        .child(value_text),
                )
                .child(
                    div()
                        .id(SharedString::from(del_id))
                        .w(px(22.0))
                        .h(px(22.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_delete(window, cx);
                        })
                        .child(lucide_icon(Icon::Trash, 11.5, del_fg)),
                ),
        );
    if selected {
        row = row.shadow(theme.pill_shadows());
    }
    row.into_any_element()
}

fn render_theme_token_dropdown_shell(
    list: gpui::Stateful<gpui::Div>,
    add_id: impl Into<SharedString>,
    add_label: &'static str,
    theme: &ResolvedTheme,
    on_add: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .w_full()
        .p(px(4.0))
        .rounded(px(9.0))
        .bg(theme.recessed_fill)
        .child(list)
        .child(
            div()
                .id(add_id.into())
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .w_full()
                .h(px(28.0))
                .rounded(px(7.0))
                .bg(theme.control_fill)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_primary)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_add(window, cx);
                })
                .child(lucide_icon(Icon::Plus, 12.0, theme.text_secondary))
                .child(add_label),
        )
        .into_any_element()
}

pub(super) fn render_assets_editor(
    tokens: &TokensSnapshot,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_outer_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut column = div().flex().flex_col().gap(px(10.0)).w_full();

    // Card 1: Registered assets
    let mut list_body = div().flex().flex_col().gap(px(8.0)).w_full();
    if tokens.assets.is_empty() {
        list_body = list_body.child(
            div()
                .py(px(12.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .text_color(theme.text_tertiary)
                .child("登録済みアセットなし"),
        );
    } else {
        for asset in &tokens.assets {
            let usage = tokens
                .usage_counts
                .get(&format!(":asset/{}", asset.name))
                .copied()
                .unwrap_or(0);
            let thumb: AnyElement = if asset.exists
                && let Some(resolved) = asset.resolved_path.as_deref()
            {
                let path = std::path::PathBuf::from(resolved);
                if path.is_file() {
                    div()
                        .w(px(36.0))
                        .h(px(36.0))
                        .flex_shrink_0()
                        .rounded(px(7.0))
                        .overflow_hidden()
                        .bg(theme.control_fill)
                        .child(
                            gpui::img(path)
                                .w_full()
                                .h_full()
                                .rounded(px(7.0))
                                .object_fit(gpui::ObjectFit::Cover),
                        )
                        .into_any_element()
                } else {
                    div()
                        .w(px(36.0))
                        .h(px(36.0))
                        .flex_shrink_0()
                        .rounded(px(7.0))
                        .bg(theme.control_fill)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(catalog_icon("image", 16.0, theme.text_tertiary))
                        .into_any_element()
                }
            } else {
                div()
                    .w(px(36.0))
                    .h(px(36.0))
                    .flex_shrink_0()
                    .rounded(px(7.0))
                    .bg(theme.control_fill)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(catalog_icon("image", 16.0, theme.text_tertiary))
                    .into_any_element()
            };

            let mut header_row = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .min_w_0()
                        .flex_1()
                        .child(thumb)
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(asset.name.clone()),
                        ),
                );

            let mut right_group = div().flex().flex_row().items_center().gap(px(6.0));
            if usage > 0 {
                right_group = right_group.child(
                    div()
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .bg(theme.recessed_fill)
                        .font_family(fonts.mono())
                        .text_size(px(10.5))
                        .text_color(theme.text_secondary)
                        .child(format!("{usage}")),
                );
            } else {
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let del_name = asset.name.clone();
                right_group = right_group.child(
                    div()
                        .id(SharedString::from(format!("asset_del:{}", asset.name)))
                        .w(px(24.0))
                        .h(px(24.0))
                        .rounded(px(6.0))
                        .bg(theme.recessed_fill)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_commit(
                                vec![RewriteOp::Remove {
                                    target: refinel_core::RemoveTarget::Asset,
                                    name: del_name.clone(),
                                    screen_name: None,
                                    category: None,
                                    shared: false,
                                }],
                                window,
                                cx,
                            );
                        })
                        .child(lucide_icon(Icon::Trash, 12.5, theme.text_secondary)),
                );
            }
            header_row = header_row.child(right_group);

            let path_key = format!("asset_path:{}", asset.name);
            let mut item_col = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .w_full()
                .p(px(8.0))
                .rounded(px(9.0))
                .bg(theme.recessed_fill)
                .child(header_row);

            if let Some(input_entity) = inputs.entities.get(&path_key) {
                item_col = item_col.child(
                    div()
                        .w_full()
                        .rounded(px(7.0))
                        .bg(theme.card_surface)
                        .child(input_entity.clone()),
                );
            }
            list_body = list_body.child(item_col);
        }
    }

    column = column.child(inspector_card(theme, card_outer_w, false, |card| {
        card.child(editor_section_title("登録済み", theme))
            .child(list_body)
    }));

    // Card 2: Register new asset
    let new_name = inputs
        .drafts
        .get("asset_new_name")
        .cloned()
        .unwrap_or_default();
    let new_path = inputs
        .drafts
        .get("asset_new_path")
        .cloned()
        .unwrap_or_default();
    let can_add = !new_name.trim().is_empty()
        && refinel_core::validate_asset_path(new_path.trim()).is_ok();
    let on_add = Rc::clone(&callbacks.on_commit_ops);
    let add_name = new_name.trim().to_string();
    let add_path = new_path.trim().to_string();

    let mut form = div().flex().flex_col().gap(px(8.0)).w_full();
    if let Some(name_input) = inputs.entities.get("asset_new_name") {
        form = form.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.text_secondary)
                        .child("名前"),
                )
                .child(
                    div()
                        .w_full()
                        .rounded(px(7.0))
                        .bg(theme.recessed_fill)
                        .child(name_input.clone()),
                ),
        );
    }
    if let Some(path_input) = inputs.entities.get("asset_new_path") {
        form = form.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.text_secondary)
                        .child("ファイルパス"),
                )
                .child(
                    div()
                        .w_full()
                        .rounded(px(7.0))
                        .bg(theme.recessed_fill)
                        .child(path_input.clone()),
                ),
        );
    }
    let mut add_btn = div()
        .id("asset_add_btn")
        .w_full()
        .h(px(30.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(if can_add {
            theme.accent
        } else {
            theme.recessed_fill
        })
        .text_color(if can_add {
            gpui::white()
        } else {
            theme.text_tertiary
        })
        .child("アセットを追加");
    if can_add {
        add_btn = add_btn
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_add(
                    vec![RewriteOp::Upsert {
                        spec: refinel_core::UpsertTarget::Asset {
                            name: add_name.clone(),
                            path: add_path.clone(),
                        },
                    }],
                    window,
                    cx,
                );
            });
    }
    form = form.child(add_btn);

    column = column.child(inspector_card(theme, card_outer_w, false, |card| {
        card.child(editor_section_title("新規追加", theme))
            .child(form)
    }));

    column.into_any_element()
}

