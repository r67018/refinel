mod support;

use refinel_parity::{TraceApp, TraceStep, run_core_trace, trace_to_json};
use std::collections::BTreeMap;
use std::time::Instant;

fn scenarios() -> Vec<TraceApp> {
    let multi_screen = r#"
(app NavParity
  (state nav_counter :int 0)
  (state nav_display :string "init")
  (screen NavHome
    (state local_count :int 0)
    (action inc_local []
      (do
        (set! local_count (+ local_count 1))
        (set! nav_display (str "home:" local_count))))
    (action sync_local []
      (set! nav_display (str "home:" local_count)))
    (action open_detail []
      (navigate NavDetail 7))
    (view
      (vstack :id "nav_home_root"
        (text :id "nav_home_text" :value nav_display)
        (button :id "home_inc" :label "Inc" :on-tap (call inc_local))
        (button :id "home_sync" :label "Sync" :on-tap (call sync_local))
        (button :id "open_detail" :label "Open" :on-tap (call open_detail)))))
  (screen NavDetail [item-id :int]
    (action inc_detail []
      (do
        (set! nav_counter (+ nav_counter 1))
        (set! nav_display (str "detail:" item-id ":" nav_counter))))
    (action back_home []
      (back))
    (action replace_done []
      (replace NavDone))
    (view
      (vstack :id "nav_detail_root"
        (text :id "nav_detail_text" :value nav_display)
        (button :id "detail_inc" :label "Inc" :on-tap (call inc_detail))
        (button :id "detail_back" :label "Back" :on-tap (call back_home))
        (button :id "detail_replace" :label "Replace" :on-tap (call replace_done)))))
  (screen NavDone
    (view
      (vstack :id "nav_done_root"
        (text :id "nav_done_text" :value nav_display)))))
"#;

    let lifecycle = r#"
(app LifeParity
  (state life_log :string "")
  (action life_add [entry :string]
    (set! life_log (str life_log entry ";")))
  (screen LifeHome
    (action open_life [] (navigate LifeDetail 5))
    (on-appear (call life_add "home:appear"))
    (on-disappear (call life_add "home:disappear"))
    (view
      (vstack :id "life_home_root"
        (text :id "life_home_text" :value life_log)
        (button :id "life_open" :label "Open" :on-tap (call open_life)))))
  (screen LifeDetail [item-id :int]
    (action life_back [] (back))
    (on-appear (call life_add "detail:appear"))
    (on-disappear (call life_add "detail:disappear"))
    (action life_replace [] (replace LifeDone))
    (view
      (vstack :id "life_detail_root"
        (text :id "life_detail_text" :value life_log)
        (button :id "life_back" :label "Back" :on-tap (call life_back))
        (button :id "life_replace" :label "Replace" :on-tap (call life_replace)))))
  (screen LifeDone
    (on-appear (call life_add "done:appear"))
    (on-disappear (call life_add "done:disappear"))
    (view
      (vstack :id "life_done_root"
        (text :id "life_done_text" :value life_log)))))
"#;

    let on_change = r#"
(app OnParity
  (state on_input :string "")
  (derived on_len :int (len on_input))
  (derived on_len_text :string (str on_len))
  (state on_changes :int 0)
  (state on_derived_total :int 0)
  (state on_display :string "0")
  (screen OnHome
    (action on_bump []
      (do
        (set! on_changes (+ on_changes 1))
        (set! on_display (str on_changes ":" on_derived_total))))
    (action on_add_derived []
      (do
        (set! on_derived_total (+ on_derived_total on_len))
        (set! on_display (str on_changes ":" on_derived_total))))
    (on-change on_input (call on_bump))
    (on-change on_len (call on_add_derived))
    (view
      (vstack :id "on_root"
        (text-field :id "on_input_field" :bind on_input)
        (text :id "on_display_text" :value on_display)
        (text :id "on_len_text" :value on_len_text)
        (button :id "on_bump_btn" :label "Bump" :on-tap (call on_bump))))))
"#;

    let ticks = r#"
(app TickParity
  (state tick_every_count :int 0)
  (state tick_once_count :int 0)
  (state tick_display :string "0:0")
  (screen TickHome
    (action tick_every_step []
      (do
        (set! tick_every_count (+ tick_every_count 1))
        (set! tick_display (str tick_every_count ":" tick_once_count))))
    (action tick_once_step []
      (do
        (set! tick_once_count (+ tick_once_count 1))
        (set! tick_display (str tick_every_count ":" tick_once_count))))
    (on-tick :every 1000 :when (< tick_every_count 3) (call tick_every_step))
    (on-tick :once 1000 :when (< tick_once_count 1) (call tick_once_step))
    (view
      (vstack :id "tick_root"
        (text :id "tick_text" :value tick_display)))))
"#;

    let async_app = r#"
(app AsyncParity
  (capabilities
    (use storage/get))
  (state async_loading :bool false)
  (state async_result :string "")
  (state async_log :string "")
  (derived async_loading_text :string (if async_loading "true" "false"))
  (screen AsyncHome
    (action async_on_loading []
      (set! async_log (str async_log "loading=" (if async_loading "1" "0") ";")))
    (action async_load []
      (do
        (set! async_loading true)
        (set! async_log (str async_log "start;"))
        (let [res (storage/get "key")]
          (do
            (match res
              (case (some value) (set! async_result value))
              (case none (set! async_result "none")))
            (set! async_loading false)
            (set! async_log (str async_log "done;"))))))
    (on-change async_loading (call async_on_loading))
    (view
      (vstack :id "async_root"
        (text :id "async_loading_text" :value async_loading_text)
        (text :id "async_result_text" :value async_result)
        (text :id "async_log_text" :value async_log)
        (button :id "async_load_btn" :label "Load" :on-tap (call async_load))))))
"#;

    vec![
        TraceApp {
            name: "multi_screen".to_string(),
            rfl: multi_screen.to_string(),
            steps: vec![
                TraceStep::InspectState,
                TraceStep::Tap {
                    node_id: "home_inc".into(),
                },
                TraceStep::Tap {
                    node_id: "home_inc".into(),
                },
                TraceStep::Tap {
                    node_id: "open_detail".into(),
                },
                TraceStep::Tap {
                    node_id: "detail_inc".into(),
                },
                TraceStep::Tap {
                    node_id: "detail_back".into(),
                },
                TraceStep::Tap {
                    node_id: "home_sync".into(),
                },
                TraceStep::Tap {
                    node_id: "open_detail".into(),
                },
                TraceStep::Tap {
                    node_id: "detail_replace".into(),
                },
            ],
        },
        TraceApp {
            name: "lifecycle".to_string(),
            rfl: lifecycle.to_string(),
            steps: vec![
                TraceStep::InspectState,
                TraceStep::Tap {
                    node_id: "life_open".into(),
                },
                TraceStep::Tap {
                    node_id: "life_back".into(),
                },
                TraceStep::Tap {
                    node_id: "life_open".into(),
                },
                TraceStep::Tap {
                    node_id: "life_replace".into(),
                },
            ],
        },
        TraceApp {
            name: "on_change".to_string(),
            rfl: on_change.to_string(),
            steps: vec![
                TraceStep::InspectState,
                TraceStep::InputText {
                    node_id: "on_input_field".into(),
                    value: "abc".into(),
                },
                TraceStep::Tap {
                    node_id: "on_bump_btn".into(),
                },
                TraceStep::InputText {
                    node_id: "on_input_field".into(),
                    value: "abcdef".into(),
                },
            ],
        },
        TraceApp {
            name: "ticks".to_string(),
            rfl: ticks.to_string(),
            steps: vec![
                TraceStep::InspectState,
                TraceStep::AdvanceTimeMs { ms: 1050 },
                TraceStep::AdvanceTimeMs { ms: 1050 },
                TraceStep::AdvanceTimeMs { ms: 1050 },
                TraceStep::AdvanceTimeMs { ms: 1050 },
            ],
        },
        TraceApp {
            name: "async".to_string(),
            rfl: async_app.to_string(),
            steps: vec![
                TraceStep::InspectState,
                TraceStep::Tap {
                    node_id: "async_load_btn".into(),
                },
            ],
        },
    ]
}

