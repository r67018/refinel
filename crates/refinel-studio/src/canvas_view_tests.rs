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
    let pad24_cx =
        f32::from(pad24.visual_bounds.origin.x) + f32::from(pad24.visual_bounds.size.width) * 0.5;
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

    let scrolled = compute_container_spacing_handles(&list, &reg, canvas_b, 16.0, true, None, None);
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
        if_transitions: None,
        state_transitions: None,
        prepared: None,
        is_component_preview: false,
        is_ui_test_active: false,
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

fn motion_test_props(props: Vec<(&str, ResolvedPropValue)>) -> HashMap<String, ResolvedPropValue> {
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
        ("offset-x", ResolvedPropValue::Number { value: 12.0 }),
        ("offset-y", ResolvedPropValue::Number { value: -8.0 }),
    ]);
    let opts = motion_test_opts("variant:v1", None, None);
    let motion = resolve_motion_and_offset(&node, &props, &opts).expect("static offset");
    assert!(
        (motion.opacity - 1.0).abs() < 1e-3,
        "opacity={}",
        motion.opacity
    );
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
        ("duration", ResolvedPropValue::Number { value: 1000.0 }),
        (
            "easing",
            ResolvedPropValue::Keyword {
                value: "linear".to_string(),
            },
        ),
        ("offset-x", ResolvedPropValue::Number { value: 12.0 }),
        ("offset-y", ResolvedPropValue::Number { value: -4.0 }),
    ]);
    let mut starts = HashMap::new();
    starts.insert("hero_title".to_string(), 0.0);
    let opts = motion_test_opts("variant:v1", Some(500.0), Some(&starts));
    let motion = resolve_motion_and_offset(&node, &props, &opts).expect("animated offset");
    assert!(
        (motion.opacity - 0.5).abs() < 1e-3,
        "opacity={}",
        motion.opacity
    );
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
        ("animate-on", ResolvedPropValue::Bool { value: true }),
    ]);
    let opts = motion_test_opts("variant:v1", None, None);
    let motion = resolve_motion_and_offset(&node, &props, &opts).expect("triggered resting frame");
    assert!(
        (motion.opacity - 0.6).abs() < 1e-3,
        "opacity={}",
        motion.opacity
    );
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
                    shapes: Vec::new(),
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

#[test]
fn alert_has_zero_layout_footprint_and_only_open_alerts_render_in_overlay() {
    let src = r##"(app AlertTestApp
  (screen Home
    (state show_confirm :bool true)
    (state show_notice :bool false)
    (action confirm_delete [] (set! show_confirm false))
    (action cancel_delete [] (set! show_confirm false))
    (view
      (vstack :id "home" :gap 16
        (text :id "top_text" :value "Top")
        (alert :id "confirm_alert"
               :bind show_confirm
               :title "Delete item?"
               :message "This cannot be undone."
               :confirm-label "Delete"
               :cancel-label "Cancel"
               :on-confirm (call confirm_delete)
               :on-dismiss (call cancel_delete))
        (alert :id "closed_alert"
               :bind show_notice
               :title "Closed"
               :confirm-label "OK")
        (text :id "bottom_text" :value "Bottom")))))"##;

    let app = refinel_core::parse_app(src).expect("parse");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    client.snapshot = Some(snap.clone());

    // Zero layout footprint: both alert nodes are excluded so stack lays out only 2 items (1 gap, not 3!).
    let visible = layout_visible_children(&snap.tree.children, &client, false);
    let visible_ids: Vec<&str> = visible.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(visible_ids, vec!["top_text", "bottom_text"]);

    // Dedicated modal overlay pass finds ONLY the open alert (`show_confirm == true`).
    let open = collect_open_alerts(&snap.tree, &client, false);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, "confirm_alert");
    assert_eq!(open[0].state_name.as_deref(), Some("show_confirm"));
    assert_eq!(open[0].title, "Delete item?");
    assert_eq!(open[0].message.as_deref(), Some("This cannot be undone."));
    assert_eq!(open[0].confirm_label, "Delete");
    assert_eq!(open[0].cancel_label.as_deref(), Some("Cancel"));
    assert_eq!(
        open[0].on_confirm,
        Some(("confirm_delete".to_string(), Vec::new()))
    );
    assert_eq!(
        open[0].on_dismiss,
        Some(("cancel_delete".to_string(), Vec::new()))
    );

    // Escape dismisses when `:cancel-label` is present and fires ONLY `:on-dismiss`.
    let esc = open_alert_escape_dismiss_action(&snap.tree, &client, false)
        .expect("cancelable alert should dismiss on Escape");
    assert_eq!(esc.state_name.as_deref(), Some("show_confirm"));
    assert_eq!(
        esc.on_dismiss,
        Some(("cancel_delete".to_string(), Vec::new()))
    );

    // Non-cancelable open alert (no `:cancel-label`) must NOT dismiss on Escape.
    let src_no_cancel = r##"(app NoCancelAlertApp
  (screen Home
    (state open_flag :bool true)
    (action ack [] (set! open_flag false))
    (view
      (vstack :id "home"
        (alert :id "info_alert" :bind open_flag :title "Info" :on-confirm (call ack))))))"##;
    let app2 = refinel_core::parse_app(src_no_cancel).expect("parse2");
    let rt2 = refinel_core::Runtime::new(app2).expect("runtime2");
    let snap2 = rt2.snapshot();
    let mut client2 = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    client2.snapshot = Some(snap2.clone());
    assert_eq!(collect_open_alerts(&snap2.tree, &client2, false).len(), 1);
    assert_eq!(
        open_alert_escape_dismiss_action(&snap2.tree, &client2, false),
        None
    );
}

#[test]
fn sort_children_by_z_index_sorts_ascending_and_preserves_equal_order() {
    let make = |id: &str, z: Option<f64>| {
        let mut props = Vec::new();
        if let Some(val) = z {
            props.push(refinel_core::ResolvedProp {
                name: "z-index".to_string(),
                value: ResolvedPropValue::Number { value: val },
                provenance: PropProvenance::Literal {
                    source: val.to_string(),
                },
            });
        }
        RenderNode {
            id: id.to_string(),
            source_id: None,
            component_name: None,
            kind: "box".to_string(),
            props,
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
            children: Vec::new(),
        }
    };

    let nodes = [
        make("front", Some(10.0)),
        make("default_a", None),
        make("back", Some(-5.0)),
        make("default_b", Some(0.0)),
        make("mid_first", Some(2.5)),
        make("mid_second", Some(2.5)),
    ];
    let client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    let refs: Vec<&RenderNode> = nodes.iter().collect();
    let sorted = sort_children_by_z_index(refs, &client, false);
    let ids: Vec<&str> = sorted.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "back",
            "default_a",
            "default_b",
            "mid_first",
            "mid_second",
            "front"
        ]
    );
}

