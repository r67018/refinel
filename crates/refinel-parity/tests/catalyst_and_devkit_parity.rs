mod support;

use refinel_core::ast::App;
use refinel_parity::layout::{
    CoreLayoutStep, LayoutApp, LayoutSnapshot, NodeRect, run_core_layout_steps, verify_auto_step,
};
use refinel_parity::{TraceApp, TraceStep};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const VIEWPORT_WIDTH: f64 = support::VIEWPORT_WIDTH;
const VIEWPORT_HEIGHT: f64 = support::VIEWPORT_HEIGHT;

static TEST_BATCH_LOCK: Mutex<()> = Mutex::new(());

fn lock_batch() -> std::sync::MutexGuard<'static, ()> {
    TEST_BATCH_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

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

struct LayoutBatchAll {
    studio: BTreeMap<String, Vec<LayoutSnapshot>>,
    swift: BTreeMap<String, Vec<LayoutSnapshot>>,
    compose: BTreeMap<String, Vec<LayoutSnapshot>>,
    catalyst: BTreeMap<String, Vec<LayoutSnapshot>>,
    swift_devkit: BTreeMap<String, BTreeMap<String, NodeRect>>,
    android_devkit: BTreeMap<String, BTreeMap<String, NodeRect>>,
    timings: String,
}

fn run_all_layout_renderers(
    cases: &[LayoutApp],
    apps: &[App],
    devkit_snapshots: &[(String, serde_json::Value)],
) -> LayoutBatchAll {
    let skipped = support::allow_skip_native_tests();
    let started = Instant::now();
    std::thread::scope(|scope| {
        let studio_handle = scope.spawn(|| {
            let t = Instant::now();
            let out = support::run_studio_layout_batch(cases);
            (out, t.elapsed())
        });
        let swift_handle = scope.spawn(|| {
            if skipped {
                return (String::new(), Duration::ZERO);
            }
            let t = Instant::now();
            let out = support::parity_swift::run_swift_layout_batch(
                cases,
                apps,
                VIEWPORT_WIDTH,
                VIEWPORT_HEIGHT,
            )
            .unwrap_or_else(|| panic!("swiftc unavailable for layout parity batch"))
            .unwrap_or_else(|e| panic!("{e}"));
            (out, t.elapsed())
        });
        let compose_handle = scope.spawn(|| {
            if skipped {
                return (String::new(), Duration::ZERO);
            }
            let t = Instant::now();
            let (sources, test_src) = support::parity_compose::build_compose_layout_sources(
                cases,
                apps,
                VIEWPORT_WIDTH,
                VIEWPORT_HEIGHT,
            )
            .unwrap_or_else(|e| panic!("{e}"));
            let out = support::compose_typecheck::try_run_compose_parity_batch(
                &sources,
                "refinel.parity.layoutbatch.LayoutParityHarnessTest",
                &test_src,
                "layout_parity",
            )
            .unwrap_or_else(|| panic!("Compose Robolectric batch unavailable"))
            .unwrap_or_else(|e| panic!("{e}"));
            (out, t.elapsed())
        });
        let catalyst_handle = scope.spawn(|| {
            if skipped {
                return (String::new(), Duration::ZERO);
            }
            let t = Instant::now();
            let out = support::parity_catalyst::run_catalyst_layout_batch(
                cases,
                apps,
                VIEWPORT_WIDTH,
                VIEWPORT_HEIGHT,
            )
            .unwrap_or_else(|| panic!("Mac Catalyst swiftc unavailable"))
            .unwrap_or_else(|e| panic!("{e}"));
            (out, t.elapsed())
        });
        let swift_devkit_handle = scope.spawn(|| {
            if skipped {
                return (String::new(), Duration::ZERO);
            }
            let t = Instant::now();
            let out = support::parity_devkit::run_swift_devkit_layout_batch(
                devkit_snapshots,
                VIEWPORT_WIDTH,
                VIEWPORT_HEIGHT,
            )
            .unwrap_or_else(|| panic!("swiftc unavailable for Swift DevKit batch"))
            .unwrap_or_else(|e| panic!("{e}"));
            (out, t.elapsed())
        });
        let android_devkit_handle = scope.spawn(|| {
            if skipped {
                return (String::new(), Duration::ZERO);
            }
            let t = Instant::now();
            let out = support::parity_devkit::run_android_devkit_layout_batch(
                devkit_snapshots,
                VIEWPORT_WIDTH,
                VIEWPORT_HEIGHT,
            )
            .unwrap_or_else(|| panic!("Compose Robolectric batch unavailable for Android DevKit"))
            .unwrap_or_else(|e| panic!("{e}"));
            (out, t.elapsed())
        });
        let (studio, studio_t) = studio_handle.join().expect("studio thread");
        let (swift, swift_t) = swift_handle.join().expect("swift thread");
        let (compose, compose_t) = compose_handle.join().expect("compose thread");
        let (catalyst, catalyst_t) = catalyst_handle.join().expect("catalyst thread");
        let (swift_devkit, swift_devkit_t) =
            swift_devkit_handle.join().expect("swift devkit thread");
        let (android_devkit, android_devkit_t) =
            android_devkit_handle.join().expect("android devkit thread");
        let timings = format!(
            "studio={studio_t:?}, swift={swift_t:?}, compose={compose_t:?}, catalyst={catalyst_t:?}, swift_devkit={swift_devkit_t:?}, android_devkit={android_devkit_t:?}, total={:?}",
            started.elapsed()
        );
        if skipped {
            return LayoutBatchAll {
                studio: BTreeMap::new(),
                swift: BTreeMap::new(),
                compose: BTreeMap::new(),
                catalyst: BTreeMap::new(),
                swift_devkit: BTreeMap::new(),
                android_devkit: BTreeMap::new(),
                timings,
            };
        }
        LayoutBatchAll {
            studio: support::parse_layout_case_output("studio", &studio),
            swift: support::parse_layout_case_output("swift", &swift),
            compose: support::parse_layout_case_output("compose", &compose),
            catalyst: support::parse_layout_case_output("catalyst", &catalyst),
            swift_devkit: support::parity_devkit::parse_devkit_rects_output(
                "swift_devkit",
                &swift_devkit,
            ),
            android_devkit: support::parity_devkit::parse_devkit_rects_output(
                "android_devkit",
                &android_devkit,
            ),
            timings,
        }
    })
}

