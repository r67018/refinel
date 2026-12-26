mod support;

use refinel_parity::TraceStep;
use refinel_parity::layout::{LayoutApp, LayoutSnapshot, NodeRect, TierBSpec};
use std::collections::BTreeMap;
use std::time::Instant;

const VIEWPORT_WIDTH: f64 = support::VIEWPORT_WIDTH;
const VIEWPORT_HEIGHT: f64 = support::VIEWPORT_HEIGHT;

fn studio_txt(name: &str, rfl: &str, steps: Vec<TraceStep>) -> LayoutApp {
    LayoutApp {
        name: name.to_string(),
        rfl: rfl.to_string(),
        steps,
    }
}

fn tier_a_cases() -> Vec<(LayoutApp, f64)> {
    let cases: Vec<(LayoutApp, f64)> = vec![
        (
            studio_txt(
                "a1_stack_margin_padding_gap",
                r##"(app A1
  (state parity_dummy :int 0)
  (screen A1Home
    (view
      (vstack :id "root" :ignores-safe-area true :padding-left 24 :padding-top 18 :padding-right 12 :padding-bottom 14 :gap 10 :bg "#ffffff"
        (box :id "leaf_margin" :width 100 :height 30 :margin 8 :bg "#ef4444")
        (hstack :id "row_pad_margin" :width 360 :height 80 :padding-left 10 :padding-top 8 :padding-right 14 :padding-bottom 6 :margin-left 20 :margin-top 4 :gap 6 :bg "#f1f5f9"
          (box :id "row_a" :width 40 :height 20 :bg "#22c55e")
          (box :id "row_b" :width 60 :height 20 :margin-left 4 :bg "#3b82f6"))
        (vstack :id "col_pad" :width 220 :padding 12 :margin-left 10 :gap 4 :bg "#e2e8f0"
          (box :id "col_a" :width 100 :height 24 :bg "#f59e0b")
          (box :id "col_b" :width 80 :height 24 :margin-top 2 :bg "#8b5cf6"))
        (box :id "border_leaf" :width 90 :height 40 :border 4 :padding-left 10 :padding-top 6 :padding-right 12 :padding-bottom 8 :bg "#fef3c7")))))
"##,
                vec![TraceStep::InspectState],
            ),
            1.5,
        ),
        (
            studio_txt(
                "a2_align_justify",
                r##"(app A2
  (state parity_dummy :int 0)
  (screen A2Home
    (view
      (vstack :id "root" :ignores-safe-area true :gap 6 :padding 10 :bg "#ffffff"
        (vstack :id "v_center" :width 300 :height 80 :align :center :gap 4 :bg "#f8fafc"
          (box :id "vc_a" :width 80 :height 20 :bg "#ef4444")
          (box :id "vc_b" :width 140 :height 20 :bg "#22c55e"))
        (hstack :id "h_row" :width 760 :height 70 :gap 8 :padding 6 :bg "#f1f5f9"
          (vstack :id "v_lead" :width 120 :height 58 :align :leading :bg "#e2e8f0"
            (box :id "vl_a" :width 50 :height 20 :bg "#3b82f6"))
          (vstack :id "v_trail" :width 120 :height 58 :align :trailing :bg "#e2e8f0"
            (box :id "vt_a" :width 50 :height 20 :bg "#f59e0b"))
          (hstack :id "h_center" :width 200 :height 58 :align :center :bg "#e2e8f0"
            (box :id "hc_a" :width 40 :height 20 :bg "#8b5cf6"))
          (hstack :id "h_top" :width 120 :height 58 :align :top :bg "#e2e8f0"
            (box :id "ht_a" :width 40 :height 20 :bg "#14b8a6"))
          (hstack :id "h_bottom" :width 120 :height 58 :align :bottom :bg "#e2e8f0"
            (box :id "hb_a" :width 40 :height 20 :bg "#f43f5e")))
        (hstack :id "j_start" :width 400 :height 50 :justify :start :gap 8 :bg "#f8fafc"
          (box :id "js_a" :width 40 :height 24 :bg "#ef4444")
          (box :id "js_b" :width 40 :height 24 :bg "#22c55e"))
        (hstack :id "j_center" :width 400 :height 50 :justify :center :gap 8 :bg "#f8fafc"
          (box :id "jc_a" :width 40 :height 24 :bg "#ef4444")
          (box :id "jc_b" :width 60 :height 24 :bg "#22c55e"))
        (hstack :id "j_end" :width 400 :height 50 :justify :end :gap 8 :bg "#f8fafc"
          (box :id "je_a" :width 40 :height 24 :bg "#ef4444")
          (box :id "je_b" :width 60 :height 24 :bg "#22c55e"))
        (hstack :id "j_between" :width 400 :height 50 :justify :space-between :bg "#f8fafc"
          (box :id "jb_a" :width 40 :height 24 :bg "#ef4444")
          (box :id "jb_b" :width 40 :height 24 :bg "#22c55e"))
        (hstack :id "j_around" :width 400 :height 50 :justify :space-around :bg "#f8fafc"
          (box :id "ja_a" :width 40 :height 24 :bg "#ef4444")
          (box :id "ja_b" :width 40 :height 24 :bg "#22c55e"))
        (hstack :id "j_even" :width 400 :height 50 :justify :space-evenly :bg "#f8fafc"
          (box :id "jv_a" :width 40 :height 24 :bg "#ef4444")
          (box :id "jv_b" :width 40 :height 24 :bg "#22c55e"))))))
"##,
                vec![TraceStep::InspectState],
            ),
            1.5,
        ),
        (
            studio_txt(
                "a3_flex_spacer",
                r##"(app A3
  (state parity_dummy :int 0)
  (screen A3Home
    (view
      (vstack :id "root" :ignores-safe-area true :padding 20 :gap 12 :bg "#ffffff"
        (hstack :id "flex_row" :width 600 :height 90 :gap 8 :padding 10 :bg "#f1f5f9"
          (box :id "f_one" :flex 1 :height 40 :bg "#ef4444")
          (box :id "f_two" :flex 2 :height 40 :bg "#22c55e")
          (box :id "f_three" :flex 1 :height 40 :bg "#3b82f6"))
        (hstack :id "spacer_row" :width 500 :height 60 :bg "#e2e8f0"
          (box :id "sp_left" :width 80 :height 30 :bg "#f59e0b")
          (spacer :id "sp_mid" :height 30)
          (box :id "sp_right" :width 60 :height 30 :bg "#8b5cf6"))
        (vstack :id "flex_col" :width 240 :height 200 :gap 6 :bg "#f8fafc"
          (box :id "fc_top" :width 160 :height 40 :bg "#14b8a6")
          (box :id "fc_grow" :flex 1 :width 120 :bg "#f43f5e")
          (box :id "fc_bottom" :width 120 :height 30 :bg "#64748b"))))))
"##,
                vec![TraceStep::InspectState],
            ),
            1.5,
        ),
        (
            studio_txt(
                "a4_percent_fill",
                r##"(app A4
  (state parity_dummy :int 0)
  (screen A4Home
    (view
      (vstack :id "root" :ignores-safe-area true :width :fill :height :fill :padding 20 :gap 8 :bg "#ffffff"
        (box :id "pct_half" :width 50% :height 40 :bg "#ef4444")
        (vstack :id "fill_col" :width :fill :height 100 :padding 8 :gap 4 :bg "#f1f5f9"
          (box :id "fill_child" :width :fill :height 20 :bg "#22c55e")
          (box :id "fill_child2" :width :fill :height :fill :bg "#3b82f6"))
        (hstack :id "fill_row" :width :fill :height 70 :padding 10 :gap 6 :bg "#e2e8f0"
          (box :id "fill_row_a" :width :fill :height 30 :bg "#f59e0b")
          (box :id "fill_row_b" :width 80 :height :fill :bg "#8b5cf6"))
        (box :id "pct_host" :width 300 :height 280 :padding 8 :bg "#f8fafc"
          (box :id "pct_height" :width 120 :height 25% :bg "#14b8a6"))))))
"##,
                vec![TraceStep::InspectState],
            ),
            2.0,
        ),
        (
            studio_txt(
                "a5_constraints_aspect",
                r##"(app A5
  (state parity_dummy :int 0)
  (screen A5Home
    (view
      (vstack :id "root" :ignores-safe-area true :padding 20 :gap 10 :bg "#ffffff"
        (box :id "min_w_box" :width 40 :min-width 140 :height 30 :bg "#ef4444")
        (box :id "max_w_box" :width 300 :max-width 120 :height 30 :bg "#22c55e")
        (box :id "min_h_box" :width 80 :height 20 :min-height 70 :bg "#3b82f6")
        (box :id "max_h_box" :width 80 :height 120 :max-height 50 :bg "#f59e0b")
        (box :id "aspect_w" :width 160 :aspect-ratio "16:9" :bg "#8b5cf6")
        (box :id "aspect_h" :height 90 :aspect-ratio "16:9" :bg "#14b8a6")))))
"##,
                vec![TraceStep::InspectState],
            ),
            1.5,
        ),
        (
            studio_txt(
                "a6_box_anchors_offsets",
                r##"(app A6
  (state parity_dummy :int 0)
  (screen A6Home
    (view
      (vstack :id "root" :ignores-safe-area true :padding 16 :gap 8 :bg "#ffffff"
        (hstack :id "anchor_row1" :gap 8
          (box :id "b_tl" :width 120 :height 80 :align :top-leading :bg "#f1f5f9"
            (box :id "c_tl" :width 30 :height 20 :bg "#ef4444"))
          (box :id "b_t" :width 120 :height 80 :align :top :bg "#f1f5f9"
            (box :id "c_t" :width 30 :height 20 :bg "#22c55e"))
          (box :id "b_tr" :width 120 :height 80 :align :top-trailing :bg "#f1f5f9"
            (box :id "c_tr" :width 30 :height 20 :bg "#3b82f6"))
          (box :id "b_l" :width 120 :height 80 :align :leading :bg "#f1f5f9"
            (box :id "c_l" :width 30 :height 20 :bg "#f59e0b")))
        (hstack :id "anchor_row2" :gap 8
          (box :id "b_c" :width 120 :height 80 :align :center :bg "#f1f5f9"
            (box :id "c_c" :width 30 :height 20 :bg "#8b5cf6"))
          (box :id "b_r" :width 120 :height 80 :align :trailing :bg "#f1f5f9"
            (box :id "c_r" :width 30 :height 20 :bg "#14b8a6"))
          (box :id "b_bl" :width 120 :height 80 :align :bottom-leading :bg "#f1f5f9"
            (box :id "c_bl" :width 30 :height 20 :bg "#f43f5e"))
          (box :id "b_b" :width 120 :height 80 :align :bottom :bg "#f1f5f9"
            (box :id "c_b" :width 30 :height 20 :bg "#64748b"))
          (box :id "b_br" :width 120 :height 80 :align :bottom-trailing :bg "#f1f5f9"
            (box :id "c_br" :width 30 :height 20 :bg "#0ea5e9")))
        (box :id "offset_host" :width 200 :height 90 :padding 10 :bg "#e2e8f0"
          (box :id "offset_child" :width 60 :height 30 :offset-x 15 :offset-y -8 :bg "#d946ef"))))))
"##,
                vec![TraceStep::InspectState],
            ),
            1.5,
        ),
        (
            studio_txt(
                "a7_grid",
                r##"(app A7
  (state parity_dummy :int 0)
  (screen A7Home
    (view
      (vstack :id "root" :ignores-safe-area true :padding 16 :bg "#ffffff"
        (grid :id "grid_main" :columns 3 :column-gap 8 :row-gap 12 :padding 10 :bg "#f1f5f9"
          (box :id "g1" :width 100 :height 40 :bg "#ef4444")
          (box :id "g2" :width 80 :height 40 :bg "#22c55e")
          (box :id "g3" :width 60 :height 40 :bg "#3b82f6")
          (box :id "g4" :width 100 :height 50 :bg "#f59e0b")
          (box :id "g5" :width 90 :height 50 :bg "#8b5cf6"))))))
"##,
                vec![TraceStep::InspectState],
            ),
            1.5,
        ),
        (
            studio_txt(
                "a8_for_if_switch",
                r##"(app A8
  (state parity_dummy :int 0)
  (state show_alt :bool false)
  (state items (list :string) ["A" "B" "C"])
  (action toggle_alt [] (set! show_alt (not show_alt)))
  (screen A8Home
    (view
      (vstack :id "root" :ignores-safe-area true :padding 16 :gap 6 :bg "#ffffff"
        (button :id "toggle_btn" :label "T" :font "RefinelAhem" :size 16 :color "#ffffff" :bg "#3b82f6" :width 120 :height 32 :padding 0 :on-tap (call toggle_alt))
        (if :id "branch_if" show_alt
          (box :id "branch_a" :width 220 :height 60 :bg "#22c55e")
          (box :id "branch_b" :width 260 :height 60 :bg "#ef4444"))
        (for :id "items_loop" [item items] :key item
          (box :id "item_box" :width 140 :height 24 :margin-bottom 4 :bg "#f59e0b"
            (text :id "item_label" :value item :font "RefinelAhem" :size 12 :color "#000000")))))))
"##,
                vec![
                    TraceStep::InspectState,
                    TraceStep::Tap {
                        node_id: "toggle_btn".into(),
                    },
                ],
            ),
            1.5,
        ),
        (
            studio_txt(
                "a9_ahem_text",
                r##"(app A9
  (state parity_dummy :int 0)
  (screen A9Home
    (view
      (vstack :id "root" :ignores-safe-area true :padding 20 :gap 8 :align :top-leading :bg "#ffffff"
        (text :id "t_auto" :value "ABCD" :font "RefinelAhem" :size 16 :color "#000000")
        (text :id "t_fixed" :value "ABCDEFGH" :font "RefinelAhem" :size 16 :width 128 :color "#000000")
        (text :id "t_nowrap" :value "ABCD" :font "RefinelAhem" :size 16 :width 40 :wrap :nowrap :color "#000000")
        (text :id "t_big" :value "AB" :font "RefinelAhem" :size 24 :color "#000000")
        (vstack :id "wrap_holder" :width 200 :height 100 :padding 10 :align :center :bg "#f1f5f9"
          (text :id "t_centered" :value "XYZ" :font "RefinelAhem" :size 20 :color "#000000"))))))
"##,
                vec![TraceStep::InspectState],
            ),
            1.5,
        ),
        (
            studio_txt(
                "a10_zstack_offsets",
                r##"(app A10
  (state parity_dummy :int 0)
  (screen A10Home
    (view
      (vstack :id "root" :ignores-safe-area true :padding 16 :gap 8 :bg "#ffffff"
        (zstack :id "z_host" :width 300 :height 160 :align :center :bg "#f1f5f9"
          (box :id "z_back" :width 200 :height 100 :bg "#e2e8f0")
          (box :id "z_front" :width 80 :height 40 :offset-x 20 :offset-y 10 :bg "#ef4444"))
        (box :id "z_anchor_host" :width 280 :height 100 :align :bottom-trailing :padding 10 :bg "#f8fafc"
          (box :id "z_anchor_child" :width 50 :height 30 :bg "#22c55e"))))))
"##,
                vec![TraceStep::InspectState],
            ),
            1.5,
        ),
    ];
    cases
}