#[test]
fn resolves_four_sided_padding_and_margin_precedence() {
    // Specific side > axis > uniform > default
    let pad_props = motion_test_props(vec![
        ("padding", ResolvedPropValue::Number { value: 8.0 }),
        ("padding-x", ResolvedPropValue::Number { value: 16.0 }),
        ("padding-top", ResolvedPropValue::Number { value: 4.0 }),
        ("padding-right", ResolvedPropValue::Number { value: 24.0 }),
    ]);
    let pad = resolved_padding_edges(&pad_props, 12.0, 10.0);
    assert_eq!(
        pad,
        EdgeInsets {
            top: 4.0,
            right: 24.0,
            bottom: 8.0,
            left: 16.0,
        }
    );

    // Falls back to defaults when no padding props exist
    let empty_pad = resolved_padding_edges(&HashMap::new(), 12.0, 10.0);
    assert_eq!(
        empty_pad,
        EdgeInsets {
            top: 10.0,
            right: 12.0,
            bottom: 10.0,
            left: 12.0,
        }
    );

    let margin_props = motion_test_props(vec![
        ("margin", ResolvedPropValue::Number { value: 6.0 }),
        ("margin-y", ResolvedPropValue::Number { value: 14.0 }),
        ("margin-bottom", ResolvedPropValue::Number { value: 20.0 }),
        ("margin-left", ResolvedPropValue::Number { value: 2.0 }),
    ]);
    let margin = resolved_margin_edges(&margin_props);
    assert_eq!(
        margin,
        EdgeInsets {
            top: 14.0,
            right: 6.0,
            bottom: 20.0,
            left: 2.0,
        }
    );
}

#[test]
fn disabled_button_suppresses_interaction() {
    assert!(is_button_interactive(false, false));
    assert!(!is_button_interactive(false, true));
    assert!(!is_button_interactive(true, false));
    assert!(!is_button_interactive(true, true));
}

#[test]
fn run_mode_gestures_only_fire_in_run_mode_and_only_on_allowed_kinds() {
    for allowed in ["vstack", "hstack", "zstack", "box", "text", "image"] {
        assert!(
            supports_run_mode_gestures(allowed),
            "{allowed} should allow gestures"
        );
        assert!(should_dispatch_double_tap(allowed, false, 2, true));
        assert!(!should_dispatch_double_tap(allowed, false, 1, true));
        assert!(!should_dispatch_double_tap(allowed, true, 2, true));
        assert!(should_start_long_press(allowed, false, 1, true));
        assert!(!should_start_long_press(allowed, false, 2, true));
        assert!(!should_start_long_press(allowed, true, 1, true));
    }

    for disallowed in [
        "button",
        "text-field",
        "slider",
        "toggle",
        "link",
        "progress",
    ] {
        assert!(
            !supports_run_mode_gestures(disallowed),
            "{disallowed} must not allow long-press/double-tap gestures"
        );
        assert!(!should_dispatch_double_tap(disallowed, false, 2, true));
        assert!(!should_start_long_press(disallowed, false, 1, true));
    }
}

#[test]
fn link_url_guard_checks_scheme_edit_mode_and_ui_test_mode() {
    assert!(should_open_link_url("https://example.com", false, false));
    assert!(should_open_link_url("mailto:hi@example.com", false, false));
    assert!(!should_open_link_url("javascript:alert(1)", false, false));
    assert!(!should_open_link_url("file:///etc/passwd", false, false));
    assert!(!should_open_link_url("https://example.com", true, false));
    assert!(!should_open_link_url("https://example.com", false, true));
}

#[test]
fn animation_scale_and_rotation_combine_with_static_props_and_scale_in_preset() {
    let node = motion_test_node("card");
    let props = motion_test_props(vec![
        (
            "animate",
            ResolvedPropValue::Keyword {
                value: "scale-in".to_string(),
            },
        ),
        ("duration", ResolvedPropValue::Number { value: 1000.0 }),
        (
            "easing",
            ResolvedPropValue::Keyword {
                value: "linear".to_string(),
            },
        ),
        ("scale", ResolvedPropValue::Number { value: 2.0 }),
        ("rotate", ResolvedPropValue::Number { value: 10.0 }),
    ]);
    let mut starts = HashMap::new();
    starts.insert("card".to_string(), 0.0);
    let opts = motion_test_opts("main", Some(500.0), Some(&starts));
    let motion = resolve_motion_and_offset(&node, &props, &opts).expect("scale-in motion");
    assert!((motion.scale - 0.96).abs() < 1e-3, "scale={}", motion.scale);
    assert!(
        (motion.opacity - 0.5).abs() < 1e-3,
        "opacity={}",
        motion.opacity
    );
    assert!(
        (effective_node_scale(&node, &props, &opts) - 1.92).abs() < 1e-3,
        "effective_scale"
    );

    let rot_props = motion_test_props(vec![
        (
            "keyframes",
            ResolvedPropValue::String {
                value: "0% opacity=100 scale=1.0 rotate=0; 100% opacity=100 scale=1.5 rotate=90"
                    .to_string(),
            },
        ),
        ("duration", ResolvedPropValue::Number { value: 1000.0 }),
        (
            "easing",
            ResolvedPropValue::Keyword {
                value: "linear".to_string(),
            },
        ),
        ("rotate", ResolvedPropValue::Number { value: 15.0 }),
    ]);
    let rot_motion = resolve_motion_and_offset(&node, &rot_props, &opts).expect("rot motion");
    assert!((rot_motion.scale - 1.25).abs() < 1e-3);
    assert!((rot_motion.rotation_deg - 45.0).abs() < 1e-3);
    assert!((effective_node_rotate_deg(&node, &rot_props, &opts) - 60.0).abs() < 1e-3);
}

#[test]
fn stepper_computes_clamped_int_and_float_values() {
    use crate::canvas_controls::{compute_stepper_next_value, format_stepper_value};

    assert_eq!(
        compute_stepper_next_value(5.0, 2.0, 0.0, 10.0, true),
        Some(RuntimeValue::Int(7))
    );
    assert_eq!(compute_stepper_next_value(10.0, 1.0, 0.0, 10.0, true), None);
    assert_eq!(compute_stepper_next_value(0.0, -1.0, 0.0, 10.0, true), None);
    assert_eq!(
        compute_stepper_next_value(0.2, 0.1, 0.0, 1.0, false),
        Some(RuntimeValue::Float(0.3))
    );
    assert_eq!(format_stepper_value(3.0, true), "3");
    assert_eq!(format_stepper_value(0.30000000000000004, false), "0.3");
}

