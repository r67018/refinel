use super::*;

fn sample_node(kind: &str, props: Vec<ResolvedProp>) -> RenderNode {
    RenderNode {
        id: format!("sample_{kind}"),
        source_id: None,
        component_name: None,
        kind: kind.to_string(),
        props,
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: Vec::new(),
    }
}

#[test]
fn expanded_color_picker_resyncs_on_external_change() {
    let mut state = InspectorUiState::default();
    let key = "lit_color:title:color";
    let blue_hsv = state.sync_color_picker_external(key, "#2563EB");
    let red_hsv = state.sync_color_picker_external(key, "#EF4444");
    assert!((red_hsv.0 - blue_hsv.0).abs() > 0.2);
}

#[test]
fn text_node_exposes_all_configurable_slots_across_categories() {
    let node = sample_node(
        "text",
        vec![ResolvedProp {
            name: "value".to_string(),
            value: ResolvedPropValue::String {
                value: "Hello".to_string(),
            },
            provenance: PropProvenance::Literal {
                source: "\"Hello\"".to_string(),
            },
        }],
    );

    let text_slots: Vec<String> = category_prop_slots(&node, InspectorCategory::Text)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        text_slots,
        vec![
            "font",
            "weight",
            "size",
            "italic",
            "tabular-nums",
            "align",
            "wrap",
            "icon"
        ]
    );

    let layout_slots = category_prop_slots(&node, InspectorCategory::Layout);
    assert_eq!(
        layout_slots
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["padding", "margin", "z-index", "width", "height"]
    );

    let appearance_slots = category_prop_slots(&node, InspectorCategory::Appearance);
    assert_eq!(
        appearance_slots
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["color", "bg", "border-color", "radius", "shadow", "border"]
    );
    assert!(appearance_slots.iter().all(|s| s.prop.is_none()));
}

#[test]
fn border_properties_expose_numeric_and_color_editors() {
    assert_eq!(
        InspectorCategory::for_prop("box", "border"),
        InspectorCategory::Appearance
    );
    assert_eq!(
        InspectorCategory::for_prop("box", "shadow"),
        InspectorCategory::Appearance
    );
    assert_eq!(
        InspectorCategory::for_prop("box", "radius"),
        InspectorCategory::Appearance
    );
    assert_eq!(
        InspectorCategory::for_prop("box", "border-color"),
        InspectorCategory::Appearance
    );
    assert_eq!(
        InspectorCategory::for_prop("box", "bg"),
        InspectorCategory::Appearance
    );
    assert_eq!(
        InspectorCategory::for_prop("text", "color"),
        InspectorCategory::Appearance
    );

    let node = sample_node(
        "box",
        vec![
            ResolvedProp {
                name: "border".to_string(),
                value: ResolvedPropValue::Number { value: 2.0 },
                provenance: PropProvenance::Literal {
                    source: "2".to_string(),
                },
            },
            ResolvedProp {
                name: "border-color".to_string(),
                value: ResolvedPropValue::Color {
                    light: "#EF4444".to_string(),
                    dark: "#F87171".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"#EF4444\"".to_string(),
                },
            },
        ],
    );
    let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
    client.snapshot = Some(refinel_core::RuntimeSnapshot {
        app_name: "Test".to_string(),
        screen: "Home".to_string(),
        screens: vec!["Home".to_string()],
        can_go_back: false,
        tokens: TokensSnapshot {
            colors: Vec::new(),
            spaces: Vec::new(),
            radii: Vec::new(),
            styles: Vec::new(),
            assets: Vec::new(),
            project_root: None,
            screens: Vec::new(),
            screen_summaries: Vec::new(),
            components: Vec::new(),
            usage_counts: std::collections::BTreeMap::new(),
        },
        capabilities: Vec::new(),
        state: std::collections::BTreeMap::new(),
        shared_state: std::collections::BTreeMap::new(),
        derived: std::collections::BTreeMap::new(),
        tree: node,
        revision: 1,
        component_prop_links: Default::default(),
    });
    client.selected_node_id = Some("sample_box".to_string());

    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Appearance);
    let appearance_specs = collect_inspector_input_specs(&client, &ui, false);
    let border_spec = appearance_specs
        .iter()
        .find(|s| s.key == "num:sample_box:border")
        .expect("border numeric input spec");
    assert_eq!(border_spec.initial_value, "2");
    assert!(border_spec.monospace);

    ui.expand_color_picker("lit_color:sample_box:border-color");
    let appearance_specs = collect_inspector_input_specs(&client, &ui, false);
    let color_spec = appearance_specs
        .iter()
        .find(|s| s.key == "hex:lit_color:sample_box:border-color")
        .expect("border color hex input spec");
    assert_eq!(color_spec.initial_value, "#EF4444");
}

#[test]
fn all_element_kinds_share_canonical_category_tab_order() {
    let canonical = InspectorCategory::ALL;
    assert_eq!(InspectorCategory::Appearance.label(), "見た目");
    assert_eq!(
        InspectorCategory::parse("appearance"),
        Some(InspectorCategory::Appearance)
    );
    assert_eq!(
        InspectorCategory::parse("見た目"),
        Some(InspectorCategory::Appearance)
    );
    assert_eq!(
        InspectorCategory::parse("color"),
        Some(InspectorCategory::Appearance)
    );
    assert_eq!(
        canonical,
        [
            InspectorCategory::Text,
            InspectorCategory::Appearance,
            InspectorCategory::Layout,
            InspectorCategory::Motion,
        ]
    );

    for kind in ["text", "button", "text-field"] {
        assert_eq!(InspectorCategory::for_kind(kind), &canonical);
    }
    for kind in ["vstack", "hstack", "box"] {
        assert_eq!(
            InspectorCategory::for_kind(kind),
            &[
                InspectorCategory::Appearance,
                InspectorCategory::Layout,
                InspectorCategory::Motion,
            ]
        );
    }
    for kind in ["text", "button", "text-field", "vstack", "hstack", "box"] {
        let positions: Vec<usize> = InspectorCategory::for_kind(kind)
            .iter()
            .map(|cat| {
                canonical
                    .iter()
                    .position(|c| c == cat)
                    .expect("category present in canonical order")
            })
            .collect();
        assert!(
            positions.windows(2).all(|w| w[0] < w[1]),
            "tabs for '{kind}' must follow canonical order"
        );
    }
}

#[test]
fn container_resolves_unavailable_text_category_to_first_tab() {
    let mut state = InspectorUiState::default();
    let vstack = sample_node("vstack", Vec::new());
    state.on_selection_changed(Some(&vstack), None);
    assert_eq!(state.active_category, InspectorCategory::Appearance);
}

#[test]
fn each_element_restores_its_last_open_category() {
    let mut state = InspectorUiState::default();
    let text_a = sample_node("text", Vec::new());
    let text_b = RenderNode {
        id: "sample_text_b".to_string(),
        ..sample_node("text", Vec::new())
    };
    let vstack = sample_node("vstack", Vec::new());

    // Text -> container -> Text keeps the Text tab that was open.
    state.on_selection_changed(Some(&text_a), None);
    assert_eq!(state.active_category, InspectorCategory::Text);
    state.on_selection_changed(Some(&vstack), None);
    assert_eq!(state.active_category, InspectorCategory::Appearance);
    state.on_selection_changed(Some(&text_a), None);
    assert_eq!(state.active_category, InspectorCategory::Text);

    // Layout opened on one element does not leak to another element.
    state.set_category(InspectorCategory::Layout);
    state.on_selection_changed(Some(&text_b), None);
    assert_eq!(state.active_category, InspectorCategory::Text);
    state.on_selection_changed(Some(&text_a), None);
    assert_eq!(state.active_category, InspectorCategory::Layout);
    state.on_selection_changed(Some(&text_b), None);
    assert_eq!(state.active_category, InspectorCategory::Text);

    // A property-driven tab selection is remembered for its element as well.
    state.on_selection_changed(Some(&text_b), Some("bg"));
    assert_eq!(state.active_category, InspectorCategory::Appearance);
    state.on_selection_changed(Some(&vstack), None);
    state.on_selection_changed(Some(&text_b), None);
    assert_eq!(state.active_category, InspectorCategory::Appearance);
}

#[test]
fn button_and_text_field_hide_non_manual_action_and_bind_props() {
    let btn = sample_node(
        "button",
        vec![
            ResolvedProp {
                name: "label".to_string(),
                value: ResolvedPropValue::String {
                    value: "+1".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"+1\"".to_string(),
                },
            },
            ResolvedProp {
                name: "on-tap".to_string(),
                value: ResolvedPropValue::Action {
                    name: "increment".to_string(),
                    args: Vec::new(),
                },
                provenance: PropProvenance::Literal {
                    source: "(call increment)".to_string(),
                },
            },
        ],
    );
    let btn_names: Vec<String> = category_prop_slots(&btn, InspectorCategory::Text)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        btn_names,
        vec!["font", "weight", "size", "italic", "tabular-nums", "icon"]
    );

    let tf = sample_node(
        "text-field",
        vec![
            ResolvedProp {
                name: "bind".to_string(),
                value: ResolvedPropValue::StateBind {
                    state_name: "memo".to_string(),
                    value: String::new(),
                },
                provenance: PropProvenance::Literal {
                    source: "memo".to_string(),
                },
            },
            ResolvedProp {
                name: "on-submit".to_string(),
                value: ResolvedPropValue::Action {
                    name: "submit-task".to_string(),
                    args: Vec::new(),
                },
                provenance: PropProvenance::Expression {
                    source: "(call submit-task)".to_string(),
                },
            },
        ],
    );
    let tf_names: Vec<String> = category_prop_slots(&tf, InspectorCategory::Text)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        tf_names,
        vec![
            "placeholder",
            "font",
            "weight",
            "size",
            "italic",
            "tabular-nums",
            "align"
        ]
    );
    assert_eq!(keyword_display_label("leading"), "左揃え");
    assert_eq!(keyword_display_label("top-trailing"), "右上");
    assert_eq!(keyword_display_label("wrap"), "折り返す");
    assert_eq!(keyword_display_label("nowrap"), "折り返さない");
    assert_eq!(keyword_display_label("ellipsis"), "省略");
    assert_eq!(prop_display_title("text", "wrap"), "折り返し");
}

#[test]
fn align_defaults_to_leading_for_containers_and_text() {
    for kind in ["vstack", "zstack", "box"] {
        assert_eq!(
            default_prop_value(kind, "align", false),
            ResolvedPropValue::Keyword {
                value: "top-leading".to_string(),
            },
            "align default for {kind}"
        );
    }
    for kind in ["hstack", "text", "text-field"] {
        assert_eq!(
            default_prop_value(kind, "align", false),
            ResolvedPropValue::Keyword {
                value: "leading".to_string(),
            },
            "align default for {kind}"
        );
    }
}

#[test]
fn align_axis_editing_preserves_the_other_axis() {
    assert_eq!(
        align_axis_keyword(Some("top-leading"), Some(AxisAlign::End), None),
        "top-trailing"
    );
    assert_eq!(
        align_axis_keyword(Some("top-leading"), None, Some(AxisAlign::End)),
        "bottom-leading"
    );
    assert_eq!(
        align_axis_keyword(None, Some(AxisAlign::End), None),
        "top-trailing"
    );
    assert_eq!(
        align_axis_keyword(None, None, Some(AxisAlign::End)),
        "bottom-leading"
    );
    assert_eq!(
        align_axis_keyword(None, Some(AxisAlign::Center), None),
        "top"
    );
    assert_eq!(
        align_axis_keyword(None, None, Some(AxisAlign::Center)),
        "leading"
    );
    assert_eq!(
        align_axis_keyword(Some("top"), Some(AxisAlign::Center), None),
        "top"
    );
    assert_eq!(
        align_axis_keyword(
            Some("top"),
            Some(AxisAlign::Center),
            Some(AxisAlign::Center)
        ),
        "center"
    );
    assert_eq!(axis_align_index(AxisAlign::Start), 0);
    assert_eq!(axis_align_index(AxisAlign::Center), 1);
    assert_eq!(axis_align_index(AxisAlign::End), 2);
}

#[test]
fn icon_or_expression_text_keeps_inspector_text_field() {
    let literal = PropProvenance::Literal {
        source: "\"Hello\"".to_string(),
    };
    let icon_text = sample_node(
        "text",
        vec![
            ResolvedProp {
                name: "value".to_string(),
                value: ResolvedPropValue::String {
                    value: "Hello".to_string(),
                },
                provenance: literal.clone(),
            },
            ResolvedProp {
                name: "icon".to_string(),
                value: ResolvedPropValue::Icon {
                    name: "plus".to_string(),
                    shapes: Vec::new(),
                },
                provenance: literal.clone(),
            },
        ],
    );
    let icon_text_slots: Vec<String> = category_prop_slots(&icon_text, InspectorCategory::Text)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        icon_text_slots,
        vec![
            "value",
            "font",
            "weight",
            "size",
            "italic",
            "tabular-nums",
            "align",
            "wrap",
            "icon"
        ]
    );

    let dynamic_button = sample_node(
        "button",
        vec![ResolvedProp {
            name: "label".to_string(),
            value: ResolvedPropValue::String {
                value: "Save".to_string(),
            },
            provenance: PropProvenance::Expression {
                source: "(str count)".to_string(),
            },
        }],
    );
    let dynamic_button_slots: Vec<String> =
        category_prop_slots(&dynamic_button, InspectorCategory::Text)
            .into_iter()
            .map(|s| s.name)
            .collect();
    assert_eq!(
        dynamic_button_slots,
        vec![
            "label",
            "font",
            "weight",
            "size",
            "italic",
            "tabular-nums",
            "icon"
        ]
    );
}

#[test]
fn unset_numeric_shows_auto_while_explicit_zero_shows_zero() {
    let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
    let box_node = sample_node(
        "box",
        vec![ResolvedProp {
            name: "radius".to_string(),
            value: ResolvedPropValue::Number { value: 0.0 },
            provenance: PropProvenance::Literal {
                source: "0".to_string(),
            },
        }],
    );
    let mut root_node = sample_node("vstack", Vec::new());
    root_node.id = "home".to_string();
    root_node.children.push(box_node);
    client.snapshot = Some(refinel_core::RuntimeSnapshot {
        app_name: "Test".to_string(),
        screen: "Home".to_string(),
        screens: vec!["Home".to_string()],
        can_go_back: false,
        tokens: TokensSnapshot {
            colors: Vec::new(),
            spaces: Vec::new(),
            radii: Vec::new(),
            styles: Vec::new(),
            assets: Vec::new(),
            project_root: None,
            screens: Vec::new(),
            screen_summaries: Vec::new(),
            components: Vec::new(),
            usage_counts: std::collections::BTreeMap::new(),
        },
        capabilities: Vec::new(),
        state: std::collections::BTreeMap::new(),
        shared_state: std::collections::BTreeMap::new(),
        derived: std::collections::BTreeMap::new(),
        tree: root_node,
        revision: 1,
        component_prop_links: Default::default(),
    });
    client.selected_node_id = Some("sample_box".to_string());

    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Appearance);
    let specs = collect_inspector_input_specs(&client, &ui, true);

    let radius = specs
        .iter()
        .find(|s| s.key == "num:sample_box:radius")
        .expect("explicit zero radius spec");
    assert_eq!(radius.initial_value, "0");
    assert!(radius.monospace);

    ui.set_category(InspectorCategory::Layout);
    let specs = collect_inspector_input_specs(&client, &ui, true);

    assert!(
        specs.iter().all(|s| s.key != "num:sample_box:width"),
        "content-sized width uses the 3-way mode control instead of a numeric input"
    );

    let padding = specs
        .iter()
        .find(|s| s.key == "num:sample_box:padding")
        .expect("unset padding spec");
    assert_eq!(padding.initial_value, "");
    assert_eq!(padding.placeholder, "自動");
    assert!(!padding.monospace);

    let margin = specs
        .iter()
        .find(|s| s.key == "num:sample_box:margin")
        .expect("unset margin spec");
    assert_eq!(margin.initial_value, "");
    assert_eq!(margin.placeholder, "自動");
    assert!(!margin.monospace);
}

#[test]
fn for_node_is_skipped_from_static_prop_editing_and_labeled_in_japanese() {
    assert_eq!(node_kind_display_name("for"), "リスト");
    assert_eq!(node_kind_display_name("if"), "条件分岐");
    assert!(InspectorCategory::for_kind("for").is_empty());

    let row = RenderNode {
        id: "task_row#1".to_string(),
        source_id: Some("task_row".to_string()),
        component_name: None,
        kind: "hstack".to_string(),
        props: Vec::new(),
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: Vec::new(),
    };
    let for_node = RenderNode {
        id: "task_list".to_string(),
        source_id: None,
        component_name: None,
        kind: "for".to_string(),
        props: Vec::new(),
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: vec![row],
    };

    assert!(category_prop_slots(&for_node, InspectorCategory::Text).is_empty());
    assert!(category_prop_slots(&for_node, InspectorCategory::Layout).is_empty());
    assert!(category_prop_slots(&for_node, InspectorCategory::Appearance).is_empty());

    let mut flat = Vec::new();
    flatten_nodes(&for_node, &mut flat);
    let ids: Vec<&str> = flat.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, vec!["task_row#1"]);
}

