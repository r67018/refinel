use super::*;

#[test]
fn computes_vertical_and_horizontal_drop_targets() {
    let mut reg = NodeBoundsRegistry {
        paint_order: vec!["home".into(), "title".into(), "memo".into()],
        ..Default::default()
    };
    reg.nodes.insert(
        "home".into(),
        NodeGeometry {
            id: "home".into(),
            kind: "vstack".into(),
            parent_id: None,
            child_ids: vec!["title".into(), "memo".into()],
            bounds: Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0))),
            radius: 0.0,
            is_root: true,
            is_container: true,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );
    reg.nodes.insert(
        "title".into(),
        NodeGeometry {
            id: "title".into(),
            kind: "text".into(),
            parent_id: Some("home".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(300.0), px(100.0)), size(px(200.0), px(50.0))),
            radius: 0.0,
            is_root: false,
            is_container: false,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );
    reg.nodes.insert(
        "memo".into(),
        NodeGeometry {
            id: "memo".into(),
            kind: "text-field".into(),
            parent_id: Some("home".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(40.0), px(180.0)), size(px(720.0), px(44.0))),
            radius: 8.0,
            is_root: false,
            is_container: false,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );

    let above = reg
        .compute_drop_target("memo", point(px(350.0), px(110.0)))
        .expect("drop target");
    assert_eq!(above.target_parent_id, "home");
    assert_eq!(above.index, 0);
    assert!(above.horizontal);

    let below = reg
        .compute_drop_target("memo", point(px(350.0), px(160.0)))
        .expect("drop target");
    assert_eq!(below.index, 1);
}

#[test]
fn text_field_without_explicit_width_receives_nonzero_intrinsic_width() {
    let src = r##"(app TestApp
  (tokens
(color :bg :light "#FFFFFF" :dark "#0F172A")
(color :surface :light "#F1F5F9" :dark "#1E293B")
(color :text :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
(state memo :string "")
(state note :string "")
(action save [tag :string] (set! memo ""))
(view
  (vstack :id "home" :bg :color/bg
    (box :id "auto_card" :padding 12 :bg :color/surface
      (text-field :id "auto_input" :placeholder "メモを入力" :bind memo :on-submit (call save "ok") :color :color/text))
    (text-field :id "fixed_input" :placeholder "固定幅" :bind note :width 140 :color :color/text)))))"##;

    let app = refinel_core::parse_app(src).expect("parse");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    let client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    let theme = ResolvedTheme::for_dark(true);
    let fonts = FontCatalog::from_names(Vec::new());

    let mut specs = Vec::new();
    collect_text_field_specs(
        &snap.tree,
        "variant:v1",
        &client,
        &theme,
        &fonts,
        false,
        &mut specs,
    );
    assert_eq!(specs.len(), 2);

    let auto_spec = specs
        .iter()
        .find(|s| s.key == "tf:variant:v1:auto_input")
        .expect("auto_input spec");
    assert_eq!(
        auto_spec.on_submit,
        Some((
            "save".to_string(),
            vec![RuntimeValue::Str("ok".to_string())]
        ))
    );
    let auto_w = auto_spec
        .style
        .intrinsic_content_width
        .expect("auto-width text-field must have non-zero intrinsic content width");
    assert!(
        auto_w >= 140.0,
        "expected >= 140px content width so Japanese placeholder never collapses, got {auto_w}"
    );

    let fixed_spec = specs
        .iter()
        .find(|s| s.key == "tf:variant:v1:fixed_input")
        .expect("fixed_input spec");
    assert_eq!(fixed_spec.on_submit, None);
    assert_eq!(
        fixed_spec.style.intrinsic_content_width, None,
        "explicit :width text-field should defer strictly to its fixed width"
    );
}

#[test]
fn default_text_field_content_width_respects_floor_and_ceiling() {
    let empty = default_text_field_content_width("", 16.0, 12.0);
    assert!((170.0..=180.0).contains(&empty), "empty={empty}");

    let jp = default_text_field_content_width("メモを入力", 16.0, 12.0);
    assert!((170.0..=240.0).contains(&jp), "jp={jp}");

    let very_long = default_text_field_content_width(
        "これは非常に長いプレースホルダ文字列テストです",
        16.0,
        12.0,
    );
    assert!(
        very_long <= MAX_DEFAULT_TEXT_FIELD_WIDTH - 24.0 + 0.5,
        "very_long={very_long}"
    );
}