#[test]
fn sheet_and_dialog_have_zero_layout_footprint_and_strict_overlay_z_order() {
    let src = r##"(app OverlayZOrderApp
  (screen Home
    (state show_sheet :bool true)
    (state show_dialog :bool true)
    (state show_alert :bool true)
    (state closed_sheet :bool false)
    (action on_sheet_close [] (set! show_sheet false))
    (action on_dialog_close [] (set! show_dialog false))
    (action on_alert_close [] (set! show_alert false))
    (view
      (vstack :id "home" :gap 12
        (text :id "header" :value "Header")
        (alert :id "top_alert"
               :bind show_alert
               :title "Alert"
               :confirm-label "OK"
               :cancel-label "Cancel"
               :on-dismiss (call on_alert_close))
        (dialog :id "mid_dialog"
                :bind show_dialog
                :dismissible true
                :on-dismiss (call on_dialog_close)
                (text :id "dlg_title" :value "Dialog Title"))
        (sheet :id "low_sheet"
               :bind show_sheet
               :on-dismiss (call on_sheet_close)
               (text :id "sheet_title" :value "Sheet Title"))
        (sheet :id "hidden_sheet"
               :bind closed_sheet
               (text :id "hidden_sheet_txt" :value "Hidden"))
        (text :id "footer" :value "Footer")))))"##;

    let app = refinel_core::parse_app(src).expect("parse");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    client.snapshot = Some(snap.clone());

    // Zero layout footprint: alert, dialog, and sheets are ALL excluded from stack layout.
    let visible = layout_visible_children(&snap.tree.children, &client, false);
    let visible_ids: Vec<&str> = visible.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(visible_ids, vec!["header", "footer"]);

    // Strict z-order regardless of source declaration order: sheet < dialog < alert.
    let z_order = collect_open_overlays_z_order(&snap.tree, &client, false);
    assert_eq!(
        z_order,
        vec![
            ("sheet", "low_sheet".to_string()),
            ("dialog", "mid_dialog".to_string()),
            ("alert", "top_alert".to_string()),
        ]
    );

    // Escape targets topmost overlay first (`alert`), then `dialog`, then `sheet`.
    let esc_alert = open_overlay_escape_dismiss_action(&snap.tree, &client, false)
        .expect("escape should target open cancelable alert");
    assert_eq!(esc_alert.state_name.as_deref(), Some("show_alert"));
    assert_eq!(
        esc_alert.on_dismiss,
        Some(("on_alert_close".to_string(), Vec::new()))
    );

    // Close alert -> Escape now targets `dialog`.
    client
        .snapshot
        .as_mut()
        .unwrap()
        .state
        .insert("show_alert".to_string(), RuntimeValue::Bool(false));
    let esc_dialog = open_overlay_escape_dismiss_action(&snap.tree, &client, false)
        .expect("escape should target dismissible dialog");
    assert_eq!(esc_dialog.state_name.as_deref(), Some("show_dialog"));
    assert_eq!(
        esc_dialog.on_dismiss,
        Some(("on_dialog_close".to_string(), Vec::new()))
    );

    // Close dialog -> Escape now targets `sheet`.
    client
        .snapshot
        .as_mut()
        .unwrap()
        .state
        .insert("show_dialog".to_string(), RuntimeValue::Bool(false));
    let esc_sheet = open_overlay_escape_dismiss_action(&snap.tree, &client, false)
        .expect("escape should target open sheet");
    assert_eq!(esc_sheet.state_name.as_deref(), Some("show_sheet"));
    assert_eq!(
        esc_sheet.on_dismiss,
        Some(("on_sheet_close".to_string(), Vec::new()))
    );

    // Neutral default overlay background: #FFFFFF (light) / #1C1C1E (dark).
    let light_bg: gpui::Rgba = overlay_default_bg(&ResolvedTheme::for_dark(false)).into();
    let dark_bg: gpui::Rgba = overlay_default_bg(&ResolvedTheme::for_dark(true)).into();
    assert!(
        (light_bg.r - 1.0).abs() < 1e-3
            && (light_bg.g - 1.0).abs() < 1e-3
            && (light_bg.b - 1.0).abs() < 1e-3
    );
    assert!(
        (dark_bg.r - 28.0 / 255.0).abs() < 1e-2
            && (dark_bg.g - 28.0 / 255.0).abs() < 1e-2
            && (dark_bg.b - 30.0 / 255.0).abs() < 1e-2
    );
}

#[test]
fn non_dismissible_dialog_blocks_escape_from_reaching_lower_sheet() {
    let src = r##"(app NonDismissibleDialogApp
  (screen Home
    (state show_sheet :bool true)
    (state show_dialog :bool true)
    (view
      (vstack :id "home"
        (sheet :id "base_sheet" :bind show_sheet (text :id "st" :value "Sheet"))
        (dialog :id "locked_dialog" :bind show_dialog :dismissible false (text :id "dt" :value "Locked"))))))"##;

    let app = refinel_core::parse_app(src).expect("parse");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    client.snapshot = Some(snap.clone());

    assert_eq!(
        open_overlay_escape_dismiss_action(&snap.tree, &client, false),
        None
    );
}

#[test]
fn edit_mode_overlay_selection_resolves_sheet_dialog_and_children_via_flatten_nodes_and_hit_test() {
    let src = r##"(app EditOverlaySelectApp
  (screen Home
    (state show_dialog :bool true)
    (state show_sheet :bool true)
    (view
      (vstack :id "home"
        (text :id "bg_txt" :value "Behind")
        (sheet :id "edit_sheet" :bind show_sheet
          (text :id "sheet_child" :value "Sheet Child"))
        (dialog :id "edit_dialog" :bind show_dialog
          (text :id "dialog_child" :value "Dialog Child"))))))"##;

    let app = refinel_core::parse_app(src).expect("parse");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();

    // `flatten_nodes` includes open `sheet`/`dialog` and their children for Edit Mode selection (M12).
    let mut flat = Vec::new();
    crate::inspector::flatten_nodes(&snap.tree, &mut flat);
    let flat_ids: Vec<&str> = flat.iter().map(|n| n.id.as_str()).collect();
    assert!(flat_ids.contains(&"edit_sheet"));
    assert!(flat_ids.contains(&"sheet_child"));
    assert!(flat_ids.contains(&"edit_dialog"));
    assert!(flat_ids.contains(&"dialog_child"));

    // Overlay paint order places open sheet/dialog & children above base screen nodes in `hit_test_deepest`.
    let canvas_b = Bounds::new(point(px(0.0), px(0.0)), size(px(400.0), px(600.0)));
    let mut reg = NodeBoundsRegistry {
        canvas_bounds: Some(canvas_b),
        paint_order: vec![
            "home".into(),
            "bg_txt".into(),
            "edit_sheet".into(),
            "edit_dialog".into(),
            "dialog_child".into(),
        ],
        ..Default::default()
    };
    reg.nodes.insert(
        "bg_txt".into(),
        NodeGeometry {
            id: "bg_txt".into(),
            kind: "text".into(),
            parent_id: Some("home".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(50.0), px(200.0)), size(px(300.0), px(100.0))),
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
        "edit_dialog".into(),
        NodeGeometry {
            id: "edit_dialog".into(),
            kind: "dialog".into(),
            parent_id: None,
            child_ids: vec!["dialog_child".into()],
            bounds: Bounds::new(point(px(40.0), px(180.0)), size(px(320.0), px(180.0))),
            radius: 16.0,
            is_root: false,
            is_container: true,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );
    reg.nodes.insert(
        "dialog_child".into(),
        NodeGeometry {
            id: "dialog_child".into(),
            kind: "text".into(),
            parent_id: Some("edit_dialog".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(60.0), px(210.0)), size(px(160.0), px(30.0))),
            radius: 0.0,
            is_root: false,
            is_container: false,
            is_hstack: false,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
        },
    );

    // Clicking inside `dialog_child` selects `dialog_child`; clicking card padding selects `edit_dialog`.
    assert_eq!(
        reg.hit_test_deepest(point(px(100.0), px(225.0)))
            .map(|g| g.id.as_str()),
        Some("dialog_child")
    );
    assert_eq!(
        reg.hit_test_deepest(point(px(280.0), px(225.0)))
            .map(|g| g.id.as_str()),
        Some("edit_dialog")
    );
}