#[test]
fn inspector_specs_reflect_template_live_overrides_for_loop_items() {
    let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
    let row1 = RenderNode {
        id: "task_row#1".to_string(),
        source_id: Some("task_row".to_string()),
        component_name: None,
        kind: "hstack".to_string(),
        props: Vec::new(),
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: Vec::new(),
    };
    let row2 = RenderNode {
        id: "task_row#2".to_string(),
        source_id: Some("task_row".to_string()),
        component_name: None,
        kind: "hstack".to_string(),
        props: Vec::new(),
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: Vec::new(),
    };
    let root = RenderNode {
        id: "home".to_string(),
        source_id: None,
        component_name: None,
        kind: "vstack".to_string(),
        props: Vec::new(),
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: vec![RenderNode {
            id: "task_list".to_string(),
            source_id: None,
            component_name: None,
            kind: "for".to_string(),
            props: Vec::new(),
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
            children: vec![row1, row2],
        }],
    };
    client.snapshot = Some(refinel_core::RuntimeSnapshot {
        app_name: "Test".to_string(),
        screen: "Home".to_string(),
        screens: vec!["Home".to_string()],
        can_go_back: false,
        tokens: TokensSnapshot {
            colors: Vec::new(),
            spaces: Vec::new(),
            radii: Vec::new(),
            styles: Vec::new(),
            assets: Vec::new(),
            project_root: None,
            screens: Vec::new(),
            screen_summaries: Vec::new(),
            components: Vec::new(),
            usage_counts: std::collections::BTreeMap::new(),
        },
        capabilities: Vec::new(),
        state: std::collections::BTreeMap::new(),
        shared_state: std::collections::BTreeMap::new(),
        derived: std::collections::BTreeMap::new(),
        tree: root,
        revision: 1,
        component_prop_links: Default::default(),
    });

    // Apply live override from row #1, then inspect sibling row #2!
    client.set_live_node_override(
        "task_row#1",
        "radius",
        ResolvedPropValue::Number { value: 18.0 },
    );
    client.selected_node_id = Some("task_row#2".to_string());

    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Appearance);
    let specs = collect_inspector_input_specs(&client, &ui, false);
    let radius = specs
        .iter()
        .find(|s| s.key == "num:task_row#2:radius")
        .expect("radius input spec for row #2");
    assert_eq!(radius.initial_value, "18");
    assert!(radius.monospace);
}

#[test]
fn root_node_hides_width_and_height_even_when_present_while_children_keep_them() {
    let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
    let child_box = RenderNode {
        id: "card".to_string(),
        source_id: None,
        component_name: None,
        kind: "box".to_string(),
        props: vec![ResolvedProp {
            name: "width".to_string(),
            value: ResolvedPropValue::Number { value: 388.0 },
            provenance: PropProvenance::Literal {
                source: "388".to_string(),
            },
        }],
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: Vec::new(),
    };
    let root = RenderNode {
        id: "home".to_string(),
        source_id: None,
        component_name: None,
        kind: "vstack".to_string(),
        props: vec![
            ResolvedProp {
                name: "width".to_string(),
                value: ResolvedPropValue::Number { value: 420.0 },
                provenance: PropProvenance::Literal {
                    source: "420".to_string(),
                },
            },
            ResolvedProp {
                name: "height".to_string(),
                value: ResolvedPropValue::Number { value: 800.0 },
                provenance: PropProvenance::Literal {
                    source: "800".to_string(),
                },
            },
        ],
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: vec![child_box],
    };
    client.snapshot = Some(refinel_core::RuntimeSnapshot {
        app_name: "Test".to_string(),
        screen: "Home".to_string(),
        screens: vec!["Home".to_string()],
        can_go_back: false,
        tokens: TokensSnapshot {
            colors: Vec::new(),
            spaces: Vec::new(),
            radii: Vec::new(),
            styles: Vec::new(),
            assets: Vec::new(),
            project_root: None,
            screens: Vec::new(),
            screen_summaries: Vec::new(),
            components: Vec::new(),
            usage_counts: std::collections::BTreeMap::new(),
        },
        capabilities: Vec::new(),
        state: std::collections::BTreeMap::new(),
        shared_state: std::collections::BTreeMap::new(),
        derived: std::collections::BTreeMap::new(),
        tree: root,
        revision: 1,
        component_prop_links: Default::default(),
    });

    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Layout);

    // Selecting root hides width and height while keeping layout spacing.
    client.selected_node_id = Some("home".to_string());
    let root_node = client.selected_node().expect("root selected");
    assert!(client.is_root_node(&root_node.id));
    let root_slot_names: Vec<String> =
        category_prop_slots_for_node(root_node, InspectorCategory::Layout, true)
            .into_iter()
            .map(|s| s.name)
            .collect();
    assert_eq!(
        root_slot_names,
        vec![
            "gap",
            "padding",
            "margin",
            "align",
            "layout-direction",
            "ignores-safe-area"
        ]
    );

    let root_specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(!root_specs.iter().any(|s| s.key == "num:home:width"));
    assert!(!root_specs.iter().any(|s| s.key == "num:home:height"));

    // Selecting child preserves width and height editing.
    client.selected_node_id = Some("card".to_string());
    let child_node = client.selected_node().expect("child selected");
    assert!(!client.is_root_node(&child_node.id));
    let child_specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(child_specs.iter().any(|s| s.key == "num:card:width"));
    assert!(!child_specs.iter().any(|s| s.key == "num:card:height"));

    // Appearance properties remain available on the root node.
    client.selected_node_id = Some("home".to_string());
    ui.set_category(InspectorCategory::Appearance);
    let root_node = client.selected_node().expect("root selected");
    let root_appearance_names: Vec<String> =
        category_prop_slots_for_node(root_node, InspectorCategory::Appearance, true)
            .into_iter()
            .map(|s| s.name)
            .collect();
    assert_eq!(
        root_appearance_names,
        vec!["bg", "border-color", "radius", "shadow", "border"]
    );
    let root_appearance_specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(
        root_appearance_specs
            .iter()
            .any(|s| s.key == "num:home:radius")
    );
    assert!(
        root_appearance_specs
            .iter()
            .any(|s| s.key == "num:home:shadow")
    );
}

#[test]
fn left_drawer_kind_titles_and_parse_roundtrip() {
    assert_eq!(LeftDrawerKind::Screens.title(), "画面");
    assert_eq!(LeftDrawerKind::Components.title(), "部品");
    assert_eq!(LeftDrawerKind::Styles.title(), "スタイル");
    assert_eq!(LeftDrawerKind::Theme.title(), "テーマ");
    assert_eq!(LeftDrawerKind::Assets.title(), "アセット");
    assert_eq!(
        LeftDrawerKind::parse("screens"),
        Some(LeftDrawerKind::Screens)
    );
    assert_eq!(
        LeftDrawerKind::parse("components"),
        Some(LeftDrawerKind::Components)
    );
    assert_eq!(LeftDrawerKind::parse("style"), Some(LeftDrawerKind::Styles));
    assert_eq!(
        LeftDrawerKind::parse("styles"),
        Some(LeftDrawerKind::Styles)
    );
    assert_eq!(LeftDrawerKind::parse("theme"), Some(LeftDrawerKind::Theme));
    assert_eq!(
        LeftDrawerKind::parse("assets"),
        Some(LeftDrawerKind::Assets)
    );
    assert_eq!(
        LeftDrawerKind::parse("スタイル"),
        Some(LeftDrawerKind::Styles)
    );
    assert_eq!(LeftDrawerKind::parse("テーマ"), Some(LeftDrawerKind::Theme));
    assert_eq!(
        LeftDrawerKind::parse("アセット"),
        Some(LeftDrawerKind::Assets)
    );
    assert_eq!(LeftDrawerKind::parse("unknown"), None);
    assert!(LeftDrawerKind::Screens.is_navigation());
    assert!(LeftDrawerKind::Components.is_navigation());
    assert!(LeftDrawerKind::Styles.is_editor());
    assert!(LeftDrawerKind::Theme.is_editor());
    assert!(LeftDrawerKind::Assets.is_editor());
}

#[test]
fn element_color_token_slot_uses_detach_picker_input() {
    let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
    let btn = sample_node(
        "button",
        vec![ResolvedProp {
            name: "bg".to_string(),
            value: ResolvedPropValue::Color {
                light: "#2563EB".to_string(),
                dark: "#60A5FA".to_string(),
            },
            provenance: PropProvenance::Token {
                token_ref: ":color/primary".to_string(),
                category: "color".to_string(),
                token_name: "primary".to_string(),
            },
        }],
    );
    client.snapshot = Some(refinel_core::RuntimeSnapshot {
        app_name: "Test".to_string(),
        screen: "Home".to_string(),
        screens: vec!["Home".to_string()],
        can_go_back: false,
        tokens: TokensSnapshot {
            colors: vec![refinel_core::ColorTokenSnapshot {
                name: "primary".to_string(),
                light: "#2563EB".to_string(),
                dark: "#60A5FA".to_string(),
            }],
            spaces: Vec::new(),
            radii: Vec::new(),
            styles: Vec::new(),
            assets: Vec::new(),
            project_root: None,
            screens: Vec::new(),
            screen_summaries: Vec::new(),
            components: Vec::new(),
            usage_counts: std::collections::BTreeMap::new(),
        },
        capabilities: Vec::new(),
        state: std::collections::BTreeMap::new(),
        shared_state: std::collections::BTreeMap::new(),
        derived: std::collections::BTreeMap::new(),
        tree: btn,
        revision: 1,
        component_prop_links: Default::default(),
    });
    client.selected_node_id = Some("sample_button".to_string());

    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Appearance);
    ui.expand_color_picker("detach_color:sample_button:bg");
    ui.expand_color_picker("tok_color:sample_button:bg:primary");

    let specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(
        specs
            .iter()
            .any(|s| s.key == "hex:detach_color:sample_button:bg")
    );
    assert!(
        !specs
            .iter()
            .any(|s| s.key == "hex:tok_color:sample_button:bg:primary")
    );
}

#[test]
fn keyframe_helpers_insert_remove_interpolate_and_clamp() {
    let kfs = parse_keyframes("0% opacity=0 y=20; 100% opacity=100 y=0").unwrap();
    let (inserted, idx) = insert_keyframe_at_midpoint(&kfs, 0).expect("room for midpoint");
    assert_eq!(idx, 1);
    assert_eq!(inserted.len(), 3);
    assert!((inserted[1].at_percent - 50.0).abs() < 0.01);
    assert!((inserted[1].opacity - 0.5).abs() < 0.01);
    assert!((inserted[1].y - 10.0).abs() < 0.01);

    let mut edited = inserted.clone();
    let applied = update_keyframe_channel(&mut edited, 1, KeyframeChannel::Time, 140.0);
    assert_eq!(
        applied, 99.0,
        "internal time clamps below the 100% endpoint"
    );
    let applied = update_keyframe_channel(&mut edited, 1, KeyframeChannel::X, -999.0);
    assert_eq!(applied, -(MAX_OFFSET_PX as f64));
    let applied = update_keyframe_channel(&mut edited, 0, KeyframeChannel::Opacity, 35.4);
    assert_eq!(applied, 35.0);
    assert!((edited[0].opacity - 0.35).abs() < 0.001);

    let (removed, next_idx) = remove_keyframe_at(&edited, 1).expect("internal removal");
    assert_eq!(removed.len(), 2);
    assert_eq!(next_idx, 0);
    assert_eq!(removed[0].at_percent, 0.0);
    assert_eq!(removed[1].at_percent, 100.0);
    assert!(remove_keyframe_at(&removed, 0).is_none());
    assert!(remove_keyframe_at(&removed, 1).is_none());
    assert!(insert_keyframe_at_midpoint(&kfs, 0).is_some());
}

#[test]
fn keyframe_input_keys_roundtrip() {
    let key = keyframe_input_key("card", 2, KeyframeChannel::Y);
    assert_eq!(key, "kf:card:2:y");
    assert_eq!(
        parse_keyframe_input_key(&key),
        Some(("card".to_string(), 2, KeyframeChannel::Y))
    );
    assert_eq!(
        parse_keyframe_input_key("kf:node:with:colon:1:time"),
        Some(("node:with:colon".to_string(), 1, KeyframeChannel::Time))
    );
    assert!(parse_keyframe_input_key("num:card:y").is_none());
}

#[test]
fn changing_keyframe_list_selection_clamps() {
    let kfs = default_custom_keyframes();
    let mut state = InspectorUiState::default();
    state.set_selected_keyframe("card", 5);
    assert_eq!(state.selected_keyframe("card", kfs.len()), 1);
    assert_eq!(state.selected_keyframe("other", kfs.len()), 0);
}

#[test]
fn motion_preset_selection_removes_keyframes_and_none_clears_animation() {
    let source = r#"(app PresetSwitch
  (screen Home
(view
  (vstack :id "root"
    (box :id "card" :animate :custom :duration 900
      :keyframes "0% opacity=0; 100% opacity=100")))))
"#;
    let app = refinel_core::parse_app(source).expect("parse");
    let card = app.screens[0].view.find_by_id("card").expect("card");
    let ops = motion_preset_selection_ops(
        "card",
        Some(AnimationPreset::FadeIn),
        card.prop("animate").is_some(),
        card.prop("keyframes").is_some(),
    );
    let updated = refinel_core::apply_rewrites(source, &ops).expect("apply preset");
    assert!(refinel_core::verify_source(&updated).valid);
    assert!(updated.contains(":animate :fade-in"));
    assert!(!updated.contains(":keyframes"));
    assert!(updated.contains(":duration 900"));

    let app2 = refinel_core::parse_app(&updated).expect("reparse");
    let card2 = app2.screens[0].view.find_by_id("card").expect("card");
    let ops = motion_preset_selection_ops(
        "card",
        None,
        card2.prop("animate").is_some(),
        card2.prop("keyframes").is_some(),
    );
    let cleared = refinel_core::apply_rewrites(&updated, &ops).expect("apply none");
    assert!(refinel_core::verify_source(&cleared).valid);
    assert!(!cleared.contains(":animate"));
    assert!(!cleared.contains(":keyframes"));
    assert!(cleared.contains(":duration 900"));

    let ops = motion_preset_selection_ops("card", None, false, false);
    assert!(ops.is_empty());
}

#[test]
fn motion_custom_conversion_preserves_preset_and_verifies() {
    let source = r#"(app MotionConv
  (screen Home
(view
  (vstack :id "root"
    (button :id "cta" :label "Go" :animate :slide-up :duration 700 :loop :alternate)))))
"#;
    let app = refinel_core::parse_app(source).expect("parse source");
    let node = app.screens[0].view.find_by_id("cta").expect("button node");
    let spec = AnimationSpec::from_view_node(node);
    assert!(spec.is_some());
    let ops = motion_custom_conversion_ops(
        "cta",
        spec.as_ref(),
        node.prop("duration").is_some(),
        node.prop("loop").is_some(),
    );
    let updated = refinel_core::apply_rewrites(source, &ops).expect("apply conversion");
    let report = refinel_core::verify_source(&updated);
    assert!(
        report.valid,
        "converted source valid: {:?}",
        report.diagnostics
    );
    assert!(updated.contains(":animate :custom"));
    assert!(updated.contains(":keyframes "));
    let app2 = refinel_core::parse_app(&updated).expect("reparse");
    let node2 = app2.screens[0].view.find_by_id("cta").expect("button node");
    let spec2 = AnimationSpec::from_view_node(node2).expect("custom spec");
    assert!(spec2.is_custom());
    assert_eq!(spec2.duration_ms, 700.0);
    assert_eq!(spec2.loop_mode, AnimationLoop::Alternate);
    assert_eq!(spec2.keyframes.len(), 2);
    assert!((spec2.keyframes[0].y - 18.0).abs() < 0.01);

    // A node with no animation converts to an editable default entrance.
    let plain = r#"(app PlainConv
  (screen Home
(view
  (vstack :id "root"
    (text :id "title" :value "Hi")))))
"#;
    let app_plain = refinel_core::parse_app(plain).expect("parse plain");
    let title = app_plain.screens[0]
        .view
        .find_by_id("title")
        .expect("title node");
    let ops = motion_custom_conversion_ops(
        "title",
        None,
        title.prop("duration").is_some(),
        title.prop("loop").is_some(),
    );
    let updated_plain = refinel_core::apply_rewrites(plain, &ops).expect("apply plain conversion");
    assert!(refinel_core::verify_source(&updated_plain).valid);
    let app_plain2 = refinel_core::parse_app(&updated_plain).expect("reparse plain");
    let title2 = app_plain2.screens[0]
        .view
        .find_by_id("title")
        .expect("title node");
    let spec = AnimationSpec::from_view_node(title2).expect("default custom spec");
    assert!(spec.is_custom());
    assert_eq!(spec.keyframes.len(), 2);
    assert_eq!(spec.loop_mode, AnimationLoop::Once);
}