fn tier_b_layout_apps() -> Vec<LayoutApp> {
    vec![
        studio_txt(
            "b1_form_controls_center",
            r##"(app B1
  (state b1_dummy :int 0)
  (state b1_name :string "")
  (state b1_agree :bool false)
  (state b1_notify :bool true)
  (state b1_volume :float 0.5)
  (state b1_choice :string "A")
  (state b1_seg :string "One")
  (state b1_qty :int 1)
  (state b1_saves :int 0)
  (action b1_save_action [] (set! b1_saves (+ b1_saves 1)))
  (screen B1Home
    (view
      (vstack :id "b1_root" :ignores-safe-area true :width :fill :height :fill :padding 20 :gap 8 :align :center :bg "#ffffff"
        (text :id "b1_title" :value "Account" :font "RefinelAhem" :size 16 :color "#000000")
        (text-field :id "b1_name" :bind b1_name :placeholder "Name" :width 240)
        (checkbox :id "b1_agree" :label "Agree" :bind b1_agree)
        (toggle :id "b1_notify" :label "Notify" :bind b1_notify)
        (button :id "b1_save" :label "Save" :font "RefinelAhem" :size 16 :on-tap (call b1_save_action))
        (progress :id "b1_progress" :value 0.5 :max 1.0 :width 240)
        (slider :id "b1_slider" :bind b1_volume :min 0 :max 1 :width 260)
        (select :id "b1_select" :bind b1_choice :options ["A" "B"] :width 220)
        (segmented :id "b1_seg" :bind b1_seg :options ["One" "Two"] :width 220)
        (stepper :id "b1_step" :label "Qty" :bind b1_qty :min 0 :max 5 :width 220)))))
"##,
            vec![TraceStep::InspectState],
        ),
        studio_txt(
            "b2_hstack_align_controls",
            r##"(app B2
  (state b2_dummy :int 0)
  (state b2_checked :bool false)
  (state b2_enabled :bool true)
  (screen B2Home
    (view
      (vstack :id "b2_root" :ignores-safe-area true :width :fill :height :fill :padding 20 :gap 12 :align :center :bg "#ffffff"
        (hstack :id "b2_row_center" :width 700 :height 72 :gap 12 :align :center :padding 8 :bg "#f1f5f9"
          (button :id "b2_btn_a" :label "A" :font "RefinelAhem" :size 16)
          (button :id "b2_btn_b" :label "Long Label" :font "RefinelAhem" :size 16)
          (checkbox :id "b2_check" :label "Check" :bind b2_checked)
          (toggle :id "b2_toggle" :label "Toggle" :bind b2_enabled))
        (hstack :id "b2_row_top" :width 700 :height 72 :gap 12 :align :top :padding 8 :bg "#f8fafc"
          (box :id "b2_top_box" :width 60 :height 24 :bg "#ef4444")
          (button :id "b2_top_btn" :label "Top" :font "RefinelAhem" :size 16))
        (hstack :id "b2_row_bottom" :width 700 :height 72 :gap 12 :align :bottom :padding 8 :bg "#f8fafc"
          (box :id "b2_bottom_box" :width 60 :height 24 :bg "#22c55e")
          (button :id "b2_bottom_btn" :label "Bottom" :font "RefinelAhem" :size 16))
        (hstack :id "b2_row_left" :width 700 :height 72 :gap 12 :align :leading :padding 8 :bg "#f1f5f9"
          (text :id "b2_left_text" :value "Left" :font "RefinelAhem" :size 16 :color "#000000")
          (button :id "b2_left_btn" :label "Side" :font "RefinelAhem" :size 16))))))
"##,
            vec![TraceStep::InspectState],
        ),
        studio_txt(
            "b3_choice_controls_center",
            r##"(app B3
  (state b3_dummy :int 0)
  (state b3_choice :string "Red")
  (state b3_seg :string "S")
  (state b3_radio :string "X")
  (state b3_qty :int 2)
  (state b3_expanded :bool false)
  (state b3_due :string "2026-06-15")
  (state b3_pw :string "")
  (screen B3Home
    (view
      (vstack :id "b3_root" :ignores-safe-area true :width :fill :height :fill :padding 20 :gap 8 :align :center :bg "#ffffff"
        (select :id "b3_select" :bind b3_choice :options ["Red" "Green"] :width 220)
        (segmented :id "b3_seg" :bind b3_seg :options ["S" "M" "L"] :width 240)
        (radio-group :id "b3_radio" :bind b3_radio :options ["X" "Y" "Z"] :direction :vertical :gap 6)
        (stepper :id "b3_step" :label "Count" :bind b3_qty :min 0 :max 10 :width 220)
        (disclosure :id "b3_disc" :bind b3_expanded :label "More" :gap 8 :width 280
          (text :id "b3_detail" :value "Detail" :font "RefinelAhem" :size 16 :color "#000000"))
        (date-picker :id "b3_date" :bind b3_due :placeholder "Due" :width 220)
        (password-field :id "b3_pw" :bind b3_pw :placeholder "PIN" :width 220)))))