#[test]
fn tabs_active_index_follows_m5_deterministic_fallback() {
    let src = r##"(app TabsFallbackApp
  (screen Home
    (state active_tab :string "unknown")
    (view
      (vstack :id "home"
        (tabs :id "main_tabs" :bind active_tab
          (tab :id "t0" :value "first" :label "First" :disabled true
            (text :id "c0" :value "Body 0"))
          (tab :id "t1" :value "second" :label "Second"
            (text :id "c1" :value "Body 1"))
          (tab :id "t2" :value "third" :label "Third"
            (text :id "c2" :value "Body 2")))))))"##;

    let app = refinel_core::parse_app(src).expect("parse");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    let client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    let tabs_node = snap.tree.find_by_id("main_tabs").expect("tabs node");
    let tabs: Vec<&RenderNode> = tabs_node.children.iter().collect();

    // Unmatched value skips disabled tab 0 and picks first enabled tab (index 1).
    assert_eq!(
        resolve_active_tab_index(&tabs, "unknown", &client, false),
        Some(1)
    );
    assert_eq!(resolve_active_tab_index(&tabs, "", &client, false), Some(1));
    // Exact match wins even if disabled.
    assert_eq!(
        resolve_active_tab_index(&tabs, "first", &client, false),
        Some(0)
    );
    assert_eq!(
        resolve_active_tab_index(&tabs, "third", &client, false),
        Some(2)
    );
    // Empty tab slice returns None safely.
    assert_eq!(resolve_active_tab_index(&[], "first", &client, false), None);

    // When all tabs are disabled and unmatched, falls back to index 0.
    let src_all_disabled = r##"(app AllDisabledTabs
  (screen Home
    (state active_tab :string "missing")
    (view
      (vstack :id "home"
        (tabs :id "disabled_tabs" :bind active_tab
          (tab :id "d0" :value "a" :label "A" :disabled true (text :id "x0" :value "A"))
          (tab :id "d1" :value "b" :label "B" :disabled true (text :id "x1" :value "B")))))))"##;
    let app2 = refinel_core::parse_app(src_all_disabled).expect("parse2");
    let rt2 = refinel_core::Runtime::new(app2).expect("runtime2");
    let snap2 = rt2.snapshot();
    let tabs2_node = snap2.tree.find_by_id("disabled_tabs").expect("tabs2");
    let tabs2: Vec<&RenderNode> = tabs2_node.children.iter().collect();
    assert_eq!(
        resolve_active_tab_index(&tabs2, "missing", &client, false),
        Some(0)
    );
}

#[test]
fn flex_distribution_matches_pass1_pass2_proportional_sizing() {
    // Available 340px, 3 items with 20px gap -> totalSpacing = 40px, fixed 60px -> remaining 240px split 1:2 = 80 / 160.
    let sizes = compute_flex_distribution(
        340.0,
        20.0,
        &[(60.0, None), (0.0, Some(1.0)), (0.0, Some(2.0))],
    );
    assert_eq!(sizes.len(), 3);
    assert!((sizes[0] - 60.0).abs() < 1e-3);
    assert!((sizes[1] - 80.0).abs() < 1e-3);
    assert!((sizes[2] - 160.0).abs() < 1e-3);

    // Zero or negative flex values are ignored; tiny positive weights clamp to >= 0.001.
    let props_pos = motion_test_props(vec![("flex", ResolvedPropValue::Number { value: 2.5 })]);
    assert_eq!(flex_val(&props_pos), Some(2.5));
    let props_zero = motion_test_props(vec![("flex", ResolvedPropValue::Number { value: 0.0 })]);
    assert_eq!(flex_val(&props_zero), None);
}

#[test]
fn max_length_propagates_to_text_inputs_and_enforces_unicode_scalars() {
    let src = r##"(app MaxLenApp
  (screen Home
    (state name :string "")
    (state bio :string "")
    (state secret :string "")
    (view
      (vstack :id "home"
        (text-field :id "name_tf" :bind name :max-length 5)
        (text-area :id "bio_ta" :bind bio :max-length 10)
        (password-field :id "pw_pf" :bind secret :max-length 8)))))"##;

    let app = refinel_core::parse_app(src).expect("parse");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    let client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    let theme = ResolvedTheme::for_dark(false);
    let fonts = FontCatalog::from_names(Vec::new());

    let mut specs = Vec::new();
    collect_text_field_specs(
        &snap.tree, "main", &client, &theme, &fonts, false, &mut specs,
    );
    assert_eq!(specs.len(), 3);
    assert_eq!(
        specs
            .iter()
            .find(|s| s.node_id == "name_tf")
            .unwrap()
            .style
            .max_length,
        Some(5)
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.node_id == "bio_ta")
            .unwrap()
            .style
            .max_length,
        Some(10)
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.node_id == "pw_pf")
            .unwrap()
            .style
            .max_length,
        Some(8)
    );

    // Unicode-scalar truncation counts emoji as 1 scalar each ("a😀b" == 3 scalars).
    assert_eq!(
        crate::text_input::truncate_unicode_scalars("a😀b🎉c", 3),
        "a😀b"
    );
    let (res, caret) = crate::text_input::replace_text_with_max_length(
        "a😀b",
        "a😀b".len(),
        "a😀b".len(),
        "🎉z",
        Some(4),
    );
    assert_eq!(res, "a😀b🎉");
    assert_eq!(caret, "a😀b🎉".len());
}

