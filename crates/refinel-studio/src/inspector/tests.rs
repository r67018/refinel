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
        vec!["font", "weight", "size", "align", "wrap", "icon"]
    );

    let layout_slots = category_prop_slots(&node, InspectorCategory::Layout);
    assert_eq!(
        layout_slots
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["padding", "margin", "width", "height"]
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
    assert_eq!(btn_names, vec!["font", "weight", "size", "icon"]);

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
        vec!["placeholder", "font", "weight", "size", "align"]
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
    assert_eq!(align_axis_keyword(None, Some(AxisAlign::Center), None), "top");
    assert_eq!(
        align_axis_keyword(None, None, Some(AxisAlign::Center)),
        "leading"
    );
    assert_eq!(
        align_axis_keyword(Some("top"), Some(AxisAlign::Center), None),
        "top"
    );
    assert_eq!(
        align_axis_keyword(Some("top"), Some(AxisAlign::Center), Some(AxisAlign::Center)),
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
                },
                provenance: literal.clone(),
            },
        ],
    );
    let icon_text_slots: Vec<String> =
        category_prop_slots(&icon_text, InspectorCategory::Text)
            .into_iter()
            .map(|s| s.name)
            .collect();
    assert_eq!(
        icon_text_slots,
        vec!["value", "font", "weight", "size", "align", "wrap", "icon"]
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
        vec!["label", "font", "weight", "size", "icon"]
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
        vec!["gap", "padding", "margin", "align"]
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
    assert_eq!(LeftDrawerKind::parse("screens"), Some(LeftDrawerKind::Screens));
    assert_eq!(LeftDrawerKind::parse("components"), Some(LeftDrawerKind::Components));
    assert_eq!(LeftDrawerKind::parse("style"), Some(LeftDrawerKind::Styles));
    assert_eq!(LeftDrawerKind::parse("styles"), Some(LeftDrawerKind::Styles));
    assert_eq!(LeftDrawerKind::parse("theme"), Some(LeftDrawerKind::Theme));
    assert_eq!(LeftDrawerKind::parse("assets"), Some(LeftDrawerKind::Assets));
    assert_eq!(LeftDrawerKind::parse("スタイル"), Some(LeftDrawerKind::Styles));
    assert_eq!(LeftDrawerKind::parse("テーマ"), Some(LeftDrawerKind::Theme));
    assert_eq!(LeftDrawerKind::parse("アセット"), Some(LeftDrawerKind::Assets));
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
    assert_eq!(applied, 99.0, "internal time clamps below the 100% endpoint");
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
    let node = app.screens[0]
        .view
        .find_by_id("cta")
        .expect("button node");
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
    assert!(report.valid, "converted source valid: {:?}", report.diagnostics);
    assert!(updated.contains(":animate :custom"));
    assert!(updated.contains(":keyframes "));
    let app2 = refinel_core::parse_app(&updated).expect("reparse");
    let node2 = app2.screens[0]
        .view
        .find_by_id("cta")
        .expect("button node");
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
        tree: root_node,
        revision: 1,
        component_prop_links: Default::default(),
    });
    client.selected_node_id = Some("sample_box".to_string());
    let mut ui = InspectorUiState::default();
    ui.set_category(InspectorCategory::Motion);
    let specs = collect_inspector_input_specs(&client, &ui, true);
    let find = |key: &str| specs.iter().find(|s| s.key == key).cloned();
    assert_eq!(find("num:sample_box:duration").expect("duration").initial_value, "800");
    assert_eq!(find("num:sample_box:delay").expect("delay").initial_value, "");
    assert_eq!(find("kf:sample_box:0:opacity").expect("opacity0").initial_value, "0");
    assert_eq!(find("kf:sample_box:0:y").expect("y0").initial_value, "12");
    assert!(find("kf:sample_box:0:time").is_none());

    ui.set_selected_keyframe("sample_box", 1);
    let specs = collect_inspector_input_specs(&client, &ui, true);
    let find = |key: &str| specs.iter().find(|s| s.key == key).cloned();
    assert_eq!(find("kf:sample_box:1:time").expect("time1").initial_value, "50");
    assert_eq!(find("kf:sample_box:1:opacity").expect("opacity1").initial_value, "100");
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
    assert!(specs.iter().any(|s| {
        s.key == "num:sub1:size" && s.initial_value == "12"
    }));
    assert!(specs.iter().any(|s| {
        s.key == "font_custom:sub1:font" && s.initial_value == "Georgia"
    }));
    assert!(!specs.iter().any(|s| s.key.contains("@style/")));

    // Left Styles drawer exposes the selected shared style's inputs alongside the selected element.
    client.left_drawer = LeftDrawerKind::Styles;
    ui.selected_style = Some("subtitle".to_string());
    let specs = collect_inspector_input_specs(&client, &ui, true);
    assert!(specs.iter().any(|s| {
        s.key == "num:@style/subtitle:size" && s.initial_value == "12"
    }));
    assert!(specs.iter().any(|s| {
        s.key == "font_custom:@style/subtitle:font" && s.initial_value == "Georgia"
    }));
    assert!(specs.iter().any(|s| s.key == "num:sub1:size"));

    // Left Theme drawer exposes explicit Light / Dark color inputs for the active mode only.
    client.left_drawer = LeftDrawerKind::Theme;
    ui.theme_color_is_dark = Some(false);
    ui.expand_color_picker("tok_color:theme:light:ink");
    let specs = collect_inspector_input_specs(&client, &ui, true);
    assert!(specs.iter().any(|s| {
        s.key == "hex:tok_color:theme:light:ink" && s.initial_value == "#0F172A"
    }));
    assert!(
        !specs
            .iter()
            .any(|s| s.key == "hex:tok_color:theme:dark:ink")
    );
    ui.theme_color_is_dark = Some(true);
    ui.expand_color_picker("tok_color:theme:dark:ink");
    let specs = collect_inspector_input_specs(&client, &ui, true);
    assert!(specs.iter().any(|s| {
        s.key == "hex:tok_color:theme:dark:ink" && s.initial_value == "#F8FAFC"
    }));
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
        motion_trigger_event_selection_ops(
            "card",
            Some("tap"),
            Some("reset_btn"),
            &sources,
            true,
        ),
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
    assert_eq!(localize_node_state_label("selected", UiLocale::En), "Selected");
    assert_eq!(localize_node_state_label("pinned", UiLocale::En), "Pinned");
    assert_eq!(
        localize_node_state_label("out-of-stock", UiLocale::En),
        "Out of stock"
    );
    assert_eq!(display_node_state_label("out-of-stock"), "out-of-stock");

    assert!(should_use_state_segment_bar(&["通常", "点灯"], 312.0));
    assert!(should_use_state_segment_bar(&["通常", "オン", "オフ"], 312.0));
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
        &["通常", "very-long-component-state-name", "another-long-state"],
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
        base_edit.props.iter().find(|p| p.name == "label").map(|p| &p.value),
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
        on_edit.props.iter().find(|p| p.name == "radius").map(|p| &p.value),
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
    assert!(specs_before
        .iter()
        .any(|s| s.key == "str:@state/toggle_btn/selected:label"));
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
    assert!(!groups_after
        .iter()
        .flat_map(|(_, props)| props.iter().copied())
        .any(|p| p == "radius"));

    let specs_after = collect_inspector_input_specs(&client, &ui, false);
    assert!(specs_after
        .iter()
        .any(|s| s.key == "num:@state/toggle_btn/selected:radius"));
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
    let groups = available_state_override_groups(&btn, &empty, &armed, "btn", "hovered", false, false);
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
    assert_eq!(ViewportCondition::below(600.0).representative_viewport_width(), 390.0);
    assert_eq!(ViewportCondition::between(600.0, 960.0).representative_viewport_width(), 780.0);
    assert_eq!(ViewportCondition::at_least(960.0).representative_viewport_width(), 1040.0);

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
    assert!(specs.iter().any(|s| s.key == "num:cards:column-gap" && s.initial_value == "16"));
    assert!(specs.iter().any(|s| s.key == "num:cards:row-gap" && s.initial_value == "12"));
    assert!(specs.iter().any(|s| s.key == "num:cards:max-width" && s.initial_value == "720"));
    assert!(specs.iter().any(|s| s.key == "num:cards:aspect-ratio" && s.initial_value == "16:9"));

    // Switching to the :compact responsive state tab emits the viewport breakpoint input spec
    // and allows adding max-width / column-gap / aspect-ratio overrides.
    ui.set_node_state("cards", Some("compact".to_string()));
    let state_specs = collect_inspector_input_specs(&client, &ui, false);
    assert!(state_specs.iter().any(|s| s.key == "state_vp:cards:compact:w" && s.initial_value == "600"));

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
    let addable: Vec<&str> = groups.iter().flat_map(|(_, ps)| ps.iter().copied()).collect();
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
