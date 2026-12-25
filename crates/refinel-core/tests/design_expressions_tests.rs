use refinel_core::ast::{ViewKind, parse_app};
use refinel_core::runtime::{ResolvedIconShape, ResolvedPropValue, Runtime};
use refinel_core::schema::{
    DIALOG_PROPS, DISCLOSURE_HEADER_PROPS, GRID_PROPS, ICON_PROPS, IGNORES_SAFE_AREA_KEYWORDS,
    IMAGE_PROPS, LINK_PROPS, SHEET_PROPS, STYLEABLE_PROPS, TAB_PROPS, TEXT_PROPS,
    TEXT_TRANSFORM_KEYWORDS, allowed_props_for_view, apply_text_transform, view_kind_spec,
};
use refinel_core::{format_expanded_icon_path, resolve_icon_shapes, verify_source};
use serde_json::json;

#[test]
fn icon_view_node_verification_and_vector_shape_resolution() {
    // ViewKind metadata
    assert_eq!(ViewKind::from_tag("icon"), Some(ViewKind::Icon));
    assert_eq!(ViewKind::Icon.as_str(), "icon");
    assert!(ViewKind::ALL.contains(&ViewKind::Icon));
    let spec = view_kind_spec(ViewKind::Icon);
    assert_eq!(spec.tag, "icon");
    assert!(!spec.is_container);
    assert_eq!(allowed_props_for_view(ViewKind::Icon), ICON_PROPS);

    // Valid standalone icon node with styling and tap handler
    let valid_src = r##"(app IconApp
  (tokens
    (space :icon-lg 32)
    (color :accent :light "#2563EB" :dark "#60A5FA"))
  (screen Home
    (action ping [] (do))
    (view
      (vstack :id "root"
        (icon :id "heart" :icon :icon/heart :size :space/icon-lg :color :color/accent :bg "#F1F5F9"
              :padding 8 :radius 16 :shadow 20 :shadow-spread -2 :opacity 0.9
              :transition-duration 200 :transition-easing :ease-out
              :on-tap (call ping))))))
"##;
    let rep = verify_source(valid_src);
    assert!(rep.valid, "diagnostics: {:?}", rep.diagnostics);

    let app = parse_app(valid_src).expect("parse icon app");
    let rt = Runtime::new(app).expect("runtime icon app");
    let node = rt.find_rendered_node("heart").expect("heart icon node");
    let icon_prop = node.props.iter().find(|p| p.name == "icon").unwrap();
    match &icon_prop.value {
        ResolvedPropValue::Icon { name, shapes } => {
            assert_eq!(name, "heart");
            assert!(!shapes.is_empty(), "expected expanded vector shapes");
            for shape in shapes {
                assert!(!shape.d.is_empty());
                assert!(shape.d.starts_with('M'), "unexpected path: {}", shape.d);
                for tok in shape.d.split_whitespace() {
                    if tok.len() == 1 && tok.as_bytes()[0].is_ascii_alphabetic() {
                        assert!(
                            matches!(tok, "M" | "L" | "C" | "Z"),
                            "unexpected SVG command '{tok}' in '{}'",
                            shape.d
                        );
                    }
                }
            }
        }
        other => panic!("expected Icon, got {other:?}"),
    }

    // Alias resolves vector shapes as well
    let home_shapes = resolve_icon_shapes("home");
    assert_eq!(home_shapes, resolve_icon_shapes("house"));
    assert!(!home_shapes.is_empty());
    assert!(format_expanded_icon_path("M2 2h4v4H2z").starts_with("M 2 2 L 6 2 L 6 6 L 2 6 Z"));

    // Wire JSON backward compatibility (deserializing payload without shapes)
    let legacy: ResolvedPropValue =
        serde_json::from_value(json!({"type": "icon", "name": "star"})).unwrap();
    assert_eq!(
        legacy,
        ResolvedPropValue::Icon {
            name: "star".to_string(),
            shapes: Vec::new(),
        }
    );
    assert_eq!(
        serde_json::to_value(&legacy).unwrap(),
        json!({"type": "icon", "name": "star"})
    );

    // Wire JSON includes shapes when non-empty
    let with_shapes = ResolvedPropValue::Icon {
        name: "star".to_string(),
        shapes: vec![ResolvedIconShape {
            d: "M 0 0 L 1 1 Z".to_string(),
            filled: false,
        }],
    };
    assert_eq!(
        serde_json::to_value(&with_shapes).unwrap(),
        json!({
            "type": "icon",
            "name": "star",
            "shapes": [{"d": "M 0 0 L 1 1 Z", "filled": false}]
        })
    );

    // Invalid: missing required :icon
    let missing_icon = r#"(app BadIcon1
  (screen Home
    (view
      (vstack :id "root"
        (icon :id "i1" :size 24)))))