#[test]
fn if_transition_cache_animates_exit_subtree_then_evicts_with_zero_phantom_gap() {
    let src = r##"(app TransitionApp
  (screen Home
    (state show_banner :bool true)
    (action hide [] (set! show_banner false))
    (action show [] (set! show_banner true))
    (view
      (vstack :id "home" :gap 12
        (text :id "top" :value "Top")
        (if :id "banner_if" :transition :slide-left :duration 200 show_banner
          (box :id "banner_box" (text :id "banner_txt" :value "Hello")))
        (text :id "bottom" :value "Bottom")))))"##;

    let app = refinel_core::parse_app(src).expect("parse");
    let mut rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap_visible = rt.snapshot();
    let client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);

    let mut cache = IfTransitionCache::default();
    // Initial mount: cached, no active transition animation.
    assert!(!cache.sync_tree(&snap_visible.tree, 0.0, &client, false));
    let if_node_vis = snap_visible.tree.find_by_id("banner_if").expect("if node");
    let (resolved_vis, frame_vis) = cache
        .resolve_if_child(if_node_vis, Some(0.0), false)
        .expect("visible child");
    assert_eq!(resolved_vis.id, "banner_box");
    assert_eq!(frame_vis, None);

    // Flip `show_banner` to false -> enters exit transition using cached child!
    rt.set_state("show_banner", RuntimeValue::Bool(false))
        .expect("hide");
    let snap_hidden = rt.snapshot();
    assert!(cache.sync_tree(&snap_hidden.tree, 100.0, &client, false));
    assert!(cache.has_active(150.0));

    let if_node_hidden = snap_hidden.tree.find_by_id("banner_if").expect("hidden if");
    // Mid-exit at t=200ms (100ms elapsed of 200ms): cached child is returned with exit frame.
    let (exiting_ltr, frame_ltr) = cache
        .resolve_if_child(if_node_hidden, Some(200.0), false)
        .expect("cached exiting child");
    assert_eq!(exiting_ltr.id, "banner_box");
    let f_ltr = frame_ltr.expect("exit frame");
    assert!(f_ltr.opacity > 0.0 && f_ltr.opacity < 1.0);
    assert!(f_ltr.translate_x > 0.0, "LTR slide-left moves +x on exit");

    // RTL flips horizontal slide offset direction!
    let (_, frame_rtl) = cache
        .resolve_if_child(if_node_hidden, Some(200.0), true)
        .expect("cached exiting child rtl");
    assert!(
        frame_rtl.expect("rtl exit frame").translate_x < 0.0,
        "RTL slide-left moves -x on exit"
    );

    // After duration completes (t=350ms, elapsed=250ms >= 200ms): evicted -> None (zero phantom gap!).
    assert!(!cache.sync_tree(&snap_hidden.tree, 350.0, &client, false));
    assert!(
        cache
            .resolve_if_child(if_node_hidden, Some(350.0), false)
            .is_none()
    );
    let mut opts = motion_test_opts("main", Some(350.0), None);
    opts.if_transitions = Some(&cache);
    let visible_after_exit = layout_visible_children_with_transitions(
        &snap_hidden.tree.children,
        &client,
        false,
        &opts,
        false,
    );
    let ids_after_exit: Vec<&str> = visible_after_exit
        .iter()
        .map(|(n, _)| n.id.as_str())
        .collect();
    assert_eq!(ids_after_exit, vec!["top", "bottom"]);
}

#[test]
fn layout_direction_rtl_propagates_and_flips_alignment_and_text_inputs() {
    let rtl_props = motion_test_props(vec![(
        "layout-direction",
        ResolvedPropValue::Keyword {
            value: "rtl".to_string(),
        },
    )]);
    let ltr_props = motion_test_props(vec![(
        "layout-direction",
        ResolvedPropValue::Keyword {
            value: "ltr".to_string(),
        },
    )]);
    let empty = HashMap::new();

    assert!(resolve_layout_direction(&rtl_props, false));
    assert!(resolve_layout_direction(&empty, true));
    assert!(!resolve_layout_direction(&ltr_props, true));

    assert_eq!(
        flip_axis_align_for_rtl(AxisAlign::Start, false),
        AxisAlign::Start
    );
    assert_eq!(
        flip_axis_align_for_rtl(AxisAlign::Start, true),
        AxisAlign::End
    );
    assert_eq!(
        flip_axis_align_for_rtl(AxisAlign::End, true),
        AxisAlign::Start
    );
    assert_eq!(
        flip_axis_align_for_rtl(AxisAlign::Center, true),
        AxisAlign::Center
    );

    assert_eq!(
        resolve_text_align_for_rtl(Some("leading"), false),
        TextAlign::Left
    );
    assert_eq!(
        resolve_text_align_for_rtl(Some("leading"), true),
        TextAlign::Right
    );
    assert_eq!(
        resolve_text_align_for_rtl(Some("trailing"), true),
        TextAlign::Left
    );
    assert_eq!(
        resolve_text_align_for_rtl(Some("center"), true),
        TextAlign::Center
    );

    let src = r##"(app RtlInputApp
  (screen Home
    (state val :string "")
    (view
      (vstack :id "home" :layout-direction :rtl
        (text-field :id "rtl_tf" :bind val)
        (box :id "ltr_override" :layout-direction :ltr
          (text-field :id "ltr_tf" :bind val))))))"##;
    let app = refinel_core::parse_app(src).expect("parse");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    let client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
    let theme = ResolvedTheme::for_dark(false);
    let fonts = FontCatalog::from_names(Vec::new());
    let mut specs = Vec::new();
    collect_text_field_specs(
        &snap.tree, "main", &client, &theme, &fonts, false, &mut specs,
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.node_id == "rtl_tf")
            .unwrap()
            .style
            .align,
        TextHorizontalAlign::Trailing
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.node_id == "ltr_tf")
            .unwrap()
            .style
            .align,
        TextHorizontalAlign::Leading
    );
}