#[test]
fn flattens_nested_for_and_if_transparent_children_and_extracts_action_args() {
    let src = r##"(app NestedListApp
  (record Row
(id :int)
(active :bool)
(tags (list :string)))
  (screen Home
(state show_list :bool true)
(state rows (list Row)
  [(Row :id 1 :active true :tags ["a" "b"])
   (Row :id 2 :active false :tags ["c"])])
(state empty_rows (list Row) [])
(action pick [id :int] (do (set! show_list show_list)))
(action reset [] (do (set! show_list true)))
(view
  (vstack :id "home"
    (button :id "reset_btn" :label "Reset" :on-tap (call reset))
    (if :id "list_switch" show_list
      (for :id "row_loop" [row rows] :key (. row id)
        (if :id "row_cond" (. row active)
          (for :id "tag_loop" [tag (. row tags)] :key tag
            (button :id "tag_btn" :label tag :on-tap (call pick (. row id))))
          (text :id "inactive_lbl" :value "off")))
      (text :id "hidden_lbl" :value "hidden"))
    (for :id "empty_loop" [r empty_rows] :key (. r id)
      (text :id "never_shown" :value "none"))))))"##;

    let app = refinel_core::parse_app(src).expect("parse");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();

    let visible = flatten_transparent_children(&snap.tree.children);
    let visible_ids: Vec<&str> = visible.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        visible_ids,
        vec!["reset_btn", "tag_btn#1#a", "tag_btn#1#b", "inactive_lbl#2"]
    );

    // No-arg action
    let reset_prop = visible[0]
        .props
        .iter()
        .find(|p| p.name == "on-tap")
        .expect("reset on-tap");
    assert_eq!(
        action_val(Some(&reset_prop.value)),
        Some(("reset", &[][..]))
    );

    // Action with resolved item field argument
    let tag_a_prop = visible[1]
        .props
        .iter()
        .find(|p| p.name == "on-tap")
        .expect("tag_a on-tap");
    let (act_name, act_args) = action_val(Some(&tag_a_prop.value)).expect("action_val");
    assert_eq!(act_name, "pick");
    assert_eq!(act_args, &[RuntimeValue::Int(1)]);

    // Non-action values return None
    assert_eq!(
        action_val(Some(&ResolvedPropValue::String {
            value: "hello".to_string()
        })),
        None
    );
}

#[test]
fn hit_test_deepest_respects_canvas_bounds_when_scrolled() {
    let mut reg = NodeBoundsRegistry {
        canvas_bounds: Some(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(400.0), px(300.0)),
        )),
        paint_order: vec!["row#1".into()],
        ..Default::default()
    };
    reg.nodes.insert(
        "row#1".into(),
        NodeGeometry {
            id: "row#1".into(),
            kind: "hstack".into(),
            parent_id: Some("home".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(20.0), px(250.0)), size(px(360.0), px(100.0))),
            radius: 8.0,
            is_root: false,
            is_container: true,
            is_hstack: true,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );

    assert!(reg.hit_test_deepest(point(px(100.0), px(280.0))).is_some());
    // Below canvas viewport (clipped portion of scrolled node) must not hit-test.
    assert!(reg.hit_test_deepest(point(px(100.0), px(330.0))).is_none());
}