#[test]
fn motion_input_specs_include_timing_and_selected_keyframe_fields() {
    let box_node = sample_node(
        "box",
        vec![
            ResolvedProp {
                name: "animate".to_string(),
                value: ResolvedPropValue::Keyword {
                    value: "custom".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: ":custom".to_string(),
                },
            },
            ResolvedProp {
                name: "duration".to_string(),
                value: ResolvedPropValue::Number { value: 800.0 },
                provenance: PropProvenance::Literal {
                    source: "800".to_string(),
                },
            },
            ResolvedProp {
                name: "keyframes".to_string(),
                value: ResolvedPropValue::String {
                    value: "0% opacity=0 y=12; 50% opacity=100 y=-4; 100% opacity=100 y=0"
                        .to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"0% opacity=0 y=12; 50% opacity=100 y=-4; 100% opacity=100 y=0\""
                        .to_string(),
                },
            },
            ResolvedProp {
                name: "easing".to_string(),
                value: ResolvedPropValue::String {
                    value: "0.2 0.8 0.4 1".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"0.2 0.8 0.4 1\"".to_string(),
                },
            },
            ResolvedProp {
                name: "loop".to_string(),
                value: ResolvedPropValue::Keyword {
                    value: "alternate".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: ":alternate".to_string(),
                },
            },
        ],
    );
    let mut root_node = sample_node("vstack", Vec::new());
    root_node.id = "home".to_string();
    root_node.children.push(box_node);
    let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
    client.snapshot = Some(refinel_core::RuntimeSnapshot {
        app_name: "Motion".to_string(),
        screen: "Home".to_string(),
        screens: vec!["Home".to_string()],
        can_go_back: false,
        tokens: TokensSnapshot {
            colors: Vec::new(),
            spaces: Vec::new(),
            radii: Vec::new(),
            styles: Vec::new(),
            assets: Vec::new(),
            project_root: None,
            screens: Vec::new(),
            screen_summaries: Vec::new(),
            components: Vec::new(),
            usage_counts: std::collections::BTreeMap::new(),
        },
        capabilities: Vec::new(),
        state: std::collections::BTreeMap::new(),
        shared_state: std::collections::BTreeMap::new(),
        derived: std::collections::BTreeMap::new(),
        tree: root_node,
        revision: 1,
        component_prop_links: Default::default(),
    });
    client.selected_node_id = Some("sample_box".to_string());
    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Motion);
    let specs = collect_inspector_input_specs(&client, &ui, true);
    let find = |key: &str| specs.iter().find(|s| s.key == key).cloned();
    assert_eq!(
        find("num:sample_box:duration")
            .expect("duration")
            .initial_value,
        "800"
    );
    assert_eq!(
        find("num:sample_box:delay").expect("delay").initial_value,
        ""
    );
    assert_eq!(
        find("kf:sample_box:0:opacity")
            .expect("opacity0")
            .initial_value,
        "0"
    );
    assert_eq!(find("kf:sample_box:0:y").expect("y0").initial_value, "12");
    assert!(find("kf:sample_box:0:time").is_none());

    ui.set_selected_keyframe("sample_box", 1);
    let specs = collect_inspector_input_specs(&client, &ui, true);
    let find = |key: &str| specs.iter().find(|s| s.key == key).cloned();
    assert_eq!(
        find("kf:sample_box:1:time").expect("time1").initial_value,
        "50"
    );
    assert_eq!(
        find("kf:sample_box:1:opacity")
            .expect("opacity1")
            .initial_value,
        "100"
    );
    assert_eq!(find("kf:sample_box:1:y").expect("y1").initial_value, "-4");
    assert_eq!(find("kf:sample_box:1:x").expect("x1").initial_value, "0");
}

#[test]
fn motion_category_slots_and_icon_search_inputs_work() {
    let node = sample_node("text", Vec::new());
    let motion: Vec<String> = category_prop_slots(&node, InspectorCategory::Motion)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        motion,
        vec!["animate", "duration", "delay", "easing", "loop"]
    );
    assert_eq!(
        InspectorCategory::parse("motion"),
        Some(InspectorCategory::Motion)
    );
    assert_eq!(
        InspectorCategory::parse("動き"),
        Some(InspectorCategory::Motion)
    );
    assert_eq!(
        InspectorCategory::for_prop("text", "duration"),
        InspectorCategory::Motion
    );
    assert_eq!(
        InspectorCategory::for_prop("button", "easing"),
        InspectorCategory::Motion
    );
    assert_eq!(
        InspectorCategory::for_prop("box", "keyframes"),
        InspectorCategory::Motion
    );
    assert_eq!(
        InspectorCategory::for_prop("box", "animate-on"),
        InspectorCategory::Motion
    );
}
#[test]
fn named_style_editor_has_dedicated_input_keys() {
    let src = r##"(app StyleInspector
  (tokens
(color :ink :light "#0F172A" :dark "#F8FAFC")
(space :sm 8)
(radius :md 10))
  (styles
(style :subtitle
  :font "Georgia"
  :size 12
  :weight :bold
  :color :color/ink))
  (screen Home
(view
  (vstack :id "root"
    (text :id "sub1" :value "COLLECTION" :style :style/subtitle)
    (text :id "sub2" :value "ATELIER" :style :style/subtitle)))))
"##;
    let runtime =
        refinel_core::Runtime::new(refinel_core::parse_app(src).expect("parse")).expect("rt");
    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
    client.apply_server_message(refinel_server::ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    client.selected_node_id = Some("sub1".to_string());
    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Text);

    // With no editor drawer open, only the selected element's input keys are collected.
    let specs = collect_inspector_input_specs(&client, &ui, true);
    assert!(
        specs
            .iter()
            .any(|s| { s.key == "num:sub1:size" && s.initial_value == "12" })
    );
    assert!(
        specs
            .iter()
            .any(|s| { s.key == "font_custom:sub1:font" && s.initial_value == "Georgia" })
    );
    assert!(!specs.iter().any(|s| s.key.contains("@style/")));

    // Left Styles drawer exposes the selected shared style's inputs alongside the selected element.
    client.left_drawer = LeftDrawerKind::Styles;
    ui.selected_style = Some("subtitle".to_string());
    let specs = collect_inspector_input_specs(&client, &ui, true);
    assert!(
        specs
            .iter()
            .any(|s| { s.key == "num:@style/subtitle:size" && s.initial_value == "12" })
    );
    assert!(
        specs.iter().any(|s| {
            s.key == "font_custom:@style/subtitle:font" && s.initial_value == "Georgia"
        })
    );
    assert!(specs.iter().any(|s| s.key == "num:sub1:size"));

    // Left Theme drawer exposes explicit Light / Dark color inputs for the active mode only.
    client.left_drawer = LeftDrawerKind::Theme;
    ui.theme_color_is_dark = Some(false);
    ui.expand_color_picker("tok_color:theme:light:ink");
    let specs = collect_inspector_input_specs(&client, &ui, true);
    assert!(
        specs
            .iter()
            .any(|s| { s.key == "hex:tok_color:theme:light:ink" && s.initial_value == "#0F172A" })
    );
    assert!(
        !specs
            .iter()
            .any(|s| s.key == "hex:tok_color:theme:dark:ink")
    );
    ui.theme_color_is_dark = Some(true);
    ui.expand_color_picker("tok_color:theme:dark:ink");
    let specs = collect_inspector_input_specs(&client, &ui, true);
    assert!(
        specs
            .iter()
            .any(|s| { s.key == "hex:tok_color:theme:dark:ink" && s.initial_value == "#F8FAFC" })
    );
    assert!(
        !specs
            .iter()
            .any(|s| s.key == "hex:tok_color:theme:light:ink")
    );
}

#[test]
fn style_prop_resolution_uses_tokens_and_live_style_overrides() {
    let src = r##"(app StyleResolve
  (tokens
(color :ink :light "#0F172A" :dark "#F8FAFC")
(space :sm 8))
  (styles
(style :subtitle
  :color :color/ink
  :size :space/sm
  :weight :bold))
  (screen Home
(view
  (vstack :id "root"
    (text :id "sub1" :value "Hello" :style :style/subtitle)))))
"##;
    let app = refinel_core::parse_app(src).expect("parse");
    let runtime = refinel_core::Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
    client.apply_server_message(refinel_server::ServerMessage::Snapshot {
        snapshot: snap.clone(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    let style = &parse_style_defs(&client)[0];
    let color_prop = style.prop("color").expect("color prop");
    assert_eq!(
        resolve_style_prop(&client, &snap.tokens, "subtitle", color_prop),
        ResolvedPropValue::Color {
            light: "#0F172A".to_string(),
            dark: "#F8FAFC".to_string(),
        }
    );
    let size_prop = style.prop("size").expect("size prop");
    assert_eq!(
        resolve_style_prop(&client, &snap.tokens, "subtitle", size_prop),
        ResolvedPropValue::Number { value: 8.0 }
    );
    client.set_live_node_override(
        "@style/subtitle",
        "size",
        ResolvedPropValue::Number { value: 14.0 },
    );
    let style = &parse_style_defs(&client)[0];
    let size_prop = style.prop("size").expect("size prop");
    assert_eq!(
        resolve_style_prop(&client, &snap.tokens, "subtitle", size_prop),
        ResolvedPropValue::Number { value: 14.0 }
    );
}

#[test]
fn width_height_mode_switch_handles_content_fill_and_fixed() {
    let fill = ResolvedPropValue::Keyword {
        value: "fill".to_string(),
    };
    let number = ResolvedPropValue::Number { value: 388.0 };
    assert_eq!(size_mode_index(&fill, true), 1);
    assert_eq!(size_mode_index(&number, true), 2);
    assert_eq!(size_mode_index(&number, false), 0);

    let ops_to_fill = size_mode_ops("card", "width", 1, false, false, &number);
    assert!(matches!(
        ops_to_fill.as_slice(),
        [RewriteOp::SetNodePropLiteral {
            prop,
            value: LiteralValue::Keyword(kw),
            ..
        }] if prop == "width" && kw == "fill"
    ));

    let ops_to_content = size_mode_ops("card", "width", 0, true, true, &fill);
    assert!(matches!(
        ops_to_content.as_slice(),
        [RewriteOp::RemoveNodeProp { prop, .. }] if prop == "width"
    ));

    let ops_to_fixed = size_mode_ops("card", "width", 2, true, true, &fill);
    assert!(matches!(
        ops_to_fixed.as_slice(),
        [RewriteOp::SetNodePropLiteral {
            value: LiteralValue::Int(DEFAULT_FIXED_SIZE),
            ..
        }]
    ));
    assert!(size_mode_ops("card", "width", 1, true, true, &fill).is_empty());

    let box_node = sample_node(
        "box",
        vec![
            ResolvedProp {
                name: "width".to_string(),
                value: fill,
                provenance: PropProvenance::Literal {
                    source: ":fill".to_string(),
                },
            },
            ResolvedProp {
                name: "height".to_string(),
                value: number,
                provenance: PropProvenance::Literal {
                    source: "388".to_string(),
                },
            },
        ],
    );
    let mut root_node = sample_node("vstack", Vec::new());
    root_node.id = "home".to_string();
    root_node.children.push(box_node);
    let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
    client.snapshot = Some(refinel_core::RuntimeSnapshot {
        app_name: "Test".to_string(),
        screen: "Home".to_string(),
        screens: vec!["Home".to_string()],
        can_go_back: false,
        tokens: TokensSnapshot {
            colors: Vec::new(),
            spaces: Vec::new(),
            radii: Vec::new(),
            styles: Vec::new(),
            assets: Vec::new(),
            project_root: None,
            screens: Vec::new(),
            screen_summaries: Vec::new(),
            components: Vec::new(),
            usage_counts: std::collections::BTreeMap::new(),
        },
        capabilities: Vec::new(),
        state: std::collections::BTreeMap::new(),
        shared_state: std::collections::BTreeMap::new(),
        derived: std::collections::BTreeMap::new(),
        tree: root_node,
        revision: 1,
        component_prop_links: Default::default(),
    });
    client.selected_node_id = Some("sample_box".to_string());
    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Layout);
    let specs = collect_inspector_input_specs(&client, &ui, true);
    assert!(specs.iter().all(|s| s.key != "num:sample_box:width"));
    let height = specs
        .iter()
        .find(|s| s.key == "num:sample_box:height")
        .expect("fixed height spec");
    assert_eq!(height.initial_value, "388");
    assert!(height.monospace);
}
#[test]
fn motion_trigger_selection_ops_set_remove_and_noop() {
    let set_ops = motion_trigger_selection_ops("card", Some("tap/press_btn"), false);
    assert_eq!(set_ops.len(), 1);
    assert!(matches!(
        &set_ops[0],
        RewriteOp::SetNodePropLiteral { node_id, prop, value: LiteralValue::Keyword(value) }
            if node_id == "card" && prop == "animate-on" && value == "tap/press_btn"
    ));
    let submit_ops = motion_trigger_selection_ops("result", Some("submit/search_input"), false);
    assert!(matches!(
        &submit_ops[0],
        RewriteOp::SetNodePropLiteral { node_id, prop, value: LiteralValue::Keyword(value) }
            if node_id == "result" && prop == "animate-on" && value == "submit/search_input"
    ));
    let remove_ops = motion_trigger_selection_ops("card", None, true);
    assert_eq!(remove_ops.len(), 1);
    assert!(matches!(
        &remove_ops[0],
        RewriteOp::RemoveNodeProp { node_id, prop }
            if node_id == "card" && prop == "animate-on"
    ));
    assert!(motion_trigger_selection_ops("card", None, false).is_empty());
}

fn trigger_test_node(
    id: &str,
    kind: &str,
    props: Vec<(&str, &str)>,
    children: Vec<RenderNode>,
) -> RenderNode {
    RenderNode {
        id: id.to_string(),
        source_id: None,
        component_name: None,
        kind: kind.to_string(),
        props: props
            .into_iter()
            .map(|(name, value)| ResolvedProp {
                name: name.to_string(),
                value: ResolvedPropValue::String {
                    value: value.to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: format!("\"{value}\""),
                },
            })
            .collect(),
        active_branch: None,
        base_props: Vec::new(),
        states: Vec::new(),
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children,
    }
}

#[test]
fn animation_trigger_sources_collect_target_ids_for_events() {
    let tree = trigger_test_node(
        "root",
        "vstack",
        vec![],
        vec![
            trigger_test_node("press_btn", "button", vec![("label", "Press")], vec![]),
            trigger_test_node(
                "search_input",
                "text-field",
                vec![("placeholder", "Search")],
                vec![],
            ),
            trigger_test_node("reset_btn", "button", vec![("label", "Reset")], vec![]),
            trigger_test_node("plain_input", "text-field", vec![], vec![]),
        ],
    );
    let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
    client.snapshot = Some(refinel_core::RuntimeSnapshot {
        app_name: "Test".to_string(),
        screen: "Home".to_string(),
        screens: vec!["Home".to_string()],
        can_go_back: false,
        tokens: TokensSnapshot {
            colors: Vec::new(),
            spaces: Vec::new(),
            radii: Vec::new(),
            styles: Vec::new(),
            assets: Vec::new(),
            project_root: None,
            screens: Vec::new(),
            screen_summaries: Vec::new(),
            components: Vec::new(),
            usage_counts: std::collections::BTreeMap::new(),
        },
        capabilities: Vec::new(),
        state: std::collections::BTreeMap::new(),
        shared_state: std::collections::BTreeMap::new(),
        derived: std::collections::BTreeMap::new(),
        tree,
        revision: 1,
        component_prop_links: Default::default(),
    });
    let mut sources = Vec::new();
    let mut seen = std::collections::HashSet::new();
    collect_animation_trigger_sources(
        &client.snapshot.as_ref().unwrap().tree,
        &mut seen,
        &mut sources,
    );
    let rows: Vec<(&str, &str)> = sources
        .iter()
        .map(|source| (source.event, source.source_id.as_str()))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("tap", "press_btn"),
            ("submit", "search_input"),
            ("tap", "reset_btn"),
            ("submit", "plain_input"),
        ]
    );

    let tap_ids = |query: &str| -> Vec<String> {
        matching_animation_trigger_targets(&sources, "tap", query)
            .into_iter()
            .map(|source| source.source_id.clone())
            .collect()
    };
    let submit_ids = |query: &str| -> Vec<String> {
        matching_animation_trigger_targets(&sources, "submit", query)
            .into_iter()
            .map(|source| source.source_id.clone())
            .collect()
    };
    assert_eq!(tap_ids(""), vec!["press_btn", "reset_btn"]);
    assert_eq!(tap_ids("set_"), vec!["reset_btn"]);
    assert_eq!(tap_ids("PRESS"), vec!["press_btn"]);
    assert!(tap_ids("search").is_empty());
    assert_eq!(submit_ids(""), vec!["search_input", "plain_input"]);
    assert_eq!(submit_ids("inp"), vec!["search_input", "plain_input"]);
    assert_eq!(
        parse_animation_trigger_keyword(Some("tap/press_btn")),
        (Some("tap"), Some("press_btn"))
    );
    assert_eq!(
        parse_animation_trigger_keyword(Some(":submit/search_input")),
        (Some("submit"), Some("search_input"))
    );
    assert_eq!(
        parse_animation_trigger_keyword(Some("hold/press_btn")),
        (None, None)
    );
    assert_eq!(parse_animation_trigger_keyword(None), (None, None));
}