fn verify_layout_all(
    batch: &LayoutBatchAll,
    cases: &[LayoutApp],
    apps: &[App],
    core_steps: &BTreeMap<String, Vec<CoreLayoutStep>>,
    devkit_rects_for_step: impl Fn(&str, usize, &str) -> BTreeMap<String, NodeRect>,
) {
    for (case, app) in cases.iter().zip(apps.iter()) {
        let steps = core_steps
            .get(&case.name)
            .unwrap_or_else(|| panic!("missing core steps for {}", case.name));
        assert_eq!(steps.len(), case.steps.len());
        for (step_idx, core_step) in steps.iter().enumerate() {
            let state = core_step.state.clone();
            let mut snaps = BTreeMap::new();
            for (env, map) in [
                ("studio", &batch.studio),
                ("swift", &batch.swift),
                ("compose", &batch.compose),
                ("catalyst", &batch.catalyst),
            ] {
                let step = map
                    .get(&case.name)
                    .unwrap_or_else(|| panic!("missing {env} case {}", case.name))
                    .get(step_idx)
                    .unwrap_or_else(|| panic!("missing {env} step {step_idx} for {}", case.name))
                    .clone();
                snaps.insert(env.to_string(), step);
            }
            for env in ["swift_devkit", "android_devkit"] {
                let rects = devkit_rects_for_step(&case.name, step_idx, env);
                assert!(
                    !rects.is_empty(),
                    "missing {env} rects for {} step {step_idx}",
                    case.name
                );
                snaps.insert(
                    env.to_string(),
                    LayoutSnapshot {
                        step: step_idx,
                        state: state.clone(),
                        rects,
                    },
                );
            }
            if let Err(errors) = verify_auto_step(
                &case.name,
                step_idx,
                app,
                &core_step.tree,
                VIEWPORT_WIDTH,
                VIEWPORT_HEIGHT,
                &snaps,
            ) {
                panic!(
                    "{} step {step_idx} failed six-renderer parity:\n{}\nRFL:\n{}",
                    case.name,
                    errors.join("\n"),
                    case.rfl
                );
            }
        }
    }
}

fn initial_snapshot_json(app: &App) -> serde_json::Value {
    let runtime = refinel_core::Runtime::new(app.clone()).expect("runtime");
    serde_json::to_value(runtime.snapshot()).expect("snapshot json")
}