#[test]
fn selection_outline_rect_outsets_children_concentrically_and_insets_root() {
    let canvas_b = Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)));
    let btn = NodeGeometry {
        id: "add_btn".into(),
        kind: "button".into(),
        parent_id: Some("home".into()),
        child_ids: Vec::new(),
        bounds: Bounds::new(point(px(100.0), px(120.0)), size(px(84.0), px(38.0))),
        radius: 10.0,
        is_root: false,
        is_container: false,
        is_hstack: false,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
    };
    let (btn_rect, btn_r) = selection_outline_rect(&btn, canvas_b);
    assert!((f32::from(btn_rect.origin.x) - 96.5).abs() < 1e-3);
    assert!((f32::from(btn_rect.origin.y) - 116.5).abs() < 1e-3);
    assert!((f32::from(btn_rect.size.width) - 91.0).abs() < 1e-3);
    assert!((f32::from(btn_rect.size.height) - 45.0).abs() < 1e-3);
    assert!((btn_r - 13.5).abs() < 1e-3);

    let root = NodeGeometry {
        id: "home".into(),
        kind: "vstack".into(),
        parent_id: None,
        child_ids: Vec::new(),
        bounds: canvas_b,
        radius: 0.0,
        is_root: true,
        is_container: true,
        is_hstack: false,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
    };
    let (root_rect, root_r) = selection_outline_rect(&root, canvas_b);
    assert!((f32::from(root_rect.origin.x) - 4.0).abs() < 1e-3);
    assert!((f32::from(root_rect.origin.y) - 4.0).abs() < 1e-3);
    assert!((f32::from(root_rect.size.width) - 792.0).abs() < 1e-3);
    assert!((f32::from(root_rect.size.height) - 592.0).abs() < 1e-3);
    assert!((root_r - 8.0).abs() < 1e-3);
}

#[test]
fn dashed_rounded_rect_produces_even_uniform_segments_within_bounds() {
    let b = Bounds::new(point(px(40.0), px(60.0)), size(px(120.0), px(48.0)));
    let segs = build_dashed_rounded_rect_segments(b, 12.0, 5.5, 4.0);
    assert!(segs.len() >= 4 && segs.len().is_multiple_of(2));

    let lengths: Vec<f32> = segs
        .iter()
        .map(|poly| {
            poly.windows(2)
                .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
                .sum()
        })
        .collect();
    let first_len = lengths[0];
    for (idx, len) in lengths.iter().enumerate() {
        assert!(
            (*len - first_len).abs() < 0.05,
            "dash {idx} length {len} deviated from {first_len}"
        );
    }
    for poly in &segs {
        for &(x, y) in poly {
            assert!((39.9..=160.1).contains(&x), "x={x} out of bounds");
            assert!((59.9..=108.1).contains(&y), "y={y} out of bounds");
        }
    }
}