#[test]
fn motion_trigger_event_and_target_ops_choose_event_and_target_separately() {
    let sources = vec![
        AnimationTriggerSource {
            event: "tap",
            source_id: "press_btn".to_string(),
        },
        AnimationTriggerSource {
            event: "tap",
            source_id: "reset_btn".to_string(),
        },
        AnimationTriggerSource {
            event: "submit",
            source_id: "search_input".to_string(),
        },
    ];
    let assert_keyword = |ops: Vec<RewriteOp>, expected: &str| {
        assert_eq!(ops.len(), 1);
        assert!(
            matches!(
                &ops[0],
                RewriteOp::SetNodePropLiteral { node_id, prop, value: LiteralValue::Keyword(value) }
                    if node_id == "card" && prop == "animate-on" && value == expected
            ),
            "unexpected ops: {ops:?}"
        );
    };

    let appear =
        motion_trigger_event_selection_ops("card", None, Some("press_btn"), &sources, true);
    assert_eq!(appear.len(), 1);
    assert!(matches!(
        &appear[0],
        RewriteOp::RemoveNodeProp { node_id, prop }
            if node_id == "card" && prop == "animate-on"
    ));
    assert!(motion_trigger_event_selection_ops("card", None, None, &sources, false).is_empty());

    assert_keyword(
        motion_trigger_event_selection_ops("card", Some("tap"), None, &sources, false),
        "tap/press_btn",
    );
    assert_keyword(
        motion_trigger_event_selection_ops("card", Some("tap"), Some("reset_btn"), &sources, true),
        "tap/reset_btn",
    );
    assert_keyword(
        motion_trigger_event_selection_ops(
            "card",
            Some("tap"),
            Some("search_input"),
            &sources,
            true,
        ),
        "tap/press_btn",
    );
    assert_keyword(
        motion_trigger_event_selection_ops("card", Some("submit"), None, &sources, true),
        "submit/search_input",
    );
    assert_keyword(
        motion_trigger_target_selection_ops("card", "tap", "reset_btn"),
        "tap/reset_btn",
    );
    assert!(
        motion_trigger_event_selection_ops("card", Some("submit"), None, &sources[..2], true)
            .is_empty()
    );
}

#[test]
fn component_state_bar_layout_and_editing_node_resolution() {
    use refinel_core::schema::{UiLocale, base_node_state_label, localize_node_state_label};

    assert_eq!(base_node_state_label(UiLocale::Ja), "通常");
    assert_eq!(base_node_state_label(UiLocale::En), "Default");
    assert_eq!(display_node_state_label("on"), "オン");
    assert_eq!(display_node_state_label("off"), "オフ");
    assert_eq!(display_node_state_label("active"), "選択中");
    assert_eq!(display_node_state_label("selected"), "選択中");
    assert_eq!(display_node_state_label("highlighted"), "強調");
    assert_eq!(display_node_state_label("disabled"), "無効");
    assert_eq!(display_node_state_label("loading"), "読込中");
    assert_eq!(display_node_state_label("error"), "エラー");
    assert_eq!(display_node_state_label("completed"), "完了");
    assert_eq!(display_node_state_label("pinned"), "ピン留め");
    assert_eq!(
        localize_node_state_label("selected", UiLocale::En),
        "Selected"
    );
    assert_eq!(localize_node_state_label("pinned", UiLocale::En), "Pinned");
    assert_eq!(
        localize_node_state_label("out-of-stock", UiLocale::En),
        "Out of stock"
    );
    assert_eq!(display_node_state_label("out-of-stock"), "out-of-stock");

    assert!(should_use_state_segment_bar(&["通常", "点灯"], 312.0));
    assert!(should_use_state_segment_bar(
        &["通常", "オン", "オフ"],
        312.0
    ));
    assert!(should_use_state_segment_bar(
        &["通常", "オン", "オフ", "無効"],
        312.0
    ));
    // More than 4 segments or very long names fall back to the overflow menu.
    assert!(!should_use_state_segment_bar(
        &["通常", "オン", "オフ", "ホバー", "無効"],
        312.0
    ));
    assert!(!should_use_state_segment_bar(
        &[
            "通常",
            "very-long-component-state-name",
            "another-long-state"
        ],
        312.0
    ));

    let src = r##"(app StateUiTest
  (tokens
(color :bg :light "#FFFFFF" :dark "#0F172A")
(color :surface :light "#E2E8F0" :dark "#1E293B")
(color :primary :light "#2563EB" :dark "#60A5FA")
(color :text :light "#0F172A" :dark "#F8FAFC")
(color :on-accent :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
(state active :bool false)
(view
  (vstack :id "root" :bg :color/bg
    (button :id "toggle_btn" :label "Off" :bg :color/surface :color :color/text :radius 12
      (when :on active
        :label "On"
        :bg :color/primary
        :color :color/on-accent))))))
"##;
    let app = refinel_core::parse_app(src).expect("parse");
    let runtime = refinel_core::Runtime::new(app).expect("runtime");
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(refinel_server::ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });

    let tree = client.snapshot.as_ref().unwrap().tree.clone();
    let btn = tree.find_by_id("toggle_btn").expect("toggle_btn");

    let (base_edit, base_overridden) = resolve_editing_node(btn, None);
    assert_eq!(base_edit.id, "toggle_btn");
    assert!(base_overridden.is_none());
    assert_eq!(
        base_edit
            .props
            .iter()
            .find(|p| p.name == "label")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::String {
            value: "Off".to_string()
        })
    );

    let (on_edit, on_overridden) = resolve_editing_node(btn, Some("on"));
    assert_eq!(on_edit.id, "@state/toggle_btn/on");
    let overridden = on_overridden.expect("overridden set");
    assert!(overridden.contains("label"));
    assert!(overridden.contains("bg"));
    assert!(overridden.contains("color"));
    assert!(!overridden.contains("radius"));
    assert_eq!(
        on_edit
            .props
            .iter()
            .find(|p| p.name == "radius")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::Number { value: 12.0 })
    );
}

#[test]
fn size_mode_recognizes_percent_and_switches_units() {
    let fixed = ResolvedPropValue::Number { value: 388.0 };
    let percent = ResolvedPropValue::Percent { value: 50.0 };
    let fill = ResolvedPropValue::Keyword {
        value: "fill".to_string(),
    };
    assert_eq!(size_mode_index(&percent, true), 2);
    assert_eq!(size_mode_index(&percent, false), 0);
    assert_eq!(size_mode_index(&fill, true), 1);
    assert!(size_unit_is_percent(&percent));
    assert!(!size_unit_is_percent(&fixed));

    let to_percent = size_unit_ops("card", "width", true, &fixed);
    assert_eq!(
        to_percent.as_slice(),
        [RewriteOp::SetNodePropLiteral {
            node_id: "card".to_string(),
            prop: "width".to_string(),
            value: LiteralValue::Percent(100.0),
        }]
    );
    let to_points = size_unit_ops("card", "width", false, &percent);
    assert_eq!(
        to_points.as_slice(),
        [RewriteOp::SetNodePropLiteral {
            node_id: "card".to_string(),
            prop: "width".to_string(),
            value: LiteralValue::Int(50),
        }]
    );
    assert!(size_unit_ops("card", "width", true, &percent).is_empty());
    assert!(size_unit_ops("card", "width", false, &fixed).is_empty());
    let fallback = size_unit_ops("card", "height", true, &fill);
    assert_eq!(
        fallback.as_slice(),
        [RewriteOp::SetNodePropLiteral {
            node_id: "card".to_string(),
            prop: "height".to_string(),
            value: LiteralValue::Percent(50.0),
        }]
    );
}

#[test]
fn percent_width_produces_percent_input_spec_and_preview() {
    let src = r##"(app PercentInspector
  (screen Home
(view
  (vstack :id "root"
    (box :id "half" :width 50% :height 25%)))))
"##;
    let runtime =
        refinel_core::Runtime::new(refinel_core::parse_app(src).expect("parse")).expect("rt");
    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
    client.apply_server_message(refinel_server::ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    client.selected_node_id = Some("half".to_string());
    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Layout);
    let specs = collect_inspector_input_specs(&client, &ui, true);
    let width = specs
        .iter()
        .find(|s| s.key == "num:half:width")
        .expect("percent width input spec");
    assert_eq!(width.initial_value, "50");
    let height = specs
        .iter()
        .find(|s| s.key == "num:half:height")
        .expect("percent height input spec");
    assert_eq!(height.initial_value, "25");
    let node = client.selected_node().expect("selected node");
    let width_prop = node
        .props
        .iter()
        .find(|p| p.name == "width")
        .expect("width prop");
    let effective = client.effective_value_for_node(node, width_prop);
    assert_eq!(effective, ResolvedPropValue::Percent { value: 50.0 });
}

#[test]
fn state_tab_lists_only_overridden_or_armed_props_and_offers_remaining_in_add_menu() {
    let src = r##"(app StateOverrideListTest
  (tokens
(color :bg :light "#FFFFFF" :dark "#0F172A")
(color :surface :light "#F1F5F9" :dark "#1E293B")
(color :primary :light "#2563EB" :dark "#3B82F6")
(color :text :light "#0F172A" :dark "#F8FAFC")
(color :on-accent :light "#FFFFFF" :dark "#FFFFFF"))
  (screen Home
(state active :bool true)
(view
  (vstack :id "root" :bg :color/bg
    (button :id "toggle_btn" :label "Off" :bg :color/surface :color :color/text :radius 12
      (when :selected active
        :label "On"
        :bg :color/primary
        :color :color/on-accent))))))
"##;
    let app = refinel_core::parse_app(src).expect("parse");
    let runtime = refinel_core::Runtime::new(app).expect("runtime");
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(refinel_server::ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    client.selected_node_id = Some("toggle_btn".to_string());

    let node = client.selected_node().expect("toggle_btn").clone();
    let (base_node, _) = resolve_editing_node(&node, None);
    let (state_node, state_overridden) = resolve_editing_node(&node, Some("selected"));
    let overridden = state_overridden.expect("overridden props");
    let mut ui = InspectorUiState::default();
    ui.set_node_state("toggle_btn", Some("selected".to_string()));

    // Only overridden props (`color`, `bg`, `label`) appear on the state tab initially.
    let initial_slots = state_override_slots(
        &state_node,
        &overridden,
        &ui.armed_state_overrides,
        "toggle_btn",
        "selected",
        false,
    );
    let initial_names: Vec<&str> = initial_slots.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(initial_names, vec!["color", "bg", "label"]);

    // Remaining props (`radius`, etc.) are offered in `+ 項目を追加`, excluding already-active ones.
    let groups_before = available_state_override_groups(
        &base_node,
        &overridden,
        &ui.armed_state_overrides,
        "toggle_btn",
        "selected",
        false,
        false,
    );
    let all_addable_before: Vec<&str> = groups_before
        .iter()
        .flat_map(|(_, props)| props.iter().copied())
        .collect();
    assert!(all_addable_before.contains(&"radius"));
    assert!(!all_addable_before.contains(&"bg"));
    assert!(!all_addable_before.contains(&"color"));
    assert!(!all_addable_before.contains(&"label"));

    let specs_before = collect_inspector_input_specs(&client, &ui, false);
    assert!(
        specs_before
            .iter()
            .any(|s| s.key == "str:@state/toggle_btn/selected:label")
    );
    assert!(!specs_before.iter().any(|s| s.key.ends_with(":radius")));

    // Adding `radius` via `+ 項目を追加` exposes its card + state-targeted input spec.
    ui.armed_state_overrides.insert((
        "toggle_btn".to_string(),
        "selected".to_string(),
        "radius".to_string(),
    ));
    let slots_after = state_override_slots(
        &state_node,
        &overridden,
        &ui.armed_state_overrides,
        "toggle_btn",
        "selected",
        false,
    );
    let names_after: Vec<&str> = slots_after.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names_after, vec!["color", "bg", "radius", "label"]);

    let groups_after = available_state_override_groups(
        &base_node,
        &overridden,
        &ui.armed_state_overrides,
        "toggle_btn",
        "selected",
        false,
        false,
    );
    assert!(
        !groups_after
            .iter()
            .flat_map(|(_, props)| props.iter().copied())
            .any(|p| p == "radius")
    );

    let specs_after = collect_inspector_input_specs(&client, &ui, false);
    assert!(
        specs_after
            .iter()
            .any(|s| s.key == "num:@state/toggle_btn/selected:radius")
    );
}

#[test]
fn sanitize_token_name_normalizes_user_input() {
    assert_eq!(
        sanitize_token_name_input("  card padding  "),
        Some("card-padding".to_string())
    );
    assert_eq!(
        sanitize_token_name_input(":space/tight"),
        Some("tight".to_string())
    );
    assert_eq!(sanitize_token_name_input("   "), None);
}

#[test]
fn next_new_tokens_pick_minimal_human_readable_presets_and_avoid_collisions() {
    let tokens = TokensSnapshot {
        colors: vec![
            refinel_core::ColorTokenSnapshot {
                name: "background".to_string(),
                light: "#F8FAFC".to_string(),
                dark: "#0F172A".to_string(),
            },
            refinel_core::ColorTokenSnapshot {
                name: "surface".to_string(),
                light: "#FFFFFF".to_string(),
                dark: "#1E293B".to_string(),
            },
        ],
        spaces: vec![
            refinel_core::NumberTokenSnapshot {
                name: "compact".to_string(),
                value: 8.0,
            },
            refinel_core::NumberTokenSnapshot {
                name: "normal".to_string(),
                value: 16.0,
            },
            refinel_core::NumberTokenSnapshot {
                name: "relaxed".to_string(),
                value: 24.0,
            },
        ],
        radii: vec![refinel_core::NumberTokenSnapshot {
            name: "medium".to_string(),
            value: 12.0,
        }],
        styles: Vec::new(),
        assets: Vec::new(),
        project_root: None,
        screens: Vec::new(),
        screen_summaries: Vec::new(),
        components: Vec::new(),
        usage_counts: std::collections::BTreeMap::new(),
    };

    let (color_name, _, _) = next_new_color_token(&tokens);
    assert_eq!(color_name, "text");

    let mut full_colors = tokens.clone();
    full_colors.colors.push(refinel_core::ColorTokenSnapshot {
        name: "text".to_string(),
        light: "#0F172A".to_string(),
        dark: "#F8FAFC".to_string(),
    });
    full_colors.colors.push(refinel_core::ColorTokenSnapshot {
        name: "primary".to_string(),
        light: "#2563EB".to_string(),
        dark: "#60A5FA".to_string(),
    });
    let (fallback_color, _, _) = next_new_color_token(&full_colors);
    assert_eq!(fallback_color, "color-1");

    let (space_name, space_val) = next_new_number_token(TokenCategory::Space, &tokens);
    assert_eq!(space_name, "tight");
    assert_eq!(space_val, 4.0);

    let (radius_name, radius_val) = next_new_number_token(TokenCategory::Radius, &tokens);
    assert_eq!(radius_name, "small");
    assert_eq!(radius_val, 8.0);
}

#[test]
fn gradient_spec_preserves_tokens_and_omitted_positions_and_sorts() {
    let stops = vec![
        refinel_core::ResolvedGradientStop {
            light: "#7C3AED".to_string(),
            dark: "#A78BFA".to_string(),
            position: 1.0,
            token: Some("accent".to_string()),
            explicit_position: false,
        },
        refinel_core::ResolvedGradientStop {
            light: "#EC4899".to_string(),
            dark: "#EC4899".to_string(),
            position: 0.5,
            token: None,
            explicit_position: true,
        },
        refinel_core::ResolvedGradientStop {
            light: "#2563EB".to_string(),
            dark: "#60A5FA".to_string(),
            position: 0.0,
            token: Some("primary".to_string()),
            explicit_position: false,
        },
    ];
    let spec = gradient_to_prop_value_spec(135.0, &stops);
    match spec {
        refinel_core::document::PropValueSpec::LinearGradient { angle, stops } => {
            assert!((angle - 135.0).abs() < 1e-6);
            assert_eq!(stops.len(), 3);
            assert!(matches!(
                &stops[0].color,
                refinel_core::ast::GradientColor::Token { name, .. } if name == "primary"
            ));
            assert_eq!(stops[0].position, None);
            assert!(matches!(
                &stops[1].color,
                refinel_core::ast::GradientColor::Hex(h) if h == "#EC4899"
            ));
            assert_eq!(stops[1].position, Some(0.5));
            assert!(matches!(
                &stops[2].color,
                refinel_core::ast::GradientColor::Token { name, .. } if name == "accent"
            ));
            assert_eq!(stops[2].position, None);
        }
        other => panic!("expected LinearGradient spec, got {other:?}"),
    }
}