"##,
            vec![TraceStep::InspectState],
        ),
        studio_txt(
            "b4_progress_tabs_center",
            r##"(app B4
  (state b4_dummy :int 0)
  (state b4_done :float 0.6)
  (state b4_tab :string "one")
  (screen B4Home
    (view
      (vstack :id "b4_root" :ignores-safe-area true :width :fill :height :fill :padding 20 :gap 10 :align :center :bg "#ffffff"
        (progress :id "b4_progress" :value b4_done :max 1.0 :width 260)
        (tabs :id "b4_tabs" :bind b4_tab :position :top :width 360
          (tab :id "b4_tab_one" :value "one" :label "One"
            (text :id "b4_body_one" :value "First" :font "RefinelAhem" :size 16 :color "#000000"))
          (tab :id "b4_tab_two" :value "two" :label "Two"
            (text :id "b4_body_two" :value "Second" :font "RefinelAhem" :size 16 :color "#000000")))))))
"##,
            vec![TraceStep::InspectState],
        ),
    ]
}

fn tier_b_specs() -> Vec<(&'static str, TierBSpec)> {
    use refinel_parity::layout::{ParentRelation, StackSpec};
    vec![
        (
            "b1_form_controls_center",
            TierBSpec {
                viewport_width: VIEWPORT_WIDTH,
                viewport_height: VIEWPORT_HEIGHT,
                root_id: "b1_root".into(),
                parents: vec![ParentRelation::new(
                    "b1_root",
                    &[
                        "b1_title",
                        "b1_name",
                        "b1_agree",
                        "b1_notify",
                        "b1_save",
                        "b1_progress",
                        "b1_slider",
                        "b1_select",
                        "b1_seg",
                        "b1_step",
                    ],
                )],
                stacks: vec![
                    StackSpec::vstack(
                        "b1_root",
                        &[
                            "b1_title",
                            "b1_name",
                            "b1_agree",
                            "b1_notify",
                            "b1_save",
                            "b1_progress",
                            "b1_slider",
                            "b1_select",
                            "b1_seg",
                            "b1_step",
                        ],
                        8.0,
                    )
                    .align("center")
                    .insets(20.0, 20.0, 20.0, 20.0),
                ],
            },
        ),
        (
            "b2_hstack_align_controls",
            TierBSpec {
                viewport_width: VIEWPORT_WIDTH,
                viewport_height: VIEWPORT_HEIGHT,
                root_id: "b2_root".into(),
                parents: vec![
                    ParentRelation::new(
                        "b2_root",
                        &[
                            "b2_row_center",
                            "b2_row_top",
                            "b2_row_bottom",
                            "b2_row_left",
                        ],
                    ),
                    ParentRelation::new(
                        "b2_row_center",
                        &["b2_btn_a", "b2_btn_b", "b2_check", "b2_toggle"],
                    ),
                    ParentRelation::new("b2_row_top", &["b2_top_box", "b2_top_btn"]),
                    ParentRelation::new("b2_row_bottom", &["b2_bottom_box", "b2_bottom_btn"]),
                    ParentRelation::new("b2_row_left", &["b2_left_text", "b2_left_btn"]),
                ],
                stacks: vec![
                    StackSpec::vstack(
                        "b2_root",
                        &[
                            "b2_row_center",
                            "b2_row_top",
                            "b2_row_bottom",
                            "b2_row_left",
                        ],
                        12.0,
                    )
                    .align("center")
                    .insets(20.0, 20.0, 20.0, 20.0),
                    StackSpec::hstack(
                        "b2_row_center",
                        &["b2_btn_a", "b2_btn_b", "b2_check", "b2_toggle"],
                        12.0,
                    )
                    .align("center")
                    .insets(8.0, 8.0, 8.0, 8.0),
                    StackSpec::hstack("b2_row_top", &["b2_top_box", "b2_top_btn"], 12.0)
                        .align("top")
                        .insets(8.0, 8.0, 8.0, 8.0),
                    StackSpec::hstack("b2_row_bottom", &["b2_bottom_box", "b2_bottom_btn"], 12.0)
                        .align("bottom")
                        .insets(8.0, 8.0, 8.0, 8.0),
                    StackSpec::hstack("b2_row_left", &["b2_left_text", "b2_left_btn"], 12.0)
                        .align("center")
                        .insets(8.0, 8.0, 8.0, 8.0),
                ],
            },
        ),
        (
            "b3_choice_controls_center",
            TierBSpec {
                viewport_width: VIEWPORT_WIDTH,
                viewport_height: VIEWPORT_HEIGHT,
                root_id: "b3_root".into(),
                parents: vec![ParentRelation::new(
                    "b3_root",
                    &[
                        "b3_select",
                        "b3_seg",
                        "b3_radio",
                        "b3_step",
                        "b3_disc",
                        "b3_date",
                        "b3_pw",
                    ],
                )],
                stacks: vec![
                    StackSpec::vstack(
                        "b3_root",
                        &[
                            "b3_select",
                            "b3_seg",
                            "b3_radio",
                            "b3_step",
                            "b3_disc",
                            "b3_date",
                            "b3_pw",
                        ],
                        8.0,
                    )
                    .align("center")
                    .insets(20.0, 20.0, 20.0, 20.0),
                ],
            },
        ),
        (
            "b4_progress_tabs_center",
            TierBSpec {
                viewport_width: VIEWPORT_WIDTH,
                viewport_height: VIEWPORT_HEIGHT,
                root_id: "b4_root".into(),
                parents: vec![
                    ParentRelation::new("b4_root", &["b4_progress", "b4_tabs"]),
                    ParentRelation::new("b4_tabs", &["b4_tab_one", "b4_tab_two", "b4_body_one"]),
                ],
                stacks: vec![
                    StackSpec::vstack("b4_root", &["b4_progress", "b4_tabs"], 10.0)
                        .align("center")
                        .insets(20.0, 20.0, 20.0, 20.0),
                ],
            },
        ),
    ]
}

