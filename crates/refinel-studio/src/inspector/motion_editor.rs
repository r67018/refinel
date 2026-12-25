use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_motion_editor(
    node: &RenderNode,
    client: &StudioClientState,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    _motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    animation_paused: bool,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let ui_id = node.id.clone();
    let props = client.effective_props(node);
    let spec = AnimationSpec::from_resolved_props(&props);
    let animate_raw = resolved_keyword(&props, "animate");
    let raw_keyframes = props.get("keyframes").and_then(|v| match v {
        ResolvedPropValue::String { value } => Some(value.as_str()),
        _ => None,
    });
    let parsed_keyframes = raw_keyframes.and_then(|raw| parse_keyframes(raw).ok());
    let is_custom = animate_raw.as_deref() == Some("custom")
        || (animate_raw.is_none() && parsed_keyframes.is_some());
    let current_preset = spec.as_ref().and_then(|s| s.preset).or_else(|| {
        animate_raw
            .as_deref()
            .and_then(AnimationPreset::from_keyword)
    });
    let is_active = spec.is_some() || is_custom;
    let custom_keyframes = if is_custom {
        parsed_keyframes.unwrap_or_else(default_custom_keyframes)
    } else {
        Vec::new()
    };
    let selected_keyframe = ui_state.selected_keyframe(&ui_id, custom_keyframes.len());
    let effective_duration = spec.as_ref().map(|s| s.duration_ms).unwrap_or_else(|| {
        current_preset
            .map(AnimationSpec::default_duration_ms)
            .unwrap_or(refinel_core::animation::DEFAULT_DURATION_MS)
    });
    let effective_delay = spec.as_ref().map(|s| s.delay_ms).unwrap_or(0.0);
    let default_loop = current_preset
        .map(AnimationSpec::default_loop)
        .unwrap_or(AnimationLoop::Once);
    let current_loop = spec.as_ref().map(|s| s.loop_mode).unwrap_or(default_loop);
    let easing_custom_selected =
        matches!(props.get("easing"), Some(ResolvedPropValue::String { .. }));
    let current_easing = match props.get("easing") {
        Some(ResolvedPropValue::Keyword { value }) => AnimationEasing::from_keyword(value),
        Some(ResolvedPropValue::String { .. }) => None,
        _ => Some(AnimationEasing::EaseOut),
    };
    let current_curve = spec
        .as_ref()
        .map(|s| s.easing_curve())
        .or_else(|| match props.get("easing") {
            Some(ResolvedPropValue::String { value }) => CubicBezier::parse(value).ok(),
            Some(ResolvedPropValue::Keyword { value }) => {
                AnimationEasing::from_keyword(value).map(AnimationEasing::to_bezier)
            }
            _ => Some(AnimationEasing::EaseOut.to_bezier()),
        })
        .unwrap_or_else(|| AnimationEasing::EaseOut.to_bezier());
    let easing_is_set = node.props.iter().any(|p| p.name == "easing");

    let mut panel = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .w(px(card_outer_w))
        .flex_shrink_0();

    panel = panel.child(render_motion_preset_card(
        node,
        spec.as_ref(),
        current_preset,
        is_custom,
        card_outer_w,
        card_inner_w,
        theme,
        callbacks,
    ));

    if is_active {
        panel = panel.child(render_motion_preview_card(
            &edit_id,
            animation_paused,
            theme,
            card_outer_w,
            card_inner_w,
            callbacks,
        ));
        let current_trigger = props.get("animate-on").and_then(|value| match value {
            ResolvedPropValue::Keyword { value } => {
                Some(value.trim().trim_start_matches(':').to_string())
            }
            _ => None,
        });
        panel = panel.child(render_motion_trigger_card(
            node,
            client,
            &edit_id,
            &ui_id,
            current_trigger.as_deref(),
            ui_state,
            theme,
            card_outer_w,
            card_inner_w,
            inputs,
            callbacks,
        ));
        if is_custom {
            panel = panel.child(render_motion_keyframes_card(
                &edit_id,
                &ui_id,
                &custom_keyframes,
                selected_keyframe,
                theme,
                fonts,
                card_outer_w,
                card_inner_w,
                inputs,
                callbacks,
            ));
        }
        panel = panel.child(render_motion_timing_card(
            &edit_id,
            &ui_id,
            effective_duration,
            effective_delay,
            theme,
            fonts,
            card_outer_w,
            card_inner_w,
            inputs,
            callbacks,
        ));
        panel = panel.child(render_motion_easing_card(
            &edit_id,
            &ui_id,
            easing_custom_selected,
            current_easing,
            current_curve,
            easing_is_set,
            theme,
            card_outer_w,
            card_inner_w,
            callbacks,
        ));
        panel = panel.child(render_motion_loop_card(
            &edit_id,
            current_loop,
            theme,
            card_outer_w,
            card_inner_w,
            callbacks,
        ));
    }

    if node_shows_state_transition_editor(node, client) {
        panel = panel.child(render_state_transition_card(
            node,
            &edit_id,
            &ui_id,
            &props,
            theme,
            fonts,
            card_outer_w,
            card_inner_w,
            inputs,
            callbacks,
        ));
    }

    panel.into_any_element()
}

pub(super) fn node_shows_state_transition_editor(
    node: &RenderNode,
    client: &StudioClientState,
) -> bool {
    !node.states.is_empty()
        || node
            .props
            .iter()
            .any(|p| matches!(p.name.as_str(), "transition-duration" | "transition-easing"))
        || live_override_value(client, node, "transition-duration").is_some()
        || live_override_value(client, node, "transition-easing").is_some()
}