#[test]
fn state_override_groups_include_visual_and_transform_props_and_flatten_skips_spans() {
    let btn = sample_node("button", Vec::new());
    let empty = HashSet::new();
    let armed = HashSet::new();
    let groups =
        available_state_override_groups(&btn, &empty, &armed, "btn", "hovered", false, false);
    let all_props: Vec<&str> = groups
        .iter()
        .flat_map(|(_, names)| names.iter().copied())
        .collect();
    assert!(all_props.contains(&"opacity"));
    assert!(all_props.contains(&"scale"));
    assert!(all_props.contains(&"rotate"));
    assert!(all_props.contains(&"blur"));
    assert!(all_props.contains(&"backdrop-blur"));
    assert!(all_props.contains(&"underline"));
    assert!(all_props.contains(&"strikethrough"));

    // Flatten skips inline `span` children so layer tree never creates a duplicate entry point.
    let mut text = sample_node("text", Vec::new());
    text.children.push(sample_node("span", Vec::new()));
    let mut flat = Vec::new();
    flatten_nodes(&text, &mut flat);
    assert_eq!(flat.len(), 1);
    assert_eq!(flat[0].kind, "text");

    // Focused interaction state is only addable on text input controls.
    let btn_addable = addable_interaction_states(&btn, false);
    assert!(btn_addable.contains(&refinel_core::InteractionQueryKind::Pressed));
    assert!(btn_addable.contains(&refinel_core::InteractionQueryKind::Hovered));
    assert!(!btn_addable.contains(&refinel_core::InteractionQueryKind::Focused));

    let field = sample_node("text-field", Vec::new());
    let field_addable = addable_interaction_states(&field, false);
    assert!(field_addable.contains(&refinel_core::InteractionQueryKind::Focused));
}

#[test]
fn viewport_condition_responsive_rule_and_aspect_ratio_helpers_roundtrip() {
    assert_eq!(
        ViewportCondition::parse("(< viewport-width 600)"),
        Some(ViewportCondition::below(600.0))
    );
    assert_eq!(
        ViewportCondition::parse("(<= viewport-width 600)"),
        Some(ViewportCondition::Below {
            width: 600.0,
            inclusive: true
        })
    );
    assert_eq!(
        ViewportCondition::parse("(>= viewport-width 960)"),
        Some(ViewportCondition::at_least(960.0))
    );
    assert_eq!(
        ViewportCondition::parse("(> viewport-width 960)"),
        Some(ViewportCondition::AtLeast {
            width: 960.0,
            exclusive: true
        })
    );
    assert_eq!(
        ViewportCondition::parse("(and (>= viewport-width 600) (< viewport-width 960))"),
        Some(ViewportCondition::between(600.0, 960.0))
    );
    // Impossible ranges (min >= max) are rejected instead of silently rewritten.
    assert_eq!(
        ViewportCondition::parse("(and (>= viewport-width 960) (< viewport-width 600))"),
        None
    );
    assert_eq!(ViewportCondition::parse("active"), None);

    // Dynamic state labels match actual condition direction rather than stale preset names.
    assert_eq!(
        ViewportCondition::below(600.0).display_label_ja("compact"),
        "狭い画面"
    );
    assert_eq!(
        ViewportCondition::at_least(1200.0).display_label_ja("compact"),
        "1200pt 以上"
    );
    assert_eq!(
        ViewportCondition::below(600.0).representative_viewport_width(),
        390.0
    );
    assert_eq!(
        ViewportCondition::between(600.0, 960.0).representative_viewport_width(),
        780.0
    );
    assert_eq!(
        ViewportCondition::at_least(960.0).representative_viewport_width(),
        1040.0
    );

    let rule = ResponsiveNumericRule::parse(
        "(if (>= viewport-width 960) 3 (if (>= viewport-width 640) 2 1))",
    )
    .expect("parse responsive columns rule");
    assert_eq!(rule.tiers.len(), 2);
    assert_eq!(rule.active_tier_index(1200.0), Some(0));
    assert_eq!(rule.active_tier_index(700.0), Some(1));
    assert_eq!(rule.active_tier_index(400.0), None);

    // Adding tiers never duplicates existing widths and keeps descending order for >=.
    let added = rule.with_added_tier("columns");
    assert_eq!(added.tiers.len(), 3);
    assert!(added.tiers[0].width > added.tiers[1].width);
    assert!(added.tiers[1].width > added.tiers[2].width);

    // Converting expression rule to unified responsive states emits base + state overrides.
    let state_ops = rule.to_responsive_state_ops("cards", "columns", &[]);
    assert!(matches!(
        &state_ops[0],
        RewriteOp::SetNodePropLiteral {
            prop,
            value: LiteralValue::Int(1),
            ..
        } if prop == "columns"
    ));
    assert!(state_ops.iter().any(|op| matches!(
        op,
        RewriteOp::SetNodeStatePropLiteral {
            prop,
            value: LiteralValue::Int(3),
            ..
        } if prop == "columns"
    )));

    let collapsed = rule.with_removed_tier(0).with_removed_tier(0);
    assert!(matches!(
        collapsed.to_rewrite_op("cards", "columns"),
        RewriteOp::SetNodePropLiteral {
            value: LiteralValue::Int(1),
            ..
        }
    ));

    // Aspect ratio log slider & preset snapping.
    let t_square = aspect_ratio_to_slider_t(1.0);
    assert!((slider_t_to_aspect_ratio(t_square) - 1.0).abs() < 0.02);
    let (_, snapped_16_9) = snap_aspect_ratio_slider_literal(1.77);
    assert_eq!(snapped_16_9, LiteralValue::Str("16:9".to_string()));

    let (ratio, lit) = parse_aspect_ratio_input("16:9").expect("parse 16:9");
    assert!((ratio - 16.0 / 9.0).abs() < 1e-6);
    assert_eq!(lit, LiteralValue::Str("16:9".to_string()));
    assert_eq!(format_aspect_ratio_display(16.0 / 9.0), "16:9");
    assert_eq!(format_aspect_ratio_display(1.5), "3:2");
    assert_eq!(format_aspect_ratio_display(2.35), "2.35");
    assert!(parse_aspect_ratio_input("0:9").is_none());
}

#[test]
fn inspector_specs_and_state_overrides_cover_grid_constraints_aspect_ratio_and_responsive_rules() {
    let src = r##"(app ManualResponsiveUi
  (screen Home
    (view
      (vstack :id "root" :padding 16 :gap 12
        (grid :id "cards"
              :columns (if (>= viewport-width 960) 3 (if (>= viewport-width 640) 2 1))
              :column-gap 16 :row-gap 12
              :max-width 720 :aspect-ratio "16:9"
          (when :compact (< viewport-width 600)
            :gap 8)
          (box :id "item_a" :height 80)
          (box :id "item_b" :height 80))))))
"##;
    let runtime =
        refinel_core::Runtime::new(refinel_core::parse_app(src).expect("parse")).expect("rt");
    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
    client.apply_server_message(refinel_server::ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    client.selected_node_id = Some("cards".to_string());

    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Layout);
    let specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(
        specs
            .iter()
            .any(|s| s.key == "num:cards:column-gap" && s.initial_value == "16")
    );
    assert!(
        specs
            .iter()
            .any(|s| s.key == "num:cards:row-gap" && s.initial_value == "12")
    );
    assert!(
        specs
            .iter()
            .any(|s| s.key == "num:cards:max-width" && s.initial_value == "720")
    );
    assert!(
        specs
            .iter()
            .any(|s| s.key == "num:cards:aspect-ratio" && s.initial_value == "16:9")
    );

    // Switching to the :compact responsive state tab emits the viewport breakpoint input spec
    // and allows adding max-width / column-gap / aspect-ratio overrides.
    ui.set_node_state("cards", Some("compact".to_string()));
    let state_specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(
        state_specs
            .iter()
            .any(|s| s.key == "state_vp:cards:compact:w" && s.initial_value == "600")
    );

    let node = client.selected_node().expect("cards").clone();
    let (base_node, _) = resolve_editing_node(&node, None);
    let (state_node, overridden) = resolve_editing_node(&node, Some("compact"));
    let overridden = overridden.expect("overridden");
    let groups = available_state_override_groups(
        &base_node,
        &overridden,
        &ui.armed_state_overrides,
        "cards",
        "compact",
        false,
        false,
    );
    let addable: Vec<&str> = groups
        .iter()
        .flat_map(|(_, ps)| ps.iter().copied())
        .collect();
    assert!(addable.contains(&"max-width"));
    assert!(addable.contains(&"column-gap"));
    assert!(addable.contains(&"row-gap"));
    assert!(addable.contains(&"aspect-ratio"));

    ui.armed_state_overrides.insert((
        "cards".to_string(),
        "compact".to_string(),
        "max-width".to_string(),
    ));
    let slots = state_override_slots(
        &state_node,
        &overridden,
        &ui.armed_state_overrides,
        "cards",
        "compact",
        false,
    );
    assert!(slots.iter().any(|s| s.name == "max-width"));
}

#[test]
fn scale_in_preset_and_keyframe_scale_rotate_channels_edit_and_roundtrip() {
    assert_eq!(keyword_display_label("scale-in"), "ズームイン");
    assert_eq!(KeyframeChannel::Scale.key(), "scale");
    assert_eq!(KeyframeChannel::Rotate.key(), "rotate");
    assert_eq!(
        KeyframeChannel::from_key("scale"),
        Some(KeyframeChannel::Scale)
    );
    assert_eq!(
        KeyframeChannel::from_key("rotate"),
        Some(KeyframeChannel::Rotate)
    );
    assert_eq!(KeyframeChannel::Scale.unit(), "×");
    assert_eq!(KeyframeChannel::Rotate.unit(), "°");

    // Converting :scale-in preset to custom preserves scale=0.92 -> 1.0 and verifies cleanly.
    let source = r#"(app ScaleInMotion
  (screen Home
    (view
      (vstack :id "root"
        (box :id "card" :animate :scale-in :duration 400)))))
"#;
    let app = refinel_core::parse_app(source).expect("parse");
    let card = app.screens[0].view.find_by_id("card").expect("card");
    let spec = AnimationSpec::from_view_node(card).expect("scale-in spec");
    assert_eq!(spec.preset, Some(AnimationPreset::ScaleIn));
    let conv_ops = motion_custom_conversion_ops(
        "card",
        Some(&spec),
        card.prop("duration").is_some(),
        card.prop("loop").is_some(),
    );
    let converted = refinel_core::apply_rewrites(source, &conv_ops).expect("convert");
    let report = refinel_core::verify_source(&converted);
    assert!(
        report.valid,
        "converted scale-in valid: {:?}",
        report.diagnostics
    );
    assert!(converted.contains("scale=0.92"));

    // Midpoint insertion interpolates scale and rotate, and channel edits clamp cleanly.
    let mut kfs =
        parse_keyframes("0% opacity=0 scale=0.8 rotate=-20; 100% opacity=100 scale=1.2 rotate=20")
            .expect("parse");
    let (mut inserted, mid_idx) = insert_keyframe_at_midpoint(&kfs, 0).expect("midpoint");
    assert_eq!(mid_idx, 1);
    assert!((inserted[1].scale - 1.0).abs() < 1e-4);
    assert!((inserted[1].rotate - 0.0).abs() < 1e-4);

    let applied_scale = update_keyframe_channel(&mut inserted, 1, KeyframeChannel::Scale, 1.356);
    assert!((applied_scale - 1.36).abs() < 1e-4);
    assert!((inserted[1].scale - 1.36).abs() < 1e-4);
    let clamped_scale = update_keyframe_channel(&mut kfs, 0, KeyframeChannel::Scale, 99.0);
    assert!((clamped_scale - 5.0).abs() < 1e-4);

    let applied_rot = update_keyframe_channel(&mut inserted, 1, KeyframeChannel::Rotate, 45.4);
    assert_eq!(applied_rot, 45.0);
    let clamped_rot = update_keyframe_channel(&mut kfs, 0, KeyframeChannel::Rotate, -999.0);
    assert_eq!(clamped_rot, -360.0);

    // Input key roundtrip and Motion tab input spec collection for scale & rotate.
    let scale_key = keyframe_input_key("card", 1, KeyframeChannel::Scale);
    let rot_key = keyframe_input_key("card", 1, KeyframeChannel::Rotate);
    assert_eq!(
        parse_keyframe_input_key(&scale_key),
        Some(("card".to_string(), 1, KeyframeChannel::Scale))
    );
    assert_eq!(
        parse_keyframe_input_key(&rot_key),
        Some(("card".to_string(), 1, KeyframeChannel::Rotate))
    );

    let runtime = refinel_core::Runtime::new(refinel_core::parse_app(&converted).expect("reparse"))
        .expect("rt");
    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
    client.apply_server_message(refinel_server::ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: converted,
        can_undo: false,
        can_redo: false,
    });
    client.selected_node_id = Some("card".to_string());
    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Motion);
    let specs = collect_inspector_input_specs(&client, &ui, false);
    assert_eq!(
        specs
            .iter()
            .find(|s| s.key == "kf:card:0:scale")
            .expect("scale spec")
            .initial_value,
        "0.92"
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.key == "kf:card:0:rotate")
            .expect("rotate spec")
            .initial_value,
        "0"
    );
}

#[test]
fn four_sided_padding_and_margin_resolution_mode_switch_and_specs() {
    let src = r##"(app SpacingInspector
  (tokens
    (space :md 16)
    (space :sm 8))
  (screen Home
    (view
      (vstack :id "root" :padding :space/md
        (box :id "mixed" :padding 8 :padding-x 16 :padding-top 24 :margin-bottom 12)
        (box :id "uniform_tok" :padding :space/md :margin 10)))))
"##;
    let runtime =
        refinel_core::Runtime::new(refinel_core::parse_app(src).expect("parse")).expect("rt");
    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
    client.apply_server_message(refinel_server::ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });

    // Mixed node: per-side precedence top(24) > y/base(8), right(16) > base(8), bottom(8), left(16).
    client.selected_node_id = Some("mixed".to_string());
    let mixed = client.selected_node().expect("mixed").clone();
    assert!(is_per_side_spacing(&client, &mixed, "padding"));
    assert!(is_per_side_spacing(&client, &mixed, "margin"));
    assert_eq!(
        resolve_spacing_side_values(&client, &mixed, "padding"),
        [24.0, 16.0, 8.0, 16.0]
    );
    assert_eq!(
        resolve_spacing_side_values(&client, &mixed, "margin"),
        [0.0, 0.0, 12.0, 0.0]
    );

    // Layout slots do not create duplicate cards for padding-x/padding-top/margin-bottom.
    let layout_names: Vec<String> = category_prop_slots(&mixed, InspectorCategory::Layout)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(layout_names.contains(&"padding".to_string()));
    assert!(layout_names.contains(&"margin".to_string()));
    assert!(!layout_names.contains(&"padding-top".to_string()));
    assert!(!layout_names.contains(&"padding-x".to_string()));
    assert!(!layout_names.contains(&"margin-bottom".to_string()));

    // Per-side input specs emit all 4 sides with resolved values instead of a single uniform input.
    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Layout);
    let specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(!specs.iter().any(|s| s.key == "num:mixed:padding"));
    assert_eq!(
        specs
            .iter()
            .find(|s| s.key == "num:mixed:padding-top")
            .expect("padding-top spec")
            .initial_value,
        "24"
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.key == "num:mixed:padding-right")
            .expect("padding-right spec")
            .initial_value,
        "16"
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.key == "num:mixed:padding-bottom")
            .expect("padding-bottom spec")
            .initial_value,
        "8"
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.key == "num:mixed:padding-left")
            .expect("padding-left spec")
            .initial_value,
        "16"
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.key == "num:mixed:margin-bottom")
            .expect("margin-bottom spec")
            .initial_value,
        "12"
    );

    // Switching uniform token node to per-side preserves :space/md across all 4 sides and verifies.
    client.selected_node_id = Some("uniform_tok".to_string());
    let utok = client.selected_node().expect("uniform_tok").clone();
    assert!(!is_per_side_spacing(&client, &utok, "padding"));
    let to_split = spacing_mode_switch_ops(&utok, "uniform_tok", "padding", true, &client);
    let split_src = refinel_core::apply_rewrites(src, &to_split).expect("apply split");
    let report = refinel_core::verify_source(&split_src);
    assert!(
        report.valid,
        "split padding valid: {:?}",
        report.diagnostics
    );
    for side in PADDING_EDGE_PROPS {
        assert!(
            split_src.contains(&format!(":{side} :space/md")),
            "expected :{side} :space/md in {split_src}"
        );
    }

    // Switching back from per-side to uniform collapses cleanly and verifies.
    let to_uniform = spacing_mode_switch_ops(&mixed, "mixed", "padding", false, &client);
    let collapsed_src = refinel_core::apply_rewrites(src, &to_uniform).expect("apply collapse");
    let report = refinel_core::verify_source(&collapsed_src);
    assert!(
        report.valid,
        "collapsed padding valid: {:?}",
        report.diagnostics
    );
    assert!(collapsed_src.contains(":padding 24"));
    assert!(!collapsed_src.contains(":padding-top"));
    assert!(!collapsed_src.contains(":padding-x"));
}

