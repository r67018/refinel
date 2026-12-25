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
