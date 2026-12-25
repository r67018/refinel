use super::*;

/// Collects desired text-input descriptors needed by the currently selected node in the Inspector,
/// so `StudioView` can keep GPUI `Entity<StudioTextInput>` instances up to date.
#[derive(Debug, Clone)]
pub struct InspectorInputSpec {
    pub key: String,
    pub initial_value: String,
    pub placeholder: String,
    pub monospace: bool,
    pub align_right: bool,
    pub sync_from_external: bool,
    pub multiline: bool,
    pub max_lines: usize,
}

pub fn collect_inspector_input_specs(
    client: &StudioClientState,
    ui_state: &InspectorUiState,
    is_dark: bool,
) -> Vec<InspectorInputSpec> {
    let mut specs = Vec::new();
    let Some(snapshot) = client.snapshot.as_ref() else {
        return specs;
    };
    match client.left_drawer {
        LeftDrawerKind::Styles => {
            collect_style_input_specs(client, &snapshot.tokens, ui_state, is_dark, &mut specs);
        }
        LeftDrawerKind::Theme => {
            collect_theme_input_specs(client, &snapshot.tokens, ui_state, is_dark, &mut specs);
        }
        LeftDrawerKind::Assets => {
            collect_assets_input_specs(&snapshot.tokens, &mut specs);
        }
        LeftDrawerKind::None | LeftDrawerKind::Screens | LeftDrawerKind::Components => {}
    }
    let Some(raw_node) = client.selected_node() else {
        if let Some(comp_name) = client.active_component_name()
            && let Some(comp) = snapshot
                .tokens
                .components
                .iter()
                .find(|c| c.name == comp_name)
        {
            let active_params = client.active_component_params();
            for param in &comp.params {
                if matches!(param.kind.as_str(), "action" | "bool") {
                    continue;
                }
                let raw_initial = active_params
                    .get(&param.name)
                    .map(|v| v.to_display_string())
                    .or_else(|| param.default_preview.clone())
                    .unwrap_or_default();
                let initial_value = raw_initial
                    .strip_prefix(":color/")
                    .or_else(|| raw_initial.strip_prefix(":space/"))
                    .or_else(|| raw_initial.strip_prefix(":radius/"))
                    .unwrap_or(&raw_initial)
                    .to_string();
                specs.push(InspectorInputSpec {
                    key: format!("comp_param:{comp_name}:{}", param.name),
                    initial_value,
                    placeholder: param.name.clone(),
                    monospace: matches!(
                        param.kind.as_str(),
                        "int" | "float" | "color" | "space" | "radius"
                    ),
                    align_right: false,
                    sync_from_external: false,
                    multiline: false,
                    max_lines: 1,
                });
            }
        }
        return specs;
    };
    let selected_state = ui_state.active_node_state(raw_node);
    let base_edit_id = editable_node_id(raw_node).to_string();
    let (base_edit_node, _) = resolve_editing_node(raw_node, None);
    let (state_edit_node, state_overridden_props) = if selected_state.is_some() {
        let (snode, overridden) = resolve_editing_node(raw_node, selected_state.as_deref());
        (Some(snode), overridden)
    } else {
        (None, None)
    };
    let is_root = !client.is_component_tab_active() && client.is_root_node(&raw_node.id);

    let (node, slots) = if let (Some(sname), Some(snode)) =
        (selected_state.as_deref(), state_edit_node.as_ref())
    {
        let pending_cond = ui_state
            .pending_responsive_state
            .as_ref()
            .filter(|p| p.matches(&base_edit_id, sname))
            .map(|p| p.condition);
        let state_cond = ui_state
            .live_state_bp
            .get(&(base_edit_id.clone(), sname.to_string()))
            .copied()
            .or(pending_cond)
            .or_else(|| {
                raw_node
                    .states
                    .iter()
                    .find(|s| s.name == sname)
                    .and_then(|s| ViewportCondition::parse(&s.condition_source))
            });
        if let Some(cond) = state_cond {
            match cond {
                ViewportCondition::Below { width, .. }
                | ViewportCondition::AtLeast { width, .. } => {
                    specs.push(InspectorInputSpec {
                        key: format!("state_vp:{base_edit_id}:{sname}:w"),
                        initial_value: format!("{}", width.round() as i64),
                        placeholder: "600".to_string(),
                        monospace: true,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                ViewportCondition::Between { min, max, .. } => {
                    specs.push(InspectorInputSpec {
                        key: format!("state_vp:{base_edit_id}:{sname}:min"),
                        initial_value: format!("{}", min.round() as i64),
                        placeholder: "600".to_string(),
                        monospace: true,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                    specs.push(InspectorInputSpec {
                        key: format!("state_vp:{base_edit_id}:{sname}:max"),
                        initial_value: format!("{}", max.round() as i64),
                        placeholder: "960".to_string(),
                        monospace: true,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
            }
        }
        let empty = HashSet::new();
        let overridden_set = state_overridden_props.as_ref().unwrap_or(&empty);
        (
            snode,
            state_override_slots(
                snode,
                overridden_set,
                &ui_state.armed_state_overrides,
                &base_edit_id,
                sname,
                is_root,
            ),
        )
    } else {
        let active_cat = ui_state.active_category.resolve_for_kind(&raw_node.kind);
        if active_cat == InspectorCategory::Motion {
            collect_motion_input_specs(client, &base_edit_node, ui_state, &mut specs);
            return specs;
        }
        if active_cat == InspectorCategory::Layout {
            if base_edit_node.kind == "grid" {
                for gap_prop in ["column-gap", "row-gap"] {
                    let existing = base_edit_node
                        .props
                        .iter()
                        .find(|p| p.name == gap_prop)
                        .cloned();
                    if matches!(
                        existing.as_ref().map(|p| &p.provenance),
                        Some(PropProvenance::Expression { .. })
                    ) {
                        continue;
                    }
                    let slot = PropertySlot {
                        name: gap_prop.to_string(),
                        prop: existing,
                    };
                    let has_live = live_override_value(client, &base_edit_node, gap_prop).is_some();
                    let is_set = slot.prop.is_some() || has_live;
                    let eff = effective_slot_value(client, &base_edit_node, &slot, is_dark);
                    let val_str = match &eff {
                        ResolvedPropValue::Number { value } => format_number(*value),
                        _ => "0".to_string(),
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{gap_prop}", base_edit_node.id),
                        initial_value: if is_set { val_str } else { String::new() },
                        placeholder: "自動".to_string(),
                        monospace: is_set,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
            }
            for prefix in ["padding", "margin"] {
                if prefix == "padding" && base_edit_node.kind == "divider" {
                    continue;
                }
                if !is_per_side_spacing(client, &base_edit_node, prefix) {
                    continue;
                }
                let edge_vals = resolve_spacing_side_values(client, &base_edit_node, prefix);
                let (side_props, _, _) = spacing_edge_props(prefix);
                for (side_prop, resolved_val) in side_props.into_iter().zip(edge_vals) {
                    let existing = base_edit_node.props.iter().find(|p| p.name == side_prop);
                    if matches!(
                        existing.map(|p| &p.provenance),
                        Some(PropProvenance::Expression { .. })
                    ) {
                        continue;
                    }
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{side_prop}", base_edit_node.id),
                        initial_value: format_number(resolved_val),
                        placeholder: "0".to_string(),
                        monospace: true,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
            }
            if !is_root
                && !matches!(
                    base_edit_node.kind.as_str(),
                    "sheet" | "dialog" | "tab" | "option"
                )
            {
                let extra_constraints: &[&str] = if base_edit_node.kind == "image" {
                    &["min-width", "max-width", "min-height", "max-height"]
                } else {
                    &[
                        "min-width",
                        "max-width",
                        "min-height",
                        "max-height",
                        "aspect-ratio",
                    ]
                };
                for &cprop in extra_constraints {
                    let existing = base_edit_node
                        .props
                        .iter()
                        .find(|p| p.name == cprop)
                        .cloned();
                    let has_live = live_override_value(client, &base_edit_node, cprop).is_some();
                    if existing.is_none() && !has_live {
                        continue;
                    }
                    if matches!(
                        existing.as_ref().map(|p| &p.provenance),
                        Some(PropProvenance::Expression { .. })
                    ) {
                        continue;
                    }
                    let slot = PropertySlot {
                        name: cprop.to_string(),
                        prop: existing,
                    };
                    let eff = effective_slot_value(client, &base_edit_node, &slot, is_dark);
                    let val_str = if cprop == "aspect-ratio" {
                        match &eff {
                            ResolvedPropValue::Number { value } => {
                                format_aspect_ratio_display(*value)
                            }
                            _ => "16:9".to_string(),
                        }
                    } else {
                        match &eff {
                            ResolvedPropValue::Number { value }
                            | ResolvedPropValue::Percent { value } => format_number(*value),
                            _ => "0".to_string(),
                        }
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{cprop}", base_edit_node.id),
                        initial_value: val_str,
                        placeholder: if cprop == "aspect-ratio" {
                            "16:9".to_string()
                        } else {
                            "0".to_string()
                        },
                        monospace: true,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
            }
        }
        if active_cat == InspectorCategory::Appearance
            && standard_category_props(&base_edit_node.kind, InspectorCategory::Appearance)
                .contains(&"shadow")
            && has_active_shadow(client, &base_edit_node)
        {
            for (sprop, default_placeholder) in [
                ("shadow-x", "0"),
                ("shadow-y", "4"),
                ("shadow-blur", "12"),
                ("shadow-spread", "0"),
            ] {
                let existing = base_edit_node
                    .props
                    .iter()
                    .find(|p| p.name == sprop)
                    .cloned();
                if matches!(
                    existing.as_ref().map(|p| &p.provenance),
                    Some(PropProvenance::Expression { .. })
                ) {
                    continue;
                }
                let has_live = live_override_value(client, &base_edit_node, sprop).is_some();
                let is_set = existing.is_some() || has_live;
                let slot = PropertySlot {
                    name: sprop.to_string(),
                    prop: existing,
                };
                let eff = effective_slot_value(client, &base_edit_node, &slot, is_dark);
                let val_str = match &eff {
                    ResolvedPropValue::Number { value } => format_number(*value),
                    _ => default_placeholder.to_string(),
                };
                specs.push(InspectorInputSpec {
                    key: format!("num:{}:{sprop}", base_edit_node.id),
                    initial_value: if is_set { val_str } else { String::new() },
                    placeholder: default_placeholder.to_string(),
                    monospace: true,
                    align_right: true,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            }
            let sc_existing = base_edit_node
                .props
                .iter()
                .find(|p| p.name == "shadow-color")
                .cloned();
            let sc_has_live =
                live_override_value(client, &base_edit_node, "shadow-color").is_some();
            let sc_is_set = sc_existing.is_some() || sc_has_live;
            let sc_slot = PropertySlot {
                name: "shadow-color".to_string(),
                prop: sc_existing.clone(),
            };
            let sc_eff = effective_slot_value(client, &base_edit_node, &sc_slot, is_dark);
            let sc_is_color_tok = matches!(
                sc_existing.as_ref().map(|p| &p.provenance),
                Some(PropProvenance::Token { category, .. }) if category == "color"
            );
            let pk = if sc_is_color_tok {
                format!("detach_color:{}:shadow-color", base_edit_node.id)
            } else {
                format!("lit_color:{}:shadow-color", base_edit_node.id)
            };
            if ui_state.expanded_color_pickers.contains(&pk) {
                let hex = extract_hex(&sc_eff, is_dark)
                    .unwrap_or("#000000")
                    .to_string();
                let (initial_value, placeholder) = if sc_is_set || sc_is_color_tok {
                    (hex, "#000000".to_string())
                } else {
                    (String::new(), hex)
                };
                specs.push(InspectorInputSpec {
                    key: format!("hex:{pk}"),
                    initial_value,
                    placeholder,
                    monospace: true,
                    align_right: false,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            }
        }
        let in_flex_stack = !is_root && parent_is_flex_stack(&snapshot.tree, &raw_node.id);
        (
            &base_edit_node,
            category_prop_slots_with_context(&base_edit_node, active_cat, is_root, in_flex_stack),
        )
    };

    for slot in slots {
        let has_live = live_override_value(client, node, &slot.name).is_some();
        let is_set_or_live = slot.prop.is_some() || has_live;
        let effective = effective_slot_value(client, node, &slot, is_dark);
        let spec_node_id = node.id.clone();
        let is_literal_like = match slot.prop.as_ref().map(|p| &p.provenance) {
            None | Some(PropProvenance::Literal { .. }) => true,
            Some(PropProvenance::Token { category, .. }) => {
                matches!(category.as_str(), "style" | "asset")
            }
            _ => false,
        };

        if is_literal_like {
            match slot.name.as_str() {
                "font" => {
                    let custom = match &effective {
                        ResolvedPropValue::String { value } => value.trim().to_string(),
                        _ => String::new(),
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("font_custom:{}:{}", spec_node_id, slot.name),
                        initial_value: custom,
                        placeholder: "フォントを検索".to_string(),
                        monospace: false,
                        align_right: false,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                "icon" => {
                    if ui_state.icon_menu_open_key.as_deref()
                        == Some(format!("{}:{}", spec_node_id, slot.name).as_str())
                    {
                        specs.push(InspectorInputSpec {
                            key: format!("icon_search:{}:{}", spec_node_id, slot.name),
                            initial_value: String::new(),
                            placeholder: "アイコンを検索".to_string(),
                            monospace: false,
                            align_right: false,
                            sync_from_external: false,
                            multiline: false,
                            max_lines: 1,
                        });
                    }
                }
                "duration" | "delay" => {
                    let val_str = match &effective {
                        ResolvedPropValue::Number { value } => format_number(*value),
                        _ => "0".to_string(),
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{}", spec_node_id, slot.name),
                        initial_value: if is_set_or_live {
                            val_str
                        } else {
                            String::new()
                        },
                        placeholder: if slot.name == "duration" {
                            "340".to_string()
                        } else {
                            "0".to_string()
                        },
                        monospace: true,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                "width" | "height" => {
                    if is_set_or_live {
                        let value = match &effective {
                            ResolvedPropValue::Number { value }
                            | ResolvedPropValue::Percent { value } => Some(*value),
                            _ => None,
                        };
                        if let Some(value) = value {
                            specs.push(InspectorInputSpec {
                                key: format!("num:{}:{}", spec_node_id, slot.name),
                                initial_value: format_number(value),
                                placeholder: "0".to_string(),
                                monospace: true,
                                align_right: true,
                                sync_from_external: true,
                                multiline: false,
                                max_lines: 1,
                            });
                        }
                    }
                }
                "aspect-ratio" => {
                    let val_str = match &effective {
                        ResolvedPropValue::Number { value } => format_aspect_ratio_display(*value),
                        _ => "16:9".to_string(),
                    };
                    let (initial_value, placeholder) = if is_set_or_live {
                        (val_str, "16:9".to_string())
                    } else {
                        (String::new(), "自動".to_string())
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{}", spec_node_id, slot.name),
                        initial_value,
                        placeholder,
                        monospace: is_set_or_live,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                "size"
                | "padding"
                | "padding-x"
                | "padding-y"
                | "padding-top"
                | "padding-right"
                | "padding-bottom"
                | "padding-left"
                | "margin"
                | "margin-x"
                | "margin-y"
                | "margin-top"
                | "margin-right"
                | "margin-bottom"
                | "margin-left"
                | "z-index"
                | "gap"
                | "column-gap"
                | "row-gap"
                | "columns"
                | "min-width"
                | "max-width"
                | "min-height"
                | "max-height"
                | "radius"
                | "radius-top"
                | "radius-bottom"
                | "radius-top-left"
                | "radius-top-right"
                | "radius-bottom-right"
                | "radius-bottom-left"
                | "shadow"
                | "shadow-x"
                | "shadow-y"
                | "shadow-blur"
                | "shadow-spread"
                | "flex"
                | "border"
                | "border-top"
                | "border-right"
                | "border-bottom"
                | "border-left"
                | "thickness"
                | "rows"
                | "step"
                | "opacity"
                | "scale"
                | "rotate"
                | "backdrop-blur"
                | "blur"
                | "line-height"
                | "letter-spacing"
                | "max-lines" => {
                    if selected_state.is_none()
                        && matches!(slot.name.as_str(), "padding" | "margin")
                        && is_per_side_spacing(client, node, &slot.name)
                    {
                        continue;
                    }
                    let val_str = match slot.name.as_str() {
                        "opacity" => format_number(opacity_as_ui_percent(&effective).round()),
                        "scale" => format_number(scale_as_ui_percent(&effective).round()),
                        _ => match &effective {
                            ResolvedPropValue::Number { value }
                            | ResolvedPropValue::Percent { value } => format_number(*value),
                            _ => "0".to_string(),
                        },
                    };
                    let (initial_value, placeholder) = if is_set_or_live {
                        (val_str, "0".to_string())
                    } else if slot.name == "opacity" || slot.name == "scale" {
                        (String::new(), "100".to_string())
                    } else if matches!(
                        slot.name.as_str(),
                        "shadow"
                            | "shadow-x"
                            | "shadow-spread"
                            | "rotate"
                            | "backdrop-blur"
                            | "blur"
                            | "letter-spacing"
                    ) {
                        (String::new(), "0".to_string())
                    } else if slot.name == "shadow-y" {
                        (String::new(), "4".to_string())
                    } else if slot.name == "shadow-blur" {
                        (String::new(), "12".to_string())
                    } else {
                        (String::new(), "自動".to_string())
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{}", spec_node_id, slot.name),
                        initial_value,
                        placeholder,
                        monospace: is_set_or_live,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                "min" | "max" if node.kind == "slider" => {
                    let val_str = match &effective {
                        ResolvedPropValue::Number { value } => format_number(*value),
                        _ => if slot.name == "min" { "0" } else { "100" }.to_string(),
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{}", spec_node_id, slot.name),
                        initial_value: if is_set_or_live {
                            val_str
                        } else {
                            String::new()
                        },
                        placeholder: if slot.name == "min" { "0" } else { "100" }.to_string(),
                        monospace: true,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                "bg" | "color" | "border-color" | "accent" | "shadow-color" => {
                    let grad_stops = match &effective {
                        ResolvedPropValue::LinearGradient { stops, .. }
                        | ResolvedPropValue::RadialGradient { stops } => Some(stops.as_slice()),
                        _ => None,
                    };
                    if let Some(stops) = grad_stops {
                        let grad_key = format!("{}:{}", spec_node_id, slot.name);
                        let sel_idx = ui_state
                            .selected_gradient_stop
                            .get(&grad_key)
                            .copied()
                            .unwrap_or(0)
                            .min(stops.len().saturating_sub(1));
                        let pk = format!("grad_stop:{}:{}:{}", spec_node_id, slot.name, sel_idx);
                        if ui_state.expanded_color_pickers.contains(&pk)
                            && let Some(stop) = stops.get(sel_idx)
                        {
                            let hex = if is_dark { &stop.dark } else { &stop.light }.clone();
                            specs.push(InspectorInputSpec {
                                key: format!("hex:{pk}"),
                                initial_value: hex,
                                placeholder: "#2563EB".to_string(),
                                monospace: true,
                                align_right: false,
                                sync_from_external: true,
                                multiline: false,
                                max_lines: 1,
                            });
                        }
                    } else {
                        let pk = format!("lit_color:{}:{}", spec_node_id, slot.name);
                        if ui_state.expanded_color_pickers.contains(&pk) {
                            let fallback_hex = if slot.name == "shadow-color" {
                                "#000000"
                            } else {
                                "#2563EB"
                            };
                            let hex = extract_hex(&effective, is_dark)
                                .unwrap_or(fallback_hex)
                                .to_string();
                            let (initial_value, placeholder) = if is_set_or_live {
                                (hex, fallback_hex.to_string())
                            } else {
                                (String::new(), hex)
                            };
                            specs.push(InspectorInputSpec {
                                key: format!("hex:{pk}"),
                                initial_value,
                                placeholder,
                                monospace: true,
                                align_right: false,
                                sync_from_external: true,
                                multiline: false,
                                max_lines: 1,
                            });
                        }
                    }
                }
                "src" => {
                    let initial_value = match &effective {
                        ResolvedPropValue::Asset { path, .. } => path.clone(),
                        ResolvedPropValue::String { value } => value.clone(),
                        _ => String::new(),
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("str:{}:src", spec_node_id),
                        initial_value: if is_set_or_live {
                            initial_value
                        } else {
                            String::new()
                        },
                        placeholder: "assets/photo.png".to_string(),
                        monospace: true,
                        align_right: false,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                _ => {
                    if let ResolvedPropValue::String { value } = &effective {
                        let placeholder = if slot.name == "placeholder" {
                            "プレースホルダ"
                        } else {
                            "テキスト"
                        };
                        specs.push(InspectorInputSpec {
                            key: format!("str:{}:{}", spec_node_id, slot.name),
                            initial_value: if is_set_or_live {
                                value.clone()
                            } else {
                                String::new()
                            },
                            placeholder: placeholder.to_string(),
                            monospace: false,
                            align_right: false,
                            sync_from_external: true,
                            multiline: false,
                            max_lines: 1,
                        });
                    }
                }
            }
        } else if let Some(PropProvenance::Token { category, .. }) =
            slot.prop.as_ref().map(|p| &p.provenance)
            && category == "color"
        {
            let pk = format!("detach_color:{}:{}", node.id, slot.name);
            if ui_state.expanded_color_pickers.contains(&pk) {
                let hex = extract_hex(&effective, is_dark)
                    .unwrap_or("#2563EB")
                    .to_string();
                specs.push(InspectorInputSpec {
                    key: format!("hex:{pk}"),
                    initial_value: hex,
                    placeholder: "#2563EB".to_string(),
                    monospace: true,
                    align_right: false,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            }
        }
    }

    // Extra inputs for composite cards (Effects, Transform, Individual Border/Radius, Typography)
    // in base-state category tabs.
    if selected_state.is_none() {
        let active_cat = ui_state.active_category.resolve_for_kind(&raw_node.kind);
        let spec_node_id = node.id.clone();
        let push_extra_num =
            |specs: &mut Vec<InspectorInputSpec>, prop_name: &str, placeholder: &str| {
                let key = format!("num:{spec_node_id}:{prop_name}");
                if specs.iter().any(|s| s.key == key) {
                    return;
                }
                let fallback_props: &[&str] = match prop_name {
                    "radius-top-left" | "radius-top-right" => &[prop_name, "radius-top", "radius"],
                    "radius-bottom-left" | "radius-bottom-right" => {
                        &[prop_name, "radius-bottom", "radius"]
                    }
                    "border-top" | "border-right" | "border-bottom" | "border-left" => {
                        &[prop_name, "border"]
                    }
                    _ => &[prop_name],
                };
                let mut resolved_prop_name = prop_name;
                let mut existing = None;
                let mut has_live = false;
                for cand in fallback_props {
                    let ex = node.props.iter().find(|p| p.name == *cand).cloned();
                    let hl = live_override_value(client, node, cand).is_some();
                    if ex.is_some() || hl {
                        resolved_prop_name = cand;
                        existing = ex;
                        has_live = hl;
                        break;
                    }
                }
                let is_set = existing.is_some() || has_live;
                let eff = effective_slot_value(
                    client,
                    node,
                    &PropertySlot {
                        name: resolved_prop_name.to_string(),
                        prop: existing,
                    },
                    is_dark,
                );
                let initial_value = if is_set {
                    match prop_name {
                        "opacity" => format_number(opacity_as_ui_percent(&eff).round()),
                        "scale" => format_number(scale_as_ui_percent(&eff).round()),
                        _ => match &eff {
                            ResolvedPropValue::Number { value }
                            | ResolvedPropValue::Percent { value } => format_number(*value),
                            _ => String::new(),
                        },
                    }
                } else {
                    String::new()
                };
                specs.push(InspectorInputSpec {
                    key,
                    initial_value,
                    placeholder: placeholder.to_string(),
                    monospace: is_set,
                    align_right: true,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            };

        match active_cat {
            InspectorCategory::Appearance => {
                if node_supports_effects(&node.kind) {
                    push_extra_num(&mut specs, "opacity", "100");
                    if node_supports_backdrop_blur(&node.kind) {
                        push_extra_num(&mut specs, "backdrop-blur", "0");
                    }
                    push_extra_num(&mut specs, "blur", "0");
                }
                if node_supports_individual_border(&node.kind)
                    && is_border_individual_mode(node, ui_state)
                {
                    for side in ["border-top", "border-right", "border-bottom", "border-left"] {
                        push_extra_num(&mut specs, side, "0");
                    }
                }
                if node_supports_individual_radius(&node.kind)
                    && is_radius_individual_mode(node, ui_state)
                {
                    for corner in [
                        "radius-top-left",
                        "radius-top-right",
                        "radius-bottom-right",
                        "radius-bottom-left",
                    ] {
                        push_extra_num(&mut specs, corner, "0");
                    }
                }
            }
            InspectorCategory::Layout => {
                if !is_root && node_supports_transform(&node.kind) {
                    push_extra_num(&mut specs, "scale", "100");
                    push_extra_num(&mut specs, "rotate", "0");
                }
            }
            InspectorCategory::Text => {
                if node_supports_typography_details(&node.kind) {
                    push_extra_num(&mut specs, "line-height", "自動");
                    push_extra_num(&mut specs, "letter-spacing", "0");
                }
                if node.kind == "text" {
                    push_extra_num(&mut specs, "max-lines", "1");
                }
            }
            InspectorCategory::Motion => {}
        }
    }

    specs
}

pub(super) fn collect_style_input_specs(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    ui_state: &InspectorUiState,
    is_dark: bool,
    specs: &mut Vec<InspectorInputSpec>,
) {
    if tokens.styles.is_empty() {
        return;
    }
    let style_name = ui_state
        .selected_style
        .as_deref()
        .filter(|name| tokens.styles.iter().any(|s| s == name))
        .or_else(|| tokens.styles.first().map(String::as_str))
        .unwrap_or("");
    if style_name.is_empty() {
        return;
    }
    let defs = parse_style_defs(client);
    let Some(def) = defs.iter().find(|style| style.name == style_name) else {
        return;
    };
    let style_node_id = style_target_node_id(style_name);
    for prop in &def.props {
        let effective = resolve_style_prop(client, tokens, style_name, prop);
        match prop.name.as_str() {
            "font" => {
                let custom = match &effective {
                    ResolvedPropValue::String { value } => value.trim().to_string(),
                    _ => String::new(),
                };
                specs.push(InspectorInputSpec {
                    key: format!("font_custom:{style_node_id}:font"),
                    initial_value: custom,
                    placeholder: "フォントを検索".to_string(),
                    monospace: false,
                    align_right: false,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            }
            "icon" => {
                if ui_state.icon_menu_open_key.as_deref()
                    == Some(format!("{style_node_id}:icon").as_str())
                {
                    specs.push(InspectorInputSpec {
                        key: format!("icon_search:{style_node_id}:icon"),
                        initial_value: String::new(),
                        placeholder: "アイコンを検索".to_string(),
                        monospace: false,
                        align_right: false,
                        sync_from_external: false,
                        multiline: false,
                        max_lines: 1,
                    });
                }
            }
            "aspect-ratio" => {
                let initial_value = match &effective {
                    ResolvedPropValue::Number { value } => format_aspect_ratio_display(*value),
                    _ => "16:9".to_string(),
                };
                specs.push(InspectorInputSpec {
                    key: format!("num:{style_node_id}:aspect-ratio"),
                    initial_value,
                    placeholder: "16:9".to_string(),
                    monospace: true,
                    align_right: true,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            }
            "size" | "padding" | "padding-x" | "padding-y" | "padding-top" | "padding-right"
            | "padding-bottom" | "padding-left" | "margin" | "margin-x" | "margin-y"
            | "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "z-index"
            | "gap" | "column-gap" | "row-gap" | "columns" | "radius" | "shadow" | "shadow-x"
            | "shadow-y" | "shadow-blur" | "shadow-spread" | "flex" | "border" | "width"
            | "height" | "min-width" | "max-width" | "min-height" | "max-height" => {
                let initial_value = match &effective {
                    ResolvedPropValue::Number { value } | ResolvedPropValue::Percent { value } => {
                        format_number(*value)
                    }
                    _ => "0".to_string(),
                };
                specs.push(InspectorInputSpec {
                    key: format!("num:{style_node_id}:{}", prop.name),
                    initial_value,
                    placeholder: "0".to_string(),
                    monospace: true,
                    align_right: true,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            }
            "bg" | "color" | "border-color" | "accent" | "shadow-color" => {
                if prop.name == "bg"
                    && matches!(
                        effective,
                        ResolvedPropValue::LinearGradient { .. }
                            | ResolvedPropValue::RadialGradient { .. }
                    )
                {
                    continue;
                }
                let pk = format!("lit_color:{style_node_id}:{}", prop.name);
                if ui_state.expanded_color_pickers.contains(&pk) {
                    let fallback_hex = if prop.name == "shadow-color" {
                        "#000000"
                    } else {
                        "#2563EB"
                    };
                    let hex = extract_hex(&effective, is_dark)
                        .unwrap_or(fallback_hex)
                        .to_string();
                    specs.push(InspectorInputSpec {
                        key: format!("hex:{pk}"),
                        initial_value: hex,
                        placeholder: fallback_hex.to_string(),
                        monospace: true,
                        align_right: false,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
            }
            _ => {}
        }
    }
}

pub(super) fn collect_theme_input_specs(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    ui_state: &InspectorUiState,
    preview_is_dark: bool,
    specs: &mut Vec<InspectorInputSpec>,
) {
    let selected_is_dark = ui_state.theme_color_is_dark.unwrap_or(preview_is_dark);
    let (mode, is_dark) = if selected_is_dark {
        ("dark", true)
    } else {
        ("light", false)
    };
    if let Some(tok) = ui_state
        .selected_theme_color
        .as_deref()
        .and_then(|name| tokens.colors.iter().find(|c| c.name == name))
        .or_else(|| tokens.colors.first())
    {
        specs.push(InspectorInputSpec {
            key: "tok_name:color".to_string(),
            initial_value: tok.name.clone(),
            placeholder: "名前".to_string(),
            monospace: false,
            align_right: false,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
        let pk = format!("tok_color:theme:{mode}:{}", tok.name);
        let hex = client
            .effective_color_token(&tok.name)
            .map(|pair| if is_dark { pair.dark } else { pair.light })
            .unwrap_or_else(|| {
                if is_dark {
                    tok.dark.clone()
                } else {
                    tok.light.clone()
                }
            });
        specs.push(InspectorInputSpec {
            key: format!("hex:{pk}"),
            initial_value: hex,
            placeholder: "#2563EB".to_string(),
            monospace: true,
            align_right: false,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
    }
    if let Some(tok) = ui_state
        .selected_theme_space
        .as_deref()
        .and_then(|name| tokens.spaces.iter().find(|s| s.name == name))
        .or_else(|| tokens.spaces.first())
    {
        specs.push(InspectorInputSpec {
            key: "tok_name:space".to_string(),
            initial_value: tok.name.clone(),
            placeholder: "名前".to_string(),
            monospace: false,
            align_right: false,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
    }
    if let Some(tok) = ui_state
        .selected_theme_radius
        .as_deref()
        .and_then(|name| tokens.radii.iter().find(|r| r.name == name))
        .or_else(|| tokens.radii.first())
    {
        specs.push(InspectorInputSpec {
            key: "tok_name:radius".to_string(),
            initial_value: tok.name.clone(),
            placeholder: "名前".to_string(),
            monospace: false,
            align_right: false,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
    }
}

// MARK: - Metadata & Ordering Helpers

#[derive(Debug, Clone)]
pub struct PropertySlot {
    pub name: String,
    pub prop: Option<ResolvedProp>,
}

pub(super) fn live_override_value(
    client: &StudioClientState,
    node: &RenderNode,
    prop_name: &str,
) -> Option<ResolvedPropValue> {
    client
        .live_node_prop_override(&node.id, node.source_id.as_deref(), prop_name)
        .cloned()
}

pub(super) fn effective_slot_value(
    client: &StudioClientState,
    node: &RenderNode,
    slot: &PropertySlot,
    is_dark: bool,
) -> ResolvedPropValue {
    if let Some(prop) = slot.prop.as_ref() {
        return client.effective_value_for_node(node, prop);
    }
    if let Some(live) = live_override_value(client, node, &slot.name) {
        return live;
    }
    default_prop_value(&node.kind, &slot.name, is_dark)
}

pub(super) fn default_prop_value(kind: &str, prop_name: &str, _is_dark: bool) -> ResolvedPropValue {
    match prop_name {
        "font" => ResolvedPropValue::Keyword {
            value: "system".to_string(),
        },
        "weight" => ResolvedPropValue::Keyword {
            value: if kind == "button" {
                "medium".to_string()
            } else {
                "regular".to_string()
            },
        },
        "size" => ResolvedPropValue::Number {
            value: if kind == "icon" { 24.0 } else { 16.0 },
        },
        "padding" => ResolvedPropValue::Number {
            value: if matches!(kind, "button" | "text-field") {
                12.0
            } else {
                0.0
            },
        },
        "columns" => ResolvedPropValue::Number { value: 2.0 },
        "aspect-ratio" => ResolvedPropValue::Number { value: 16.0 / 9.0 },
        "flex" => ResolvedPropValue::Number { value: 1.0 },
        "shadow-x" => ResolvedPropValue::Number { value: 0.0 },
        "shadow-y" => ResolvedPropValue::Number { value: 4.0 },
        "shadow-blur" => ResolvedPropValue::Number { value: 12.0 },
        "shadow-spread" => ResolvedPropValue::Number { value: 0.0 },
        "text-transform" => ResolvedPropValue::Keyword {
            value: "none".to_string(),
        },
        "ignores-safe-area" => ResolvedPropValue::Keyword {
            value: "none".to_string(),
        },
        "transition-duration" => ResolvedPropValue::Number { value: 0.0 },
        "transition-easing" => ResolvedPropValue::Keyword {
            value: "ease-out".to_string(),
        },
        "shadow-color" => ResolvedPropValue::Color {
            light: "#000000".to_string(),
            dark: "#000000".to_string(),
        },
        "border-style" => ResolvedPropValue::Keyword {
            value: "solid".to_string(),
        },
        "layout-direction" => ResolvedPropValue::Keyword {
            value: "ltr".to_string(),
        },
        "margin"
        | "margin-x"
        | "margin-y"
        | "margin-top"
        | "margin-right"
        | "margin-bottom"
        | "margin-left"
        | "padding-x"
        | "padding-y"
        | "padding-top"
        | "padding-right"
        | "padding-bottom"
        | "padding-left"
        | "z-index"
        | "gap"
        | "column-gap"
        | "row-gap"
        | "radius"
        | "radius-top"
        | "radius-bottom"
        | "radius-top-left"
        | "radius-top-right"
        | "radius-bottom-right"
        | "radius-bottom-left"
        | "shadow"
        | "border"
        | "border-top"
        | "border-right"
        | "border-bottom"
        | "border-left"
        | "width"
        | "height"
        | "min-width"
        | "max-width"
        | "min-height"
        | "max-height"
        | "rotate"
        | "backdrop-blur"
        | "blur"
        | "line-height"
        | "letter-spacing" => ResolvedPropValue::Number { value: 0.0 },
        "opacity" | "scale" => ResolvedPropValue::Number { value: 1.0 },
        "max-lines" => ResolvedPropValue::Number { value: 1.0 },
        "underline" | "strikethrough" => ResolvedPropValue::Bool { value: false },
        "align" => ResolvedPropValue::Keyword {
            value: if matches!(
                kind,
                "vstack" | "zstack" | "box" | "grid" | "sheet" | "dialog"
            ) {
                "top-leading".to_string()
            } else {
                "leading".to_string()
            },
        },
        "justify" => ResolvedPropValue::Keyword {
            value: "start".to_string(),
        },
        "scroll" => ResolvedPropValue::Keyword {
            value: "none".to_string(),
        },
        "wrap" => ResolvedPropValue::Keyword {
            value: "wrap".to_string(),
        },
        "icon" => ResolvedPropValue::Icon {
            name: String::new(),
            shapes: Vec::new(),
        },
        "animate" => ResolvedPropValue::Keyword {
            value: "none".to_string(),
        },
        "duration" => ResolvedPropValue::Number { value: 340.0 },
        "delay" => ResolvedPropValue::Number { value: 0.0 },
        "easing" => ResolvedPropValue::Keyword {
            value: "ease-out".to_string(),
        },
        "loop" => ResolvedPropValue::Keyword {
            value: "once".to_string(),
        },
        "color" if kind == "link" => ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#60A5FA".to_string(),
        },
        "color" => ResolvedPropValue::Color {
            light: "#0F172A".to_string(),
            dark: "#F8FAFC".to_string(),
        },
        "accent" => ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#60A5FA".to_string(),
        },
        "italic" | "tabular-nums" => ResolvedPropValue::Bool { value: false },
        "fit" => ResolvedPropValue::Keyword {
            value: "cover".to_string(),
        },
        "orientation" => ResolvedPropValue::Keyword {
            value: "horizontal".to_string(),
        },
        "thickness" => ResolvedPropValue::Number { value: 1.0 },
        "rows" => ResolvedPropValue::Number { value: 4.0 },
        "min" if kind == "slider" => ResolvedPropValue::Number { value: 0.0 },
        "max" if kind == "slider" => ResolvedPropValue::Number { value: 100.0 },
        "step" => ResolvedPropValue::Number { value: 1.0 },
        "disabled" => ResolvedPropValue::Bool { value: false },
        "visible" => ResolvedPropValue::Bool { value: true },
        "direction" => ResolvedPropValue::Keyword {
            value: if kind == "hstack" {
                "horizontal".to_string()
            } else {
                "vertical".to_string()
            },
        },
        "bg" => ResolvedPropValue::Color {
            light: "#F1F5F9".to_string(),
            dark: "#1E293B".to_string(),
        },
        "border-color" => ResolvedPropValue::Color {
            light: "#0F172A".to_string(),
            dark: "#F8FAFC".to_string(),
        },
        _ => ResolvedPropValue::String {
            value: String::new(),
        },
    }
}

pub(super) fn collect_assets_input_specs(
    tokens: &TokensSnapshot,
    specs: &mut Vec<InspectorInputSpec>,
) {
    for asset in &tokens.assets {
        specs.push(InspectorInputSpec {
            key: format!("asset_path:{}", asset.name),
            initial_value: asset.path.clone(),
            placeholder: "assets/image.png".to_string(),
            monospace: true,
            align_right: false,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
    }
    specs.push(InspectorInputSpec {
        key: "asset_new_name".to_string(),
        initial_value: String::new(),
        placeholder: "hero".to_string(),
        monospace: true,
        align_right: false,
        sync_from_external: false,
        multiline: false,
        max_lines: 1,
    });
    specs.push(InspectorInputSpec {
        key: "asset_new_path".to_string(),
        initial_value: String::new(),
        placeholder: "assets/hero.png".to_string(),
        monospace: true,
        align_right: false,
        sync_from_external: false,
        multiline: false,
        max_lines: 1,
    });
}

pub(super) fn is_excluded_from_fallback_slots(kind: &str, prop_name: &str) -> bool {
    if kind == "progress" && matches!(prop_name, "value" | "bg") {
        return true;
    }
    if matches!(kind, "tab" | "option") && matches!(prop_name, "value" | "label" | "disabled") {
        return true;
    }
    if kind == "disclosure" && prop_name == "label" {
        return true;
    }
    matches!(
        prop_name,
        "bind"
            | "on-tap"
            | "on-submit"
            | "on-change"
            | "on-long-press"
            | "on-double-tap"
            | "on-confirm"
            | "on-dismiss"
            | "on-refresh"
            | "dismissible"
            | "keyboard-type"
            | "max-length"
            | "position"
            | "key"
            | "transition"
            | "options"
            | "style"
            | "animate-on"
            | "ime-action"
            | "a11y-label"
            | "a11y-hidden"
            | "a11y-role"
            | "url"
            | "title"
            | "message"
            | "confirm-label"
            | "cancel-label"
            | "disabled"
            | "min"
            | "max"
            | "step"
    )
}

pub(super) fn standard_category_props(
    kind: &str,
    category: InspectorCategory,
) -> &'static [&'static str] {
    match (kind, category) {
        ("text", InspectorCategory::Text) => &[
            "value",
            "font",
            "weight",
            "size",
            "italic",
            "tabular-nums",
            "align",
            "wrap",
            "icon",
        ],
        ("span", InspectorCategory::Text) => &[
            "value",
            "font",
            "weight",
            "size",
            "italic",
            "tabular-nums",
            "text-transform",
        ],
        ("button" | "link", InspectorCategory::Text) => &[
            "label",
            "font",
            "weight",
            "size",
            "italic",
            "tabular-nums",
            "icon",
        ],
        ("icon", InspectorCategory::Text) => &["icon", "size"],
        ("text-field" | "text-area" | "password-field", InspectorCategory::Text) => &[
            "placeholder",
            "font",
            "weight",
            "size",
            "italic",
            "tabular-nums",
            "align",
        ],
        ("toggle" | "checkbox" | "stepper", InspectorCategory::Text) => {
            &["label", "font", "weight", "size"]
        }
        ("select", InspectorCategory::Text) => &["placeholder", "font", "weight", "size", "align"],
        ("date-picker", InspectorCategory::Text) => &["placeholder", "font", "weight", "size"],
        ("tabs" | "radio-group", InspectorCategory::Text) => &["font", "weight", "size"],
        ("tab" | "option", InspectorCategory::Text) => {
            &["font", "weight", "size", "icon", "text-transform"]
        }
        ("disclosure", InspectorCategory::Text) => &["font", "weight", "size", "icon"],
        ("disclosure-header", InspectorCategory::Text) => {
            &["font", "weight", "size", "text-transform"]
        }
        ("vstack" | "hstack", InspectorCategory::Layout) => &[
            "gap",
            "padding",
            "margin",
            "align",
            "z-index",
            "width",
            "height",
            "layout-direction",
        ],
        ("grid", InspectorCategory::Layout) => &[
            "columns",
            "gap",
            "padding",
            "margin",
            "align",
            "z-index",
            "width",
            "height",
            "layout-direction",
        ],
        ("box" | "zstack", InspectorCategory::Layout) => &[
            "padding",
            "margin",
            "align",
            "z-index",
            "width",
            "height",
            "layout-direction",
        ],
        ("tabs", InspectorCategory::Layout) => &[
            "padding",
            "margin",
            "z-index",
            "width",
            "height",
            "layout-direction",
        ],
        ("radio-group", InspectorCategory::Layout) => &[
            "direction",
            "gap",
            "padding",
            "margin",
            "z-index",
            "width",
            "height",
        ],
        ("disclosure", InspectorCategory::Layout) => &[
            "gap",
            "padding",
            "margin",
            "z-index",
            "width",
            "height",
            "layout-direction",
        ],
        ("disclosure-header", InspectorCategory::Layout) => {
            &["gap", "padding", "align", "layout-direction"]
        }
        ("tab" | "option", InspectorCategory::Layout) => &[],
        ("sheet", InspectorCategory::Layout) => &["gap", "padding", "align", "layout-direction"],
        ("dialog", InspectorCategory::Layout) => &[
            "gap",
            "padding",
            "align",
            "width",
            "max-width",
            "layout-direction",
        ],
        ("image", InspectorCategory::Layout) => &[
            "aspect-ratio",
            "padding",
            "margin",
            "z-index",
            "width",
            "height",
        ],
        ("text-area", InspectorCategory::Layout) => {
            &["rows", "padding", "margin", "z-index", "width", "height"]
        }
        ("divider", InspectorCategory::Layout) => &["margin", "z-index", "width", "height"],
        (
            "text" | "button" | "text-field" | "password-field" | "toggle" | "checkbox" | "slider"
            | "select" | "date-picker" | "spinner" | "progress" | "segmented" | "stepper" | "link"
            | "icon",
            InspectorCategory::Layout,
        ) => &["padding", "margin", "z-index", "width", "height"],
        ("image", InspectorCategory::Appearance) => &[
            "src",
            "fit",
            "alt",
            "bg",
            "border-color",
            "radius",
            "shadow",
            "border",
        ],
        ("toggle" | "checkbox", InspectorCategory::Appearance) => {
            &["accent", "color", "bg", "disabled", "radius", "shadow"]
        }
        ("slider", InspectorCategory::Appearance) => {
            &["accent", "min", "max", "step", "disabled", "bg", "radius"]
        }
        ("select", InspectorCategory::Appearance) => &[
            "accent",
            "color",
            "bg",
            "disabled",
            "border-color",
            "radius",
            "shadow",
            "border",
        ],
        ("date-picker", InspectorCategory::Appearance) => &[
            "accent", "min", "max", "color", "bg", "disabled", "radius", "shadow",
        ],
        ("progress", InspectorCategory::Appearance) => {
            &["color", "border-color", "radius", "shadow", "border"]
        }
        (
            "segmented" | "stepper" | "tabs" | "radio-group" | "disclosure",
            InspectorCategory::Appearance,
        ) => &[
            "accent",
            "color",
            "bg",
            "border-color",
            "radius",
            "shadow",
            "border",
        ],
        ("tab" | "option", InspectorCategory::Appearance) => &["color", "accent"],
        ("disclosure-header", InspectorCategory::Appearance) => {
            &["color", "accent", "bg", "radius"]
        }
        ("sheet", InspectorCategory::Appearance) => &["bg", "radius"],
        ("dialog", InspectorCategory::Appearance) => {
            &["bg", "border-color", "radius", "shadow", "border"]
        }
        ("spinner", InspectorCategory::Appearance) => &["color", "size", "bg", "radius"],
        ("divider", InspectorCategory::Appearance) => &["orientation", "thickness", "color"],
        ("span", InspectorCategory::Appearance) => &["color", "bg"],
        ("text" | "button" | "link", InspectorCategory::Appearance) => {
            &["color", "bg", "border-color", "radius", "shadow", "border"]
        }
        ("text-field" | "text-area" | "password-field", InspectorCategory::Appearance) => &[
            "color",
            "bg",
            "disabled",
            "border-color",
            "radius",
            "shadow",
            "border",
        ],
        ("vstack" | "hstack" | "zstack" | "box" | "grid", InspectorCategory::Appearance) => {
            &["bg", "border-color", "radius", "shadow", "border"]
        }
        ("icon", InspectorCategory::Appearance) => {
            &["color", "bg", "border-color", "radius", "shadow", "border"]
        }
        (
            "vstack" | "hstack" | "zstack" | "box" | "grid" | "text" | "button" | "text-field"
            | "text-area" | "password-field" | "image" | "icon" | "toggle" | "checkbox" | "slider"
            | "select" | "date-picker" | "spinner" | "divider" | "progress" | "segmented"
            | "stepper" | "link" | "tabs" | "radio-group" | "disclosure",
            InspectorCategory::Motion,
        ) => &["animate", "duration", "delay", "easing", "loop"],
        _ => &[],
    }
}

/// Finds the nearest structural parent's `kind` for `target_id` inside `tree`,
/// skipping transparent control-flow wrappers (`if`, `for`).
pub fn parent_kind_for_node<'a>(tree: &'a RenderNode, target_id: &str) -> Option<&'a str> {
    fn walk<'a>(
        node: &'a RenderNode,
        target_id: &str,
        structural_parent: Option<&'a str>,
    ) -> Option<Option<&'a str>> {
        if node.id == target_id {
            return Some(structural_parent);
        }
        let next_parent = if matches!(node.kind.as_str(), "if" | "for") {
            structural_parent
        } else {
            Some(node.kind.as_str())
        };
        for child in &node.children {
            if let Some(found) = walk(child, target_id, next_parent) {
                return Some(found);
            }
        }
        None
    }
    walk(tree, target_id, None).flatten()
}

/// Returns `true` when `target_id` is a non-root visual child whose nearest structural
/// parent is `hstack` or `vstack` and whose kind supports `:flex`.
pub fn parent_is_flex_stack(tree: &RenderNode, target_id: &str) -> bool {
    let Some(parent_kind) = parent_kind_for_node(tree, target_id) else {
        return false;
    };
    if !matches!(parent_kind, "hstack" | "vstack") {
        return false;
    }
    let Some(node) = tree.find_by_id(target_id) else {
        return false;
    };
    !matches!(
        node.kind.as_str(),
        "spacer" | "alert" | "sheet" | "dialog" | "tab" | "option" | "if" | "for"
    )
}

/// Returns every configurable property slot for `(node, category)` in deterministic order:
/// all supported properties for the node kind in that category (whether explicitly set or unset),
/// followed by any non-standard existing properties that belong to the category (excluding
/// non-visual structure/data/logic properties handled by AI).
pub fn category_prop_slots(node: &RenderNode, category: InspectorCategory) -> Vec<PropertySlot> {
    category_prop_slots_for_node(node, category, false)
}

/// Same as `category_prop_slots`, excluding `width`, `height`, and `z-index` for the screen root
/// node because screen roots always fill the viewport across Studio and all compiled targets.
pub fn category_prop_slots_for_node(
    node: &RenderNode,
    category: InspectorCategory,
    is_root: bool,
) -> Vec<PropertySlot> {
    category_prop_slots_with_context(node, category, is_root, false)
}

/// Same as `category_prop_slots_for_node`, also exposing `:flex` in Layout when the node is a
/// child of an `hstack` or `vstack`.
pub fn category_prop_slots_with_context(
    node: &RenderNode,
    category: InspectorCategory,
    is_root: bool,
    in_flex_stack: bool,
) -> Vec<PropertySlot> {
    if matches!(node.kind.as_str(), "if" | "for" | "alert") {
        return Vec::new();
    }
    let standard = standard_category_props(&node.kind, category);
    // Text and button labels that support on-canvas inline editing don't need a duplicate
    // inspector field. Keep the field for icon-bearing or expression-backed content.
    let inline_text_prop = inline_editable_text_prop(node);
    let is_rich_span_text = node.kind == "text"
        && node.children.iter().any(|c| c.kind == "span")
        && !node.props.iter().any(|p| p.name == "value");
    let mut out = Vec::with_capacity(standard.len() + 3);
    let mut included: HashSet<&str> = HashSet::with_capacity(standard.len() + 3);

    for &name in standard {
        if inline_text_prop == Some(name) {
            continue;
        }
        if is_rich_span_text && name == "value" {
            continue;
        }
        if is_root
            && matches!(
                name,
                "width" | "height" | "aspect-ratio" | "z-index" | "flex"
            )
        {
            continue;
        }
        let existing = node.props.iter().find(|p| p.name == name).cloned();
        out.push(PropertySlot {
            name: name.to_string(),
            prop: existing,
        });
        included.insert(name);
    }

    if category == InspectorCategory::Layout
        && in_flex_stack
        && !is_root
        && !matches!(
            node.kind.as_str(),
            "spacer" | "alert" | "sheet" | "dialog" | "tab" | "option" | "if" | "for"
        )
        && !included.contains("flex")
    {
        let existing = node.props.iter().find(|p| p.name == "flex").cloned();
        out.push(PropertySlot {
            name: "flex".to_string(),
            prop: existing,
        });
        included.insert("flex");
    }

    if category == InspectorCategory::Layout
        && is_root
        && matches!(
            node.kind.as_str(),
            "vstack" | "hstack" | "zstack" | "box" | "grid"
        )
        && !included.contains("ignores-safe-area")
    {
        let existing = node
            .props
            .iter()
            .find(|p| p.name == "ignores-safe-area")
            .cloned();
        out.push(PropertySlot {
            name: "ignores-safe-area".to_string(),
            prop: existing,
        });
        included.insert("ignores-safe-area");
    }

    for p in &node.props {
        if is_excluded_from_fallback_slots(&node.kind, &p.name) {
            continue;
        }
        if !is_root && p.name == "ignores-safe-area" {
            continue;
        }
        if inline_text_prop == Some(p.name.as_str()) {
            continue;
        }
        if is_root
            && matches!(
                p.name.as_str(),
                "width"
                    | "height"
                    | "min-width"
                    | "max-width"
                    | "min-height"
                    | "max-height"
                    | "aspect-ratio"
                    | "z-index"
                    | "flex"
            )
        {
            continue;
        }
        if category == InspectorCategory::Appearance
            && included.contains("border")
            && p.name == "border-style"
        {
            continue;
        }
        if category == InspectorCategory::Appearance
            && included.contains("shadow")
            && matches!(
                p.name.as_str(),
                "shadow-color" | "shadow-x" | "shadow-y" | "shadow-blur" | "shadow-spread"
            )
        {
            continue;
        }
        if category == InspectorCategory::Layout
            && !is_root
            && !matches!(node.kind.as_str(), "sheet" | "dialog" | "tab" | "option")
            && (matches!(
                p.name.as_str(),
                "min-width" | "max-width" | "min-height" | "max-height"
            ) || (node.kind != "image" && p.name == "aspect-ratio"))
        {
            continue;
        }
        if category == InspectorCategory::Layout
            && matches!(
                p.name.as_str(),
                "padding-x"
                    | "padding-y"
                    | "padding-top"
                    | "padding-right"
                    | "padding-bottom"
                    | "padding-left"
                    | "margin-x"
                    | "margin-y"
                    | "margin-top"
                    | "margin-right"
                    | "margin-bottom"
                    | "margin-left"
            )
        {
            continue;
        }
        if category == InspectorCategory::Layout
            && node.kind == "grid"
            && matches!(p.name.as_str(), "column-gap" | "row-gap")
        {
            continue;
        }
        if !included.contains(p.name.as_str())
            && InspectorCategory::for_prop(&node.kind, &p.name) == category
        {
            out.push(PropertySlot {
                name: p.name.clone(),
                prop: Some(p.clone()),
            });
            included.insert(p.name.as_str());
        }
    }

    out
}

pub fn node_kind_display_name(kind: &str) -> &'static str {
    match kind {
        "vstack" => "縦並び",
        "hstack" => "横並び",
        "zstack" => "重ね合わせ",
        "box" => "ボックス",
        "grid" => "グリッド",
        "text" => "テキスト",
        "span" => "テキスト装飾",
        "button" => "ボタン",
        "text-field" => "入力欄",
        "text-area" => "複数行入力",
        "password-field" => "パスワード入力",
        "image" => "画像",
        "icon" => "アイコン",
        "toggle" => "トグル",
        "checkbox" => "チェックボックス",
        "slider" => "スライダー",
        "select" => "セレクト",
        "date-picker" => "日付ピッカー",
        "spinner" => "ローディング",
        "divider" => "区切り線",
        "progress" => "プログレスバー",
        "segmented" => "セグメント",
        "stepper" => "ステッパー",
        "link" => "リンク",
        "sheet" => "シート",
        "dialog" => "ダイアログ",
        "tabs" => "タブ",
        "tab" => "タブ項目",
        "option" => "選択肢",
        "disclosure-header" => "ヘッダー",
        "radio-group" => "ラジオ選択",
        "disclosure" => "開閉パネル",
        "alert" => "アラート",
        "if" => "条件分岐",
        "for" => "リスト",
        _ => "要素",
    }
}

pub fn flatten_nodes<'a>(node: &'a RenderNode, out: &mut Vec<&'a RenderNode>) {
    if !node.id.is_empty() && !matches!(node.kind.as_str(), "if" | "for" | "alert" | "span") {
        out.push(node);
    }
    for child in &node.children {
        flatten_nodes(child, out);
    }
}

pub(super) fn opacity_as_ui_percent(val: &ResolvedPropValue) -> f64 {
    match val {
        ResolvedPropValue::Number { value } => (value * 100.0).clamp(0.0, 100.0),
        ResolvedPropValue::Percent { value } => value.clamp(0.0, 100.0),
        _ => 100.0,
    }
}

pub(super) fn scale_as_ui_percent(val: &ResolvedPropValue) -> f64 {
    match val {
        ResolvedPropValue::Number { value } => (value * 100.0).clamp(10.0, 300.0),
        ResolvedPropValue::Percent { value } => value.clamp(10.0, 300.0),
        _ => 100.0,
    }
}

pub(super) fn node_supports_gradient_bg(kind: &str) -> bool {
    matches!(
        kind,
        "vstack"
            | "hstack"
            | "zstack"
            | "box"
            | "grid"
            | "text"
            | "button"
            | "image"
            | "icon"
            | "sheet"
            | "dialog"
    )
}

pub(super) fn node_supports_effects(kind: &str) -> bool {
    !matches!(kind, "if" | "for" | "spacer" | "span")
}

pub(super) fn node_supports_backdrop_blur(kind: &str) -> bool {
    matches!(
        kind,
        "vstack"
            | "hstack"
            | "zstack"
            | "box"
            | "grid"
            | "text"
            | "button"
            | "image"
            | "icon"
            | "text-field"
            | "text-area"
            | "password-field"
            | "sheet"
            | "dialog"
    )
}

pub(super) fn node_supports_transform(kind: &str) -> bool {
    !matches!(kind, "if" | "for" | "spacer" | "span")
}

pub(super) fn node_supports_individual_border(kind: &str) -> bool {
    matches!(
        kind,
        "vstack"
            | "hstack"
            | "zstack"
            | "box"
            | "grid"
            | "text"
            | "button"
            | "image"
            | "icon"
            | "text-field"
            | "text-area"
            | "password-field"
            | "select"
            | "sheet"
            | "dialog"
    )
}

pub(super) fn node_supports_individual_radius(kind: &str) -> bool {
    matches!(
        kind,
        "vstack"
            | "hstack"
            | "zstack"
            | "box"
            | "grid"
            | "text"
            | "button"
            | "image"
            | "icon"
            | "text-field"
            | "text-area"
            | "password-field"
            | "select"
            | "toggle"
            | "checkbox"
            | "slider"
            | "date-picker"
            | "spinner"
            | "sheet"
            | "dialog"
    )
}

pub(super) fn node_supports_typography_details(kind: &str) -> bool {
    matches!(kind, "text" | "button")
}

pub(super) fn node_has_individual_border_props(node: &RenderNode) -> bool {
    node.props.iter().any(|p| {
        matches!(
            p.name.as_str(),
            "border-top" | "border-right" | "border-bottom" | "border-left"
        )
    })
}

pub(super) fn node_has_individual_radius_props(node: &RenderNode) -> bool {
    node.props.iter().any(|p| {
        matches!(
            p.name.as_str(),
            "radius-top"
                | "radius-bottom"
                | "radius-top-left"
                | "radius-top-right"
                | "radius-bottom-right"
                | "radius-bottom-left"
        )
    })
}

pub(super) fn is_border_individual_mode(node: &RenderNode, ui_state: &InspectorUiState) -> bool {
    if node_has_individual_border_props(node) {
        return true;
    }
    ui_state
        .individual_border_nodes
        .get(&node.id)
        .copied()
        .unwrap_or(false)
}

pub(super) fn is_radius_individual_mode(node: &RenderNode, ui_state: &InspectorUiState) -> bool {
    if node_has_individual_radius_props(node) {
        return true;
    }
    ui_state
        .individual_radius_nodes
        .get(&node.id)
        .copied()
        .unwrap_or(false)
}

pub(super) fn can_remove_prop(kind: &str, prop: &str) -> bool {
    if matches!(prop, "on-tap" | "on-submit" | "on-change" | "bind") {
        return false;
    }
    if kind == "text" && prop == "value" {
        return false;
    }
    if kind == "button" && prop == "label" {
        return false;
    }
    if kind == "image" && prop == "src" {
        return false;
    }
    if kind == "select" && prop == "options" {
        return false;
    }
    true
}

pub(super) fn prop_display_title<'a>(kind: &str, name: &'a str) -> &'a str {
    match name {
        "font" => "フォント",
        "style" => "スタイル",
        "weight" => "ウェイト",
        "size" => {
            if kind == "icon" {
                "サイズ"
            } else {
                "文字サイズ"
            }
        }
        "italic" => "斜体",
        "tabular-nums" => "等幅数字",
        "color" => {
            if matches!(kind, "progress" | "divider" | "spinner" | "icon") {
                "色"
            } else {
                "文字色"
            }
        }
        "accent" => "アクセント色",
        "bg" => "背景",
        "border" => "外枠",
        "border-top" => "上の外枠",
        "border-right" => "右の外枠",
        "border-bottom" => "下の外枠",
        "border-left" => "左の外枠",
        "border-color" => "外枠の色",
        "border-style" => "線の種類",
        "shadow-color" => "影の色",
        "shadow-x" => "影 X",
        "shadow-y" => "影 Y",
        "shadow-blur" => "影のぼかし",
        "shadow-spread" => "影の広がり",
        "text-transform" => "大文字・小文字",
        "ignores-safe-area" => "セーフエリアを無視",
        "transition-duration" => "状態切替時間",
        "transition-easing" => "状態切替の緩急",
        "flex" => "伸縮比率",
        "layout-direction" => "書字方向",
        "transition" => "切り替わり",
        "opacity" => "不透明度",
        "scale" => "拡大率",
        "rotate" => "回転",
        "backdrop-blur" => "背景ぼかし",
        "blur" => "ぼかし",
        "line-height" => "行間",
        "letter-spacing" => "文字間隔",
        "max-lines" => "最大行数",
        "underline" => "下線",
        "strikethrough" => "取り消し線",
        "icon" => "アイコン",
        "src" => "画像",
        "alt" => "代替テキスト",
        "fit" => "表示方法",
        "disabled" => "無効",
        "visible" => "表示",
        "direction" => "並び方",
        "min" => "最小値",
        "max" => "最大値",
        "step" => "刻み幅",
        "options" => "選択肢",
        "rows" => "行数",
        "orientation" => "向き",
        "thickness" => "太さ",
        "padding" => "パディング",
        "padding-x" => "左右パディング",
        "padding-y" => "上下パディング",
        "padding-top" => "上パディング",
        "padding-right" => "右パディング",
        "padding-bottom" => "下パディング",
        "padding-left" => "左パディング",
        "margin" => "マージン",
        "margin-x" => "左右マージン",
        "margin-y" => "上下マージン",
        "margin-top" => "上マージン",
        "margin-right" => "右マージン",
        "margin-bottom" => "下マージン",
        "margin-left" => "左マージン",
        "z-index" => "重なり順",
        "columns" => "列数",
        "gap" => "要素間隔",
        "column-gap" => "列間隔",
        "row-gap" => "行間隔",
        "justify" => "間隔配分",
        "scroll" => "スクロール",
        "radius" => "角丸",
        "radius-top" => "上の角丸",
        "radius-bottom" => "下の角丸",
        "radius-top-left" => "左上の角丸",
        "radius-top-right" => "右上の角丸",
        "radius-bottom-right" => "右下の角丸",
        "radius-bottom-left" => "左下の角丸",
        "shadow" => "影の濃さ",
        "width" => "幅",
        "height" => "高さ",
        "min-width" => "最小幅",
        "max-width" => "最大幅",
        "min-height" => "最小高さ",
        "max-height" => "最大高さ",
        "aspect-ratio" => "比率",
        "offset-x" => "横オフセット",
        "offset-y" => "縦オフセット",
        "clip" => "はみ出しを切り抜く",
        "align" => {
            if matches!(
                kind,
                "text" | "text-field" | "text-area" | "password-field" | "select"
            ) {
                "テキスト揃え"
            } else {
                "整列"
            }
        }
        "wrap" => "折り返し",
        "placeholder" => "プレースホルダ",
        "bind" => "入力データ",
        "label" => "ラベル",
        "value" => "テキスト",
        "on-tap" => "タップ時の動作",
        "on-submit" => "送信時の動作",
        "on-change" => "変更時の動作",
        "animate" => "アニメーション",
        "duration" => "時間",
        "delay" => "開始まで",
        "loop" => "繰り返し",
        "easing" => "動きの緩急",
        other => other,
    }
}

pub(super) fn prop_keyword_display_label<'a>(prop_name: &str, keyword: &'a str) -> &'a str {
    let lowered = keyword.to_ascii_lowercase();
    match prop_name {
        "ignores-safe-area" => match lowered.as_str() {
            "none" => "なし",
            "all" => "すべて",
            "top" => "上",
            "bottom" => "下",
            "horizontal" => "左右",
            "vertical" => "上下",
            _ => keyword_display_label(keyword),
        },
        "text-transform" => match lowered.as_str() {
            "none" => "そのまま",
            _ => keyword_display_label(keyword),
        },
        _ => keyword_display_label(keyword),
    }
}

pub(super) fn keyword_display_label(keyword: &str) -> &str {
    match keyword.to_ascii_lowercase().as_str() {
        "leading" => "左揃え",
        "left" => "左揃え",
        "center" => "中央",
        "trailing" => "右揃え",
        "right" => "右揃え",
        "top" => "上揃え",
        "bottom" => "下揃え",
        "start" => "先頭",
        "end" => "末尾",
        "space-between" => "両端揃え",
        "space-around" => "均等余白",
        "space-evenly" => "等間隔",
        "both" => "縦横",
        "once" => "1回",
        "infinite" => "繰り返す",
        "alternate" => "往復",
        "linear" => "一定",
        "ease-in" => "ゆっくり開始",
        "ease-out" => "ゆっくり停止",
        "ease-in-out" => "なめらか",
        "spring" => "バネ",
        "fade-in" => "フェードイン",
        "scale-in" => "ズームイン",
        "slide-up" => "下から",
        "slide-down" => "上から",
        "slide-left" => "右から",
        "slide-right" => "左から",
        "pulse" => "脈動",
        "float" => "ふわふわ",
        "bounce" => "弾む",
        "shake" => "揺れる",
        "top-leading" => "左上",
        "top-trailing" => "右上",
        "bottom-leading" => "左下",
        "bottom-trailing" => "右下",
        "wrap" => "折り返す",
        "nowrap" => "折り返さない",
        "ellipsis" => "省略",
        "cover" => "切り抜き",
        "contain" => "全体表示",
        "fill" => "引き伸ばし",
        "horizontal" => "横",
        "vertical" => "縦",
        "ltr" => "左から右",
        "rtl" => "右から左",
        "solid" => "実線",
        "dashed" => "破線",
        "dotted" => "点線",
        "none" => "なし",
        "fade" => "フェード",
        "scale" => "拡大縮小",
        "uppercase" => "大文字",
        "lowercase" => "小文字",
        "capitalize" => "先頭大文字",
        "all" => "すべて",
        _ => keyword,
    }
}

pub(super) fn slider_range(prop_name: &str) -> (f64, f64) {
    match prop_name {
        "size" => (8.0, 72.0),
        "columns" => (1.0, 6.0),
        "line-height" => (10.0, 96.0),
        "letter-spacing" => (-4.0, 16.0),
        "max-lines" => (1.0, 12.0),
        "opacity" => (0.0, 100.0),
        "scale" => (10.0, 300.0),
        "rotate" => (-180.0, 180.0),
        "backdrop-blur" => (0.0, 48.0),
        "blur" => (0.0, 32.0),
        "padding" | "padding-x" | "padding-y" | "padding-top" | "padding-right"
        | "padding-bottom" | "padding-left" | "margin" | "margin-x" | "margin-y" | "margin-top"
        | "margin-right" | "margin-bottom" | "margin-left" | "gap" | "column-gap" | "row-gap" => {
            (0.0, 64.0)
        }
        "z-index" => (-10.0, 50.0),
        "radius"
        | "radius-top"
        | "radius-bottom"
        | "radius-top-left"
        | "radius-top-right"
        | "radius-bottom-right"
        | "radius-bottom-left" => (0.0, 40.0),
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => (0.0, 24.0),
        "thickness" => (1.0, 16.0),
        "rows" => (1.0, 12.0),
        "step" => (0.1, 50.0),
        "shadow" => (0.0, 100.0),
        "shadow-x" | "shadow-y" | "shadow-spread" => (-40.0, 40.0),
        "shadow-blur" => (0.0, 64.0),
        "flex" => (1.0, 6.0),
        "width" | "height" | "min-width" | "min-height" => (0.0, 400.0),
        "max-width" | "max-height" => (0.0, 1200.0),
        "aspect-ratio" => (0.5, 3.0),
        "duration" => (50.0, 5000.0),
        "transition-duration" => (0.0, 5000.0),
        "delay" => (0.0, 3000.0),
        _ => (0.0, 100.0),
    }
}

pub(super) fn suggested_token_category(
    prop_name: &str,
    tokens: &TokensSnapshot,
) -> Option<TokenCategory> {
    match prop_name {
        "bg" | "color" | "border-color" | "accent" | "shadow-color"
            if !tokens.colors.is_empty() =>
        {
            Some(TokenCategory::Color)
        }
        "padding" | "padding-x" | "padding-y" | "padding-top" | "padding-right"
        | "padding-bottom" | "padding-left" | "margin" | "margin-x" | "margin-y" | "margin-top"
        | "margin-right" | "margin-bottom" | "margin-left" | "gap" | "column-gap" | "row-gap"
        | "border" | "border-top" | "border-right" | "border-bottom" | "border-left"
        | "thickness" | "line-height" | "shadow-spread"
            if !tokens.spaces.is_empty() =>
        {
            Some(TokenCategory::Space)
        }
        "radius"
        | "radius-top"
        | "radius-bottom"
        | "radius-top-left"
        | "radius-top-right"
        | "radius-bottom-right"
        | "radius-bottom-left"
            if !tokens.radii.is_empty() =>
        {
            Some(TokenCategory::Radius)
        }
        _ => None,
    }
}

pub(super) fn parse_token_category(raw: &str) -> Option<TokenCategory> {
    match raw {
        "color" => Some(TokenCategory::Color),
        "space" => Some(TokenCategory::Space),
        "radius" => Some(TokenCategory::Radius),
        _ => None,
    }
}

/// Normalizes user-entered token names into valid Refinel keyword identifiers.
pub fn sanitize_token_name_input(raw: &str) -> Option<String> {
    let mut s = raw.trim().trim_start_matches(':');
    for prefix in ["color/", "space/", "radius/"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
            break;
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut prev_dash = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() && !prev_dash {
                out.push('-');
                prev_dash = true;
            }
        } else if matches!(ch, '(' | ')' | '[' | ']' | '"' | ';' | ',' | '/' | ':') {
            continue;
        } else {
            out.push(ch);
            prev_dash = ch == '-';
        }
    }
    let cleaned = out.trim_matches('-').to_string();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

pub fn next_new_color_token(tokens: &TokensSnapshot) -> (String, String, String) {
    let exists = |candidate: &str| {
        tokens
            .colors
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(candidate))
    };
    const PRESETS: [(&str, &str, &str); 4] = [
        ("background", "#F8FAFC", "#0F172A"),
        ("surface", "#FFFFFF", "#1E293B"),
        ("text", "#0F172A", "#F8FAFC"),
        ("primary", "#2563EB", "#60A5FA"),
    ];
    for (name, light, dark) in PRESETS {
        if !exists(name) {
            return (name.to_string(), light.to_string(), dark.to_string());
        }
    }
    for n in 1..1000 {
        let name = format!("color-{n}");
        if !exists(&name) {
            return (name, "#2563EB".to_string(), "#60A5FA".to_string());
        }
    }
    (
        "color-custom".to_string(),
        "#2563EB".to_string(),
        "#60A5FA".to_string(),
    )
}

pub fn next_new_number_token(category: TokenCategory, tokens: &TokensSnapshot) -> (String, f64) {
    let items = match category {
        TokenCategory::Space => tokens.spaces.as_slice(),
        TokenCategory::Radius => tokens.radii.as_slice(),
        TokenCategory::Color => &[],
    };
    let exists = |candidate: &str| items.iter().any(|t| t.name.eq_ignore_ascii_case(candidate));
    let (presets, prefix, fallback_val): (&[(&str, f64)], &str, f64) = match category {
        TokenCategory::Space => (
            &[
                ("compact", 8.0),
                ("normal", 16.0),
                ("relaxed", 24.0),
                ("tight", 4.0),
                ("loose", 32.0),
            ],
            "space",
            12.0,
        ),
        TokenCategory::Radius => (
            &[
                ("small", 8.0),
                ("medium", 12.0),
                ("large", 20.0),
                ("subtle", 4.0),
                ("round", 28.0),
                ("pill", 40.0),
                ("sharp", 0.0),
            ],
            "radius",
            12.0,
        ),
        TokenCategory::Color => (&[], "token", 12.0),
    };
    for (name, val) in presets {
        if !exists(name) {
            return ((*name).to_string(), *val);
        }
    }
    for n in 1..1000 {
        let name = format!("{prefix}-{n}");
        if !exists(&name) {
            return (name, fallback_val);
        }
    }
    (format!("{prefix}-custom"), fallback_val)
}

pub(super) fn extract_hex(val: &ResolvedPropValue, is_dark: bool) -> Option<&str> {
    match val {
        ResolvedPropValue::Color { light, dark } => Some(if is_dark { dark } else { light }),
        ResolvedPropValue::String { value } => Some(value),
        _ => None,
    }
}

pub fn format_number(val: f64) -> String {
    if (val - val.round()).abs() < 1e-6 {
        format!("{}", val.round() as i64)
    } else {
        format!("{val:.1}")
    }
}