#[test]
fn tier_a_and_b_parity_across_six_renderers() {
    let _guard = lock_batch();
    if support::allow_skip_native_tests() {
        return;
    }
    let started = Instant::now();
    let tier_a = tier_a_cases();
    let tier_b = tier_b_layout_apps();
    let mut cases: Vec<LayoutApp> = tier_a
        .iter()
        .filter(|(c, _)| c.steps.iter().all(|s| matches!(s, TraceStep::InspectState)))
        .map(|(c, _)| c.clone())
        .collect();
    cases.extend(tier_b.clone());
    let apps: Vec<App> = cases
        .iter()
        .map(|case| {
            let app = refinel_core::parse_app(&case.rfl)
                .unwrap_or_else(|e| panic!("{}: {e:?}", case.name));
            for target in [
                None,
                Some(refinel_core::TargetId::SwiftUi),
                Some(refinel_core::TargetId::Compose),
            ] {
                let report = refinel_core::verify_app_for_target(&case.rfl, &app, target);
                assert!(
                    report.valid,
                    "{} must verify for {target:?}: {:?}",
                    case.name, report.diagnostics
                );
            }
            app
        })
        .collect();
    let devkit_snapshots: Vec<(String, serde_json::Value)> = cases
        .iter()
        .zip(apps.iter())
        .map(|(case, app)| (case.name.clone(), initial_snapshot_json(app)))
        .collect();
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let core_steps: BTreeMap<String, Vec<CoreLayoutStep>> = rt.block_on(async {
        let mut out = BTreeMap::new();
        for case in &cases {
            let steps = run_core_layout_steps(case)
                .await
                .unwrap_or_else(|e| panic!("core layout {}: {e}", case.name));
            out.insert(case.name.clone(), steps);
        }
        out
    });

    let batch = run_all_layout_renderers(&cases, &apps, &devkit_snapshots);
    verify_layout_all(&batch, &cases, &apps, &core_steps, |name, _step, env| {
        let map = if env == "swift_devkit" {
            &batch.swift_devkit
        } else {
            &batch.android_devkit
        };
        map.get(name)
            .unwrap_or_else(|| panic!("missing {env} output for {name}"))
            .clone()
    });
    eprintln!(
        "six-renderer Tier A/B parity passed ({} cases) in {:?}: {}",
        cases.len(),
        started.elapsed(),
        batch.timings
    );
}

fn visual_parity_rfl() -> String {
    std::fs::read_to_string(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/visual_parity.rfl"),
    )
    .expect("read examples/visual_parity.rfl")
}

#[test]
fn visual_parity_example_all_screens_auto_tier_b() {
    let _guard = lock_batch();
    if support::allow_skip_native_tests() {
        return;
    }
    let rfl = visual_parity_rfl();
    let app = refinel_core::parse_app(&rfl).expect("parse visual_parity.rfl");
    for target in [
        None,
        Some(refinel_core::TargetId::SwiftUi),
        Some(refinel_core::TargetId::Compose),
    ] {
        let report = refinel_core::verify_app_for_target(&rfl, &app, target);
        assert!(
            report.valid,
            "visual_parity.rfl must verify for {target:?}: {:?}",
            report.diagnostics
        );
    }
    for screen in [
        "SurfaceAndType",
        "InteractiveControls",
        "LayoutAndGrid",
        "RtlAndModal",
    ] {
        assert!(
            app.screens.iter().any(|s| s.name == screen),
            "visual_parity.rfl missing screen {screen}"
        );
    }
    let case = LayoutApp {
        name: "visual_parity_all_screens".into(),
        rfl: rfl.clone(),
        steps: vec![
            TraceStep::InspectState,
            TraceStep::Tap {
                node_id: "surface_nav_controls".into(),
            },
            TraceStep::InspectState,
            TraceStep::Tap {
                node_id: "controls_nav_layout".into(),
            },
            TraceStep::InspectState,
            TraceStep::Tap {
                node_id: "layout_nav_rtl".into(),
            },
            TraceStep::InspectState,
        ],
    };
    let cases = vec![case];
    let apps = vec![app.clone()];
    let runtime = refinel_core::Runtime::new(app.clone()).expect("runtime");
    let mut devkit_snapshots = Vec::new();
    for screen in [
        "SurfaceAndType",
        "InteractiveControls",
        "LayoutAndGrid",
        "RtlAndModal",
    ] {
        let snap = runtime.preview_screen(screen).expect("preview screen");
        devkit_snapshots.push((
            screen.to_string(),
            serde_json::to_value(snap).expect("snapshot json"),
        ));
    }
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let core_steps: BTreeMap<String, Vec<CoreLayoutStep>> = rt.block_on(async {
        let steps = run_core_layout_steps(&cases[0])
            .await
            .unwrap_or_else(|e| panic!("core layout visual parity: {e}"));
        BTreeMap::from([(cases[0].name.clone(), steps)])
    });
    let batch = run_all_layout_renderers(&cases, &apps, &devkit_snapshots);
    let screen_for_step = |step: usize| -> &'static str {
        match step {
            0 => "SurfaceAndType",
            1 | 2 => "InteractiveControls",
            3 | 4 => "LayoutAndGrid",
            _ => "RtlAndModal",
        }
    };
    verify_layout_all(&batch, &cases, &apps, &core_steps, |_name, step, env| {
        let screen = screen_for_step(step);
        let map = if env == "swift_devkit" {
            &batch.swift_devkit
        } else {
            &batch.android_devkit
        };
        map.get(screen)
            .unwrap_or_else(|| panic!("missing {env} output for visual screen {screen}"))
            .clone()
    });
    eprintln!(
        "visual_parity.rfl four-screen Tier B parity passed: {}",
        batch.timings
    );
}