#[allow(clippy::too_many_arguments)]
fn render_state_transition_card(
    node: &RenderNode,
    edit_id: &str,
    ui_id: &str,
    props: &HashMap<String, ResolvedPropValue>,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mono = fonts.mono();
    let duration_ms = match props.get("transition-duration") {
        Some(ResolvedPropValue::Number { value }) if value.is_finite() => {
            (*value as f32).clamp(0.0, 5000.0)
        }
        _ => 0.0,
    };
    let current_easing = match props.get("transition-easing") {
        Some(ResolvedPropValue::Keyword { value }) => AnimationEasing::from_keyword(value),
        Some(ResolvedPropValue::String { .. }) => None,
        _ => Some(AnimationEasing::EaseOut),
    };
    let duration_key = format!("num:{ui_id}:transition-duration");
    let duration_entity = inputs.entities.get(&duration_key);
    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let duration_drag: Rc<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App)> = {
        let target = SliderTarget::NodeNumber {
            node_id: edit_id.to_string(),
            prop: "transition-duration".to_string(),
            min: 0.0,
            max: 5000.0,
            percent: false,
        };
        Rc::new(move |ev, bounds, window, cx| {
            on_drag(target.clone(), bounds, ev, window, cx);
        })
    };

    let options: [(&str, &str, AnimationEasing); 5] = [
        ("ease-out", "ゆっくり停止", AnimationEasing::EaseOut),
        ("ease-in", "ゆっくり開始", AnimationEasing::EaseIn),
        ("ease-in-out", "なめらか", AnimationEasing::EaseInOut),
        ("linear", "一定", AnimationEasing::Linear),
        ("spring", "バネ", AnimationEasing::Spring),
    ];
    let cols = 3usize;
    let gap = 5.0_f32;
    let mut easing_grid = div().flex().flex_row().flex_wrap().gap(px(gap)).w_full();
    for (idx, (value, label, easing)) in options.iter().enumerate() {
        let selected = current_easing == Some(*easing);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let ref_val = value.to_string();
        easing_grid = easing_grid.child(widgets::pill_button(
            format!("state_tr_easing:{ui_id}:{value}"),
            *label,
            None,
            selected,
            true,
            false,
            Some(cell_inner_width(card_inner_w, cols, gap, idx)),
            27.0,
            11.0,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: "transition-easing".to_string(),
                        value: LiteralValue::Keyword(ref_val.clone()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }

    let has_any_local = node.props.iter().any(|p| {
        matches!(p.name.as_str(), "transition-duration" | "transition-easing")
            && !prop_is_inherited_style(p)
    });
    inspector_card(theme, card_outer_w, false, |card| {
        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .child(motion_card_title("状態変化の補間", theme));
        if has_any_local {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.to_string();
            header = header.child(widgets::icon_circle_button(
                format!("del_state_tr:{ui_id}"),
                Icon::RotateCcw,
                20.0,
                false,
                true,
                theme,
                move |window, cx| {
                    on_commit(
                        vec![
                            RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "transition-duration".to_string(),
                            },
                            RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "transition-easing".to_string(),
                            },
                        ],
                        window,
                        cx,
                    );
                },
            ));
        }
        card.child(header)
            .child(render_motion_channel_row(
                format!("state_tr_duration:{ui_id}"),
                "時間",
                duration_ms.clamp(0.0, 5000.0) as f64,
                0.0,
                5000.0,
                "ms",
                duration_entity,
                None,
                mono,
                card_inner_w,
                theme,
                duration_drag,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .w_full()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_secondary)
                            .child("緩急"),
                    )
                    .child(easing_grid),
            )
    })
}

pub(super) fn resolved_keyword(
    props: &HashMap<String, ResolvedPropValue>,
    name: &str,
) -> Option<String> {
    match props.get(name) {
        Some(ResolvedPropValue::Keyword { value }) => {
            Some(value.trim().trim_start_matches(':').to_ascii_lowercase())
        }
        Some(ResolvedPropValue::String { value }) if name == "animate" || name == "loop" => {
            Some(value.trim().trim_start_matches(':').to_ascii_lowercase())
        }
        _ => None,
    }
}

pub(super) fn motion_card_title(title: &'static str, theme: &ResolvedTheme) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .whitespace_nowrap()
                .child(title),
        )
}

/// Ops for selecting a built-in preset or removing the animation entirely.
pub fn motion_preset_selection_ops(
    edit_id: &str,
    preset: Option<AnimationPreset>,
    has_animate_prop: bool,
    has_keyframes_prop: bool,
) -> Vec<RewriteOp> {
    let mut ops = Vec::new();
    match preset {
        None => {
            if has_animate_prop {
                ops.push(RewriteOp::RemoveNodeProp {
                    node_id: edit_id.to_string(),
                    prop: "animate".to_string(),
                });
            }
            if has_keyframes_prop {
                ops.push(RewriteOp::RemoveNodeProp {
                    node_id: edit_id.to_string(),
                    prop: "keyframes".to_string(),
                });
            }
        }
        Some(preset) => {
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: edit_id.to_string(),
                prop: "animate".to_string(),
                value: LiteralValue::Keyword(preset.keyword().to_string()),
            });
            if has_keyframes_prop {
                ops.push(RewriteOp::RemoveNodeProp {
                    node_id: edit_id.to_string(),
                    prop: "keyframes".to_string(),
                });
            }
        }
    }
    ops
}

