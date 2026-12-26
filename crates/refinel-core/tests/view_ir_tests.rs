use refinel_core::ast::ViewKind;
use refinel_core::parse_app;
use refinel_core::schema::allowed_props_for_view;
use refinel_core::view_ir::{CommonStyle, DefaultPadding, NormalizedNode, component_handled_props};
use std::collections::BTreeSet;

#[test]
fn view_ir_covers_every_schema_prop_for_all_view_kinds() {
    let common: BTreeSet<&str> = CommonStyle::HANDLED_PROPS.iter().copied().collect();
    for kind in ViewKind::ALL {
        let allowed: BTreeSet<&str> = allowed_props_for_view(kind).iter().copied().collect();
        let component: BTreeSet<&str> = component_handled_props(kind).iter().copied().collect();

        let missing: Vec<&str> = allowed
            .iter()
            .copied()
            .filter(|prop| !common.contains(prop) && !component.contains(prop))
            .collect();
        assert!(
            missing.is_empty(),
            "ViewKind::{kind:?} schema props missing from view_ir: {missing:?}"
        );

        let extra: Vec<&str> = component
            .iter()
            .copied()
            .filter(|prop| !allowed.contains(prop))
            .collect();
        assert!(
            extra.is_empty(),
            "ViewKind::{kind:?} view_ir lists props not allowed by schema: {extra:?}"
        );
    }
}

#[test]
fn normalized_button_resolves_canonical_defaults() {
    let src = r#"(app BtnApp
      (screen Home
        (action noop [] (do))
        (view
          (vstack :id "root"
            (button :id "text_btn" :label "Save" :on-tap (call noop))
            (button :id "icon_btn" :label "" :icon :icon/plus :on-tap (call noop))
            (button :id "sized_icon_btn" :label "" :icon :icon/plus :width 40 :height 40 :on-tap (call noop))))))"#;
    let app = parse_app(src).expect("parse BtnApp");
    let root = NormalizedNode::from_view_node(&app.screens[0].view, true);
    let refinel_core::view_ir::ViewIrKind::VStack(stack) = root.kind else {
        panic!("expected VStack");
    };
    assert_eq!(
        stack.children[0].style.default_padding,
        DefaultPadding::Symmetric {
            horizontal: 16.0,
            vertical: 10.0
        }
    );
    assert_eq!(
        stack.children[0]
            .style
            .default_padding
            .to_swift_default()
            .as_deref(),
        Some("EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16)")
    );
    assert_eq!(
        stack.children[0]
            .style
            .default_padding
            .to_compose_default()
            .as_deref(),
        Some("horizontal = 16.dp, vertical = 10.dp")
    );
    assert_eq!(
        stack.children[1].style.default_padding,
        DefaultPadding::Uniform(10.0)
    );
    assert_eq!(
        stack.children[2].style.default_padding,
        DefaultPadding::None
    );
}