#[test]
fn padding_handle_centers_in_right_padding_and_clears_content() {
    let canvas_b = Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)));
    let mut reg = NodeBoundsRegistry {
        canvas_bounds: Some(canvas_b),
        ..Default::default()
    };
    // Mirrors `logo_row` in `examples/tasks.rfl`: hstack with padding=8, gap=0
    let logo_row = NodeGeometry {
        id: "logo_row".into(),
        kind: "hstack".into(),
        parent_id: Some("home".into()),
        child_ids: vec!["logo_t".into(), "logo_a".into(), "logo_s2".into()],
        bounds: Bounds::new(point(px(100.0), px(80.0)), size(px(128.0), px(66.0))),
        radius: 0.0,
        is_root: false,
        is_container: true,
        is_hstack: true,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
    };
    let logo_t = NodeGeometry {
        id: "logo_t".into(),
        kind: "text".into(),
        parent_id: Some("logo_row".into()),
        child_ids: Vec::new(),
        bounds: Bounds::new(point(px(108.0), px(88.0)), size(px(25.0), px(50.0))),
        radius: 0.0,
        is_root: false,
        is_container: false,
        is_hstack: false,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
    };
    let logo_a = NodeGeometry {
        id: "logo_a".into(),
        kind: "text".into(),
        parent_id: Some("logo_row".into()),
        child_ids: Vec::new(),
        bounds: Bounds::new(point(px(133.0), px(88.0)), size(px(22.0), px(50.0))),
        radius: 0.0,
        is_root: false,
        is_container: false,
        is_hstack: false,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
    };
    let logo_s2 = NodeGeometry {
        id: "logo_s2".into(),
        kind: "text".into(),
        parent_id: Some("logo_row".into()),
        child_ids: Vec::new(),
        bounds: Bounds::new(point(px(198.0), px(88.0)), size(px(22.0), px(50.0))),
        radius: 0.0,
        is_root: false,
        is_container: false,
        is_hstack: false,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
    };
    reg.nodes.insert("logo_row".into(), logo_row.clone());
    reg.nodes.insert("logo_t".into(), logo_t);
    reg.nodes.insert("logo_a".into(), logo_a);
    reg.nodes.insert("logo_s2".into(), logo_s2);

    let handles =
        compute_container_spacing_handles(&logo_row, &reg, canvas_b, 8.0, true, None, None);
    let pad = handles.padding.expect("padding handle");
    let pad_left = f32::from(pad.visual_bounds.origin.x);
    let pad_w = f32::from(pad.visual_bounds.size.width);
    let pad_cx = pad_left + pad_w * 0.5;
    // Container right edge is 228.0; right padding [220.0, 228.0] has center 224.0.
    assert!((pad_cx - 224.0).abs() < 1e-3, "pad_cx={pad_cx}");
    // Visual bar must stay strictly to the right of `logo_s2` (ends at 220.0).
    assert!(
        pad_left > 220.0,
        "pad_left={pad_left} overlaps trailing child"
    );
    assert!((pad_w - SPACING_HANDLE_IDLE_THICKNESS).abs() < 1e-3);

    // Larger padding (24px) shifts center to gx1 - 12 = 216.0.
    let large_pad = compute_container_spacing_handles(
        &logo_row,
        &reg,
        canvas_b,
        24.0,
        true,
        Some(SpacingHandleKind::Padding),
        None,
    )
    .padding
    .expect("large padding handle");
    let large_cx = f32::from(large_pad.visual_bounds.origin.x)
        + f32::from(large_pad.visual_bounds.size.width) * 0.5;
    assert!((large_cx - 216.0).abs() < 1e-3, "large_cx={large_cx}");
    assert!(
        (f32::from(large_pad.visual_bounds.size.width) - SPACING_HANDLE_ACTIVE_THICKNESS).abs()
            < 1e-3
    );

    // Zero padding places non-root handle on the outer right edge (228.0), never 14px inside.
    let zero_pad =
        compute_container_spacing_handles(&logo_row, &reg, canvas_b, 0.0, true, None, None)
            .padding
            .expect("zero padding handle");
    let zero_cx = f32::from(zero_pad.visual_bounds.origin.x)
        + f32::from(zero_pad.visual_bounds.size.width) * 0.5;
    assert!((zero_cx - 228.0).abs() < 1e-3, "zero_cx={zero_cx}");

    // Gap handle sits centered at the seam between `logo_t` (right 133.0) and `logo_a` (left 133.0).
    let gap = handles.gap.expect("gap handle");
    let gap_cx =
        f32::from(gap.visual_bounds.origin.x) + f32::from(gap.visual_bounds.size.width) * 0.5;
    let gap_cy =
        f32::from(gap.visual_bounds.origin.y) + f32::from(gap.visual_bounds.size.height) * 0.5;
    assert!((gap_cx - 133.0).abs() < 1e-3, "gap_cx={gap_cx}");
    assert!((gap_cy - 113.0).abs() < 1e-3, "gap_cy={gap_cy}");
    assert!(gap.vertical);
}