fn canonical_value(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for key in keys {
                out.insert(key.clone(), canonical_value(&map[key]));
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(canonical_value).collect())
        }
        other => other.clone(),
    }
}

fn canonical_json(value: &serde_json::Value) -> String {
    serde_json::to_string(&canonical_value(value)).expect("canonical serialize")
}

#[test]
fn state_trace_parity_batch_core_swiftui_compose() {
    let started = Instant::now();
    let cases = scenarios();
    let apps: Vec<_> = cases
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
            let snapshots = run_core_trace(case)
                .await
                .unwrap_or_else(|e| panic!("core trace {}: {e}", case.name));
            let json = trace_to_json(&snapshots).expect("core trace json");
            out.insert(
                case.name.clone(),
                serde_json::from_str(&json).expect("parse core trace json"),
            );
        }
        out
    });
    let core_time = started.elapsed();

    // Assert canonical expected semantics for every scenario (so a
    // three-way-equal bug cannot silently pass).
    {
        let multi = core_traces.get("multi_screen").unwrap();
        let snaps = multi.as_array().unwrap();
        assert_eq!(snaps[3]["active_screen"], "NavDetail");
        assert_eq!(snaps[3]["can_go_back"], true);
        assert_eq!(snaps[4]["state"]["nav_display"], "detail:7:1");
        assert!(
            !snaps[3]["visible_ids"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "nav_home_root"),
            "Home must be hidden from active semantics while Detail is top"
        );
        assert!(
            !snaps[5]["visible_ids"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "nav_detail_root"),
            "Detail must be hidden from active semantics after back"
        );
        assert_eq!(snaps[5]["active_screen"], "NavHome");
        assert_eq!(snaps[6]["state"]["nav_display"], "home:2");
        assert_eq!(snaps[8]["active_screen"], "NavDone");
        assert_eq!(snaps[8]["can_go_back"], true);

        let life = core_traces.get("lifecycle").unwrap();
        let snaps = life.as_array().unwrap();
        assert_eq!(snaps[0]["state"]["life_log"], "home:appear;");
        assert_eq!(
            snaps[1]["state"]["life_log"],
            "home:appear;home:disappear;detail:appear;"
        );
        assert_eq!(
            snaps[4]["state"]["life_log"],
            "home:appear;home:disappear;detail:appear;detail:disappear;home:appear;home:disappear;detail:appear;detail:disappear;done:appear;"
        );
        assert_eq!(snaps[4]["active_screen"], "LifeDone");

        let on_change = core_traces.get("on_change").unwrap();
        let snaps = on_change.as_array().unwrap();
        assert_eq!(snaps[1]["state"]["on_len"], "3");
        assert_eq!(snaps[1]["state"]["on_changes"], "1");
        assert_eq!(snaps[1]["state"]["on_derived_total"], "3");
        assert_eq!(snaps[1]["state"]["on_display"], "1:3");
        assert_eq!(snaps[2]["state"]["on_display"], "2:3");
        assert_eq!(snaps[3]["state"]["on_display"], "3:9");

        let ticks = core_traces.get("ticks").unwrap();
        let snaps = ticks.as_array().unwrap();
        assert_eq!(snaps[0]["state"]["tick_display"], "0:0");
        assert_eq!(snaps[1]["state"]["tick_display"], "1:1");
        assert_eq!(snaps[2]["state"]["tick_display"], "2:1");
        assert_eq!(snaps[3]["state"]["tick_display"], "3:1");
        assert_eq!(snaps[4]["state"]["tick_display"], "3:1");

        let async_case = core_traces.get("async").unwrap();
        let snaps = async_case.as_array().unwrap();
        assert_eq!(snaps[0]["state"]["async_loading"], "false");
        assert_eq!(snaps[1]["state"]["async_loading"], "false");
        assert_eq!(snaps[1]["state"]["async_result"], "value-from-capability");
        assert_eq!(
            snaps[1]["async_log"],
            serde_json::json!(["start", "loading=1", "done", "loading=0"])
        );
    }

    let native = support::run_state_trace_native_batch(&cases, &apps);
    let swift_time = native.swift_time;
    let compose_time = native.compose_time;
    if native.skipped {
        println!("state_trace_parity skipped native tests; core={core_time:?}");
        return;
    }

    let swift_traces = support::parse_case_json_output("swift", &native.swift);
    let compose_traces = support::parse_case_json_output("compose", &native.compose);
    let total_batch_time = swift_time + compose_time;

    for case in &cases {
        let core = core_traces
            .get(&case.name)
            .unwrap_or_else(|| panic!("missing core trace for {}", case.name));
        let swift = swift_traces
            .get(&case.name)
            .unwrap_or_else(|| panic!("missing swift trace for {}", case.name));
        let compose = compose_traces
            .get(&case.name)
            .unwrap_or_else(|| panic!("missing compose trace for {}", case.name));
        let core_s = canonical_json(core);
        let swift_s = canonical_json(swift);
        let compose_s = canonical_json(compose);
        assert_eq!(
            swift_s, core_s,
            "case '{}': SwiftUI trace differs from Core\nCORE: {core_s}\nSWIFT: {swift_s}",
            case.name
        );
        assert_eq!(
            compose_s, core_s,
            "case '{}': Compose trace differs from Core\nCORE: {core_s}\nCOMPOSE: {compose_s}",
            case.name
        );
        assert_eq!(
            compose_s, swift_s,
            "case '{}': Compose trace differs from SwiftUI",
            case.name
        );
    }

    eprintln!(
        "state_trace_parity batch timings: core={core_time:?}, swift_compile+run={swift_time:?}, compose_compile+run={compose_time:?}, native_batch_total={total_batch_time:?}"
    );
    let _ = (&core_traces, &swift_traces, &compose_traces);
}