#[test]
fn radial_gradient_border_style_and_structured_shadow_override_legacy() {
    // M8 radial gradient radius is min(w, h) / 2.
    assert!((radial_gradient_radius(200.0, 100.0) - 50.0).abs() < 1e-3);
    assert!((radial_gradient_radius(80.0, 160.0) - 40.0).abs() < 1e-3);

    // Border style parsing.
    assert_eq!(border_style_val(&HashMap::new()), "solid");
    let dashed = motion_test_props(vec![(
        "border-style",
        ResolvedPropValue::Keyword {
            value: "dashed".to_string(),
        },
    )]);
    assert_eq!(border_style_val(&dashed), "dashed");
    let dotted = motion_test_props(vec![(
        "border-style",
        ResolvedPropValue::Keyword {
            value: "dotted".to_string(),
        },
    )]);
    assert_eq!(border_style_val(&dotted), "dotted");

    // Structured shadow suppresses legacy `:shadow` and applies custom color/offset/blur.
    let theme = ResolvedTheme::for_dark(false);
    let structured = motion_test_props(vec![
        ("shadow", ResolvedPropValue::Number { value: 4.0 }),
        (
            "shadow-color",
            ResolvedPropValue::Color {
                light: "#FF0000".to_string(),
                dark: "#00FF00".to_string(),
            },
        ),
        ("shadow-x", ResolvedPropValue::Number { value: 6.0 }),
        ("shadow-y", ResolvedPropValue::Number { value: 10.0 }),
        ("shadow-blur", ResolvedPropValue::Number { value: 18.0 }),
    ]);
    let shadows = resolve_element_shadows(&structured, &theme);
    assert_eq!(shadows.len(), 1, "legacy shadow must be suppressed");
    assert!((f32::from(shadows[0].offset.x) - 6.0).abs() < 1e-3);
    assert!((f32::from(shadows[0].offset.y) - 10.0).abs() < 1e-3);
    assert!((f32::from(shadows[0].blur_radius) - 18.0).abs() < 1e-3);
    let rgba: gpui::Rgba = shadows[0].color.into();
    assert!(rgba.r > 0.9 && rgba.g < 0.1 && rgba.b < 0.1);
}

#[test]
fn styled_border_paints_after_radial_gradient_and_backdrop_blur() {
    let theme = ResolvedTheme::for_dark(false);
    let radial = ResolvedPropValue::RadialGradient {
        stops: vec![
            refinel_core::ResolvedGradientStop {
                light: "#FFF8E1".to_string(),
                dark: "#2C2410".to_string(),
                position: 0.0,
                token: None,
                explicit_position: true,
            },
            refinel_core::ResolvedGradientStop {
                light: "#FFE082".to_string(),
                dark: "#4A3A14".to_string(),
                position: 1.0,
                token: None,
                explicit_position: true,
            },
        ],
    };

    // Dashed border over radial gradient: RadialGradient MUST precede StyledBorder.
    let dashed_over_radial = motion_test_props(vec![
        ("bg", radial.clone()),
        ("border", ResolvedPropValue::Number { value: 2.0 }),
        (
            "border-style",
            ResolvedPropValue::Keyword {
                value: "dashed".to_string(),
            },
        ),
    ]);
    assert_eq!(
        decoration_overlay_order(&dashed_over_radial, 0.0, &theme),
        vec![
            DecorationOverlayLayer::RadialGradient,
            DecorationOverlayLayer::StyledBorder,
        ]
    );

    // Dotted per-side border + radial gradient + backdrop-blur: StyledBorder is painted last.
    let dotted_with_blur = motion_test_props(vec![
        ("bg", radial.clone()),
        ("backdrop-blur", ResolvedPropValue::Number { value: 12.0 }),
        ("border-top", ResolvedPropValue::Number { value: 2.0 }),
        (
            "border-style",
            ResolvedPropValue::Keyword {
                value: "dotted".to_string(),
            },
        ),
    ]);
    assert_eq!(
        decoration_overlay_order(&dotted_with_blur, 0.0, &theme),
        vec![
            DecorationOverlayLayer::RadialGradient,
            DecorationOverlayLayer::BackdropBlur,
            DecorationOverlayLayer::StyledBorder,
        ]
    );

    // Solid border uses native GPUI border widths, so only RadialGradient canvas is emitted.
    let solid_over_radial = motion_test_props(vec![
        ("bg", radial),
        ("border", ResolvedPropValue::Number { value: 2.0 }),
    ]);
    assert_eq!(
        decoration_overlay_order(&solid_over_radial, 0.0, &theme),
        vec![DecorationOverlayLayer::RadialGradient]
    );
}

#[test]
fn partial_circular_solid_border_triggers_arc_overlay_at_rest_and_rotated() {
    let theme = ResolvedTheme::for_dark(false);
    let spinner_arc = motion_test_props(vec![
        ("width", ResolvedPropValue::Number { value: 24.0 }),
        ("height", ResolvedPropValue::Number { value: 24.0 }),
        ("radius", ResolvedPropValue::Number { value: 999.0 }),
        ("border", ResolvedPropValue::Number { value: 0.0 }),
        ("border-top", ResolvedPropValue::Number { value: 3.0 }),
        ("border-right", ResolvedPropValue::Number { value: 3.0 }),
    ]);
    assert_eq!(
        decoration_overlay_order(&spinner_arc, 0.0, &theme),
        vec![DecorationOverlayLayer::PartialCircularBorder]
    );
    assert_eq!(
        decoration_overlay_order(&spinner_arc, 120.0, &theme),
        vec![DecorationOverlayLayer::RotatedFillAndBorder]
    );

    // Normal rounded card with a bottom hairline keeps native GPUI border rendering.
    let card_hairline = motion_test_props(vec![
        ("width", ResolvedPropValue::Number { value: 280.0 }),
        ("height", ResolvedPropValue::Number { value: 80.0 }),
        ("radius", ResolvedPropValue::Number { value: 12.0 }),
        ("border-bottom", ResolvedPropValue::Number { value: 1.0 }),
    ]);
    assert!(decoration_overlay_order(&card_hairline, 0.0, &theme).is_empty());

    // Adjacent matching-width sides merge into one continuous arc (including left->top wrap).
    let top_right = circular_border_arc_segments((3.0, 3.0, 0.0, 0.0));
    assert_eq!(top_right.len(), 1);
    assert!((top_right[0].2 - top_right[0].1 - std::f32::consts::PI).abs() < 1e-4);

    let left_top = circular_border_arc_segments((3.0, 0.0, 0.0, 3.0));
    assert_eq!(left_top.len(), 1);
    assert!((left_top[0].2 - left_top[0].1 - std::f32::consts::PI).abs() < 1e-4);

    let uniform = circular_border_arc_segments((2.0, 2.0, 2.0, 2.0));
    assert_eq!(uniform.len(), 1);
    assert!((uniform[0].2 - uniform[0].1 - std::f32::consts::TAU).abs() < 1e-4);

    let opposite = circular_border_arc_segments((3.0, 0.0, 3.0, 0.0));
    assert_eq!(opposite.len(), 2);
}