/// Ops that convert a node's current motion (or a default entrance) into an editable custom timeline.
pub fn motion_custom_conversion_ops(
    edit_id: &str,
    spec: Option<&AnimationSpec>,
    has_duration_prop: bool,
    has_loop_prop: bool,
) -> Vec<RewriteOp> {
    let source_keyframes = spec
        .map(|s| s.timeline())
        .unwrap_or_else(default_custom_keyframes);
    let convert_duration = spec
        .map(|s| s.duration_ms.round() as i64)
        .unwrap_or(refinel_core::animation::DEFAULT_DURATION_MS as i64);
    let convert_loop = spec.map(|s| s.loop_mode).unwrap_or(AnimationLoop::Once);
    let mut ops = vec![
        RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "animate".to_string(),
            value: LiteralValue::Keyword("custom".to_string()),
        },
        RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "keyframes".to_string(),
            value: LiteralValue::Str(format_keyframes(&source_keyframes)),
        },
    ];
    if !has_duration_prop {
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "duration".to_string(),
            value: LiteralValue::Int(convert_duration),
        });
    }
    if !has_loop_prop {
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "loop".to_string(),
            value: LiteralValue::Keyword(convert_loop.keyword().to_string()),
        });
    }
    ops
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_motion_preset_card(
    node: &RenderNode,
    spec: Option<&AnimationSpec>,
    current_preset: Option<AnimationPreset>,
    is_custom: bool,
    card_outer_w: f32,
    card_inner_w: f32,
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let ui_id = node.id.clone();
    let has_animate_prop = node.props.iter().any(|p| p.name == "animate");
    let has_keyframes_prop = node.props.iter().any(|p| p.name == "keyframes");
    let has_animate_on_prop = node.props.iter().any(|p| p.name == "animate-on");
    let options: [(&str, &str, Icon); 11] = [
        ("none", "なし", Icon::CloseX),
        ("fade-in", "フェードイン", Icon::Sparkles),
        ("scale-in", "ズームイン", Icon::Maximize),
        ("slide-up", "下から", Icon::ArrowUp),
        ("slide-down", "上から", Icon::ChevronDown),
        ("slide-left", "右から", Icon::ArrowRight),
        ("slide-right", "左から", Icon::ChevronRight),
        ("pulse", "脈動", Icon::Sparkles),
        ("float", "ふわふわ", Icon::ArrowUp),
        ("bounce", "弾む", Icon::ArrowUp),
        ("shake", "揺れる", Icon::Refresh),
    ];
    let mut grid = div().flex().flex_row().flex_wrap().gap(px(5.0)).w_full();
    let cols = 2usize;
    let cell_gap = 5.0_f32;
    for (idx, (value, label, icon)) in options.iter().enumerate() {
        let selected = if *value == "none" {
            !is_custom && current_preset.is_none() && spec.is_none()
        } else {
            !is_custom && current_preset.map(|p| p.keyword()) == Some(*value)
        };
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let preset_choice = if *value == "none" {
            None
        } else {
            AnimationPreset::from_keyword(value)
        };
        let mut ops = motion_preset_selection_ops(
            &edit_id,
            preset_choice,
            has_animate_prop,
            has_keyframes_prop,
        );
        if preset_choice.is_none() && has_animate_on_prop {
            ops.push(RewriteOp::RemoveNodeProp {
                node_id: edit_id.clone(),
                prop: "animate-on".to_string(),
            });
        }
        grid = grid.child(widgets::pill_button(
            format!("anim_preset:{ui_id}:{value}"),
            *label,
            Some(*icon),
            selected,
            true,
            false,
            Some(cell_inner_width(card_inner_w, cols, cell_gap, idx)),
            27.0,
            11.0,
            theme,
            move |window, cx| {
                if !ops.is_empty() {
                    on_commit(ops.clone(), window, cx);
                }
            },
        ));
    }

    // Converting from a preset keeps its keyframes, duration, and loop so fine-tuning starts
    // from what the designer already sees.
    let conversion_ops = motion_custom_conversion_ops(
        &edit_id,
        spec,
        node.props.iter().any(|p| p.name == "duration"),
        node.props.iter().any(|p| p.name == "loop"),
    );
    let on_commit_custom = Rc::clone(&callbacks.on_commit_ops);
    let already_custom = is_custom;
    let custom_button = widgets::pill_button(
        format!("anim_preset:{ui_id}:custom"),
        "カスタム",
        Some(Icon::Edit),
        is_custom,
        true,
        false,
        Some(card_inner_w),
        29.0,
        11.5,
        theme,
        move |window, cx| {
            if already_custom {
                return;
            }
            on_commit_custom(conversion_ops.clone(), window, cx);
        },
    );

    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("アニメーション", theme))
            .child(grid)
            .child(custom_button)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AnimationTriggerSource {
    pub(super) event: &'static str,
    pub(super) source_id: String,
}

pub(super) fn collect_animation_trigger_sources(
    node: &RenderNode,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<AnimationTriggerSource>,
) {
    if node.kind == "button" || node.kind == "text-field" {
        let source_id = node.source_id.clone().unwrap_or_else(|| node.id.clone());
        if seen.insert(source_id.clone()) {
            let event = if node.kind == "button" {
                "tap"
            } else {
                "submit"
            };
            out.push(AnimationTriggerSource { event, source_id });
        }
    }
    for child in &node.children {
        collect_animation_trigger_sources(child, seen, out);
    }
}

pub(super) fn matching_animation_trigger_targets<'a>(
    sources: &'a [AnimationTriggerSource],
    event: &str,
    query: &str,
) -> Vec<&'a AnimationTriggerSource> {
    let query_lower = query.trim().to_ascii_lowercase();
    sources
        .iter()
        .filter(|source| {
            source.event == event
                && (query_lower.is_empty()
                    || source
                        .source_id
                        .to_ascii_lowercase()
                        .contains(query_lower.as_str()))
        })
        .collect()
}