#[test]
fn layout_parity_batch_tier_a_and_b() {
    let started = Instant::now();
    let tier_a = tier_a_cases();
    let tier_b_apps = tier_b_layout_apps();
    let mut all_cases: Vec<LayoutApp> = tier_a.iter().map(|(c, _)| c.clone()).collect();
    all_cases.extend(tier_b_apps.clone());
    let apps: Vec<_> = all_cases
        .iter()
        .map(|c| {
            let app =
                refinel_core::parse_app(&c.rfl).unwrap_or_else(|e| panic!("{}: {e:?}", c.name));
            for target in [
                None,
                Some(refinel_core::TargetId::SwiftUi),
                Some(refinel_core::TargetId::Compose),
            ] {
                let report = refinel_core::verify_app_for_target(&c.rfl, &app, target);
                assert!(
                    report.valid,
                    "{} must verify for {target:?}: {:?}",
                    c.name, report.diagnostics
                );
            }
            app
        })
        .collect();

    let batch =
        support::run_layout_native_batch(&all_cases, &apps, VIEWPORT_WIDTH, VIEWPORT_HEIGHT);
    let studio_time = batch.studio_time;
    let swift_time = batch.swift_time;
    let compose_time = batch.compose_time;
    if batch.skipped {
        eprintln!(
            "layout_parity skipped native tests; studio={studio_time:?}, cases={}",
            all_cases.len()
        );
        return;
    }

    let studio_cases = support::parse_layout_case_output("studio", &batch.studio);
    let swift_cases = support::parse_layout_case_output("swift", &batch.swift);
    let compose_cases = support::parse_layout_case_output("compose", &batch.compose);

    // Tier A: full three-way coordinate parity within ±1.5pt (2.0pt rounding cap).
    for (case, tolerance) in &tier_a {
        for step in 0..case.steps.len() {
            let mut snaps = BTreeMap::new();
            snaps.insert(
                "studio".to_string(),
                studio_cases
                    .get(&case.name)
                    .unwrap_or_else(|| panic!("missing studio case {}", case.name))[step]
                    .clone(),
            );
            snaps.insert(
                "swift".to_string(),
                swift_cases
                    .get(&case.name)
                    .unwrap_or_else(|| panic!("missing swift case {}", case.name))[step]
                    .clone(),
            );
            snaps.insert(
                "compose".to_string(),
                compose_cases
                    .get(&case.name)
                    .unwrap_or_else(|| panic!("missing compose case {}", case.name))[step]
                    .clone(),
            );
            let max_delta =
                refinel_parity::layout::verify_tier_a_step(&case.name, step, &snaps, *tolerance)
                    .unwrap_or_else(|errs| panic!("Tier A mismatch:\n{}", errs.join("\n")));
            assert!(max_delta <= *tolerance);
        }
    }

    // Tier B: exact ids/state/topology plus per-environment geometric invariants.
    for (name, spec) in tier_b_specs() {
        let mut snaps = BTreeMap::new();
        snaps.insert(
            "studio".to_string(),
            studio_cases
                .get(name)
                .unwrap_or_else(|| panic!("missing studio case {name}"))[0]
                .clone(),
        );
        snaps.insert(
            "swift".to_string(),
            swift_cases
                .get(name)
                .unwrap_or_else(|| panic!("missing swift case {name}"))[0]
                .clone(),
        );
        snaps.insert(
            "compose".to_string(),
            compose_cases
                .get(name)
                .unwrap_or_else(|| panic!("missing compose case {name}"))[0]
                .clone(),
        );
        refinel_parity::layout::verify_common_step(name, 0, &snaps)
            .unwrap_or_else(|errs| panic!("Tier B common mismatch:\n{}", errs.join("\n")));
        refinel_parity::layout::verify_tier_b_topology(name, &spec, &snaps)
            .unwrap_or_else(|errs| panic!("Tier B topology mismatch:\n{}", errs.join("\n")));
        for (env, snap) in &snaps {
            refinel_parity::layout::verify_tier_b_env(name, env, &spec, snap)
                .unwrap_or_else(|errs| panic!("Tier B invariant mismatch:\n{}", errs.join("\n")));
        }
    }

    let total = started.elapsed();
    eprintln!(
        "layout_parity batch timings ({} cases, {} steps): studio_process={studio_time:?}, swift_compile+run={swift_time:?}, compose_compile+run={compose_time:?}, total={total:?}",
        all_cases.len(),
        all_cases.iter().map(|c| c.steps.len()).sum::<usize>(),
    );
}