#[test]
fn hybrid_option_disclosure_header_and_rich_children_flatten_for_edit_mode() {
    let make = |id: &str, kind: &str, children: Vec<RenderNode>| RenderNode {
        id: id.to_string(),
        source_id: None,
        component_name: None,
        kind: kind.to_string(),
        props: Vec::new(),
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        tracks_hover: false,
        tracks_press: false,
        tracks_focus: false,
        children,
    };
    let tree = make(
        "root",
        "vstack",
        vec![
            make(
                "tabs",
                "tabs",
                vec![make(
                    "tab_home",
                    "tab",
                    vec![make("tab_body", "text", vec![])],
                )],
            ),
            make(
                "seg",
                "segmented",
                vec![make(
                    "opt_pro",
                    "option",
                    vec![make("opt_pro_badge", "text", vec![])],
                )],
            ),
            make(
                "disc",
                "disclosure",
                vec![
                    make(
                        "disc_hdr",
                        "disclosure-header",
                        vec![make("disc_title", "text", vec![])],
                    ),
                    make("disc_body", "text", vec![]),
                ],
            ),
            make("tog", "toggle", vec![make("tog_lbl", "text", vec![])]),
        ],
    );

    let mut flat = Vec::new();
    crate::inspector::flatten_nodes(&tree, &mut flat);
    let ids: Vec<&str> = flat.iter().map(|n| n.id.as_str()).collect();
    for expected in [
        "tab_home",
        "tab_body",
        "opt_pro",
        "opt_pro_badge",
        "disc_hdr",
        "disc_title",
        "disc_body",
        "tog_lbl",
    ] {
        assert!(ids.contains(&expected), "missing {expected} in {ids:?}");
    }
}

#[test]
fn prepared_canvas_tree_matches_client_effective_props_triggers_and_fill_width() {
    use refinel_core::RenderNode;
    use refinel_server::ServerMessage;

    let src = r#"(app PreparedTest
  (record Item (id :int) (title :string))
  (screen Home
    (state items (list Item) [(Item :id 1 :title "A") (Item :id 2 :title "B")])
    (action ping [] (set! items items))
    (view
      (vstack :id "root" :width 360
        (button :id "tap_btn" :label "Go" :on-tap (call ping))
        (vstack :id "outer_wrap"
          (box :id "inner_box"
            (text :id "fill_text" :value "hi" :width :fill :animate-on :tap/tap_btn)))
        (for :id "row_loop" [it items] :key (. it id)
          (vstack :id "row_card"
            (text :id "row_label" :value (. it title) :size 14)))))))"#;

    let app = refinel_core::parse_app(src).expect("parse app");
    let rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    let mut client = StudioClientState::new(String::new(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    // Live override on template source_id should propagate to every loop sibling.
    client.set_live_node_override(
        "row_label",
        "size",
        ResolvedPropValue::Number { value: 22.0 },
    );

    let root = &client.snapshot.as_ref().unwrap().tree;
    let prepared = PreparedCanvasTree::build(root, &client, true, None);
    assert!(prepared.has_animation_trigger("tap", "tap_btn"));
    assert!(!prepared.has_animation_trigger("change", "tap_btn"));
    assert!(!prepared.has_overlay_nodes);

    fn assert_tree_matches(
        node: &RenderNode,
        client: &StudioClientState,
        prep: &PreparedCanvasTree,
    ) {
        assert_eq!(
            prep.props_for(node),
            Some(&client.effective_props(node)),
            "props mismatch for node {}",
            node.id
        );
        for child in &node.children {
            assert_tree_matches(child, client, prep);
        }
    }
    assert_tree_matches(root, &client, &prepared);

    let outer = root.find_by_id("outer_wrap").expect("outer_wrap");
    let tap_btn = root.find_by_id("tap_btn").expect("tap_btn");
    assert_eq!(prepared.node_wants_fill_width(outer), Some(true));
    assert_eq!(prepared.node_wants_fill_width(tap_btn), Some(false));
    assert!(subtree_wants_fill_width(&[outer], &client, true));
    assert!(!subtree_wants_fill_width(&[tap_btn], &client, true));

    let row1 = root.find_by_id("row_label#1").expect("row_label#1");
    let row2 = root.find_by_id("row_label#2").expect("row_label#2");
    assert_eq!(
        prepared.props_for(row1).and_then(|p| p.get("size")),
        Some(&ResolvedPropValue::Number { value: 22.0 })
    );
    assert_eq!(
        prepared.props_for(row2).and_then(|p| p.get("size")),
        Some(&ResolvedPropValue::Number { value: 22.0 })
    );
}

#[test]
fn shadow_spread_populates_box_shadow_including_negative_zero_and_positive() {
    let theme = ResolvedTheme::for_dark(false);
    let mut props = HashMap::new();
    props.insert(
        "shadow-spread".to_string(),
        ResolvedPropValue::Number { value: 6.0 },
    );
    let pos = resolve_element_shadows(&props, &theme);
    assert_eq!(pos.len(), 1);
    assert_eq!(f32::from(pos[0].spread_radius), 6.0);

    props.insert(
        "shadow-spread".to_string(),
        ResolvedPropValue::Number { value: -4.0 },
    );
    let neg = resolve_element_shadows(&props, &theme);
    assert_eq!(neg.len(), 1);
    assert_eq!(f32::from(neg[0].spread_radius), -4.0);

    props.insert(
        "shadow-spread".to_string(),
        ResolvedPropValue::Number { value: 0.0 },
    );
    let zero = resolve_element_shadows(&props, &theme);
    assert_eq!(zero.len(), 1);
    assert_eq!(f32::from(zero[0].spread_radius), 0.0);
}

#[test]
fn state_transition_cache_interpolates_visual_props_and_snaps_on_live_override() {
    use refinel_server::ServerMessage;

    let src = r##"(app StateTrTest
  (screen Home
    (state active :bool false)
    (action toggle [] (set! active (not active)))
    (view
      (vstack :id "root"
        (box :id "card" :width 100 :height 60
             :opacity 1.0 :bg "#FFFFFF" :color "#111111" :border 1 :border-color "#CCCCCC"
             :scale 1.0 :rotate 0 :offset-x 0 :offset-y 0 :radius 4
             :shadow-x 0 :shadow-y 2 :shadow-blur 4 :shadow-spread 0
             :transition-duration 200 :transition-easing :ease-out
          (when :active active
            :opacity 0.5 :bg "#000000" :color "#EEEEEE" :border-color "#333333"
            :scale 1.2 :rotate 45 :offset-x 20 :offset-y -10 :radius 20
            :shadow-x 4 :shadow-y 8 :shadow-blur 16 :shadow-spread 6))))))"##;

    let app = refinel_core::parse_app(src).expect("parse app");
    let mut rt = refinel_core::Runtime::new(app).expect("runtime");
    let snap0 = rt.snapshot();
    let mut client = StudioClientState::new(String::new(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap0,
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });

    let mut cache = StateTransitionCache::default();
    let active0 = cache.sync_tree(&client.snapshot.as_ref().unwrap().tree, 0.0, &client, true);
    assert!(!active0, "initial frame should not animate");

    // Trigger state change: active = true
    rt.set_state("active", refinel_core::RuntimeValue::Bool(true))
        .expect("set active");
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: rt.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    let active1 = cache.sync_tree(
        &client.snapshot.as_ref().unwrap().tree,
        100.0,
        &client,
        true,
    );
    assert!(active1, "state change should start transition");

    let card = client
        .snapshot
        .as_ref()
        .unwrap()
        .tree
        .find_by_id("card")
        .expect("card");
    let mid = cache.evaluate_node(card, Some(200.0)).expect("mid frame");
    assert!(
        mid.opacity < 1.0 && mid.opacity > 0.5,
        "opacity={}",
        mid.opacity
    );
    assert!(mid.scale > 1.0 && mid.scale < 1.2, "scale={}", mid.scale);
    assert!(
        mid.rotate > 0.0 && mid.rotate < 45.0,
        "rotate={}",
        mid.rotate
    );
    assert!(
        mid.offset_x > 0.0 && mid.offset_x < 20.0,
        "offset_x={}",
        mid.offset_x
    );
    assert!(
        mid.offset_y < 0.0 && mid.offset_y > -10.0,
        "offset_y={}",
        mid.offset_y
    );
    assert!(mid.corner_radii.0 > 4.0 && mid.corner_radii.0 < 20.0);
    let mid_sh = mid.shadow.expect("mid shadow");
    assert!(mid_sh.spread_radius > 0.0 && mid_sh.spread_radius < 6.0);

    // Completed transition settles and stops requesting frames.
    assert!(!cache.sync_tree(
        &client.snapshot.as_ref().unwrap().tree,
        350.0,
        &client,
        true
    ));
    assert!(cache.evaluate_node(card, Some(350.0)).is_none());

    // Live slider drag override on the inactive base state snaps with zero delay.
    rt.set_state("active", refinel_core::RuntimeValue::Bool(false))
        .expect("reset active");
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: rt.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    assert!(cache.sync_tree(
        &client.snapshot.as_ref().unwrap().tree,
        380.0,
        &client,
        true
    ));
    client.set_live_node_override("card", "opacity", ResolvedPropValue::Number { value: 0.2 });
    assert!(!cache.sync_tree(
        &client.snapshot.as_ref().unwrap().tree,
        400.0,
        &client,
        true
    ));
    let entry = cache.entries.get("card").expect("card entry");
    assert!((entry.target.opacity - 0.2).abs() < 0.001);
    assert!((entry.from.opacity - 0.2).abs() < 0.001);
}