#[test]
fn normalized_screen_owns_child_items_overlays_and_placement() {
    use refinel_core::view_ir::{NormalizedScreen, Placement, ScrollEnv, StackAxis, ViewIrKind};
    let src = r#"(app OwnershipApp
      (state sel :string "a")
      (state tab :string "t1")
      (state open :bool false)
      (state sheet :bool false)
      (state dialog :bool false)
      (screen Home
        (view
          (vstack :id "root"
            (text :id "rich" :value "Hello "
              (span :id "s1" :value "A")
              (span :id "s2" :value "B" :weight :bold))
            (select :id "pick" :bind sel
              (option :id "o1" :value "a" :label "A")
              (option :id "o2" :value "b" :label "B"))
            (tabs :id "nav" :bind tab
              (tab :id "t1" :value "t1" :label "One" (text :id "tb1" :value "Body"))
              (tab :id "t2" :value "t2" :label "Two" (text :id "tb2" :value "Body")))
            (disclosure :id "disc" :bind open :label "More"
              (disclosure-header :id "hdr" :gap 4 (text :id "hl" :value "Header"))
              (text :id "body" :value "Body"))
            (alert :id "al" :bind open :title "Alert")
            (sheet :id "sh" :bind sheet (text :id "sh_txt" :value "Sheet"))
            (dialog :id "dl" :bind dialog (text :id "dl_txt" :value "Dialog"))))))"#;
    let app = parse_app(src).expect("parse OwnershipApp");
    let screen = &app.screens[0];
    let normalized = NormalizedScreen::from_screen(screen);
    assert_eq!(normalized.root.placement, Placement::Root);
    assert_eq!(normalized.root.scroll_env, ScrollEnv::default());
    assert_eq!(normalized.root.hoisted_alerts.len(), 1);
    assert_eq!(
        normalized.root.hoisted_alerts[0].placement,
        Placement::OverlayChild
    );
    assert_eq!(normalized.sheets.len(), 1);
    assert_eq!(normalized.sheets[0].placement, Placement::OverlayChild);
    assert_eq!(normalized.dialogs.len(), 1);
    assert_eq!(normalized.dialogs[0].placement, Placement::OverlayChild);

    let ViewIrKind::VStack(stack) = &normalized.root.kind else {
        panic!("expected VStack root");
    };
    // Sheet and dialog children are hoisted out of flow children; alert likewise.
    assert_eq!(stack.children.len(), 4);
    assert!(stack.children.iter().all(|child| matches!(
        child.placement,
        Placement::StackItem {
            axis: StackAxis::Vertical,
            parent_uses_flex: false
        }
    )));

    let ViewIrKind::Text(text) = &stack.children[0].kind else {
        panic!("expected Text");
    };
    assert_eq!(text.spans.len(), 2);
    for span in &text.spans {
        assert_eq!(span.placement, Placement::InlineSpan);
        assert!(matches!(span.raw_kind, ViewKind::Span));
    }

    let ViewIrKind::Select(select) = &stack.children[1].kind else {
        panic!("expected Select");
    };
    assert_eq!(select.option_items.len(), 2);
    assert_eq!(select.option_items[0].id, "o1");
    assert!(matches!(select.option_items[0].raw_kind, ViewKind::Option));

    let ViewIrKind::Tabs(tabs) = &stack.children[2].kind else {
        panic!("expected Tabs");
    };
    assert_eq!(tabs.tab_items.len(), 2);
    assert_eq!(tabs.tab_items[0].id, "t1");
    assert!(matches!(tabs.tab_items[0].raw_kind, ViewKind::Tab));

    let ViewIrKind::Disclosure(disc) = &stack.children[3].kind else {
        panic!("expected Disclosure");
    };
    let header = disc
        .header
        .as_deref()
        .expect("header owned by DisclosureIr");
    assert_eq!(header.id, "hdr");
    assert_eq!(header.placement, Placement::OverlayChild);
    assert!(matches!(header.raw_kind, ViewKind::DisclosureHeader));
}

#[test]
fn normalized_placement_tracks_ancestor_scroll_and_lazy_items() {
    use refinel_core::view_ir::{NormalizedScreen, Placement, ScrollEnv, StackAxis, ViewIrKind};
    let src = r#"(app ScrollPlacement
      (state items (list :string) ["a" "b"])
      (screen Home
        (view
          (vstack :id "root"
            (vstack :id "lazy" :scroll :vertical
              (for :id "loop" [item items]
                (text :id "row" :value item)))
            (vstack :id "nested_outer" :scroll :vertical
              (vstack :id "nested_inner" :scroll :vertical :height 80
                (text :id "nested_txt" :value "x")))))))"#;
    let app = parse_app(src).expect("parse ScrollPlacement");
    let normalized = NormalizedScreen::from_screen(&app.screens[0]);
    let ViewIrKind::VStack(root) = &normalized.root.kind else {
        panic!("expected root VStack");
    };
    assert_eq!(root.children.len(), 2);

    let lazy = &root.children[0];
    assert_eq!(lazy.scroll_env.lazy_axis, Some(StackAxis::Vertical));
    let ViewIrKind::VStack(lazy_stack) = &lazy.kind else {
        panic!("expected lazy VStack");
    };
    let loop_node = &lazy_stack.children[0];
    assert_eq!(
        loop_node.placement,
        Placement::LazyListItem {
            axis: StackAxis::Vertical
        }
    );
    assert!(loop_node.scroll_env.ancestor_scroll_v);
    let row = loop_node.children()[0];
    assert_eq!(
        row.placement,
        Placement::LazyListItem {
            axis: StackAxis::Vertical
        }
    );

    let nested_outer = &root.children[1];
    let ViewIrKind::VStack(outer_stack) = &nested_outer.kind else {
        panic!("expected nested outer VStack");
    };
    let inner = &outer_stack.children[0];
    assert_eq!(
        inner.placement,
        Placement::StackItem {
            axis: StackAxis::Vertical,
            parent_uses_flex: false
        }
    );
    assert_eq!(
        inner.scroll_env,
        ScrollEnv {
            ancestor_scroll_v: true,
            ancestor_scroll_h: false,
            lazy_axis: None,
        }
    );
}