"#;
    let rep = verify_source(missing_icon);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "missing_required_prop")
    );

    // Invalid: non-positive :size
    let bad_size = r#"(app BadIcon2
  (screen Home
    (view
      (vstack :id "root"
        (icon :id "i1" :icon :icon/heart :size 0)))))
"#;
    let rep = verify_source(bad_size);
    assert!(!rep.valid);

    // Invalid: negative :size
    let neg_size = r#"(app BadIcon3
  (screen Home
    (view
      (vstack :id "root"
        (icon :id "i1" :icon :icon/heart :size -8)))))
"#;
    let rep = verify_source(neg_size);
    assert!(!rep.valid);

    // Invalid: icon cannot have children
    let with_child = r#"(app BadIcon4
  (screen Home
    (view
      (vstack :id "root"
        (icon :id "i1" :icon :icon/heart
          (text :id "t1" :value "nope"))))))
"#;
    let rep = verify_source(with_child);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "unexpected_children")
    );

    // Invalid: unknown icon name
    let unknown_icon = r#"(app BadIcon5
  (screen Home
    (view
      (vstack :id "root"
        (icon :id "i1" :icon :icon/does-not-exist-xyz)))))
"#;
    let rep = verify_source(unknown_icon);
    assert!(!rep.valid);
    assert!(rep.diagnostics.iter().any(|d| d.code == "unknown_icon"));
}

#[test]
fn shadow_spread_allows_negative_zero_positive_tokens_and_expressions() {
    assert!(STYLEABLE_PROPS.contains(&"shadow-spread"));
    for kind in ViewKind::ALL {
        let props = allowed_props_for_view(kind);
        assert_eq!(
            props.contains(&"shadow-blur"),
            props.contains(&"shadow-spread"),
            "view '{}' shadow-blur/shadow-spread mismatch",
            kind.as_str()
        );
    }

    let valid_src = r##"(app SpreadApp
  (tokens
    (space :tight 2)
    (space :wide 6))
  (styles
    (style :elevated :shadow 24 :shadow-blur 16 :shadow-spread -4)
    (style :tokenized :shadow 12 :shadow-spread :space/wide))
  (screen Home
    (state spread :float -2.5)
    (view
      (vstack :id "root"
        (box :id "b_style" :style :style/elevated)
        (box :id "b_neg" :shadow-spread -4)
        (box :id "b_tok" :shadow-spread :space/tight)
        (box :id "b_zero" :shadow-spread 0)
        (box :id "b_pos" :shadow-spread 8.5)
        (box :id "b_expr" :shadow-spread spread)))))
"##;
    let rep = verify_source(valid_src);
    assert!(rep.valid, "diagnostics: {:?}", rep.diagnostics);

    // Invalid: wrong token category in node and style
    let bad_node_tok = r##"(app BadSpread1
  (tokens
    (radius :md 8))
  (screen Home
    (view
      (box :id "root" :shadow-spread :radius/md))))
"##;
    let rep = verify_source(bad_node_tok);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "token_category_mismatch")
    );

    let bad_style_str = r##"(app BadSpread2
  (styles
    (style :s :shadow-spread "4px"))
  (screen Home
    (view
      (box :id "root" :style :style/s))))
"##;
    let rep = verify_source(bad_style_str);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "invalid_style_value")
    );

    let bad_expr = r##"(app BadSpread3
  (screen Home
    (view
      (box :id "root" :shadow-spread "bad"))))
"##;
    let rep = verify_source(bad_expr);
    assert!(!rep.valid);
}