#[test]
fn z_index_and_typography_toggles_behave_cleanly() {
    assert_eq!(prop_display_title("box", "z-index"), "重なり順");
    assert_eq!(prop_display_title("text", "italic"), "斜体");
    assert_eq!(prop_display_title("text", "tabular-nums"), "等幅数字");
    assert_eq!(
        InspectorCategory::for_prop("box", "z-index"),
        InspectorCategory::Layout
    );
    assert_eq!(
        InspectorCategory::for_prop("text", "italic"),
        InspectorCategory::Text
    );
    assert_eq!(
        InspectorCategory::for_prop("link", "tabular-nums"),
        InspectorCategory::Text
    );

    // Root hides z-index while zstack child exposes it with unitless integer clamping.
    let root = sample_node("zstack", Vec::new());
    let root_slots: Vec<String> =
        category_prop_slots_for_node(&root, InspectorCategory::Layout, true)
            .into_iter()
            .map(|s| s.name)
            .collect();
    assert!(!root_slots.contains(&"z-index".to_string()));
    let child_slots: Vec<String> =
        category_prop_slots_for_node(&root, InspectorCategory::Layout, false)
            .into_iter()
            .map(|s| s.name)
            .collect();
    assert!(child_slots.contains(&"z-index".to_string()));
    assert_eq!(number_to_literal("z-index", 12.4), LiteralValue::Int(12));
    assert_eq!(number_to_literal("z-index", -5.0), LiteralValue::Int(-5));

    // Typography italic/tabular-nums appear on every text-bearing view that supports them.
    for kind in [
        "text",
        "span",
        "button",
        "text-field",
        "text-area",
        "password-field",
        "link",
    ] {
        let node = sample_node(kind, Vec::new());
        let slots: Vec<String> = category_prop_slots(&node, InspectorCategory::Text)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert!(
            slots.contains(&"italic".to_string()),
            "{kind} missing italic"
        );
        assert!(
            slots.contains(&"tabular-nums".to_string()),
            "{kind} missing tabular-nums"
        );
    }
    // Non-italic views (toggle, checkbox, stepper, select, date-picker) omit them.
    for kind in ["toggle", "checkbox", "stepper", "select", "date-picker"] {
        let node = sample_node(kind, Vec::new());
        let slots: Vec<String> = category_prop_slots(&node, InspectorCategory::Text)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert!(
            !slots.contains(&"italic".to_string()),
            "{kind} should omit italic"
        );
        assert!(
            !slots.contains(&"tabular-nums".to_string()),
            "{kind} should omit tabular-nums"
        );
    }

    // Toggle ops handle off->on, on->remove (local), and on->false (inherited style override).
    assert_eq!(
        text_bool_toggle_ops("t1", "italic", false, false),
        vec![RewriteOp::SetNodePropLiteral {
            node_id: "t1".to_string(),
            prop: "italic".to_string(),
            value: LiteralValue::Bool(true),
        }]
    );
    assert_eq!(
        text_bool_toggle_ops("t1", "italic", true, false),
        vec![RewriteOp::RemoveNodeProp {
            node_id: "t1".to_string(),
            prop: "italic".to_string(),
        }]
    );
    assert_eq!(
        text_bool_toggle_ops("t1", "tabular-nums", true, true),
        vec![RewriteOp::SetNodePropLiteral {
            node_id: "t1".to_string(),
            prop: "tabular-nums".to_string(),
            value: LiteralValue::Bool(false),
        }]
    );
}

#[test]
fn phase1_views_expose_only_visual_spatial_temporal_controls_and_hide_logic_props() {
    // 1. progress: Appearance/Layout/Motion only, exposes :color tint, hides :bg, :value, :max.
    assert_eq!(
        InspectorCategory::for_kind("progress"),
        &[
            InspectorCategory::Appearance,
            InspectorCategory::Layout,
            InspectorCategory::Motion,
        ]
    );
    assert_eq!(node_kind_display_name("progress"), "プログレスバー");
    assert_eq!(prop_display_title("progress", "color"), "色");
    let progress = sample_node(
        "progress",
        vec![
            ResolvedProp {
                name: "value".to_string(),
                value: ResolvedPropValue::Number { value: 0.6 },
                provenance: PropProvenance::Literal {
                    source: "0.6".to_string(),
                },
            },
            ResolvedProp {
                name: "max".to_string(),
                value: ResolvedPropValue::Number { value: 1.0 },
                provenance: PropProvenance::Literal {
                    source: "1.0".to_string(),
                },
            },
            ResolvedProp {
                name: "a11y-label".to_string(),
                value: ResolvedPropValue::String {
                    value: "Loading".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"Loading\"".to_string(),
                },
            },
        ],
    );
    let progress_app: Vec<String> = category_prop_slots(&progress, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(progress_app.contains(&"color".to_string()));
    assert!(!progress_app.contains(&"bg".to_string()));
    assert!(!progress_app.contains(&"value".to_string()));
    assert!(!progress_app.contains(&"max".to_string()));
    assert!(!progress_app.contains(&"a11y-label".to_string()));

    // 2. segmented: Appearance/Layout/Motion, exposes accent/color/bg, hides bind/options/disabled.
    assert_eq!(
        InspectorCategory::for_kind("segmented"),
        &[
            InspectorCategory::Appearance,
            InspectorCategory::Layout,
            InspectorCategory::Motion,
        ]
    );
    assert_eq!(node_kind_display_name("segmented"), "セグメント");
    let segmented = sample_node(
        "segmented",
        vec![
            ResolvedProp {
                name: "disabled".to_string(),
                value: ResolvedPropValue::Bool { value: true },
                provenance: PropProvenance::Literal {
                    source: "true".to_string(),
                },
            },
            ResolvedProp {
                name: "options".to_string(),
                value: ResolvedPropValue::StringList {
                    values: vec!["A".to_string(), "B".to_string()],
                },
                provenance: PropProvenance::Literal {
                    source: "(list \"A\" \"B\")".to_string(),
                },
            },
        ],
    );
    let seg_app: Vec<String> = category_prop_slots(&segmented, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(seg_app.contains(&"accent".to_string()));
    assert!(seg_app.contains(&"color".to_string()));
    assert!(seg_app.contains(&"bg".to_string()));
    assert!(!seg_app.contains(&"disabled".to_string()));
    assert!(!seg_app.contains(&"options".to_string()));

    // 3. stepper: all 4 tabs, exposes accent/color/bg + font/weight/size, hides min/max/step/disabled.
    assert_eq!(
        InspectorCategory::for_kind("stepper"),
        &InspectorCategory::ALL
    );
    assert_eq!(node_kind_display_name("stepper"), "ステッパー");
    let stepper = sample_node(
        "stepper",
        vec![
            ResolvedProp {
                name: "min".to_string(),
                value: ResolvedPropValue::Number { value: 0.0 },
                provenance: PropProvenance::Literal {
                    source: "0".to_string(),
                },
            },
            ResolvedProp {
                name: "max".to_string(),
                value: ResolvedPropValue::Number { value: 10.0 },
                provenance: PropProvenance::Literal {
                    source: "10".to_string(),
                },
            },
            ResolvedProp {
                name: "step".to_string(),
                value: ResolvedPropValue::Number { value: 1.0 },
                provenance: PropProvenance::Literal {
                    source: "1".to_string(),
                },
            },
            ResolvedProp {
                name: "disabled".to_string(),
                value: ResolvedPropValue::Bool { value: false },
                provenance: PropProvenance::Literal {
                    source: "false".to_string(),
                },
            },
        ],
    );
    let step_app: Vec<String> = category_prop_slots(&stepper, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(step_app.contains(&"accent".to_string()));
    assert!(step_app.contains(&"color".to_string()));
    assert!(step_app.contains(&"bg".to_string()));
    for forbidden in ["min", "max", "step", "disabled"] {
        assert!(
            !step_app.contains(&forbidden.to_string()),
            "stepper must not expose {forbidden}"
        );
    }

    // 4. link: all 4 tabs, exposes typography/icon/color, hides url.
    assert_eq!(InspectorCategory::for_kind("link"), &InspectorCategory::ALL);
    assert_eq!(node_kind_display_name("link"), "リンク");
    let link = sample_node(
        "link",
        vec![ResolvedProp {
            name: "url".to_string(),
            value: ResolvedPropValue::String {
                value: "https://example.com".to_string(),
            },
            provenance: PropProvenance::Literal {
                source: "\"https://example.com\"".to_string(),
            },
        }],
    );
    let link_text: Vec<String> = category_prop_slots(&link, InspectorCategory::Text)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(link_text.contains(&"italic".to_string()));
    assert!(link_text.contains(&"tabular-nums".to_string()));
    assert!(link_text.contains(&"icon".to_string()));
    assert!(!link_text.contains(&"url".to_string()));
    let link_app: Vec<String> = category_prop_slots(&link, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(link_app.contains(&"color".to_string()));
    assert!(!link_app.contains(&"url".to_string()));

    // 5. alert: non-spatial overlay exposes zero tabs, zero slots, and is skipped by flatten_nodes.
    assert!(InspectorCategory::for_kind("alert").is_empty());
    assert_eq!(node_kind_display_name("alert"), "アラート");
    let alert = sample_node(
        "alert",
        vec![
            ResolvedProp {
                name: "title".to_string(),
                value: ResolvedPropValue::String {
                    value: "Confirm".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"Confirm\"".to_string(),
                },
            },
            ResolvedProp {
                name: "message".to_string(),
                value: ResolvedPropValue::String {
                    value: "Proceed?".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"Proceed?\"".to_string(),
                },
            },
        ],
    );
    for cat in InspectorCategory::ALL {
        assert!(category_prop_slots(&alert, cat).is_empty());
    }
    let mut flat = Vec::new();
    flatten_nodes(&alert, &mut flat);
    assert!(flat.is_empty());

    // 6. Structure/data/logic props never leak into fallback slots on existing views either.
    let annotated_box = sample_node(
        "box",
        vec![
            ResolvedProp {
                name: "on-long-press".to_string(),
                value: ResolvedPropValue::Action {
                    name: "open".to_string(),
                    args: Vec::new(),
                },
                provenance: PropProvenance::Literal {
                    source: "(call open)".to_string(),
                },
            },
            ResolvedProp {
                name: "on-double-tap".to_string(),
                value: ResolvedPropValue::Action {
                    name: "like".to_string(),
                    args: Vec::new(),
                },
                provenance: PropProvenance::Literal {
                    source: "(call like)".to_string(),
                },
            },
            ResolvedProp {
                name: "a11y-label".to_string(),
                value: ResolvedPropValue::String {
                    value: "Card".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"Card\"".to_string(),
                },
            },
            ResolvedProp {
                name: "a11y-hidden".to_string(),
                value: ResolvedPropValue::Bool { value: false },
                provenance: PropProvenance::Literal {
                    source: "false".to_string(),
                },
            },
            ResolvedProp {
                name: "a11y-role".to_string(),
                value: ResolvedPropValue::Keyword {
                    value: "button".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: ":button".to_string(),
                },
            },
        ],
    );
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&annotated_box, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        for forbidden in [
            "on-long-press",
            "on-double-tap",
            "a11y-label",
            "a11y-hidden",
            "a11y-role",
        ] {
            assert!(
                !names.contains(&forbidden.to_string()),
                "box {cat:?} leaked {forbidden}"
            );
        }
    }

    let tf_ime = sample_node(
        "text-field",
        vec![ResolvedProp {
            name: "ime-action".to_string(),
            value: ResolvedPropValue::Keyword {
                value: "search".to_string(),
            },
            provenance: PropProvenance::Literal {
                source: ":search".to_string(),
            },
        }],
    );
    for cat in InspectorCategory::ALL {
        assert!(
            !category_prop_slots(&tf_ime, cat)
                .iter()
                .any(|s| s.name == "ime-action")
        );
    }

    let disabled_btn = sample_node(
        "button",
        vec![ResolvedProp {
            name: "disabled".to_string(),
            value: ResolvedPropValue::Bool { value: true },
            provenance: PropProvenance::Literal {
                source: "true".to_string(),
            },
        }],
    );
    for cat in InspectorCategory::ALL {
        assert!(
            !category_prop_slots(&disabled_btn, cat)
                .iter()
                .any(|s| s.name == "disabled")
        );
    }
}

#[test]
fn phase2_spatial_flex_and_layout_direction_controls() {
    assert_eq!(prop_display_title("box", "flex"), "伸縮比率");
    assert_eq!(prop_display_title("hstack", "layout-direction"), "書字方向");
    assert_eq!(keyword_display_label("ltr"), "左から右");
    assert_eq!(keyword_display_label("rtl"), "右から左");
    assert_eq!(
        InspectorCategory::for_prop("box", "flex"),
        InspectorCategory::Layout
    );
    assert_eq!(
        InspectorCategory::for_prop("vstack", "layout-direction"),
        InspectorCategory::Layout
    );

    // Positive clamping for :flex
    assert_eq!(clamp_prop_numeric_value("flex", 0.0), 0.1);
    assert_eq!(clamp_prop_numeric_value("flex", -3.0), 0.1);
    assert_eq!(clamp_prop_numeric_value("flex", 2.0), 2.0);
    assert_eq!(number_to_literal("flex", 2.0), LiteralValue::Int(2));
    assert_eq!(number_to_literal("flex", 1.5), LiteralValue::Float(1.5));

    // Build a real verified document with hstack > child, box > child, hstack > spacer, hstack > sheet
    let src = r##"(app FlexRtl
  (screen Home
    (state open :bool false)
    (view
      (vstack :id "root" :gap 12
        (hstack :id "row" :gap 8
          (box :id "flex_child" :flex 2 :bg "#FFFFFF"
            (text :id "in_box" :value "Inside Box"))
          (spacer :id "row_spacer")
          (sheet :id "row_sheet" :bind open
            (text :id "sheet_text" :value "Sheet")))))))"##;
    let report = refinel_core::verify_source(src);
    assert!(report.valid, "source valid: {:?}", report.diagnostics);
    let runtime =
        refinel_core::Runtime::new(refinel_core::parse_app(src).expect("parse")).expect("rt");
    let snapshot = runtime.snapshot();

    // Parent detection: flex_child is inside hstack -> true; root -> false;
    // in_box is inside box -> false; spacer & sheet -> false!
    assert_eq!(parent_kind_for_node(&snapshot.tree, "root"), None);
    assert_eq!(
        parent_kind_for_node(&snapshot.tree, "flex_child"),
        Some("hstack")
    );
    assert_eq!(parent_kind_for_node(&snapshot.tree, "in_box"), Some("box"));
    assert!(!parent_is_flex_stack(&snapshot.tree, "root"));
    assert!(parent_is_flex_stack(&snapshot.tree, "row"));
    assert!(parent_is_flex_stack(&snapshot.tree, "flex_child"));
    assert!(!parent_is_flex_stack(&snapshot.tree, "in_box"));
    assert!(!parent_is_flex_stack(&snapshot.tree, "row_spacer"));
    assert!(!parent_is_flex_stack(&snapshot.tree, "row_sheet"));

    // Slots & input specs for flex_child include :flex, while in_box and root omit :flex.
    let mut client = StudioClientState::new("ws://localhost:0".to_string(), true);
    client.source_code = src.to_string();
    client.snapshot = Some(snapshot);

    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Layout);

    client.selected_node_id = Some("flex_child".to_string());
    let flex_specs = collect_inspector_input_specs(&client, &ui, false);
    let flex_spec = flex_specs
        .iter()
        .find(|s| s.key == "num:flex_child:flex")
        .expect("flex numeric input spec on hstack child");
    assert_eq!(flex_spec.initial_value, "2");

    client.selected_node_id = Some("in_box".to_string());
    let box_child_specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(!box_child_specs.iter().any(|s| s.key == "num:in_box:flex"));

    client.selected_node_id = Some("root".to_string());
    let root_specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(!root_specs.iter().any(|s| s.key == "num:root:flex"));

    // :layout-direction rewrite roundtrip verifies cleanly (no raw keyword UI leak).
    let rtl_ops = layout_direction_ops("row", true);
    let updated = refinel_core::apply_rewrites(src, &rtl_ops).expect("apply rtl");
    let rtl_report = refinel_core::verify_source(&updated);
    assert!(rtl_report.valid, "rtl valid: {:?}", rtl_report.diagnostics);
    assert!(updated.contains(":layout-direction :rtl"));

    // All layout-direction-capable containers expose layout-direction in Layout tab.
    for kind in [
        "vstack",
        "hstack",
        "zstack",
        "box",
        "grid",
        "tabs",
        "disclosure",
        "sheet",
        "dialog",
    ] {
        let node = sample_node(kind, Vec::new());
        let layout_names: Vec<String> = category_prop_slots(&node, InspectorCategory::Layout)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert!(
            layout_names.contains(&"layout-direction".to_string()),
            "{kind} missing layout-direction in Layout"
        );
    }
    // Non-container leaves omit layout-direction.
    for kind in ["text", "button", "radio-group", "image", "slider"] {
        let node = sample_node(kind, Vec::new());
        let layout_names: Vec<String> = category_prop_slots(&node, InspectorCategory::Layout)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert!(
            !layout_names.contains(&"layout-direction".to_string()),
            "{kind} should not expose layout-direction"
        );
    }
}

#[test]
fn phase2_border_style_and_structured_shadow_integrated_cards() {
    assert_eq!(prop_display_title("box", "border-style"), "線の種類");
    assert_eq!(keyword_display_label("solid"), "実線");
    assert_eq!(keyword_display_label("dashed"), "破線");
    assert_eq!(keyword_display_label("dotted"), "点線");
    assert_eq!(prop_display_title("box", "shadow-color"), "影の色");
    assert_eq!(prop_display_title("box", "shadow-x"), "影 X");
    assert_eq!(prop_display_title("box", "shadow-y"), "影 Y");
    assert_eq!(prop_display_title("box", "shadow-blur"), "影のぼかし");
    assert_eq!(clamp_prop_numeric_value("shadow-x", -12.4), -12.0);
    assert_eq!(clamp_prop_numeric_value("shadow-y", 8.2), 8.0);
    assert_eq!(clamp_prop_numeric_value("shadow-blur", -5.0), 0.0);

    let src = r##"(app CardStyle
  (screen Home
    (view
      (vstack :id "root" :gap 12
        (box :id "plain_card" :bg "#FFFFFF"
          (text :id "t1" :value "Plain"))
        (box :id "styled_card" :bg "#FFFFFF" :border 2 :border-style :dashed :shadow 30 :shadow-color "#1E3A8A" :shadow-x 4 :shadow-y 6 :shadow-blur 16
          (text :id "t2" :value "Styled"))))))"##;
    let report = refinel_core::verify_source(src);
    assert!(report.valid, "card style valid: {:?}", report.diagnostics);
    let runtime =
        refinel_core::Runtime::new(refinel_core::parse_app(src).expect("parse")).expect("rt");
    let snapshot = runtime.snapshot();

    let mut client = StudioClientState::new("ws://localhost:0".to_string(), true);
    client.source_code = src.to_string();
    client.snapshot = Some(snapshot);

    // border-style and shadow-* are integrated inside border/shadow cards (NOT duplicated as separate top-level Appearance slots).
    client.selected_node_id = Some("styled_card".to_string());
    let styled = client.selected_node().expect("styled_card").clone();
    let app_slots: Vec<String> = category_prop_slots(&styled, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        app_slots,
        vec!["bg", "border-color", "radius", "shadow", "border"]
    );
    assert!(has_active_shadow(&client, &styled));

    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Appearance);
    ui.expand_color_picker("lit_color:styled_card:shadow-color");
    let styled_specs = collect_inspector_input_specs(&client, &ui, false);
    assert_eq!(
        styled_specs
            .iter()
            .find(|s| s.key == "num:styled_card:shadow-x")
            .expect("shadow-x spec")
            .initial_value,
        "4"
    );
    assert_eq!(
        styled_specs
            .iter()
            .find(|s| s.key == "num:styled_card:shadow-y")
            .expect("shadow-y spec")
            .initial_value,
        "6"
    );
    assert_eq!(
        styled_specs
            .iter()
            .find(|s| s.key == "num:styled_card:shadow-blur")
            .expect("shadow-blur spec")
            .initial_value,
        "16"
    );
    assert_eq!(
        styled_specs
            .iter()
            .find(|s| s.key == "hex:lit_color:styled_card:shadow-color")
            .expect("shadow-color hex spec")
            .initial_value,
        "#1E3A8A"
    );

    // Plain card without shadow does NOT emit shadow-* sub-specs until shadow > 0 or shadow-* is set.
    client.selected_node_id = Some("plain_card".to_string());
    let plain = client.selected_node().expect("plain_card").clone();
    assert!(!has_active_shadow(&client, &plain));
    let plain_specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(
        !plain_specs
            .iter()
            .any(|s| s.key == "num:plain_card:shadow-x")
    );
    assert!(
        !plain_specs
            .iter()
            .any(|s| s.key == "num:plain_card:shadow-blur")
    );

    // Live override shadow > 0 immediately activates structured shadow controls.
    client.set_live_node_override(
        "plain_card",
        "shadow",
        ResolvedPropValue::Number { value: 20.0 },
    );
    assert!(has_active_shadow(&client, &plain));
    let live_specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(
        live_specs
            .iter()
            .any(|s| s.key == "num:plain_card:shadow-x")
    );
    assert!(
        live_specs
            .iter()
            .any(|s| s.key == "num:plain_card:shadow-y")
    );
    assert!(
        live_specs
            .iter()
            .any(|s| s.key == "num:plain_card:shadow-blur")
    );

    // border-style rewrite roundtrip verifies cleanly.
    let dotted_ops = border_style_ops("styled_card", "dotted");
    let updated = refinel_core::apply_rewrites(src, &dotted_ops).expect("apply dotted");
    let dot_report = refinel_core::verify_source(&updated);
    assert!(
        dot_report.valid,
        "dotted valid: {:?}",
        dot_report.diagnostics
    );
    assert!(updated.contains(":border-style :dotted"));
}