pub(super) fn parse_animation_trigger_keyword(
    current: Option<&str>,
) -> (Option<&str>, Option<&str>) {
    let Some(trigger) = current else {
        return (None, None);
    };
    let Some((event, source_id)) = trigger.trim().trim_start_matches(':').split_once('/') else {
        return (None, None);
    };
    let event = if event
        .trim()
        .trim_start_matches(':')
        .eq_ignore_ascii_case("tap")
    {
        "tap"
    } else if event
        .trim()
        .trim_start_matches(':')
        .eq_ignore_ascii_case("submit")
    {
        "submit"
    } else {
        return (None, None);
    };
    (Some(event), Some(source_id.trim()))
}

pub(super) fn motion_trigger_target_selection_ops(
    edit_id: &str,
    event: &str,
    source_id: &str,
) -> Vec<RewriteOp> {
    vec![RewriteOp::SetNodePropLiteral {
        node_id: edit_id.to_string(),
        prop: "animate-on".to_string(),
        value: LiteralValue::Keyword(format!("{event}/{source_id}")),
    }]
}

pub(super) fn motion_trigger_event_selection_ops(
    edit_id: &str,
    event: Option<&str>,
    current_target: Option<&str>,
    sources: &[AnimationTriggerSource],
    has_trigger_prop: bool,
) -> Vec<RewriteOp> {
    let Some(event) = event else {
        return motion_trigger_selection_ops(edit_id, None, has_trigger_prop);
    };
    let target = current_target
        .and_then(|target| {
            sources
                .iter()
                .find(|source| source.event == event && source.source_id == target)
        })
        .or_else(|| sources.iter().find(|source| source.event == event));
    let Some(target) = target else {
        return Vec::new();
    };
    motion_trigger_target_selection_ops(edit_id, event, &target.source_id)
}

pub(super) fn trigger_field_label(label: &'static str, theme: &ResolvedTheme) -> gpui::Div {
    div()
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_secondary)
        .child(label)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_motion_trigger_card(
    node: &RenderNode,
    client: &StudioClientState,
    edit_id: &str,
    ui_id: &str,
    current_trigger: Option<&str>,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut sources = Vec::new();
    if let Some(snapshot) = client.snapshot.as_ref() {
        let mut seen = std::collections::HashSet::new();
        collect_animation_trigger_sources(&snapshot.tree, &mut seen, &mut sources);
    }
    let (current_event, current_target) = parse_animation_trigger_keyword(current_trigger);
    let has_trigger_prop =
        node.props.iter().any(|p| p.name == "animate-on") || current_trigger.is_some();
    let has_tap = sources.iter().any(|source| source.event == "tap");
    let has_submit = sources.iter().any(|source| source.event == "submit");
    let events: [(&str, &str, bool); 3] = [
        ("appear", "表示したとき", true),
        ("tap", "押したとき", has_tap),
        ("submit", "送信したとき", has_submit),
    ];
    let menu_key = format!("{ui_id}:trigger_target");
    let target_menu_open =
        ui_state.trigger_target_menu_open_key.as_deref() == Some(menu_key.as_str());

    let cols = 3usize;
    let gap = 5.0_f32;
    let mut event_row = div().flex().flex_row().gap(px(gap)).w_full();
    for (idx, (event_key, label, enabled)) in events.iter().enumerate() {
        let selected = match current_event {
            Some(event) => *event_key == event,
            None => *event_key == "appear",
        };
        let event_choice = if *event_key == "appear" {
            None
        } else {
            Some(*event_key)
        };
        let ops = motion_trigger_event_selection_ops(
            edit_id,
            event_choice,
            current_target,
            &sources,
            has_trigger_prop,
        );
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let on_close_menu = Rc::clone(&callbacks.on_toggle_trigger_target_menu);
        let close_key = menu_key.clone();
        let close_on_commit = target_menu_open;
        event_row = event_row.child(widgets::pill_button(
            format!("anim_trigger_event:{ui_id}:{event_key}"),
            *label,
            None,
            selected,
            *enabled,
            false,
            Some(cell_inner_width(card_inner_w, cols, gap, idx)),
            27.0,
            11.0,
            theme,
            move |window, cx| {
                if !ops.is_empty() {
                    on_commit(ops.clone(), window, cx);
                }
                if close_on_commit {
                    on_close_menu(close_key.clone(), window, cx);
                }
            },
        ));
    }

    let mut fields = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w_full()
        .child(trigger_field_label("イベント", theme))
        .child(event_row);

    if let Some(event) = current_event {
        let display_target = current_target.unwrap_or("なし").to_string();
        let has_target = current_target.is_some();
        let mut target_col = div().flex().flex_col().gap(px(6.0)).w_full();
        if target_menu_open {
            let on_close = Rc::clone(&callbacks.on_toggle_trigger_target_menu);
            let close_key = menu_key.clone();
            target_col = target_col.child(
                div()
                    .id(SharedString::from(format!(
                        "trigger_target_trigger:{ui_id}"
                    )))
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
                            .child(inputs.trigger_target_search_input.clone()),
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
            let on_open = Rc::clone(&callbacks.on_toggle_trigger_target_menu);
            let open_key = menu_key.clone();
            target_col = target_col.child(
                div()
                    .id(SharedString::from(format!(
                        "trigger_target_trigger:{ui_id}"
                    )))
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
                        on_open(open_key.clone(), window, cx);
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(if has_target {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if has_target {
                                theme.text_primary
                            } else {
                                theme.text_secondary
                            })
                            .child(display_target),
                    )
                    .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
            );
        }

        if target_menu_open {
            let row_w = (card_inner_w - 12.0).max(120.0);
            let matching = matching_animation_trigger_targets(
                &sources,
                event,
                inputs.trigger_target_search_query,
            );
            let mut list = div()
                .id(SharedString::from(format!("trigger_target_drawer:{ui_id}")))
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(3.0))
                .w_full()
                .max_h(px(180.0))
                .overflow_y_scroll()
                .track_scroll(&ui_state.trigger_target_drawer_scroll)
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation());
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
                        .child("一致するターゲットなし"),
                );
            } else {
                for source in matching {
                    let selected = current_target == Some(source.source_id.as_str());
                    let ops =
                        motion_trigger_target_selection_ops(edit_id, event, &source.source_id);
                    let on_commit = Rc::clone(&callbacks.on_commit_ops);
                    let on_close = Rc::clone(&callbacks.on_toggle_trigger_target_menu);
                    let close_key = menu_key.clone();
                    list = list.child(render_style_option_row(
                        format!("trigger_target_pick:{ui_id}:{}", source.source_id),
                        source.source_id.clone(),
                        selected,
                        theme,
                        row_w,
                        move |window, cx| {
                            if !ops.is_empty() && !selected {
                                on_commit(ops.clone(), window, cx);
                            }
                            on_close(close_key.clone(), window, cx);
                        },
                    ));
                }
            }
            target_col = target_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .w_full()
                    .p(px(6.0))
                    .rounded(px(10.0))
                    .bg(theme.recessed_fill)
                    .child(list),
            );
        }

        fields = fields
            .child(trigger_field_label("ターゲット", theme))
            .child(target_col);
    }

    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("トリガー", theme))
            .child(fields)
    })
}