#[test]
fn transition_duration_and_easing_for_when_state_changes() {
    assert!(STYLEABLE_PROPS.contains(&"transition-duration"));
    assert!(STYLEABLE_PROPS.contains(&"transition-easing"));

    let valid_src = r##"(app TransitionApp
  (styles
    (style :smooth :transition-duration 220 :transition-easing :ease-in-out))
  (screen Home
    (state active :bool false)
    (state dur :int 180)
    (view
      (vstack :id "root"
        (box :id "b1" :style :style/smooth :bg "#FFFFFF"
             (when :active active :bg "#2563EB" :transition-duration 0 :transition-easing "cubic-bezier(0.34, 1.56, 0.64, 1)"))
        (box :id "b2" :transition-duration dur :transition-easing :spring)
        (box :id "b3" :transition-duration 150 :transition-easing :linear)
        (box :id "b4" :transition-duration 150 :transition-easing :ease-in)
        (box :id "b5" :transition-duration 150 :transition-easing :ease-out)))))
"##;
    let rep = verify_source(valid_src);
    assert!(rep.valid, "diagnostics: {:?}", rep.diagnostics);

    let app = parse_app(valid_src).expect("parse transition app");
    let rt = Runtime::new(app).expect("runtime transition app");
    let b1 = rt.find_rendered_node("b1").expect("b1");
    assert_eq!(
        b1.props
            .iter()
            .find(|p| p.name == "transition-duration")
            .unwrap()
            .value,
        ResolvedPropValue::Number { value: 220.0 }
    );
    assert_eq!(
        b1.props
            .iter()
            .find(|p| p.name == "transition-easing")
            .unwrap()
            .value,
        ResolvedPropValue::Keyword {
            value: "ease-in-out".to_string()
        }
    );

    // Invalid: negative transition-duration
    let neg_dur = r#"(app BadTrans1
  (screen Home
    (view
      (box :id "root" :transition-duration -10))))
"#;
    let rep = verify_source(neg_dur);
    assert!(!rep.valid);

    // Invalid: negative transition-duration in style
    let neg_style_dur = r#"(app BadTrans2
  (styles
    (style :s :transition-duration -1))
  (screen Home
    (view
      (box :id "root" :style :style/s))))
"#;
    let rep = verify_source(neg_style_dur);
    assert!(!rep.valid);

    // Invalid: unknown easing keyword
    let bad_easing = r#"(app BadTrans3
  (screen Home
    (view
      (box :id "root" :transition-easing :bounce-fast))))
"#;
    let rep = verify_source(bad_easing);
    assert!(!rep.valid);

    // Invalid: malformed cubic-bezier string in style
    let bad_curve = r#"(app BadTrans4
  (styles
    (style :s :transition-easing "1.5 0 0 1"))
  (screen Home
    (view
      (box :id "root" :style :style/s))))
"#;
    let rep = verify_source(bad_curve);
    assert!(!rep.valid);
}

#[test]
fn two_branch_if_transition_is_allowed() {
    let valid_two_branch = r#"(app TwoBranchIf
  (screen Home
    (state show :bool true)
    (view
      (vstack :id "root"
        (if :id "swap" :transition :fade :duration 250 show
          (text :id "then_t" :value "Yes")
          (text :id "else_t" :value "No"))))))
"#;
    let rep = verify_source(valid_two_branch);
    assert!(rep.valid, "diagnostics: {:?}", rep.diagnostics);

    // Single-branch still works
    let valid_one_branch = r#"(app OneBranchIf
  (screen Home
    (state show :bool true)
    (view
      (vstack :id "root"
        (if :id "single" :transition :slide-up show
          (text :id "only_t" :value "Only"))))))
"#;
    assert!(verify_source(valid_one_branch).valid);

    // Invalid: screen root if with :transition is still rejected
    let root_if = r#"(app RootIf
  (screen Home
    (state show :bool true)
    (view
      (if :id "root_swap" :transition :fade show
        (text :id "a" :value "A")
        (text :id "b" :value "B")))))