fn catalyst_trace_scenarios() -> Vec<TraceApp> {
    let nav_and_controls = r##"(app CatalystTraceParity
  (state counter :int 0)
  (state flag :bool false)
  (state log :string "home")
  (state detail_total :int 0)
  (action inc_counter []
    (do
      (set! counter (+ counter 1))
      (set! log (str "inc:" counter))))
  (action open_detail [] (navigate CatalystDetail))
  (screen CatalystHome
    (action toggle_flag []
      (set! log (if flag "on" "off")))
    (view
      (vstack :id "cat_home_root" :width :fill :height :fill :padding 20 :gap 12
        (text :id "cat_home_text" :value log :size 16 :color "#0f172a")
        (button :id "cat_inc" :label "Increment" :on-tap (call inc_counter))
        (toggle :id "cat_flag" :label "Flag" :bind flag :on-change (call toggle_flag))
        (button :id "cat_open_detail" :label "Open detail" :on-tap (call open_detail)))))
  (screen CatalystDetail
    (action bump_detail []
      (do
        (set! detail_total (+ detail_total 1))
        (set! log (str "detail:" detail_total))))
    (action back_home [] (back))
    (action finish_detail [] (replace CatalystDone))
    (view
      (vstack :id "cat_detail_root" :width :fill :height :fill :padding 20 :gap 12
        (text :id "cat_detail_text" :value log :size 16 :color "#0f172a")
        (button :id "cat_detail_bump" :label "Bump" :on-tap (call bump_detail))
        (button :id "cat_detail_back" :label "Back" :on-tap (call back_home))
        (button :id "cat_detail_finish" :label "Finish" :on-tap (call finish_detail)))))
  (screen CatalystDone
    (view
      (vstack :id "cat_done_root" :width :fill :height :fill :padding 20
        (text :id "cat_done_text" :value log :size 16 :color "#0f172a")))))
"##;
    vec![TraceApp {
        name: "catalyst_actions_and_navigation".into(),
        rfl: nav_and_controls.to_string(),
        steps: vec![
            TraceStep::InspectState,
            TraceStep::Tap {
                node_id: "cat_inc".into(),
            },
            TraceStep::ToggleControl {
                node_id: "cat_flag".into(),
            },
            TraceStep::InspectState,
            TraceStep::Tap {
                node_id: "cat_open_detail".into(),
            },
            TraceStep::Tap {
                node_id: "cat_detail_bump".into(),
            },
            TraceStep::Tap {
                node_id: "cat_detail_back".into(),
            },
            TraceStep::Tap {
                node_id: "cat_open_detail".into(),
            },
            TraceStep::Tap {
                node_id: "cat_detail_finish".into(),
            },
        ],
    }]
}

#[test]
fn catalyst_refinel_app_store_trace_matches_core() {
    let _guard = lock_batch();
    if support::allow_skip_native_tests() {
        return;
    }
    let cases = catalyst_trace_scenarios();
    let apps: Vec<App> = cases
        .iter()
        .map(|case| {
            let app = case
                .parse()
                .unwrap_or_else(|e| panic!("{}: {e}", case.name));
            for target in [
                None,
                Some(refinel_core::TargetId::SwiftUi),
                Some(refinel_core::TargetId::Compose),
            ] {
                let report = refinel_core::verify_app_for_target(&case.rfl, &app, target);
                assert!(
                    report.valid,
                    "{} must verify for {target:?}: {:?}",
                    case.name, report.diagnostics
                );
            }
            app
        })
        .collect();
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let core_traces: BTreeMap<String, serde_json::Value> = rt.block_on(async {
        let mut out = BTreeMap::new();
        for case in &cases {
            let snapshots = refinel_parity::run_core_trace(case)
                .await
                .unwrap_or_else(|e| panic!("core trace {}: {e}", case.name));
            let json = refinel_parity::trace_to_json(&snapshots).expect("trace json");
            out.insert(
                case.name.clone(),
                serde_json::from_str(&json).expect("parse core trace"),
            );
        }
        out
    });
    let catalyst_out = support::parity_catalyst::run_catalyst_trace_batch(&cases, &apps)
        .expect("Mac Catalyst swiftc unavailable")
        .unwrap_or_else(|e| panic!("{e}"));
    let catalyst_cases = support::parse_case_json_output("catalyst_trace", &catalyst_out);
    for case in &cases {
        let expected = core_traces
            .get(&case.name)
            .unwrap_or_else(|| panic!("missing core trace {}", case.name));
        let actual = catalyst_cases
            .get(&case.name)
            .unwrap_or_else(|| panic!("missing catalyst trace {}", case.name));
        assert_eq!(
            actual, expected,
            "{}: Catalyst RefinelAppStore trace must match canonical core trace",
            case.name
        );
    }
}