pub fn motion_trigger_selection_ops(
    edit_id: &str,
    keyword: Option<&str>,
    has_trigger_prop: bool,
) -> Vec<RewriteOp> {
    match keyword {
        Some(keyword) => vec![RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "animate-on".to_string(),
            value: LiteralValue::Keyword(keyword.to_string()),
        }],
        None if has_trigger_prop => vec![RewriteOp::RemoveNodeProp {
            node_id: edit_id.to_string(),
            prop: "animate-on".to_string(),
        }],
        None => Vec::new(),
    }
}

pub(super) fn render_motion_preview_card(
    edit_id: &str,
    animation_paused: bool,
    theme: &ResolvedTheme,
    card_outer_w: f32,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let on_replay = Rc::clone(&callbacks.on_replay_animation);
    let replay_id = edit_id.to_string();
    let on_pause = Rc::clone(&callbacks.on_toggle_animation_pause);
    let btn_w = cell_inner_width(card_inner_w, 2, 6.0, 0);
    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("プレビュー", theme)).child(
            div()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .w_full()
                .child(widgets::pill_button(
                    format!("motion_replay:{edit_id}"),
                    "再生",
                    Some(Icon::Play),
                    false,
                    true,
                    true,
                    Some(btn_w),
                    29.0,
                    11.5,
                    theme,
                    move |window, cx| {
                        on_replay(replay_id.clone(), window, cx);
                    },
                ))
                .child(widgets::pill_button(
                    format!("motion_pause:{edit_id}"),
                    if animation_paused {
                        "再開"
                    } else {
                        "一時停止"
                    },
                    Some(if animation_paused {
                        Icon::Play
                    } else {
                        Icon::Pause
                    }),
                    false,
                    true,
                    true,
                    Some(btn_w),
                    29.0,
                    11.5,
                    theme,
                    move |window, cx| {
                        on_pause(window, cx);
                    },
                )),
        )
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_motion_timing_card(
    edit_id: &str,
    ui_id: &str,
    duration_ms: f32,
    delay_ms: f32,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mono = fonts.mono();
    let duration_key = format!("num:{ui_id}:duration");
    let delay_key = format!("num:{ui_id}:delay");
    let duration_entity = inputs.entities.get(&duration_key);
    let delay_entity = inputs.entities.get(&delay_key);
    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let duration_drag: Rc<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App)> = {
        let on_drag = Rc::clone(&on_drag);
        let target = SliderTarget::NodeNumber {
            node_id: edit_id.to_string(),
            prop: "duration".to_string(),
            min: 50.0,
            max: 5000.0,
            percent: false,
        };
        Rc::new(move |ev, bounds, window, cx| {
            on_drag(target.clone(), bounds, ev, window, cx);
        })
    };
    let delay_drag: Rc<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App)> = {
        let target = SliderTarget::NodeNumber {
            node_id: edit_id.to_string(),
            prop: "delay".to_string(),
            min: 0.0,
            max: 3000.0,
            percent: false,
        };
        Rc::new(move |ev, bounds, window, cx| {
            on_drag(target.clone(), bounds, ev, window, cx);
        })
    };
    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("タイミング", theme))
            .child(render_motion_channel_row(
                format!("motion_duration:{ui_id}"),
                "時間",
                duration_ms.clamp(50.0, 5000.0) as f64,
                50.0,
                5000.0,
                "ms",
                duration_entity,
                None,
                mono.clone(),
                card_inner_w,
                theme,
                duration_drag,
            ))
            .child(render_motion_channel_row(
                format!("motion_delay:{ui_id}"),
                "開始まで",
                delay_ms.clamp(0.0, 3000.0) as f64,
                0.0,
                3000.0,
                "ms",
                delay_entity,
                None,
                mono,
                card_inner_w,
                theme,
                delay_drag,
            ))
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_motion_easing_card(
    edit_id: &str,
    ui_id: &str,
    custom_selected: bool,
    current_easing: Option<AnimationEasing>,
    current_curve: CubicBezier,
    easing_is_set: bool,
    theme: &ResolvedTheme,
    card_outer_w: f32,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let options: [(&str, &str, AnimationEasing); 5] = [
        ("linear", "一定", AnimationEasing::Linear),
        ("ease-in", "ゆっくり開始", AnimationEasing::EaseIn),
        ("ease-out", "ゆっくり停止", AnimationEasing::EaseOut),
        ("ease-in-out", "なめらか", AnimationEasing::EaseInOut),
        ("spring", "バネ", AnimationEasing::Spring),
    ];
    let cols = 3usize;
    let gap = 5.0_f32;
    let mut grid = div().flex().flex_row().flex_wrap().gap(px(gap)).w_full();
    for (idx, (value, label, easing)) in options.iter().enumerate() {
        let selected = !custom_selected && current_easing == Some(*easing);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let ref_val = value.to_string();
        grid = grid.child(widgets::pill_button(
            format!("anim_easing:{ui_id}:{value}"),
            *label,
            None,
            selected,
            true,
            false,
            Some(cell_inner_width(card_inner_w, cols, gap, idx)),
            27.0,
            11.0,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: "easing".to_string(),
                        value: LiteralValue::Keyword(ref_val.clone()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }
    let custom_encoded = current_curve.encode();
    let on_commit_custom = Rc::clone(&callbacks.on_commit_ops);
    let custom_nid = edit_id.to_string();
    let custom_already = custom_selected;
    grid = grid.child(widgets::pill_button(
        format!("anim_easing:{ui_id}:custom"),
        "カスタム",
        None,
        custom_selected,
        true,
        false,
        Some(cell_inner_width(card_inner_w, cols, gap, 5)),
        27.0,
        11.0,
        theme,
        move |window, cx| {
            if custom_already {
                return;
            }
            on_commit_custom(
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: custom_nid.clone(),
                    prop: "easing".to_string(),
                    value: LiteralValue::Str(custom_encoded.clone()),
                }],
                window,
                cx,
            );
        },
    ));

    let on_curve = Rc::clone(&callbacks.on_start_curve_drag);
    let curve_node = edit_id.to_string();
    let graph = widgets::motion_curve_graph(
        format!("motion_curve:{ui_id}"),
        card_inner_w,
        112.0,
        current_curve,
        theme,
        move |handle, bounds, ev, window, cx| {
            on_curve(curve_node.clone(), handle, bounds, ev, window, cx);
        },
    );

    let reset_btn = if easing_is_set {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        Some(widgets::icon_circle_button(
            format!("motion_easing_reset:{ui_id}"),
            Icon::RotateCcw,
            24.0,
            false,
            true,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::RemoveNodeProp {
                        node_id: nid.clone(),
                        prop: "easing".to_string(),
                    }],
                    window,
                    cx,
                );
            },
        ))
    } else {
        None
    };

    inspector_card(theme, card_outer_w, false, |card| {
        let mut header = motion_card_title("動きの緩急", theme);
        if let Some(reset) = reset_btn {
            header = header.child(reset);
        }
        card.child(header).child(grid).child(graph)
    })
}