#[test]
fn phase2_radial_and_linear_gradient_live_editing_roundtrips() {
    let src = r##"(app GradEdit
  (tokens
    (color :brand :light "#2563EB" :dark "#60A5FA")
    (color :accent :light "#EC4899" :dark "#F472B6"))
  (screen Home
    (view
      (vstack :id "root" :gap 12
        (box :id "lin_box" :bg (linear-gradient 135 :color/brand :color/accent)
          (text :id "t1" :value "Linear"))
        (box :id "rad_box" :bg (radial-gradient "#2563EB" "#7C3AED")
          (text :id "t2" :value "Radial"))))))"##;
    let report = refinel_core::verify_source(src);
    assert!(report.valid, "gradient src valid: {:?}", report.diagnostics);
    let runtime =
        refinel_core::Runtime::new(refinel_core::parse_app(src).expect("parse")).expect("rt");
    let snapshot = runtime.snapshot();

    let lin_node = snapshot.tree.find_by_id("lin_box").expect("lin_box");
    let lin_prop = lin_node.props.iter().find(|p| p.name == "bg").expect("bg");
    let rad_node = snapshot.tree.find_by_id("rad_box").expect("rad_box");
    let rad_prop = rad_node.props.iter().find(|p| p.name == "bg").expect("bg");

    // 1. Switching linear -> radial preserves :color/<token> stops and verifies cleanly.
    let to_radial_ops =
        gradient_mode_switch_ops("lin_box", Some(lin_prop), &lin_prop.value, true, false);
    assert_eq!(to_radial_ops.len(), 1);
    let after_to_radial = refinel_core::apply_rewrites(src, &to_radial_ops).expect("to radial");
    let r1 = refinel_core::verify_source(&after_to_radial);
    assert!(r1.valid, "linear->radial valid: {:?}", r1.diagnostics);
    assert!(after_to_radial.contains("(radial-gradient :color/brand :color/accent)"));

    // 2. Switching radial -> linear preserves stops and verifies cleanly.
    let to_linear_ops =
        gradient_mode_switch_ops("rad_box", Some(rad_prop), &rad_prop.value, false, false);
    assert_eq!(to_linear_ops.len(), 1);
    let after_to_linear = refinel_core::apply_rewrites(src, &to_linear_ops).expect("to linear");
    let r2 = refinel_core::verify_source(&after_to_linear);
    assert!(r2.valid, "radial->linear valid: {:?}", r2.diagnostics);
    assert!(after_to_linear.contains("(linear-gradient 135"));

    // 3. Updating linear gradient angle works without breaking stops.
    let angle_ops = gradient_angle_ops("lin_box", Some(lin_prop), &lin_prop.value, 90.0, false);
    let after_angle = refinel_core::apply_rewrites(src, &angle_ops).expect("angle");
    let r3 = refinel_core::verify_source(&after_angle);
    assert!(r3.valid, "angle valid: {:?}", r3.diagnostics);
    assert!(after_angle.contains("(linear-gradient 90 :color/brand :color/accent)"));

    // 4. Replacing a radial gradient stop color live works and verifies cleanly.
    let stop_ops = gradient_replace_stop_color_ops(
        "rad_box",
        Some(rad_prop),
        &rad_prop.value,
        1,
        refinel_core::ast::GradientColor::Token {
            name: "accent".to_string(),
            raw: ":color/accent".to_string(),
        },
        false,
    );
    let after_stop = refinel_core::apply_rewrites(src, &stop_ops).expect("replace stop");
    let r4 = refinel_core::verify_source(&after_stop);
    assert!(r4.valid, "replace stop valid: {:?}", r4.diagnostics);
    assert!(after_stop.contains("(radial-gradient \"#2563EB\" :color/accent)"));

    // 5. Reversing stops preserves radial gradient kind and verifies cleanly.
    let rev_ops = gradient_reverse_stops_ops("rad_box", Some(rad_prop), &rad_prop.value, false);
    let after_rev = refinel_core::apply_rewrites(src, &rev_ops).expect("reverse stops");
    let r5 = refinel_core::verify_source(&after_rev);
    assert!(r5.valid, "reverse valid: {:?}", r5.diagnostics);
    assert!(after_rev.contains("(radial-gradient \"#7C3AED\" \"#2563EB\")"));
}