#[test]
fn root_padding_handle_stays_inside_outline_and_vstack_skips_zero_spacers() {
    let canvas_b = Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)));
    let mut reg = NodeBoundsRegistry {
        canvas_bounds: Some(canvas_b),
        ..Default::default()
    };
    let root = NodeGeometry {
        id: "home".into(),
        kind: "vstack".into(),
        parent_id: None,
        child_ids: vec!["spacer".into(), "first".into(), "second".into()],
        bounds: canvas_b,
        radius: 0.0,
        is_root: true,
        is_container: true,
        is_hstack: false,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
    };
    reg.nodes.insert("home".into(), root.clone());
    reg.nodes.insert(
        "spacer".into(),
        NodeGeometry {
            id: "spacer".into(),
            kind: "box".into(),
            parent_id: Some("home".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(24.0), px(24.0)), size(px(100.0), px(0.0))),
            radius: 0.0,
            is_root: false,
            is_container: true,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );
    // Leading-aligned narrow children near the left side of the 800px root
    reg.nodes.insert(
        "first".into(),
        NodeGeometry {
            id: "first".into(),
            kind: "text".into(),
            parent_id: Some("home".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(24.0), px(60.0)), size(px(120.0), px(30.0))),
            radius: 0.0,
            is_root: false,
            is_container: false,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );
    reg.nodes.insert(
        "second".into(),
        NodeGeometry {
            id: "second".into(),
            kind: "text".into(),
            parent_id: Some("home".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(24.0), px(110.0)), size(px(160.0), px(30.0))),
            radius: 0.0,
            is_root: false,
            is_container: false,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );

    // Root with 24px padding: centered at 800 - 12 = 788, inside root outline (x1 = 796).
    let h24 = compute_container_spacing_handles(&root, &reg, canvas_b, 24.0, true, None, None);
    let pad24 = h24.padding.expect("root pad");
    let pad24_cx = f32::from(pad24.visual_bounds.origin.x)
        + f32::from(pad24.visual_bounds.size.width) * 0.5;
    assert!((pad24_cx - 788.0).abs() < 1e-3, "pad24_cx={pad24_cx}");

    // Root with 0px padding: clamped cleanly inside root dashed outline (<= 790.5).
    let h0 = compute_container_spacing_handles(&root, &reg, canvas_b, 0.0, true, None, None);
    let pad0 = h0.padding.expect("root zero pad");
    let pad0_right =
        f32::from(pad0.visual_bounds.origin.x) + f32::from(pad0.visual_bounds.size.width);
    assert!(
        pad0_right < 796.0,
        "pad0_right={pad0_right} collided with root outline"
    );

    // Gap handle skips 0px `spacer`, sits between `first` (bottom 90) and `second` (top 110) at y=100,
    // and centers horizontally over their overlap [24, 144] -> x=84 (not root center 400).
    let gap = h24.gap.expect("vstack gap handle");
    let gap_cx =
        f32::from(gap.visual_bounds.origin.x) + f32::from(gap.visual_bounds.size.width) * 0.5;
    let gap_cy =
        f32::from(gap.visual_bounds.origin.y) + f32::from(gap.visual_bounds.size.height) * 0.5;
    assert!(!gap.vertical);
    assert!((gap_cx - 84.0).abs() < 1e-3, "gap_cx={gap_cx}");
    assert!((gap_cy - 100.0).abs() < 1e-3, "gap_cy={gap_cy}");
}

#[test]
fn spacing_handles_hide_zero_height_containers_and_pick_visible_scrolled_gap() {
    let canvas_b = Bounds::new(point(px(0.0), px(0.0)), size(px(400.0), px(300.0)));
    let mut reg = NodeBoundsRegistry {
        canvas_bounds: Some(canvas_b),
        ..Default::default()
    };
    let zero_box = NodeGeometry {
        id: "error_spacer".into(),
        kind: "box".into(),
        parent_id: Some("home".into()),
        child_ids: Vec::new(),
        bounds: Bounds::new(point(px(20.0), px(100.0)), size(px(360.0), px(0.0))),
        radius: 0.0,
        is_root: false,
        is_container: true,
        is_hstack: false,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
    };
    reg.nodes.insert("error_spacer".into(), zero_box.clone());
    let zero_handles =
        compute_container_spacing_handles(&zero_box, &reg, canvas_b, 0.0, false, None, None);
    assert!(zero_handles.padding.is_none());
    assert!(zero_handles.gap.is_none());

    // Tall scrolled vstack where c0..c1 gap is off-screen above, but c1..c2 gap is visible.
    let list = NodeGeometry {
        id: "list".into(),
        kind: "vstack".into(),
        parent_id: None,
        child_ids: vec!["r0".into(), "r1".into(), "r2".into()],
        bounds: Bounds::new(point(px(0.0), px(-200.0)), size(px(400.0), px(600.0))),
        radius: 0.0,
        is_root: true,
        is_container: true,
        is_hstack: false,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
    };
    reg.nodes.insert("list".into(), list.clone());
    reg.nodes.insert(
        "r0".into(),
        NodeGeometry {
            id: "r0".into(),
            kind: "box".into(),
            parent_id: Some("list".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(20.0), px(-180.0)), size(px(360.0), px(80.0))),
            radius: 0.0,
            is_root: false,
            is_container: true,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );
    reg.nodes.insert(
        "r1".into(),
        NodeGeometry {
            id: "r1".into(),
            kind: "box".into(),
            parent_id: Some("list".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(20.0), px(-80.0)), size(px(360.0), px(180.0))),
            radius: 0.0,
            is_root: false,
            is_container: true,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );
    reg.nodes.insert(
        "r2".into(),
        NodeGeometry {
            id: "r2".into(),
            kind: "box".into(),
            parent_id: Some("list".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(20.0), px(120.0)), size(px(360.0), px(100.0))),
            radius: 0.0,
            is_root: false,
            is_container: true,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );

    let scrolled =
        compute_container_spacing_handles(&list, &reg, canvas_b, 16.0, true, None, None);
    let pad = scrolled.padding.expect("visible scrolled pad");
    let pad_cy =
        f32::from(pad.visual_bounds.origin.y) + f32::from(pad.visual_bounds.size.height) * 0.5;
    // Centered vertically in visible viewport [8, 292] -> 150.0.
    assert!((pad_cy - 150.0).abs() < 1e-3, "pad_cy={pad_cy}");

    let gap = scrolled.gap.expect("visible scrolled gap");
    let gap_cy =
        f32::from(gap.visual_bounds.origin.y) + f32::from(gap.visual_bounds.size.height) * 0.5;
    // r1 bottom is 100.0, r2 top is 120.0 -> midpoint 110.0.
    assert!((gap_cy - 110.0).abs() < 1e-3, "gap_cy={gap_cy}");
}