pub(super) fn render_motion_loop_card(
    edit_id: &str,
    current_loop: AnimationLoop,
    theme: &ResolvedTheme,
    card_outer_w: f32,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let options: [(&str, &str, AnimationLoop); 3] = [
        ("once", "1回", AnimationLoop::Once),
        ("infinite", "繰り返す", AnimationLoop::Infinite),
        ("alternate", "往復", AnimationLoop::Alternate),
    ];
    let cols = 3usize;
    let gap = 5.0_f32;
    let mut row = div().flex().flex_row().gap(px(gap)).w_full();
    for (idx, (value, label, mode)) in options.iter().enumerate() {
        let selected = current_loop == *mode;
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let ref_val = value.to_string();
        row = row.child(widgets::pill_button(
            format!("anim_loop:{nid}:{value}"),
            *label,
            None,
            selected,
            true,
            false,
            Some(cell_inner_width(card_inner_w, cols, gap, idx)),
            27.0,
            11.0,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: "loop".to_string(),
                        value: LiteralValue::Keyword(ref_val.clone()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }
    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("繰り返し", theme)).child(row)
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_motion_keyframes_card(
    edit_id: &str,
    ui_id: &str,
    keyframes: &[AnimationKeyframe],
    selected: usize,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let selected = clamp_selected_keyframe(keyframes, selected);
    let len = keyframes.len();
    let add_payload = insert_keyframe_at_midpoint(keyframes, selected);
    let remove_payload = remove_keyframe_at(keyframes, selected);
    let can_add = add_payload.is_some();
    let can_remove = remove_payload.is_some();
    let on_update = Rc::clone(&callbacks.on_motion_update_keyframes);
    let on_update_remove = Rc::clone(&on_update);
    let update_id_add = edit_id.to_string();
    let update_id_remove = edit_id.to_string();
    let add_button = widgets::pill_button(
        format!("motion_kf_add:{ui_id}"),
        "追加",
        None,
        false,
        can_add,
        true,
        None,
        24.0,
        10.5,
        theme,
        move |window, cx| {
            if let Some((next, next_selected)) = add_payload.clone() {
                on_update(update_id_add.clone(), next, Some(next_selected), window, cx);
            }
        },
    );
    let remove_button = widgets::pill_button(
        format!("motion_kf_remove:{ui_id}"),
        "削除",
        None,
        false,
        can_remove,
        true,
        None,
        24.0,
        10.5,
        theme,
        move |window, cx| {
            if let Some((next, next_selected)) = remove_payload.clone() {
                on_update_remove(
                    update_id_remove.clone(),
                    next,
                    Some(next_selected),
                    window,
                    cx,
                );
            }
        },
    );
    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .w_full()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .whitespace_nowrap()
                        .child("キーフレーム"),
                )
                .child(widgets::neutral_badge_pill(
                    format!("{} / {}", selected + 1, len),
                    false,
                    theme,
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(add_button)
                .child(remove_button),
        );

    let on_select = Rc::clone(&callbacks.on_motion_select_keyframe);
    let select_ui_id = ui_id.to_string();
    let timeline = widgets::motion_keyframe_timeline(
        "motion_kf_track",
        ui_id,
        card_inner_w,
        keyframes,
        selected,
        theme,
        move |idx, window, cx| {
            on_select(select_ui_id.clone(), idx, window, cx);
        },
    );

    let selected_kf = keyframes[selected];
    let mono = fonts.mono();
    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let make_channel_drag =
        |channel: KeyframeChannel,
         index: usize,
         min: f64,
         max: f64|
         -> Rc<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App)> {
            let on_drag = Rc::clone(&on_drag);
            let target = SliderTarget::MotionKeyframe {
                node_id: edit_id.to_string(),
                keyframe_index: index,
                channel,
                min,
                max,
            };
            Rc::new(move |ev, bounds, window, cx| {
                on_drag(target.clone(), bounds, ev, window, cx);
            })
        };

    let mut card_col = div().flex().flex_col().gap(px(6.0)).w_full();
    // Endpoints stay anchored at 0% / 100%; only internal keyframes expose an editable position row.
    if selected > 0 && selected + 1 < len {
        let time_min = (keyframes[selected - 1].at_percent.round() + 1.0) as f64;
        let time_max = (keyframes[selected + 1].at_percent.round() - 1.0) as f64;
        if time_min <= time_max {
            let time_key = keyframe_input_key(ui_id, selected, KeyframeChannel::Time);
            let time_entity = inputs.entities.get(&time_key);
            let time_value = (selected_kf.at_percent as f64).clamp(time_min, time_max);
            card_col = card_col.child(render_motion_channel_row(
                format!("motion_kf_time:{ui_id}"),
                "位置",
                time_value,
                time_min,
                time_max,
                "%",
                time_entity,
                Some(format_number(time_value)),
                mono.clone(),
                card_inner_w,
                theme,
                make_channel_drag(KeyframeChannel::Time, selected, time_min, time_max),
            ));
        }
    }
    for (channel, label) in [
        (KeyframeChannel::Opacity, "不透明度"),
        (KeyframeChannel::X, "横移動"),
        (KeyframeChannel::Y, "縦移動"),
        (KeyframeChannel::Scale, "拡大率"),
        (KeyframeChannel::Rotate, "回転"),
    ] {
        let (target_min, target_max) = channel.slider_range();
        let value = channel.value(&selected_kf);
        let key = keyframe_input_key(ui_id, selected, channel);
        let entity = inputs.entities.get(&key);
        card_col = card_col.child(render_motion_channel_row(
            format!("motion_kf_{}:{ui_id}:{selected}", channel.key()),
            label,
            value.clamp(target_min, target_max),
            target_min,
            target_max,
            channel.unit(),
            entity,
            Some(channel.format_value(value)),
            mono.clone(),
            card_inner_w,
            theme,
            make_channel_drag(channel, selected, target_min, target_max),
        ));
    }

    inspector_card(theme, card_outer_w, false, |card| {
        card.child(header).child(timeline).child(card_col)
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_motion_channel_row(
    id: String,
    label: &'static str,
    value: f64,
    min: f64,
    max: f64,
    unit: &'static str,
    input_entity: Option<&Entity<StudioTextInput>>,
    fallback_text: Option<String>,
    mono: SharedString,
    row_width: f32,
    theme: &ResolvedTheme,
    on_start_drag: Rc<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App)>,
) -> AnyElement {
    let label_w = 54.0_f32;
    let box_w = 58.0_f32;
    let unit_w = 18.0_f32;
    let slider_w = (row_width - label_w - box_w - unit_w - 22.0).max(64.0);
    let num_box = if let Some(entity) = input_entity {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .w(px(box_w))
            .h(px(26.0))
            .px(px(6.0))
            .rounded(px(7.0))
            .bg(theme.recessed_fill)
            .flex_shrink_0()
            .child(div().flex_1().min_w_0().child(entity.clone()))
    } else {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .w(px(box_w))
            .h(px(26.0))
            .px(px(6.0))
            .rounded(px(7.0))
            .bg(theme.recessed_fill)
            .flex_shrink_0()
            .child(
                div()
                    .font_family(mono)
                    .text_size(px(11.5))
                    .text_color(theme.text_primary)
                    .child(fallback_text.unwrap_or_else(|| format_number(value))),
            )
    };
    div()
        .id(SharedString::from(format!("motion_row:{id}")))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .w_full()
        .min_h(px(26.0))
        .child(
            div()
                .w(px(label_w))
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(theme.text_secondary)
                .whitespace_nowrap()
                .child(label),
        )
        .child(widgets::swiftui_slider(
            format!("motion_slider:{id}"),
            slider_w,
            value.clamp(min, max),
            min,
            max,
            None,
            true,
            theme,
            move |ev, bounds, window, cx| {
                on_start_drag(ev, bounds, window, cx);
            },
        ))
        .child(num_box)
        .child(
            div()
                .w(px(unit_w))
                .flex_shrink_0()
                .text_size(px(10.5))
                .text_color(theme.text_secondary)
                .child(unit),
        )
        .into_any_element()
}

/// Builds keyframe input specs for the Motion tab's custom timeline.
pub(super) fn collect_motion_input_specs(
    client: &StudioClientState,
    node: &RenderNode,
    ui_state: &InspectorUiState,
    specs: &mut Vec<InspectorInputSpec>,
) {
    let props = client.effective_props(node);
    let spec = AnimationSpec::from_resolved_props(&props);
    let animate_raw = resolved_keyword(&props, "animate");
    let parsed_keyframes = props.get("keyframes").and_then(|v| match v {
        ResolvedPropValue::String { value } => parse_keyframes(value).ok(),
        _ => None,
    });
    let is_custom = animate_raw.as_deref() == Some("custom")
        || (animate_raw.is_none() && parsed_keyframes.is_some());
    let current_preset = spec.as_ref().and_then(|s| s.preset).or_else(|| {
        animate_raw
            .as_deref()
            .and_then(AnimationPreset::from_keyword)
    });
    let is_active = spec.is_some() || is_custom;
    if node_shows_state_transition_editor(node, client) {
        let is_set_or_live = props.contains_key("transition-duration");
        let val = match props.get("transition-duration") {
            Some(ResolvedPropValue::Number { value }) if value.is_finite() => *value,
            _ => 0.0,
        };
        specs.push(InspectorInputSpec {
            key: format!("num:{}:transition-duration", node.id),
            initial_value: if is_set_or_live {
                format_number(val)
            } else {
                String::new()
            },
            placeholder: "0".to_string(),
            monospace: true,
            align_right: true,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
    }
    if !is_active {
        return;
    }
    let duration_default = spec.as_ref().map(|s| s.duration_ms).unwrap_or_else(|| {
        current_preset
            .map(AnimationSpec::default_duration_ms)
            .unwrap_or(refinel_core::animation::DEFAULT_DURATION_MS)
    });
    for (prop, default_value) in [("duration", duration_default), ("delay", 0.0_f32)] {
        let is_set_or_live = props.contains_key(prop);
        let value = match prop {
            "duration" => spec
                .as_ref()
                .map(|s| s.duration_ms)
                .unwrap_or(default_value),
            _ => spec.as_ref().map(|s| s.delay_ms).unwrap_or(default_value),
        };
        specs.push(InspectorInputSpec {
            key: format!("num:{}:{prop}", node.id),
            initial_value: if is_set_or_live {
                format_number(value as f64)
            } else {
                String::new()
            },
            placeholder: format_number(default_value as f64),
            monospace: true,
            align_right: true,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
    }
    if !is_custom {
        return;
    }
    let keyframes = parsed_keyframes.unwrap_or_else(default_custom_keyframes);
    let selected = ui_state.selected_keyframe(&node.id, keyframes.len());
    let kf = keyframes[selected];
    let time_is_internal = selected > 0 && selected + 1 < keyframes.len();
    if time_is_internal {
        let time_min = keyframes[selected - 1].at_percent.round() + 1.0;
        let time_max = keyframes[selected + 1].at_percent.round() - 1.0;
        if time_min <= time_max {
            specs.push(InspectorInputSpec {
                key: keyframe_input_key(&node.id, selected, KeyframeChannel::Time),
                initial_value: format_number(kf.at_percent as f64),
                placeholder: String::new(),
                monospace: true,
                align_right: true,
                sync_from_external: true,
                multiline: false,
                max_lines: 1,
            });
        }
    }
    for channel in [
        KeyframeChannel::Opacity,
        KeyframeChannel::X,
        KeyframeChannel::Y,
        KeyframeChannel::Scale,
        KeyframeChannel::Rotate,
    ] {
        specs.push(InspectorInputSpec {
            key: keyframe_input_key(&node.id, selected, channel),
            initial_value: channel.format_value(channel.value(&kf)),
            placeholder: String::new(),
            monospace: true,
            align_right: true,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_animation_preset_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    theme: &ResolvedTheme,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node);
    let current = match effective {
        ResolvedPropValue::Keyword { value } => value.trim().trim_start_matches(':').to_string(),
        _ => String::new(),
    };
    let options: [(&str, &str, Icon); 11] = [
        ("none", "なし", Icon::CloseX),
        ("fade-in", "フェードイン", Icon::Sparkles),
        ("scale-in", "ズームイン", Icon::Maximize),
        ("slide-up", "下から", Icon::ArrowUp),
        ("slide-down", "上から", Icon::ChevronDown),
        ("slide-left", "右から", Icon::ArrowRight),
        ("slide-right", "左から", Icon::ChevronRight),
        ("pulse", "脈動", Icon::Sparkles),
        ("float", "ふわふわ", Icon::ArrowUp),
        ("bounce", "弾む", Icon::ArrowUp),
        ("shake", "揺れる", Icon::Refresh),
    ];
    let mut grid = div().flex().flex_row().flex_wrap().gap(px(2.0)).w_full();
    let label_w = 16.0_f32;
    let cols = 2usize;
    let cell_gap = 5.0_f32;
    let per_cell = ((card_inner_w - cell_gap) / cols as f32).floor().max(70.0);
    for (idx, (value, label, icon)) in options.iter().enumerate() {
        let selected = if *value == "none" {
            !is_set_or_live || current.is_empty() || current == "none"
        } else {
            is_set_or_live && current.eq_ignore_ascii_case(value)
        };
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let pname = prop_name.to_string();
        let ref_val = value.to_string();
        if *value == "none" {
            grid = grid.child(widgets::pill_button(
                format!("anim_preset:{}:{value}", node.id),
                *label,
                Some(*icon),
                selected,
                true,
                false,
                Some(cell_inner_width(card_inner_w, cols, cell_gap, idx)),
                27.0,
                11.0,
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
        } else {
            grid = grid.child(widgets::pill_button(
                format!("anim_preset:{}:{value}", node.id),
                *label,
                Some(*icon),
                selected,
                true,
                false,
                Some(cell_inner_width(card_inner_w, cols, cell_gap, idx)),
                27.0,
                11.0,
                theme,
                move |window, cx| {
                    on_commit(
                        vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: pname.clone(),
                            value: LiteralValue::Keyword(ref_val.clone()),
                        }],
                        window,
                        cx,
                    );
                },
            ));
        }
    }
    let _ = label_w;
    let _ = per_cell;
    grid.into_any_element()
}