fn synthetic_rects(entries: &[(&str, f64, f64, f64, f64)]) -> BTreeMap<String, NodeRect> {
    entries
        .iter()
        .map(|(id, x, y, w, h)| ((*id).to_string(), NodeRect::new(*x, *y, *w, *h)))
        .collect()
}

fn synthetic_snapshot(rects: BTreeMap<String, NodeRect>) -> LayoutSnapshot {
    LayoutSnapshot {
        step: 0,
        state: BTreeMap::new(),
        rects,
    }
}

#[test]
fn fault_injection_tier_a_detects_flex_distribution_and_center_shift() {
    let base = synthetic_snapshot(synthetic_rects(&[
        ("root", 0.0, 0.0, 400.0, 200.0),
        ("flex_a", 10.0, 10.0, 95.0, 40.0),
        ("flex_b", 113.0, 10.0, 190.0, 40.0),
        ("centered", 150.0, 80.0, 100.0, 30.0),
    ]));
    let mut snaps = BTreeMap::new();
    snaps.insert("swift".to_string(), base.clone());
    snaps.insert("compose".to_string(), base.clone());
    snaps.insert("studio".to_string(), base.clone());
    refinel_parity::layout::verify_tier_a_step("ok", 0, &snaps, 1.5)
        .expect("baseline synthetic layout must pass");

    // Fault 1: flex distribution drift (one flex item 12pt too narrow).
    let mut drifted = base.clone();
    drifted.rects.get_mut("flex_b").unwrap().width = 178.0;
    let mut snaps_drift = snaps.clone();
    snaps_drift.insert("compose".to_string(), drifted);
    let errs = refinel_parity::layout::verify_tier_a_step("flex_drift", 0, &snaps_drift, 1.5)
        .expect_err("flex distribution drift must fail Tier A");
    assert!(
        errs.iter()
            .any(|e| e.contains("flex_b") && e.contains("width"))
    );

    // Fault 2: :align :center child center shifted by 6pt.
    let mut shifted = base.clone();
    shifted.rects.get_mut("centered").unwrap().x = 144.0;
    let mut snaps_shift = snaps.clone();
    snaps_shift.insert("swift".to_string(), shifted);
    let errs = refinel_parity::layout::verify_tier_a_step("center_shift", 0, &snaps_shift, 1.5)
        .expect_err("center shift must fail Tier A");
    assert!(
        errs.iter()
            .any(|e| e.contains("centered") && e.contains("x"))
    );

    // Fault 3: missing displayed node id.
    let mut missing = base.clone();
    missing.rects.remove("centered");
    let mut snaps_missing = snaps;
    snaps_missing.insert("studio".to_string(), missing);
    assert!(
        refinel_parity::layout::verify_tier_a_step("missing_id", 0, &snaps_missing, 1.5).is_err()
    );
}