#[test]
fn prevents_flex_shrink_for_buttons_and_explicit_main_axis_sizes() {
    // Buttons never shrink in either stack axis, whether fixed or intrinsic.
    assert!(should_prevent_flex_shrink("button", true, true, true));
    assert!(should_prevent_flex_shrink("button", false, false, true));
    assert!(should_prevent_flex_shrink("button", false, false, false));

    // Explicit main-axis sizes never shrink when a stack overflows.
    assert!(should_prevent_flex_shrink("text", true, false, true));
    assert!(should_prevent_flex_shrink("box", true, true, true));
    assert!(should_prevent_flex_shrink("text-field", true, false, true));
    assert!(should_prevent_flex_shrink("vstack", true, true, false));
    assert!(should_prevent_flex_shrink("text-field", false, true, false));

    // Cross-axis-only or auto-sized flexible nodes remain shrinkable on the main axis.
    assert!(!should_prevent_flex_shrink(
        "text-field",
        false,
        false,
        true
    ));
    assert!(!should_prevent_flex_shrink("text-field", false, true, true));
    assert!(!should_prevent_flex_shrink("text", false, false, true));
    assert!(!should_prevent_flex_shrink("text", false, true, true));
    assert!(!should_prevent_flex_shrink("hstack", true, false, false));
}

fn motion_test_opts<'a>(
    scope_id: &'a str,
    animation_now_ms: Option<f64>,
    animation_starts: Option<&'a HashMap<String, f64>>,
) -> CanvasRenderOptions<'a> {
    CanvasRenderOptions {
        scope_id,
        allow_editing: false,
        apply_live_overrides: false,
        root_corner_radius: 0.0,
        hovered_node_id: None,
        hovered_spacing_handle: None,
        active_spacing_drag: None,
        active_drop_preview: None,
        animation_now_ms,
        animation_starts,
        inline_text_edit: None,
        open_select_id: None,
        open_date_picker: None,
        revealed_passwords: None,
        is_component_preview: false,
    }
}

fn motion_test_node(id: &str) -> RenderNode {
    RenderNode {
        id: id.to_string(),
        source_id: None,
        component_name: None,
        kind: "text".to_string(),
        props: Vec::new(),
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: Vec::new(),
    }
}

fn motion_test_props(
    props: Vec<(&str, ResolvedPropValue)>,
) -> HashMap<String, ResolvedPropValue> {
    props
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect()
}

#[test]
fn resolve_motion_and_offset_returns_none_for_plain_node() {
    let node = motion_test_node("hero_title");
    let props = HashMap::new();
    let opts = motion_test_opts("variant:v1", None, None);
    assert_eq!(resolve_motion_and_offset(&node, &props, &opts), None);
}