#[test]
fn two_branch_if_transition_swaps_entering_and_exiting_branches_then_cleans_up() {
    use refinel_server::ServerMessage;

    let src = r#"(app IfSwapTest
  (screen Home
    (state flag :bool true)
    (action toggle [] (set! flag (not flag)))
    (view
      (vstack :id "root"
        (if :id "cond" :transition :slide-left :duration 200 flag
          (text :id "branch_a" :value "A")
          (text :id "branch_b" :value "B"))))))"#;

    let app = refinel_core::parse_app(src).expect("parse app");
    let mut rt = refinel_core::Runtime::new(app).expect("runtime");
    let mut client = StudioClientState::new(String::new(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: rt.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });

    let mut cache = IfTransitionCache::default();
    assert!(!cache.sync_tree(&client.snapshot.as_ref().unwrap().tree, 0.0, &client, true));

    // Flip true -> false: branch_a exits, branch_b enters.
    rt.set_state("flag", refinel_core::RuntimeValue::Bool(false))
        .expect("set flag");
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: rt.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    assert!(cache.sync_tree(
        &client.snapshot.as_ref().unwrap().tree,
        100.0,
        &client,
        true
    ));
    let if_node = client
        .snapshot
        .as_ref()
        .unwrap()
        .tree
        .find_by_id("cond")
        .expect("cond");
    match cache.resolve_if_transition_view(if_node, Some(150.0), false) {
        IfTransitionView::Swap {
            entering,
            enter_frame,
            exiting,
            exit_frame,
        } => {
            assert_eq!(entering.id, "branch_b");
            assert_eq!(exiting.id, "branch_a");
            assert!(enter_frame.opacity > 0.0 && enter_frame.opacity < 1.0);
            assert!(exit_frame.opacity > 0.0 && exit_frame.opacity < 1.0);
            assert!(enter_frame.translate_x > 0.0);
            assert!(exit_frame.translate_x > 0.0);
        }
        other => panic!("expected Swap view, got {other:?}"),
    }

    // After duration completes, exiting_child is cleared.
    assert!(!cache.sync_tree(
        &client.snapshot.as_ref().unwrap().tree,
        350.0,
        &client,
        true
    ));
    match cache.resolve_if_transition_view(if_node, Some(350.0), false) {
        IfTransitionView::Single(active, None) => assert_eq!(active.id, "branch_b"),
        other => panic!("expected settled Single(branch_b), got {other:?}"),
    }
    assert!(cache.entries.get("cond").unwrap().exiting_child.is_none());
}

#[test]
fn text_transform_and_icon_gestures_work_as_expected() {
    let mut props = HashMap::new();
    assert_eq!(
        apply_node_text_transform("hello world", &props),
        "hello world"
    );
    props.insert(
        "text-transform".to_string(),
        ResolvedPropValue::Keyword {
            value: "uppercase".to_string(),
        },
    );
    assert_eq!(
        apply_node_text_transform("hello world", &props),
        "HELLO WORLD"
    );
    props.insert(
        "text-transform".to_string(),
        ResolvedPropValue::Keyword {
            value: "lowercase".to_string(),
        },
    );
    assert_eq!(
        apply_node_text_transform("HeLLo WoRLd", &props),
        "hello world"
    );
    props.insert(
        "text-transform".to_string(),
        ResolvedPropValue::Keyword {
            value: "capitalize".to_string(),
        },
    );
    assert_eq!(
        apply_node_text_transform("hello refinel world", &props),
        "Hello Refinel World"
    );

    assert!(supports_run_mode_gestures("icon"));
    assert!(supports_run_mode_gestures("text"));
    assert!(supports_run_mode_gestures("image"));
    assert!(should_dispatch_double_tap("icon", false, 2, true));
    assert!(!should_dispatch_double_tap("icon", true, 2, true));
    assert!(should_start_long_press("icon", false, 1, true));
    assert!(!should_start_long_press("icon", true, 1, true));
}