fn fault_spec() -> TierBSpec {
    use refinel_parity::layout::{ParentRelation, StackSpec};
    TierBSpec {
        viewport_width: 400.0,
        viewport_height: 300.0,
        root_id: "root".into(),
        parents: vec![ParentRelation::new("root", &["a", "b"])],
        stacks: vec![
            StackSpec::vstack("root", &["a", "b"], 8.0)
                .align("center")
                .insets(10.0, 10.0, 10.0, 10.0),
        ],
    }
}

fn fault_base_rects() -> BTreeMap<String, NodeRect> {
    synthetic_rects(&[
        ("root", 0.0, 0.0, 400.0, 300.0),
        ("a", 150.0, 10.0, 100.0, 40.0),
        ("b", 140.0, 58.0, 120.0, 40.0),
    ])
}

#[test]
fn fault_injection_tier_b_detects_collapse_overflow_overlap_and_center_drift() {
    let spec = fault_spec();
    let env = "studio";
    let ok = synthetic_snapshot(fault_base_rects());
    refinel_parity::layout::verify_tier_b_env("ok", env, &spec, &ok)
        .expect("baseline fabricated layout must satisfy all invariants");

    // Fault 1: zero collapse.
    let mut collapsed = fault_base_rects();
    collapsed.get_mut("b").unwrap().width = 0.0;
    let errs = refinel_parity::layout::verify_tier_b_env(
        "collapse",
        env,
        &spec,
        &synthetic_snapshot(collapsed),
    )
    .expect_err("zero collapsed node must fail Tier B");
    assert!(
        errs.iter()
            .any(|e| e.contains("collapsed") && e.contains("'b'"))
    );

    // Fault 2: 10pt overflow beyond parent surface.
    let mut overflow = fault_base_rects();
    let b = overflow.get_mut("b").unwrap();
    b.x = 300.0;
    b.width = 120.0; // right = 420 > root right 400
    let errs = refinel_parity::layout::verify_tier_b_env(
        "overflow",
        env,
        &spec,
        &synthetic_snapshot(overflow),
    )
    .expect_err("10pt parent overflow must fail Tier B");
    assert!(
        errs.iter()
            .any(|e| e.contains("overflows parent") && e.contains("'b'"))
    );

    // Fault 3: sibling overlap in vstack.
    let mut overlap = fault_base_rects();
    let b = overlap.get_mut("b").unwrap();
    b.y = 48.0; // previous bottom 50 + gap 8 > 48
    let errs = refinel_parity::layout::verify_tier_b_env(
        "overlap",
        env,
        &spec,
        &synthetic_snapshot(overlap),
    )
    .expect_err("overlapping stack siblings must fail Tier B");
    assert!(
        errs.iter()
            .any(|e| e.contains("overlap") && e.contains("'a'"))
    );

    // Fault 4: :align :center drift (child mid_x differs from parent content mid_x).
    let mut drifted = fault_base_rects();
    drifted.get_mut("a").unwrap().x = 80.0; // mid_x = 130, content center = 200
    let errs = refinel_parity::layout::verify_tier_b_env(
        "center_drift",
        env,
        &spec,
        &synthetic_snapshot(drifted),
    )
    .expect_err("align center drift must fail Tier B");
    assert!(
        errs.iter()
            .any(|e| e.contains("align center") && e.contains("'a'"))
    );
}