#[test]
fn resolve_motion_and_offset_applies_static_offset_without_animation() {
    let node = motion_test_node("hero_title");
    let props = motion_test_props(vec![
        (
            "offset-x",
            ResolvedPropValue::Number { value: 12.0 },
        ),
        (
            "offset-y",
            ResolvedPropValue::Number { value: -8.0 },
        ),
    ]);
    let opts = motion_test_opts("variant:v1", None, None);
    let motion = resolve_motion_and_offset(&node, &props, &opts).expect("static offset");
    assert!((motion.opacity - 1.0).abs() < 1e-3, "opacity={}", motion.opacity);
    assert!(
        (motion.translate_x - 12.0).abs() < 1e-3,
        "translate_x={}",
        motion.translate_x
    );
    assert!(
        (motion.translate_y + 8.0).abs() < 1e-3,
        "translate_y={}",
        motion.translate_y
    );
}

#[test]
fn resolve_motion_and_offset_combines_animation_and_offset() {
    let node = motion_test_node("hero_title");
    let props = motion_test_props(vec![
        (
            "animate",
            ResolvedPropValue::Keyword {
                value: "slide-up".to_string(),
            },
        ),
        (
            "duration",
            ResolvedPropValue::Number { value: 1000.0 },
        ),
        (
            "easing",
            ResolvedPropValue::Keyword {
                value: "linear".to_string(),
            },
        ),
        (
            "offset-x",
            ResolvedPropValue::Number { value: 12.0 },
        ),
        (
            "offset-y",
            ResolvedPropValue::Number { value: -4.0 },
        ),
    ]);
    let mut starts = HashMap::new();
    starts.insert("hero_title".to_string(), 0.0);
    let opts = motion_test_opts("variant:v1", Some(500.0), Some(&starts));
    let motion = resolve_motion_and_offset(&node, &props, &opts).expect("animated offset");
    assert!((motion.opacity - 0.5).abs() < 1e-3, "opacity={}", motion.opacity);
    assert!(
        (motion.translate_x - 12.0).abs() < 1e-3,
        "translate_x={}",
        motion.translate_x
    );
    assert!(
        (motion.translate_y - 5.0).abs() < 1e-3,
        "translate_y={}",
        motion.translate_y
    );
}

#[test]
fn resolve_motion_and_offset_uses_resting_frame_for_triggered_animation() {
    let node = motion_test_node("hero_title");
    let props = motion_test_props(vec![
        (
            "keyframes",
            ResolvedPropValue::String {
                value: "0% opacity=0 x=-20 y=20; 100% opacity=60 x=6 y=-10".to_string(),
            },
        ),
        (
            "animate-on",
            ResolvedPropValue::Bool { value: true },
        ),
    ]);
    let opts = motion_test_opts("variant:v1", None, None);
    let motion =
        resolve_motion_and_offset(&node, &props, &opts).expect("triggered resting frame");
    assert!((motion.opacity - 0.6).abs() < 1e-3, "opacity={}", motion.opacity);
    assert!(
        (motion.translate_x - 6.0).abs() < 1e-3,
        "translate_x={}",
        motion.translate_x
    );
    assert!(
        (motion.translate_y + 10.0).abs() < 1e-3,
        "translate_y={}",
        motion.translate_y
    );
}

fn inline_test_node(
    kind: &str,
    props: Vec<(&str, ResolvedPropValue, PropProvenance)>,
) -> RenderNode {
    RenderNode {
        id: "sample".to_string(),
        source_id: None,
        component_name: None,
        kind: kind.to_string(),
        props: props
            .into_iter()
            .map(|(name, value, provenance)| refinel_core::ResolvedProp {
                name: name.to_string(),
                value,
                provenance,
            })
            .collect(),
        active_branch: None,
        base_props: Vec::new(),
        states: Vec::new(),
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children: Vec::new(),
    }
}