"#;
    let rep = verify_source(root_if);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "invalid_if_transition_parent")
    );

    // Invalid: :duration without active :transition
    let dur_without_trans = r#"(app DurOnlyIf
  (screen Home
    (state show :bool true)
    (view
      (vstack :id "root"
        (if :id "swap" :duration 200 show
          (text :id "a" :value "A")
          (text :id "b" :value "B"))))))
"#;
    let rep = verify_source(dur_without_trans);
    assert!(!rep.valid);
}

#[test]
fn text_transform_schema_verification_and_helper() {
    assert_eq!(
        TEXT_TRANSFORM_KEYWORDS,
        &["none", "uppercase", "lowercase", "capitalize"]
    );
    assert!(STYLEABLE_PROPS.contains(&"text-transform"));
    for table in [TEXT_PROPS, LINK_PROPS, TAB_PROPS, DISCLOSURE_HEADER_PROPS] {
        assert!(table.contains(&"text-transform"));
    }

    assert_eq!(apply_text_transform("Hello World", "none"), "Hello World");
    assert_eq!(apply_text_transform("Hello World", ":none"), "Hello World");
    assert_eq!(
        apply_text_transform("Hello World", "uppercase"),
        "HELLO WORLD"
    );
    assert_eq!(
        apply_text_transform("Hello World", ":LOWERCASE"),
        "hello world"
    );
    assert_eq!(
        apply_text_transform("hello world", "capitalize"),
        "Hello World"
    );
    assert_eq!(
        apply_text_transform("foo-bar_baz", ":capitalize"),
        "Foo-Bar_Baz"
    );
    assert_eq!(
        apply_text_transform("don't stop", "capitalize"),
        "Don't Stop"
    );
    assert_eq!(
        apply_text_transform("hELLO wORLD", "capitalize"),
        "HELLO WORLD"
    );
    assert_eq!(
        apply_text_transform("日本語テスト hello", "capitalize"),
        "日本語テスト Hello"
    );
    assert_eq!(
        apply_text_transform("unchanged", "unknown-mode"),
        "unchanged"
    );

    let valid_src = r#"(app TextTransformApp
  (styles
    (style :caps :text-transform :uppercase))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "t1" :value "hello" :text-transform :capitalize)
        (text :id "t2" :style :style/caps :value "badge")
        (button :id "b1" :label "submit" :text-transform :uppercase)
        (link :id "l1" :url "https://example.com" :label "docs" :text-transform :lowercase)
        (text :id "t3" :text-transform :none
          (span :id "s1" :value "inner" :text-transform :uppercase))))))
"#;
    let rep = verify_source(valid_src);
    assert!(rep.valid, "diagnostics: {:?}", rep.diagnostics);

    // Invalid keyword on node and style
    let bad_node = r#"(app BadTT1
  (screen Home
    (view
      (text :id "root" :value "hi" :text-transform :titlecase))))
"#;
    assert!(!verify_source(bad_node).valid);

    let bad_style = r#"(app BadTT2
  (styles
    (style :s :text-transform :small-caps))
  (screen Home
    (view
      (text :id "root" :value "hi" :style :style/s))))
"#;
    assert!(!verify_source(bad_style).valid);
}

#[test]
fn ignores_safe_area_only_allowed_on_screen_root() {
    assert_eq!(
        IGNORES_SAFE_AREA_KEYWORDS,
        &["all", "none", "top", "bottom", "horizontal", "vertical"]
    );
    assert!(!STYLEABLE_PROPS.contains(&"ignores-safe-area"));

    for kw in ["all", "none", "top", "bottom", "horizontal", "vertical"] {
        let src = format!(
            "(app SafeKw\n  (screen Home\n    (view\n      (vstack :id \"root\" :ignores-safe-area :{kw}\n        (text :id \"t\" :value \"hi\")))))\n"
        );
        let rep = verify_source(&src);
        assert!(rep.valid, "keyword :{kw} failed: {:?}", rep.diagnostics);
    }
    for b in ["true", "false"] {
        let src = format!(
            "(app SafeBool\n  (screen Home\n    (view\n      (zstack :id \"root\" :ignores-safe-area {b}))))\n"
        );
        let rep = verify_source(&src);
        assert!(rep.valid, "bool {b} failed: {:?}", rep.diagnostics);
    }

    // Invalid: non-root node with :ignores-safe-area
    let non_root = r#"(app BadSafe1
  (screen Home
    (view
      (vstack :id "root"
        (box :id "child" :ignores-safe-area :top)))))