#[test]
fn phase2_views_expose_only_visual_spatial_controls_and_zero_ai_logic_props() {
    // 1. sheet: Appearance + Layout only; canvas-selectable via flatten_nodes; ZERO bind/on-dismiss/dismissible/title.
    assert_eq!(
        InspectorCategory::for_kind("sheet"),
        &[InspectorCategory::Appearance, InspectorCategory::Layout]
    );
    assert_eq!(node_kind_display_name("sheet"), "シート");
    let sheet = sample_node(
        "sheet",
        vec![
            ResolvedProp {
                name: "bind".to_string(),
                value: ResolvedPropValue::StateBind {
                    state_name: "open".to_string(),
                    value: "true".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "open".to_string(),
                },
            },
            ResolvedProp {
                name: "on-dismiss".to_string(),
                value: ResolvedPropValue::Action {
                    name: "closed".to_string(),
                    args: Vec::new(),
                },
                provenance: PropProvenance::Literal {
                    source: "(call closed)".to_string(),
                },
            },
            ResolvedProp {
                name: "title".to_string(),
                value: ResolvedPropValue::String {
                    value: "Details".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"Details\"".to_string(),
                },
            },
        ],
    );
    let sheet_app: Vec<String> = category_prop_slots(&sheet, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(sheet_app, vec!["bg", "radius"]);
    let sheet_layout: Vec<String> = category_prop_slots(&sheet, InspectorCategory::Layout)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        sheet_layout,
        vec!["gap", "padding", "align", "layout-direction"]
    );
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&sheet, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        for forbidden in ["bind", "on-dismiss", "dismissible", "title"] {
            assert!(
                !names.contains(&forbidden.to_string()),
                "sheet leaked {forbidden}"
            );
        }
    }
    let mut flat_sheet = Vec::new();
    flatten_nodes(&sheet, &mut flat_sheet);
    assert_eq!(flat_sheet.len(), 1);
    assert_eq!(flat_sheet[0].kind, "sheet");

    // 2. dialog: Appearance + Layout only; canvas-selectable via flatten_nodes; ZERO bind/dismissible/on-dismiss/title.
    assert_eq!(
        InspectorCategory::for_kind("dialog"),
        &[InspectorCategory::Appearance, InspectorCategory::Layout]
    );
    assert_eq!(node_kind_display_name("dialog"), "ダイアログ");
    let dialog = sample_node(
        "dialog",
        vec![
            ResolvedProp {
                name: "bind".to_string(),
                value: ResolvedPropValue::StateBind {
                    state_name: "open".to_string(),
                    value: "true".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "open".to_string(),
                },
            },
            ResolvedProp {
                name: "dismissible".to_string(),
                value: ResolvedPropValue::Bool { value: false },
                provenance: PropProvenance::Literal {
                    source: "false".to_string(),
                },
            },
            ResolvedProp {
                name: "on-dismiss".to_string(),
                value: ResolvedPropValue::Action {
                    name: "closed".to_string(),
                    args: Vec::new(),
                },
                provenance: PropProvenance::Literal {
                    source: "(call closed)".to_string(),
                },
            },
        ],
    );
    let dialog_app: Vec<String> = category_prop_slots(&dialog, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        dialog_app,
        vec!["bg", "border-color", "radius", "shadow", "border"]
    );
    let dialog_layout: Vec<String> = category_prop_slots(&dialog, InspectorCategory::Layout)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        dialog_layout,
        vec![
            "gap",
            "padding",
            "align",
            "width",
            "max-width",
            "layout-direction"
        ]
    );
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&dialog, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        for forbidden in ["bind", "dismissible", "on-dismiss", "title"] {
            assert!(
                !names.contains(&forbidden.to_string()),
                "dialog leaked {forbidden}"
            );
        }
    }
    let mut flat_dialog = Vec::new();
    flatten_nodes(&dialog, &mut flat_dialog);
    assert_eq!(flat_dialog.len(), 1);
    assert_eq!(flat_dialog[0].kind, "dialog");

    // 3. tabs: visual/spatial tabs ONLY — ZERO bind, position, on-change.
    assert_eq!(InspectorCategory::for_kind("tabs"), &InspectorCategory::ALL);
    assert_eq!(node_kind_display_name("tabs"), "タブ");
    let tabs = sample_node(
        "tabs",
        vec![
            ResolvedProp {
                name: "bind".to_string(),
                value: ResolvedPropValue::StateBind {
                    state_name: "tab".to_string(),
                    value: "home".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "tab".to_string(),
                },
            },
            ResolvedProp {
                name: "position".to_string(),
                value: ResolvedPropValue::Keyword {
                    value: "bottom".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: ":bottom".to_string(),
                },
            },
            ResolvedProp {
                name: "on-change".to_string(),
                value: ResolvedPropValue::Action {
                    name: "tab-changed".to_string(),
                    args: Vec::new(),
                },
                provenance: PropProvenance::Literal {
                    source: "(call tab-changed)".to_string(),
                },
            },
        ],
    );
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&tabs, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        for forbidden in ["bind", "position", "on-change"] {
            assert!(
                !names.contains(&forbidden.to_string()),
                "tabs {cat:?} leaked {forbidden}"
            );
        }
    }
    let tabs_app: Vec<String> = category_prop_slots(&tabs, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(tabs_app.contains(&"accent".to_string()));
    assert!(tabs_app.contains(&"color".to_string()));
    assert!(tabs_app.contains(&"bg".to_string()));
    assert!(tabs_app.contains(&"radius".to_string()));

    // 4. tab: included in flatten_nodes; exposes ONLY visual/typography props, ZERO key/value/label/disabled.
    assert_eq!(node_kind_display_name("tab"), "タブ項目");
    assert_eq!(
        InspectorCategory::for_kind("tab"),
        &[InspectorCategory::Text, InspectorCategory::Appearance]
    );
    assert_eq!(
        InspectorCategory::for_prop("tab", "icon"),
        InspectorCategory::Text
    );
    let mut tab = sample_node(
        "tab",
        vec![
            ResolvedProp {
                name: "value".to_string(),
                value: ResolvedPropValue::String {
                    value: "home".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"home\"".to_string(),
                },
            },
            ResolvedProp {
                name: "key".to_string(),
                value: ResolvedPropValue::String {
                    value: "home".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"home\"".to_string(),
                },
            },
            ResolvedProp {
                name: "label".to_string(),
                value: ResolvedPropValue::String {
                    value: "Home".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"Home\"".to_string(),
                },
            },
            ResolvedProp {
                name: "disabled".to_string(),
                value: ResolvedPropValue::Bool { value: true },
                provenance: PropProvenance::Literal {
                    source: "true".to_string(),
                },
            },
        ],
    );
    tab.id = "tab_home".to_string();
    let mut flat_tab = Vec::new();
    flatten_nodes(&tab, &mut flat_tab);
    assert_eq!(flat_tab.len(), 1);
    assert_eq!(flat_tab[0].id, "tab_home");
    let tab_text: Vec<String> = category_prop_slots(&tab, InspectorCategory::Text)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        tab_text,
        vec!["font", "weight", "size", "icon", "text-transform"]
    );
    let tab_app: Vec<String> = category_prop_slots(&tab, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(tab_app, vec!["color", "accent"]);
    let tab_layout: Vec<String> = category_prop_slots(&tab, InspectorCategory::Layout)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(tab_layout.is_empty());
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&tab, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        for forbidden in ["key", "value", "label", "disabled"] {
            assert!(
                !names.contains(&forbidden.to_string()),
                "tab {cat:?} leaked {forbidden}"
            );
        }
    }

    // 4b. option: included in flatten_nodes; exposes ONLY visual/typography props, ZERO value/label/disabled/key/options.
    assert_eq!(node_kind_display_name("option"), "選択肢");
    assert_eq!(
        InspectorCategory::for_kind("option"),
        &[InspectorCategory::Text, InspectorCategory::Appearance]
    );
    assert_eq!(
        InspectorCategory::for_prop("option", "icon"),
        InspectorCategory::Text
    );
    let mut opt = sample_node(
        "option",
        vec![
            ResolvedProp {
                name: "value".to_string(),
                value: ResolvedPropValue::String {
                    value: "pro".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"pro\"".to_string(),
                },
            },
            ResolvedProp {
                name: "label".to_string(),
                value: ResolvedPropValue::String {
                    value: "Pro".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"Pro\"".to_string(),
                },
            },
            ResolvedProp {
                name: "disabled".to_string(),
                value: ResolvedPropValue::Bool { value: false },
                provenance: PropProvenance::Literal {
                    source: "false".to_string(),
                },
            },
            ResolvedProp {
                name: "key".to_string(),
                value: ResolvedPropValue::String {
                    value: "pro".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"pro\"".to_string(),
                },
            },
        ],
    );
    opt.id = "opt_pro".to_string();
    let mut flat_opt = Vec::new();
    flatten_nodes(&opt, &mut flat_opt);
    assert_eq!(flat_opt.len(), 1);
    assert_eq!(flat_opt[0].id, "opt_pro");
    let opt_text: Vec<String> = category_prop_slots(&opt, InspectorCategory::Text)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        opt_text,
        vec!["font", "weight", "size", "icon", "text-transform"]
    );
    let opt_app: Vec<String> = category_prop_slots(&opt, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(opt_app, vec!["color", "accent"]);
    let opt_layout: Vec<String> = category_prop_slots(&opt, InspectorCategory::Layout)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(opt_layout.is_empty());
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&opt, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        for forbidden in ["key", "value", "label", "disabled", "bind", "options"] {
            assert!(
                !names.contains(&forbidden.to_string()),
                "option {cat:?} leaked {forbidden}"
            );
        }
    }

    // 4c. disclosure-header: included in flatten_nodes; spatial/typography/appearance only.
    assert_eq!(node_kind_display_name("disclosure-header"), "ヘッダー");
    assert_eq!(
        InspectorCategory::for_kind("disclosure-header"),
        &[
            InspectorCategory::Text,
            InspectorCategory::Appearance,
            InspectorCategory::Layout,
        ]
    );
    let mut dh = sample_node(
        "disclosure-header",
        vec![
            ResolvedProp {
                name: "bind".to_string(),
                value: ResolvedPropValue::StateBind {
                    state_name: "open".to_string(),
                    value: "false".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "open".to_string(),
                },
            },
            ResolvedProp {
                name: "disabled".to_string(),
                value: ResolvedPropValue::Bool { value: false },
                provenance: PropProvenance::Literal {
                    source: "false".to_string(),
                },
            },
        ],
    );
    dh.id = "faq_hdr".to_string();
    let mut flat_dh = Vec::new();
    flatten_nodes(&dh, &mut flat_dh);
    assert_eq!(flat_dh.len(), 1);
    assert_eq!(flat_dh[0].id, "faq_hdr");
    let dh_layout: Vec<String> = category_prop_slots(&dh, InspectorCategory::Layout)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(
        dh_layout,
        vec!["gap", "padding", "align", "layout-direction"]
    );
    let dh_text: Vec<String> = category_prop_slots(&dh, InspectorCategory::Text)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(dh_text, vec!["font", "weight", "size", "text-transform"]);
    let dh_app: Vec<String> = category_prop_slots(&dh, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(dh_app, vec!["color", "accent", "bg", "radius"]);
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&dh, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        for forbidden in ["bind", "disabled", "value", "label", "options"] {
            assert!(
                !names.contains(&forbidden.to_string()),
                "disclosure-header {cat:?} leaked {forbidden}"
            );
        }
    }

    // 5. radio-group: visual/spatial ONLY — ZERO bind, options, disabled, on-change.
    assert_eq!(
        InspectorCategory::for_kind("radio-group"),
        &InspectorCategory::ALL
    );
    assert_eq!(node_kind_display_name("radio-group"), "ラジオ選択");
    let radio = sample_node(
        "radio-group",
        vec![
            ResolvedProp {
                name: "bind".to_string(),
                value: ResolvedPropValue::StateBind {
                    state_name: "choice".to_string(),
                    value: "A".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "choice".to_string(),
                },
            },
            ResolvedProp {
                name: "options".to_string(),
                value: ResolvedPropValue::StringList {
                    values: vec!["A".to_string(), "B".to_string()],
                },
                provenance: PropProvenance::Literal {
                    source: "(list \"A\" \"B\")".to_string(),
                },
            },
            ResolvedProp {
                name: "disabled".to_string(),
                value: ResolvedPropValue::Bool { value: true },
                provenance: PropProvenance::Literal {
                    source: "true".to_string(),
                },
            },
            ResolvedProp {
                name: "on-change".to_string(),
                value: ResolvedPropValue::Action {
                    name: "picked".to_string(),
                    args: Vec::new(),
                },
                provenance: PropProvenance::Literal {
                    source: "(call picked)".to_string(),
                },
            },
        ],
    );
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&radio, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        for forbidden in ["bind", "options", "disabled", "on-change"] {
            assert!(
                !names.contains(&forbidden.to_string()),
                "radio-group {cat:?} leaked {forbidden}"
            );
        }
    }

    // 6. disclosure: visual/spatial ONLY — ZERO bind, label, disabled, on-change.
    assert_eq!(
        InspectorCategory::for_kind("disclosure"),
        &InspectorCategory::ALL
    );
    assert_eq!(node_kind_display_name("disclosure"), "開閉パネル");
    let disclosure = sample_node(
        "disclosure",
        vec![
            ResolvedProp {
                name: "bind".to_string(),
                value: ResolvedPropValue::StateBind {
                    state_name: "expanded".to_string(),
                    value: "false".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "expanded".to_string(),
                },
            },
            ResolvedProp {
                name: "label".to_string(),
                value: ResolvedPropValue::String {
                    value: "More".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"More\"".to_string(),
                },
            },
            ResolvedProp {
                name: "disabled".to_string(),
                value: ResolvedPropValue::Bool { value: false },
                provenance: PropProvenance::Literal {
                    source: "false".to_string(),
                },
            },
            ResolvedProp {
                name: "on-change".to_string(),
                value: ResolvedPropValue::Action {
                    name: "toggled".to_string(),
                    args: Vec::new(),
                },
                provenance: PropProvenance::Literal {
                    source: "(call toggled)".to_string(),
                },
            },
        ],
    );
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&disclosure, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        for forbidden in ["bind", "label", "disabled", "on-change"] {
            assert!(
                !names.contains(&forbidden.to_string()),
                "disclosure {cat:?} leaked {forbidden}"
            );
        }
    }

    // 7. All Phase 2 AI-handled props are strictly blocked from fallback slots on existing views too.
    let scroll_stack = sample_node(
        "vstack",
        vec![ResolvedProp {
            name: "on-refresh".to_string(),
            value: ResolvedPropValue::Action {
                name: "reload".to_string(),
                args: Vec::new(),
            },
            provenance: PropProvenance::Literal {
                source: "(call reload)".to_string(),
            },
        }],
    );
    for cat in InspectorCategory::ALL {
        assert!(
            !category_prop_slots(&scroll_stack, cat)
                .iter()
                .any(|s| s.name == "on-refresh")
        );
    }

    let constrained_tf = sample_node(
        "text-field",
        vec![
            ResolvedProp {
                name: "keyboard-type".to_string(),
                value: ResolvedPropValue::Keyword {
                    value: "email".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: ":email".to_string(),
                },
            },
            ResolvedProp {
                name: "max-length".to_string(),
                value: ResolvedPropValue::Number { value: 40.0 },
                provenance: PropProvenance::Literal {
                    source: "40".to_string(),
                },
            },
        ],
    );
    for cat in InspectorCategory::ALL {
        let names: Vec<String> = category_prop_slots(&constrained_tf, cat)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert!(!names.contains(&"keyboard-type".to_string()));
        assert!(!names.contains(&"max-length".to_string()));
    }

    // 8. `if` with :transition / :duration exposes zero slots, and transition labels are localized Japanese.
    let if_node = sample_node(
        "if",
        vec![
            ResolvedProp {
                name: "transition".to_string(),
                value: ResolvedPropValue::Keyword {
                    value: "slide-down".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: ":slide-down".to_string(),
                },
            },
            ResolvedProp {
                name: "duration".to_string(),
                value: ResolvedPropValue::Number { value: 250.0 },
                provenance: PropProvenance::Literal {
                    source: "250".to_string(),
                },
            },
        ],
    );
    assert!(InspectorCategory::for_kind("if").is_empty());
    for cat in InspectorCategory::ALL {
        assert!(category_prop_slots(&if_node, cat).is_empty());
    }
    assert_eq!(prop_display_title("if", "transition"), "切り替わり");
    assert_eq!(keyword_display_label("none"), "なし");
    assert_eq!(keyword_display_label("fade"), "フェード");
    assert_eq!(keyword_display_label("scale"), "拡大縮小");
    assert_eq!(keyword_display_label("slide-up"), "下から");
    assert_eq!(keyword_display_label("slide-down"), "上から");
    assert_eq!(keyword_display_label("slide-left"), "右から");
    assert_eq!(keyword_display_label("slide-right"), "左から");
}

#[test]
fn standalone_icon_inspector_tabs_and_slots() {
    assert_eq!(InspectorCategory::for_kind("icon"), &InspectorCategory::ALL);
    assert_eq!(node_kind_display_name("icon"), "アイコン");
    assert_eq!(
        default_prop_value("icon", "size", false),
        ResolvedPropValue::Number { value: 24.0 }
    );
    assert_eq!(prop_display_title("icon", "size"), "サイズ");
    assert_eq!(prop_display_title("icon", "color"), "色");
    let icon = sample_node("icon", Vec::new());
    let text_slots: Vec<String> = category_prop_slots(&icon, InspectorCategory::Text)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(text_slots, vec!["icon", "size"]);
    let app_slots: Vec<String> = category_prop_slots(&icon, InspectorCategory::Appearance)
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(app_slots.contains(&"color".to_string()));
    assert!(app_slots.contains(&"bg".to_string()));
    assert!(app_slots.contains(&"shadow".to_string()));
    assert!(node_supports_backdrop_blur("icon"));
    assert!(node_supports_individual_border("icon"));
    assert!(node_supports_individual_radius("icon"));
    assert!(node_supports_gradient_bg("icon"));
}

#[test]
fn phase_2a_inspector_metadata_shadow_spread_state_transition_text_transform_and_safe_area() {
    // Shadow spread
    assert!(STRUCTURED_SHADOW_PROPS.contains(&"shadow-spread"));
    assert_eq!(prop_display_title("box", "shadow-spread"), "影の広がり");
    assert_eq!(clamp_prop_numeric_value("shadow-spread", -15.4), -15.0);
    assert_eq!(clamp_prop_numeric_value("shadow-spread", 250.0), 200.0);
    assert_eq!(slider_range("shadow-spread"), (-40.0, 40.0));
    assert_eq!(
        InspectorCategory::for_prop("box", "shadow-spread"),
        InspectorCategory::Appearance
    );

    // State transition props
    assert_eq!(
        InspectorCategory::for_prop("box", "transition-duration"),
        InspectorCategory::Motion
    );
    assert_eq!(
        InspectorCategory::for_prop("box", "transition-easing"),
        InspectorCategory::Motion
    );
    assert_eq!(
        prop_display_title("box", "transition-duration"),
        "状態切替時間"
    );
    assert_eq!(
        prop_display_title("box", "transition-easing"),
        "状態切替の緩急"
    );
    assert_eq!(clamp_prop_numeric_value("transition-duration", -10.0), 0.0);
    assert_eq!(
        clamp_prop_numeric_value("transition-duration", 320.4),
        320.0
    );
    let plain = sample_node("box", Vec::new());
    let client = StudioClientState::new(String::new(), true);
    assert!(!motion_editor::node_shows_state_transition_editor(
        &plain, &client
    ));
    let mut with_state = plain.clone();
    with_state.states.push(refinel_core::RenderNodeState {
        name: "active".to_string(),
        active: false,
        condition_source: "active".to_string(),
        props: Vec::new(),
    });
    assert!(motion_editor::node_shows_state_transition_editor(
        &with_state,
        &client
    ));

    // Text transform
    assert_eq!(
        InspectorCategory::for_prop("text", "text-transform"),
        InspectorCategory::Text
    );
    assert_eq!(
        prop_display_title("text", "text-transform"),
        "大文字・小文字"
    );
    assert_eq!(keyword_display_label("uppercase"), "大文字");
    assert_eq!(keyword_display_label("lowercase"), "小文字");
    assert_eq!(keyword_display_label("capitalize"), "先頭大文字");

    // Ignores safe area (root container only)
    assert_eq!(
        InspectorCategory::for_prop("vstack", "ignores-safe-area"),
        InspectorCategory::Layout
    );
    assert_eq!(
        prop_display_title("vstack", "ignores-safe-area"),
        "セーフエリアを無視"
    );
    assert_eq!(keyword_display_label("all"), "すべて");
    let root_slots: Vec<String> =
        category_prop_slots_for_node(&plain, InspectorCategory::Layout, true)
            .into_iter()
            .map(|s| s.name)
            .collect();
    let child_slots: Vec<String> =
        category_prop_slots_for_node(&plain, InspectorCategory::Layout, false)
            .into_iter()
            .map(|s| s.name)
            .collect();
    assert!(root_slots.contains(&"ignores-safe-area".to_string()));
    assert!(!child_slots.contains(&"ignores-safe-area".to_string()));

    // Grid / Sheet / Dialog parity flags
    for kind in ["grid", "sheet", "dialog"] {
        assert!(node_supports_gradient_bg(kind), "{kind} gradient");
        assert!(node_supports_backdrop_blur(kind), "{kind} backdrop blur");
        assert!(node_supports_individual_border(kind), "{kind} border");
        assert!(node_supports_individual_radius(kind), "{kind} radius");
    }

    // Contextual keyword labels for ignores-safe-area and text-transform
    assert_eq!(
        prop_keyword_display_label("ignores-safe-area", "none"),
        "なし"
    );
    assert_eq!(
        prop_keyword_display_label("ignores-safe-area", "all"),
        "すべて"
    );
    assert_eq!(prop_keyword_display_label("ignores-safe-area", "top"), "上");
    assert_eq!(
        prop_keyword_display_label("ignores-safe-area", "bottom"),
        "下"
    );
    assert_eq!(
        prop_keyword_display_label("ignores-safe-area", "horizontal"),
        "左右"
    );
    assert_eq!(
        prop_keyword_display_label("ignores-safe-area", "vertical"),
        "上下"
    );
    assert_eq!(
        prop_keyword_display_label("text-transform", "none"),
        "そのまま"
    );
    assert_eq!(prop_keyword_display_label("align", "top"), "上揃え");

    // Controls without schema `text-transform` must not expose it in the inspector
    for kind in ["toggle", "checkbox", "stepper", "disclosure"] {
        let ctrl = RenderNode {
            kind: kind.to_string(),
            ..plain.clone()
        };
        let slots: Vec<String> =
            category_prop_slots_for_node(&ctrl, InspectorCategory::Text, false)
                .into_iter()
                .map(|s| s.name)
                .collect();
        assert!(
            !slots.contains(&"text-transform".to_string()),
            "{kind} must not expose text-transform"
        );
    }
    assert!(crate::canvas_view::supports_run_mode_gestures("grid"));
}