#[test]
fn inline_text_edit_only_allows_literal_text_and_button_copy() {
    let literal = PropProvenance::Literal {
        source: "\"Hello\"".to_string(),
    };
    let text = inline_test_node(
        "text",
        vec![(
            "value",
            ResolvedPropValue::String {
                value: "Hello".to_string(),
            },
            literal.clone(),
        )],
    );
    assert_eq!(inline_editable_text_prop(&text), Some("value"));

    let dynamic_text = inline_test_node(
        "text",
        vec![(
            "value",
            ResolvedPropValue::String {
                value: "Hello".to_string(),
            },
            PropProvenance::Expression {
                source: "(str count)".to_string(),
            },
        )],
    );
    assert_eq!(inline_editable_text_prop(&dynamic_text), None);

    let button = inline_test_node(
        "button",
        vec![(
            "label",
            ResolvedPropValue::String {
                value: "Save".to_string(),
            },
            literal.clone(),
        )],
    );
    assert_eq!(inline_editable_text_prop(&button), Some("label"));

    let icon_button = inline_test_node(
        "button",
        vec![
            (
                "label",
                ResolvedPropValue::String {
                    value: "Add".to_string(),
                },
                literal.clone(),
            ),
            (
                "icon",
                ResolvedPropValue::Icon {
                    name: "plus".to_string(),
                },
                literal.clone(),
            ),
        ],
    );
    assert_eq!(inline_editable_text_prop(&icon_button), None);

    let container = inline_test_node("box", Vec::new());
    assert_eq!(inline_editable_text_prop(&container), None);
}

#[test]
fn inline_text_edit_style_matches_text_typography() {
    let literal = PropProvenance::Literal {
        source: "\"Hello\"".to_string(),
    };
    let node = inline_test_node(
        "text",
        vec![
            (
                "value",
                ResolvedPropValue::String {
                    value: "Hello".to_string(),
                },
                literal.clone(),
            ),
            (
                "size",
                ResolvedPropValue::Number { value: 24.0 },
                literal.clone(),
            ),
            (
                "weight",
                ResolvedPropValue::Keyword {
                    value: "bold".to_string(),
                },
                literal.clone(),
            ),
            ("padding", ResolvedPropValue::Number { value: 6.0 }, literal),
        ],
    );
    let client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    let theme = ResolvedTheme::for_dark(true);
    let fonts = FontCatalog::from_names(Vec::new());
    let style = inline_text_edit_style(&node, &client, &theme, &fonts).expect("editable style");
    assert_eq!(style.font_size, 24.0);
    assert_eq!(style.font_weight, FontWeight::BOLD);
    assert_eq!(style.pad_x, 6.0);
    assert_eq!(style.pad_y, 6.0);
    let line_height = style.line_height.expect("line height");
    assert!(
        (line_height - 29.76).abs() < 0.01,
        "line_height={line_height}"
    );
    assert_eq!(style.align, TextHorizontalAlign::Leading);
}

#[test]
fn component_grid_lines_skips_edges_and_marks_major_lines() {
    let lines = component_grid_lines(10.0, 200.0, 24.0, 4);
    assert_eq!(
        lines,
        vec![
            (34.0, false),
            (58.0, false),
            (82.0, false),
            (106.0, true),
            (130.0, false),
            (154.0, false),
            (178.0, false),
            (202.0, true),
        ]
    );
    assert!(component_grid_lines(0.0, 0.0, 24.0, 4).is_empty());
    assert!(component_grid_lines(0.0, 100.0, 0.0, 4).is_empty());
}

#[test]
fn component_grid_colors_separates_workbench_surface_from_component_surfaces() {
    let light_grid = component_grid_colors(false);
    let light_bg: gpui::Rgba = light_grid.background.into();
    let light_minor: gpui::Rgba = light_grid.minor_line.into();
    let light_major: gpui::Rgba = light_grid.major_line.into();
    // Recessed neutral light gray keeps pure-white cards distinct while dark text remains crisp.
    assert!(light_bg.r > 0.85 && light_bg.r < 0.96);
    assert!(light_minor.r < 0.2 && light_major.r < 0.2);
    assert!(light_major.a > light_minor.a);

    let dark_grid = component_grid_colors(true);
    let dark_bg: gpui::Rgba = dark_grid.background.into();
    let dark_minor: gpui::Rgba = dark_grid.minor_line.into();
    let dark_major: gpui::Rgba = dark_grid.major_line.into();
    // Deep neutral dark charcoal keeps dark slate cards distinct while light text remains crisp.
    assert!(dark_bg.r < 0.08 && dark_bg.g < 0.08 && dark_bg.b < 0.10);
    assert!(dark_minor.r > 0.8 && dark_major.r > 0.8);
    assert!(dark_major.a > dark_minor.a);
}