"#;
    let rep = verify_source(non_root);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "invalid_ignores_safe_area_placement"),
        "diagnostics: {:?}",
        rep.diagnostics
    );

    // Invalid: non-root node inside (when ...)
    let non_root_when = r#"(app BadSafe2
  (screen Home
    (state flag :bool true)
    (view
      (vstack :id "root"
        (box :id "child"
          (when :on flag :ignores-safe-area true))))))
"#;
    let rep = verify_source(non_root_when);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "invalid_ignores_safe_area_placement"),
        "diagnostics: {:?}",
        rep.diagnostics
    );

    // Invalid value
    let bad_val = r#"(app BadSafe3
  (screen Home
    (view
      (vstack :id "root" :ignores-safe-area :left))))
"#;
    let rep = verify_source(bad_val);
    assert!(!rep.valid);

    // Invalid in style
    let in_style = r#"(app BadSafe4
  (styles
    (style :s :ignores-safe-area :all))
  (screen Home
    (view
      (vstack :id "root" :style :style/s))))
"#;
    let rep = verify_source(in_style);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "invalid_style_prop")
    );
}

#[test]
fn schema_consistency_for_grid_image_text_sheet_dialog_and_tap_triggers() {
    for prop in [
        "backdrop-blur",
        "blur",
        "border-top",
        "border-right",
        "border-bottom",
        "border-left",
        "radius-top",
        "radius-bottom",
        "radius-top-left",
        "radius-top-right",
        "radius-bottom-right",
        "radius-bottom-left",
        "opacity",
        "scale",
        "rotate",
        "on-long-press",
        "on-double-tap",
        "shadow-spread",
        "transition-duration",
        "transition-easing",
        "ignores-safe-area",
    ] {
        assert!(GRID_PROPS.contains(&prop), "GRID_PROPS missing '{prop}'");
    }

    assert!(IMAGE_PROPS.contains(&"on-tap"));
    assert!(TEXT_PROPS.contains(&"on-tap"));

    for prop in [
        "backdrop-blur",
        "opacity",
        "clip",
        "radius-top",
        "radius-bottom",
        "radius-top-left",
        "radius-top-right",
        "radius-bottom-right",
        "radius-bottom-left",
        "border",
        "border-top",
        "border-right",
        "border-bottom",
        "border-left",
        "border-color",
        "border-style",
        "shadow",
        "shadow-color",
        "shadow-x",
        "shadow-y",
        "shadow-blur",
        "shadow-spread",
        "max-height",
    ] {
        assert!(SHEET_PROPS.contains(&prop), "SHEET_PROPS missing '{prop}'");
        assert!(
            DIALOG_PROPS.contains(&prop),
            "DIALOG_PROPS missing '{prop}'"
        );
    }

    // :animate-on :tap/<id> allows text, image, and icon targets
    let src = r#"(app TapTriggerApp
  (screen Home
    (action noop [] (do))
    (view
      (vstack :id "root"
        (text :id "tap_text" :value "Tap" :on-tap (call noop))
        (image :id "tap_img" :src "hero.png" :on-tap (call noop))
        (icon :id "tap_icon" :icon :icon/star :on-tap (call noop))
        (box :id "fx1" :animate :pulse :animate-on :tap/tap_text)
        (box :id "fx2" :animate :pulse :animate-on :tap/tap_img)
        (box :id "fx3" :animate :pulse :animate-on :tap/tap_icon)))))
"#;
    let rep = verify_source(src);
    assert!(rep.valid, "diagnostics: {:?}", rep.diagnostics);

    // Invalid: :animate-on :tap/<divider-id> is still rejected
    let bad_tap = r#"(app BadTapTrigger
  (screen Home
    (view
      (vstack :id "root"
        (divider :id "div1")
        (box :id "fx" :animate :pulse :animate-on :tap/div1)))))
"#;
    let rep = verify_source(bad_tap);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "invalid_animation_trigger_source")
    );
}
