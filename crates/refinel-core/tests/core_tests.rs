use refinel_core::ast::{App, LiteralValue, PropValue, TokenCategory, ValueType, ViewKind};
use refinel_core::runtime::{ColorTokenSnapshot, NumberTokenSnapshot};
use refinel_core::{
    CapabilityHost, ColorPair, CompileError, CompiledBundle, CompilerRegistry, MockCapabilityHost,
    PropProvenance, RenderNode, ResolvedPropValue, RewriteError, RewriteOp, Runtime, RuntimeError,
    RuntimeValue, Severity, TargetCompiler, TargetId, apply_and_verify, apply_rewrites,
    capability_supported_on, eval_pure_function, is_known_icon, known_capabilities, known_icons,
    parse_app, verify_app_for_target, verify_source, verify_source_for_target,
};
use serde_json::json;
use std::collections::BTreeMap;

const COUNTER_EXAMPLE_RFL: &str = include_str!("../../../examples/counter.rfl");
const TASKS_EXAMPLE_RFL: &str = include_str!("../../../examples/tasks.rfl");

const COUNTER_RFL: &str = r##"(app CounterApp
  (capabilities
    (use clipboard/copy))

  (tokens
    (color :bg        :light "#F8FAFC" :dark "#0F172A")
    (color :surface   :light "#FFFFFF" :dark "#1E293B")
    (color :text      :light "#0F172A" :dark "#F8FAFC")
    (color :primary   :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (space :sm 8)
    (space :md 16)
    (space :lg 24)
    (radius :md 12))

  (screen Home
    (state count :int 0)
    (state copied :bool false)
    (state memo :string "")

    (action increment []
      (do (set! count (+ count 1))
          (set! copied false)))

    (action copy-count []
      (do (await (clipboard/copy (str count)))
          (set! copied true)))

    (view
      (vstack :id "home" :gap :space/md :padding :space/lg :bg :color/bg
        (text :id "title" :value (str "Count: " count) :size 28 :weight :bold :color :color/text)

        (text-field :id "memo_input"
                    :placeholder "Type here"
                    :bind memo
                    :font :rounded
                    :size 16
                    :weight :medium
                    :color :color/text)

        (if :id "copied_notice" copied
          (box :id "badge" :padding :space/sm :bg :color/surface :radius :radius/md
            (text :id "badge_text" :value "Copied" :size 14 :color :color/text))
          (box :id "spacer" :height 0))

        (hstack :id "buttons" :gap :space/sm
          (button :id "inc_btn" :label "+1" :bg :color/surface :radius :radius/md
                  :on-tap (call increment))
          (button :id "copy_btn" :label "Copy" :bg :color/primary
                  :color :color/on-accent :radius :radius/md
                  :on-tap (call copy-count)))))))
"##;

#[test]
fn parse_and_verify_counter_example() {
    let app = parse_app(COUNTER_RFL).expect("examples/counter.rfl should parse");
    assert_eq!(app.name, "CounterApp");
    assert_eq!(app.capabilities.len(), 1);
    assert_eq!(app.capabilities[0].name, "clipboard/copy");
    assert_eq!(app.tokens.colors.len(), 5);
    assert_eq!(app.tokens.spaces.len(), 3);
    assert_eq!(app.tokens.radii.len(), 1);
    assert_eq!(app.screens.len(), 1);
    assert_eq!(app.screens[0].name, "Home");
    assert_eq!(app.screens[0].states.len(), 3);
    assert_eq!(app.screens[0].actions.len(), 2);
    assert!(!app.screens[0].actions[0].is_async());
    assert!(app.screens[0].actions[1].is_async());

    let memo_input = app.screens[0]
        .view
        .find_by_id("memo_input")
        .expect("examples/counter.rfl should contain memo_input text-field");
    assert_eq!(memo_input.kind, ViewKind::TextField);
    assert_eq!(
        memo_input.prop("bind").unwrap().value,
        PropValue::StateBind {
            name: "memo".to_string()
        }
    );
    assert!(memo_input.prop("bg").is_none());
    assert!(memo_input.prop("radius").is_none());

    let title = app.screens[0]
        .view
        .find_by_id("title")
        .expect("examples/counter.rfl should contain title text");
    assert!(title.prop("color").is_some());

    let badge_text = app.screens[0]
        .view
        .find_by_id("badge_text")
        .expect("examples/counter.rfl should contain badge_text");
    assert!(badge_text.prop("color").is_some());

    let report = verify_source(COUNTER_RFL);
    assert!(
        report.valid,
        "expected valid counter fixture, got diagnostics: {:?}",
        report.diagnostics
    );
    assert!(report.diagnostics.is_empty());

    // Live examples/counter.rfl must also parse and verify cleanly regardless of user tweaks.
    let live_report = verify_source(COUNTER_EXAMPLE_RFL);
    assert!(
        live_report.valid,
        "expected live examples/counter.rfl to verify, got diagnostics: {:?}",
        live_report.diagnostics
    );
}

#[test]
fn verify_rejects_missing_and_duplicate_node_ids() {
    let missing_id = r#"
(app TestApp
  (screen Home
    (view
      (vstack :id "root"
        (text :value "No ID")))))
"#;
    let report = verify_source(missing_id);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "missing_node_id")
    );

    let missing_if_id = r#"
(app TestApp
  (screen Home
    (state flag :bool true)
    (view
      (vstack :id "root"
        (if flag
          (text :id "a" :value "A")
          (text :id "b" :value "B"))))))
"#;
    let report_if = verify_source(missing_if_id);
    assert!(!report_if.valid);
    assert!(
        report_if
            .diagnostics
            .iter()
            .any(|d| d.code == "missing_node_id")
    );

    let duplicate_id = r#"
(app TestApp
  (screen Home
    (view
      (vstack :id "root"
        (text :id "dup" :value "A")
        (text :id "dup" :value "B")))))
"#;
    let report_dup = verify_source(duplicate_id);
    assert!(!report_dup.valid);
    assert!(
        report_dup
            .diagnostics
            .iter()
            .any(|d| d.code == "duplicate_node_id")
    );
}

#[test]
fn verify_rejects_undeclared_capabilities_and_arbitrary_calls() {
    let undeclared_cap = r#"
(app TestApp
  (screen Home
    (action copy []
      (await (clipboard/copy "hi")))
    (view
      (button :id "btn" :label "Copy" :on-tap (call copy)))))
"#;
    let report = verify_source(undeclared_cap);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "undeclared_capability")
    );

    let unknown_cap = r#"
(app TestApp
  (capabilities
    (use shell/exec))
  (screen Home
    (action hack []
      (await (shell/exec "whoami")))
    (view
      (button :id "btn" :label "Hack" :on-tap (call hack)))))
"#;
    let report_unknown_cap = verify_source(unknown_cap);
    assert!(!report_unknown_cap.valid);
    assert!(
        report_unknown_cap
            .diagnostics
            .iter()
            .any(|d| d.code == "unknown_capability")
    );

    let unknown_fn = r#"
(app TestApp
  (screen Home
    (state x :int 0)
    (action bad []
      (set! x (eval_js "1+1")))
    (view
      (text :id "t" :value "hi"))))
"#;
    let report_fn = verify_source(unknown_fn);
    assert!(!report_fn.valid);
    assert!(
        report_fn
            .diagnostics
            .iter()
            .any(|d| d.code == "unknown_function")
    );
}

#[test]
fn verify_rejects_bad_tokens_and_type_errors() {
    let bad_tokens = r##"
(app TestApp
  (tokens
    (color :bg :light "not-hex" :dark "#12345")
    (space :neg -8)
    (radius :dup 4)
    (radius :dup 8))
  (screen Home
    (view
      (vstack :id "root" :bg :color/missing :gap :radius/dup
        (text :id "t" :value "ok" :weight :super-heavy :font :comic-sans)))))
"##;
    let report = verify_source(bad_tokens);
    assert!(!report.valid);
    let codes: Vec<&str> = report.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"invalid_color_hex"));
    assert!(codes.contains(&"invalid_token_value"));
    assert!(codes.contains(&"duplicate_token"));
    assert!(codes.contains(&"unknown_token_ref"));
    assert!(codes.contains(&"token_category_mismatch"));
    assert!(codes.contains(&"invalid_prop_value"));

    let type_errors = r#"
(app TestApp
  (screen Home
    (state count :int 0)
    (action bad []
      (do (set! count "wrong")
          (if count (set! count 1))))
    (view
      (vstack :id "root"
        (text :id "missing_val")
        (button :id "missing_lbl" :on-tap (call bad 42))))))
"#;
    let report_ty = verify_source(type_errors);
    assert!(!report_ty.valid);
    let codes: Vec<&str> = report_ty
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert!(codes.contains(&"type_mismatch"));
    assert!(codes.contains(&"missing_required_prop"));
    assert!(codes.contains(&"action_arity_mismatch"));
}

#[test]
fn verify_accepts_fill_only_for_width_and_height() {
    let valid = r#"
(app TestApp
  (screen Home
    (state name :string "")
    (view
      (vstack :id "root" :width :fill :height :fill
        (box :id "card" :width :fill :height :fill)
        (text :id "title" :value "Title" :width :fill)
        (button :id "ok" :label "OK" :width :fill :height :fill)
        (text-field :id "name" :bind name :width :fill)))))
"#;
    let report = verify_source(valid);
    assert!(
        report.valid,
        "fill should be valid for width/height: {:?}",
        report.diagnostics
    );

    let invalid = r#"
(app TestApp
  (screen Home
    (view
      (vstack :id "root" :gap :fill
        (box :id "card" :width :auto)
        (box :id "pad" :padding :fill)
        (box :id "rad" :radius :fill)))))
"#;
    let report = verify_source(invalid);
    assert!(!report.valid);
    let fill_errors = report
        .diagnostics
        .iter()
        .filter(|d| d.code == "invalid_prop_value")
        .count();
    assert_eq!(fill_errors, 4);

    let (updated, app) = apply_and_verify(
        valid,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "card".to_string(),
            prop: "width".to_string(),
            value: LiteralValue::Keyword("fill".to_string()),
        }],
    )
    .expect("rewriting width to :fill should verify");
    assert!(
        app.screens[0]
            .view
            .find_by_id("card")
            .unwrap()
            .prop("width")
            .unwrap()
            .is_fill()
    );
    assert!(updated.contains(":width :fill"));
}

#[test]
fn surgical_rewrite_preserves_comments_and_supports_all_ops() {
    let commented = format!(
        "; Top-level comment preserved\n{}",
        COUNTER_RFL.replace(
            "(text :id \"title\"",
            "; Title comment preserved\n        (text :id \"title\""
        )
    );

    let (updated, app) = apply_and_verify(
        &commented,
        &[
            // 1. Update literal prop
            RewriteOp::SetNodePropLiteral {
                node_id: "title".to_string(),
                prop: "size".to_string(),
                value: LiteralValue::Int(34),
            },
            // 2. Add missing prop
            RewriteOp::SetNodePropLiteral {
                node_id: "title".to_string(),
                prop: "font".to_string(),
                value: LiteralValue::Keyword("rounded".to_string()),
            },
            // 3. Update color token (:light only)
            RewriteOp::UpdateColorToken {
                name: "primary".to_string(),
                light: Some("#1D4ED8".to_string()),
                dark: None,
            },
            // 4. Update number token
            RewriteOp::UpdateNumberToken {
                category: TokenCategory::Space,
                name: "md".to_string(),
                value: 20.0,
            },
            // 5. Detach token to literal on one node
            RewriteOp::SetNodePropLiteral {
                node_id: "inc_btn".to_string(),
                prop: "bg".to_string(),
                value: LiteralValue::Str("#E2E8F0".to_string()),
            },
            // 6. Bind literal/missing prop to token
            RewriteOp::SetNodePropToken {
                node_id: "title".to_string(),
                prop: "color".to_string(),
                token_ref: ":color/primary".to_string(),
            },
            // 7. Remove optional prop
            RewriteOp::RemoveNodeProp {
                node_id: "copy_btn".to_string(),
                prop: "color".to_string(),
            },
        ],
    )
    .expect("all valid rewrites should succeed");

    assert!(updated.contains("; Top-level comment preserved"));
    assert!(updated.contains("; Title comment preserved"));
    assert!(updated.contains(":size 34"));
    assert!(updated.contains(":font :rounded"));
    assert!(updated.contains(":color :color/primary"));
    assert!(updated.contains(r##"(color :primary   :light "#1D4ED8" :dark "#60A5FA")"##));
    assert!(updated.contains("(space :md 20)"));
    assert!(updated.contains(r##":bg "#E2E8F0""##));
    assert_eq!(app.tokens.find_color("primary").unwrap().light, "#1D4ED8");
    assert_eq!(app.tokens.find_color("primary").unwrap().dark, "#60A5FA");
    assert_eq!(app.tokens.find_space("md").unwrap().value, 20.0);
    assert!(
        app.screens[0]
            .view
            .find_by_id("copy_btn")
            .unwrap()
            .prop("color")
            .is_none()
    );
}

#[test]
fn rewrite_replace_screen_and_rollback_on_invalid() {
    let new_screen = r#"(screen Home
    (state count :int 10)
    (view
      (vstack :id "home" :bg :color/bg
        (text :id "title" :value (str "Ten: " count) :size 24))))"#;

    let (replaced, app) = apply_and_verify(
        COUNTER_RFL,
        &[RewriteOp::ReplaceScreen {
            screen_name: None,
            new_sexpr: new_screen.to_string(),
        }],
    )
    .expect("screen replacement should verify");
    assert!(replaced.contains("(state count :int 10)"));
    assert_eq!(app.screens[0].states.len(), 1);

    // Invalid rewrite must fail verification cleanly
    let err = apply_and_verify(
        COUNTER_RFL,
        &[RewriteOp::UpdateColorToken {
            name: "primary".to_string(),
            light: Some("invalid-hex".to_string()),
            dark: None,
        }],
    )
    .expect_err("invalid hex should fail apply_and_verify");
    match err {
        RewriteError::VerificationFailed(report) => {
            assert!(!report.valid);
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|d| d.code == "invalid_color_hex")
            );
        }
        other => panic!("expected VerificationFailed, got {other:?}"),
    }

    // Raw apply_rewrites with full (app ...) replaces entire app
    let minimal_app = r#"(app MiniApp
  (screen Main
    (view
      (text :id "hello" :value "Hello"))))"#;
    let full = apply_rewrites(
        COUNTER_RFL,
        &[RewriteOp::ReplaceScreen {
            screen_name: None,
            new_sexpr: minimal_app.to_string(),
        }],
    )
    .unwrap();
    assert_eq!(full.trim(), minimal_app);
}

#[tokio::test]
async fn runtime_executes_actions_and_preserves_state_across_reload() {
    let app = parse_app(COUNTER_RFL).unwrap();
    let mut rt = Runtime::new(app).unwrap();
    let host = MockCapabilityHost::new();

    // Check initial snapshot & provenance
    let snap = rt.snapshot();
    assert_eq!(snap.app_name, "CounterApp");
    assert_eq!(snap.screen, "Home");
    assert_eq!(snap.state.get("count"), Some(&RuntimeValue::Int(0)));
    assert_eq!(snap.state.get("copied"), Some(&RuntimeValue::Bool(false)));

    let title = rt.find_rendered_node("title").unwrap();
    let val_prop = title.props.iter().find(|p| p.name == "value").unwrap();
    assert_eq!(
        val_prop.value,
        ResolvedPropValue::String {
            value: "Count: 0".to_string()
        }
    );
    assert_eq!(
        val_prop.provenance,
        PropProvenance::Expression {
            source: "(str \"Count: \" count)".to_string()
        }
    );

    let copy_btn = rt.find_rendered_node("copy_btn").unwrap();
    let bg_prop = copy_btn.props.iter().find(|p| p.name == "bg").unwrap();
    assert_eq!(
        bg_prop.value,
        ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#60A5FA".to_string()
        }
    );
    assert_eq!(
        bg_prop.provenance,
        PropProvenance::Token {
            token_ref: ":color/primary".to_string(),
            category: "color".to_string(),
            token_name: "primary".to_string()
        }
    );

    // Initially `copied_notice` takes the false branch ("spacer")
    let notice = rt.find_rendered_node("copied_notice").unwrap();
    assert_eq!(notice.active_branch, Some(false));
    assert_eq!(notice.children.len(), 1);
    assert_eq!(notice.children[0].id, "spacer");

    // 1. Dispatch `increment`
    let diff1 = rt.dispatch_action("increment", &[], &host).await.unwrap();
    assert_eq!(diff1.revision, 1);
    assert_eq!(
        diff1.state_changes.get("count"),
        Some(&RuntimeValue::Int(1))
    );
    assert!(diff1.full_tree.is_none());
    assert_eq!(diff1.node_patches.len(), 1);
    assert_eq!(diff1.node_patches[0].id, "title");

    // 2. Dispatch `copy-count` -> invokes MockCapabilityHost & flips `if` branch
    let diff2 = rt.dispatch_action("copy-count", &[], &host).await.unwrap();
    assert_eq!(diff2.revision, 2);
    assert_eq!(
        diff2.state_changes.get("copied"),
        Some(&RuntimeValue::Bool(true))
    );
    assert_eq!(host.calls().len(), 1);
    assert_eq!(host.last_copied_text().as_deref(), Some("1"));
    assert!(diff2.full_tree.is_some());
    let notice_after = rt.find_rendered_node("copied_notice").unwrap();
    assert_eq!(notice_after.active_branch, Some(true));
    assert_eq!(notice_after.children[0].id, "badge");

    // 3. Hot-reload after direct edit -> MUST preserve live state count == 1, copied == true!
    let (_updated_src, updated_app) = apply_and_verify(
        COUNTER_RFL,
        &[
            RewriteOp::SetNodePropLiteral {
                node_id: "title".to_string(),
                prop: "size".to_string(),
                value: LiteralValue::Int(36),
            },
            RewriteOp::UpdateColorToken {
                name: "primary".to_string(),
                light: Some("#EF4444".to_string()),
                dark: None,
            },
        ],
    )
    .unwrap();

    let reload_diff = rt.reload(updated_app).unwrap();
    assert_eq!(reload_diff.revision, 3);
    assert_eq!(rt.state().get("count"), Some(&RuntimeValue::Int(1)));
    assert_eq!(rt.state().get("copied"), Some(&RuntimeValue::Bool(true)));
    assert!(reload_diff.state_changes.is_empty());
    assert!(reload_diff.tokens_changed);
    assert!(reload_diff.tokens.is_some());
    assert!(reload_diff.full_tree.is_none());
    let patched_ids: Vec<&str> = reload_diff
        .node_patches
        .iter()
        .map(|p| p.id.as_str())
        .collect();
    assert!(patched_ids.contains(&"title"));
    assert!(patched_ids.contains(&"copy_btn"));

    // Verify `title` still renders live "Count: 1" with updated size 36
    let reloaded_title = rt.find_rendered_node("title").unwrap();
    assert_eq!(
        reloaded_title
            .props
            .iter()
            .find(|p| p.name == "value")
            .unwrap()
            .value,
        ResolvedPropValue::String {
            value: "Count: 1".to_string()
        }
    );
    assert_eq!(
        reloaded_title
            .props
            .iter()
            .find(|p| p.name == "size")
            .unwrap()
            .value,
        ResolvedPropValue::Number { value: 36.0 }
    );
}

#[test]
fn runtime_dispatch_future_is_send() {
    fn assert_send<T: Send>(_: T) {}
    let app = parse_app(COUNTER_RFL).unwrap();
    let mut rt = Runtime::new(app).unwrap();
    let host = MockCapabilityHost::new();
    let fut = rt.dispatch_action("increment", &[], &host);
    assert_send(fut);
}

#[test]
fn shared_json_protocol_wire_format_matches_contract() {
    assert_eq!(
        serde_json::to_value(RuntimeValue::Int(7)).unwrap(),
        json!({"type": "int", "value": 7})
    );
    assert_eq!(
        serde_json::to_value(RuntimeValue::Str("abc".to_string())).unwrap(),
        json!({"type": "string", "value": "abc"})
    );
    assert_eq!(
        serde_json::to_value(RuntimeValue::Unit).unwrap(),
        json!({"type": "unit"})
    );

    assert_eq!(
        serde_json::to_value(ResolvedPropValue::Color {
            light: "#FFFFFF".to_string(),
            dark: "#000000".to_string(),
        })
        .unwrap(),
        json!({"type": "color", "light": "#FFFFFF", "dark": "#000000"})
    );

    assert_eq!(
        serde_json::to_value(ResolvedPropValue::StateBind {
            state_name: "input-text".to_string(),
            value: "hello".to_string(),
        })
        .unwrap(),
        json!({"type": "state_bind", "state_name": "input-text", "value": "hello"})
    );

    assert_eq!(
        serde_json::to_value(PropProvenance::Token {
            token_ref: ":color/primary".to_string(),
            category: "color".to_string(),
            token_name: "primary".to_string(),
        })
        .unwrap(),
        json!({
            "kind": "token",
            "token_ref": ":color/primary",
            "category": "color",
            "token_name": "primary"
        })
    );

    let op = RewriteOp::SetNodePropLiteral {
        node_id: "title".to_string(),
        prop: "size".to_string(),
        value: LiteralValue::Int(32),
    };
    assert_eq!(
        serde_json::to_value(&op).unwrap(),
        json!({
            "op": "set_node_prop_literal",
            "node_id": "title",
            "prop": "size",
            "value": {"type": "int", "value": 32}
        })
    );

    let color_tok = ColorTokenSnapshot {
        name: "primary".to_string(),
        light: "#2563EB".to_string(),
        dark: "#60A5FA".to_string(),
    };
    assert_eq!(
        serde_json::to_value(&color_tok).unwrap(),
        json!({"name": "primary", "light": "#2563EB", "dark": "#60A5FA"})
    );

    let num_tok = NumberTokenSnapshot {
        name: "md".to_string(),
        value: 16.0,
    };
    assert_eq!(
        serde_json::to_value(&num_tok).unwrap(),
        json!({"name": "md", "value": 16.0})
    );
}

#[test]
fn target_id_parsing_formatting_and_enumeration() {
    assert_eq!(TargetId::all().len(), 2);
    assert_eq!(TargetId::all(), &[TargetId::SwiftUi, TargetId::Compose]);

    assert_eq!(TargetId::parse("swiftui"), Some(TargetId::SwiftUi));
    assert_eq!(TargetId::parse("SwiftUI"), Some(TargetId::SwiftUi));
    assert_eq!(TargetId::parse("compose"), Some(TargetId::Compose));
    assert_eq!(TargetId::parse("jetpack-compose"), Some(TargetId::Compose));
    assert_eq!(TargetId::parse("jetpack_compose"), Some(TargetId::Compose));
    assert_eq!(TargetId::parse("web"), None);
    assert_eq!(TargetId::parse("winui3"), None);
    assert_eq!(TargetId::parse("gtk4"), None);
    assert_eq!(TargetId::parse("flutter"), None);
    assert_eq!(TargetId::parse(""), None);

    assert_eq!(TargetId::SwiftUi.as_str(), "swiftui");
    assert_eq!(TargetId::Compose.as_str(), "compose");

    for &target in TargetId::all() {
        assert_eq!(TargetId::parse(target.as_str()), Some(target));
        assert_eq!(target.to_string(), target.as_str());
    }
}

struct StubCompiler {
    target: TargetId,
    file_name: &'static str,
}

impl TargetCompiler for StubCompiler {
    fn target(&self) -> TargetId {
        self.target
    }

    fn compile(&self, app: &App) -> Result<CompiledBundle, CompileError> {
        let report = verify_app_for_target("", app, Some(self.target));
        if !report.valid {
            return Err(CompileError::VerificationFailed(report));
        }
        let mut files = BTreeMap::new();
        files.insert(self.file_name.to_string(), format!("app={}", app.name));
        Ok(CompiledBundle {
            target: self.target.as_str().to_string(),
            files,
            permissions: app.capabilities.iter().map(|c| c.name.clone()).collect(),
        })
    }
}

#[test]
fn compiler_registry_registers_and_dispatches_targets() {
    let app = parse_app(COUNTER_RFL).unwrap();
    let mut registry = CompilerRegistry::new();
    assert!(registry.supported_targets().is_empty());

    registry.register(StubCompiler {
        target: TargetId::Compose,
        file_name: "HomeScreen.kt",
    });

    assert_eq!(registry.supported_targets(), vec!["compose".to_string()]);

    // Alias lookup via compile_by_name
    let compose_bundle = registry.compile_by_name("jetpack-compose", &app).unwrap();
    assert_eq!(compose_bundle.target, "compose");
    assert_eq!(
        compose_bundle
            .files
            .get("HomeScreen.kt")
            .map(String::as_str),
        Some("app=CounterApp")
    );
    assert_eq!(
        compose_bundle.permissions,
        vec!["clipboard/copy".to_string()]
    );

    // Known TargetId that is not registered -> UnsupportedTarget
    let unregistered = registry.compile(TargetId::SwiftUi, &app).unwrap_err();
    assert!(matches!(unregistered, CompileError::UnsupportedTarget(ref t) if t == "swiftui"));

    // Register SwiftUi and compile directly
    registry.register(StubCompiler {
        target: TargetId::SwiftUi,
        file_name: "HomeView.swift",
    });
    assert_eq!(
        registry.supported_targets(),
        vec!["compose".to_string(), "swiftui".to_string()]
    );
    let swift_bundle = registry.compile(TargetId::SwiftUi, &app).unwrap();
    assert_eq!(swift_bundle.target, "swiftui");
    assert!(swift_bundle.files.contains_key("HomeView.swift"));

    // Completely unknown target name -> UnsupportedTarget
    let unknown = registry.compile_by_name("flutter", &app).unwrap_err();
    assert!(matches!(unknown, CompileError::UnsupportedTarget(ref t) if t == "flutter"));
}

#[test]
fn verify_for_target_enforces_capability_support_matrix() {
    assert_eq!(
        known_capabilities(),
        &[
            "clipboard/copy",
            "haptics/impact",
            "biometrics/authenticate",
            "http/get",
            "http/post",
            "http/post-json",
            "http/put-json",
            "http/patch-json",
            "http/delete",
            "storage/get",
            "storage/set",
            "storage/remove",
            "url/open",
            "device/uuid",
            "clock/now-ms"
        ]
    );

    for &target in TargetId::all() {
        for &cap in known_capabilities() {
            assert!(
                capability_supported_on(cap, target),
                "expected capability '{cap}' to be supported on {}",
                target
            );
        }
        assert!(!capability_supported_on("foo/bar", target));
    }

    // 1. clipboard/copy passes on all targets
    for &target in TargetId::all() {
        let rep = verify_source_for_target(COUNTER_RFL, Some(target));
        assert!(
            rep.valid,
            "counter.rfl (clipboard/copy) should verify for {}: {:?}",
            target, rep.diagnostics
        );
    }

    // 2. haptics/impact passes on all native targets
    let haptics_app = r#"
(app HapticsApp
  (capabilities
    (use haptics/impact))
  (screen Home
    (action buzz []
      (haptics/impact "medium"))
    (view
      (button :id "btn" :label "Buzz" :on-tap (call buzz)))))
"#;
    assert!(verify_source(haptics_app).valid);
    for &target in TargetId::all() {
        let rep = verify_source_for_target(haptics_app, Some(target));
        assert!(
            rep.valid,
            "haptics/impact should verify on {}: {:?}",
            target, rep.diagnostics
        );
    }

    // 3. biometrics/authenticate passes on all native targets
    let bio_app = r#"
(app BioApp
  (capabilities
    (use biometrics/authenticate))
  (screen Home
    (state authed :bool false)
    (action unlock []
      (set! authed (biometrics/authenticate "Confirm identity")))
    (view
      (vstack :id "root"
        (text :id "status" :value (if authed "Unlocked" "Locked"))
        (button :id "btn" :label "Unlock" :on-tap (call unlock))))))
"#;
    assert!(verify_source(bio_app).valid);
    for &target in TargetId::all() {
        assert!(verify_source_for_target(bio_app, Some(target)).valid);
    }

    // 4. Unknown capability foo/bar still fails with unknown_capability
    let unknown_cap_app = r#"
(app UnknownCapApp
  (capabilities
    (use foo/bar))
  (screen Home
    (action run []
      (await (foo/bar "x")))
    (view
      (button :id "btn" :label "Run" :on-tap (call run)))))
"#;
    let unknown_swift = verify_source_for_target(unknown_cap_app, Some(TargetId::SwiftUi));
    assert!(!unknown_swift.valid);
    assert!(
        unknown_swift
            .diagnostics
            .iter()
            .any(|d| d.code == "unknown_capability")
    );
    assert!(
        !unknown_swift.diagnostics.iter().any(|d| d.code == "E014"),
        "unknown capability should not emit E014"
    );

    for &target in TargetId::all() {
        assert!(
            capability_supported_on("http/get", target),
            "http/get support for {}",
            target.as_str()
        );
        assert!(
            capability_supported_on("http/post", target),
            "http/post support for {}",
            target.as_str()
        );
        assert!(
            capability_supported_on("http/post-json", target),
            "http/post-json support for {}",
            target.as_str()
        );
    }
}

#[test]
fn http_capabilities_support_builtin_response_types() {
    let source = r#"
(app NetApp
  (capabilities
    (use http/get)
    (use http/post)
    (use http/post-json))
  (fn describe-error [error HttpError] :string
    (match error
      (case HttpError/InvalidUrl "invalid url")
      (case (HttpError/RequestFailed message) message)))
  (fn header-count [response HttpResponse] :int
    (len (. response headers)))
  (fn first-header-name [response HttpResponse] :string
    (match (first (. response headers))
      (case (some header) (. header name))
      (case none "")))
  (screen Home
    (state status :int 0)
    (state body :string "")
    (state message :string "")
    (action load []
      (match (http/get "https://example.com/tasks")
        (case (ok response)
          (do (set! status (. response status))
              (set! body (. response body))
              (set! message (str (header-count response) " " (first-header-name response)))))
        (case (err error)
          (set! message (describe-error error)))))
    (action save []
      (match (http/post "https://example.com/tasks" body)
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! message (describe-error error)))))
    (action load-with-headers []
      (match (http/get "https://example.com/tasks"
               [(HttpHeader :name "Accept" :value "application/json")])
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! message (describe-error error)))))
    (action save-with-headers []
      (match (http/post "https://example.com/tasks" body
               [(HttpHeader :name "Authorization" :value "Bearer token")])
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! message (describe-error error)))))
    (action save-json []
      (match (http/post-json "https://example.com/tasks" "{\"title\":\"Review\"}"
               [(HttpHeader :name "Authorization" :value "Bearer token")])
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! message (describe-error error)))))
    (view
      (vstack :id "root"
        (text :id "status" :value (str status))
        (text :id "message" :value message)))))
"#;
    let app = parse_app(source).expect("http app should parse");
    assert!(app.find_record("HttpResponse").is_some());
    assert!(app.find_record("HttpHeader").is_some());
    assert!(app.find_enum("HttpError").is_some());
    let report = verify_source(source);
    assert!(
        report.valid,
        "http app should verify: {:?}",
        report.diagnostics
    );

    for &target in TargetId::all() {
        let target_report = verify_source_for_target(source, Some(target));
        assert!(
            target_report.valid,
            "http app should verify for {}: {:?}",
            target.as_str(),
            target_report.diagnostics
        );
    }

    let bad_arity = r#"
(app NetApp
  (capabilities (use http/get))
  (screen Home
    (state done :bool false)
    (action load []
      (match (http/get)
        (case (ok response) (set! done true))
        (case (err error) (set! done false))))
    (view (button :id "root" :label "Load" :on-tap (call load)))))
"#;
    let bad_arity_report = verify_source(bad_arity);
    assert!(
        bad_arity_report
            .diagnostics
            .iter()
            .any(|d| d.code == "capability_arity_mismatch")
    );

    let extra_arity = r#"
(app NetApp
  (capabilities (use http/post-json))
  (screen Home
    (state done :bool false)
    (action save []
      (match (http/post-json "https://example.com" "{}" [] [])
        (case (ok response) (set! done true))
        (case (err error) (set! done false))))
    (view (button :id "root" :label "Save" :on-tap (call save)))))
"#;
    let extra_arity_report = verify_source(extra_arity);
    assert!(
        extra_arity_report
            .diagnostics
            .iter()
            .any(|d| { d.code == "capability_arity_mismatch" && d.message.contains("2 to 3") })
    );

    let bad_headers_type = r#"
(app NetApp
  (capabilities (use http/get))
  (screen Home
    (state done :bool false)
    (action load []
      (match (http/get "https://example.com" "not headers")
        (case (ok response) (set! done true))
        (case (err error) (set! done false))))
    (view (button :id "root" :label "Load" :on-tap (call load)))))
"#;
    let bad_headers_report = verify_source(bad_headers_type);
    assert!(
        bad_headers_report
            .diagnostics
            .iter()
            .any(|d| d.code == "type_mismatch")
    );

    let undeclared = r#"
(app NetApp
  (screen Home
    (state done :bool false)
    (action load []
      (match (http/get "https://example.com")
        (case (ok response) (set! done true))
        (case (err error) (set! done false))))
    (view
      (button :id "load" :label "Load" :on-tap (call load)))))
"#;
    let undeclared_report = verify_source(undeclared);
    assert!(
        undeclared_report
            .diagnostics
            .iter()
            .any(|d| d.code == "undeclared_capability")
    );

    let pure_call = r#"
(app NetApp
  (capabilities (use http/get))
  (fn fetch-title [] :string
    (match (http/get "https://example.com")
      (case (ok response) (. response body))
      (case (err error) "error")))
  (screen Home
    (view (text :id "root" :value (fetch-title)))))
"#;
    let pure_report = verify_source(pure_call);
    assert!(
        pure_report
            .diagnostics
            .iter()
            .any(|d| d.code == "capability_in_pure_expr")
    );
}

#[tokio::test]
async fn mock_http_capabilities_return_successful_empty_responses() {
    let host = MockCapabilityHost::new();
    for (capability, args) in [
        (
            "http/get",
            vec![RuntimeValue::Str("https://example.com".to_string())],
        ),
        (
            "http/get",
            vec![
                RuntimeValue::Str("https://example.com".to_string()),
                RuntimeValue::List(Vec::new()),
            ],
        ),
        (
            "http/post",
            vec![
                RuntimeValue::Str("https://example.com".to_string()),
                RuntimeValue::Str("body".to_string()),
            ],
        ),
        (
            "http/post",
            vec![
                RuntimeValue::Str("https://example.com".to_string()),
                RuntimeValue::Str("body".to_string()),
                RuntimeValue::List(Vec::new()),
            ],
        ),
        (
            "http/post-json",
            vec![
                RuntimeValue::Str("https://example.com".to_string()),
                RuntimeValue::Str("{}".to_string()),
            ],
        ),
        (
            "http/post-json",
            vec![
                RuntimeValue::Str("https://example.com".to_string()),
                RuntimeValue::Str("{}".to_string()),
                RuntimeValue::List(Vec::new()),
            ],
        ),
    ] {
        let value = host.invoke(capability, &args).await.unwrap();
        let RuntimeValue::Result { ok: true, value } = value else {
            panic!("{capability} mock should return an ok result");
        };
        let RuntimeValue::Record { type_name, fields } = *value else {
            panic!("{capability} mock should return an HttpResponse record");
        };
        assert_eq!(type_name, "HttpResponse");
        assert_eq!(fields.get("status"), Some(&RuntimeValue::Int(200)));
        assert_eq!(fields.get("headers"), Some(&RuntimeValue::List(Vec::new())));
        assert_eq!(fields.get("body"), Some(&RuntimeValue::Str(String::new())));
    }
}

#[test]
fn text_field_parsing_and_bind_verification() {
    // Non-symbol :bind must fail parsing
    let non_symbol_bind = r#"
(app TestApp
  (screen Home
    (state s :string "")
    (view
      (text-field :id "tf" :bind "s"))))
"#;
    let parse_err = parse_app(non_symbol_bind).expect_err(":bind with string literal must fail");
    assert!(
        parse_err
            .to_string()
            .contains(":bind must be a state symbol")
    );

    // Missing :bind must fail verification
    let missing_bind = r#"
(app TestApp
  (screen Home
    (view
      (text-field :id "tf" :placeholder "Hello"))))
"#;
    let rep_missing = verify_source(missing_bind);
    assert!(!rep_missing.valid);
    assert!(
        rep_missing
            .diagnostics
            .iter()
            .any(|d| d.code == "missing_required_prop")
    );

    // Non-string state bound to :bind must fail verification with type_mismatch
    let non_string_bind = r#"
(app TestApp
  (screen Home
    (state count :int 0)
    (view
      (text-field :id "tf" :bind count))))
"#;
    let rep_type = verify_source(non_string_bind);
    assert!(!rep_type.valid);
    assert!(
        rep_type
            .diagnostics
            .iter()
            .any(|d| d.code == "type_mismatch")
    );

    // Undefined state bound to :bind must fail verification with unknown_state
    let undefined_bind = r#"
(app TestApp
  (screen Home
    (view
      (text-field :id "tf" :bind missing-state))))
"#;
    let rep_undef = verify_source(undefined_bind);
    assert!(!rep_undef.valid);
    assert!(
        rep_undef
            .diagnostics
            .iter()
            .any(|d| d.code == "unknown_state")
    );

    // text-field cannot have children
    let with_children = r#"
(app TestApp
  (screen Home
    (state s :string "")
    (view
      (text-field :id "tf" :bind s
        (text :id "child" :value "nope")))))
"#;
    let rep_child = verify_source(with_children);
    assert!(!rep_child.valid);
    assert!(
        rep_child
            .diagnostics
            .iter()
            .any(|d| d.code == "unexpected_children")
    );
}

#[test]
fn font_validation_accepts_presets_and_custom_strings_across_components() {
    let valid_fonts = r##"
(app FontApp
  (tokens
    (color :text :light "#111827" :dark "#F9FAFB")
    (space :sm 8)
    (radius :md 10))
  (screen Home
    (state note :string "")
    (view
      (vstack :id "root" :gap :space/sm
        (text :id "t_sys" :value "Sys" :font :system :weight :ultra-light)
        (text :id "t_def" :value "Def" :font :default :weight :thin)
        (text :id "t_rnd" :value "Rnd" :font :rounded :weight :light)
        (text :id "t_ser" :value "Ser" :font :serif :weight :regular)
        (text :id "t_mon" :value "Mon" :font :mono :weight :medium)
        (text :id "t_mns" :value "Mns" :font :monospaced :weight :semibold)
        (text :id "t_cus" :value "Custom" :font "Avenir Next" :weight :bold)
        (button :id "b_cus" :label "Go" :font "Georgia" :weight :heavy)
        (text-field :id "tf_cus" :placeholder "Code" :bind note :font "Menlo" :weight :black :align :leading :color :color/text :radius :radius/md)))))
"##;
    let report = verify_source(valid_fonts);
    assert!(
        report.valid,
        "expected all preset and custom fonts to verify, got: {:?}",
        report.diagnostics
    );

    // Reject empty and whitespace-only custom font strings
    let empty_font = r#"
(app BadFontApp
  (screen Home
    (state note :string "")
    (view
      (vstack :id "root"
        (text :id "t1" :value "Empty" :font "")
        (text-field :id "tf1" :bind note :font "   ")
        (button :id "b1" :label "Bad" :font :papyrus)))))
"#;
    let bad_rep = verify_source(empty_font);
    assert!(!bad_rep.valid);
    let invalid_count = bad_rep
        .diagnostics
        .iter()
        .filter(|d| d.code == "invalid_prop_value")
        .count();
    assert_eq!(invalid_count, 3);
}

#[test]
fn runtime_set_state_and_sync_shared_state() {
    let app = parse_app(COUNTER_RFL).unwrap();
    let mut rt = Runtime::new(app).unwrap();

    // Initial StateBind prop on memo_input
    let memo = rt.find_rendered_node("memo_input").unwrap();
    let bind_prop = memo.props.iter().find(|p| p.name == "bind").unwrap();
    assert_eq!(
        bind_prop.value,
        ResolvedPropValue::StateBind {
            state_name: "memo".to_string(),
            value: "".to_string(),
        }
    );
    assert_eq!(
        bind_prop.provenance,
        PropProvenance::Expression {
            source: "memo".to_string(),
        }
    );

    // set_state updates string state, bumps revision, and patches memo_input
    let diff = rt
        .set_state("memo", RuntimeValue::Str("Hello Refinel".to_string()))
        .unwrap();
    assert_eq!(diff.revision, 1);
    assert_eq!(
        diff.state_changes.get("memo"),
        Some(&RuntimeValue::Str("Hello Refinel".to_string()))
    );
    assert!(diff.full_tree.is_none());
    assert_eq!(diff.node_patches.len(), 1);
    assert_eq!(diff.node_patches[0].id, "memo_input");
    let updated_bind = diff.node_patches[0]
        .props
        .iter()
        .find(|p| p.name == "bind")
        .unwrap();
    assert_eq!(
        updated_bind.value,
        ResolvedPropValue::StateBind {
            state_name: "memo".to_string(),
            value: "Hello Refinel".to_string(),
        }
    );

    // set_state rejects unknown state and type mismatch
    let err_unknown = rt
        .set_state("nonexistent", RuntimeValue::Int(1))
        .unwrap_err();
    assert!(matches!(err_unknown, RuntimeError::UnknownState(_)));

    let err_type = rt.set_state("memo", RuntimeValue::Int(42)).unwrap_err();
    assert!(matches!(err_type, RuntimeError::TypeError(_)));

    // set_state on bool flips `if` branch and produces full_tree
    let flip_diff = rt.set_state("copied", RuntimeValue::Bool(true)).unwrap();
    assert_eq!(flip_diff.revision, 2);
    assert!(flip_diff.full_tree.is_some());
    assert_eq!(
        rt.find_rendered_node("copied_notice")
            .unwrap()
            .active_branch,
        Some(true)
    );

    // sync_shared_state on a variant with shared + local + type-conflicting states
    let variant_src = r##"
(app CounterVariant
  (tokens
    (color :bg :light "#FFFFFF" :dark "#000000"))
  (screen Home
    (state count :int 0)
    (state input-text :string "")
    (state copied :string "incompatible-type")
    (state local-only :bool true)
    (view
      (vstack :id "home" :bg :color/bg
        (text :id "title" :value (str "V2: " count) :size 20)
        (text-field :id "memo_input" :bind input-text)))))
"##;
    let variant_app = parse_app(variant_src).unwrap();
    let mut variant_rt = Runtime::new(variant_app).unwrap();

    let mut shared = BTreeMap::new();
    shared.insert("count".to_string(), RuntimeValue::Int(9));
    shared.insert(
        "input-text".to_string(),
        RuntimeValue::Str("Synced".to_string()),
    );
    shared.insert("copied".to_string(), RuntimeValue::Bool(true)); // incompatible (:bool vs :string) -> ignored
    shared.insert("other-variant-state".to_string(), RuntimeValue::Int(123)); // absent -> ignored

    let sync_diff = variant_rt.sync_shared_state(&shared).unwrap();
    assert_eq!(sync_diff.revision, 1);
    assert_eq!(variant_rt.state().get("count"), Some(&RuntimeValue::Int(9)));
    assert_eq!(
        variant_rt.state().get("input-text"),
        Some(&RuntimeValue::Str("Synced".to_string()))
    );
    // Type-incompatible and local-only keys stay untouched
    assert_eq!(
        variant_rt.state().get("copied"),
        Some(&RuntimeValue::Str("incompatible-type".to_string()))
    );
    assert_eq!(
        variant_rt.state().get("local-only"),
        Some(&RuntimeValue::Bool(true))
    );
    assert!(!variant_rt.state().contains_key("other-variant-state"));
    assert_eq!(sync_diff.state_changes.len(), 2);

    // Re-syncing identical shared state is a no-op (revision stays 1)
    let noop_diff = variant_rt.sync_shared_state(&shared).unwrap();
    assert_eq!(noop_diff.revision, 1);
    assert!(noop_diff.state_changes.is_empty());
    assert!(noop_diff.node_patches.is_empty());
    assert!(noop_diff.full_tree.is_none());
}

#[test]
fn rewrite_text_field_font_and_color_roundtrip() {
    // 1. Switch :font from keyword :rounded -> custom string "Georgia",
    //    switch :color from token :color/text -> hex literal "#DC2626",
    //    update :size & :weight, and add :align :center
    let (step1, app1) = apply_and_verify(
        COUNTER_RFL,
        &[
            RewriteOp::SetNodePropLiteral {
                node_id: "memo_input".to_string(),
                prop: "font".to_string(),
                value: LiteralValue::Str("Georgia".to_string()),
            },
            RewriteOp::SetNodePropLiteral {
                node_id: "memo_input".to_string(),
                prop: "weight".to_string(),
                value: LiteralValue::Keyword("bold".to_string()),
            },
            RewriteOp::SetNodePropLiteral {
                node_id: "memo_input".to_string(),
                prop: "size".to_string(),
                value: LiteralValue::Int(20),
            },
            RewriteOp::SetNodePropLiteral {
                node_id: "memo_input".to_string(),
                prop: "color".to_string(),
                value: LiteralValue::Str("#DC2626".to_string()),
            },
            RewriteOp::SetNodePropLiteral {
                node_id: "memo_input".to_string(),
                prop: "align".to_string(),
                value: LiteralValue::Keyword("center".to_string()),
            },
            RewriteOp::SetNodePropToken {
                node_id: "memo_input".to_string(),
                prop: "bg".to_string(),
                token_ref: ":color/surface".to_string(),
            },
        ],
    )
    .expect("step1 text-field rewrites should verify");

    assert!(step1.contains(":font \"Georgia\""));
    assert!(step1.contains(":weight :bold"));
    assert!(step1.contains(":size 20"));
    assert!(step1.contains(":color \"#DC2626\""));
    assert!(step1.contains(":align :center"));
    assert!(step1.contains(":bg :color/surface"));
    let tf1 = app1.screens[0].view.find_by_id("memo_input").unwrap();
    assert_eq!(
        tf1.prop("font").unwrap().value,
        PropValue::Literal(LiteralValue::Str("Georgia".to_string()))
    );

    // 2. Switch :font back from string "Georgia" -> keyword :mono,
    //    re-bind :color from literal -> token :color/primary,
    //    and remove optional :bg
    let (step2, app2) = apply_and_verify(
        &step1,
        &[
            RewriteOp::SetNodePropLiteral {
                node_id: "memo_input".to_string(),
                prop: "font".to_string(),
                value: LiteralValue::Keyword("mono".to_string()),
            },
            RewriteOp::SetNodePropToken {
                node_id: "memo_input".to_string(),
                prop: "color".to_string(),
                token_ref: ":color/primary".to_string(),
            },
            RewriteOp::RemoveNodeProp {
                node_id: "memo_input".to_string(),
                prop: "bg".to_string(),
            },
        ],
    )
    .expect("step2 text-field rewrites should verify");

    assert!(step2.contains(":font :mono"));
    assert!(step2.contains(":color :color/primary"));
    let tf2 = app2.screens[0].view.find_by_id("memo_input").unwrap();
    assert_eq!(
        tf2.prop("font").unwrap().value,
        PropValue::Literal(LiteralValue::Keyword("mono".to_string()))
    );
    assert!(tf2.prop("bg").is_none());

    // 3. Removing required :bind fails verification cleanly
    let err = apply_and_verify(
        &step2,
        &[RewriteOp::RemoveNodeProp {
            node_id: "memo_input".to_string(),
            prop: "bind".to_string(),
        }],
    )
    .expect_err("removing required :bind must fail verification");
    assert!(matches!(err, RewriteError::VerificationFailed(_)));
}

#[test]
fn abstract_icons_verify_render_and_reject_unknown() {
    assert!(known_icons().len() > 1500);
    for icon in [
        "copy",
        "plus",
        "check",
        "trash",
        "edit",
        "search",
        "settings",
        "close",
        "arrow-right",
        "sparkles",
        "refresh",
        "share",
        "heart",
        "star",
        "info",
    ] {
        assert!(is_known_icon(icon), "expected '{icon}' in known_icons");
    }
    assert!(!is_known_icon("nonexistent"));

    let valid_src = r##"
(app IconApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (space :md 16))
  (screen Home
    (view
      (vstack :id "root" :gap :space/md :bg :color/bg
        (text :id "heading" :value "Info" :icon :icon/info :color :color/text)
        (button :id "copy_btn" :label "Copy" :icon :icon/copy :bg :color/primary)
        (button :id "magic_btn" :label "AI" :icon :icon/sparkles)
        (button :id "next_btn" :label "Next" :icon :icon/arrow-right)))))
"##;
    let report = verify_source(valid_src);
    assert!(
        report.valid,
        "valid icon app should verify: {:?}",
        report.diagnostics
    );

    let app = parse_app(valid_src).unwrap();
    let copy_btn_ast = app.screens[0].view.find_by_id("copy_btn").unwrap();
    assert_eq!(
        copy_btn_ast.prop("icon").unwrap().value,
        PropValue::IconRef {
            name: "copy".to_string(),
            raw: ":icon/copy".to_string(),
        }
    );

    let rt = Runtime::new(app).unwrap();
    let rendered_btn = rt.find_rendered_node("copy_btn").unwrap();
    let icon_prop = rendered_btn
        .props
        .iter()
        .find(|p| p.name == "icon")
        .unwrap();
    let expected_shapes = refinel_core::resolve_icon_shapes("copy");
    assert!(!expected_shapes.is_empty());
    assert_eq!(
        icon_prop.value,
        ResolvedPropValue::Icon {
            name: "copy".to_string(),
            shapes: expected_shapes.clone(),
        }
    );
    assert_eq!(
        icon_prop.provenance,
        PropProvenance::Literal {
            source: ":icon/copy".to_string(),
        }
    );

    // JSON wire contract for ResolvedPropValue::Icon and ColorPair
    assert_eq!(
        serde_json::to_value(&icon_prop.value).unwrap(),
        json!({"type": "icon", "name": "copy", "shapes": expected_shapes})
    );
    // Backward-compatible deserialization when "shapes" is omitted
    let legacy: ResolvedPropValue =
        serde_json::from_value(json!({"type": "icon", "name": "copy"})).unwrap();
    assert_eq!(
        legacy,
        ResolvedPropValue::Icon {
            name: "copy".to_string(),
            shapes: Vec::new(),
        }
    );
    let pair = ColorPair {
        light: "#FFFFFF".to_string(),
        dark: "#0F172A".to_string(),
    };
    assert_eq!(
        serde_json::to_value(&pair).unwrap(),
        json!({"light": "#FFFFFF", "dark": "#0F172A"})
    );

    // Unknown icon :icon/foo must be rejected
    let unknown_icon_src = r#"
(app BadIconApp
  (screen Home
    (view
      (vstack :id "root"
        (button :id "b1" :label "Oops" :icon :icon/foo)))))
"#;
    let bad_rep = verify_source(unknown_icon_src);
    assert!(!bad_rep.valid);
    assert!(
        bad_rep
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "unknown_icon")
    );

    // Invalid prop value (string or plain keyword) and invalid node kind (vstack)
    let bad_usage = r#"
(app BadIconUsage
  (screen Home
    (view
      (vstack :id "root" :icon :icon/copy
        (text :id "t1" :value "Hi" :icon "copy")
        (button :id "b1" :label "Go" :icon :copy)))))
"#;
    let bad_usage_rep = verify_source(bad_usage);
    assert!(!bad_usage_rep.valid);
    let codes: Vec<&str> = bad_usage_rep
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert!(codes.contains(&"invalid_prop"));
    assert!(codes.iter().filter(|c| **c == "invalid_prop_value").count() == 2);
}

#[test]
fn tokens_snapshot_computes_exact_usage_counts_and_updates_on_reload() {
    let app = parse_app(COUNTER_RFL).unwrap();
    let mut rt = Runtime::new(app).unwrap();
    let snap = rt.snapshot();

    // Exact token usage counts across the entire active screen AST (including both `if` branches)
    assert_eq!(snap.tokens.usage_counts.get(":color/text"), Some(&3));
    assert_eq!(snap.tokens.usage_counts.get(":color/surface"), Some(&2));
    assert_eq!(snap.tokens.usage_counts.get(":color/bg"), Some(&1));
    assert_eq!(snap.tokens.usage_counts.get(":color/primary"), Some(&1));
    assert_eq!(snap.tokens.usage_counts.get(":color/on-accent"), Some(&1));
    assert_eq!(snap.tokens.usage_counts.get(":space/sm"), Some(&2));
    assert_eq!(snap.tokens.usage_counts.get(":space/md"), Some(&1));
    assert_eq!(snap.tokens.usage_counts.get(":space/lg"), Some(&1));
    assert_eq!(snap.tokens.usage_counts.get(":radius/md"), Some(&3));

    // Detaching :color/text on memo_input reduces usage count from 3 -> 2 and marks tokens_changed
    let (_updated, new_app) = apply_and_verify(
        COUNTER_RFL,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "memo_input".to_string(),
            prop: "color".to_string(),
            value: LiteralValue::Str("#DC2626".to_string()),
        }],
    )
    .unwrap();
    let diff = rt.reload(new_app).unwrap();
    assert!(diff.tokens_changed);
    let next_tokens = diff.tokens.expect("updated tokens snapshot expected");
    assert_eq!(next_tokens.usage_counts.get(":color/text"), Some(&2));
}

#[test]
fn rewrite_set_icon_and_toggle_stack_axis() {
    // 1. SetNodePropIcon inserts and replaces :icon/:icon/*
    let op_icon = RewriteOp::SetNodePropIcon {
        node_id: "copy_btn".to_string(),
        prop: "icon".to_string(),
        icon_ref: ":icon/copy".to_string(),
    };
    assert_eq!(
        serde_json::to_value(&op_icon).unwrap(),
        json!({
            "op": "set_node_prop_icon",
            "node_id": "copy_btn",
            "prop": "icon",
            "icon_ref": ":icon/copy"
        })
    );

    let (with_icon, app1) = apply_and_verify(COUNTER_RFL, &[op_icon]).unwrap();
    assert!(with_icon.contains(":icon :icon/copy"));
    assert_eq!(
        app1.screens[0]
            .view
            .find_by_id("copy_btn")
            .unwrap()
            .prop("icon")
            .unwrap()
            .value,
        PropValue::IconRef {
            name: "copy".to_string(),
            raw: ":icon/copy".to_string(),
        }
    );

    let (replaced_icon, app2) = apply_and_verify(
        &with_icon,
        &[RewriteOp::SetNodePropIcon {
            node_id: "copy_btn".to_string(),
            prop: "icon".to_string(),
            icon_ref: "sparkles".to_string(),
        }],
    )
    .unwrap();
    assert!(replaced_icon.contains(":icon :icon/sparkles"));
    assert_eq!(
        app2.screens[0]
            .view
            .find_by_id("copy_btn")
            .unwrap()
            .prop("icon")
            .unwrap()
            .value,
        PropValue::IconRef {
            name: "sparkles".to_string(),
            raw: ":icon/sparkles".to_string(),
        }
    );

    // Unknown icon fails apply_and_verify
    let bad_icon_err = apply_and_verify(
        COUNTER_RFL,
        &[RewriteOp::SetNodePropIcon {
            node_id: "copy_btn".to_string(),
            prop: "icon".to_string(),
            icon_ref: ":icon/unknown-glyph".to_string(),
        }],
    )
    .unwrap_err();
    assert!(matches!(bad_icon_err, RewriteError::VerificationFailed(_)));

    // 2. ToggleStackAxis swaps hstack <-> vstack surgically preserving props & children
    let toggle_op = RewriteOp::ToggleStackAxis {
        node_id: "buttons".to_string(),
    };
    assert_eq!(
        serde_json::to_value(&toggle_op).unwrap(),
        json!({"op": "toggle_stack_axis", "node_id": "buttons"})
    );

    let (toggled_v, app_v) = apply_and_verify(COUNTER_RFL, &[toggle_op]).unwrap();
    let buttons_v = app_v.screens[0].view.find_by_id("buttons").unwrap();
    assert_eq!(buttons_v.kind, ViewKind::VStack);
    assert_eq!(buttons_v.children.len(), 2);
    assert_eq!(buttons_v.children[0].id.as_deref(), Some("inc_btn"));
    assert_eq!(buttons_v.children[1].id.as_deref(), Some("copy_btn"));
    assert!(toggled_v.contains("(vstack :id \"buttons\" :gap :space/sm"));

    // Toggle back to hstack
    let (toggled_h, app_h) = apply_and_verify(
        &toggled_v,
        &[RewriteOp::ToggleStackAxis {
            node_id: "buttons".to_string(),
        }],
    )
    .unwrap();
    assert_eq!(
        app_h.screens[0].view.find_by_id("buttons").unwrap().kind,
        ViewKind::HStack
    );
    assert_eq!(toggled_h, COUNTER_RFL);

    // ToggleStackAxis with :align :leading maps cleanly to :align :top and back
    let aligned_src = r#"
(app AlignApp
  (screen Home
    (view
      (vstack :id "root" :align :leading
        (text :id "a" :value "A")))))
"#;
    let (aligned_h, app_ah) = apply_and_verify(
        aligned_src,
        &[RewriteOp::ToggleStackAxis {
            node_id: "root".to_string(),
        }],
    )
    .unwrap();
    assert_eq!(app_ah.screens[0].view.kind, ViewKind::HStack);
    assert!(aligned_h.contains(":align :top"));

    // Main-axis alignment swaps to the other axis, while corner anchors stay put.
    let main_axis_src = r#"
(app MainAxisApp
  (screen Home
    (view
      (vstack :id "root" :align :bottom
        (text :id "a" :value "A")))))
"#;
    let (main_axis_h, _) = apply_and_verify(
        main_axis_src,
        &[RewriteOp::ToggleStackAxis {
            node_id: "root".to_string(),
        }],
    )
    .unwrap();
    assert!(main_axis_h.contains(":align :trailing"));

    let corner_src = r#"
(app CornerApp
  (screen Home
    (view
      (vstack :id "root" :align :bottom-trailing
        (text :id "a" :value "A")))))
"#;
    let (corner_h, _) = apply_and_verify(
        corner_src,
        &[RewriteOp::ToggleStackAxis {
            node_id: "root".to_string(),
        }],
    )
    .unwrap();
    assert!(corner_h.contains(":align :bottom-trailing"));

    // Reject non-stack target with RewriteError::InvalidOperation
    let err_non_stack = apply_and_verify(
        COUNTER_RFL,
        &[RewriteOp::ToggleStackAxis {
            node_id: "title".to_string(),
        }],
    )
    .unwrap_err();
    assert!(matches!(err_non_stack, RewriteError::InvalidOperation(_)));
}

#[test]
fn align_anchor_defaults_to_top_leading_and_accepts_aliases() {
    use refinel_core::{AlignAnchor, AxisAlign};

    assert_eq!(AlignAnchor::from_keyword(None), AlignAnchor::TOP_LEADING);
    assert_eq!(
        AlignAnchor::TOP_LEADING,
        AlignAnchor::new(AxisAlign::Start, AxisAlign::Start)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("left")),
        AlignAnchor::LEADING
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("right")),
        AlignAnchor::new(AxisAlign::End, AxisAlign::Center)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("right-bottom")),
        AlignAnchor::new(AxisAlign::End, AxisAlign::End)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("center")),
        AlignAnchor::CENTER
    );
}

#[test]
fn verify_stacks_accept_two_dimensional_align_keywords() {
    let valid = r#"
(app AlignApp
  (screen Home
    (view
      (vstack :id "root" :height :fill :align :top-leading
        (hstack :id "row" :width :fill :align :leading
          (text :id "a" :value "A"))
        (vstack :id "panel" :height 120 :align :bottom-trailing
          (text :id "b" :value "B"))
        (vstack :id "left_alias" :align :left
          (text :id "c" :value "C"))
        (vstack :id "right_alias" :align :right
          (text :id "d" :value "D"))
        (vstack :id "corner_alias" :align :right-bottom
          (text :id "e" :value "E"))))))
"#;
    assert!(verify_source(valid).valid);

    let invalid = r#"
(app BadAlignApp
  (screen Home
    (view
      (vstack :id "root" :align :diagonal
        (text :id "a" :value "A")))))
"#;
    let report = verify_source(invalid);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value" && d.message.contains(":align"))
    );
}

#[test]
fn align_anchor_defaults_to_top_leading_and_parses_all_keywords() {
    use refinel_core::{AlignAnchor, AxisAlign};

    assert_eq!(AlignAnchor::from_keyword(None), AlignAnchor::TOP_LEADING);
    assert_eq!(
        AlignAnchor::from_keyword(Some("unknown")),
        AlignAnchor::TOP_LEADING
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("center")),
        AlignAnchor::CENTER
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some(":top-leading")),
        AlignAnchor::new(AxisAlign::Start, AxisAlign::Start)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("leading")),
        AlignAnchor::new(AxisAlign::Start, AxisAlign::Center)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("trailing")),
        AlignAnchor::new(AxisAlign::End, AxisAlign::Center)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("top")),
        AlignAnchor::new(AxisAlign::Center, AxisAlign::Start)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("bottom")),
        AlignAnchor::new(AxisAlign::Center, AxisAlign::End)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("top-trailing")),
        AlignAnchor::new(AxisAlign::End, AxisAlign::Start)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("bottom-leading")),
        AlignAnchor::new(AxisAlign::Start, AxisAlign::End)
    );
    assert_eq!(
        AlignAnchor::from_keyword(Some("bottom-trailing")),
        AlignAnchor::new(AxisAlign::End, AxisAlign::End)
    );
}

#[test]
fn verify_text_wrap_accepts_modes_and_rejects_invalid_values() {
    let valid = r#"
(app WrapApp
  (styles
    (style :clamped :wrap :ellipsis))
  (screen Home
    (view
      (vstack :id "root" :width 200
        (text :id "a" :value "Long label" :wrap :wrap)
        (text :id "b" :value "Long label" :wrap :nowrap)
        (text :id "c" :value "Long label" :wrap :ellipsis :style :style/clamped)
        (text :id "d" :value "Long label" :wrap false)))))
"#;
    let report = verify_source(valid);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    // TextWrap parsing and runtime resolution agree on canonical modes and bool aliases.
    let app = parse_app(valid).expect("parse wrap app");
    let node = app.screens[0].view.find_by_id("b").unwrap();
    assert_eq!(
        refinel_core::TextWrap::from_node(node),
        refinel_core::TextWrap::NoWrap
    );
    let rt = Runtime::new(app).expect("runtime");
    let tree = rt.tree();
    let node = tree.find_by_id("c").expect("styled wrap node");
    let wrap = node.props.iter().find(|p| p.name == "wrap").expect("wrap");
    assert_eq!(
        wrap.value,
        ResolvedPropValue::Keyword {
            value: "ellipsis".to_string()
        }
    );
    let node = tree.find_by_id("d").expect("bool wrap node");
    let wrap = node.props.iter().find(|p| p.name == "wrap").expect("wrap");
    assert_eq!(
        refinel_core::TextWrap::from_resolved(Some(&wrap.value)),
        refinel_core::TextWrap::NoWrap
    );

    let invalid_value = r#"
(app BadWrapApp
  (screen Home
    (view
      (vstack :id "root"
        (text :id "a" :value "A" :wrap :middle)))))
"#;
    let report = verify_source(invalid_value);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value" && d.message.contains(":wrap"))
    );

    let invalid_kind = r#"
(app BadWrapTargetApp
  (screen Home
    (view
      (vstack :id "root"
        (button :id "b" :label "B" :wrap :nowrap)))))
"#;
    let report = verify_source(invalid_kind);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop" && d.message.contains(":wrap"))
    );
}

#[test]
fn rewrite_move_node_reorders_cross_moves_and_enforces_safety_guards() {
    let move_op = RewriteOp::MoveNode {
        node_id: "copy_btn".to_string(),
        target_parent_id: "buttons".to_string(),
        index: 0,
    };
    assert_eq!(
        serde_json::to_value(&move_op).unwrap(),
        json!({
            "op": "move_node",
            "node_id": "copy_btn",
            "target_parent_id": "buttons",
            "index": 0
        })
    );

    // 1. Sibling reorder within same container (copy_btn -> index 0)
    let (reordered, app1) = apply_and_verify(COUNTER_RFL, &[move_op]).unwrap();
    let buttons1 = app1.screens[0].view.find_by_id("buttons").unwrap();
    let ids1: Vec<&str> = buttons1
        .children
        .iter()
        .filter_map(|c| c.id.as_deref())
        .collect();
    assert_eq!(ids1, vec!["copy_btn", "inc_btn"]);

    // Reorder forward (copy_btn -> index 99 clamped to end)
    let (_reordered_back, app2) = apply_and_verify(
        &reordered,
        &[RewriteOp::MoveNode {
            node_id: "copy_btn".to_string(),
            target_parent_id: "buttons".to_string(),
            index: 99,
        }],
    )
    .unwrap();
    let buttons2 = app2.screens[0].view.find_by_id("buttons").unwrap();
    let ids2: Vec<&str> = buttons2
        .children
        .iter()
        .filter_map(|c| c.id.as_deref())
        .collect();
    assert_eq!(ids2, vec!["inc_btn", "copy_btn"]);

    // 2. Cross-stack move: vstack (home) -> hstack (buttons)
    let (moved_in, app3) = apply_and_verify(
        COUNTER_RFL,
        &[RewriteOp::MoveNode {
            node_id: "title".to_string(),
            target_parent_id: "buttons".to_string(),
            index: 1,
        }],
    )
    .unwrap();
    let home3 = app3.screens[0].view.find_by_id("home").unwrap();
    let home_ids: Vec<&str> = home3
        .children
        .iter()
        .filter_map(|c| c.id.as_deref())
        .collect();
    assert_eq!(home_ids, vec!["memo_input", "copied_notice", "buttons"]);
    let buttons3 = app3.screens[0].view.find_by_id("buttons").unwrap();
    let btn_ids: Vec<&str> = buttons3
        .children
        .iter()
        .filter_map(|c| c.id.as_deref())
        .collect();
    assert_eq!(btn_ids, vec!["inc_btn", "title", "copy_btn"]);

    // Cross-stack move back: hstack (buttons) -> vstack (home) at index 0
    let (_moved_back, app4) = apply_and_verify(
        &moved_in,
        &[RewriteOp::MoveNode {
            node_id: "title".to_string(),
            target_parent_id: "home".to_string(),
            index: 0,
        }],
    )
    .unwrap();
    let home4 = app4.screens[0].view.find_by_id("home").unwrap();
    assert_eq!(home4.children[0].id.as_deref(), Some("title"));

    // Move multiline node (copy_btn) into empty container (spacer)
    let (_into_empty, app5) = apply_and_verify(
        COUNTER_RFL,
        &[RewriteOp::MoveNode {
            node_id: "copy_btn".to_string(),
            target_parent_id: "spacer".to_string(),
            index: 0,
        }],
    )
    .unwrap();
    let spacer = app5.screens[0].view.find_by_id("spacer").unwrap();
    assert_eq!(spacer.children.len(), 1);
    assert_eq!(spacer.children[0].id.as_deref(), Some("copy_btn"));

    // 3. Cycle rejection: self and descendant
    let self_err = apply_and_verify(
        COUNTER_RFL,
        &[RewriteOp::MoveNode {
            node_id: "buttons".to_string(),
            target_parent_id: "buttons".to_string(),
            index: 0,
        }],
    )
    .unwrap_err();
    assert!(matches!(self_err, RewriteError::InvalidMove(_)));

    let desc_err = apply_and_verify(
        COUNTER_RFL,
        &[RewriteOp::MoveNode {
            node_id: "home".to_string(),
            target_parent_id: "buttons".to_string(),
            index: 0,
        }],
    )
    .unwrap_err();
    assert!(matches!(desc_err, RewriteError::InvalidMove(_)));

    // 4. Non-container target rejection (text, button, text-field, if)
    for bad_target in ["title", "inc_btn", "memo_input", "copied_notice"] {
        let err = apply_and_verify(
            COUNTER_RFL,
            &[RewriteOp::MoveNode {
                node_id: "copy_btn".to_string(),
                target_parent_id: bad_target.to_string(),
                index: 0,
            }],
        )
        .unwrap_err();
        assert!(
            matches!(err, RewriteError::InvalidMove(_)),
            "expected InvalidMove when targeting non-container '{bad_target}', got {err:?}"
        );
    }

    // 5. `for` loop boundary rejection (moving out of `for`, into `for`, or targeting `for`)
    let with_for = r#"
(app LoopApp
  (screen Home
    (view
      (vstack :id "root"
        (for :id "loop_items" [item items]
          (vstack :id "row_container"
            (text :id "row_label" :value "Item")))
        (vstack :id "outside_box"
          (text :id "outside_text" :value "Outside"))))))
"#;
    let out_of_for = apply_rewrites(
        with_for,
        &[RewriteOp::MoveNode {
            node_id: "row_label".to_string(),
            target_parent_id: "outside_box".to_string(),
            index: 0,
        }],
    )
    .unwrap_err();
    match out_of_for {
        RewriteError::InvalidMove(msg) => {
            assert!(
                msg.contains("cannot move node across for loop boundary"),
                "unexpected message: {msg}"
            );
        }
        other => panic!("expected InvalidMove for out-of-for move, got {other:?}"),
    }

    let into_for = apply_rewrites(
        with_for,
        &[RewriteOp::MoveNode {
            node_id: "outside_text".to_string(),
            target_parent_id: "row_container".to_string(),
            index: 0,
        }],
    )
    .unwrap_err();
    match into_for {
        RewriteError::InvalidMove(msg) => {
            assert!(
                msg.contains("cannot move node across for loop boundary"),
                "unexpected message: {msg}"
            );
        }
        other => panic!("expected InvalidMove for into-for move, got {other:?}"),
    }

    let target_for = apply_rewrites(
        with_for,
        &[RewriteOp::MoveNode {
            node_id: "outside_text".to_string(),
            target_parent_id: "loop_items".to_string(),
            index: 0,
        }],
    )
    .unwrap_err();
    assert!(matches!(target_for, RewriteError::InvalidMove(_)));
}

#[test]
fn parse_and_verify_tasks_example_and_pure_logic_constructs() {
    let app = parse_app(TASKS_EXAMPLE_RFL).expect("examples/tasks.rfl should parse");
    assert_eq!(app.name, "TasksApp");
    assert_eq!(app.capabilities.len(), 1);
    assert_eq!(app.capabilities[0].name, "clipboard/copy");
    assert_eq!(app.records.len(), 1);
    assert_eq!(app.records[0].name, "Task");
    assert_eq!(app.records[0].fields.len(), 4);
    assert_eq!(app.enums.len(), 2);
    assert_eq!(app.enums[0].name, "Filter");
    assert_eq!(app.enums[1].name, "ValidationError");
    assert_eq!(app.functions.len(), 5);
    assert!(app.needs_logic_support());

    let home = &app.screens[0];
    assert_eq!(home.name, "Home");
    assert_eq!(home.functions.len(), 3);
    assert_eq!(home.states.len(), 6);
    assert_eq!(home.actions.len(), 5);
    assert_eq!(
        home.states[0].ty,
        ValueType::List(Box::new(ValueType::Named("Task".to_string())))
    );
    assert_eq!(home.states[3].ty, ValueType::Named("Filter".to_string()));
    let task_list_node = home
        .view
        .find_by_id("task_list")
        .expect("tasks.rfl should contain task_list for node");
    assert_eq!(task_list_node.kind, ViewKind::For);
    let for_loop = task_list_node.for_loop.as_ref().expect("for_loop metadata");
    assert_eq!(for_loop.item_name, "task");
    assert!(for_loop.key.is_some());
    assert_eq!(task_list_node.children.len(), 1);
    assert_eq!(task_list_node.children[0].id.as_deref(), Some("task_row"));

    let report = verify_source(TASKS_EXAMPLE_RFL);
    assert!(
        report.valid,
        "examples/tasks.rfl must verify cleanly, got: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.is_empty(),
        "examples/tasks.rfl should have zero diagnostics, got: {:?}",
        report.diagnostics
    );

    for &target in TargetId::all() {
        let rep = verify_source_for_target(TASKS_EXAMPLE_RFL, Some(target));
        assert!(
            rep.valid,
            "examples/tasks.rfl should verify for target {}: {:?}",
            target, rep.diagnostics
        );
    }

    // Named pure function callbacks & inline lambdas in all HOFs, plus let & match
    let hof_src = r##"
(app HofApp
  (record Item
    (id :int)
    (score :float)
    (active :bool))

  (enum Mode
    Fast
    (Custom :int))

  (fn is-active [it Item] :bool
    (. it active))

  (fn item-score [it Item] :float
    (. it score))

  (fn item-id [it Item] :int
    (. it id))

  (fn sum-ids [acc :int it Item] :int
    (+ acc (. it id)))

  (fn double-int [n :int] :int
    (* n 2))

  (fn format-err [msg :string] :string
    (str "ERR:" msg))

  (fn positive-only [n :int] (result :int :string)
    (if (> n 0)
      (ok n)
      (err "must be positive")))

  (fn named-hof-pipeline [items (list Item) raw :string mode Mode] :int
    (let [active-items (filter items is-active)
          sorted (sort-by active-items item-score)
          ids (map sorted item-id)
          total (fold sorted 0 sum-ids)
          found (find sorted is-active)
          found-id (unwrap-or (map-some found item-id) 0)
          any-act (any? items is-active)
          all-act (all? active-items is-active)
          parsed (map-err
                   (map-ok (and-then (parse-int raw) positive-only) double-int)
                   format-err)
          mode-bonus (match mode
                       (case Mode/Fast 1)
                       (case (Mode/Custom n) n))]
      (+ total (+ found-id (+ (len ids) (+ mode-bonus (+ (unwrap-or parsed 0) (if (and any-act all-act) 1 0))))))))

  (screen Home
    (fn screen-helper [n :int] :int
      (let [doubled (double-int n)]
        (+ doubled 1)))

    (view
      (vstack :id "root"
        (text :id "t" :value (str (screen-helper 4)))))))
"##;
    let hof_report = verify_source(hof_src);
    assert!(
        hof_report.valid,
        "named HOF callbacks & pure constructs should verify cleanly, got: {:?}",
        hof_report.diagnostics
    );
    assert!(hof_report.diagnostics.is_empty());
}

#[test]
fn verify_rejects_pure_function_effect_and_state_violations() {
    // 1. capability_in_pure_expr (app fn, screen fn, and view expr)
    let cap_in_pure = r#"
(app CapPureApp
  (capabilities
    (use clipboard/copy))
  (fn app-bad [s :string] :string
    (let [u (clipboard/copy s)]
      s))
  (screen Home
    (state msg :string "hi")
    (fn screen-bad [s :string] :string
      (let [u (clipboard/copy s)]
        s))
    (view
      (vstack :id "root"
        (text :id "t" :value (let [u (clipboard/copy msg)] msg))))))
"#;
    let rep_cap = verify_source(cap_in_pure);
    assert!(!rep_cap.valid);
    let cap_errs = rep_cap
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.code == "capability_in_pure_expr")
        .count();
    assert_eq!(
        cap_errs, 3,
        "expected capability_in_pure_expr in app fn, screen fn, and view; got: {:?}",
        rep_cap.diagnostics
    );

    // 2. impure_in_pure_expr (set!, await, do inside pure fn)
    let impure_in_pure = r#"
(app ImpureFormsApp
  (capabilities
    (use clipboard/copy))
  (fn bad-set [x :int] :int
    (set! x 1))
  (fn bad-await [s :string] :string
    (await (clipboard/copy s)))
  (fn bad-do [x :int] :int
    (do x (+ x 1)))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "t" :value "ok")))))
"#;
    let rep_impure = verify_source(impure_in_pure);
    assert!(!rep_impure.valid);
    let impure_errs = rep_impure
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.code == "impure_in_pure_expr")
        .count();
    assert_eq!(
        impure_errs, 3,
        "expected impure_in_pure_expr for set!, await, and do; got: {:?}",
        rep_impure.diagnostics
    );

    // 3. impure_state_access (direct state read inside screen-level pure fn)
    let state_in_fn = r#"
(app StateAccessApp
  (screen Home
    (state count :int 0)
    (fn bad-read [] :int
      (+ count 1))
    (view
      (vstack :id "root"
        (text :id "t" :value (str count))))))
"#;
    let rep_state = verify_source(state_in_fn);
    assert!(!rep_state.valid);
    assert!(
        rep_state
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "impure_state_access"),
        "expected impure_state_access diagnostic, got: {:?}",
        rep_state.diagnostics
    );
}

#[test]
fn verify_rejects_recursive_pure_functions_and_direct_recursive_types() {
    // 1. Direct recursion in app pure fn
    let direct_rec = r#"
(app DirectRecApp
  (fn fact [n :int] :int
    (if (<= n 1) 1 (* n (fact (- n 1)))))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "t" :value (str (fact 5)))))))
"#;
    let rep_direct = verify_source(direct_rec);
    assert!(!rep_direct.valid);
    assert!(
        rep_direct
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "recursive_pure_function"),
        "expected recursive_pure_function for direct recursion, got: {:?}",
        rep_direct.diagnostics
    );

    // 2. Mutual recursion in app pure fns
    let mutual_rec = r#"
(app MutualRecApp
  (fn is-even [n :int] :bool
    (if (= n 0) true (is-odd (- n 1))))
  (fn is-odd [n :int] :bool
    (if (= n 0) false (is-even (- n 1))))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "t" :value (if (is-even 4) "even" "odd"))))))
"#;
    let rep_mutual = verify_source(mutual_rec);
    assert!(!rep_mutual.valid);
    assert!(
        rep_mutual
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "recursive_pure_function"),
        "expected recursive_pure_function for mutual recursion, got: {:?}",
        rep_mutual.diagnostics
    );

    // 3. Direct & mutual recursive records rejected with recursive_type
    let direct_rec_type = r#"
(app BadRecTypeApp
  (record Node
    (value :int)
    (next Node))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "t" :value "hi")))))
"#;
    let rep_ty = verify_source(direct_rec_type);
    assert!(!rep_ty.valid);
    assert!(
        rep_ty
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "recursive_type"),
        "expected recursive_type for direct self-recursive record, got: {:?}",
        rep_ty.diagnostics
    );

    let mutual_rec_type = r#"
(app MutualRecTypeApp
  (record Alpha
    (beta Beta))
  (record Beta
    (alpha Alpha))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "t" :value "hi")))))
"#;
    let rep_mut_ty = verify_source(mutual_rec_type);
    assert!(!rep_mut_ty.valid);
    assert!(
        rep_mut_ty
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "recursive_type"),
        "expected recursive_type for mutually recursive records, got: {:?}",
        rep_mut_ty.diagnostics
    );

    // 4. Indirect recursion through (list Self) IS allowed
    let list_indirected = r#"
(app TreeApp
  (record TreeNode
    (label :string)
    (children (list TreeNode)))
  (fn leaf [label :string] TreeNode
    (TreeNode :label label :children (empty-list TreeNode)))
  (screen Home
    (state root TreeNode (leaf "Root"))
    (view
      (vstack :id "root"
        (text :id "t" :value (. root label))))))
"#;
    let rep_tree = verify_source(list_indirected);
    assert!(
        rep_tree.valid,
        "(list Self) indirection must be allowed, got: {:?}",
        rep_tree.diagnostics
    );
}

#[test]
fn verify_rejects_match_exhaustiveness_unreachable_arm_lambda_and_record_field_errors() {
    // 1. non_exhaustive_match on enum, result, option, and bool
    let non_exhaustive = r#"
(app MatchErrApp
  (enum Color Red Green Blue)

  (fn bad-enum [c Color] :string
    (match c
      (case Color/Red "red")
      (case Color/Green "green")))

  (fn bad-result [r (result :int :string)] :int
    (match r
      (case (ok v) v)))

  (fn bad-option [o (option :int)] :int
    (match o
      (case (some v) v)))

  (fn bad-bool [b :bool] :int
    (match b
      (case true 1)))

  (screen Home
    (view
      (vstack :id "root"
        (text :id "t" :value "ok")))))
"#;
    let rep_match = verify_source(non_exhaustive);
    assert!(!rep_match.valid);
    let non_ex_count = rep_match
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.code == "non_exhaustive_match")
        .count();
    assert_eq!(
        non_ex_count, 4,
        "expected 4 non_exhaustive_match errors (enum, result, option, bool), got: {:?}",
        rep_match.diagnostics
    );

    // 2. unreachable_match_arm warning after wildcard
    let unreachable_arm = r#"
(app UnreachableApp
  (enum Status Open Closed)
  (fn describe [s Status] :string
    (match s
      (case _ "any")
      (case Status/Closed "never")))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "t" :value (describe Status/Open))))))
"#;
    let rep_unreach = verify_source(unreachable_arm);
    assert!(
        rep_unreach.valid,
        "unreachable_match_arm is a warning, not an error"
    );
    assert!(
        rep_unreach
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Warning && d.code == "unreachable_match_arm"),
        "expected unreachable_match_arm warning, got: {:?}",
        rep_unreach.diagnostics
    );

    // 3. lambda_outside_hof
    let bad_lambda = r#"
(app LambdaErrApp
  (fn bad-fn [x :int] :int
    (let [f (fn [y] (+ y 1))]
      x))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "t" :value "ok")))))
"#;
    let rep_lam = verify_source(bad_lambda);
    assert!(!rep_lam.valid);
    assert!(
        rep_lam
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "lambda_outside_hof"),
        "expected lambda_outside_hof error, got: {:?}",
        rep_lam.diagnostics
    );

    // 4. unknown_record_field (construct, access, update) & missing_record_field
    let bad_fields = r#"
(app FieldErrApp
  (record User
    (id :int)
    (name :string))

  (fn make-missing [] User
    (User :id 1))

  (fn make-unknown [] User
    (User :id 1 :name "Ada" :role "admin"))

  (fn read-unknown [u User] :string
    (. u email))

  (fn update-unknown [u User] User
    (with u :email "a@b.c"))

  (screen Home
    (view
      (vstack :id "root"
        (text :id "t" :value "ok")))))
"#;
    let rep_fields = verify_source(bad_fields);
    assert!(!rep_fields.valid);
    let missing_count = rep_fields
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.code == "missing_record_field")
        .count();
    let unknown_count = rep_fields
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.code == "unknown_record_field")
        .count();
    assert_eq!(missing_count, 1, "got: {:?}", rep_fields.diagnostics);
    assert_eq!(unknown_count, 3, "got: {:?}", rep_fields.diagnostics);
}

#[test]
fn runtime_evaluates_validation_transforms_filtering_and_stable_sorting() {
    let logic_src = r##"
(app LogicTestApp
  (record Entry
    (id :int)
    (label :string)
    (rank :int)
    (weight :float)
    (active :bool))

  (fn validate-age [raw :string] (result :int :string)
    (and-then (parse-int (trim raw))
      (fn [n]
        (if (and (>= n 0) (<= n 150))
          (ok n)
          (err "out of range")))))

  (fn parse-scaled-price [raw :string] (result :float :string)
    (map-ok (parse-float (trim raw))
      (fn [v] (* (clamp v 0.0 1000.0) 1.1))))

  (fn bump-all [entries (list Entry) delta :int] (list Entry)
    (map entries
      (fn [e]
        (with e :rank (+ (. e rank) delta)))))

  (fn sum-active-ranks [entries (list Entry)] :int
    (fold (filter entries (fn [e] (. e active)))
          0
          (fn [acc e] (+ acc (. e rank)))))

  (fn sort-by-rank-asc [entries (list Entry)] (list Entry)
    (sort-by entries (fn [e] (. e rank))))

  (fn sort-by-rank-desc [entries (list Entry)] (list Entry)
    (sort-by-desc entries (fn [e] (. e rank))))

  (fn sort-by-weight-asc [entries (list Entry)] (list Entry)
    (sort-by entries (fn [e] (. e weight))))

  (fn sort-by-weight-desc [entries (list Entry)] (list Entry)
    (sort-by-desc entries (fn [e] (. e weight))))

  (screen Home
    (fn screen-format [e Entry] :string
      (str (upper (trim (. e label))) ":" (. e rank)))

    (view
      (vstack :id "root"
        (text :id "t" :value "ready")))))
"##;

    let report = verify_source(logic_src);
    assert!(
        report.valid,
        "logic fixture failed verify: {:?}",
        report.diagnostics
    );
    let app = parse_app(logic_src).unwrap();
    let rt = Runtime::new(app.clone()).unwrap();

    // 1. Input validation: trim, parse-int, parse-float, result
    assert_eq!(
        eval_pure_function(
            &app,
            None,
            "validate-age",
            &[RuntimeValue::Str("  42 \n".into())]
        )
        .unwrap(),
        RuntimeValue::ok(RuntimeValue::Int(42))
    );
    assert_eq!(
        eval_pure_function(
            &app,
            None,
            "validate-age",
            &[RuntimeValue::Str("-5".into())]
        )
        .unwrap(),
        RuntimeValue::err(RuntimeValue::Str("out of range".into()))
    );
    let bad_int = eval_pure_function(
        &app,
        None,
        "validate-age",
        &[RuntimeValue::Str("abc".into())],
    )
    .unwrap();
    assert!(matches!(bad_int, RuntimeValue::Result { ok: false, .. }));

    let price_ok = eval_pure_function(
        &app,
        None,
        "parse-scaled-price",
        &[RuntimeValue::Str(" 20.0 ".into())],
    )
    .unwrap();
    match price_ok {
        RuntimeValue::Result { ok: true, value } => {
            let f = value.as_f64().unwrap();
            assert!((f - 22.0).abs() < 1e-9, "expected 22.0, got {f}");
        }
        other => panic!("expected ok float, got {other:?}"),
    }
    let price_err = eval_pure_function(
        &app,
        None,
        "parse-scaled-price",
        &[RuntimeValue::Str("not-a-float".into())],
    )
    .unwrap();
    assert!(matches!(price_err, RuntimeValue::Result { ok: false, .. }));

    // Build test entries with intentional ties in both int `rank` and float `weight`
    let make_entry = |id: i64, label: &str, rank: i64, weight: f64, active: bool| {
        let mut fields = BTreeMap::new();
        fields.insert("id".to_string(), RuntimeValue::Int(id));
        fields.insert("label".to_string(), RuntimeValue::Str(label.to_string()));
        fields.insert("rank".to_string(), RuntimeValue::Int(rank));
        fields.insert("weight".to_string(), RuntimeValue::Float(weight));
        fields.insert("active".to_string(), RuntimeValue::Bool(active));
        RuntimeValue::record("Entry", fields)
    };

    let entries = RuntimeValue::list(vec![
        make_entry(1, " first ", 2, 1.5, true),
        make_entry(2, "second", 1, -0.5, false),
        make_entry(3, "third", 2, 1.5, true),
        make_entry(4, "fourth", 1, 2.25, true),
        make_entry(5, "fifth", 3, -0.5, false),
    ]);

    let extract_ids = |val: RuntimeValue| -> Vec<i64> {
        match val {
            RuntimeValue::List(items) => items
                .into_iter()
                .map(|item| match item {
                    RuntimeValue::Record { fields, .. } => fields["id"].as_i64().unwrap(),
                    other => panic!("expected record, got {other:?}"),
                })
                .collect(),
            other => panic!("expected list, got {other:?}"),
        }
    };

    // 2. Data transformation: with, ., map, fold
    let bumped = rt
        .call_function("bump-all", &[entries.clone(), RuntimeValue::Int(10)])
        .unwrap();
    let sum_after = rt.call_function("sum-active-ranks", &[bumped]).unwrap();
    // Active entries are id=1 (2+10=12), id=3 (2+10=12), id=4 (1+10=11) => 35
    assert_eq!(sum_after, RuntimeValue::Int(35));

    // Screen-level pure function via Runtime::call_function & eval_pure_function
    let first_entry = make_entry(1, " hello ", 7, 1.0, true);
    assert_eq!(
        rt.call_function("screen-format", std::slice::from_ref(&first_entry))
            .unwrap(),
        RuntimeValue::Str("HELLO:7".to_string())
    );
    assert_eq!(
        eval_pure_function(&app, Some(&app.screens[0]), "screen-format", &[first_entry]).unwrap(),
        RuntimeValue::Str("HELLO:7".to_string())
    );

    // 3. Stable sorting: tie-breaking order MUST be preserved for both asc and desc, int & float
    let asc_int = rt
        .call_function("sort-by-rank-asc", std::slice::from_ref(&entries))
        .unwrap();
    assert_eq!(extract_ids(asc_int), vec![2, 4, 1, 3, 5]);

    let desc_int = rt
        .call_function("sort-by-rank-desc", std::slice::from_ref(&entries))
        .unwrap();
    assert_eq!(extract_ids(desc_int), vec![5, 1, 3, 2, 4]);

    let asc_float = rt
        .call_function("sort-by-weight-asc", std::slice::from_ref(&entries))
        .unwrap();
    assert_eq!(extract_ids(asc_float), vec![2, 5, 1, 3, 4]);

    let desc_float = rt.call_function("sort-by-weight-desc", &[entries]).unwrap();
    assert_eq!(extract_ids(desc_float), vec![4, 1, 3, 2, 5]);
}

#[tokio::test]
async fn runtime_tasks_example_actions_hot_reload_and_surgical_rewrites() {
    let app = parse_app(TASKS_EXAMPLE_RFL).expect("tasks.rfl should parse");
    let mut rt = Runtime::new(app).expect("tasks.rfl runtime should initialize");
    let host = MockCapabilityHost::new();

    // Check initial rendered summary and priority-sorted interactive list rows
    let summary_text = |rt: &Runtime| -> String {
        let node = rt.find_rendered_node("summary_title").unwrap();
        match &node.props.iter().find(|p| p.name == "value").unwrap().value {
            ResolvedPropValue::String { value } => value.clone(),
            other => panic!("expected string value, got {other:?}"),
        }
    };
    let rendered_rows = |rt: &Runtime| -> Vec<(String, String, String, String, Vec<RuntimeValue>)> {
        let list = rt.find_rendered_node("task_list").expect("task_list node");
        assert_eq!(list.kind, "for");
        list.children
            .iter()
            .map(|row| {
                assert_eq!(row.source_id.as_deref(), Some("task_row"));
                let btn = row
                    .children
                    .iter()
                    .find(|c| c.source_id.as_deref() == Some("task_toggle_btn"))
                    .expect("task_toggle_btn");
                let title = row
                    .children
                    .iter()
                    .find(|c| c.source_id.as_deref() == Some("task_title"))
                    .expect("task_title");
                let prio = row
                    .children
                    .iter()
                    .find(|c| c.source_id.as_deref() == Some("task_priority"))
                    .expect("task_priority");
                let label = match &btn.props.iter().find(|p| p.name == "label").unwrap().value {
                    ResolvedPropValue::String { value } => value.clone(),
                    other => panic!("expected string label, got {other:?}"),
                };
                let args = match &btn.props.iter().find(|p| p.name == "on-tap").unwrap().value {
                    ResolvedPropValue::Action { name, args } => {
                        assert_eq!(name, "toggle-item");
                        args.clone()
                    }
                    other => panic!("expected Action prop, got {other:?}"),
                };
                let title_val = match &title
                    .props
                    .iter()
                    .find(|p| p.name == "value")
                    .unwrap()
                    .value
                {
                    ResolvedPropValue::String { value } => value.clone(),
                    other => panic!("expected string title, got {other:?}"),
                };
                let prio_val = match &prio.props.iter().find(|p| p.name == "value").unwrap().value {
                    ResolvedPropValue::String { value } => value.clone(),
                    other => panic!("expected string prio, got {other:?}"),
                };
                (row.id.clone(), label, title_val, prio_val, args)
            })
            .collect()
    };

    assert_eq!(summary_text(&rt), "All · 2 shown · 2 open");
    // Priority 3 ("Ship release", id=2) sorts ahead of Priority 2 ("Review layout", id=1)
    assert_eq!(
        rendered_rows(&rt),
        vec![
            (
                "task_row#2".to_string(),
                "Open".to_string(),
                "Ship release".to_string(),
                "P3".to_string(),
                vec![RuntimeValue::Int(2)],
            ),
            (
                "task_row#1".to_string(),
                "Open".to_string(),
                "Review layout".to_string(),
                "P2".to_string(),
                vec![RuntimeValue::Int(1)],
            ),
        ]
    );

    // Direct call_function on validate-title & screen format-error
    assert_eq!(
        rt.call_function("validate-title", &[RuntimeValue::Str("   ".into())])
            .unwrap(),
        RuntimeValue::err(RuntimeValue::enum_unit("ValidationError", "Empty"))
    );
    let long_title = "a".repeat(85);
    let too_long_err =
        RuntimeValue::enum_payload("ValidationError", "TooLong", RuntimeValue::Int(85));
    assert_eq!(
        rt.call_function("validate-title", &[RuntimeValue::Str(long_title.clone())])
            .unwrap(),
        RuntimeValue::err(too_long_err.clone())
    );
    assert_eq!(
        rt.call_function("format-error", &[too_long_err]).unwrap(),
        RuntimeValue::Str("Title exceeds 80 characters: 85".to_string())
    );

    // 1. Submit blank title -> validation error, task list unchanged
    rt.set_state("draft-title", RuntimeValue::Str("   ".into()))
        .unwrap();
    rt.dispatch_action("submit-task", &[], &host).await.unwrap();
    assert_eq!(
        rt.state().get("error-message"),
        Some(&RuntimeValue::Str("Enter a task title".to_string()))
    );
    assert_eq!(rt.state().get("next-id"), Some(&RuntimeValue::Int(3)));

    // 2. Submit >80 char title -> TooLong error
    rt.set_state("draft-title", RuntimeValue::Str(long_title))
        .unwrap();
    rt.dispatch_action("submit-task", &[], &host).await.unwrap();
    assert_eq!(
        rt.state().get("error-message"),
        Some(&RuntimeValue::Str(
            "Title exceeds 80 characters: 85".to_string()
        ))
    );

    // 3. Submit valid title with surrounding spaces -> trimmed, appended, next-id incremented
    rt.set_state("draft-title", RuntimeValue::Str("  Write tests  ".into()))
        .unwrap();
    let add_diff = rt.dispatch_action("submit-task", &[], &host).await.unwrap();
    assert!(
        add_diff.full_tree.is_some(),
        "adding a list row should emit full_tree"
    );
    assert_eq!(
        rt.state().get("error-message"),
        Some(&RuntimeValue::Str(String::new()))
    );
    assert_eq!(
        rt.state().get("draft-title"),
        Some(&RuntimeValue::Str(String::new()))
    );
    assert_eq!(rt.state().get("next-id"), Some(&RuntimeValue::Int(4)));
    assert_eq!(summary_text(&rt), "All · 3 shown · 3 open");
    // Priority 2 tie between "Review layout" (id 1) and "Write tests" (id 3) keeps stable order!
    assert_eq!(
        rendered_rows(&rt),
        vec![
            (
                "task_row#2".to_string(),
                "Open".to_string(),
                "Ship release".to_string(),
                "P3".to_string(),
                vec![RuntimeValue::Int(2)],
            ),
            (
                "task_row#1".to_string(),
                "Open".to_string(),
                "Review layout".to_string(),
                "P2".to_string(),
                vec![RuntimeValue::Int(1)],
            ),
            (
                "task_row#3".to_string(),
                "Open".to_string(),
                "Write tests".to_string(),
                "P2".to_string(),
                vec![RuntimeValue::Int(3)],
            ),
        ]
    );

    // 4. Toggle top task (id 2: "Ship release") -> marked done in-place via NodePatch
    let toggle_diff = rt.dispatch_action("toggle-top", &[], &host).await.unwrap();
    assert!(
        toggle_diff.full_tree.is_none(),
        "in-place row toggle in All filter should emit targeted node_patches"
    );
    assert!(
        toggle_diff
            .node_patches
            .iter()
            .any(|p| p.id == "task_toggle_btn#2")
    );
    assert_eq!(summary_text(&rt), "All · 3 shown · 2 open");
    assert_eq!(rendered_rows(&rt)[0].1, "Done");

    // 4b. Invoke individual row action toggle-item(1) -> marks id 1 done, then toggle back open
    rt.dispatch_action("toggle-item", &[RuntimeValue::Int(1)], &host)
        .await
        .unwrap();
    assert_eq!(summary_text(&rt), "All · 3 shown · 1 open");
    assert_eq!(rendered_rows(&rt)[1].1, "Done");
    rt.dispatch_action("toggle-item", &[RuntimeValue::Int(1)], &host)
        .await
        .unwrap();
    assert_eq!(summary_text(&rt), "All · 3 shown · 2 open");

    // 5. Filter to Completed & copy visible via clipboard/copy capability
    rt.dispatch_action(
        "set-filter",
        &[RuntimeValue::enum_unit("Filter", "Completed")],
        &host,
    )
    .await
    .unwrap();
    assert_eq!(summary_text(&rt), "Completed · 1 shown · 2 open");
    assert_eq!(
        rendered_rows(&rt),
        vec![(
            "task_row#2".to_string(),
            "Done".to_string(),
            "Ship release".to_string(),
            "P3".to_string(),
            vec![RuntimeValue::Int(2)],
        )]
    );

    rt.dispatch_action("copy-visible", &[], &host)
        .await
        .unwrap();
    assert_eq!(rt.state().get("copied"), Some(&RuntimeValue::Bool(true)));
    assert_eq!(host.calls().len(), 1);
    assert_eq!(
        host.last_copied_text().as_deref(),
        Some("Done · Ship release")
    );

    // 6. Surgical rewrite preserves comments + record/enum/fn declarations, and hot-reload preserves compound state
    let commented_tasks = format!(
        "; Top comment on TasksApp\n{}",
        TASKS_EXAMPLE_RFL.replace("(record Task", "; Task record comment\n  (record Task")
    );
    let (rewritten, reloaded_app) = apply_and_verify(
        &commented_tasks,
        &[
            RewriteOp::SetNodePropLiteral {
                node_id: "summary_title".to_string(),
                prop: "size".to_string(),
                value: LiteralValue::Int(28),
            },
            RewriteOp::UpdateColorToken {
                name: "primary".to_string(),
                light: Some("#1D4ED8".to_string()),
                dark: None,
            },
        ],
    )
    .expect("surgical rewrite on tasks.rfl must succeed");

    assert!(rewritten.contains("; Top comment on TasksApp"));
    assert!(rewritten.contains("; Task record comment"));
    assert!(rewritten.contains("(record Task"));
    assert!(rewritten.contains("(enum Filter"));
    assert!(rewritten.contains("(enum ValidationError"));
    assert!(rewritten.contains("(fn validate-title"));
    assert!(rewritten.contains("(fn format-summary"));
    assert!(rewritten.contains(":size 28"));

    let saved_tasks = rt.state().get("tasks").cloned().unwrap();
    let saved_filter = rt.state().get("active-filter").cloned().unwrap();
    let reload_diff = rt.reload(reloaded_app).expect("hot-reload must succeed");
    assert!(reload_diff.state_changes.is_empty());
    assert_eq!(rt.state().get("tasks"), Some(&saved_tasks));
    assert_eq!(rt.state().get("active-filter"), Some(&saved_filter));
    assert_eq!(rt.state().get("next-id"), Some(&RuntimeValue::Int(4)));
    assert_eq!(summary_text(&rt), "Completed · 1 shown · 2 open");
    assert_eq!(
        rt.find_rendered_node("summary_title")
            .unwrap()
            .props
            .iter()
            .find(|p| p.name == "size")
            .unwrap()
            .value,
        ResolvedPropValue::Number { value: 28.0 }
    );
}

#[test]
fn runtime_value_json_wire_format_roundtrip_for_all_compound_variants() {
    let mut task_fields = BTreeMap::new();
    task_fields.insert("id".to_string(), RuntimeValue::Int(1));
    task_fields.insert("title".to_string(), RuntimeValue::Str("Ship".to_string()));
    task_fields.insert("priority".to_string(), RuntimeValue::Int(3));
    task_fields.insert("done".to_string(), RuntimeValue::Bool(false));
    let task_record = RuntimeValue::record("Task", task_fields);

    let cases: Vec<(RuntimeValue, serde_json::Value)> = vec![
        (RuntimeValue::Int(42), json!({"type": "int", "value": 42})),
        (
            RuntimeValue::Float(3.5),
            json!({"type": "float", "value": 3.5}),
        ),
        (
            RuntimeValue::Bool(true),
            json!({"type": "bool", "value": true}),
        ),
        (
            RuntimeValue::Str("hello".to_string()),
            json!({"type": "string", "value": "hello"}),
        ),
        (RuntimeValue::Unit, json!({"type": "unit"})),
        (
            RuntimeValue::list(vec![RuntimeValue::Int(1), RuntimeValue::Int(2)]),
            json!({
                "type": "list",
                "value": [
                    {"type": "int", "value": 1},
                    {"type": "int", "value": 2}
                ]
            }),
        ),
        (
            task_record.clone(),
            json!({
                "type": "record",
                "value": {
                    "type_name": "Task",
                    "fields": {
                        "done": {"type": "bool", "value": false},
                        "id": {"type": "int", "value": 1},
                        "priority": {"type": "int", "value": 3},
                        "title": {"type": "string", "value": "Ship"}
                    }
                }
            }),
        ),
        (
            RuntimeValue::enum_unit("Filter", "Active"),
            json!({
                "type": "enum",
                "value": {
                    "enum_name": "Filter",
                    "variant": "Active"
                }
            }),
        ),
        (
            RuntimeValue::enum_payload("ValidationError", "TooLong", RuntimeValue::Int(120)),
            json!({
                "type": "enum",
                "value": {
                    "enum_name": "ValidationError",
                    "variant": "TooLong",
                    "payload": {"type": "int", "value": 120}
                }
            }),
        ),
        (
            RuntimeValue::some(RuntimeValue::Str("found".to_string())),
            json!({
                "type": "option",
                "value": {"type": "string", "value": "found"}
            }),
        ),
        (
            RuntimeValue::none(),
            json!({
                "type": "option",
                "value": null
            }),
        ),
        (
            RuntimeValue::ok(RuntimeValue::list(vec![task_record])),
            json!({
                "type": "result",
                "value": {
                    "ok": true,
                    "value": {
                        "type": "list",
                        "value": [{
                            "type": "record",
                            "value": {
                                "type_name": "Task",
                                "fields": {
                                    "done": {"type": "bool", "value": false},
                                    "id": {"type": "int", "value": 1},
                                    "priority": {"type": "int", "value": 3},
                                    "title": {"type": "string", "value": "Ship"}
                                }
                            }
                        }]
                    }
                }
            }),
        ),
        (
            RuntimeValue::err(RuntimeValue::enum_unit("ValidationError", "Empty")),
            json!({
                "type": "result",
                "value": {
                    "ok": false,
                    "value": {
                        "type": "enum",
                        "value": {
                            "enum_name": "ValidationError",
                            "variant": "Empty"
                        }
                    }
                }
            }),
        ),
    ];

    for (val, expected_json) in cases {
        let encoded = serde_json::to_value(&val).expect("serialize RuntimeValue");
        assert_eq!(encoded, expected_json);
        let decoded: RuntimeValue =
            serde_json::from_value(encoded).expect("deserialize RuntimeValue");
        assert_eq!(decoded, val);
    }
}

#[test]
fn parse_for_loop_variants_and_rejects_invalid_syntax() {
    // 1. :key before [item expr], :key after [item expr], and without :key
    let valid_for = r#"
(app ForSyntaxApp
  (record Row
    (id :int)
    (name :string))
  (screen Home
    (state rows (list Row) [(Row :id 1 :name "One")])
    (view
      (vstack :id "root"
        (for :id "before_key" :key (. r id) [r rows]
          (text :id "t1" :value (. r name)))
        (for :id "after_key" [r rows] :key (. r id)
          (text :id "t2" :value (. r name)))
        (for :id "no_key" [r rows]
          (text :id "t3" :value (. r name)))))))
"#;
    let app = parse_app(valid_for).expect("all three (for ...) forms should parse");
    let root = &app.screens[0].view;
    let before = root.find_by_id("before_key").unwrap();
    assert_eq!(before.kind, ViewKind::For);
    assert_eq!(before.for_loop.as_ref().unwrap().item_name, "r");
    assert!(before.for_loop.as_ref().unwrap().key.is_some());

    let after = root.find_by_id("after_key").unwrap();
    assert_eq!(after.kind, ViewKind::For);
    assert!(after.for_loop.as_ref().unwrap().key.is_some());

    let no_key = root.find_by_id("no_key").unwrap();
    assert_eq!(no_key.kind, ViewKind::For);
    assert!(no_key.for_loop.as_ref().unwrap().key.is_none());

    let report = verify_source(valid_for);
    assert!(
        report.valid,
        "valid for syntax should verify: {:?}",
        report.diagnostics
    );

    // 2. Reject invalid binding names
    for bad_name in ["none", "true", "false", "Foo/Bar"] {
        let src = format!(
            r#"
(app BadBindApp
  (screen Home
    (state xs (list :string) ["a"])
    (view
      (vstack :id "root"
        (for :id "f" [{bad_name} xs]
          (text :id "t" :value "hi"))))))
"#
        );
        assert!(
            parse_app(&src).is_err(),
            "expected parse error for invalid for binding '{bad_name}'"
        );
    }

    // 3. Reject duplicate :key (both before & after, and two before)
    let dup_key_split = r#"
(app DupKeyApp
  (screen Home
    (state xs (list :string) ["a"])
    (view
      (vstack :id "root"
        (for :id "f" :key x [x xs] :key x
          (text :id "t" :value x))))))
"#;
    assert!(
        parse_app(dup_key_split)
            .unwrap_err()
            .to_string()
            .contains("duplicate :key")
    );

    let dup_key_leading = r#"
(app DupKeyApp2
  (screen Home
    (state xs (list :string) ["a"])
    (view
      (vstack :id "root"
        (for :id "f" :key x :key x [x xs]
          (text :id "t" :value x))))))
"#;
    assert!(
        parse_app(dup_key_leading)
            .unwrap_err()
            .to_string()
            .contains("duplicate :key")
    );

    // 4. Reject invalid binding vector length & multiple body nodes
    let bad_vec = r#"
(app BadVecApp
  (screen Home
    (state xs (list :string) ["a"])
    (view
      (vstack :id "root"
        (for :id "f" [x]
          (text :id "t" :value "hi"))))))
"#;
    assert!(parse_app(bad_vec).is_err());

    let two_bodies = r#"
(app TwoBodiesApp
  (screen Home
    (state xs (list :string) ["a"])
    (view
      (vstack :id "root"
        (for :id "f" [x xs]
          (text :id "t1" :value x)
          (text :id "t2" :value x))))))
"#;
    assert!(parse_app(two_bodies).is_err());
}

#[test]
fn verify_for_loop_types_capabilities_bindings_and_shadowing() {
    // 1. for_items_not_list
    let not_list = r#"
(app NotListApp
  (screen Home
    (state count :int 3)
    (view
      (vstack :id "root"
        (for :id "bad_for" [x count]
          (text :id "t" :value "hi"))))))
"#;
    let rep_not_list = verify_source(not_list);
    assert!(!rep_not_list.valid);
    assert!(
        rep_not_list
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "for_items_not_list"),
        "expected for_items_not_list, got: {:?}",
        rep_not_list.diagnostics
    );

    // 2. invalid_for_key_type (:float and record)
    let bad_key = r#"
(app BadKeyApp
  (record Entry
    (score :float)
    (name :string))
  (screen Home
    (state items (list Entry) [(Entry :score 1.5 :name "A")])
    (view
      (vstack :id "root"
        (for :id "float_key" [it items] :key (. it score)
          (text :id "t1" :value (. it name)))
        (for :id "rec_key" [it items] :key it
          (text :id "t2" :value (. it name)))))))
"#;
    let rep_bad_key = verify_source(bad_key);
    assert!(!rep_bad_key.valid);
    let key_errs = rep_bad_key
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.code == "invalid_for_key_type")
        .count();
    assert_eq!(key_errs, 2, "got: {:?}", rep_bad_key.diagnostics);

    // 3. Capability forbidden inside :key and for body
    let cap_in_for = r#"
(app CapForApp
  (capabilities
    (use clipboard/copy))
  (screen Home
    (state names (list :string) ["a"])
    (view
      (vstack :id "root"
        (for :id "f" [name names] :key (let [u (clipboard/copy name)] name)
          (text :id "t" :value (let [u (clipboard/copy name)] name)))))))
"#;
    let rep_cap = verify_source(cap_in_for);
    assert!(!rep_cap.valid);
    let cap_errs = rep_cap
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.code == "capability_in_pure_expr")
        .count();
    assert_eq!(cap_errs, 2, "got: {:?}", rep_cap.diagnostics);

    // 4. :bind inside for checks screen state (loop local variable rejected as unknown_state)
    let bind_local = r#"
(app BindLocalForApp
  (screen Home
    (state names (list :string) ["a"])
    (view
      (vstack :id "root"
        (for :id "f" [name names]
          (text-field :id "tf" :bind name))))))
"#;
    let rep_bind_local = verify_source(bind_local);
    assert!(!rep_bind_local.valid);
    assert!(
        rep_bind_local
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "unknown_state"),
        "expected unknown_state for :bind to loop local, got: {:?}",
        rep_bind_local.diagnostics
    );

    // Valid :bind to screen state + loop variable shadowing outer :int state with :string
    let shadow_and_state_bind = r#"
(app ShadowForApp
  (screen Home
    (state item :int 99)
    (state note :string "")
    (state names (list :string) ["alpha" "beta"])
    (view
      (vstack :id "root"
        (for :id "f" [item names] :key item
          (hstack :id "row"
            (text :id "lbl" :value (upper item))
            (text-field :id "tf" :bind note)))
        (text :id "outer" :value (str (+ item 1)))))))
"#;
    let rep_shadow = verify_source(shadow_and_state_bind);
    assert!(
        rep_shadow.valid,
        "loop variable shadowing outer state and binding screen state must verify: {:?}",
        rep_shadow.diagnostics
    );
}

#[tokio::test]
async fn runtime_for_loop_expansion_dedup_nesting_action_args_wire_format_and_diffs() {
    // 1. Key deduplication (including collision with an existing suffixed key), index fallback,
    //    nested for, if inside for, and Action args evaluation + diff behavior
    let src = r##"
(app ForRuntimeApp
  (record Row
    (id :string)
    (label :string)
    (active :bool))

  (record Group
    (name :string)
    (tags (list :string)))

  (screen Home
    (state rows (list Row)
      [(Row :id "k" :label "First" :active true)
       (Row :id "k" :label "Second" :active false)
       (Row :id "k_1" :label "Collision" :active true)
       (Row :id "k" :label "Third" :active false)])
    (state plain (list :string) ["x" "y"])
    (state groups (list Group)
      [(Group :name "G1" :tags ["a" "b"])
       (Group :name "G2" :tags ["c"])])
    (state last-picked :string "")

    (action pick [label :string]
      (set! last-picked label))

    (action rename-first [next-label :string]
      (set! rows
        (map rows
          (fn [r]
            (if (= (. r label) "First")
              (with r :label next-label)
              r)))))

    (action append-row [id :string label :string]
      (set! rows (append rows (Row :id id :label label :active true))))

    (action reverse-rows []
      (set! rows (reverse rows)))

    (action drop-first []
      (set! rows (drop rows 1)))

    (view
      (vstack :id "root"
        (for :id "dedup_list" [row rows] :key (. row id)
          (hstack :id "row_box"
            (if :id "row_cond" (. row active)
              (text :id "active_lbl" :value (. row label))
              (text :id "inactive_lbl" :value (str "off:" (. row label))))
            (button :id "pick_btn" :label "Pick" :on-tap (call pick (. row label)))))
        (for :id "idx_list" [p plain]
          (text :id "idx_item" :value p))
        (for :id "group_list" [g groups] :key (. g name)
          (vstack :id "group_box"
            (for :id "tag_list" [tag (. g tags)] :key tag
              (text :id "tag_cell" :value (str (. g name) ":" tag)))))))))
"##;
    let report = verify_source(src);
    assert!(
        report.valid,
        "for runtime fixture must verify: {:?}",
        report.diagnostics
    );
    let app = parse_app(src).unwrap();
    let mut rt = Runtime::new(app).unwrap();
    let host = MockCapabilityHost::new();

    // Non-loop root has source_id == None
    assert_eq!(rt.tree().source_id, None);

    // Key deduplication: "k", "k" -> "k_1", literal "k_1" -> "k_1_1" (or deduped), third "k" -> "k_2"
    let dedup = rt.find_rendered_node("dedup_list").unwrap();
    assert_eq!(dedup.kind, "for");
    assert_eq!(dedup.source_id, None);
    let row_ids: Vec<&str> = dedup.children.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(row_ids.len(), 4);
    let unique_ids: std::collections::HashSet<&str> = row_ids.iter().copied().collect();
    assert_eq!(
        unique_ids.len(),
        4,
        "all deduped row IDs must be unique: {row_ids:?}"
    );
    assert_eq!(row_ids[0], "row_box#k");
    assert_eq!(row_ids[1], "row_box#k_1");
    for child in &dedup.children {
        assert_eq!(child.source_id.as_deref(), Some("row_box"));
    }

    // `if` inside `for`: row 0 is active (then), row 1 is inactive (else)
    let cond0 = &dedup.children[0].children[0];
    assert_eq!(cond0.id, "row_cond#k");
    assert_eq!(cond0.source_id.as_deref(), Some("row_cond"));
    assert_eq!(cond0.active_branch, Some(true));
    assert_eq!(cond0.children[0].id, "active_lbl#k");
    assert_eq!(cond0.children[0].source_id.as_deref(), Some("active_lbl"));

    let cond1 = &dedup.children[1].children[0];
    assert_eq!(cond1.id, "row_cond#k_1");
    assert_eq!(cond1.active_branch, Some(false));
    assert_eq!(cond1.children[0].id, "inactive_lbl#k_1");

    // Resolved Action.args per row
    let btn1 = &dedup.children[1].children[1];
    assert_eq!(btn1.id, "pick_btn#k_1");
    assert_eq!(btn1.source_id.as_deref(), Some("pick_btn"));
    let tap_prop = btn1.props.iter().find(|p| p.name == "on-tap").unwrap();
    assert_eq!(
        tap_prop.value,
        ResolvedPropValue::Action {
            name: "pick".to_string(),
            args: vec![RuntimeValue::Str("Second".to_string())],
        }
    );

    // Without :key -> index keys #0, #1
    let idx_list = rt.find_rendered_node("idx_list").unwrap();
    assert_eq!(idx_list.children[0].id, "idx_item#0");
    assert_eq!(idx_list.children[0].source_id.as_deref(), Some("idx_item"));
    assert_eq!(idx_list.children[1].id, "idx_item#1");

    // Nested `for` -> compound suffixes #G1#a, #G1#b, #G2#c
    let cell_g1_b = rt
        .find_rendered_node("tag_cell#G1#b")
        .expect("nested for node tag_cell#G1#b");
    assert_eq!(cell_g1_b.source_id.as_deref(), Some("tag_cell"));
    assert_eq!(
        cell_g1_b
            .props
            .iter()
            .find(|p| p.name == "value")
            .unwrap()
            .value,
        ResolvedPropValue::String {
            value: "G1:b".to_string()
        }
    );
    assert!(rt.find_rendered_node("tag_cell#G2#c").is_some());

    // Wire format contract: Action with empty args omits "args"; non-empty includes "args"
    let empty_action = ResolvedPropValue::Action {
        name: "increment".to_string(),
        args: vec![],
    };
    let empty_json = serde_json::to_value(&empty_action).unwrap();
    assert_eq!(empty_json, json!({"type": "action", "name": "increment"}));
    assert_eq!(
        serde_json::from_value::<ResolvedPropValue>(empty_json).unwrap(),
        empty_action
    );

    let arg_action = ResolvedPropValue::Action {
        name: "toggle-item".to_string(),
        args: vec![RuntimeValue::Int(2)],
    };
    let arg_json = serde_json::to_value(&arg_action).unwrap();
    assert_eq!(
        arg_json,
        json!({
            "type": "action",
            "name": "toggle-item",
            "args": [{"type": "int", "value": 2}]
        })
    );
    assert_eq!(
        serde_json::from_value::<ResolvedPropValue>(arg_json).unwrap(),
        arg_action
    );

    // Wire format contract: RenderNode omits source_id when None, includes when Some
    let root_json = serde_json::to_value(rt.tree()).unwrap();
    assert!(root_json.get("source_id").is_none());
    let cell_json = serde_json::to_value(cell_g1_b).unwrap();
    assert_eq!(cell_json["id"], json!("tag_cell#G1#b"));
    assert_eq!(cell_json["source_id"], json!("tag_cell"));
    assert_eq!(
        serde_json::from_value::<RenderNode>(cell_json).unwrap(),
        cell_g1_b.clone()
    );

    // diff_trees: in-place update emits NodePatch (full_tree is None)
    let inplace_diff = rt
        .dispatch_action(
            "rename-first",
            &[RuntimeValue::Str("Renamed".into())],
            &host,
        )
        .await
        .unwrap();
    assert!(
        inplace_diff.full_tree.is_none(),
        "in-place list item text update should produce node_patches, not full_tree"
    );
    assert!(
        inplace_diff
            .node_patches
            .iter()
            .any(|p| p.id == "active_lbl#k")
    );
    assert!(
        inplace_diff
            .node_patches
            .iter()
            .any(|p| p.id == "pick_btn#k")
    );

    // diff_trees: add, reorder, and remove each produce full_tree
    let add_diff = rt
        .dispatch_action(
            "append-row",
            &[
                RuntimeValue::Str("z".into()),
                RuntimeValue::Str("Zed".into()),
            ],
            &host,
        )
        .await
        .unwrap();
    assert!(add_diff.full_tree.is_some());

    let reorder_diff = rt
        .dispatch_action("reverse-rows", &[], &host)
        .await
        .unwrap();
    assert!(reorder_diff.full_tree.is_some());

    let remove_diff = rt.dispatch_action("drop-first", &[], &host).await.unwrap();
    assert!(remove_diff.full_tree.is_some());
}

#[test]
fn rewrite_supports_for_instance_ids_intra_body_moves_and_boundary_guards() {
    // 1. Editing a prop using a rendered instance ID ("task_row#2", "task_title#1") updates the template node
    let (updated, app) = apply_and_verify(
        TASKS_EXAMPLE_RFL,
        &[
            RewriteOp::SetNodePropLiteral {
                node_id: "task_row#2".to_string(),
                prop: "width".to_string(),
                value: LiteralValue::Int(400),
            },
            RewriteOp::SetNodePropLiteral {
                node_id: "task_title#1".to_string(),
                prop: "size".to_string(),
                value: LiteralValue::Int(18),
            },
        ],
    )
    .expect("rewriting props via rendered #instance IDs should update template nodes");

    assert!(updated.contains(":width 400"));
    assert!(updated.contains(":size 18"));
    let row_ast = app.screens[0].view.find_by_id("task_row").unwrap();
    assert_eq!(
        row_ast.prop("width").unwrap().value,
        PropValue::Literal(LiteralValue::Int(400))
    );
    let title_ast = app.screens[0].view.find_by_id("task_title").unwrap();
    assert_eq!(
        title_ast.prop("size").unwrap().value,
        PropValue::Literal(LiteralValue::Int(18))
    );

    // 2. Moving siblings WITHIN the same `for` body succeeds (even when addressed via #instance IDs)
    let (_reordered, reordered_app) = apply_and_verify(
        TASKS_EXAMPLE_RFL,
        &[RewriteOp::MoveNode {
            node_id: "task_priority#2".to_string(),
            target_parent_id: "task_row#2".to_string(),
            index: 0,
        }],
    )
    .expect("reordering nodes within the same for body should succeed");
    let row_children: Vec<&str> = reordered_app.screens[0]
        .view
        .find_by_id("task_row")
        .unwrap()
        .children
        .iter()
        .filter_map(|c| c.id.as_deref())
        .collect();
    assert_eq!(
        row_children,
        vec!["task_priority", "task_toggle_btn", "task_title"]
    );

    // 3. Moving across `for` loop boundaries MUST be rejected (both template and #instance IDs)
    let forbidden_moves = [
        ("task_title", "home"),
        ("task_title#2", "home"),
        ("task_row#2", "tasks_list_box"),
        ("summary_title", "task_row"),
        ("summary_title", "task_row#2"),
        ("summary_title", "task_list"),
    ];
    for (src_id, dst_id) in forbidden_moves {
        let err = apply_and_verify(
            TASKS_EXAMPLE_RFL,
            &[RewriteOp::MoveNode {
                node_id: src_id.to_string(),
                target_parent_id: dst_id.to_string(),
                index: 0,
            }],
        )
        .expect_err(&format!(
            "move {src_id} -> {dst_id} across for boundary must fail"
        ));
        assert!(
            matches!(err, RewriteError::InvalidMove(_)),
            "expected InvalidMove for {src_id} -> {dst_id}, got {err:?}"
        );
    }
}

#[test]
fn text_field_on_submit_parses_verifies_and_resolves() {
    let src = r##"(app SubmitApp
  (record Row (id :int) (label :string))
  (screen Home
    (state draft :string "")
    (state rows (list Row) [(Row :id 7 :label "Alpha")])
    (action submit [] (set! draft ""))
    (action submit-row [id :int] (set! draft (str "row:" id)))
    (view
      (vstack :id "root"
        (text-field :id "main_input"
                    :placeholder "Add item"
                    :bind draft
                    :on-submit (call submit))
        (for :id "row_list" [row rows] :key (. row id)
          (text-field :id "row_input"
                      :bind draft
                      :on-submit (call submit-row (. row id))))))))"##;

    let report = verify_source(src);
    assert!(
        report.valid,
        "expected valid diagnostics, got {:?}",
        report.diagnostics
    );

    let app = parse_app(src).expect("parse app");
    let rt = Runtime::new(app).expect("init runtime");
    let main_input = rt.find_rendered_node("main_input").expect("main_input");
    let submit_prop = main_input
        .props
        .iter()
        .find(|p| p.name == "on-submit")
        .expect("on-submit prop");
    assert_eq!(
        submit_prop.value,
        ResolvedPropValue::Action {
            name: "submit".to_string(),
            args: Vec::new(),
        }
    );

    let row_input = rt.find_rendered_node("row_input#7").expect("row_input#7");
    let row_submit = row_input
        .props
        .iter()
        .find(|p| p.name == "on-submit")
        .expect("row on-submit");
    assert_eq!(
        row_submit.value,
        ResolvedPropValue::Action {
            name: "submit-row".to_string(),
            args: vec![RuntimeValue::Int(7)],
        }
    );

    // Unknown action in :on-submit must fail verification
    let bad_action = r##"(app Bad
  (screen Home
    (state draft :string "")
    (view (text-field :id "tf" :bind draft :on-submit (call missing)))))"##;
    let rep = verify_source(bad_action);
    assert!(!rep.valid);
    assert!(rep.diagnostics.iter().any(|d| d.code == "unknown_action"));

    // Arity mismatch in :on-submit must fail verification
    let bad_arity = r##"(app Bad
  (screen Home
    (state draft :string "")
    (action go [x :int] (set! draft (str x)))
    (view (text-field :id "tf" :bind draft :on-submit (call go)))))"##;
    let rep = verify_source(bad_arity);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "action_arity_mismatch")
    );

    // :on-submit on non-text-field (button) must fail verification
    let bad_node = r##"(app Bad
  (screen Home
    (action go [] (do))
    (view (button :id "btn" :label "Go" :on-submit (call go)))))"##;
    let rep = verify_source(bad_node);
    assert!(!rep.valid);
    assert!(rep.diagnostics.iter().any(|d| d.code == "invalid_prop"));

    // Non-(call ...) value on :on-submit must fail parse
    let bad_syntax = r##"(app Bad
  (screen Home
    (state draft :string "")
    (view (text-field :id "tf" :bind draft :on-submit "submit"))))"##;
    assert!(parse_app(bad_syntax).is_err());
}

#[test]
fn animation_props_verify_and_reject_invalid_values() {
    let ok = r##"
(app AnimApp
  (tokens (color :bg :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "heading" :value "Hello" :animate :fade-in :duration 350 :delay 50 :easing :ease-out :loop :once)
        (button :id "cta" :label "Go" :animate :pulse :duration 1200 :loop :infinite)
        (box :id "custom_card" :animate :custom :duration 600 :delay 80 :easing "0.33 1 0.68 1" :loop :alternate
          :keyframes "0% opacity=0 y=18; 60% opacity=100 y=-4; 100% opacity=100 y=0")))))
"##;
    let report = verify_source(ok);
    assert!(
        report.valid,
        "valid animation app: {:?}",
        report.diagnostics
    );

    let bad = r##"
(app BadAnimApp
  (screen Home
    (view
      (vstack :id "root"
        (text :id "heading" :value "Hello" :animate :nope)))))
"##;
    let report = verify_source(bad);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value")
    );

    let missing_keyframes = r##"
(app MissingKeyframes
  (screen Home
    (view
      (vstack :id "root"
        (text :id "heading" :value "Hello" :animate :custom)))))
"##;
    let report = verify_source(missing_keyframes);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.message.contains(":keyframes"))
    );

    let bad_keyframes = r##"
(app BadKeyframes
  (screen Home
    (view
      (vstack :id "root"
        (text :id "heading" :value "Hello" :animate :custom :keyframes "0% opacity=0; 80% opacity=100")))))
"##;
    let report = verify_source(bad_keyframes);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.message.contains("100%"))
    );

    let bad_curve = r##"
(app BadCurve
  (screen Home
    (view
      (vstack :id "root"
        (text :id "heading" :value "Hello" :animate :fade-in :easing "0.2 1")))))
"##;
    let report = verify_source(bad_curve);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.message.contains("curve"))
    );

    let orphan_keyframes = r##"
(app OrphanKeyframes
  (screen Home
    (view
      (vstack :id "root"
        (text :id "heading" :value "Hello" :animate :fade-in :keyframes "0% opacity=0; 100% opacity=100")))))
"##;
    let report = verify_source(orphan_keyframes);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.message.contains(":animate :custom"))
    );
}

#[test]
fn insert_node_rewrite_creates_valid_icon_text() {
    let source = r#"(app InsertApp
  (screen Home
    (view
      (vstack :id "root"
        (text :id "title" :value "Hello")))))
"#;
    let updated = apply_rewrites(
        source,
        &[RewriteOp::InsertNode {
            target_parent_id: "root".to_string(),
            index: 1,
            new_sexpr: "(text :id \"icon_text\" :value \"Hi\" :icon :icon/house)".to_string(),
        }],
    )
    .expect("insert succeeds");
    assert!(updated.contains(":icon/house"));
    assert!(verify_source(&updated).valid);
}

#[test]
fn action_animate_rejects_unknown_or_unanimated_targets_and_bad_syntax() {
    let valid = r##"
(app AnimateActionApp
  (screen Home
    (state pressed :bool false)
    (action press []
      (do (set! pressed true)
          (animate "card")))
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse)
        (button :id "go" :label "Go" :on-tap (call press))))))
"##;
    let report = verify_source(valid);
    assert!(
        report.valid,
        "animate statement should verify: {:?}",
        report.diagnostics
    );

    let unknown = r##"
(app UnknownAnimateTarget
  (screen Home
    (action press [] (animate "missing"))
    (view (box :id "card" :animate :pulse))))
"##;
    let report = verify_source(unknown);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "unknown_animation_node")
    );

    let unanimated = r##"
(app UnanimatedTarget
  (screen Home
    (action press [] (animate "card"))
    (view (box :id "card"))))
"##;
    let report = verify_source(unanimated);
    assert!(!report.valid);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "node_not_animated")
    );

    for bad in [
        r#"(app BadAnimateSyntax
  (screen Home
    (action press [] (animate card))
    (view (box :id "card" :animate :pulse))))"#,
        r#"(app BadAnimateArity
  (screen Home
    (action press [] (animate "card" "extra"))
    (view (box :id "card" :animate :pulse))))"#,
        r#"(app EmptyAnimateId
  (screen Home
    (action press [] (animate ""))
    (view (box :id "card" :animate :pulse))))"#,
    ] {
        assert!(parse_app(bad).is_err(), "expected parse error for {bad}");
    }
}

#[tokio::test]
async fn runtime_actions_record_animation_triggers_in_statement_order() {
    let source = r##"
(app AnimateActionRuntime
  (screen Home
    (state pressed :bool false)
    (action press []
      (do
        (set! pressed true)
        (animate "card")
        (animate "pulse_btn")
        (if pressed (animate "card"))))
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse)
        (button :id "pulse_btn" :label "Go" :animate :bounce :on-tap (call press))))))
"##;
    let app = parse_app(source).expect("parse animate action app");
    let mut runtime = Runtime::new(app).expect("runtime init");
    let host = MockCapabilityHost::new();

    let diff = runtime
        .dispatch_action("press", &[], &host)
        .await
        .expect("action succeeds");
    assert_eq!(
        diff.state_changes.get("pressed"),
        Some(&RuntimeValue::Bool(true))
    );
    assert_eq!(diff.animations, vec!["card", "pulse_btn", "card"]);

    let state_diff = runtime
        .set_state("pressed", RuntimeValue::Bool(false))
        .expect("set state succeeds");
    assert!(state_diff.animations.is_empty());

    let serialized = serde_json::to_string(&diff).expect("serialize diff");
    assert!(serialized.contains("\"animations\":[\"card\",\"pulse_btn\",\"card\"]"));
    let roundtrip: refinel_core::RenderDiff =
        serde_json::from_str(&serialized).expect("deserialize diff");
    assert_eq!(roundtrip.animations, diff.animations);
}

#[test]
fn verification_diagnostics_include_line_text_and_valid_animation_values() {
    let source = r##"(app HintApp
  (tokens (color :bg :light "#000000" :dark "#000000"))
  (screen Home
    (view
      (box :id "box" :width 10 :height 10 :bg :color/bg :animate :fade))))
"##;
    let report = verify_source(source);
    assert!(!report.valid);
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|d| d.code == "invalid_prop_value")
        .expect("invalid animate diagnostic");
    assert!(diagnostic.message.contains(":fade-in"));
    assert!(diagnostic.message.contains(":slide-up"));
    assert!(diagnostic.message.contains(":custom"));
    assert!(diagnostic.line_text.contains(":animate :fade"));
}

#[test]
fn verification_messages_explain_unsupported_expressions_and_call_syntax() {
    let color_source = r##"(app ExprColor
  (screen Home
    (view
      (box :id "box" :width 10 :height 10 :bg (if true "#000000" "#111111")))))
"##;
    let report = verify_source(color_source);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.message.contains("expressions are not supported"))
    );

    let call_source = r#"(app CallHint
  (screen Home
    (state x :int 0)
    (action go [] (call go))
    (view
      (button :id "btn" :label "Go" :on-tap (call go)))))
"#;
    let report = verify_source(call_source);
    assert!(
        report.diagnostics.iter().any(|d| {
            d.code == "unknown_function"
                && d.message
                    .contains("action bodies call declared pure functions")
        }),
        "got: {:?}",
        report.diagnostics
    );
}

#[test]
fn parse_and_prop_errors_point_at_the_source_line() {
    let state_source = r##"(app BadState
  (screen Home
    (state cells ["a", "b"])
    (view (box :id "box" :width 10 :height 10))))
"##;
    let report = verify_source(state_source);
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|d| d.code == "parse_error")
        .expect("state parse diagnostic");
    assert!(diagnostic.message.contains("(list T)"));
    assert!(diagnostic.line_text.contains("(state cells"));

    let on_tap_source = r#"(app OnTap
  (screen Home
    (view (divider :id "div" :on-tap (call noop)))))
"#;
    let report = verify_source(on_tap_source);
    assert!(
        report.diagnostics.iter().any(|d| d.code == "invalid_prop"),
        "got: {:?}",
        report.diagnostics
    );

    let unclosed_source = "(app Broken";
    let report = verify_source(unclosed_source);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.message.contains("add a matching ')'")),
        "got: {:?}",
        report.diagnostics
    );
}

const STYLE_APP_RFL: &str = r##"(app StyleApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (space :md 16)
    (radius :md 12))
  (styles
    (style :subtitle
      :font "Georgia"
      :size 12
      :weight :bold
      :color :color/accent))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg :gap :space/md :padding :space/md
        (text :id "sub1" :value "COLLECTION" :style :style/subtitle)
        (text :id "sub2" :value "ATELIER" :style :style/subtitle)
        (text :id "sub3" :value "CONTACT" :style :style/subtitle :size 18)
        (text :id "plain" :value "PLAIN")))))
"##;

#[test]
fn named_styles_parse_verify_resolve_and_keep_local_overrides() {
    let report = verify_source(STYLE_APP_RFL);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(STYLE_APP_RFL).expect("parse styled app");
    assert_eq!(app.styles.len(), 1);
    assert_eq!(app.styles[0].name, "subtitle");
    assert_eq!(app.styles[0].props.len(), 4);

    let rt = Runtime::new(app).expect("runtime");
    assert_eq!(rt.tokens().styles, vec!["subtitle".to_string()]);
    assert_eq!(
        rt.tokens().usage_counts.get(":color/accent").copied(),
        Some(3)
    );

    let tree = rt.tree();
    for id in ["sub1", "sub2"] {
        let node = tree.find_by_id(id).expect("styled node");
        let font = node.props.iter().find(|p| p.name == "font").expect("font");
        assert_eq!(
            font.value,
            ResolvedPropValue::String {
                value: "Georgia".to_string()
            }
        );
        assert!(matches!(
            &font.provenance,
            PropProvenance::Token { category, token_name, token_ref }
                if category == "style" && token_name == "subtitle" && token_ref == ":style/subtitle"
        ));
        let size = node.props.iter().find(|p| p.name == "size").expect("size");
        assert_eq!(size.value, ResolvedPropValue::Number { value: 12.0 });
    }

    let overridden = tree.find_by_id("sub3").expect("overridden node");
    let size = overridden
        .props
        .iter()
        .find(|p| p.name == "size")
        .expect("size");
    assert_eq!(size.value, ResolvedPropValue::Number { value: 18.0 });
    assert!(matches!(size.provenance, PropProvenance::Literal { .. }));
}

#[test]
fn named_style_rewrites_update_insert_remove_and_reject_invalid_refs() {
    let updated = apply_and_verify(
        STYLE_APP_RFL,
        &[RewriteOp::SetStylePropLiteral {
            style_name: ":style/subtitle".to_string(),
            prop: "size".to_string(),
            value: LiteralValue::Int(20),
        }],
    )
    .expect("update style size");
    assert!(updated.0.contains(":size 20"));
    let rt = Runtime::new(updated.1).expect("runtime");
    let sub1 = rt.tree().find_by_id("sub1").expect("sub1");
    assert_eq!(
        sub1.props
            .iter()
            .find(|p| p.name == "size")
            .map(|p| p.value.clone()),
        Some(ResolvedPropValue::Number { value: 20.0 })
    );

    let inserted = apply_and_verify(
        STYLE_APP_RFL,
        &[RewriteOp::SetStylePropLiteral {
            style_name: "subtitle".to_string(),
            prop: "align".to_string(),
            value: LiteralValue::Keyword("center".to_string()),
        }],
    )
    .expect("insert style prop");
    assert!(inserted.0.contains(":align :center"));

    let tokenized = apply_and_verify(
        STYLE_APP_RFL,
        &[RewriteOp::SetStylePropToken {
            style_name: "subtitle".to_string(),
            prop: "color".to_string(),
            token_ref: ":color/accent".to_string(),
        }],
    )
    .expect("tokenize style prop");
    assert!(tokenized.0.contains(":color :color/accent"));

    let removed = apply_and_verify(
        STYLE_APP_RFL,
        &[RewriteOp::RemoveStyleProp {
            style_name: "subtitle".to_string(),
            prop: "weight".to_string(),
        }],
    )
    .expect("remove style prop");
    assert!(!removed.0.contains(":weight :bold"));

    let restyled = apply_and_verify(
        STYLE_APP_RFL,
        &[
            RewriteOp::SetNodePropLiteral {
                node_id: "plain".to_string(),
                prop: "style".to_string(),
                value: LiteralValue::Keyword("style/subtitle".to_string()),
            },
            RewriteOp::RemoveNodeProp {
                node_id: "sub1".to_string(),
                prop: "style".to_string(),
            },
        ],
    )
    .expect("assign and remove named style");
    assert!(
        restyled
            .0
            .contains("(text :id \"plain\" :value \"PLAIN\" :style :style/subtitle)")
    );
    let runtime = Runtime::new(restyled.1).expect("runtime");
    assert_eq!(
        runtime
            .tree()
            .find_by_id("plain")
            .unwrap()
            .props
            .iter()
            .find(|p| p.name == "size")
            .map(|p| p.value.clone()),
        Some(ResolvedPropValue::Number { value: 12.0 })
    );

    let unknown_style = STYLE_APP_RFL.replace(":style :style/subtitle)", ":style :style/missing)");
    let report = verify_source(&unknown_style);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "unknown_style_ref"),
        "got: {:?}",
        report.diagnostics
    );

    let incompatible = STYLE_APP_RFL.replace(":font \"Georgia\"", ":gap 8");
    let report = verify_source(&incompatible);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_style_prop" && d.message.contains(":gap")),
        "got: {:?}",
        report.diagnostics
    );

    let bad_value = STYLE_APP_RFL.replace(":size 12", ":size 0");
    let report = verify_source(&bad_value);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_style_value"),
        "got: {:?}",
        report.diagnostics
    );
}

#[tokio::test]
async fn on_tick_fixed_timestep_catchup_and_when_stop() {
    let source = r#"
(app TickDemo
  (screen Home
    (state running :bool true)
    (state ticks :int 0)
    (state x :float 100.0)

    (action step []
      (do
        (set! ticks (+ ticks 1))
        (set! x (- x 10.0))
        (if (<= x 0.0)
          (set! running false))))

    (on-tick :every 16 :when running (call step))

    (view
      (zstack :id "stage" :width 200 :height 100 :align :bottom-leading :clip true
        (box :id "mover" :width 20 :height 20 :offset-x x :offset-y -10)))))
"#;

    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);
    let app = parse_app(source).expect("parse TickDemo");
    let mut runtime = Runtime::new(app).expect("init runtime");
    let host = MockCapabilityHost::new();

    assert!(runtime.has_ticks());
    assert!(runtime.has_active_ticks());

    // Below interval: accumulates without firing yet.
    assert!(runtime.advance_ticks(8.0, &host).await.unwrap().is_none());
    assert_eq!(runtime.state().get("ticks"), Some(&RuntimeValue::Int(0)));

    // Completing 16ms fires exactly 1 step.
    let diff = runtime
        .advance_ticks(8.0, &host)
        .await
        .unwrap()
        .expect("1 step diff");
    assert_eq!(diff.state_changes.get("ticks"), Some(&RuntimeValue::Int(1)));
    assert_eq!(runtime.state().get("x"), Some(&RuntimeValue::Float(90.0)));

    // Two frames elapsed (32ms): catches up 2 steps in one call.
    runtime
        .advance_ticks(32.0, &host)
        .await
        .unwrap()
        .expect("2 step diff");
    assert_eq!(runtime.state().get("ticks"), Some(&RuntimeValue::Int(3)));
    assert_eq!(runtime.state().get("x"), Some(&RuntimeValue::Float(70.0)));

    // Huge lag spike (500ms): capped at 4 catch-up steps to avoid runaway jumps.
    runtime
        .advance_ticks(500.0, &host)
        .await
        .unwrap()
        .expect("capped diff");
    assert_eq!(runtime.state().get("ticks"), Some(&RuntimeValue::Int(7)));
    assert_eq!(runtime.state().get("x"), Some(&RuntimeValue::Float(30.0)));

    // 4 steps requested, but x hits 0.0 on the 3rd step and sets running=false -> stops immediately!
    runtime
        .advance_ticks(64.0, &host)
        .await
        .unwrap()
        .expect("stop mid-catchup");
    assert_eq!(runtime.state().get("ticks"), Some(&RuntimeValue::Int(10)));
    assert_eq!(runtime.state().get("x"), Some(&RuntimeValue::Float(0.0)));
    assert_eq!(
        runtime.state().get("running"),
        Some(&RuntimeValue::Bool(false))
    );
    assert!(!runtime.has_active_ticks());

    // Further time does nothing while :when is false.
    assert!(runtime.advance_ticks(100.0, &host).await.unwrap().is_none());
    assert_eq!(runtime.state().get("ticks"), Some(&RuntimeValue::Int(10)));

    // Check resolved offset-x / offset-y / clip props on render tree.
    let stage = runtime.tree().find_by_id("stage").expect("stage");
    assert_eq!(stage.kind, "zstack");
    assert_eq!(
        stage
            .props
            .iter()
            .find(|p| p.name == "clip")
            .map(|p| p.value.clone()),
        Some(ResolvedPropValue::Bool { value: true })
    );
    let mover = runtime.tree().find_by_id("mover").expect("mover");
    assert_eq!(
        mover
            .props
            .iter()
            .find(|p| p.name == "offset-x")
            .map(|p| p.value.clone()),
        Some(ResolvedPropValue::Number { value: 0.0 })
    );
    assert_eq!(
        mover
            .props
            .iter()
            .find(|p| p.name == "offset-y")
            .map(|p| p.value.clone()),
        Some(ResolvedPropValue::Number { value: -10.0 })
    );
}

mod structured_editing_tests {
    use super::*;
    use refinel_core::document::{
        ActionSpec, EnumSpec, EnumVariantSpec, ExprSpec, FnSpec, ForSpec, NodeSpec, ParamSpec,
        PatternSpec, PropValueSpec, RecordFieldSpec, RecordSpec, ScreenSpec, StateSpec,
        StmtMatchArmSpec, StmtSpec, StyleSpec, TypeSpec,
    };
    use refinel_core::printer::{render_expr, render_node_document, render_screen_document};

    fn prop_str(value: &str) -> PropValueSpec {
        PropValueSpec::Literal(LiteralValue::Str(value.to_string()))
    }

    fn prop_keyword(value: &str) -> PropValueSpec {
        PropValueSpec::Literal(LiteralValue::Keyword(value.to_string()))
    }

    fn simple_text(id: &str, value: &str) -> NodeSpec {
        NodeSpec {
            id: Some(id.to_string()),
            kind: "text".to_string(),
            props: BTreeMap::from([("value".to_string(), prop_str(value))]),
            states: Vec::new(),
            condition: None,
            for_loop: None,
            children: Vec::new(),
        }
    }

    #[test]
    fn structured_document_roundtrips_examples() {
        for source in [COUNTER_EXAMPLE_RFL, TASKS_EXAMPLE_RFL] {
            let app = parse_app(source).expect("parse example");
            let document = refinel_core::document::DocumentSpec::from_app(&app);
            let json = serde_json::to_value(&document).expect("serialize document");
            assert!(json.get("app").is_some());
            assert!(json.get("screens").is_some());
            assert!(
                !json.to_string().contains("sexpr"),
                "document must not contain S-expression source fields: {json}"
            );

            let screen = document.screens[0].clone();
            let rendered = render_screen_document(&screen).expect("render screen");
            let updated = apply_and_verify(
                source,
                &[RewriteOp::UpsertScreen {
                    screen_name: Some(screen.name.clone()),
                    screen,
                }],
            )
            .expect("structured screen replacement must verify");
            let reparsed = parse_app(&updated.0).expect("parse updated source");
            let roundtripped = refinel_core::document::DocumentSpec::from_app(&reparsed);
            assert_eq!(
                document, roundtripped,
                "document should round-trip through canonical rendering:\n{rendered}"
            );
        }
    }

    #[test]
    fn structured_node_and_logic_edits_cover_language() {
        let source = COUNTER_EXAMPLE_RFL;
        let insert = NodeSpec {
            id: Some("extra_btn".to_string()),
            kind: "button".to_string(),
            props: BTreeMap::from([
                ("label".to_string(), prop_str("+10")),
                (
                    "on-tap".to_string(),
                    PropValueSpec::ActionCall {
                        name: "increment-five".to_string(),
                        args: vec![],
                    },
                ),
                (
                    "color".to_string(),
                    PropValueSpec::TokenRef {
                        category: TokenCategory::Color,
                        name: "primary".to_string(),
                    },
                ),
            ]),
            states: Vec::new(),
            condition: None,
            for_loop: None,
            children: Vec::new(),
        };
        let (after_insert, app) = apply_and_verify(
            source,
            &[RewriteOp::InsertNodeTree {
                target_parent_id: "buttons".to_string(),
                index: 0,
                node: insert,
            }],
        )
        .expect("insert node");
        assert!(after_insert.contains("(call increment-five)"));
        assert!(app.screens[0].view.find_by_id("extra_btn").is_some());

        let (after_remove, app) = apply_and_verify(
            &after_insert,
            &[RewriteOp::Remove {
                target: refinel_core::RemoveTarget::Node,
                name: "extra_btn".to_string(),
                screen_name: None,
                category: None,
                shared: false,
            }],
        )
        .expect("remove node");
        assert!(app.screens[0].view.find_by_id("extra_btn").is_none());

        let replacement = NodeSpec {
            id: Some("title".to_string()),
            kind: "text".to_string(),
            props: BTreeMap::from([
                (
                    "value".to_string(),
                    PropValueSpec::Expr(ExprSpec::StrConcat {
                        args: vec![
                            ExprSpec::Str("Total: ".to_string()),
                            ExprSpec::Var("count".to_string()),
                        ],
                    }),
                ),
                (
                    "size".to_string(),
                    PropValueSpec::Literal(LiteralValue::Int(40)),
                ),
                (
                    "weight".to_string(),
                    PropValueSpec::Literal(LiteralValue::Keyword("bold".to_string())),
                ),
                (
                    "color".to_string(),
                    PropValueSpec::TokenRef {
                        category: TokenCategory::Color,
                        name: "primary".to_string(),
                    },
                ),
            ]),
            states: Vec::new(),
            condition: None,
            for_loop: None,
            children: Vec::new(),
        };
        let (after_replace, _) = apply_and_verify(
            &after_remove,
            &[RewriteOp::ReplaceNodeTree {
                node_id: "title".to_string(),
                node: replacement,
            }],
        )
        .expect("replace node");
        assert!(after_replace.contains(":value (str \"Total: \" count)"));
        assert!(after_replace.contains(":size 40"));

        let (after_props, app) = apply_and_verify(
            &after_replace,
            &[
                RewriteOp::SetNodePropValue {
                    node_id: "memo_input".to_string(),
                    prop: "bind".to_string(),
                    value: PropValueSpec::StateBind("memo".to_string()),
                },
                RewriteOp::SetNodePropValue {
                    node_id: "inc_btn".to_string(),
                    prop: "on-tap".to_string(),
                    value: PropValueSpec::ActionCall {
                        name: "increment".to_string(),
                        args: vec![],
                    },
                },
                RewriteOp::SetNodePropValue {
                    node_id: "title".to_string(),
                    prop: "value".to_string(),
                    value: PropValueSpec::Expr(ExprSpec::If {
                        cond: Box::new(ExprSpec::Binary {
                            op: ">".to_string(),
                            left: Box::new(ExprSpec::Var("count".to_string())),
                            right: Box::new(ExprSpec::Int(10)),
                        }),
                        then_expr: Box::new(ExprSpec::Str("many".to_string())),
                        else_expr: Box::new(ExprSpec::Str("few".to_string())),
                    }),
                },
            ],
        )
        .expect("update node props");
        assert!(app.screens[0].view.find_by_id("memo_input").is_some());
        assert!(after_props.contains("(call increment)"));
        assert!(after_props.contains(":value (if (> count 10) \"many\" \"few\")"));

        let for_node = NodeSpec {
            id: Some("rows".to_string()),
            kind: "for".to_string(),
            props: BTreeMap::new(),
            states: Vec::new(),
            condition: None,
            for_loop: Some(ForSpec {
                item: "row".to_string(),
                items: ExprSpec::List {
                    items: vec![
                        ExprSpec::Str("a".to_string()),
                        ExprSpec::Str("b".to_string()),
                    ],
                    elem_type: None,
                },
                key: Some(ExprSpec::Var("row".to_string())),
            }),
            children: vec![simple_text("row_label", "row")],
        };
        let rendered_for = render_node_document(&for_node).expect("render for node");
        assert!(rendered_for.contains("[row [\"a\" \"b\"]]"));
        assert!(rendered_for.contains(":key row"));
        let (after_for, app) = apply_and_verify(
            &after_props,
            &[RewriteOp::InsertNodeTree {
                target_parent_id: "buttons".to_string(),
                index: 0,
                node: for_node,
            }],
        )
        .expect("insert for node");
        assert!(app.screens[0].view.find_by_id("rows").is_some());

        let (after_caps, app) = apply_and_verify(
            &after_for,
            &[RewriteOp::SetCapabilities {
                capabilities: vec!["clipboard/copy".to_string(), "http/get".to_string()],
            }],
        )
        .expect("add capability");
        assert_eq!(app.capabilities.len(), 2);
        let (after_caps, app) = apply_and_verify(
            &after_caps,
            &[RewriteOp::SetCapabilities {
                capabilities: vec!["clipboard/copy".to_string()],
            }],
        )
        .expect("restore capabilities");
        assert_eq!(app.capabilities.len(), 1);

        let (after_tokens, app) = apply_and_verify(
            &after_caps,
            &[
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::ColorToken {
                        name: "accent".to_string(),
                        light: Some("#FF0000".to_string()),
                        dark: Some("#00FF00".to_string()),
                    },
                },
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::ColorToken {
                        name: "primary".to_string(),
                        light: Some("#111111".to_string()),
                        dark: None,
                    },
                },
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::NumberToken {
                        category: TokenCategory::Space,
                        name: "xl".to_string(),
                        value: 32.0,
                    },
                },
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::NumberToken {
                        category: TokenCategory::Radius,
                        name: "md".to_string(),
                        value: 14.0,
                    },
                },
            ],
        )
        .expect("upsert tokens");
        assert_eq!(app.tokens.find_color("accent").unwrap().dark, "#00FF00");
        assert_eq!(app.tokens.find_color("primary").unwrap().dark, "#60A5FA");
        assert_eq!(app.tokens.find_space("xl").unwrap().value, 32.0);
        assert_eq!(app.tokens.find_radius("md").unwrap().value, 14.0);

        let (after_remove_tokens, app) = apply_and_verify(
            &after_tokens,
            &[
                RewriteOp::Remove {
                    target: refinel_core::RemoveTarget::Token,
                    name: "accent".to_string(),
                    screen_name: None,
                    category: Some(TokenCategory::Color),
                    shared: false,
                },
                RewriteOp::Remove {
                    target: refinel_core::RemoveTarget::Token,
                    name: "xl".to_string(),
                    screen_name: None,
                    category: Some(TokenCategory::Space),
                    shared: false,
                },
            ],
        )
        .expect("remove tokens");
        assert!(app.tokens.find_color("accent").is_none());
        assert!(app.tokens.find_space("xl").is_none());

        let style = StyleSpec {
            name: "label".to_string(),
            props: BTreeMap::from([
                (
                    "size".to_string(),
                    PropValueSpec::Literal(LiteralValue::Int(14)),
                ),
                ("weight".to_string(), prop_keyword("bold")),
            ]),
        };
        let (after_style, app) = apply_and_verify(
            &after_remove_tokens,
            &[RewriteOp::Upsert {
                spec: refinel_core::UpsertTarget::Style {
                    style: style.clone(),
                },
            }],
        )
        .expect("insert style");
        assert_eq!(app.styles.len(), 1);
        let updated_style = StyleSpec {
            name: "label".to_string(),
            props: BTreeMap::from([(
                "size".to_string(),
                PropValueSpec::Literal(LiteralValue::Int(18)),
            )]),
        };
        let (after_style, app) = apply_and_verify(
            &after_style,
            &[RewriteOp::Upsert {
                spec: refinel_core::UpsertTarget::Style {
                    style: updated_style,
                },
            }],
        )
        .expect("update style");
        assert_eq!(app.styles.len(), 1);
        assert_eq!(
            app.styles[0].prop("size").unwrap().value,
            PropValue::Literal(LiteralValue::Int(18))
        );
        let (after_style, app) = apply_and_verify(
            &after_style,
            &[RewriteOp::Remove {
                target: refinel_core::RemoveTarget::Style,
                name: "label".to_string(),
                screen_name: None,
                category: None,
                shared: false,
            }],
        )
        .expect("remove style");
        assert!(app.styles.is_empty());

        let record = RecordSpec {
            name: "Point".to_string(),
            fields: vec![
                RecordFieldSpec {
                    name: "x".to_string(),
                    ty: TypeSpec::Int,
                },
                RecordFieldSpec {
                    name: "y".to_string(),
                    ty: TypeSpec::Int,
                },
            ],
        };
        let (after_types, app) = apply_and_verify(
            &after_style,
            &[
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::Record { record },
                },
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::Enum {
                        enumeration: EnumSpec {
                            name: "Mode".to_string(),
                            variants: vec![
                                EnumVariantSpec {
                                    name: "Idle".to_string(),
                                    payload: None,
                                },
                                EnumVariantSpec {
                                    name: "Busy".to_string(),
                                    payload: Some(TypeSpec::String),
                                },
                            ],
                        },
                    },
                },
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::Function {
                        screen_name: None,
                        function: FnSpec {
                            name: "double".to_string(),
                            params: vec![ParamSpec {
                                name: "value".to_string(),
                                ty: Some(TypeSpec::Int),
                            }],
                            return_type: TypeSpec::Int,
                            body: ExprSpec::Binary {
                                op: "*".to_string(),
                                left: Box::new(ExprSpec::Var("value".to_string())),
                                right: Box::new(ExprSpec::Int(2)),
                            },
                        },
                    },
                },
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::State {
                        screen_name: Some("Home".to_string()),
                        shared: false,
                        state: StateSpec {
                            name: "total".to_string(),
                            ty: TypeSpec::Int,
                            initial: ExprSpec::Int(0),
                        },
                    },
                },
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::Action {
                        screen_name: Some("Home".to_string()),
                        shared: false,
                        action: ActionSpec {
                            name: "set-total".to_string(),
                            params: vec![ParamSpec {
                                name: "next".to_string(),
                                ty: Some(TypeSpec::Int),
                            }],
                            body: StmtSpec::Match {
                                scrutinee: ExprSpec::Var("next".to_string()),
                                arms: vec![
                                    StmtMatchArmSpec {
                                        pattern: PatternSpec::Int(0),
                                        body: StmtSpec::Set {
                                            target: "count".to_string(),
                                            value: ExprSpec::Int(0),
                                        },
                                    },
                                    StmtMatchArmSpec {
                                        pattern: PatternSpec::Wildcard,
                                        body: StmtSpec::Do {
                                            statements: vec![
                                                StmtSpec::Set {
                                                    target: "count".to_string(),
                                                    value: ExprSpec::Var("next".to_string()),
                                                },
                                                StmtSpec::Expr(ExprSpec::Call {
                                                    name: "double".to_string(),
                                                    args: vec![ExprSpec::Var("total".to_string())],
                                                }),
                                            ],
                                        },
                                    },
                                ],
                            },
                        },
                    },
                },
                RewriteOp::Upsert {
                    spec: refinel_core::UpsertTarget::Function {
                        screen_name: Some("Home".to_string()),
                        function: FnSpec {
                            name: "local-inc".to_string(),
                            params: vec![ParamSpec {
                                name: "value".to_string(),
                                ty: Some(TypeSpec::Int),
                            }],
                            return_type: TypeSpec::Int,
                            body: ExprSpec::If {
                                cond: Box::new(ExprSpec::Bool(true)),
                                then_expr: Box::new(ExprSpec::Binary {
                                    op: "+".to_string(),
                                    left: Box::new(ExprSpec::Var("value".to_string())),
                                    right: Box::new(ExprSpec::Int(1)),
                                }),
                                else_expr: Box::new(ExprSpec::Var("value".to_string())),
                            },
                        },
                    },
                },
            ],
        )
        .expect("upsert declarations");
        assert!(app.find_record("Point").is_some());
        assert!(app.find_enum("Mode").is_some());
        assert!(app.find_function("double").is_some());
        assert_eq!(app.screens[0].states.len(), 4);
        assert_eq!(app.screens[0].actions.len(), 4);
        assert_eq!(app.screens[0].functions.len(), 1);

        let (after_removals, app) = apply_and_verify(
            &after_types,
            &[
                RewriteOp::Remove {
                    target: refinel_core::RemoveTarget::Action,
                    name: "set-total".to_string(),
                    screen_name: Some("Home".to_string()),
                    category: None,
                    shared: false,
                },
                RewriteOp::Remove {
                    target: refinel_core::RemoveTarget::State,
                    name: "total".to_string(),
                    screen_name: Some("Home".to_string()),
                    category: None,
                    shared: false,
                },
                RewriteOp::Remove {
                    target: refinel_core::RemoveTarget::Function,
                    name: "local-inc".to_string(),
                    screen_name: Some("Home".to_string()),
                    category: None,
                    shared: false,
                },
                RewriteOp::Remove {
                    target: refinel_core::RemoveTarget::Function,
                    name: "double".to_string(),
                    screen_name: None,
                    category: None,
                    shared: false,
                },
                RewriteOp::Remove {
                    target: refinel_core::RemoveTarget::Record,
                    name: "Point".to_string(),
                    screen_name: None,
                    category: None,
                    shared: false,
                },
                RewriteOp::Remove {
                    target: refinel_core::RemoveTarget::Enum,
                    name: "Mode".to_string(),
                    screen_name: None,
                    category: None,
                    shared: false,
                },
            ],
        )
        .expect("remove declarations");
        assert!(app.find_record("Point").is_none());
        assert!(app.find_enum("Mode").is_none());
        assert_eq!(app.screens[0].states.len(), 3);
        assert_eq!(app.screens[0].actions.len(), 3);
        assert_eq!(app.screens[0].functions.len(), 0);

        // New screen creation and removal.
        let second_screen = ScreenSpec {
            name: "Second".to_string(),
            params: Vec::new(),
            states: vec![StateSpec {
                name: "flag".to_string(),
                ty: TypeSpec::Bool,
                initial: ExprSpec::Bool(false),
            }],
            derived: Vec::new(),
            functions: Vec::new(),
            actions: Vec::new(),
            ticks: Vec::new(),
            on_appear: Vec::new(),
            on_disappear: Vec::new(),
            on_change: Vec::new(),
            view: NodeSpec {
                id: Some("second_root".to_string()),
                kind: "vstack".to_string(),
                props: BTreeMap::new(),
                states: Vec::new(),
                condition: None,
                for_loop: None,
                children: vec![simple_text("second_title", "Second")],
            },
        };
        let rendered_second = render_screen_document(&second_screen).expect("render second screen");
        assert!(rendered_second.starts_with("(screen Second"));
        let (after_screen_add, app) = apply_and_verify(
            &after_removals,
            &[RewriteOp::UpsertScreen {
                screen_name: None,
                screen: second_screen,
            }],
        )
        .expect("add screen");
        assert_eq!(app.screens.len(), 2);
        let (_, app) = apply_and_verify(
            &after_screen_add,
            &[RewriteOp::Remove {
                target: refinel_core::RemoveTarget::Screen,
                name: "Second".to_string(),
                screen_name: None,
                category: None,
                shared: false,
            }],
        )
        .expect("remove screen");
        assert_eq!(app.screens.len(), 1);

        // Rendering expressions directly remains stable.
        assert_eq!(
            render_expr(&ExprSpec::Binary {
                op: "+".to_string(),
                left: Box::new(ExprSpec::Int(1)),
                right: Box::new(ExprSpec::Float(2.5)),
            })
            .unwrap(),
            "(+ 1 2.5)"
        );
    }

    #[test]
    fn structured_document_hides_http_builtins_and_roundtrips_styles() {
        let source = r##"(app Styled
  (capabilities
    (use http/get))
  (tokens
    (color :primary :light "#2563EB" :dark "#60A5FA"))
  (styles
    (style :heading :size 20 :weight :bold :color :color/primary))
  (screen Home
    (view
      (vstack :id "home" :padding 16 :bg :color/primary
        (text :id "title" :value "Hi" :style :style/heading)))))
"##;
        let app = parse_app(source).expect("parse styled app");
        assert!(
            app.records
                .iter()
                .any(|record| record.name == "HttpResponse"),
            "parser adds built-in HTTP records"
        );
        let document = refinel_core::document::DocumentSpec::from_app(&app);
        assert!(
            document.records.is_empty() && document.enums.is_empty(),
            "built-in HTTP declarations must not leak into the editable document"
        );
        assert_eq!(document.styles.len(), 1);
        assert_eq!(document.styles[0].name, "heading");
        let style_json = serde_json::to_value(&document.styles[0]).expect("style json");
        assert_eq!(style_json["props"]["size"], json!(20));
        assert_eq!(style_json["props"]["weight"], json!(":bold"));
        assert_eq!(style_json["props"]["color"], json!(":color/primary"));

        let style: StyleSpec = serde_json::from_value(style_json).expect("style roundtrip");
        let (updated, _) = apply_and_verify(
            source,
            &[RewriteOp::Upsert {
                spec: refinel_core::UpsertTarget::Style { style },
            }],
        )
        .expect("structured style upsert");
        assert!(updated.contains("(style :heading"));
        assert!(updated.contains(":weight :bold"));
        let reparsed = parse_app(&updated).expect("parse updated styled app");
        assert_eq!(
            refinel_core::document::DocumentSpec::from_app(&reparsed),
            document
        );
    }
}
#[test]
fn border_and_border_color_verify_resolve_rewrite_and_reject_invalid_values() {
    let src = r##"(app BorderApp
  (tokens
    (color :ink :light "#111827" :dark "#F9FAFB")
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (space :sm 4)
    (radius :md 8))
  (styles
    (style :framed :border :space/sm :border-color :color/accent))
  (screen Home
    (state active :bool true)
    (state memo :string "")
    (view
      (vstack :id "root" :border 2 :border-color :color/ink
        (box :id "card" :border :space/sm :radius :radius/md
          (text :id "title" :value "Hello" :border 2 :border-color :color/accent))
        (button :id "btn" :label "Go" :border 0 :border-color "#00FF00")
        (text-field :id "field" :bind memo :border 1)
        (box :id "styled" :style :style/framed)))))
"##;

    let app = parse_app(src).expect("border app should parse");
    let report = verify_source(src);
    assert!(
        report.valid,
        "unexpected diagnostics: {:?}",
        report.diagnostics
    );

    let runtime = Runtime::new(app.clone()).expect("runtime should build");
    let tree = runtime.tree();
    let root = tree.find_by_id("root").expect("root");
    let root_border = root
        .props
        .iter()
        .find(|p| p.name == "border")
        .expect("root border");
    assert_eq!(root_border.value, ResolvedPropValue::Number { value: 2.0 });
    let root_color = root
        .props
        .iter()
        .find(|p| p.name == "border-color")
        .expect("root border-color");
    assert_eq!(
        root_color.value,
        ResolvedPropValue::Color {
            light: "#111827".to_string(),
            dark: "#F9FAFB".to_string(),
        }
    );
    assert!(matches!(
        &root_color.provenance,
        PropProvenance::Token { token_ref, .. } if token_ref == ":color/ink"
    ));

    let card = tree.find_by_id("card").expect("card");
    let card_border = card
        .props
        .iter()
        .find(|p| p.name == "border")
        .expect("card border");
    assert_eq!(card_border.value, ResolvedPropValue::Number { value: 4.0 });
    assert!(matches!(
        &card_border.provenance,
        PropProvenance::Token { token_ref, category, token_name }
            if token_ref == ":space/sm" && category == "space" && token_name == "sm"
    ));

    let title = tree.find_by_id("title").expect("title");
    let title_color = title
        .props
        .iter()
        .find(|p| p.name == "border-color")
        .expect("title border-color");
    assert_eq!(
        title_color.value,
        ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#60A5FA".to_string(),
        }
    );

    let styled = tree.find_by_id("styled").expect("styled");
    let styled_border = styled
        .props
        .iter()
        .find(|p| p.name == "border")
        .expect("style border");
    assert_eq!(
        styled_border.value,
        ResolvedPropValue::Number { value: 4.0 }
    );
    assert!(matches!(
        &styled_border.provenance,
        PropProvenance::Token { category, token_name, .. }
            if category == "style" && token_name == "framed"
    ));

    let literal = apply_and_verify(
        src,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "root".to_string(),
            prop: "border".to_string(),
            value: LiteralValue::Int(3),
        }],
    )
    .expect("set literal border");
    assert!(literal.0.contains(":border 3 :border-color :color/ink"));

    let literal_color = apply_and_verify(
        src,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "root".to_string(),
            prop: "border-color".to_string(),
            value: LiteralValue::Str("#123456".to_string()),
        }],
    )
    .expect("set literal border-color");
    assert!(literal_color.0.contains(":border-color \"#123456\""));

    let tokens = apply_and_verify(
        src,
        &[
            RewriteOp::SetNodePropToken {
                node_id: "root".to_string(),
                prop: "border".to_string(),
                token_ref: ":space/sm".to_string(),
            },
            RewriteOp::SetNodePropToken {
                node_id: "root".to_string(),
                prop: "border-color".to_string(),
                token_ref: ":color/accent".to_string(),
            },
        ],
    )
    .expect("set token border props");
    assert!(
        tokens
            .0
            .contains(":border :space/sm :border-color :color/accent")
    );

    let style_rewrite = apply_and_verify(
        src,
        &[
            RewriteOp::SetStylePropLiteral {
                style_name: "framed".to_string(),
                prop: "border".to_string(),
                value: LiteralValue::Int(6),
            },
            RewriteOp::SetStylePropToken {
                style_name: "framed".to_string(),
                prop: "border-color".to_string(),
                token_ref: ":color/ink".to_string(),
            },
        ],
    )
    .expect("update style border props");
    assert!(
        style_rewrite
            .0
            .contains(":border 6 :border-color :color/ink")
    );

    let neg_border = verify_source(&src.replace(":border 2", ":border -1"));
    assert!(
        neg_border
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value" && d.message.contains(":border")),
        "got: {:?}",
        neg_border.diagnostics
    );
    let wrong_border_token = verify_source(&src.replace(":border 2", ":border :color/ink"));
    assert!(
        wrong_border_token
            .diagnostics
            .iter()
            .any(|d| d.code == "token_category_mismatch" && d.message.contains(":border")),
        "got: {:?}",
        wrong_border_token.diagnostics
    );
    let wrong_color_token =
        verify_source(&src.replace(":border-color :color/ink", ":border-color :space/sm"));
    assert!(
        wrong_color_token
            .diagnostics
            .iter()
            .any(|d| d.code == "token_category_mismatch" && d.message.contains(":border-color")),
        "got: {:?}",
        wrong_color_token.diagnostics
    );
    let numeric_color = verify_source(&src.replace(":border-color :color/ink", ":border-color 12"));
    assert!(
        numeric_color
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value" && d.message.contains(":border-color")),
        "got: {:?}",
        numeric_color.diagnostics
    );
    let bad_style_border = verify_source(&src.replace(":border :space/sm", ":border -2"));
    assert!(
        bad_style_border
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_style_value"),
        "got: {:?}",
        bad_style_border.diagnostics
    );
    let bad_style_color =
        verify_source(&src.replace(":border-color :color/accent))", ":border-color :space/sm))"));
    assert!(
        bad_style_color
            .diagnostics
            .iter()
            .any(|d| d.code == "token_category_mismatch"),
        "got: {:?}",
        bad_style_color.diagnostics
    );
}

#[test]
fn on_tick_verify_rejects_invalid_declarations() {
    let bad_interval = r#"
(app BadTick
  (screen Home
    (action step [] (do))
    (on-tick :every 0 (call step))
    (view (box :id "root"))))
"#;
    let report = verify_source(bad_interval);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_tick_interval"),
        "got: {:?}",
        report.diagnostics
    );

    let bad_when = r#"
(app BadTickWhen
  (screen Home
    (state count :int 1)
    (action step [] (do))
    (on-tick :every 16 :when count (call step))
    (view (box :id "root"))))
"#;
    let report = verify_source(bad_when);
    assert!(
        report.diagnostics.iter().any(|d| d.code == "type_mismatch"),
        "got: {:?}",
        report.diagnostics
    );

    let unknown_action = r#"
(app BadTickAction
  (screen Home
    (on-tick :every 16 (call missing))
    (view (box :id "root"))))
"#;
    let report = verify_source(unknown_action);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "unknown_action"),
        "got: {:?}",
        report.diagnostics
    );

    let both_modes = r#"
(app BadTickBoth
  (screen Home
    (action step [] (do))
    (on-tick :every 16 :once 100 (call step))
    (view (box :id "root"))))
"#;
    assert!(parse_app(both_modes).is_err());

    let no_mode = r#"
(app BadTickNone
  (screen Home
    (action step [] (do))
    (on-tick :when true (call step))
    (view (box :id "root"))))
"#;
    assert!(parse_app(no_mode).is_err());

    let bad_once_interval = r#"
(app BadOnceInterval
  (screen Home
    (action step [] (do))
    (on-tick :once 0 (call step))
    (view (box :id "root"))))
"#;
    let report = verify_source(bad_once_interval);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_tick_interval"),
        "got: {:?}",
        report.diagnostics
    );
}

#[tokio::test]
async fn on_tick_once_fires_once_cancels_and_restarts_on_key_change() {
    let source = r#"
(app OnceTickApp
  (screen Home
    (state visible :bool false)
    (state seq :int 0)
    (state fired-count :int 0)
    (state always-seq :int 1)
    (state always-count :int 0)

    (action show []
      (do
        (set! visible true)
        (set! seq (+ seq 1))))

    (action dismiss []
      (set! visible false))

    (action hide-by-timer []
      (do
        (set! visible false)
        (set! fired-count (+ fired-count 1))))

    (action bump-always []
      (set! always-seq (+ always-seq 1)))

    (action on-always-done []
      (set! always-count (+ always-count 1)))

    (on-tick :once 300 :when visible :key seq (call hide-by-timer))
    (on-tick :once 100 :key always-seq (call on-always-done))

    (view
      (box :id "root"
        (text :id "status" :value (str fired-count ":" always-count))))))
"#;

    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);
    let app = parse_app(source).expect("parse OnceTickApp");
    let mut runtime = Runtime::new(app).expect("init runtime");
    let host = MockCapabilityHost::new();

    // Unconditional :once fires once after 100ms, then becomes idle.
    assert!(runtime.has_active_ticks());
    assert!(runtime.advance_ticks(50.0, &host).await.unwrap().is_none());
    assert_eq!(
        runtime.state().get("always-count"),
        Some(&RuntimeValue::Int(0))
    );

    runtime
        .advance_ticks(50.0, &host)
        .await
        .unwrap()
        .expect("always once fires");
    assert_eq!(
        runtime.state().get("always-count"),
        Some(&RuntimeValue::Int(1))
    );
    assert!(!runtime.has_active_ticks());

    // Extra time does not re-fire :once.
    assert!(runtime.advance_ticks(500.0, &host).await.unwrap().is_none());
    assert_eq!(
        runtime.state().get("always-count"),
        Some(&RuntimeValue::Int(1))
    );

    // Changing :key while :when is still true re-arms :once.
    runtime
        .dispatch_action("bump-always", &[], &host)
        .await
        .unwrap();
    assert!(runtime.has_active_ticks());
    runtime
        .advance_ticks(100.0, &host)
        .await
        .unwrap()
        .expect("always once re-fires on key");
    assert_eq!(
        runtime.state().get("always-count"),
        Some(&RuntimeValue::Int(2))
    );
    assert!(!runtime.has_active_ticks());

    // Show notice (visible=true, seq=1), wait 200ms, then tap again (seq=2) to extend countdown.
    runtime.dispatch_action("show", &[], &host).await.unwrap();
    assert!(runtime.has_active_ticks());
    assert!(runtime.advance_ticks(200.0, &host).await.unwrap().is_none());
    assert_eq!(
        runtime.state().get("visible"),
        Some(&RuntimeValue::Bool(true))
    );

    // Repeated tap bumps :key while visible stays true -> countdown resets to 0.
    runtime.dispatch_action("show", &[], &host).await.unwrap();
    assert!(runtime.advance_ticks(200.0, &host).await.unwrap().is_none());
    assert_eq!(
        runtime.state().get("visible"),
        Some(&RuntimeValue::Bool(true))
    );
    assert_eq!(
        runtime.state().get("fired-count"),
        Some(&RuntimeValue::Int(0))
    );

    // Remaining 100ms completes the 300ms window and fires exactly once.
    runtime
        .advance_ticks(100.0, &host)
        .await
        .unwrap()
        .expect("hide fires");
    assert_eq!(
        runtime.state().get("visible"),
        Some(&RuntimeValue::Bool(false))
    );
    assert_eq!(
        runtime.state().get("fired-count"),
        Some(&RuntimeValue::Int(1))
    );
    assert!(!runtime.has_active_ticks());

    // Manual dismiss cancels pending :once timer; showing again restarts from 0.
    runtime.dispatch_action("show", &[], &host).await.unwrap();
    assert!(runtime.advance_ticks(250.0, &host).await.unwrap().is_none());
    runtime
        .dispatch_action("dismiss", &[], &host)
        .await
        .unwrap();
    assert!(!runtime.has_active_ticks());
    assert!(runtime.advance_ticks(200.0, &host).await.unwrap().is_none());
    assert_eq!(
        runtime.state().get("fired-count"),
        Some(&RuntimeValue::Int(1))
    );

    runtime.dispatch_action("show", &[], &host).await.unwrap();
    assert!(runtime.advance_ticks(250.0, &host).await.unwrap().is_none());
    runtime
        .advance_ticks(50.0, &host)
        .await
        .unwrap()
        .expect("fires after full 300ms");
    assert_eq!(
        runtime.state().get("fired-count"),
        Some(&RuntimeValue::Int(2))
    );
}

#[tokio::test]
async fn runner_example_moves_obstacles_jumps_and_collides() {
    let source = include_str!("../../../examples/runner.rfl");
    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);
    let app = parse_app(source).expect("parse runner.rfl");
    let mut runtime = Runtime::new(app).expect("init runner runtime");
    let host = MockCapabilityHost::new();

    // Advance 10 frames: score increments and first obstacle moves left.
    for _ in 0..10 {
        runtime
            .advance_ticks(16.0, &host)
            .await
            .unwrap()
            .expect("step");
    }
    assert_eq!(runtime.state().get("score"), Some(&RuntimeValue::Int(10)));
    assert_eq!(
        runtime.state().get("game-over"),
        Some(&RuntimeValue::Bool(false))
    );

    // Trigger jump: player rises above ground on subsequent ticks.
    runtime.dispatch_action("jump", &[], &host).await.unwrap();
    runtime
        .advance_ticks(16.0, &host)
        .await
        .unwrap()
        .expect("jump frame");
    let py = runtime
        .state()
        .get("player-y")
        .and_then(RuntimeValue::as_f64)
        .unwrap_or(0.0);
    assert!(py > 5.0, "expected player to rise after jump, got {py}");

    // Without jumping again, advancing enough frames eventually hits an obstacle -> game over.
    for _ in 0..120 {
        if runtime.state().get("game-over") == Some(&RuntimeValue::Bool(true)) {
            break;
        }
        let _ = runtime.advance_ticks(16.0, &host).await.unwrap();
    }
    assert_eq!(
        runtime.state().get("game-over"),
        Some(&RuntimeValue::Bool(true))
    );
    assert_eq!(
        runtime.state().get("running"),
        Some(&RuntimeValue::Bool(false))
    );
}

#[test]
fn shadow_prop_verifies_runtime_styles_and_rewrites() {
    let source = r##"(app ShadowApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (space :md 16)
    (radius :md 12))
  (styles
    (style :card
      :bg :color/surface
      :radius :radius/md
      :shadow 40))
  (screen Home
    (state depth :int 20)
    (view
      (vstack :id "root" :bg :color/bg :padding :space/md
        (box :id "card" :style :style/card :padding :space/md :shadow 35
          (text :id "label" :value "Hello" :color :color/bg))
        (button :id "btn" :label "Go" :bg :color/surface :shadow (+ depth 10))
        (text :id "flat" :value "Flat" :shadow 0)))))
"##;
    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(source).expect("parse shadow app");
    let runtime = Runtime::new(app).expect("runtime");
    let tree = runtime.tree();
    let card = tree.find_by_id("card").expect("card");
    assert_eq!(
        card.props
            .iter()
            .find(|p| p.name == "shadow")
            .map(|p| p.value.clone()),
        Some(ResolvedPropValue::Number { value: 35.0 })
    );
    let btn = tree.find_by_id("btn").expect("btn");
    assert_eq!(
        btn.props
            .iter()
            .find(|p| p.name == "shadow")
            .map(|p| p.value.clone()),
        Some(ResolvedPropValue::Number { value: 30.0 })
    );

    // Style resolution carries `:shadow` onto styled nodes.
    let resolved = parse_app(source).unwrap().with_resolved_styles();
    let card_node = resolved.screens[0].view.find_by_id("card").expect("card");
    assert_eq!(
        card_node.prop("shadow").and_then(|p| match &p.value {
            PropValue::Literal(LiteralValue::Int(v)) => Some(*v),
            _ => None,
        }),
        Some(35)
    );

    // Rewrites insert, update, and remove `:shadow`.
    let (inserted, _) = apply_and_verify(
        source,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "flat".to_string(),
            prop: "shadow".to_string(),
            value: LiteralValue::Int(55),
        }],
    )
    .expect("insert shadow");
    assert!(inserted.contains(":shadow 55"));
    let (updated, _) = apply_and_verify(
        &inserted,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "flat".to_string(),
            prop: "shadow".to_string(),
            value: LiteralValue::Int(75),
        }],
    )
    .expect("update shadow");
    assert!(updated.contains(":shadow 75"));
    let (removed, _) = apply_and_verify(
        &updated,
        &[RewriteOp::RemoveNodeProp {
            node_id: "flat".to_string(),
            prop: "shadow".to_string(),
        }],
    )
    .expect("remove shadow");
    assert!(!removed.contains(":shadow 75"));

    // Invalid shadow values are rejected.
    let negative = source.replace(":shadow 35", ":shadow -1");
    assert!(
        verify_source(&negative)
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value")
    );
    let too_large = source.replace(":shadow 35", ":shadow 101");
    assert!(
        verify_source(&too_large)
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value")
    );
    let keyword = source.replace(":shadow 35", ":shadow :strong");
    assert!(
        verify_source(&keyword)
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value")
    );
    let bad_type = source.replace(":shadow 35", ":shadow \"dark\"");
    assert!(
        verify_source(&bad_type)
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value")
    );
    let bad_expr = source.replace(":shadow (+ depth 10)", ":shadow (str depth)");
    assert!(
        verify_source(&bad_expr)
            .diagnostics
            .iter()
            .any(|d| d.code == "type_mismatch")
    );
    let bad_style = source.replace(":shadow 40", ":shadow 140");
    let style_report = verify_source(&bad_style);
    assert!(
        style_report
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_style_value"),
        "got: {:?}",
        style_report.diagnostics
    );
}

#[test]
fn animation_trigger_props_verify_and_collect_targets() {
    let source = r##"
(app AnimationTriggerApp
  (screen Home
    (state memo :string "")
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/press_btn)
        (box :id "pulse_card" :animate :pulse :animate-on :tap/press_btn)
        (text :id "result" :value "Done" :animate :fade-in :animate-on :submit/memo_input)
        (button :id "press_btn" :label "Press")
        (text-field :id "memo_input" :bind memo)))))
"##;
    let report = verify_source(source);
    assert!(report.valid, "valid trigger app: {:?}", report.diagnostics);
    let app = parse_app(source).expect("parse trigger app");
    let screen = &app.screens[0];
    fn find<'a>(
        node: &'a refinel_core::ast::ViewNode,
        id: &str,
    ) -> Option<&'a refinel_core::ast::ViewNode> {
        if node.id.as_deref() == Some(id) {
            return Some(node);
        }
        node.children.iter().find_map(|child| find(child, id))
    }
    let card = find(&screen.view, "card").expect("card node");
    let result = find(&screen.view, "result").expect("result node");
    assert_eq!(card.animate_on(), Some(("tap", "press_btn")));
    assert_eq!(result.animate_on(), Some(("submit", "memo_input")));
    assert_eq!(
        refinel_core::collect_animation_trigger_targets(&screen.view, "tap", "press_btn"),
        vec!["card".to_string(), "pulse_card".to_string()]
    );
    assert_eq!(
        refinel_core::collect_animation_trigger_targets(&screen.view, "submit", "memo_input"),
        vec!["result".to_string()]
    );
    assert!(
        refinel_core::collect_animation_trigger_targets(&screen.view, "tap", "missing").is_empty()
    );
    assert!(refinel_core::view_has_animation_trigger(&screen.view));
    assert!(refinel_core::view_has_animation_trigger_event(
        &screen.view,
        "submit"
    ));
    assert!(refinel_core::view_has_animation_trigger_event(
        &screen.view,
        "tap"
    ));
    assert!(refinel_core::screen_has_animation_trigger(screen));
    assert_eq!(
        refinel_core::parse_animation_trigger_keyword(":tap/press_btn"),
        Some(("tap", "press_btn"))
    );
    assert_eq!(
        refinel_core::parse_animation_trigger_keyword("submit/memo_input"),
        Some(("submit", "memo_input"))
    );
    assert_eq!(refinel_core::parse_animation_trigger_keyword("tap"), None);
    assert_eq!(refinel_core::parse_animation_trigger_keyword("tap/"), None);
}

#[test]
fn animation_trigger_props_reject_invalid_sources_events_and_missing_animate() {
    let cases = [
        (
            "unknown source",
            r##"
(app TriggerBadSource
  (screen Home
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/missing)
        (button :id "press_btn" :label "Press")))))
"##,
            "unknown_animation_trigger_source",
        ),
        (
            "wrong tap source kind",
            r##"
(app TriggerWrongTap
  (screen Home
    (state memo :string "")
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/memo_input)
        (text-field :id "memo_input" :bind memo)))))
"##,
            "invalid_animation_trigger_source",
        ),
        (
            "wrong submit source kind",
            r##"
(app TriggerWrongSubmit
  (screen Home
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :submit/press_btn)
        (button :id "press_btn" :label "Press")))))
"##,
            "invalid_animation_trigger_source",
        ),
        (
            "missing animate",
            r##"
(app TriggerMissingAnimate
  (screen Home
    (view
      (vstack :id "root"
        (box :id "card" :animate-on :tap/press_btn)
        (button :id "press_btn" :label "Press")))))
"##,
            "missing_required_prop",
        ),
        (
            "unknown event",
            r##"
(app TriggerUnknownEvent
  (screen Home
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :hold/press_btn)
        (button :id "press_btn" :label "Press")))))
"##,
            "invalid_prop_value",
        ),
        (
            "malformed trigger",
            r##"
(app TriggerMalformed
  (screen Home
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap)
        (button :id "press_btn" :label "Press")))))
"##,
            "invalid_prop_value",
        ),
        (
            "string trigger",
            r##"
(app TriggerString
  (screen Home
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on "tap/press_btn")
        (button :id "press_btn" :label "Press")))))
"##,
            "invalid_prop_value",
        ),
    ];
    for (name, source, expected_code) in cases {
        let report = verify_source(source);
        assert!(!report.valid, "{name} should fail verification");
        assert!(
            report.diagnostics.iter().any(|d| d.code == expected_code),
            "{name} diagnostics: {:?}",
            report.diagnostics
        );
    }
}

#[test]
fn runtime_declarative_animation_event_returns_targets_without_state_changes() {
    let source = r##"
(app TriggerRuntime
  (screen Home
    (state memo :string "")
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/press_btn)
        (box :id "second" :animate :bounce :animate-on :tap/press_btn)
        (text :id "result" :value "Done" :animate :fade-in :animate-on :submit/memo_input)
        (button :id "press_btn" :label "Press")
        (text-field :id "memo_input" :bind memo)))))
"##;
    let app = parse_app(source).expect("parse trigger runtime app");
    let mut runtime = Runtime::new(app).expect("runtime init");
    let tap_diff = runtime
        .dispatch_animation_event("tap", "press_btn")
        .expect("tap event succeeds");
    assert_eq!(tap_diff.animations, vec!["card", "second"]);
    assert!(tap_diff.state_changes.is_empty());
    assert!(tap_diff.node_patches.is_empty());
    assert!(tap_diff.full_tree.is_none());
    let submit_diff = runtime
        .dispatch_animation_event("submit", "memo_input")
        .expect("submit event succeeds");
    assert_eq!(submit_diff.animations, vec!["result"]);
    let unknown_diff = runtime
        .dispatch_animation_event("tap", "missing")
        .expect("unknown source yields empty diff");
    assert!(unknown_diff.animations.is_empty());
    assert_eq!(unknown_diff.revision, submit_diff.revision + 1);
}

#[test]
fn structured_document_supports_animate_statement_and_new_props() {
    use refinel_core::document::DocumentSpec;
    use refinel_core::printer::render_screen_document;

    let source = r##"(app AnimDemo
  (screen Home
    (action press []
      (animate "card"))
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/press_btn
             :border 1 :border-color "#000000" :shadow 30)
        (text :id "title" :value "Hello" :wrap :ellipsis)
        (button :id "press_btn" :label "Press" :on-tap (call press))))))
"##;
    let app = parse_app(source).expect("parse animation app");
    let document = DocumentSpec::from_app(&app);
    let screen_json = serde_json::to_value(&document.screens[0]).expect("screen json");
    assert_eq!(screen_json["actions"][0]["body"]["kind"], json!("animate"));
    assert_eq!(screen_json["actions"][0]["body"]["node"], json!("card"));
    assert_eq!(
        screen_json["view"]["children"][0]["props"]["shadow"],
        json!(30)
    );
    assert_eq!(
        screen_json["view"]["children"][0]["props"]["animate-on"],
        json!(":tap/press_btn")
    );
    assert_eq!(
        screen_json["view"]["children"][1]["props"]["wrap"],
        json!(":ellipsis")
    );

    let rendered = render_screen_document(&document.screens[0]).expect("render screen");
    assert!(rendered.contains("(animate \"card\")"));
    assert!(rendered.contains(":animate :pulse"));
    assert!(rendered.contains(":wrap :ellipsis"));
    let (updated, _) = apply_and_verify(
        source,
        &[RewriteOp::UpsertScreen {
            screen_name: Some("Home".to_string()),
            screen: document.screens[0].clone(),
        }],
    )
    .expect("structured screen replacement with animation features");
    let reparsed = parse_app(&updated).expect("parse updated animation app");
    assert_eq!(DocumentSpec::from_app(&reparsed), document);
}

#[test]
fn rename_screen_preserves_body_and_validates_identifier() {
    use refinel_core::RenameTarget;

    let source = r##"
(app DemoApp
  (screen Home
    (state count :int 1)
    (action step [] (set! count (+ count 1)))
    (on-tick :every 16 (call step))
    (view
      (vstack :id "root"
        (text :id "title" :value (str count)))))
  (screen Settings
    (view
      (vstack :id "settings_root"
        (text :id "settings_title" :value "Settings")))))
"##;

    let (renamed, app) = apply_and_verify(
        source,
        &[RewriteOp::Rename {
            target: RenameTarget::Screen,
            from: Some("Home".to_string()),
            to: "Dashboard".to_string(),
            screen_name: None,
            category: None,
        }],
    )
    .expect("rename screen");
    assert!(renamed.contains("(screen Dashboard"));
    assert!(renamed.contains("(on-tick :every 16 (call step))"));
    assert_eq!(app.screens[0].name, "Dashboard");
    assert_eq!(app.screens[1].name, "Settings");

    // Duplicate screen name is rejected.
    let dup_err = apply_and_verify(
        &renamed,
        &[RewriteOp::Rename {
            target: RenameTarget::Screen,
            from: Some("Dashboard".to_string()),
            to: "Settings".to_string(),
            screen_name: None,
            category: None,
        }],
    )
    .expect_err("duplicate screen name must fail");
    assert!(dup_err.to_string().contains("already exists"));

    // Non-ASCII or invalid screen names are rejected so target compilers never fail.
    for bad in ["設定", "123Screen"] {
        assert!(
            apply_and_verify(
                &renamed,
                &[RewriteOp::Rename {
                    target: RenameTarget::Screen,
                    from: Some("Dashboard".to_string()),
                    to: bad.to_string(),
                    screen_name: None,
                    category: None,
                }],
            )
            .is_err()
        );
    }
}

#[test]
fn rename_and_safe_remove_tokens_update_styles_and_nodes() {
    let source = r##"(app Tokens
  (tokens
    (color :bg :light "#FFFFFF" :dark "#111111")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))
  (styles
    (style :card :padding :space/sm :bg :color/bg :radius :radius/md))
  (screen Home
    (view
      (vstack :id "root" :gap :space/md :bg :color/bg
        (box :id "panel" :style :style/card :padding :space/sm :radius :radius/md
          (text :id "title" :value "Hi" :color :color/primary))))))
"##;

    // Rename color, space, and radius tokens; all node and style references follow.
    let (renamed, app) = apply_and_verify(
        source,
        &[
            RewriteOp::Rename {
                target: refinel_core::RenameTarget::Token,
                from: Some("primary".to_string()),
                to: "accent".to_string(),
                screen_name: None,
                category: Some(TokenCategory::Color),
            },
            RewriteOp::Rename {
                target: refinel_core::RenameTarget::Token,
                from: Some("sm".to_string()),
                to: "compact".to_string(),
                screen_name: None,
                category: Some(TokenCategory::Space),
            },
            RewriteOp::Rename {
                target: refinel_core::RenameTarget::Token,
                from: Some("md".to_string()),
                to: "medium".to_string(),
                screen_name: None,
                category: Some(TokenCategory::Radius),
            },
        ],
    )
    .expect("rename tokens");

    assert!(app.tokens.find_color("accent").is_some());
    assert!(app.tokens.find_color("primary").is_none());
    assert!(app.tokens.find_space("compact").is_some());
    assert!(app.tokens.find_space("sm").is_none());
    assert!(app.tokens.find_radius("medium").is_some());
    assert!(app.tokens.find_radius("md").is_none());
    assert!(renamed.contains(":color/accent"));
    assert!(renamed.contains(":space/compact"));
    assert!(renamed.contains(":radius/medium"));
    assert!(!renamed.contains(":color/primary"));
    assert!(!renamed.contains(":space/sm"));
    assert!(!renamed.contains(":radius/md"));

    // Duplicate rename must fail cleanly.
    let dup_err = apply_rewrites(
        &renamed,
        &[RewriteOp::Rename {
            target: refinel_core::RenameTarget::Token,
            from: Some("compact".to_string()),
            to: "md".to_string(),
            screen_name: None,
            category: Some(TokenCategory::Space),
        }],
    );
    assert!(dup_err.is_err());

    // Removing referenced tokens detaches their values to literals so verification still passes.
    let (removed, app_after) = apply_and_verify(
        &renamed,
        &[
            RewriteOp::Remove {
                target: refinel_core::RemoveTarget::Token,
                name: "accent".to_string(),
                screen_name: None,
                category: Some(TokenCategory::Color),
                shared: false,
            },
            RewriteOp::Remove {
                target: refinel_core::RemoveTarget::Token,
                name: "compact".to_string(),
                screen_name: None,
                category: Some(TokenCategory::Space),
                shared: false,
            },
            RewriteOp::Remove {
                target: refinel_core::RemoveTarget::Token,
                name: "medium".to_string(),
                screen_name: None,
                category: Some(TokenCategory::Radius),
                shared: false,
            },
        ],
    )
    .expect("remove referenced tokens cleanly");

    assert!(app_after.tokens.find_color("accent").is_none());
    assert!(app_after.tokens.find_space("compact").is_none());
    assert!(app_after.tokens.find_radius("medium").is_none());
    assert!(removed.contains(":color \"#2563EB\""));
    assert!(removed.contains(":padding 8"));
    assert!(removed.contains(":radius 12"));
}

#[tokio::test]
async fn component_states_parse_verify_runtime_rewrite_and_lower() {
    let source = r##"
(app ToggleApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#E2E8F0" :dark "#1E293B")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (space :md 16)
    (radius :md 12))

  (styles
    (style :pill-on :bg :color/primary :color :color/on-accent))

  (screen Home
    (state active :bool false)
    (action toggle []
      (set! active (not active)))
    (view
      (vstack :id "root" :gap :space/md :padding :space/md :bg :color/bg
        (button :id "toggle_btn" :label "Off" :bg :color/surface :color :color/text
                :radius :radius/md :padding :space/md :on-tap (call toggle)
          (when :on active
            :label "On"
            :style :style/pill-on))))))
"##;

    let report = verify_source(source);
    assert!(
        report.valid,
        "valid component state app: {:?}",
        report.diagnostics
    );

    let app = parse_app(source).expect("parse toggle app");
    let mut rt = Runtime::new(app.clone()).expect("init runtime");
    let host = MockCapabilityHost::new();

    // Initially inactive: base props apply, state :on is inactive
    let snap = rt.snapshot();
    let btn = snap.tree.find_by_id("toggle_btn").expect("toggle_btn");
    assert_eq!(btn.states.len(), 1);
    assert_eq!(btn.states[0].name, "on");
    assert!(!btn.states[0].active);
    assert_eq!(
        btn.props
            .iter()
            .find(|p| p.name == "label")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::String {
            value: "Off".to_string()
        })
    );
    assert_eq!(
        btn.props.iter().find(|p| p.name == "bg").map(|p| &p.value),
        Some(&ResolvedPropValue::Color {
            light: "#E2E8F0".to_string(),
            dark: "#1E293B".to_string()
        })
    );
    assert!(!btn.base_props.is_empty());

    // Toggle to active: same component updates label, bg, color while keeping base radius/padding
    let diff = rt
        .dispatch_action("toggle", &[], &host)
        .await
        .expect("toggle");
    assert!(diff.full_tree.is_none(), "state change patches in place");
    assert_eq!(diff.node_patches.len(), 1);
    let btn_on = rt
        .snapshot()
        .tree
        .find_by_id("toggle_btn")
        .expect("toggle_btn")
        .clone();
    assert!(btn_on.states[0].active);
    assert_eq!(
        btn_on
            .props
            .iter()
            .find(|p| p.name == "label")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::String {
            value: "On".to_string()
        })
    );
    assert_eq!(
        btn_on
            .props
            .iter()
            .find(|p| p.name == "bg")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#60A5FA".to_string()
        })
    );
    assert_eq!(
        btn_on
            .props
            .iter()
            .find(|p| p.name == "radius")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::Number { value: 12.0 })
    );

    // Editing a base property updates BOTH base and active state automatically
    let (updated_base, updated_app) = apply_and_verify(
        source,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "toggle_btn".to_string(),
            prop: "radius".to_string(),
            value: LiteralValue::Int(24),
        }],
    )
    .expect("edit base radius");
    let mut rt2 = Runtime::new(updated_app).expect("runtime 2");
    rt2.dispatch_action("toggle", &[], &host)
        .await
        .expect("toggle 2");
    assert_eq!(
        rt2.snapshot()
            .tree
            .find_by_id("toggle_btn")
            .unwrap()
            .props
            .iter()
            .find(|p| p.name == "radius")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::Number { value: 24.0 })
    );

    // State rewrite ops: set prop, remove prop, upsert new state, update condition, remove state
    let (with_state_edit, _) = apply_and_verify(
        &updated_base,
        &[
            RewriteOp::SetNodeStatePropLiteral {
                node_id: "toggle_btn".to_string(),
                state_name: "on".to_string(),
                prop: "label".to_string(),
                value: LiteralValue::Str("Active".to_string()),
            },
            RewriteOp::SetNodeStatePropToken {
                node_id: "toggle_btn".to_string(),
                state_name: "on".to_string(),
                prop: "bg".to_string(),
                token_ref: ":color/primary".to_string(),
            },
            RewriteOp::UpsertNodeState {
                node_id: "toggle_btn".to_string(),
                state: refinel_core::NodeStateSpec {
                    name: "off".to_string(),
                    when: refinel_core::document::ExprSpec::Unary {
                        op: "not".to_string(),
                        expr: Box::new(refinel_core::document::ExprSpec::Var("active".to_string())),
                    },
                    props: std::collections::BTreeMap::from([(
                        "label".to_string(),
                        refinel_core::document::PropValueSpec::Literal(LiteralValue::Str(
                            "Inactive".to_string(),
                        )),
                    )]),
                },
            },
        ],
    )
    .expect("apply state rewrite ops");
    assert!(with_state_edit.contains(":label \"Active\""));
    assert!(with_state_edit.contains("(when :off (not active) :label \"Inactive\")"));

    // Document JSON round-trip preserves states
    let doc = refinel_core::document::DocumentSpec::from_app(&parse_app(&with_state_edit).unwrap());
    let rendered = refinel_core::printer::render_screen_document(&doc.screens[0]).unwrap();
    assert!(rendered.contains("(when :on active"));
    assert!(rendered.contains("(when :off (not active)"));

    // Lowering for AOT compilation prunes contradictory (:on active / :off (not active)) into 1 If (2 leaves, not 4)
    let prepared = parse_app(&with_state_edit).unwrap().prepare_for_compile();
    let root = &prepared.screens[0].view;
    assert_eq!(root.children.len(), 1);
    let lowered_if = &root.children[0];
    assert_eq!(lowered_if.kind, refinel_core::ast::ViewKind::If);
    assert_eq!(
        lowered_if.children[0].kind,
        refinel_core::ast::ViewKind::Button
    );
    assert_eq!(
        lowered_if.children[1].kind,
        refinel_core::ast::ViewKind::Button
    );

    // Removing a state prop & removing a state work cleanly
    let (after_remove, _) = apply_and_verify(
        &with_state_edit,
        &[
            RewriteOp::RemoveNodeStateProp {
                node_id: "toggle_btn".to_string(),
                state_name: "on".to_string(),
                prop: "bg".to_string(),
            },
            RewriteOp::RemoveNodeState {
                node_id: "toggle_btn".to_string(),
                state_name: "off".to_string(),
            },
        ],
    )
    .expect("remove state prop and state");
    assert!(!after_remove.contains("(when :off"));

    // Verification catches invalid state conditions and duplicate state names
    let bad_cond = source.replace("(when :on active", "(when :on 42");
    assert!(
        verify_source(&bad_cond)
            .diagnostics
            .iter()
            .any(|d| d.code == "type_mismatch")
    );
    let dup_state = source.replace(
        ":style :style/pill-on)",
        ":style :style/pill-on) (when :on active :label \"Dup\")",
    );
    assert!(
        verify_source(&dup_state)
            .diagnostics
            .iter()
            .any(|d| d.code == "duplicate_view_state")
    );
}

#[test]
fn percentage_size_props_parse_verify_render_rewrite_and_resolve() {
    use refinel_core::ast::PropEntry;
    use refinel_core::document::{DocumentSpec, PropValueSpec};
    use refinel_core::printer::render_prop_value;

    let source = r##"(app PercentSizeApp
  (styles
    (style :half :width 50% :height 25%))
  (screen Home
    (view
      (vstack :id "root" :width 100% :height 100%
        (box :id "half" :style :style/half :width 50%)
        (box :id "tall" :height 33.5%)))))
"##;
    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);
    let app = parse_app(source).expect("parse percent app");
    let half = app.screens[0].view.find_by_id("half").expect("half node");
    assert_eq!(half.prop("width").and_then(PropEntry::percent), Some(50.0));
    let tall = app.screens[0].view.find_by_id("tall").expect("tall node");
    assert_eq!(tall.prop("height").and_then(PropEntry::percent), Some(33.5));

    // Runtime resolves percentage literals to a dedicated wire value.
    let runtime = Runtime::new(app.clone()).expect("runtime");
    let tree = runtime.tree();
    let tall = tree.find_by_id("tall").expect("tall");
    assert_eq!(
        tall.props
            .iter()
            .find(|p| p.name == "height")
            .map(|p| p.value.clone()),
        Some(ResolvedPropValue::Percent { value: 33.5 })
    );

    // Printer and structured JSON document render percentages as `NN%`.
    let literal = PropValueSpec::Literal(LiteralValue::Percent(50.0));
    assert_eq!(
        render_prop_value("width", &literal).expect("render percent literal"),
        "50%"
    );
    let document = DocumentSpec::from_app(&app);
    let screen_json = serde_json::to_value(&document.screens[0]).expect("screen json");
    assert_eq!(
        screen_json["view"]["children"][0]["props"]["width"],
        json!("50%")
    );
    assert_eq!(
        screen_json["view"]["children"][1]["props"]["height"],
        json!("33.5%")
    );

    // Rewrites insert and update percentage literals while preserving verification.
    let (inserted, _) = apply_and_verify(
        source,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "tall".to_string(),
            prop: "width".to_string(),
            value: LiteralValue::Percent(75.0),
        }],
    )
    .expect("insert percent width");
    assert!(inserted.contains(":width 75%"));
    let (updated, updated_app) = apply_and_verify(
        &inserted,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "half".to_string(),
            prop: "width".to_string(),
            value: LiteralValue::Percent(40.5),
        }],
    )
    .expect("update percent width");
    assert!(updated.contains(":width 40.5%"));
    assert_eq!(
        updated_app.screens[0]
            .view
            .find_by_id("half")
            .unwrap()
            .prop("width")
            .and_then(PropEntry::percent),
        Some(40.5)
    );

    // Percentages are limited to 0%..=100% and only valid for width/height.
    for bad in ["-1%", "101%"] {
        let bad_source = source.replace(":width 50%", &format!(":width {bad}"));
        let report = verify_source(&bad_source);
        assert!(
            !report.valid,
            "expected invalid percentage {bad} to be rejected"
        );
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "invalid_prop_value")
        );
    }
    let malformed = source.replace(":width 50%", ":width 50.5.5%");
    assert!(
        parse_app(&malformed).is_err(),
        "malformed percentage should fail parsing"
    );
    let padding = source.replace(":width 50%", ":padding 50%");
    assert!(
        !verify_source(&padding).valid,
        "percent padding must be rejected"
    );
    let font_size = source.replace(":height 33.5%", ":size 50%");
    assert!(
        !verify_source(&font_size).valid,
        "percent size must be rejected"
    );
    let text_size = r##"(app PercentSizeText
  (screen Home
    (view
      (vstack :id "root" (text :id "label" :value "Hi" :size 50%)))))
"##;
    assert!(
        verify_source(text_size)
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value"),
        "percent text size must be rejected"
    );
    let bad_style = source.replace(":width 50% :height 25%", ":width 150%");
    assert!(
        verify_source(&bad_style)
            .diagnostics
            .iter()
            .any(|d| d.code == "invalid_style_value")
    );
}

#[test]
fn all_examples_roundtrip_through_structured_document_and_printer() {
    use refinel_core::document::DocumentSpec;
    use refinel_core::printer::render_document;
    use std::path::PathBuf;

    let examples_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("examples");
    let mut rfl_files: Vec<PathBuf> = std::fs::read_dir(&examples_dir)
        .expect("read examples dir")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension().and_then(|ext| ext.to_str()) == Some("rfl")).then_some(path)
        })
        .collect();
    rfl_files.sort();
    assert!(!rfl_files.is_empty(), "expected at least one example .rfl");

    for path in rfl_files {
        let source = std::fs::read_to_string(&path).expect("read example");
        let app = refinel_core::resolve_app_from_path(&source, &path)
            .map(|resolved| resolved.app)
            .unwrap_or_else(|err| panic!("failed to parse {}: {err:?}", path.display()));
        let doc = DocumentSpec::from_app(&app);
        let json_val = serde_json::to_value(&doc).expect("serialize DocumentSpec");
        let decoded: DocumentSpec = serde_json::from_value(json_val).unwrap_or_else(|err| {
            panic!(
                "failed to decode DocumentSpec for {}: {err}",
                path.display()
            )
        });
        assert_eq!(
            decoded,
            doc,
            "JSON roundtrip mismatch for {}",
            path.display()
        );

        let printed = render_document(&decoded).unwrap_or_else(|err| {
            panic!(
                "failed to render DocumentSpec for {}: {err}",
                path.display()
            )
        });
        let report = verify_source(&printed);
        assert!(
            report.valid,
            "rendered {} failed verification:\n{printed}\nerrors: {:?}",
            path.display(),
            report.diagnostics
        );
        let reparsed = parse_app(&printed).expect("reparse rendered example");
        assert_eq!(
            DocumentSpec::from_app(&reparsed),
            doc,
            "DocumentSpec roundtrip mismatch for {}:\n{printed}",
            path.display()
        );
    }
}

#[test]
fn rename_node_updates_animation_references_and_remove_node_clears_dangling_triggers() {
    use refinel_core::{RemoveTarget, RenameTarget};

    let source = r##"
(app AnimRenameApp
  (screen Home
    (state memo :string "")
    (state flag :bool false)
    (action trigger []
      (if flag
        (do (animate "hero_card")
            (set! flag false))
        (animate "hero_card")))
    (view
      (vstack :id "root"
        (box :id "hero_card" :animate :pulse :animate-on :tap/press_btn
          (text :id "card_label" :value "Hi" :animate :fade-in :animate-on :submit/memo_input))
        (button :id "press_btn" :label "Press" :on-tap (call trigger))
        (text-field :id "memo_input" :bind memo)))))
"##;

    let (updated, _) = apply_and_verify(
        source,
        &[
            RewriteOp::Rename {
                target: RenameTarget::Node,
                from: Some("hero_card".to_string()),
                to: "summary_card".to_string(),
                screen_name: None,
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Node,
                from: Some("press_btn".to_string()),
                to: "confirm_btn".to_string(),
                screen_name: None,
                category: None,
            },
            RewriteOp::SetNodePropLiteral {
                node_id: "memo_input".to_string(),
                prop: "id".to_string(),
                value: LiteralValue::Str("note_field".to_string()),
            },
        ],
    )
    .expect("rename nodes with animation refs");

    assert!(
        updated.contains("(box :id \"summary_card\" :animate :pulse :animate-on :tap/confirm_btn")
    );
    assert!(updated.contains(":animate-on :submit/note_field"));
    assert!(updated.contains("(animate \"summary_card\")"));
    assert!(!updated.contains("hero_card"));
    assert!(!updated.contains("press_btn"));
    assert!(!updated.contains("memo_input"));

    // Duplicate ID is rejected.
    let dup_err = apply_and_verify(
        &updated,
        &[RewriteOp::Rename {
            target: RenameTarget::Node,
            from: Some("confirm_btn".to_string()),
            to: "summary_card".to_string(),
            screen_name: None,
            category: None,
        }],
    )
    .expect_err("duplicate node id must fail");
    assert!(dup_err.to_string().contains("already exists"));

    // IDs with '#' or '/' or whitespace are rejected.
    for bad in ["bad#1", "bad/id", "bad id", ":bad", ""] {
        assert!(
            apply_and_verify(
                &updated,
                &[RewriteOp::Rename {
                    target: RenameTarget::Node,
                    from: Some("confirm_btn".to_string()),
                    to: bad.to_string(),
                    screen_name: None,
                    category: None,
                }],
            )
            .is_err(),
            "expected invalid node id '{bad}' to fail"
        );
    }

    // Removing a trigger source button automatically clears dangling :animate-on on surviving nodes.
    let (after_remove, _) = apply_and_verify(
        &updated,
        &[RewriteOp::Remove {
            target: RemoveTarget::Node,
            name: "confirm_btn".to_string(),
            screen_name: None,
            category: None,
            shared: false,
        }],
    )
    .expect("remove node clears dangling animate-on");
    assert!(!after_remove.contains("confirm_btn"));
    assert!(!after_remove.contains(":animate-on :tap/"));
    assert!(after_remove.contains(":animate-on :submit/note_field"));
}

#[test]
fn unified_rename_updates_styles_tokens_states_actions_functions_records_and_enums() {
    use refinel_core::RenameTarget;

    let source = r##"
(app FullRenameApp
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (space :gap-md 16))
  (styles
    (style :card :padding :space/gap-md :bg :color/accent))
  (record Item (id :int) (title :string))
  (enum Status Open (Closed :string))
  (fn format-item [it Item] :string (. it title))
  (screen Home
    (state items (list Item) [(Item :id 1 :title "First")])
    (state status Status Status/Open)
    (state draft :string "")
    (fn count-items [xs (list Item)] :int (len xs))
    (action save [items :string]
      (do
        (set! draft items)
        (set! status (Status/Closed "done"))))
    (action tick-step []
      (match status
        (case Status/Open (set! status (Status/Closed draft)))
        (case (Status/Closed msg) (set! draft msg))))
    (on-tick :every 100 (call tick-step))
    (view
      (vstack :id "root" :gap :space/gap-md
        (box :id "panel" :style :style/card
          (text :id "heading" :value (str (count-items items) " " (format-item (Item :id 2 :title draft))) :color :color/accent))
        (text-field :id "input" :bind draft :on-submit (call save "ok"))
        (button :id "go_btn" :label "Go" :on-tap (call save "hi"))))))
"##;

    let (updated, _) = apply_and_verify(
        source,
        &[
            RewriteOp::Rename {
                target: RenameTarget::Token,
                from: Some(":color/accent".to_string()),
                to: "brand".to_string(),
                screen_name: None,
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Token,
                from: Some("gap-md".to_string()),
                to: "gutter".to_string(),
                screen_name: None,
                category: Some(TokenCategory::Space),
            },
            RewriteOp::Rename {
                target: RenameTarget::Style,
                from: Some("card".to_string()),
                to: "surface-card".to_string(),
                screen_name: None,
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Record,
                from: Some("Item".to_string()),
                to: "TaskItem".to_string(),
                screen_name: None,
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Enum,
                from: Some("Status".to_string()),
                to: "TaskState".to_string(),
                screen_name: None,
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Function,
                from: Some("format-item".to_string()),
                to: "render-task".to_string(),
                screen_name: None,
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Function,
                from: Some("count-items".to_string()),
                to: "task-total".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::State,
                from: Some("items".to_string()),
                to: "tasks".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::State,
                from: Some("draft".to_string()),
                to: "note".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Action,
                from: Some("save".to_string()),
                to: "commit".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Action,
                from: Some("tick-step".to_string()),
                to: "advance".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
        ],
    )
    .expect("unified rename across all targets");

    assert!(updated.contains("(color :brand"));
    assert!(updated.contains("(space :gutter 16)"));
    assert!(updated.contains("(style :surface-card :padding :space/gutter :bg :color/brand)"));
    assert!(updated.contains(":style :style/surface-card"));
    assert!(updated.contains("(record TaskItem"));
    assert!(updated.contains("(enum TaskState"));
    assert!(updated.contains("TaskState/Open"));
    assert!(updated.contains("(TaskState/Closed"));
    assert!(updated.contains("(fn render-task [it TaskItem]"));
    assert!(updated.contains("(fn task-total [xs (list TaskItem)]"));
    assert!(updated.contains("(state tasks (list TaskItem)"));
    assert!(updated.contains("(state note :string"));
    assert!(updated.contains(":bind note"));
    // Shadowed parameter `items` inside action `commit` must stay `items` while state `draft` became `note`.
    assert!(updated.contains("(action commit [items :string]"));
    assert!(updated.contains("(set! note items)"));
    assert!(updated.contains("(on-tick :every 100 (call advance))"));
    assert!(updated.contains(":on-tap (call commit \"hi\")"));
}

#[test]
fn runtime_reload_with_screen_preserves_state_and_emits_name_diffs() {
    use refinel_core::RenameTarget;

    let source = r##"
(app MultiApp
  (screen Home
    (state count :int 0)
    (view
      (vstack :id "home_root"
        (text :id "home_text" :value (str count)))))
  (screen Settings
    (state enabled :bool false)
    (view
      (vstack :id "settings_root"
        (text :id "settings_text" :value (if enabled "On" "Off"))))))
"##;

    let app = parse_app(source).expect("parse");
    let mut rt = Runtime::new(app).expect("runtime");
    rt.set_state("count", RuntimeValue::Int(7))
        .expect("set state");

    let (_, renamed_app) = apply_and_verify(
        source,
        &[
            RewriteOp::Rename {
                target: RenameTarget::App,
                from: None,
                to: "RenamedApp".to_string(),
                screen_name: None,
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Screen,
                from: Some("Home".to_string()),
                to: "Overview".to_string(),
                screen_name: None,
                category: None,
            },
        ],
    )
    .expect("rename app and screen");

    let diff = rt
        .reload_with_screen(renamed_app, Some("Overview"))
        .expect("reload");
    assert_eq!(diff.app_name.as_deref(), Some("RenamedApp"));
    assert_eq!(diff.screen.as_deref(), Some("Overview"));
    assert_eq!(rt.active_screen(), "Overview");
    assert_eq!(rt.state().get("count"), Some(&RuntimeValue::Int(7)));
}

#[test]
fn structured_tick_rewrites_and_invalid_prop_hints_work() {
    use refinel_core::document::{DocumentSpec, ExprSpec, TickSpec};

    let source = r##"(app GameDemo
  (screen Home
    (state running :bool true)
    (state x :int 0)
    (action step [] (set! x (+ x 1)))
    (view
      (zstack :id "stage" :width 320 :height 180 :clip true
        (box :id "player" :width 24 :height 24 :offset-x x :offset-y 0)))))
"##;
    let (with_tick, app) = apply_and_verify(
        source,
        &[RewriteOp::Upsert {
            spec: refinel_core::UpsertTarget::Tick {
                screen_name: Some("Home".to_string()),
                tick: TickSpec {
                    every_ms: Some(16.0),
                    once_ms: None,
                    when: Some(ExprSpec::Var("running".to_string())),
                    key: None,
                    action: "step".to_string(),
                    args: Vec::new(),
                },
            },
        }],
    )
    .expect("upsert tick");
    assert_eq!(app.screens[0].ticks.len(), 1);
    assert_eq!(app.screens[0].ticks[0].interval_ms, 16.0);
    assert_eq!(DocumentSpec::from_app(&app).screens[0].ticks.len(), 1);

    let (updated_tick, app) = apply_and_verify(
        &with_tick,
        &[RewriteOp::Upsert {
            spec: refinel_core::UpsertTarget::Tick {
                screen_name: Some("Home".to_string()),
                tick: TickSpec {
                    every_ms: None,
                    once_ms: Some(33.0),
                    when: None,
                    key: Some(ExprSpec::Var("x".to_string())),
                    action: "step".to_string(),
                    args: Vec::new(),
                },
            },
        }],
    )
    .expect("replace existing tick");
    assert_eq!(app.screens[0].ticks.len(), 1);
    assert_eq!(app.screens[0].ticks[0].mode, refinel_core::TickMode::Once);
    assert_eq!(app.screens[0].ticks[0].interval_ms, 33.0);
    assert!(app.screens[0].ticks[0].when.is_none());
    assert!(app.screens[0].ticks[0].key.is_some());

    let (_, app) = apply_and_verify(
        &updated_tick,
        &[RewriteOp::Remove {
            target: refinel_core::RemoveTarget::Tick,
            name: "step".to_string(),
            screen_name: Some("Home".to_string()),
            category: None,
            shared: false,
        }],
    )
    .expect("remove tick");
    assert!(app.screens[0].ticks.is_empty());

    // Invalid animation prop error lists allowed properties and points to on-tick.
    let bad = r##"(app BadAnim
  (screen Home
    (view
      (box :id "dino" :animate-end "done"))))
"##;
    let report = verify_source(bad);
    assert!(!report.valid);
    let msg = &report.diagnostics[0].message;
    assert!(msg.contains("on-tick"), "expected on-tick hint: {msg}");
    assert!(
        msg.contains("offset-x"),
        "expected allowed props in error: {msg}"
    );
}

#[test]
fn language_schema_reference_covers_all_view_kinds_and_topics() {
    use refinel_core::ast::ViewKind;
    use refinel_core::schema::{
        LANGUAGE_REFERENCE_TOPICS, language_reference_json, prompt_language_summary,
    };

    for topic in LANGUAGE_REFERENCE_TOPICS {
        let value = language_reference_json(Some(topic))
            .unwrap_or_else(|err| panic!("topic '{topic}' failed: {err}"));
        assert_eq!(value["topic"], json!(topic));
    }

    let all = language_reference_json(None).expect("all reference");
    let views = all["views"].as_array().expect("views array");
    for kind in ViewKind::ALL {
        assert!(
            views.iter().any(|v| v["kind"] == json!(kind.as_str())),
            "missing view kind '{}' in language reference",
            kind.as_str()
        );
    }

    let summary = prompt_language_summary();
    assert!(summary.contains("zstack"));
    assert!(summary.contains("ticks"));
    assert!(summary.contains("get_language_reference"));

    assert!(
        all["components"]["separation_guideline"]
            .as_str()
            .is_some_and(|s| s.contains("upsert_component") && s.contains("moderate"))
    );
    assert!(
        all["screen"]["separation_guideline"]
            .as_str()
            .is_some_and(|s| s.contains("2-4") && s.contains("moderate"))
    );

    let std_ids = all["screen"]["component_states"]["standard_ids"]
        .as_array()
        .expect("standard component state ids");
    assert!(std_ids.contains(&json!("selected")));
    assert!(std_ids.contains(&json!("disabled")));
    assert!(std_ids.contains(&json!("loading")));
    assert!(std_ids.contains(&json!("completed")));

    let mut seen_ids = std::collections::HashSet::new();
    for spec in refinel_core::schema::STANDARD_NODE_STATES {
        assert!(spec.id.is_ascii() && !spec.id.is_empty());
        assert!(
            seen_ids.insert(spec.id),
            "duplicate standard state id: {}",
            spec.id
        );
        assert!(!spec.label_ja.is_empty());
        assert!(!spec.label_en.is_empty());
        assert_eq!(
            refinel_core::schema::localize_node_state_label(
                spec.id,
                refinel_core::schema::UiLocale::Ja
            ),
            spec.label_ja
        );
        assert_eq!(
            refinel_core::schema::localize_node_state_label(
                spec.id,
                refinel_core::schema::UiLocale::En
            ),
            spec.label_en
        );
    }
}

#[test]
fn imported_components_expand_params_defaults_slots_and_nested_components() {
    use refinel_core::resolve_app;
    use std::collections::HashMap;

    let main_source = r##"(app ComponentApp
  (import "components/card.rfl")
  (tokens
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8)
    (space :md 16))
  (screen Home
    (state count :int 1)
    (action increment [] (set! count (+ count 1)))
    (view
      (vstack :id "root"
        (StatCard :id "stats" :title "Count" :value (str count)
                  :on-press (call increment) :accent :color/primary
          (text :id "note" :value "Hello"))))))
"##;
    let badge_source = r##"(component Badge
  (params
    (label :string)
    (tone :color :color/primary))
  (view
    (box :id "pill" :padding :space/sm :bg tone
      (text :id "label" :value label :color :color/text))))
"##;
    let card_source = r##"(import "./badge.rfl")

(component StatCard
  (params
    (title :string)
    (value :string)
    (on-press :action)
    (accent :color :color/primary))
  (view
    (vstack :id "card" :gap :space/sm :padding :space/md :bg :color/surface
      (Badge :id "badge" :label title :tone accent)
      (text :id "value" :value value :color :color/text)
      (button :id "button" :label "Add" :color :color/text
              :on-tap (call on-press))
      (slot))))
"##;
    let files: HashMap<&str, &str> = HashMap::from([
        ("components/card.rfl", card_source),
        ("components/badge.rfl", badge_source),
    ]);
    let resolved = resolve_app(main_source, Some("app.rfl"), |path| {
        files
            .get(path)
            .map(|source| source.to_string())
            .ok_or_else(|| format!("missing {path}"))
    })
    .expect("resolve components");
    let report = resolved.verify(None);
    assert!(
        report.valid,
        "expected valid, got: {:?}",
        report.diagnostics
    );
    assert_eq!(resolved.components.len(), 2);
    assert_eq!(resolved.imports, vec!["components/card.rfl"]);

    let root = &resolved.app.screens[0].view;
    assert_eq!(root.id.as_deref(), Some("root"));
    let card = root.find_by_id("stats").expect("stats root id");
    assert_eq!(card.kind, ViewKind::VStack);
    let badge = root.find_by_id("stats/badge").expect("nested badge root");
    assert_eq!(badge.kind, ViewKind::Box);
    let label = root
        .find_by_id("stats/badge/label")
        .expect("nested badge label");
    assert_eq!(
        label.prop("value").unwrap().value,
        PropValue::Literal(LiteralValue::Str("Count".to_string()))
    );
    let button = root.find_by_id("stats/button").unwrap();
    match &button.prop("on-tap").unwrap().value {
        PropValue::ActionCall { name, .. } => assert_eq!(name, "increment"),
        other => panic!("unexpected on-tap: {other:?}"),
    }
    assert!(root.find_by_id("note").is_some());
    assert!(root.find_by_id("stats/note").is_none());

    let runtime = Runtime::new(resolved.app.clone()).expect("runtime");
    let snapshot = runtime.snapshot();
    let count_text = snapshot
        .tree
        .find_by_id("stats/value")
        .expect("value text rendered");
    assert!(count_text.props.iter().any(|prop| prop.name == "value"
        && matches!(&prop.value, ResolvedPropValue::String { value } if value == "1")));
}

#[test]
fn component_resolution_reports_file_scoped_errors_and_rejects_invalid_graphs() {
    use refinel_core::resolve_app;
    use std::collections::HashMap;

    let main = r##"(app Bad
  (import "components/card.rfl")
  (screen Home
    (view
      (vstack :id "root"
        (Card :id "card" :title "Hi" :tone :color/primary)))))
"##;
    let card = "(component Card\n  (params (title :string) (tone :color))\n  (view\n    (box :id \"box\"\n      (text :id \"title\" :value (str title) :color :nope/token))))\n";
    let files = HashMap::from([("components/card.rfl", card)]);
    let resolved = resolve_app(main, Some("app.rfl"), |path| {
        files
            .get(path)
            .map(|source| source.to_string())
            .ok_or_else(|| "missing".to_string())
    })
    .expect("component graph loads");
    let report = resolved.verify(None);
    assert!(!report.valid);
    let diag = report
        .diagnostics
        .iter()
        .find(|diag| diag.file.as_deref() == Some("components/card.rfl"))
        .expect("diagnostic points at component file");
    assert_eq!(diag.line, 5);
    assert!(diag.line_text.contains(":nope/token"));

    let missing_prop = r##"(app MissingProp
  (import "components/card.rfl")
  (screen Home
    (view (vstack :id "root" (Card :id "card")))))
"##;
    let card = "(component Card\n  (params (title :string))\n  (view (text :id \"title\" :value title)))\n";
    let files = HashMap::from([("components/card.rfl", card)]);
    let report = resolve_app(missing_prop, Some("app.rfl"), |path| {
        files
            .get(path)
            .map(|source| source.to_string())
            .ok_or_else(|| "missing".to_string())
    })
    .expect_err("missing required prop must fail");
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.message.contains("missing argument"))
    );

    let cyclic = r##"(app Cyclic
  (import "components/a.rfl")
  (screen Home (view (box :id "root"))))
"##;
    let files = HashMap::from([
        (
            "components/a.rfl",
            "(import \"./b.rfl\")\n(component A (view (box :id \"a\")))\n",
        ),
        (
            "components/b.rfl",
            "(import \"./a.rfl\")\n(component B (view (box :id \"b\")))\n",
        ),
    ]);
    let report = resolve_app(cyclic, Some("app.rfl"), |path| {
        files
            .get(path)
            .map(|source| source.to_string())
            .ok_or_else(|| "missing".to_string())
    })
    .expect_err("import cycle must fail");
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "circular_import")
    );

    let self_recursive = r##"(app Recursive
  (import "components/node.rfl")
  (screen Home
    (view (vstack :id "root" (Node :id "node")))))
"##;
    let files = HashMap::from([(
        "components/node.rfl",
        "(component Node\n  (view (vstack :id \"node\" (Node :id \"child\"))))\n",
    )]);
    let report = resolve_app(self_recursive, Some("app.rfl"), |path| {
        files
            .get(path)
            .map(|source| source.to_string())
            .ok_or_else(|| "missing".to_string())
    })
    .expect_err("recursive component must fail");
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.message.contains("cannot contain itself"))
    );
}

#[test]
fn component_source_editing_and_import_rewrites_roundtrip() {
    use refinel_core::ast::ValueType;
    use refinel_core::document::{
        ComponentParamSpec, ComponentSpec, ExprSpec, NodeSpec, PropValueSpec,
    };
    use refinel_core::{ComponentParamKind, remove_component_source, upsert_component_source};

    let mut props = BTreeMap::new();
    props.insert(
        "value".to_string(),
        PropValueSpec::Expr(ExprSpec::Var("label".to_string())),
    );
    let component = ComponentSpec {
        name: "Chip".to_string(),
        file: String::new(),
        params: vec![
            ComponentParamSpec {
                name: "label".to_string(),
                kind: ComponentParamKind::Value(ValueType::String),
                default: None,
            },
            ComponentParamSpec {
                name: "tone".to_string(),
                kind: ComponentParamKind::Color,
                default: Some(PropValueSpec::TokenRef {
                    category: TokenCategory::Color,
                    name: "primary".to_string(),
                }),
            },
        ],
        view: NodeSpec {
            id: Some("chip".to_string()),
            kind: "box".to_string(),
            props: BTreeMap::from([(
                "bg".to_string(),
                PropValueSpec::Expr(ExprSpec::Var("tone".to_string())),
            )]),
            states: Vec::new(),
            condition: None,
            for_loop: None,
            children: vec![
                NodeSpec {
                    id: Some("label".to_string()),
                    kind: "text".to_string(),
                    props,
                    states: Vec::new(),
                    condition: None,
                    for_loop: None,
                    children: Vec::new(),
                },
                NodeSpec {
                    id: None,
                    kind: "slot".to_string(),
                    props: BTreeMap::new(),
                    states: Vec::new(),
                    condition: None,
                    for_loop: None,
                    children: Vec::new(),
                },
            ],
        },
    };
    let source = upsert_component_source("", &component).expect("create component source");
    assert!(source.contains("(component Chip"));
    assert!(source.contains("(label :string)"));
    assert!(source.contains("(tone :color :color/primary)"));
    assert!(source.contains("(slot)"));
    let files = std::collections::HashMap::from([("components/chip.rfl", source.as_str())]);
    let resolved = refinel_core::resolve_app(
        "(app Demo\n  (tokens (color :surface :light \"#FFFFFF\" :dark \"#1E293B\") (color :primary :light \"#2563EB\" :dark \"#60A5FA\") (color :text :light \"#0F172A\" :dark \"#F8FAFC\"))\n  (import \"components/chip.rfl\")\n  (screen Home (view (vstack :id \"root\" (Chip :id \"c\" :label \"Hi\")))))\n",
        Some("app.rfl"),
        |path| {
            files
                .get(path)
                .map(|source| source.to_string())
                .ok_or_else(|| "missing".to_string())
        },
    );
    assert!(resolved.is_ok());

    let updated = upsert_component_source(
        &source,
        &ComponentSpec {
            name: "Other".to_string(),
            file: String::new(),
            params: Vec::new(),
            view: NodeSpec {
                id: None,
                kind: "box".to_string(),
                props: BTreeMap::new(),
                states: Vec::new(),
                condition: None,
                for_loop: None,
                children: Vec::new(),
            },
        },
    )
    .expect("append second component");
    assert!(updated.contains("(component Chip"));
    assert!(updated.contains("(component Other"));
    let removed = remove_component_source(&updated, "Other")
        .expect("remove one component")
        .expect("file retains Chip");
    assert!(!removed.contains("(component Other"));
    assert!(removed.contains("(component Chip"));
    assert!(
        remove_component_source(&removed, "Chip")
            .expect("remove last component")
            .is_none()
    );

    let app = r##"(app Imports
  (screen Home (view (box :id "root"))))
"##;
    let with_import = apply_rewrites(
        app,
        &[RewriteOp::AddImport {
            path: "./components/chip.rfl".to_string(),
        }],
    )
    .expect("add import");
    assert!(with_import.contains("(import \"components/chip.rfl\")"));
    let again = apply_rewrites(
        &with_import,
        &[RewriteOp::AddImport {
            path: "components/chip.rfl".to_string(),
        }],
    )
    .expect("idempotent import");
    assert_eq!(again, with_import);
    let without = apply_rewrites(
        &with_import,
        &[RewriteOp::RemoveImport {
            path: "components/chip.rfl".to_string(),
        }],
    )
    .expect("remove import");
    assert!(!without.contains("components/chip.rfl"));
    assert!(parse_app(&without).is_ok());
}

#[test]
fn project_rewrite_routes_component_definition_and_call_site_edits() {
    use refinel_core::{apply_rewrite_to_project, resolve_app};
    use std::collections::BTreeMap;

    let main_source = r##"(app Edit
  (import "components/pill.rfl")
  (tokens
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (space :sm 8)
    (space :md 16))
  (screen Home
    (view
      (vstack :id "home"
        (Pill :id "p" :label "Hello")))))
"##;
    let component_source = r##"(component Pill
  (params (label :string))
  (view
    (vstack :id "root" :gap :space/sm :padding :space/md
      (text :id "title" :value label :size 16 :color :color/text)
      (text :id "fixed" :value "Fixed" :size 12 :color :color/text))))
"##;
    let component_files = BTreeMap::from([(
        "components/pill.rfl".to_string(),
        component_source.to_string(),
    )]);
    let resolve_with = |main: &str, files: &BTreeMap<String, String>| {
        resolve_app(main, Some("app.rfl"), |path| {
            files
                .get(path)
                .cloned()
                .ok_or_else(|| "missing".to_string())
        })
        .expect("resolve")
    };

    let resolved = resolve_with(main_source, &component_files);
    let result = apply_rewrite_to_project(
        &resolved,
        main_source,
        &component_files,
        &RewriteOp::SetNodePropLiteral {
            node_id: "p/fixed".to_string(),
            prop: "size".to_string(),
            value: LiteralValue::Int(18),
        },
    )
    .expect("edit definition prop");
    assert_eq!(result.main_source, main_source);
    assert!(
        result.component_files["components/pill.rfl"].contains(":size 18"),
        "{:?}",
        result.component_files
    );

    let resolved = resolve_with(&result.main_source, &result.component_files);
    let result = apply_rewrite_to_project(
        &resolved,
        &result.main_source,
        &result.component_files,
        &RewriteOp::SetNodePropLiteral {
            node_id: "p/title".to_string(),
            prop: "value".to_string(),
            value: LiteralValue::Str("Updated".to_string()),
        },
    )
    .expect("edit argument-derived prop");
    assert!(
        result.main_source.contains(":label \"Updated\""),
        "{}",
        result.main_source
    );
    assert!(
        result.component_files["components/pill.rfl"].contains(":value label"),
        "{:?}",
        result.component_files
    );

    let resolved = resolve_with(&result.main_source, &result.component_files);
    let result = apply_rewrite_to_project(
        &resolved,
        &result.main_source,
        &result.component_files,
        &RewriteOp::RemoveNodeProp {
            node_id: "p/fixed".to_string(),
            prop: "size".to_string(),
        },
    )
    .expect("remove definition prop");
    assert!(!result.component_files["components/pill.rfl"].contains(":size 18"));
    let resolved = resolve_with(&result.main_source, &result.component_files);
    assert!(resolved.verify(None).valid);
    assert!(component_files.contains_key("components/pill.rfl"));
}

#[test]
fn runtime_snapshot_groups_shared_component_definition_props_for_live_preview() {
    let source = r##"(app ComponentLinks
  (tokens
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8))
  (component Card [title :string]
    (view
      (vstack :id "root" :gap :space/sm
        (text :id "value" :value "Fixed" :size 12 :color :color/text)
        (text :id "title" :value title :size 14 :color :color/text)
        (slot))))
  (screen Home
    (view
      (vstack :id "home"
        (Card :id "a" :title "A" (text :id "a_note" :value "Note A"))
        (Card :id "b" :title "B" (text :id "b_note" :value "Note B"))))))
"##;
    let app = parse_app(source).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snapshot = runtime.snapshot();
    let links = &snapshot.component_prop_links;
    let a_value = links.get("a/value").expect("a/value component prop links");
    let b_value = links.get("b/value").expect("b/value component prop links");
    assert_eq!(a_value.get("size"), b_value.get("size"));
    assert!(a_value.get("size").is_some());
    // Fixed definition props are shared, while call-site argument-derived props
    // and slot children are instance-specific.
    assert_eq!(
        links
            .get("a/title")
            .and_then(|p| p.get("value"))
            .map(String::as_str),
        Some("")
    );
    assert_eq!(
        links
            .get("b/title")
            .and_then(|p| p.get("value"))
            .map(String::as_str),
        Some("")
    );
    assert!(!links.contains_key("a_note"));
    assert!(!links.contains_key("b_note"));
    assert!(!links.contains_key("home"));
    // Missing props inserted on a component template are shared across instances.
    let a_insert = links
        .get("a/value")
        .and_then(|p| p.get("*"))
        .expect("missing-prop insertion link");
    let b_insert = links
        .get("b/value")
        .and_then(|p| p.get("*"))
        .expect("missing-prop insertion link");
    assert_eq!(a_insert, b_insert);
}

#[tokio::test]
async fn japanese_component_state_names_parse_verify_rewrite_and_lower() {
    let source = r##"
(app LitBadgeApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :amber :light "#F59E0B" :dark "#FBBF24")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (state lit :bool false)
    (action toggle [] (set! lit (not lit)))
    (view
      (vstack :id "root" :bg :color/bg
        (button :id "badge" :label "バッジ" :bg :color/surface :color :color/text :on-tap (call toggle)
          (when :点灯 lit
            :bg :color/amber
            :color :color/on-accent))))))
"##;
    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let updated = apply_rewrites(
        source,
        &[RewriteOp::SetNodeStatePropLiteral {
            node_id: "badge".to_string(),
            state_name: "点灯".to_string(),
            prop: "radius".to_string(),
            value: LiteralValue::Int(20),
        }],
    )
    .expect("rewrite japanese state prop");
    assert!(updated.contains("(when :点灯 lit"));
    assert!(updated.contains(":radius 20"));

    let app = parse_app(&updated).expect("re-parse updated");
    let mut rt = Runtime::new(app.clone()).expect("runtime");
    let host = MockCapabilityHost::new();
    rt.dispatch_action("toggle", &[], &host)
        .await
        .expect("toggle");
    let snap = rt.snapshot();
    let badge = snap.tree.find_by_id("badge").expect("badge");
    assert_eq!(badge.states[0].name, "点灯");
    assert!(badge.states[0].active);

    let lowered = app.prepare_for_compile();
    assert!(refinel_core::verify::verify_app(&updated, &lowered).valid);
}

#[test]
fn project_rewrite_edits_component_state_in_imported_component_file() {
    use refinel_core::{apply_rewrite_to_project, resolve_app};
    use std::collections::BTreeMap;

    let main_src = r##"(app ChipDemo
  (tokens
    (color :bg :light "#0F0F0F" :dark "#0F0F0F")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (radius :pill 999))
  (import "components/chip.rfl")
  (screen Home
    (state selected :int 0)
    (action pick [idx :int] (set! selected idx))
    (view
      (hstack :id "bar" :bg :color/bg
        (Chip :id "chip_all" :label "すべて" :tap (call pick 0) :active (= selected 0))
        (Chip :id "chip_music" :label "音楽" :tap (call pick 1) :active (= selected 1))))))
"##;
    let chip_src = r##"(component Chip
  (params
    (label :string)
    (tap :action)
    (active :bool false))
  (view
    (button :id "chip_btn" :bg "#272727" :color "#F1F1F1" :label label :on-tap (call tap) :padding 9 :radius :radius/pill :size 13 :weight :medium
      (when :選択中 active :bg "#F1F1F1" :color "#1A1A1A" :weight :bold))))
"##;

    let mut files = BTreeMap::from([("components/chip.rfl".to_string(), chip_src.to_string())]);
    let resolve = |main: &str, fs: &BTreeMap<String, String>| {
        resolve_app(main, Some("app.rfl"), |p| {
            fs.get(p).cloned().ok_or_else(|| format!("missing {p}"))
        })
        .expect("resolve")
    };

    // 1. Update existing prop inside imported component's :選択中 state
    let resolved = resolve(main_src, &files);
    let res = apply_rewrite_to_project(
        &resolved,
        main_src,
        &files,
        &RewriteOp::SetNodeStatePropLiteral {
            node_id: "chip_all".to_string(),
            state_name: "選択中".to_string(),
            prop: "bg".to_string(),
            value: LiteralValue::Str("#2563EB".to_string()),
        },
    )
    .expect("rewrite existing state prop");
    assert_eq!(res.main_source, main_src);
    assert!(res.component_files["components/chip.rfl"].contains(":bg \"#2563EB\""));
    files = res.component_files;

    // 2. Insert new prop into imported component's :選択中 state
    let resolved = resolve(main_src, &files);
    let res = apply_rewrite_to_project(
        &resolved,
        main_src,
        &files,
        &RewriteOp::SetNodeStatePropLiteral {
            node_id: "chip_all".to_string(),
            state_name: "選択中".to_string(),
            prop: "padding".to_string(),
            value: LiteralValue::Int(14),
        },
    )
    .expect("insert new state prop");
    assert!(res.component_files["components/chip.rfl"].contains(":padding 14"));
    files = res.component_files;

    // 3. Remove prop from imported component's :選択中 state
    let resolved = resolve(main_src, &files);
    let res = apply_rewrite_to_project(
        &resolved,
        main_src,
        &files,
        &RewriteOp::RemoveNodeStateProp {
            node_id: "chip_all".to_string(),
            state_name: "選択中".to_string(),
            prop: "padding".to_string(),
        },
    )
    .expect("remove state prop");
    assert!(!res.component_files["components/chip.rfl"].contains(":padding 14"));
    files = res.component_files;

    // 4. Re-resolve & verify succeeds cleanly
    let final_resolved = resolve(main_src, &files);
    assert!(refinel_core::verify::verify_app(main_src, &final_resolved.app).valid);
}

#[tokio::test]
async fn navigation_shared_state_and_typed_screen_params_end_to_end() {
    let source = r##"
(app NotesApp
  (state total-edits :int 0)
  (state accent-label :string "Home")

  (screen Home
    (state draft :string "draft-1")

    (action open-detail [note-id :int]
      (do
        (set! total-edits (+ total-edits 1))
        (navigate Detail note-id draft)))

    (action replace-settings []
      (replace Settings))

    (view
      (vstack :id "root"
        (text :id "header" :value (str accent-label ":" total-edits ":" draft))
        (button :id "open_btn" :label "Open" :on-tap (call open-detail 42))
        (button :id "settings_btn" :label "Settings" :on-tap (call replace-settings)))))

  (screen Detail [note-id :int initial-title :string]
    (state local-title :string initial-title)

    (action save-and-back []
      (do
        (set! total-edits (+ total-edits 10))
        (set! accent-label local-title)
        (back)))

    (view
      (vstack :id "root"
        (text :id "header" :value (str "Detail #" note-id " " local-title " (" total-edits ")"))
        (button :id "back_btn" :label "Back" :on-tap (call save-and-back)))))

  (screen Settings
    (action go-home []
      (replace Home))

    (view
      (vstack :id "root"
        (text :id "header" :value (str "Settings " total-edits))
        (button :id "home_btn" :label "Home" :on-tap (call go-home))))))
"##;

    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(source).expect("parse multi-screen app");
    let mut rt = Runtime::new(app).expect("init runtime");
    let host = MockCapabilityHost::new();

    assert_eq!(rt.active_screen(), "Home");
    assert!(!rt.can_go_back());
    assert_eq!(rt.screens(), vec!["Home", "Detail", "Settings"]);

    // Navigate Home -> Detail with typed params; shared state updates and local state is preserved on stack.
    let diff = rt
        .dispatch_action("open-detail", &[RuntimeValue::Int(42)], &host)
        .await
        .expect("navigate to Detail");
    assert_eq!(diff.screen.as_deref(), Some("Detail"));
    assert_eq!(diff.can_go_back, Some(true));
    assert!(diff.replace_state);
    assert!(diff.full_tree.is_some());
    assert_eq!(rt.active_screen(), "Detail");
    assert_eq!(
        rt.shared_state().get("total-edits"),
        Some(&RuntimeValue::Int(1))
    );
    assert_eq!(
        rt.state().get("local-title"),
        Some(&RuntimeValue::Str("draft-1".to_string()))
    );

    // Update Detail local state, then save and go back.
    rt.set_state("local-title", RuntimeValue::Str("Updated".to_string()))
        .expect("set local-title");
    let back_diff = rt
        .dispatch_action("save-and-back", &[], &host)
        .await
        .expect("back to Home");
    assert_eq!(back_diff.screen.as_deref(), Some("Home"));
    assert_eq!(back_diff.can_go_back, Some(false));
    assert_eq!(rt.active_screen(), "Home");
    // Shared state persisted from Detail, and Home's local draft was preserved on the stack.
    assert_eq!(
        rt.shared_state().get("total-edits"),
        Some(&RuntimeValue::Int(11))
    );
    assert_eq!(
        rt.shared_state().get("accent-label"),
        Some(&RuntimeValue::Str("Updated".to_string()))
    );
    assert_eq!(
        rt.state().get("draft"),
        Some(&RuntimeValue::Str("draft-1".to_string()))
    );

    // Replace Home -> Settings does not push onto the stack.
    let rep_diff = rt
        .dispatch_action("replace-settings", &[], &host)
        .await
        .expect("replace Settings");
    assert_eq!(rep_diff.screen.as_deref(), Some("Settings"));
    assert!(!rt.can_go_back());
    assert_eq!(
        rt.shared_state().get("total-edits"),
        Some(&RuntimeValue::Int(11))
    );

    // Direct screen switching to a previously visited parameterized screen restores the
    // remembered real parameter value while keeping shared state.
    let sel_diff = rt.select_screen("Detail").expect("select Detail");
    assert_eq!(sel_diff.screen.as_deref(), Some("Detail"));
    assert_eq!(rt.state().get("note-id"), Some(&RuntimeValue::Int(42)));
    assert_eq!(
        rt.shared_state().get("total-edits"),
        Some(&RuntimeValue::Int(11))
    );

    // An unvisited parameterized screen falls back cleanly to typed defaults.
    let mut fresh_rt = Runtime::new(parse_app(source).expect("parse")).expect("fresh runtime");
    fresh_rt
        .select_screen("Detail")
        .expect("select unvisited Detail");
    assert_eq!(fresh_rt.state().get("note-id"), Some(&RuntimeValue::Int(0)));

    // Screen-scoped node IDs: unscoped "header" is ambiguous across Home/Detail/Settings,
    // while "Detail::header" or passing default screen edits only Detail's node.
    let ambiguous = apply_rewrites(
        source,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "header".to_string(),
            prop: "size".to_string(),
            value: LiteralValue::Int(24),
        }],
    );
    assert!(matches!(
        ambiguous,
        Err(refinel_core::RewriteError::AmbiguousNodeId { .. })
    ));

    let scoped = apply_rewrites(
        source,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "Detail::header".to_string(),
            prop: "size".to_string(),
            value: LiteralValue::Int(24),
        }],
    )
    .expect("scoped rewrite");
    let reparsed = parse_app(&scoped).expect("reparse scoped");
    assert!(
        reparsed.screens[0]
            .view
            .find_by_id("header")
            .unwrap()
            .prop("size")
            .is_none()
    );
    assert!(
        reparsed.screens[1]
            .view
            .find_by_id("header")
            .unwrap()
            .prop("size")
            .is_some()
    );

    // App-level shared state upsert and remove via RewriteOp.
    let (with_shared, app2) = apply_and_verify(
        source,
        &[RewriteOp::Upsert {
            spec: refinel_core::UpsertTarget::State {
                screen_name: None,
                shared: true,
                state: refinel_core::document::StateSpec {
                    name: "theme-accent".to_string(),
                    ty: refinel_core::document::TypeSpec::String,
                    initial: refinel_core::document::ExprSpec::Str("blue".to_string()),
                },
            },
        }],
    )
    .expect("upsert shared state");
    assert!(app2.find_state("theme-accent").is_some());

    let (_, app3) = apply_and_verify(
        &with_shared,
        &[RewriteOp::Remove {
            target: refinel_core::RemoveTarget::State,
            name: "theme-accent".to_string(),
            screen_name: None,
            category: None,
            shared: true,
        }],
    )
    .expect("remove shared state");
    assert!(app3.find_state("theme-accent").is_none());
}

#[test]
fn verify_rejects_invalid_navigation_and_shared_state_conflicts() {
    // 1. Entry screen with params is rejected
    let entry_params = r##"
(app BadEntry
  (screen Home [id :int]
    (view (vstack :id "root" (text :id "t" :value (str id))))))
"##;
    let rep = verify_source(entry_params);
    assert!(!rep.valid);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "entry_screen_params")
    );

    // 2. Unknown target screen and wrong arg type/arity are rejected
    let bad_nav = r##"
(app BadNav
  (screen Home
    (action go [] (navigate Missing))
    (action go2 [] (navigate Detail "not-an-int"))
    (view (vstack :id "root" (text :id "t" :value "hi"))))
  (screen Detail [id :int]
    (action mutate [] (set! id 2))
    (view (vstack :id "root" (text :id "t" :value (str id))))))
"##;
    let rep = verify_source(bad_nav);
    assert!(!rep.valid);
    assert!(rep.diagnostics.iter().any(|d| d.code == "unknown_screen"));
    assert!(rep.diagnostics.iter().any(|d| d.code == "type_mismatch"));
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "immutable_screen_param")
    );

    // 3. Screen state colliding with shared state is rejected
    let dup = r##"
(app DupState
  (state count :int 0)
  (screen Home
    (state count :int 1)
    (view (vstack :id "root" (text :id "t" :value (str count))))))
"##;
    let rep = verify_source(dup);
    assert!(!rep.valid);
    assert!(rep.diagnostics.iter().any(|d| d.code == "duplicate_state"));
}

#[tokio::test]
async fn new_ui_components_and_assets_parse_verify_run_rewrite_and_roundtrip() {
    let source = r##"
(app FormShowcase
  (assets
    (image :hero "assets/hero.png")
    (image :avatar "assets/avatar.webp"))

  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F8FAFC" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :muted :light "#94A3B8" :dark "#64748B")
    (space :md 16)
    (radius :md 10))

  (screen Home
    (state enabled :bool true)
    (state agreed :bool false)
    (state volume :float 45.0)
    (state role :string "Designer")
    (state due :string "2026-12-23")
    (state bio :string "Hello\nRefinel")
    (state secret :string "s3cr3t")
    (state changed_count :int 0)

    (action mark-changed []
      (set! changed_count (+ changed_count 1)))

    (view
      (vstack :id "root" :gap :space/md :padding :space/md :bg :color/bg
        (image :id "hero_img" :src :asset/hero :alt "Hero banner" :fit :cover :width 320 :height 160 :radius :radius/md)
        (toggle :id "enable_toggle" :label "Notifications" :bind enabled :accent :color/accent :on-change (call mark-changed))
        (checkbox :id "agree_cb" :label "Accept terms" :bind agreed :accent :color/accent :on-change (call mark-changed))
        (slider :id "vol_slider" :bind volume :min 0 :max 100 :step 5 :accent :color/accent :on-change (call mark-changed))
        (select :id "role_select" :bind role :options ["Designer" "Engineer" "PM"] :placeholder "Select role" :on-change (call mark-changed))
        (date-picker :id "due_picker" :bind due :min "2026-01-01" :max "2026-12-31" :placeholder "Pick a date" :on-change (call mark-changed))
        (text-area :id "bio_area" :bind bio :placeholder "Write a bio" :rows 4 :bg :color/surface :radius :radius/md)
        (password-field :id "pass_input" :bind secret :placeholder "Password" :on-submit (call mark-changed) :bg :color/surface :radius :radius/md)
        (spinner :id "busy_spinner" :size 24 :color :color/accent)
        (divider :id "sep_line" :orientation :horizontal :thickness 1 :color :color/muted)))))
"##;

    let report = verify_source(source);
    assert!(
        report.valid,
        "expected valid app, diagnostics: {:?}",
        report.diagnostics
    );

    let app = parse_app(source).expect("parse app");
    assert_eq!(app.assets.len(), 2);
    assert_eq!(app.assets[0].name, "hero");
    assert_eq!(app.assets[0].path, "assets/hero.png");

    // Roundtrip through structured DocumentSpec and printer
    let doc = refinel_core::document::DocumentSpec::from_app(&app);
    assert_eq!(doc.assets.len(), 2);
    let printed = refinel_core::printer::render_document(&doc).expect("render document");
    let rep_printed = verify_source(&printed);
    assert!(
        rep_printed.valid,
        "printed document should verify cleanly: {:?}\n{}",
        rep_printed.diagnostics, printed
    );

    // Runtime evaluation and typed state bindings
    let mut rt = Runtime::new(app).expect("runtime init");
    let snap = rt.snapshot();
    assert_eq!(snap.tokens.assets.len(), 2);
    assert_eq!(snap.tokens.usage_counts.get(":asset/hero"), Some(&1));

    let hero = snap.tree.find_by_id("hero_img").expect("hero_img");
    assert!(hero.props.iter().any(|p| p.name == "src"
        && matches!(
            &p.value,
            ResolvedPropValue::Asset { name, path } if name == "hero" && path == "assets/hero.png"
        )));

    let sel = snap.tree.find_by_id("role_select").expect("role_select");
    assert!(sel.props.iter().any(|p| p.name == "options"
        && matches!(
            &p.value,
            ResolvedPropValue::StringList { values } if values == &vec!["Designer", "Engineer", "PM"]
        )));

    let toggle = snap
        .tree
        .find_by_id("enable_toggle")
        .expect("enable_toggle");
    assert!(toggle.props.iter().any(|p| p.name == "bind"
        && matches!(
            &p.value,
            ResolvedPropValue::StateBind { state_name, value } if state_name == "enabled" && value == "true"
        )));

    let diff = rt
        .set_state("enabled", RuntimeValue::Bool(false))
        .expect("set bool state");
    assert_eq!(
        diff.state_changes.get("enabled"),
        Some(&RuntimeValue::Bool(false))
    );

    let diff = rt
        .set_state("volume", RuntimeValue::Float(75.0))
        .expect("set float state");
    assert_eq!(
        diff.state_changes.get("volume"),
        Some(&RuntimeValue::Float(75.0))
    );

    // Asset rewrite ops: upsert, switch node src, remove unused asset
    let (after_upsert, app2) = apply_and_verify(
        source,
        &[
            RewriteOp::Upsert {
                spec: refinel_core::UpsertTarget::Asset {
                    name: "banner".to_string(),
                    path: "assets/banner.jpg".to_string(),
                },
            },
            RewriteOp::SetNodePropAsset {
                node_id: "hero_img".to_string(),
                prop: "src".to_string(),
                asset_ref: ":asset/banner".to_string(),
            },
            RewriteOp::Remove {
                target: refinel_core::RemoveTarget::Asset,
                name: "avatar".to_string(),
                screen_name: None,
                category: None,
                shared: false,
            },
        ],
    )
    .expect("asset rewrites");
    assert!(after_upsert.contains("(image :banner \"assets/banner.jpg\")"));
    assert!(after_upsert.contains(":src :asset/banner"));
    assert!(!after_upsert.contains(":avatar"));
    assert_eq!(app2.assets.len(), 2);

    // Negative checks: wrong bind types, unknown asset, bad date, slider min >= max
    let invalid_source = r#"
(app BadApp
  (assets
    (image :bad "../escape.png"))
  (screen Home
    (state flag :bool false)
    (state count :int 0)
    (state name :string "")
    (view
      (vstack :id "root"
        (image :id "img1" :src :asset/missing)
        (toggle :id "t1" :bind name)
        (slider :id "s1" :bind flag :min 100 :max 10)
        (date-picker :id "d1" :bind name :min "2026-02-30")))))
"#;
    let bad = verify_source(invalid_source);
    assert!(!bad.valid);
    let codes: Vec<&str> = bad.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"invalid_asset_path"), "codes: {codes:?}");
    assert!(codes.contains(&"unknown_asset_ref"), "codes: {codes:?}");
    assert!(codes.contains(&"type_mismatch"), "codes: {codes:?}");
    assert!(codes.contains(&"invalid_prop_value"), "codes: {codes:?}");
}

#[test]
fn platform_standard_layout_primitives_parse_verify_print_and_run() {
    use refinel_core::ast::ViewKind;
    use refinel_core::{AlignAnchor, MainAxisJustify, ScrollAxis};

    assert_eq!(
        AlignAnchor::default_for_kind(ViewKind::HStack),
        AlignAnchor::LEADING
    );
    assert_eq!(
        AlignAnchor::default_for_kind(ViewKind::VStack),
        AlignAnchor::TOP_LEADING
    );
    assert_eq!(
        MainAxisJustify::from_keyword(":space-between"),
        Some(MainAxisJustify::SpaceBetween)
    );
    assert_eq!(
        ScrollAxis::from_keyword(":horizontal"),
        Some(ScrollAxis::Horizontal)
    );

    let source = r##"
(app LayoutStdApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))
  (screen Home
    (state show-banner :bool false)
    (state taps :int 0)
    (action ping [] (set! taps (+ taps 1)))
    (action toggle-banner [] (set! show-banner (not show-banner)))
    (view
      (vstack :id "root" :bg :color/bg :padding-x :space/md :padding-y :space/sm :gap :space/sm
        (hstack :id "header" :width :fill :justify :space-between
          (text :id "title" :value "Home" :size 20 :weight :bold :color :color/text)
          (spacer :id "hdr_spacer")
          (button :id "custom_btn" :padding-x 14 :padding-y 8 :radius :radius/md :bg :color/surface :on-tap (call toggle-banner)
            (hstack :id "btn_inner" :gap :space/sm
              (text :id "btn_txt" :value "Toggle" :color :color/text))))
        (if :id "optional_banner" show-banner
          (box :id "banner" :padding-x 12 :padding-y 8 :bg :color/surface :radius :radius/md
            (text :id "banner_txt" :value "Visible" :color :color/text)))
        (vstack :id "clickable_card" :width :fill :padding 16 :bg :color/surface :radius :radius/md :on-tap (call ping)
          (text :id "tap_count" :value (str taps) :color :color/text))
        (hstack :id "tag_cloud" :width :fill :gap :space/sm :wrap true
          (text :id "tag1" :value "Alpha" :color :color/text)
          (text :id "tag2" :value "Beta" :color :color/text))
        (vstack :id "scroll_list" :width :fill :height 120 :scroll :vertical :gap :space/sm
          (text :id "row1" :value "Item 1" :color :color/text))))))
"##;

    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(source).expect("parse");
    let doc = refinel_core::document::DocumentSpec::from_app(&app);
    let printed = refinel_core::printer::render_screen_document(&doc.screens[0]).expect("print");
    assert!(printed.contains("(if :id \"optional_banner\" show-banner"));
    assert!(printed.contains("(spacer :id \"hdr_spacer\")"));

    let mut runtime = Runtime::new(app).expect("runtime");
    let if_node = runtime
        .tree()
        .find_by_id("optional_banner")
        .expect("if node");
    assert!(if_node.children.is_empty());

    let rt = tokio::runtime::Runtime::new().unwrap();
    let host = MockCapabilityHost::new();
    rt.block_on(runtime.dispatch_action("toggle-banner", &[], &host))
        .expect("toggle-banner");
    let if_node_on = runtime
        .tree()
        .find_by_id("optional_banner")
        .expect("if node");
    assert_eq!(if_node_on.children.len(), 1);
}

#[test]
fn appearance_and_interaction_features_parse_verify_roundtrip_and_evaluate() {
    let source = r##"
(app VisualShowcase
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :accent :light "#7C3AED" :dark "#A78BFA")
    (color :border :light "#CBD5E1" :dark "#334155")
    (space :md 16)
    (radius :lg 20))
  (styles
    (style :glass-card
      :backdrop-blur 16
      :radius-top :radius/lg
      :border-bottom 2
      :border-color :color/border))
  (screen Home
    (state query :string "")
    (view
      (vstack :id "root" :bg :color/bg :padding :space/md :gap 12
        (box :id "hero" :width :fill :padding 20 :radius 16
             :bg (linear-gradient 135 :color/primary (stop :color/accent 60%) "#EC4899")
          (vstack :id "glass" :style :style/glass-card :padding 14 :bg "#FFFFFF" :opacity 0.88
            (text :id "rotated_icon" :value "Star" :icon :icon/star :rotate 15 :scale 1.15 :color :color/text)
            (text :id "blurred_hint" :value "Soft" :blur 2 :opacity 50% :color :color/text)))
        (text :id "rich_copy" :size 16 :line-height 26 :letter-spacing 0.8 :max-lines 3 :color :color/text
          (span :id "s1" :value "Normal ")
          (span :id "s2" :value "Bold Accent" :weight :bold :color :color/primary :underline true)
          (span :id "s3" :value " Old" :strikethrough true))
        (box :id "sheet_header" :width :fill :padding 12 :bg :color/surface
             :radius-top-left 16 :radius-top-right 16 :radius-bottom 4
             :border-top 1 :border-bottom 3 :border-color :color/primary
          (text :id "sheet_title" :value "Top Rounded" :color :color/text))
        (box :id "hover_card" :width :fill :padding 14 :radius 12 :bg :color/surface
             :border 1 :border-color :color/border
          (when :hovered (hovered?)
            :bg :color/primary
            :scale 1.03)
          (when :pressed (pressed?)
            :opacity 0.85
            :scale 0.98)
          (text :id "hover_status" :color :color/text
                :value (if (hovered? "hover_card") "Hovered!" "Idle")))
        (text-field :id "search_input" :placeholder "Search..." :bind query
                    :bg :color/surface :color :color/text :radius 10
                    :border 1 :border-color :color/border
          (when :focused (focused?)
            :border 2
            :border-color :color/primary))))))
"##;

    let report = verify_source(source);
    assert!(
        report.valid,
        "expected valid source, diagnostics: {:?}",
        report.diagnostics
    );

    let app = parse_app(source).expect("parse");
    let doc = refinel_core::document::DocumentSpec::from_app(&app);
    let printed = refinel_core::printer::render_screen_document(&doc.screens[0]).expect("print");
    assert!(printed.contains("linear-gradient"));
    assert!(printed.contains("(hovered?)"));
    assert!(printed.contains("(hovered? \"hover_card\")"));
    assert!(printed.contains("(span :id \"s2\""));

    let mut runtime = Runtime::new(app).expect("runtime");

    // Check gradient resolved stops and token light/dark resolution
    let hero = runtime.find_rendered_node("hero").expect("hero");
    let bg = hero.props.iter().find(|p| p.name == "bg").expect("bg");
    match &bg.value {
        ResolvedPropValue::LinearGradient { angle, stops } => {
            assert!((angle - 135.0).abs() < 1e-6);
            assert_eq!(stops.len(), 3);
            assert_eq!(stops[0].light, "#2563EB");
            assert_eq!(stops[0].dark, "#60A5FA");
            assert!((stops[1].position - 0.6).abs() < 1e-6);
            assert_eq!(stops[2].light, "#EC4899");
        }
        other => panic!("expected LinearGradient, got {other:?}"),
    }

    // Check rich text spans preserved as children
    let rich = runtime.find_rendered_node("rich_copy").expect("rich_copy");
    assert_eq!(rich.children.len(), 3);
    assert_eq!(rich.children[1].kind, "span");

    // Check interaction tracking flags
    let hover_card = runtime
        .find_rendered_node("hover_card")
        .expect("hover_card");
    assert!(hover_card.tracks_hover);
    assert!(hover_card.tracks_press);
    assert!(!hover_card.tracks_focus);

    let search = runtime
        .find_rendered_node("search_input")
        .expect("search_input");
    assert!(search.tracks_focus);

    // Initially idle
    let status = runtime
        .find_rendered_node("hover_status")
        .expect("hover_status");
    assert_eq!(
        status
            .props
            .iter()
            .find(|p| p.name == "value")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::String {
            value: "Idle".to_string()
        })
    );

    // Hovering hover_card updates both hover_card (when :hovered) and cross-node hover_status
    let mut istate = refinel_core::InteractionState::default();
    istate.hovered.insert("hover_card".to_string());
    let diff = runtime
        .set_interaction_state(istate.clone())
        .expect("set_interaction_state");
    assert!(diff.is_some());
    let status_hovered = runtime
        .find_rendered_node("hover_status")
        .expect("hover_status");
    assert_eq!(
        status_hovered
            .props
            .iter()
            .find(|p| p.name == "value")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::String {
            value: "Hovered!".to_string()
        })
    );
    let card_hovered = runtime
        .find_rendered_node("hover_card")
        .expect("hover_card");
    assert_eq!(
        card_hovered
            .props
            .iter()
            .find(|p| p.name == "scale")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::Number { value: 1.03 })
    );

    // Focusing search_input activates border override
    istate.focused = Some("search_input".to_string());
    let _ = runtime.set_interaction_state(istate);
    let search_focused = runtime
        .find_rendered_node("search_input")
        .expect("search_input");
    assert_eq!(
        search_focused
            .props
            .iter()
            .find(|p| p.name == "border")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::Number { value: 2.0 })
    );
}

#[test]
fn appearance_and_interaction_verification_rejects_invalid_usage() {
    let invalid_cases = [
        (
            "opacity out of range",
            r##"(app Bad (screen Home (view (box :id "b" :opacity 1.5))))"##,
        ),
        (
            "negative scale",
            r##"(app Bad (screen Home (view (box :id "b" :scale -0.5))))"##,
        ),
        (
            "zero max-lines",
            r##"(app Bad (screen Home (view (text :id "t" :value "Hi" :max-lines 0))))"##,
        ),
        (
            "span outside text",
            r##"(app Bad (screen Home (view (vstack :id "v" (span :id "s" :value "Oops")))))"##,
        ),
        (
            "single stop gradient",
            r##"(app Bad (screen Home (view (box :id "b" :bg (linear-gradient 90 "#FFFFFF")))))"##,
        ),
        (
            "interaction query in action",
            r##"(app Bad (screen Home (state f :bool false) (action act [] (set! f (hovered?))) (view (box :id "b"))))"##,
        ),
        (
            "interaction query unknown target",
            r##"(app Bad (screen Home (view (text :id "t" :value (if (hovered? "ghost") "A" "B")))))"##,
        ),
    ];

    for (label, src) in invalid_cases {
        let report = verify_source(src);
        assert!(
            !report.valid,
            "expected '{label}' to fail verification, but it passed"
        );
    }
}

#[test]
fn gradient_token_metadata_style_value_rewrite_and_canonical_state_order() {
    use refinel_core::ast::{GradientColor, InteractionQueryKind};
    use refinel_core::document::{ExprSpec, GradientStopSpec, NodeStateSpec, PropValueSpec};
    use refinel_core::rewrite::{RewriteOp, apply_and_verify};
    use std::collections::BTreeMap;

    let src = r##"(app GradStyleOrder
  (tokens
    (color :start :light "#2563EB" :dark "#60A5FA")
    (color :end :light "#7C3AED" :dark "#A78BFA"))
  (styles
    (style :hero-card :padding 16))
  (screen Home
    (view
      (vstack :id "root"
        (box :id "card" :style :style/hero-card
             :bg (linear-gradient 135 :color/start (stop :color/end 80%))
          (button :id "cta" :label "Go"))))))
"##;
    let app = parse_app(src).expect("parse");
    let rt = Runtime::new(app).expect("runtime");
    let card = rt.find_rendered_node("card").expect("card");
    let bg = card.props.iter().find(|p| p.name == "bg").expect("bg");
    match &bg.value {
        ResolvedPropValue::LinearGradient { stops, .. } => {
            assert_eq!(stops[0].token.as_deref(), Some("start"));
            assert!(!stops[0].explicit_position);
            assert_eq!(stops[1].token.as_deref(), Some("end"));
            assert!(stops[1].explicit_position);
        }
        other => panic!("expected LinearGradient, got {other:?}"),
    }

    // SetStylePropValue writes a linear-gradient into a style definition and verifies cleanly.
    let (updated, _) = apply_and_verify(
        src,
        &[RewriteOp::SetStylePropValue {
            style_name: "hero-card".to_string(),
            prop: "bg".to_string(),
            value: PropValueSpec::LinearGradient {
                angle: 90.0,
                stops: vec![
                    GradientStopSpec {
                        color: GradientColor::Token {
                            name: "start".to_string(),
                            raw: ":color/start".to_string(),
                        },
                        position: None,
                    },
                    GradientStopSpec {
                        color: GradientColor::Token {
                            name: "end".to_string(),
                            raw: ":color/end".to_string(),
                        },
                        position: Some(1.0),
                    },
                ],
            },
        }],
    )
    .expect("style gradient rewrite");
    assert!(updated.contains("(linear-gradient 90 :color/start (stop :color/end 100%))"));

    // Adding pressed first then hovered inserts hovered BEFORE pressed for canonical specificity.
    let (with_pressed, _) = apply_and_verify(
        &updated,
        &[RewriteOp::UpsertNodeState {
            node_id: "cta".to_string(),
            state: NodeStateSpec {
                name: "pressed".to_string(),
                when: ExprSpec::InteractionQuery {
                    kind: InteractionQueryKind::Pressed,
                    target: None,
                },
                props: BTreeMap::new(),
            },
        }],
    )
    .expect("add pressed");
    let (with_both, _) = apply_and_verify(
        &with_pressed,
        &[RewriteOp::UpsertNodeState {
            node_id: "cta".to_string(),
            state: NodeStateSpec {
                name: "hovered".to_string(),
                when: ExprSpec::InteractionQuery {
                    kind: InteractionQueryKind::Hovered,
                    target: None,
                },
                props: BTreeMap::new(),
            },
        }],
    )
    .expect("add hovered");
    let hovered_pos = with_both.find("(when :hovered").expect("hovered state");
    let pressed_pos = with_both.find("(when :pressed").expect("pressed state");
    assert!(
        hovered_pos < pressed_pos,
        "hovered should precede pressed in source:\n{with_both}"
    );
}

#[test]
fn screen_lifecycle_hooks_parse_verify_print_and_rewrite() {
    use refinel_core::document::{DocumentSpec, ExprSpec, ScreenHookSpec, ScreenSpec};
    use refinel_core::{RemoveTarget, RenameTarget, UpsertTarget};

    let source = r##"
(app LifecycleDocApp
  (state shared-log :string "")
  (action record-event [label :string]
    (set! shared-log (str shared-log label ";")))
  (screen Home
    (state tag :string "init")
    (fn format-tag [s :string] :string (str "home:" s))
    (action load [prefix :string]
      (set! shared-log (str shared-log prefix ";")))
    (action cleanup []
      (set! shared-log (str shared-log "bye;")))
    (on-appear (call load (format-tag tag)))
    (on-appear (call record-event "entered"))
    (on-disappear (call cleanup))
    (view
      (vstack :id "root"
        (text :id "log" :value shared-log)))))
"##;
    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(source).expect("parse");
    assert_eq!(app.screens[0].on_appear.len(), 2);
    assert_eq!(app.screens[0].on_appear[0].action, "load");
    assert_eq!(app.screens[0].on_appear[1].action, "record-event");
    assert_eq!(app.screens[0].on_disappear.len(), 1);
    assert_eq!(app.screens[0].on_disappear[0].action, "cleanup");

    // Document JSON round-trip & shorthand deserialization
    let doc = DocumentSpec::from_app(&app);
    assert_eq!(doc.screens[0].on_appear.len(), 2);
    assert_eq!(doc.screens[0].on_disappear.len(), 1);
    let printed = refinel_core::printer::render_screen_document(&doc.screens[0]).expect("print");
    assert!(printed.contains("(on-appear (call load (format-tag tag)))"));
    assert!(printed.contains("(on-appear (call record-event \"entered\"))"));
    assert!(printed.contains("(on-disappear (call cleanup))"));

    let shorthand_screen: ScreenSpec = serde_json::from_value(json!({
        "name": "Quick",
        "on_appear": "load",
        "on_disappear": { "action": "cleanup" },
        "view": { "id": "root", "kind": "vstack" }
    }))
    .expect("deserialize shorthand hooks");
    assert_eq!(shorthand_screen.on_appear.len(), 1);
    assert_eq!(shorthand_screen.on_appear[0].action, "load");
    assert_eq!(shorthand_screen.on_disappear.len(), 1);
    assert_eq!(shorthand_screen.on_disappear[0].action, "cleanup");

    // Verification catches unknown action, wrong arity, wrong argument type
    let bad_source = r##"
(app BadLifecycle
  (screen Home
    (action load [id :int] (set! x id))
    (state x :int 0)
    (on-appear (call missing-action))
    (on-appear (call load))
    (on-disappear (call load "not-an-int"))
    (view (vstack :id "root"))))
"##;
    let bad_report = verify_source(bad_source);
    assert!(!bad_report.valid);
    assert!(
        bad_report
            .diagnostics
            .iter()
            .any(|d| d.code == "unknown_action")
    );
    assert!(
        bad_report
            .diagnostics
            .iter()
            .any(|d| d.code == "action_arity_mismatch")
    );
    assert!(
        bad_report
            .diagnostics
            .iter()
            .any(|d| d.code == "type_mismatch")
    );

    // Rewrite: rename action, state, function updates on-appear / on-disappear references
    let (renamed, renamed_app) = apply_and_verify(
        source,
        &[
            RewriteOp::Rename {
                target: RenameTarget::Action,
                from: Some("load".to_string()),
                to: "fetch-home".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::State,
                from: Some("tag".to_string()),
                to: "label-tag".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Function,
                from: Some("format-tag".to_string()),
                to: "fmt-tag".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
        ],
    )
    .expect("renames");
    assert!(renamed.contains("(on-appear (call fetch-home (fmt-tag label-tag)))"));
    assert_eq!(renamed_app.screens[0].on_appear[0].action, "fetch-home");

    // Rewrite: upsert and remove hooks
    let (updated, updated_app) = apply_and_verify(
        &renamed,
        &[
            RewriteOp::Upsert {
                spec: UpsertTarget::OnAppear {
                    screen_name: Some("Home".to_string()),
                    hook: ScreenHookSpec {
                        action: "fetch-home".to_string(),
                        args: vec![ExprSpec::Str("override".to_string())],
                    },
                },
            },
            RewriteOp::Remove {
                target: RemoveTarget::OnDisappear,
                name: "cleanup".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
                shared: false,
            },
        ],
    )
    .expect("upsert and remove hooks");
    assert!(updated.contains("(on-appear (call fetch-home \"override\"))"));
    assert!(updated_app.screens[0].on_disappear.is_empty());
}

#[test]
fn runtime_screen_lifecycle_hooks_initial_navigate_replace_back_and_redirect() {
    let source = r##"
(app LifecycleRuntimeApp
  (capabilities
    (use http/get))
  (state trace :string "")
  (state authed :bool false)

  (action log-step [entry :string]
    (set! trace (str trace entry "|")))

  (screen Home
    (state visits :int 0)
    (state left-count :int 0)
    (state fetched-status :int 0)

    (action on-home-open []
      (do
        (set! visits (+ visits 1))
        (set! trace (str trace "home:appear:" visits "|"))
        (match (http/get "https://example.test/home")
          (case (ok res) (set! fetched-status (. res status)))
          (case (err e) (set! fetched-status -1)))))

    (action on-home-leave []
      (do
        (set! left-count (+ left-count 1))
        (set! trace (str trace "home:disappear:" left-count "|"))))

    (action go-detail [item-id :int]
      (navigate Detail item-id))

    (action go-protected []
      (replace Protected))

    (on-appear (call on-home-open))
    (on-disappear (call on-home-leave))

    (view
      (vstack :id "home_root"
        (text :id "home_trace" :value trace)
        (text :id "home_visits" :value (str visits))
        (text :id "home_status" :value (str fetched-status)))))

  (screen Detail [item-id :int]
    (state loaded-id :int 0)

    (action load-detail [id :int]
      (do
        (set! loaded-id id)
        (set! trace (str trace "detail:appear:" id "|"))))

    (action cleanup-detail []
      (set! trace (str trace "detail:disappear:" loaded-id "|")))

    (action go-back [] (back))

    (on-appear (call load-detail item-id))
    (on-disappear (call cleanup-detail))

    (view
      (vstack :id "detail_root"
        (text :id "detail_id" :value (str loaded-id)))))

  (screen Protected
    (action check-auth []
      (do
        (set! trace (str trace "protected:appear|"))
        (if (not authed)
          (replace Login))))
    (action leave-protected []
      (set! trace (str trace "protected:disappear|")))
    (on-appear (call check-auth))
    (on-disappear (call leave-protected))
    (view (vstack :id "protected_root")))

  (screen Login
    (on-appear (call log-step "login:appear"))
    (on-disappear (call log-step "login:disappear"))
    (view (vstack :id "login_root"))))
"##;

    let app = parse_app(source).expect("parse");
    let report = refinel_core::verify_app(source, &app);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let rt = tokio::runtime::Runtime::new().unwrap();
    let host = MockCapabilityHost::new();
    let mut runtime = Runtime::new(app).expect("runtime");

    assert!(runtime.has_pending_initial_appear());
    let init_diff = rt
        .block_on(runtime.dispatch_initial_appear(&host))
        .expect("initial appear")
        .expect("initial appear diff");
    assert_eq!(
        init_diff.state_changes.get("visits"),
        Some(&RuntimeValue::Int(1))
    );
    assert_eq!(
        runtime.state().get("fetched-status"),
        Some(&RuntimeValue::Int(200))
    );
    assert_eq!(
        runtime.shared_state().get("trace"),
        Some(&RuntimeValue::Str("home:appear:1|".to_string()))
    );
    assert!(!runtime.has_pending_initial_appear());
    // Second call is a no-op
    assert!(
        rt.block_on(runtime.dispatch_initial_appear(&host))
            .expect("second initial appear")
            .is_none()
    );

    // Navigate Home -> Detail(42): fires Home.on-disappear then Detail.on-appear(42)
    let nav_diff = rt
        .block_on(runtime.dispatch_action("go-detail", &[RuntimeValue::Int(42)], &host))
        .expect("go-detail");
    assert_eq!(nav_diff.screen.as_deref(), Some("Detail"));
    assert_eq!(
        runtime.state().get("loaded-id"),
        Some(&RuntimeValue::Int(42))
    );
    assert_eq!(
        runtime.shared_state().get("trace"),
        Some(&RuntimeValue::Str(
            "home:appear:1|home:disappear:1|detail:appear:42|".to_string()
        ))
    );

    // Back Detail -> Home: fires Detail.on-disappear, restores Home state (including left-count=1), fires Home.on-appear
    let back_diff = rt
        .block_on(runtime.dispatch_action("go-back", &[], &host))
        .expect("go-back");
    assert_eq!(back_diff.screen.as_deref(), Some("Home"));
    assert_eq!(runtime.state().get("visits"), Some(&RuntimeValue::Int(2)));
    assert_eq!(
        runtime.state().get("left-count"),
        Some(&RuntimeValue::Int(1))
    );
    assert_eq!(
        runtime.shared_state().get("trace"),
        Some(&RuntimeValue::Str(
            "home:appear:1|home:disappear:1|detail:appear:42|detail:disappear:42|home:appear:2|"
                .to_string()
        ))
    );

    // Replace Home -> Protected -> chained auth redirect to Login
    let redirect_diff = rt
        .block_on(runtime.dispatch_action("go-protected", &[], &host))
        .expect("go-protected");
    assert_eq!(redirect_diff.screen.as_deref(), Some("Login"));
    assert_eq!(
        runtime.shared_state().get("trace"),
        Some(&RuntimeValue::Str(
            "home:appear:1|home:disappear:1|detail:appear:42|detail:disappear:42|home:appear:2|home:disappear:2|protected:appear|protected:disappear|login:appear|"
                .to_string()
        ))
    );

    // select_screen_with_hooks fires Login.on-disappear and Detail.on-appear
    let select_diff = rt
        .block_on(runtime.select_screen_with_hooks("Detail", &host))
        .expect("select_screen_with_hooks");
    assert_eq!(select_diff.screen.as_deref(), Some("Detail"));
    assert!(
        runtime
            .shared_state()
            .get("trace")
            .and_then(RuntimeValue::as_str)
            .unwrap()
            .ends_with("login:disappear|detail:appear:42|")
    );

    // Infinite lifecycle redirect loop is caught cleanly
    let loop_src = r##"
(app LoopApp
  (screen A
    (action to-b [] (replace B))
    (on-appear (call to-b))
    (view (vstack :id "a")))
  (screen B
    (action to-a [] (replace A))
    (on-appear (call to-a))
    (view (vstack :id "b"))))
"##;
    let loop_app = parse_app(loop_src).expect("parse loop");
    let mut loop_rt = Runtime::new(loop_app).expect("loop runtime");
    let err = rt
        .block_on(loop_rt.dispatch_initial_appear(&host))
        .expect_err("expected depth error");
    assert_eq!(err, refinel_core::RuntimeError::LifecycleDepthExceeded);
}

#[test]
fn on_change_hooks_for_text_inputs_and_screens_parse_verify_rewrite_and_run() {
    use refinel_core::document::{DocumentSpec, ExprSpec, ScreenChangeHookSpec, ScreenSpec};
    use refinel_core::{RemoveTarget, RenameTarget, UpsertTarget};

    let source = r##"
(app SearchApp
  (state current-user :string "alice")
  (screen Home
    (state query :string "")
    (state notes :string "")
    (state secret :string "")
    (state category :string "all")
    (state unrelated :int 0)
    (state search-log :string "")
    (state input-events :int 0)

    (fn make-key [q :string c :string] :string (str q "|" c))

    (action run-search [q :string]
      (set! search-log (str search-log q ";")))

    (action on-input-edited []
      (set! input-events (+ input-events 1)))

    (action set-category [next :string]
      (set! category next))

    (action bump-unrelated []
      (set! unrelated (+ unrelated 1)))

    (action open-settings []
      (navigate Settings))

    (on-change (make-key query category) (call run-search (make-key query category)))
    (on-change current-user (call run-search current-user))

    (view
      (vstack :id "root"
        (text-field :id "search_input" :bind query :on-change (call on-input-edited))
        (text-area :id "notes_input" :bind notes :on-change (call on-input-edited))
        (password-field :id "pw_input" :bind secret :on-change (call on-input-edited))
        (text :id "log" :value search-log))))

  (screen Settings
    (action switch-user []
      (do (set! current-user "bob")
          (back)))
    (view (vstack :id "settings_root"))))
"##;

    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(source).expect("parse");
    assert_eq!(app.screens[0].on_change.len(), 2);

    // Document JSON round-trip & printer
    let doc = DocumentSpec::from_app(&app);
    assert_eq!(doc.screens[0].on_change.len(), 2);
    let printed = refinel_core::printer::render_screen_document(&doc.screens[0]).expect("print");
    assert!(printed.contains(
        "(on-change (make-key query category) (call run-search (make-key query category)))"
    ));
    assert!(printed.contains(":on-change (call on-input-edited)"));

    let single_obj_screen: ScreenSpec = serde_json::from_value(json!({
        "name": "Quick",
        "on_change": { "watch": { "kind": "var", "name": "q" }, "action": "search" },
        "view": { "id": "root", "kind": "vstack" }
    }))
    .expect("single object on_change");
    assert_eq!(single_obj_screen.on_change.len(), 1);

    // Rename state, action, function updates on-change watch & args
    let (renamed, _) = apply_and_verify(
        source,
        &[
            RewriteOp::Rename {
                target: RenameTarget::State,
                from: Some("query".to_string()),
                to: "search-term".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Action,
                from: Some("run-search".to_string()),
                to: "do-search".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Function,
                from: Some("make-key".to_string()),
                to: "build-key".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
        ],
    )
    .expect("renames");
    assert!(renamed.contains("(on-change (build-key search-term category) (call do-search (build-key search-term category)))"));

    // Upsert & remove screen on-change hook
    let (updated, updated_app) = apply_and_verify(
        &renamed,
        &[
            RewriteOp::Upsert {
                spec: UpsertTarget::OnChange {
                    screen_name: Some("Home".to_string()),
                    hook: ScreenChangeHookSpec {
                        watch: ExprSpec::Var("search-term".to_string()),
                        action: "do-search".to_string(),
                        args: vec![ExprSpec::Var("search-term".to_string())],
                    },
                },
            },
            RewriteOp::Remove {
                target: RemoveTarget::OnChange,
                name: "do-search".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
                shared: false,
            },
        ],
    )
    .expect("upsert and remove on-change");
    assert_eq!(updated_app.screens[0].on_change.len(), 1);
    assert!(updated.contains("(on-change current-user"));

    // Runtime behavior: does not fire on mount; fires on set_state_with_hooks, action, and back with shared state change
    let rt = tokio::runtime::Runtime::new().unwrap();
    let host = MockCapabilityHost::new();
    let mut runtime = Runtime::new(app).expect("runtime");
    assert_eq!(
        runtime.state().get("search-log"),
        Some(&RuntimeValue::Str(String::new()))
    );

    // Unrelated state change does NOT trigger on-change
    rt.block_on(runtime.dispatch_action("bump-unrelated", &[], &host))
        .expect("bump-unrelated");
    assert_eq!(
        runtime.state().get("search-log"),
        Some(&RuntimeValue::Str(String::new()))
    );

    // set_state_with_hooks on `query` triggers on-change
    rt.block_on(runtime.set_state_with_hooks(
        "query",
        RuntimeValue::Str("rust".to_string()),
        &host,
    ))
    .expect("set query");
    assert_eq!(
        runtime.state().get("search-log"),
        Some(&RuntimeValue::Str("rust|all;".to_string()))
    );

    // Setting same value again does NOT re-trigger
    rt.block_on(runtime.set_state_with_hooks(
        "query",
        RuntimeValue::Str("rust".to_string()),
        &host,
    ))
    .expect("set query same");
    assert_eq!(
        runtime.state().get("search-log"),
        Some(&RuntimeValue::Str("rust|all;".to_string()))
    );

    // Changing `category` via action triggers compound watch expression
    rt.block_on(runtime.dispatch_action(
        "set-category",
        &[RuntimeValue::Str("books".to_string())],
        &host,
    ))
    .expect("set-category");
    assert_eq!(
        runtime.state().get("search-log"),
        Some(&RuntimeValue::Str("rust|all;rust|books;".to_string()))
    );

    // Navigate to Settings, update shared `current-user`, return via back -> Home's on-change detects shared change!
    rt.block_on(runtime.dispatch_action("open-settings", &[], &host))
        .expect("open-settings");
    rt.block_on(runtime.dispatch_action("switch-user", &[], &host))
        .expect("switch-user");
    assert_eq!(runtime.active_screen(), "Home");
    assert_eq!(
        runtime.state().get("search-log"),
        Some(&RuntimeValue::Str("rust|all;rust|books;bob;".to_string()))
    );

    // Infinite self-mutating on-change loop is caught cleanly
    let loop_src = r##"
(app ChangeLoopApp
  (screen Home
    (state n :int 0)
    (action inc [] (set! n (+ n 1)))
    (on-change n (call inc))
    (view (vstack :id "root"))))
"##;
    let loop_app = parse_app(loop_src).expect("parse loop");
    let mut loop_rt = Runtime::new(loop_app).expect("loop runtime");
    let err = rt
        .block_on(loop_rt.set_state_with_hooks("n", RuntimeValue::Int(1), &host))
        .expect_err("expected depth error");
    assert_eq!(err, refinel_core::RuntimeError::LifecycleDepthExceeded);
}

#[test]
fn grid_min_max_aspect_ratio_and_viewport_responsive_branching() {
    use refinel_core::ast::ViewKind;
    use refinel_core::{ResolvedPropValue, parse_aspect_ratio_str};

    assert!((parse_aspect_ratio_str("16:9").unwrap() - (16.0 / 9.0)).abs() < 1e-6);
    assert!((parse_aspect_ratio_str("4/3").unwrap() - (4.0 / 3.0)).abs() < 1e-6);
    assert!((parse_aspect_ratio_str("1.5").unwrap() - 1.5).abs() < 1e-6);
    assert!(parse_aspect_ratio_str("0:9").is_none());
    assert!(parse_aspect_ratio_str("-1").is_none());
    assert!(parse_aspect_ratio_str("bad").is_none());

    let source = r##"
(app ResponsiveGridApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))

  (styles
    (style :prose :width :fill :max-width 720)
    (style :hero-ratio :aspect-ratio "16:9"))

  (fn is-wide [w :float] :bool
    (>= w 768))

  (component ResponsiveCard [title :string]
    (view
      (vstack :id "card_root" :padding :space/md :bg :color/surface :radius :radius/md :min-width 140
        (box :id "thumb" :width :fill :aspect-ratio "16:9" :bg :color/bg :radius 8)
        (text :id "title" :value title :color :color/text)
        (text :id "size_tag" :value (if (< viewport-width 640) "compact" "regular") :color :color/text))))

  (screen Home
    (state items (list :string) ["Alpha" "Beta" "Gamma" "Delta"])
    (state recorded-width :float 0.0)

    (action capture-width []
      (set! recorded-width viewport-width))

    (view
      (vstack :id "root" :bg :color/bg :padding :space/md :gap :space/md :align :top
        (hstack :id "shell" :width :fill :gap :space/md :align :top-leading
          (if :id "sidebar_switch" (is-wide viewport-width)
            (vstack :id "sidebar" :width 220 :min-width 180 :max-width 280 :padding :space/md :bg :color/surface :radius :radius/md
              (text :id "sidebar_title" :value "Navigation" :color :color/text)))
          (vstack :id "article" :style :style/prose :min-height 200 :max-height 900 :gap :space/md
            (box :id "hero" :width :fill :style :style/hero-ratio :bg :color/surface :radius :radius/md)
            (grid :id "card_grid"
                  :columns (if (< viewport-width 640) 1 (if (< viewport-width 1024) 2 3))
                  :gap :space/md
                  :column-gap 12
                  :row-gap 20
              (for :id "cards_for" [item items] :key item
                (ResponsiveCard :id "card" :title item)))))))))
"##;

    let report = verify_source(source);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(source).expect("parse");
    assert!(refinel_core::app_uses_viewport(&app));
    let grid_node = app.screens[0]
        .view
        .find_by_id("card_grid")
        .expect("grid node");
    assert_eq!(grid_node.kind, ViewKind::Grid);

    // Roundtrip through structured DocumentSpec and printer
    let doc = refinel_core::document::DocumentSpec::from_app(&app);
    let printed = refinel_core::printer::render_screen_document(&doc.screens[0]).expect("print");
    assert!(printed.contains("(grid :id \"card_grid\""));
    assert!(printed.contains(":max-width 720") || printed.contains(":style :style/prose"));

    // Runtime evaluation at default desktop viewport (1280x800)
    let mut runtime = Runtime::new(app).expect("runtime");
    let grid = runtime
        .tree()
        .find_by_id("card_grid")
        .expect("rendered grid");
    let cols_prop = grid.props.iter().find(|p| p.name == "columns").unwrap();
    assert_eq!(cols_prop.value, ResolvedPropValue::Number { value: 3.0 });
    let sidebar_if = runtime.tree().find_by_id("sidebar_switch").unwrap();
    assert_eq!(sidebar_if.active_branch, Some(true));
    assert_eq!(sidebar_if.children.len(), 1);
    let hero = runtime.tree().find_by_id("hero").unwrap();
    let ratio_prop = hero
        .props
        .iter()
        .find(|p| p.name == "aspect-ratio")
        .unwrap();
    match ratio_prop.value {
        ResolvedPropValue::Number { value } => assert!((value - 16.0 / 9.0).abs() < 1e-6),
        ref other => panic!("expected aspect-ratio Number, got {other:?}"),
    }

    // Shrink to tablet (800x1024): sidebar still visible (>= 768), grid drops to 2 columns
    let diff_tablet = runtime
        .set_viewport_size(800.0, 1024.0)
        .expect("tablet resize")
        .expect("diff expected");
    assert!(diff_tablet.revision > 0);
    let grid_tablet = runtime.tree().find_by_id("card_grid").unwrap();
    assert_eq!(
        grid_tablet
            .props
            .iter()
            .find(|p| p.name == "columns")
            .unwrap()
            .value,
        ResolvedPropValue::Number { value: 2.0 }
    );
    assert_eq!(
        runtime
            .tree()
            .find_by_id("sidebar_switch")
            .unwrap()
            .active_branch,
        Some(true)
    );

    // Shrink to mobile (375x812): sidebar hidden (< 768), grid drops to 1 column
    let diff_mobile = runtime
        .set_viewport_size(375.0, 812.0)
        .expect("mobile resize")
        .expect("diff expected");
    assert!(diff_mobile.full_tree.is_some());
    let grid_mobile = runtime.tree().find_by_id("card_grid").unwrap();
    assert_eq!(
        grid_mobile
            .props
            .iter()
            .find(|p| p.name == "columns")
            .unwrap()
            .value,
        ResolvedPropValue::Number { value: 1.0 }
    );
    assert_eq!(
        runtime
            .tree()
            .find_by_id("sidebar_switch")
            .unwrap()
            .active_branch,
        Some(false)
    );
    assert!(
        runtime
            .tree()
            .find_by_id("sidebar_switch")
            .unwrap()
            .children
            .is_empty()
    );

    // Action can read viewport-width
    let rt = tokio::runtime::Runtime::new().unwrap();
    let host = MockCapabilityHost::new();
    rt.block_on(runtime.dispatch_action("capture-width", &[], &host))
        .expect("capture-width");
    assert_eq!(
        runtime.state().get("recorded-width"),
        Some(&RuntimeValue::Float(375.0))
    );

    // Rewrite: insert a child into a grid container
    let rewritten = refinel_core::apply_rewrites(
        source,
        &[refinel_core::RewriteOp::InsertNode {
            target_parent_id: "card_grid".to_string(),
            index: 0,
            new_sexpr: "(box :id \"pinned\" :width :fill :height 80)".to_string(),
        }],
    )
    .expect("insert into grid");
    assert!(verify_source(&rewritten).valid);

    // Reject invalid values: columns <= 0, aspect-ratio bad, max-width :fill, mutating viewport-width
    let invalid_source = r##"
(app BadResponsive
  (screen Home
    (state viewport-width :float 100.0)
    (fn bad-pure [] :float viewport-width)
    (action mutate [] (set! viewport-width 500.0))
    (view
      (grid :id "root" :columns 0 :max-width :fill :aspect-ratio "0:9"
        (text :id "t" :value "hi")))))
"##;
    let bad_report = verify_source(invalid_source);
    assert!(!bad_report.valid);
    let codes: Vec<&str> = bad_report
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert!(codes.contains(&"reserved_state_name"), "codes: {codes:?}");
    assert!(codes.contains(&"impure_state_access"), "codes: {codes:?}");
    assert!(codes.contains(&"invalid_prop_value"), "codes: {codes:?}");
}

#[test]
fn set_container_layout_and_responsive_viewport_node_states() {
    use refinel_core::document::{ExprSpec, NodeStateSpec};
    use refinel_core::schema::{UiLocale, localize_node_state_label};
    use std::collections::BTreeMap;

    assert_eq!(
        localize_node_state_label("compact", UiLocale::Ja),
        "狭い画面"
    );
    assert_eq!(localize_node_state_label("medium", UiLocale::Ja), "中画面");
    assert_eq!(localize_node_state_label("wide", UiLocale::Ja), "広い画面");

    let source = r##"
(app ManualLayoutEdit
  (screen Home
    (view
      (vstack :id "root" :padding 16 :gap 12
        (hstack :id "cards" :gap 12 :justify :space-between :wrap :wrap :align :leading
          (box :id "a" :height 80)
          (box :id "b" :height 80))))))
"##;

    // 1. hstack -> grid strips :justify and :wrap and adds :columns 2
    let as_grid = refinel_core::apply_rewrites(
        source,
        &[refinel_core::RewriteOp::SetContainerLayout {
            node_id: "cards".to_string(),
            kind: "grid".to_string(),
        }],
    )
    .expect("hstack -> grid");
    assert!(
        verify_source(&as_grid).valid,
        "diagnostics: {:?}",
        verify_source(&as_grid).diagnostics
    );
    assert!(as_grid.contains("(grid :id \"cards\""));
    assert!(as_grid.contains(":columns 2"));
    assert!(!as_grid.contains(":justify"));
    assert!(!as_grid.contains(":wrap"));

    // 2. Add responsive state :compact (< viewport-width 600) with :columns 1 and :max-width 480
    let with_state = refinel_core::apply_rewrites(
        &as_grid,
        &[
            refinel_core::RewriteOp::UpsertNodeState {
                node_id: "cards".to_string(),
                state: NodeStateSpec {
                    name: "compact".to_string(),
                    when: ExprSpec::Binary {
                        op: "<".to_string(),
                        left: Box::new(ExprSpec::Var("viewport-width".to_string())),
                        right: Box::new(ExprSpec::Int(600)),
                    },
                    props: BTreeMap::new(),
                },
            },
            refinel_core::RewriteOp::SetNodeStatePropLiteral {
                node_id: "cards".to_string(),
                state_name: "compact".to_string(),
                prop: "columns".to_string(),
                value: LiteralValue::Int(1),
            },
            refinel_core::RewriteOp::SetNodeStatePropLiteral {
                node_id: "cards".to_string(),
                state_name: "compact".to_string(),
                prop: "max-width".to_string(),
                value: LiteralValue::Int(480),
            },
        ],
    )
    .expect("upsert responsive state");
    assert!(
        verify_source(&with_state).valid,
        "diagnostics: {:?}",
        verify_source(&with_state).diagnostics
    );

    let app = parse_app(&with_state).expect("parse with_state");
    let mut rt = Runtime::new(app).expect("runtime");
    // Desktop 1280: columns 2
    assert_eq!(
        rt.tree()
            .find_by_id("cards")
            .unwrap()
            .props
            .iter()
            .find(|p| p.name == "columns")
            .unwrap()
            .value,
        ResolvedPropValue::Number { value: 2.0 }
    );
    // Mobile 400 (< 600): compact state activates -> columns 1 & max-width 480
    rt.set_viewport_size(400.0, 800.0).expect("resize");
    let cards_mobile = rt.tree().find_by_id("cards").unwrap();
    assert_eq!(
        cards_mobile
            .props
            .iter()
            .find(|p| p.name == "columns")
            .unwrap()
            .value,
        ResolvedPropValue::Number { value: 1.0 }
    );
    assert_eq!(
        cards_mobile
            .props
            .iter()
            .find(|p| p.name == "max-width")
            .unwrap()
            .value,
        ResolvedPropValue::Number { value: 480.0 }
    );

    // 3. grid -> vstack removes :columns cleanly (including inside state overrides)
    let back_to_vstack = refinel_core::apply_rewrites(
        &with_state,
        &[refinel_core::RewriteOp::SetContainerLayout {
            node_id: "cards".to_string(),
            kind: "vstack".to_string(),
        }],
    )
    .expect("grid -> vstack");
    assert!(
        verify_source(&back_to_vstack).valid,
        "diagnostics: {:?}",
        verify_source(&back_to_vstack).diagnostics
    );
    assert!(back_to_vstack.contains("(vstack :id \"cards\""));
    assert!(!back_to_vstack.contains(":columns"));
    assert!(back_to_vstack.contains(":max-width 480"));

    // 4. grid -> vstack preserves row-gap token as :gap, and :visible / :direction work in states
    let grid_with_split_gaps = r##"
(app ResponsiveStatePrimitives
  (tokens
    (space :md 16)
    (space :sm 8))
  (screen Home
    (view
      (hstack :id "shell" :gap :space/md
        (when :compact (< viewport-width 600)
          :direction :vertical)
        (box :id "sidebar" :width 240
          (when :compact (< viewport-width 600)
            :visible false)
          (text :id "nav" :value "Nav"))
        (grid :id "feed" :columns 2 :column-gap :space/md :row-gap :space/sm
          (box :id "c1" :height 60))))))
"##;
    assert!(verify_source(grid_with_split_gaps).valid);
    let feed_as_vstack = refinel_core::apply_rewrites(
        grid_with_split_gaps,
        &[refinel_core::RewriteOp::SetContainerLayout {
            node_id: "feed".to_string(),
            kind: "vstack".to_string(),
        }],
    )
    .expect("grid -> vstack migrates row-gap");
    assert!(verify_source(&feed_as_vstack).valid);
    assert!(feed_as_vstack.contains(":gap :space/sm"));
    assert!(!feed_as_vstack.contains(":row-gap"));
    assert!(!feed_as_vstack.contains(":column-gap"));

    let mut rt2 = Runtime::new(parse_app(grid_with_split_gaps).unwrap()).unwrap();
    rt2.set_viewport_size(390.0, 844.0).expect("mobile");
    let shell_mobile = rt2.tree().find_by_id("shell").unwrap();
    assert_eq!(
        shell_mobile
            .props
            .iter()
            .find(|p| p.name == "direction")
            .unwrap()
            .value,
        ResolvedPropValue::Keyword {
            value: "vertical".to_string()
        }
    );
    let sidebar_mobile = rt2.tree().find_by_id("sidebar").unwrap();
    assert_eq!(
        sidebar_mobile
            .props
            .iter()
            .find(|p| p.name == "visible")
            .unwrap()
            .value,
        ResolvedPropValue::Bool { value: false }
    );
}

#[test]
fn detached_node_resolver_inspects_inactive_responsive_branch_and_detects_enclosing_for() {
    let src = r#"(app DetachedNodeTest
  (record Row (id :int) (name :string))
  (screen Home
    (state rows (list Row) [(Row :id 1 :name "A") (Row :id 2 :name "B")])
    (view
      (vstack :id "root" :padding 16
        (if :id "resp_branch" (>= viewport-width 768)
          (hstack :id "desktop_layout" :gap 16
            (vstack :id "sidebar" :width 200 :padding 12
              (when :compact (< viewport-width 600)
                :padding 8)
              (text :id "side_label" :value "Sidebar" :size 15))
            (for :id "row_list" [row rows] :key (. row id)
              (text :id "row_item" :value (. row name) :size 14)))
          (vstack :id "mobile_layout"
            (text :id "mobile_label" :value "Mobile" :size 16)))))))"#;

    let app = parse_app(src).expect("parse");
    let mut rt = Runtime::new(app).expect("runtime");
    rt.set_viewport_size(390.0, 800.0).expect("narrow");
    assert!(rt.tree().find_by_id("sidebar").is_none());

    let (detached, enclosing_for) = refinel_core::render_detached_node_from_source(
        src,
        Some("Home"),
        None,
        "sidebar",
        rt.state(),
        390.0,
        800.0,
        None,
    )
    .expect("detached sidebar");
    assert_eq!(detached.id, "sidebar");
    assert_eq!(detached.kind, "vstack");
    assert!(enclosing_for.is_none());
    assert_eq!(detached.states.len(), 1);
    assert!(detached.states[0].active);
    assert_eq!(
        detached
            .props
            .iter()
            .find(|p| p.name == "padding")
            .unwrap()
            .value,
        ResolvedPropValue::Number { value: 8.0 }
    );

    let (loop_detached, loop_for) = refinel_core::render_detached_node_from_source(
        src,
        Some("Home"),
        None,
        "row_item#1",
        rt.state(),
        390.0,
        800.0,
        None,
    )
    .expect("detached loop item");
    assert_eq!(loop_detached.id, "row_item#1");
    assert_eq!(loop_detached.source_id.as_deref(), Some("row_item"));
    assert_eq!(loop_for.as_deref(), Some("row_list"));

    assert!(
        refinel_core::render_detached_node_from_source(
            src,
            Some("Home"),
            None,
            "nonexistent",
            rt.state(),
            390.0,
            800.0,
            None,
        )
        .is_none()
    );
}

#[tokio::test]
async fn wave1_new_views_parse_verify_roundtrip_rewrite_and_runtime() {
    use refinel_core::document::DocumentSpec;
    use refinel_core::printer::render_document;

    let src = r##"
(app Wave1Views
  (tokens
    (color :accent :light "#007AFF" :dark "#0A84FF")
    (color :surface :light "#F5F5F7" :dark "#1C1C1E")
    (color :text :light "#111111" :dark "#FFFFFF")
    (space :sm 8)
    (space :md 16)
    (radius :md 10))
  (styles
    (style :card
      :padding-top :space/sm
      :padding-right :space/md
      :padding-bottom :space/sm
      :padding-left :space/md
      :margin-top 4
      :margin-right 6
      :margin-bottom 8
      :margin-left 10
      :z-index 2
      :italic true
      :tabular-nums true))
  (screen Home
    (state progress-val :float 0.65)
    (state tab :string "Day")
    (state qty :int 2)
    (state ratio :float 1.5)
    (state show-alert :bool false)
    (state confirmed :int 0)
    (state dismissed :int 0)
    (state query :string "")
    (state secret :string "")
    (state is-disabled :bool true)
    (state gesture-count :int 0)
    (action on-tab-change [] (set! gesture-count (+ gesture-count 1)))
    (action open-alert [] (set! show-alert true))
    (action handle-confirm [] (set! confirmed (+ confirmed 1)))
    (action handle-dismiss [] (set! dismissed (+ dismissed 1)))
    (action on-gesture [] (set! gesture-count (+ gesture-count 1)))
    (action noop [] (do))
    (view
      (vstack :id "root" :padding-top :space/md :padding-right 12 :padding-bottom 16 :padding-left 8 :gap 12
        :on-long-press (call on-gesture)
        :on-double-tap (call on-gesture)
        :a11y-label "Main container"
        (text :id "heading" :value "Wave 1" :italic true :tabular-nums true :z-index 5
          :on-long-press (call on-gesture)
          :on-double-tap (call on-gesture)
          :a11y-role :header
          :a11y-hidden false)
        (progress :id "bar" :value progress-val :max 1.0 :color :color/accent :width :fill :a11y-label "Download progress")
        (segmented :id "seg" :bind tab :options ["Day" "Week" "Month"] :on-change (call on-tab-change) :accent :color/accent :disabled false)
        (stepper :id "qty_step" :bind qty :label "Qty" :min 0 :max 10 :step 1 :on-change (call on-tab-change))
        (stepper :id "ratio_step" :bind ratio :label "Ratio" :min 0 :max 5.0 :step 0.5)
        (link :id "docs_link" :url "https://example.com" :label "Docs" :icon :icon/globe :italic true :tabular-nums true :color :color/accent)
        (link :id "icon_only_link" :url "https://example.com/icon" :icon :icon/external-link)
        (button :id "open_btn" :label "Delete" :disabled is-disabled :italic true :tabular-nums true :on-tap (call open-alert) :a11y-role :button)
        (text-field :id "search_input" :bind query :placeholder "Search" :ime-action :search :italic false :tabular-nums true :on-submit (call noop))
        (password-field :id "pw_input" :bind secret :placeholder "Secret" :ime-action :next :on-submit (call noop))
        (image :id "hero" :src "https://example.com/hero.png" :alt "Hero" :a11y-role :image :on-long-press (call on-gesture) :on-double-tap (call on-gesture))
        (box :id "anim_box" :animate :scale-in :width 40 :height 40 :bg :color/surface :z-index 3)
        (box :id "custom_anim" :animate :custom :keyframes "0% opacity=0 scale=0.85 rotate=-12; 100% opacity=100 scale=1 rotate=0" :width 40 :height 40 :bg :color/surface)
        (alert :id "confirm_delete"
          :bind show-alert
          :title "Delete item?"
          :message "This cannot be undone."
          :confirm-label "Delete"
          :cancel-label "Cancel"
          :on-confirm (call handle-confirm)
          :on-dismiss (call handle-dismiss))))))
"##;

    let report = verify_source(src);
    assert!(
        report.valid,
        "expected Wave 1 showcase to verify cleanly, got: {:?}",
        report.diagnostics
    );

    // Document JSON & printer roundtrip
    let app = parse_app(src).expect("parse");
    let doc = DocumentSpec::from_app(&app);
    let json = serde_json::to_value(&doc).expect("serialize doc");
    let doc2: DocumentSpec = serde_json::from_value(json).expect("deserialize doc");
    assert_eq!(doc, doc2);
    let rendered = render_document(&doc2).expect("render doc");
    let re_report = verify_source(&rendered);
    assert!(
        re_report.valid,
        "roundtripped document should verify cleanly: {:?}",
        re_report.diagnostics
    );

    // Rewrite ops: edit props and rename action referenced by on-long-press/on-double-tap/on-confirm/on-dismiss
    let rewritten = refinel_core::apply_rewrites(
        src,
        &[
            refinel_core::RewriteOp::SetNodePropLiteral {
                node_id: "docs_link".to_string(),
                prop: "label".to_string(),
                value: LiteralValue::Str("Documentation".to_string()),
            },
            refinel_core::RewriteOp::Rename {
                target: refinel_core::RenameTarget::Action,
                from: Some("on-gesture".to_string()),
                to: "on-any-gesture".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
        ],
    )
    .expect("rewrite");
    assert!(rewritten.contains("\"Documentation\""));
    assert!(rewritten.contains("(call on-any-gesture)"));
    assert!(verify_source(&rewritten).valid);

    // Runtime evaluation + alert single-callback & state reset contract
    let mut rt = Runtime::new(app).expect("runtime");
    let host = MockCapabilityHost::new();

    let alert_node = rt
        .tree()
        .find_by_id("confirm_delete")
        .expect("alert rendered");
    assert_eq!(alert_node.kind, "alert");
    assert_eq!(
        alert_node
            .props
            .iter()
            .find(|p| p.name == "bind")
            .unwrap()
            .value,
        ResolvedPropValue::StateBind {
            state_name: "show-alert".to_string(),
            value: "false".to_string(),
        }
    );

    // Open alert
    rt.dispatch_action("open-alert", &[], &host)
        .await
        .expect("open alert");
    let alert_open = rt.tree().find_by_id("confirm_delete").unwrap();
    assert_eq!(
        alert_open
            .props
            .iter()
            .find(|p| p.name == "bind")
            .unwrap()
            .value,
        ResolvedPropValue::StateBind {
            state_name: "show-alert".to_string(),
            value: "true".to_string(),
        }
    );
    let confirm_action = match &alert_open
        .props
        .iter()
        .find(|p| p.name == "on-confirm")
        .unwrap()
        .value
    {
        ResolvedPropValue::Action { name, args } => (name.clone(), args.clone()),
        other => panic!("expected Action, got {other:?}"),
    };
    let dismiss_action = match &alert_open
        .props
        .iter()
        .find(|p| p.name == "on-dismiss")
        .unwrap()
        .value
    {
        ResolvedPropValue::Action { name, args } => (name.clone(), args.clone()),
        other => panic!("expected Action, got {other:?}"),
    };

    // Confirm path: resets bound bool state to false and invokes ONLY on-confirm
    rt.set_state("show-alert", RuntimeValue::Bool(false))
        .expect("reset state");
    rt.dispatch_action(&confirm_action.0, &confirm_action.1, &host)
        .await
        .expect("confirm");
    assert_eq!(
        rt.state().get("show-alert"),
        Some(&RuntimeValue::Bool(false))
    );
    assert_eq!(rt.state().get("confirmed"), Some(&RuntimeValue::Int(1)));
    assert_eq!(rt.state().get("dismissed"), Some(&RuntimeValue::Int(0)));

    // Re-open and dismiss path: resets bound bool state to false and invokes ONLY on-dismiss
    rt.dispatch_action("open-alert", &[], &host)
        .await
        .expect("re-open");
    rt.set_state("show-alert", RuntimeValue::Bool(false))
        .expect("reset state");
    rt.dispatch_action(&dismiss_action.0, &dismiss_action.1, &host)
        .await
        .expect("dismiss");
    assert_eq!(
        rt.state().get("show-alert"),
        Some(&RuntimeValue::Bool(false))
    );
    assert_eq!(rt.state().get("confirmed"), Some(&RuntimeValue::Int(1)));
    assert_eq!(rt.state().get("dismissed"), Some(&RuntimeValue::Int(1)));

    // Schema docs checks: for :key uniqueness & ime-action :next label-only
    let views_ref = refinel_core::schema::language_reference_json(Some("views")).unwrap();
    let for_desc = views_ref["views"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["kind"] == "for")
        .unwrap()["description"]
        .as_str()
        .unwrap();
    assert!(
        for_desc.contains("unique"),
        "expected for description to document unique :key requirement, got: {for_desc}"
    );
    let ime_desc = refinel_core::schema::prop_description("ime-action");
    assert!(
        ime_desc.contains("label only") || ime_desc.contains("does not automatically"),
        "expected ime-action description to document :next as label-only, got: {ime_desc}"
    );
}

#[test]
fn wave1_verify_rejects_invalid_views_alert_placement_stepper_types_and_props() {
    // 1. progress rejects :bg, :max <= 0, missing :value, and children
    let bad_progress = r##"
(app BadProgress
  (screen Home
    (view
      (vstack :id "root"
        (progress :id "p1" :value 0.5 :bg "#EEEEEE" :max 0)
        (progress :id "p2" (text :id "c" :value "no"))))))
"##;
    let r = verify_source(bad_progress);
    assert!(!r.valid);
    let codes: Vec<&str> = r.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(
        codes.contains(&"invalid_prop"),
        "progress must reject :bg: {codes:?}"
    );
    assert!(
        codes.contains(&"invalid_prop_value"),
        "progress must reject :max 0: {codes:?}"
    );
    assert!(
        codes.contains(&"missing_required_prop"),
        "progress must require :value: {codes:?}"
    );
    assert!(
        codes.contains(&"unexpected_children"),
        "progress must reject children: {codes:?}"
    );

    // 2. stepper rejects float min/max/step when bound to :int state, and min >= max
    let bad_stepper = r##"
(app BadStepper
  (screen Home
    (state count :int 0)
    (state fstep :float 0.5)
    (view
      (vstack :id "root"
        (stepper :id "s1" :bind count :min 0.5 :max 10.5 :step 0.5)
        (stepper :id "s2" :bind count :step fstep)
        (stepper :id "s3" :bind count :min 10 :max 5 :step 0)))))
"##;
    let r = verify_source(bad_stepper);
    assert!(!r.valid);
    let msgs: Vec<&str> = r.diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert!(
        msgs.iter()
            .any(|m| m.contains("stepper ':min' must be :int")),
        "expected int mismatch for min: {msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("stepper ':max' must be :int")),
        "expected int mismatch for max: {msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("stepper ':step' must be :int")),
        "expected int mismatch for step: {msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains("must be less than ':max'")),
        "expected min < max error: {msgs:?}"
    );

    // 3. alert placement: rejected as screen root, component root, inside if, inside for, inside button
    let alert_screen_root = r##"
(app AlertRoot
  (screen Home
    (state open :bool false)
    (view
      (alert :id "a" :bind open :title "Root"))))
"##;
    let r = verify_source(alert_screen_root);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_alert_parent"),
        "expected invalid_alert_parent for screen root: {:?}",
        r.diagnostics
    );

    let alert_comp_root = r##"
(app AlertCompRoot
  (component MyAlert [open :bool]
    (view
      (alert :id "a" :bind open :title "Comp")))
  (screen Home
    (view (vstack :id "root" (text :id "t" :value "ok")))))
"##;
    let r = verify_source(alert_comp_root);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_alert_parent"),
        "expected invalid_alert_parent for component root: {:?}",
        r.diagnostics
    );

    let alert_in_if_and_for = r##"
(app AlertInControlFlow
  (screen Home
    (state open :bool false)
    (state items (list :string) ["a"])
    (view
      (vstack :id "root"
        (if :id "cond" open
          (alert :id "a1" :bind open :title "In If"))
        (for :id "loop" [it items]
          (alert :id "a2" :bind open :title it))
        (button :id "b" :label "Btn"
          (alert :id "a3" :bind open :title "In Button"))))))
"##;
    let r = verify_source(alert_in_if_and_for);
    assert!(!r.valid);
    let alert_errs: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.code == "invalid_alert_parent")
        .collect();
    assert_eq!(
        alert_errs.len(),
        3,
        "expected 3 invalid_alert_parent diagnostics (if, for, button), got: {:?}",
        r.diagnostics
    );

    // 4. link requires at least one of :label, :icon, or child view nodes; rich children are valid
    let bad_link = r##"
(app BadLink
  (screen Home
    (view
      (vstack :id "root"
        (link :id "l1" :url "https://example.com")))))
"##;
    let r = verify_source(bad_link);
    assert!(!r.valid);
    let codes: Vec<&str> = r.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"missing_required_prop"), "codes: {codes:?}");

    let good_link_children = r##"
(app GoodLinkChildren
  (screen Home
    (view
      (vstack :id "root"
        (link :id "l2" :url "https://example.com"
          (text :id "child" :value "Read docs"))))))
"##;
    let r = verify_source(good_link_children);
    assert!(
        r.valid,
        "expected valid link with children, got: {:?}",
        r.diagnostics
    );

    // 5. on-long-press / on-double-tap rejected on button; invalid ime-action / a11y-role rejected
    let bad_props = r##"
(app BadProps
  (screen Home
    (state s :string "")
    (action ping [] (do))
    (view
      (vstack :id "root"
        (button :id "b" :label "Nope" :on-long-press (call ping) :on-double-tap (call ping))
        (text-field :id "tf" :bind s :ime-action :unknown)
        (text :id "t" :value "Hi" :a11y-role :checkbox)))))
"##;
    let r = verify_source(bad_props);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop" && d.message.contains("on-long-press")),
        "button must reject :on-long-press: {:?}",
        r.diagnostics
    );
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop" && d.message.contains("on-double-tap")),
        "button must reject :on-double-tap: {:?}",
        r.diagnostics
    );
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value" && d.message.contains(":ime-action")),
        "invalid :ime-action must be rejected: {:?}",
        r.diagnostics
    );
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_prop_value" && d.message.contains(":a11y-role")),
        "invalid :a11y-role must be rejected: {:?}",
        r.diagnostics
    );
}

#[test]
fn math_builtins_verify_and_evaluate_edge_cases() {
    use refinel_core::{clamp_to_int32, eval_pure_function, refinel_round};

    // Direct helper edge-case checks (plan v3 §3.8)
    assert_eq!(refinel_round(0.49999999999999994), 0);
    assert_eq!(refinel_round(-0.49999999999999994), 0);
    assert_eq!(refinel_round(0.5), 1);
    assert_eq!(refinel_round(-0.5), -1);
    assert_eq!(refinel_round(2.5), 3);
    assert_eq!(refinel_round(-2.5), -3);
    let two_52_plus_1 = (1_u64 << 52) as f64 + 1.0;
    assert_eq!(refinel_round(two_52_plus_1), 2_147_483_647);
    assert_eq!(refinel_round(-two_52_plus_1), -2_147_483_648);
    assert_eq!(refinel_round(f64::NAN), 0);
    assert_eq!(refinel_round(f64::INFINITY), 2_147_483_647);
    assert_eq!(refinel_round(f64::NEG_INFINITY), -2_147_483_648);
    assert_eq!(clamp_to_int32(f64::NAN), 0);
    assert_eq!(clamp_to_int32(f64::INFINITY), 2_147_483_647);
    assert_eq!(clamp_to_int32(f64::NEG_INFINITY), -2_147_483_648);
    assert_eq!(clamp_to_int32(3_000_000_000.0), 2_147_483_647);
    assert_eq!(clamp_to_int32(-3_000_000_000.0), -2_147_483_648);

    // End-to-end pure function verification & runtime evaluation
    let src = r##"
(app MathApp
  (fn f-floor [x :float] :int (floor x))
  (fn f-ceil [x :float] :int (ceil x))
  (fn f-round [x :float] :int (round x))
  (fn f-sqrt [x :float] :float (sqrt x))
  (fn f-pow [b :float e :float] :float (pow b e))
  (fn f-int-math [n :int] :int (+ (floor n) (+ (ceil n) (round n))))
  (screen Home
    (view (text :id "root" :value "math"))))
"##;
    let rep = verify_source(src);
    assert!(
        rep.valid,
        "math builtins should verify: {:?}",
        rep.diagnostics
    );
    let app = parse_app(src).expect("parse");

    assert_eq!(
        eval_pure_function(&app, None, "f-floor", &[RuntimeValue::Float(2.9)]).unwrap(),
        RuntimeValue::Int(2)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-floor", &[RuntimeValue::Float(-2.1)]).unwrap(),
        RuntimeValue::Int(-3)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-floor", &[RuntimeValue::Float(f64::NAN)]).unwrap(),
        RuntimeValue::Int(0)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-floor", &[RuntimeValue::Float(f64::INFINITY)]).unwrap(),
        RuntimeValue::Int(2_147_483_647)
    );
    assert_eq!(
        eval_pure_function(
            &app,
            None,
            "f-floor",
            &[RuntimeValue::Float(f64::NEG_INFINITY)]
        )
        .unwrap(),
        RuntimeValue::Int(-2_147_483_648)
    );

    assert_eq!(
        eval_pure_function(&app, None, "f-ceil", &[RuntimeValue::Float(2.1)]).unwrap(),
        RuntimeValue::Int(3)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-ceil", &[RuntimeValue::Float(-2.9)]).unwrap(),
        RuntimeValue::Int(-2)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-ceil", &[RuntimeValue::Float(f64::NAN)]).unwrap(),
        RuntimeValue::Int(0)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-ceil", &[RuntimeValue::Float(f64::INFINITY)]).unwrap(),
        RuntimeValue::Int(2_147_483_647)
    );
    assert_eq!(
        eval_pure_function(
            &app,
            None,
            "f-ceil",
            &[RuntimeValue::Float(f64::NEG_INFINITY)]
        )
        .unwrap(),
        RuntimeValue::Int(-2_147_483_648)
    );

    for (input, expected) in [
        (0.49999999999999994, 0),
        (-0.49999999999999994, 0),
        (0.5, 1),
        (-0.5, -1),
        (2.5, 3),
        (-2.5, -3),
        (two_52_plus_1, 2_147_483_647),
        (-two_52_plus_1, -2_147_483_648),
        (f64::NAN, 0),
        (f64::INFINITY, 2_147_483_647),
        (f64::NEG_INFINITY, -2_147_483_648),
    ] {
        assert_eq!(
            eval_pure_function(&app, None, "f-round", &[RuntimeValue::Float(input)]).unwrap(),
            RuntimeValue::Int(expected),
            "round({input}) mismatch"
        );
    }

    assert_eq!(
        eval_pure_function(&app, None, "f-sqrt", &[RuntimeValue::Float(9.0)]).unwrap(),
        RuntimeValue::Float(3.0)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-sqrt", &[RuntimeValue::Float(-4.0)]).unwrap(),
        RuntimeValue::Float(0.0)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-sqrt", &[RuntimeValue::Float(f64::NAN)]).unwrap(),
        RuntimeValue::Float(0.0)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-sqrt", &[RuntimeValue::Float(f64::INFINITY)]).unwrap(),
        RuntimeValue::Float(0.0)
    );

    assert_eq!(
        eval_pure_function(
            &app,
            None,
            "f-pow",
            &[RuntimeValue::Float(2.0), RuntimeValue::Float(10.0)]
        )
        .unwrap(),
        RuntimeValue::Float(1024.0)
    );
    assert_eq!(
        eval_pure_function(
            &app,
            None,
            "f-pow",
            &[RuntimeValue::Float(-1.0), RuntimeValue::Float(0.5)]
        )
        .unwrap(),
        RuntimeValue::Float(0.0)
    );
    assert_eq!(
        eval_pure_function(
            &app,
            None,
            "f-pow",
            &[RuntimeValue::Float(1e300), RuntimeValue::Float(2.0)]
        )
        .unwrap(),
        RuntimeValue::Float(0.0)
    );
    assert_eq!(
        eval_pure_function(
            &app,
            None,
            "f-pow",
            &[RuntimeValue::Float(0.0), RuntimeValue::Float(-1.0)]
        )
        .unwrap(),
        RuntimeValue::Float(0.0)
    );
    assert_eq!(
        eval_pure_function(&app, None, "f-int-math", &[RuntimeValue::Int(7)]).unwrap(),
        RuntimeValue::Int(21)
    );

    // Negative type check
    let bad_math = r##"
(app BadMath
  (fn f1 [] :int (floor "abc"))
  (fn f2 [] :float (pow 2.0 "x"))
  (screen Home (view (text :id "root" :value "x"))))
"##;
    let bad_rep = verify_source(bad_math);
    assert!(!bad_rep.valid);
    assert!(
        bad_rep
            .diagnostics
            .iter()
            .all(|d| d.code == "type_mismatch")
    );
}

#[tokio::test]
async fn wave1_new_capabilities_verify_needs_logic_and_execute_in_mock_host() {
    let src = r##"
(app CapTest
  (capabilities
    (use http/put-json)
    (use http/patch-json)
    (use http/delete)
    (use storage/get)
    (use storage/set)
    (use storage/remove)
    (use url/open))
  (screen Home
    (state last-status :int 0)
    (state stored :string "missing")
    (state opened :bool false)
    (action test-http []
      (let [r1 (http/put-json "https://example.com/item" "{\"a\":1}")
            r2 (http/patch-json "https://example.com/item" "{\"a\":2}")
            r3 (http/delete "https://example.com/item")]
        (match r1
          (case (ok resp) (set! last-status (. resp status)))
          (case (err _) (set! last-status -1)))))
    (action test-storage []
      (do
        (await (storage/set "token" "abc123"))
        (let [v (storage/get "token")]
          (match v
            (case (some s) (set! stored s))
            (case none (set! stored "missing"))))))
    (action test-storage-remove []
      (do
        (await (storage/remove "token"))
        (let [v (storage/get "token")]
          (match v
            (case (some s) (set! stored s))
            (case none (set! stored "removed"))))))
    (action test-url [target :string]
      (set! opened (url/open target)))
    (view
      (vstack :id "root"
        (text :id "status" :value (str last-status))))))
"##;

    let report = verify_source(src);
    assert!(
        report.valid,
        "new capabilities should verify cleanly: {:?}",
        report.diagnostics
    );

    // needs_logic_support() must return true for storage/get and http/* capabilities
    let storage_only = r##"
(app StorageOnly
  (capabilities (use storage/get))
  (screen Home (view (text :id "root" :value "ok"))))
"##;
    assert!(parse_app(storage_only).unwrap().needs_logic_support());

    let http_delete_only = r##"
(app HttpDelOnly
  (capabilities (use http/delete))
  (screen Home (view (text :id "root" :value "ok"))))
"##;
    assert!(parse_app(http_delete_only).unwrap().needs_logic_support());

    let app = parse_app(src).expect("parse");
    let mut rt = Runtime::new(app).expect("runtime");
    let host = MockCapabilityHost::new();

    rt.dispatch_action("test-http", &[], &host)
        .await
        .expect("http");
    assert_eq!(rt.state().get("last-status"), Some(&RuntimeValue::Int(200)));

    rt.dispatch_action("test-storage", &[], &host)
        .await
        .expect("storage set/get");
    assert_eq!(
        rt.state().get("stored"),
        Some(&RuntimeValue::Str("abc123".to_string()))
    );

    rt.dispatch_action("test-storage-remove", &[], &host)
        .await
        .expect("storage remove");
    assert_eq!(
        rt.state().get("stored"),
        Some(&RuntimeValue::Str("removed".to_string()))
    );

    rt.dispatch_action(
        "test-url",
        &[RuntimeValue::Str("https://example.com".to_string())],
        &host,
    )
    .await
    .expect("url valid");
    assert_eq!(rt.state().get("opened"), Some(&RuntimeValue::Bool(true)));

    rt.dispatch_action(
        "test-url",
        &[RuntimeValue::Str("mailto:test@example.com".to_string())],
        &host,
    )
    .await
    .expect("mailto valid");
    assert_eq!(rt.state().get("opened"), Some(&RuntimeValue::Bool(true)));

    rt.dispatch_action(
        "test-url",
        &[RuntimeValue::Str("javascript:alert(1)".to_string())],
        &host,
    )
    .await
    .expect("js rejected");
    assert_eq!(rt.state().get("opened"), Some(&RuntimeValue::Bool(false)));

    rt.dispatch_action(
        "test-url",
        &[RuntimeValue::Str("file:///etc/passwd".to_string())],
        &host,
    )
    .await
    .expect("file rejected");
    assert_eq!(rt.state().get("opened"), Some(&RuntimeValue::Bool(false)));

    let calls = host.calls();
    let recorded: Vec<&str> = calls.iter().map(|c| c.capability.as_str()).collect();
    assert!(recorded.contains(&"http/put-json"));
    assert!(recorded.contains(&"http/patch-json"));
    assert!(recorded.contains(&"http/delete"));
    assert!(recorded.contains(&"storage/set"));
    assert!(recorded.contains(&"storage/get"));
    assert!(recorded.contains(&"storage/remove"));
    assert!(recorded.contains(&"url/open"));
}

#[test]
fn phase2_new_views_parse_verify_and_runtime_contracts() {
    use refinel_core::document::DocumentSpec;
    use refinel_core::printer::render_document;
    let src = r##"
(app Phase2Views
  (screen Home
    (state open-sheet :bool false)
    (state open-dialog :bool false)
    (state active-tab :string "unknown")
    (state choice :string "Small")
    (state expanded :bool false)
    (action on-close [] (set! open-sheet false))
    (action on-pick [] (set! choice "Large"))
    (view
      (vstack :id "root" :gap 12
        (tabs :id "main_tabs" :bind active-tab :position :top :on-change (call on-pick)
          (tab :id "tab_dis" :value "disabled-tab" :label "Off" :disabled true
            (text :id "t_dis_body" :value "Disabled body"))
          (tab :id "tab_a" :value "a" :label "First" :icon :icon/home
            (text :id "t_a_body" :value "Tab A body"))
          (tab :id "tab_b" :value "b" :label "Second"
            (text :id "t_b_body" :value "Tab B body")))
        (radio-group :id "sizes" :bind choice :options ["Small" "Medium" "Large"] :direction :horizontal :gap 8)
        (disclosure :id "more" :bind expanded :label "Details" :icon :icon/info :gap 6
          (text :id "disc_body" :value "Inside disclosure"))
        (sheet :id "my_sheet" :bind open-sheet :on-dismiss (call on-close) :radius 20 :bg "#FFFFFF"
          (text :id "sheet_body" :value "Sheet content"))
        (dialog :id "my_dialog" :bind open-dialog :dismissible true :max-width 360 :border 1 :border-color "#CCCCCC" :border-style :dashed
          (text :id "dialog_body" :value "Dialog content"))))))
"##;
    let report = verify_source(src);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(src).expect("parse");
    let mut rt = Runtime::new(app).expect("runtime");

    // M5 fallback: active-tab is "unknown", tab 0 is disabled -> tab 1 ("a") is active
    // M11: tabs emits all tab children; only active tab has children evaluated
    let tabs_node = rt.find_rendered_node("main_tabs").expect("tabs node");
    assert_eq!(tabs_node.children.len(), 3);
    assert_eq!(tabs_node.children[0].active_branch, Some(false));
    assert!(tabs_node.children[0].children.is_empty());
    assert_eq!(tabs_node.children[1].active_branch, Some(true));
    assert_eq!(tabs_node.children[1].children.len(), 1);
    assert_eq!(tabs_node.children[1].children[0].id, "t_a_body");
    assert_eq!(tabs_node.children[2].active_branch, Some(false));
    assert!(tabs_node.children[2].children.is_empty());

    // Switch active-tab to "b" and verify active tab switches cleanly
    rt.set_state("active-tab", RuntimeValue::Str("b".to_string()))
        .expect("set active-tab");
    let tabs_node = rt.find_rendered_node("main_tabs").expect("tabs node");
    assert_eq!(tabs_node.children[1].active_branch, Some(false));
    assert!(tabs_node.children[1].children.is_empty());
    assert_eq!(tabs_node.children[2].active_branch, Some(true));
    assert_eq!(tabs_node.children[2].children.len(), 1);

    // M11: disclosure, sheet, and dialog ALWAYS evaluate and emit children even when bind == false
    let disc = rt.find_rendered_node("more").expect("disclosure");
    assert_eq!(disc.children.len(), 1);
    assert_eq!(disc.children[0].id, "disc_body");

    let sheet = rt.find_rendered_node("my_sheet").expect("sheet");
    assert_eq!(sheet.children.len(), 1);
    assert_eq!(sheet.children[0].id, "sheet_body");

    let dialog = rt.find_rendered_node("my_dialog").expect("dialog");
    assert_eq!(dialog.children.len(), 1);
    assert_eq!(dialog.children[0].id, "dialog_body");

    // Document + printer roundtrip
    let doc = DocumentSpec::from_app(rt.app());
    let rendered = render_document(&doc).expect("render document");
    let roundtrip = verify_source(&rendered);
    assert!(
        roundtrip.valid,
        "roundtrip errors: {:?}",
        roundtrip.diagnostics
    );
}

#[test]
fn phase2_overlay_and_view_placement_errors() {
    // 1. sheet as screen root
    let root_sheet = r#"
(app Bad
  (screen Home
    (state open :bool false)
    (view (sheet :id "s" :bind open (text :id "t" :value "hi")))))
"#;
    let r = verify_source(root_sheet);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_overlay_parent")
    );

    // 2. dialog inside if
    let dialog_in_if = r#"
(app Bad
  (screen Home
    (state show :bool true)
    (state open :bool false)
    (view
      (vstack :id "root"
        (if :id "cond" show
          (vstack :id "inner"
            (dialog :id "d" :bind open (text :id "t" :value "hi"))))))))
"#;
    let r = verify_source(dialog_in_if);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_overlay_ancestor")
    );

    // 3. sheet inside for
    let sheet_in_for = r#"
(app Bad
  (screen Home
    (state items (list :string) ["a"])
    (state open :bool false)
    (view
      (vstack :id "root"
        (for :id "loop" [item items]
          (box :id "row"
            (sheet :id "s" :bind open (text :id "t" :value item))))))))
"#;
    let r = verify_source(sheet_in_for);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_overlay_ancestor")
    );

    // 4. dialog inside tab
    let dialog_in_tab = r#"
(app Bad
  (screen Home
    (state cur :string "a")
    (state open :bool false)
    (view
      (vstack :id "root"
        (tabs :id "ts" :bind cur
          (tab :id "t1" :value "a" :label "A"
            (box :id "b"
              (dialog :id "d" :bind open (text :id "x" :value "hi")))))))))
"#;
    let r = verify_source(dialog_in_tab);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_overlay_ancestor")
    );

    // 5. sheet inside disclosure
    let sheet_in_disc = r#"
(app Bad
  (screen Home
    (state exp :bool true)
    (state open :bool false)
    (view
      (vstack :id "root"
        (disclosure :id "disc" :bind exp :label "More"
          (box :id "b"
            (sheet :id "s" :bind open (text :id "x" :value "hi"))))))))
"#;
    let r = verify_source(sheet_in_disc);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_overlay_ancestor")
    );

    // 6. nested sheet inside dialog
    let sheet_in_dialog = r#"
(app Bad
  (screen Home
    (state a :bool false)
    (state b :bool false)
    (view
      (vstack :id "root"
        (dialog :id "d" :bind a
          (box :id "inner"
            (sheet :id "s" :bind b (text :id "x" :value "hi"))))))))
"#;
    let r = verify_source(sheet_in_dialog);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_overlay_ancestor")
    );

    // 7. sheet as component root
    let sheet_comp_root = r#"
(app Bad
  (state open :bool false)
  (component MySheet
    (view (sheet :id "s" :bind open (text :id "t" :value "hi"))))
  (screen Home
    (view (vstack :id "root" (text :id "ok" :value "ok")))))
"#;
    let r = verify_source(sheet_comp_root);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "invalid_overlay_parent")
    );

    // 8. duplicate tab :value & non-tab child in tabs
    let bad_tabs = r#"
(app Bad
  (screen Home
    (state cur :string "a")
    (view
      (vstack :id "root"
        (tabs :id "ts" :bind cur
          (tab :id "t1" :value "a" :label "A" (text :id "x1" :value "1"))
          (tab :id "t2" :value "a" :label "A2" (text :id "x2" :value "2"))
          (text :id "stray" :value "nope"))))))
"#;
    let r = verify_source(bad_tabs);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "duplicate_tab_value")
    );
    assert!(r.diagnostics.iter().any(|d| d.code == "invalid_tabs_child"));
}

#[test]
fn phase2_flex_scroll_and_on_refresh_rules() {
    // Valid flex + fixed-height intermediate scroll + pull-to-refresh
    let ok = r#"
(app FlexOk
  (screen Home
    (state cur :string "a")
    (action reload [] (set! cur "a"))
    (view
      (vstack :id "root" :scroll :vertical :on-refresh (call reload)
        (hstack :id "row" :width :fill
          (box :id "left" :flex 1 (text :id "l" :value "L"))
          (box :id "right" :flex 2 (text :id "r" :value "R")))
        (box :id "fixed_box" :height 300
          (vstack :id "inner_v" :height :fill
            (box :id "top" :flex 1 (text :id "t" :value "Top"))))
        (box :id "fixed_tabs" :height 320
          (tabs :id "bt" :bind cur :position :bottom
            (tab :id "t1" :value "a" :label "A" (text :id "tb" :value "Body"))))))))
"#;
    let report = verify_source(ok);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    // Reject non-:start :justify on flex stack
    let bad_justify = r#"
(app Bad
  (screen Home
    (view
      (hstack :id "root" :justify :space-between
        (box :id "a" :flex 1 (text :id "t" :value "x"))))))
"#;
    let r = verify_source(bad_justify);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "flex_in_justified_stack")
    );

    // Reject vertical :flex under unbounded vertical scroll (even through :height :fill)
    let bad_scroll_flex = r#"
(app Bad
  (screen Home
    (view
      (vstack :id "root" :scroll :vertical
        (box :id "mid" :height :fill
          (vstack :id "inner"
            (box :id "a" :flex 1 (text :id "t" :value "x"))))))))
"#;
    let r = verify_source(bad_scroll_flex);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "flex_in_unbounded_scroll")
    );

    // Reject tabs :position :bottom under unbounded vertical scroll
    let bad_tabs_bottom = r#"
(app Bad
  (screen Home
    (state cur :string "a")
    (view
      (vstack :id "root" :scroll :vertical
        (tabs :id "bt" :bind cur :position :bottom
          (tab :id "t1" :value "a" :label "A" (text :id "tb" :value "Body")))))))
"#;
    let r = verify_source(bad_tabs_bottom);
    assert!(!r.valid);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "tabs_bottom_in_unbounded_scroll")
    );

    // Reject :on-refresh without vertical scroll
    let bad_refresh = r#"
(app Bad
  (screen Home
    (state n :int 0)
    (action reload [] (set! n 1))
    (view
      (vstack :id "root" :on-refresh (call reload)
        (text :id "t" :value "hi")))))
"#;
    let r = verify_source(bad_refresh);
    assert!(!r.valid);
    assert!(r.diagnostics.iter().any(|d| d.code == "invalid_on_refresh"));
}

#[test]
fn phase2_styling_input_transitions_and_rtl() {
    use refinel_core::document::DocumentSpec;
    use refinel_core::printer::render_document;
    let src = r##"
(app StyledApp
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA"))
  (styles
    (style :card :border-style :dotted :shadow-color :color/accent :shadow-x 2 :shadow-y 6 :shadow-blur 14 :layout-direction :rtl))
  (screen Home
    (state show :bool true)
    (state email :string "")
    (state pass :string "")
    (view
      (vstack :id "root" :layout-direction :rtl :gap 8
        (box :id "rad" :style :style/card :bg (radial-gradient :color/accent (stop "#112233" 80%)) :border 2 :border-color "#000000" :border-style :dashed :shadow-color "#FF000080" :shadow-x -2 :shadow-y 4 :shadow-blur 10
          (text :id "lbl" :value "Radial"))
        (text-field :id "tf" :bind email :keyboard-type :email :max-length 20)
        (password-field :id "pf" :bind pass :max-length 12)
        (if :id "banner_if" :transition :slide-down :duration 300 show
          (text :id "banner" :value "Hello"))))))
"##;
    let report = verify_source(src);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(src).expect("parse");
    let rt = Runtime::new(app).expect("runtime");

    let rad = rt.find_rendered_node("rad").expect("rad");
    let bg = rad.props.iter().find(|p| p.name == "bg").expect("bg prop");
    match &bg.value {
        ResolvedPropValue::RadialGradient { stops } => {
            assert_eq!(stops.len(), 2);
            assert_eq!(stops[0].light, "#2563EB");
            assert_eq!(stops[0].dark, "#60A5FA");
            assert!((stops[0].position - 0.0).abs() < 1e-6);
            assert_eq!(stops[1].light, "#112233");
            assert!((stops[1].position - 0.8).abs() < 1e-6);
        }
        other => panic!("expected RadialGradient, got {other:?}"),
    }
    let shadow_color = rad
        .props
        .iter()
        .find(|p| p.name == "shadow-color")
        .expect("shadow-color");
    assert_eq!(
        shadow_color.value,
        ResolvedPropValue::Color {
            light: "#FF000080".to_string(),
            dark: "#FF000080".to_string(),
        }
    );

    // M2: if :transition and :duration preserved in RenderNode.props
    let if_node = rt.find_rendered_node("banner_if").expect("banner_if");
    assert_eq!(if_node.active_branch, Some(true));
    assert!(if_node.props.iter().any(|p| p.name == "transition"));
    assert!(if_node.props.iter().any(|p| p.name == "duration"));

    // Document + printer roundtrip preserves radial-gradient & if :transition
    let doc = DocumentSpec::from_app(rt.app());
    let rendered = render_document(&doc).expect("render doc");
    assert!(rendered.contains("(radial-gradient"));
    assert!(rendered.contains(":transition :slide-down"));
    assert!(verify_source(&rendered).valid);

    // Allow 2-branch if/else with :transition
    let two_branch_if = r#"
(app TwoBranch
  (screen Home
    (state show :bool true)
    (view
      (vstack :id "root"
        (if :id "c" :transition :fade show
          (text :id "a" :value "A")
          (text :id "b" :value "B"))))))
"#;
    let r = verify_source(two_branch_if);
    assert!(r.valid, "diagnostics: {:?}", r.diagnostics);
}

#[tokio::test]
async fn phase2_derived_topo_sort_verify_runtime_and_rewrite() {
    use refinel_core::document::{DerivedSpec, ExprSpec, TypeSpec};
    use refinel_core::{RemoveTarget, RenameTarget, UpsertTarget, topo_sort_deriveds};
    let src = r#"
(app DerivedApp
  (state price :int 100)
  (derived total-with-tax :float (* doubled-price 1.1))
  (derived doubled-price :int (* price 2))
  (screen Home
    (state qty :int 3)
    (state log :string "")
    (state change-hits :int 0)
    (derived summary :string (str "Total: " grand-total))
    (derived grand-total :float (* total-with-tax qty))
    (on-change grand-total (call on-total-changed))
    (action on-total-changed []
      (set! change-hits (+ change-hits 1)))
    (action bump-and-log []
      (do
        (set! qty (+ qty 1))
        (set! log summary)))
    (view
      (vstack :id "root"
        (text :id "out" :value summary)))))
"#;
    let report = verify_source(src);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);

    let app = parse_app(src).expect("parse");
    // Check topo_sort_deriveds order (dependencies before dependents)
    let app_order = topo_sort_deriveds(&app.derived).expect("app topo");
    assert_eq!(app.derived[app_order[0]].name, "doubled-price");
    assert_eq!(app.derived[app_order[1]].name, "total-with-tax");

    let scr_order = topo_sort_deriveds(&app.screens[0].derived).expect("screen topo");
    assert_eq!(app.screens[0].derived[scr_order[0]].name, "grand-total");
    assert_eq!(app.screens[0].derived[scr_order[1]].name, "summary");

    // Runtime evaluation & snapshot.derived (never polluting mutable state!)
    let mut rt = Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    assert!(!snap.state.contains_key("summary"));
    assert!(!snap.state.contains_key("doubled-price"));
    assert_eq!(
        snap.derived.get("doubled-price"),
        Some(&RuntimeValue::Int(200))
    );
    assert_eq!(
        snap.derived.get("summary"),
        Some(&RuntimeValue::Str("Total: 660".to_string()))
    );

    // Mid-action (set! qty 4) must immediately update subsequent read of summary AND trigger on-change
    let host = MockCapabilityHost::new();
    rt.dispatch_action("bump-and-log", &[], &host)
        .await
        .expect("dispatch");
    assert_eq!(
        rt.state().get("log"),
        Some(&RuntimeValue::Str("Total: 880".to_string()))
    );
    assert_eq!(rt.state().get("change-hits"), Some(&RuntimeValue::Int(1)));

    // Verify cycle detection, viewport rejection, and read-only set!/:bind rejection
    let bad_derived = r#"
(app BadDerived
  (state x :int 1)
  (derived a :int (+ b 1))
  (derived b :int (+ a 1))
  (derived bad-vp :float viewport-width)
  (screen Home
    (state flag :bool false)
    (derived d-flag :bool flag)
    (action mutate [] (set! d-flag true))
    (view
      (vstack :id "root"
        (toggle :id "t" :bind d-flag)))))
"#;
    let r = verify_source(bad_derived);
    assert!(!r.valid);
    assert!(r.diagnostics.iter().any(|d| d.code == "derived_cycle"));
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "derived_viewport_var")
    );
    assert!(
        r.diagnostics
            .iter()
            .filter(|d| d.code == "immutable_derived")
            .count()
            >= 2
    );

    // Rewrite ops: upsert, rename (with propagation), remove derived
    let (after_upsert, app) = apply_and_verify(
        src,
        &[RewriteOp::Upsert {
            spec: UpsertTarget::Derived {
                screen_name: Some("Home".to_string()),
                shared: false,
                derived: DerivedSpec {
                    name: "badge".to_string(),
                    ty: TypeSpec::String,
                    expr: ExprSpec::Var("summary".to_string()),
                },
            },
        }],
    )
    .expect("upsert derived");
    assert!(app.screens[0].find_derived("badge").is_some());

    let (after_rename, app) = apply_and_verify(
        &after_upsert,
        &[
            RewriteOp::Rename {
                target: RenameTarget::State,
                from: Some("qty".to_string()),
                to: "quantity".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
            RewriteOp::Rename {
                target: RenameTarget::Derived,
                from: Some("summary".to_string()),
                to: "summary-label".to_string(),
                screen_name: Some("Home".to_string()),
                category: None,
            },
        ],
    )
    .expect("rename state & derived");
    assert!(app.screens[0].find_derived("summary-label").is_some());
    assert!(after_rename.contains("(* total-with-tax quantity)"));

    let (_, app) = apply_and_verify(
        &after_rename,
        &[RewriteOp::Remove {
            target: RemoveTarget::Derived,
            name: "badge".to_string(),
            screen_name: Some("Home".to_string()),
            category: None,
            shared: false,
        }],
    )
    .expect("remove derived");
    assert!(app.screens[0].find_derived("badge").is_none());
}

#[tokio::test]
async fn phase2_unicode_scalar_builtins_and_new_capabilities() {
    use refinel_core::generate_uuid_v4;
    let src = r#"
(app StrAndCaps
  (capabilities
    (use device/uuid)
    (use clock/now-ms))
  (screen Home
    (state sample :string "a😀b")
    (state last-id :string "")
    (state last-ts :float 0.0)
    (derived sample-len :int (len sample))
    (derived emoji-slice :string (substring sample 1 2))
    (derived clamped-slice :string (substring sample -10 99))
    (derived empty-slice :string (substring sample 2 1))
    (derived idx-b :int (index-of sample "b"))
    (derived idx-emoji :int (index-of sample "😀"))
    (derived idx-missing :int (index-of sample "z"))
    (derived idx-empty :int (index-of sample ""))
    (action stamp []
      (do
        (set! last-id (device/uuid))
        (set! last-ts (clock/now-ms))))
    (view
      (vstack :id "root"
        (text :id "out" :value emoji-slice)))))
"#;
    let report = verify_source(src);
    assert!(report.valid, "diagnostics: {:?}", report.diagnostics);
    assert!(verify_source_for_target(src, Some(TargetId::SwiftUi)).valid);
    assert!(verify_source_for_target(src, Some(TargetId::Compose)).valid);

    let app = parse_app(src).expect("parse");
    let mut rt = Runtime::new(app).expect("runtime");
    let derived = rt.derived_state();
    assert_eq!(derived.get("sample-len"), Some(&RuntimeValue::Int(3)));
    assert_eq!(
        derived.get("emoji-slice"),
        Some(&RuntimeValue::Str("😀".to_string()))
    );
    assert_eq!(
        derived.get("clamped-slice"),
        Some(&RuntimeValue::Str("a😀b".to_string()))
    );
    assert_eq!(
        derived.get("empty-slice"),
        Some(&RuntimeValue::Str(String::new()))
    );
    assert_eq!(derived.get("idx-b"), Some(&RuntimeValue::Int(2)));
    assert_eq!(derived.get("idx-emoji"), Some(&RuntimeValue::Int(1)));
    assert_eq!(derived.get("idx-missing"), Some(&RuntimeValue::Int(-1)));
    assert_eq!(derived.get("idx-empty"), Some(&RuntimeValue::Int(0)));

    let host = MockCapabilityHost::new().with_fixed_now_ms(1_712_345_678_901.0);
    rt.dispatch_action("stamp", &[], &host)
        .await
        .expect("stamp");
    assert_eq!(
        rt.state().get("last-id"),
        Some(&RuntimeValue::Str(
            "00000000-0000-4000-8000-000000000001".to_string()
        ))
    );
    assert_eq!(
        rt.state().get("last-ts"),
        Some(&RuntimeValue::Float(1_712_345_678_901.0))
    );

    // Real RFC 4122 v4 UUID generator sanity check
    let u1 = generate_uuid_v4();
    let u2 = generate_uuid_v4();
    assert_eq!(u1.len(), 36);
    assert_ne!(u1, u2);
    assert_eq!(&u1[14..15], "4");
    assert!(matches!(&u1[19..20], "8" | "9" | "a" | "b"));
    assert_eq!(u1, u1.to_ascii_lowercase());
}

// ===========================================================================
// Hybrid Native-Container + Primitive-Children + Decompose Tests
// ===========================================================================

#[test]
fn hybrid_option_disclosure_header_rich_children_and_tab_visual_props_verify_and_render() {
    let source = r##"
(app HybridContainers
  (screen Home
    (state plan :string "pro")
    (state seg :string "a")
    (state sel :string "x")
    (state tab :string "overview")
    (state alerts :bool true)
    (state tos :bool false)
    (state qty :int 2)
    (state faq :bool true)
    (view
      (vstack :id "root" :gap 12
        (radio-group :id "plan_rg" :bind plan :direction :vertical
          (option :id "opt_free" :value "free" :label "Free" :icon :icon/circle)
          (option :id "opt_pro" :value "pro" :accent "#16A34A" :weight :bold
            (hstack :id "opt_pro_row" :gap 6 :align :center
              (text :id "opt_pro_name" :value "Pro" :weight :bold)
              (text :id "opt_pro_badge" :value "POPULAR" :size 10 :color "#16A34A"))))
        (segmented :id "seg_ctrl" :bind seg
          (option :id "seg_a" :value "a" :label "List" :icon :icon/list)
          (option :id "seg_b" :value "b"
            (text :id "seg_b_t" :value "Grid" :weight :semibold)))
        (select :id "sel_ctrl" :bind sel
          (option :id "sel_x" :value "x" :label "Option X")
          (option :id "sel_y" :value "y" :disabled true :label "Option Y"))
        (toggle :id "alerts_tg" :bind alerts
          (hstack :id "alerts_lbl" :gap 6 :align :center
            (text :id "alerts_t" :value "Push alerts" :weight :medium)))
        (checkbox :id "tos_cb" :bind tos
          (text :id "tos_t" :value "I accept terms" :size 14))
        (stepper :id "qty_st" :bind qty :min 0 :max 10 :step 1
          (text :id "qty_t" :value "Guests" :weight :semibold))
        (link :id "docs_lk" :url "https://example.com"
          (text :id "docs_t" :value "Read docs" :color "#2563EB"))
        (disclosure :id "faq_disc" :bind faq
          (disclosure-header :id "faq_hdr" :gap 8 :padding 4 :bg "#F3F4F6" :radius 6
            (text :id "faq_title" :value "Billing FAQ" :weight :semibold)
            (text :id "faq_count" :value "3" :size 11 :color "#2563EB"))
          (text :id "faq_body" :value "Invoices are sent monthly."))
        (tabs :id "main_tabs" :bind tab :position :top
          (tab :id "tab_overview" :value "overview" :label "Overview" :font "Inter" :weight :bold :size 15 :color "#111827" :accent "#DC2626"
            (text :id "tab_ov_body" :value "Overview body"))
          (tab :id "tab_billing" :value "billing" :label "Billing" :size 13 :color "#6B7280"
            (text :id "tab_bi_body" :value "Billing body")))))))
"##;
    let report = verify_source(source);
    assert!(
        report.valid,
        "expected valid hybrid app, got: {:?}",
        report.diagnostics
    );

    // Schema reflects container flags and new ViewKinds
    let schema = refinel_core::schema::language_reference_json(None).expect("schema json");
    assert!(schema.is_object());
    assert!(refinel_core::schema::view_kind_spec(refinel_core::ast::ViewKind::Option).is_container);
    assert!(
        refinel_core::schema::view_kind_spec(refinel_core::ast::ViewKind::DisclosureHeader)
            .is_container
    );
    assert!(refinel_core::schema::view_kind_spec(refinel_core::ast::ViewKind::Toggle).is_container);
    assert!(
        refinel_core::schema::view_kind_spec(refinel_core::ast::ViewKind::Checkbox).is_container
    );
    assert!(
        refinel_core::schema::view_kind_spec(refinel_core::ast::ViewKind::Stepper).is_container
    );
    assert!(refinel_core::schema::view_kind_spec(refinel_core::ast::ViewKind::Link).is_container);

    // Document JSON roundtrip via printer preserves option + disclosure-header + per-tab visual props
    let spec = refinel_core::document::NodeSpec {
        id: Some("tab_a".to_string()),
        kind: "option".to_string(),
        props: {
            let mut m = std::collections::BTreeMap::new();
            m.insert(
                "value".to_string(),
                refinel_core::document::PropValueSpec::Literal(
                    refinel_core::ast::LiteralValue::Str("a".to_string()),
                ),
            );
            m.insert(
                "label".to_string(),
                refinel_core::document::PropValueSpec::Literal(
                    refinel_core::ast::LiteralValue::Str("Alpha".to_string()),
                ),
            );
            m
        },
        states: Vec::new(),
        condition: None,
        for_loop: None,
        children: Vec::new(),
    };
    let rendered = refinel_core::printer::render_node(&spec, 0).expect("render option node");
    assert!(rendered.contains("(option"), "rendered: {rendered}");

    // Runtime resolves per-tab visual props and renders option & disclosure-header children
    let app = parse_app(source).expect("parse hybrid app");
    let rt = Runtime::new(app).expect("runtime");
    let snap = rt.snapshot();
    let tabs = find_render_node(&snap.tree, "main_tabs").expect("tabs");
    let ov = &tabs.children[0];
    assert!(ov.props.iter().any(|p| p.name == "accent"));
    assert!(ov.props.iter().any(|p| p.name == "font"));
    assert!(ov.props.iter().any(|p| p.name == "weight"));
    assert!(ov.props.iter().any(|p| p.name == "size"));
    assert!(ov.props.iter().any(|p| p.name == "color"));
    assert!(find_render_node(&snap.tree, "opt_pro_badge").is_some());
    assert!(find_render_node(&snap.tree, "faq_hdr").is_some());
    assert!(find_render_node(&snap.tree, "alerts_lbl").is_some());
    assert!(find_render_node(&snap.tree, "docs_t").is_some());
}

#[test]
fn hybrid_option_and_disclosure_header_reject_invalid_placement_and_mixing() {
    let source = r##"
(app BadHybrid
  (screen Home
    (state s :string "a")
    (state b :bool false)
    (view
      (vstack :id "root"
        (option :id "orphan_opt" :value "a" :label "Orphan")
        (disclosure-header :id "orphan_dh"
          (text :id "odht" :value "Orphan"))
        (segmented :id "mixed_seg" :bind s :options ["a" "b"]
          (option :id "ms_opt" :value "a" :label "A"))
        (radio-group :id "dup_rg" :bind s
          (option :id "d1" :value "same" :label "One")
          (option :id "d2" :value "same" :label "Two"))
        (select :id "bad_child_sel" :bind s
          (text :id "bc_txt" :value "Not an option"))
        (disclosure :id "dup_dh" :bind b
          (disclosure-header :id "dh1" (text :id "dh1t" :value "H1"))
          (disclosure-header :id "dh2" (text :id "dh2t" :value "H2")))
        (disclosure :id "no_hdr_disc" :bind b
          (text :id "nh_body" :value "Body"))
        (radio-group :id "state_opt_rg" :bind s
          (option :id "so_opt" :value "a" :label "A"
            (when :sel (= s "a") :color "#FF0000")))))))
"##;
    let r = verify_source(source);
    assert!(!r.valid);
    let codes: Vec<&str> = r.diagnostics.iter().map(|d| d.code.as_str()).collect();
    for expected in [
        "invalid_option_parent",
        "invalid_disclosure_header_parent",
        "conflicting_options_source",
        "duplicate_option_value",
        "invalid_option_child",
        "duplicate_disclosure_header",
        "missing_children",
        "missing_required_prop",
        "invalid_view_state",
    ] {
        assert!(codes.contains(&expected), "missing {expected} in {codes:?}");
    }
}

fn find_render_node<'a>(
    node: &'a refinel_core::RenderNode,
    id: &str,
) -> Option<&'a refinel_core::RenderNode> {
    if node.id == id {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_render_node(child, id) {
            return Some(found);
        }
    }
    None
}

fn node_on_tap_call(node: &refinel_core::RenderNode) -> Option<(String, Vec<RuntimeValue>)> {
    node.props
        .iter()
        .find(|p| p.name == "on-tap")
        .and_then(|p| match &p.value {
            refinel_core::ResolvedPropValue::Action { name, args } => {
                Some((name.clone(), args.clone()))
            }
            _ => None,
        })
}

#[tokio::test]
async fn decompose_node_all_ten_widgets_verify_and_interact() {
    // 1. toggle + :on-change shadowing + dynamic :disabled
    let src_toggle = r##"
(app DecompToggle
  (screen Home
    (state on :bool false)
    (state locked :bool false)
    (state count :int 0)
    (action changed [__refinel_val :int]
      (let [__refinel_val (+ __refinel_val 1)]
        (set! count (+ count __refinel_val))))
    (view
      (vstack :id "root"
        (toggle :id "tg" :bind on :disabled locked :accent "#16A34A" :on-change (call changed 10)
          (text :id "tg_lbl" :value "Alerts"))))))
"##;
    let (out, app) = apply_and_verify(
        src_toggle,
        &[RewriteOp::DecomposeNode {
            node_id: "tg".to_string(),
        }],
    )
    .expect("decompose toggle");
    assert!(
        !out.contains("(toggle "),
        "toggle should be replaced: {out}"
    );
    let mut rt = Runtime::new(app).expect("rt");
    let host = MockCapabilityHost::new();
    let snap = rt.snapshot();
    let (act, args) = node_on_tap_call(find_render_node(&snap.tree, "tg").unwrap()).unwrap();
    rt.dispatch_action(&act, &args, &host).await.unwrap();
    assert_eq!(rt.state().get("on"), Some(&RuntimeValue::Bool(true)));
    assert_eq!(rt.state().get("count"), Some(&RuntimeValue::Int(11)));
    // Dynamic :disabled blocks mutation
    rt.set_state("locked", RuntimeValue::Bool(true)).unwrap();
    rt.dispatch_action(&act, &args, &host).await.unwrap();
    assert_eq!(rt.state().get("on"), Some(&RuntimeValue::Bool(true)));

    // 2. checkbox
    let src_cb = r##"
(app DecompCb
  (screen Home
    (state agreed :bool false)
    (view
      (vstack :id "root"
        (checkbox :id "cb" :bind agreed :label "I agree")))))
"##;
    let (out, app) = apply_and_verify(
        src_cb,
        &[RewriteOp::DecomposeNode {
            node_id: "cb".to_string(),
        }],
    )
    .expect("decompose checkbox");
    assert!(!out.contains("(checkbox "));
    let mut rt = Runtime::new(app).unwrap();
    let snap = rt.snapshot();
    let (act, args) = node_on_tap_call(find_render_node(&snap.tree, "cb").unwrap()).unwrap();
    rt.dispatch_action(&act, &args, &host).await.unwrap();
    assert_eq!(rt.state().get("agreed"), Some(&RuntimeValue::Bool(true)));

    // 3. progress: fixed width, :fill width, and max=0 guard
    let src_prog = r##"
(app DecompProg
  (screen Home
    (state val :float 0.5)
    (state mx :float 1.0)
    (view
      (vstack :id "root"
        (progress :id "p_fixed" :value val :max mx :width 200)
        (progress :id "p_fill" :value val :max mx :width :fill)))))
"##;
    let (out, app) = apply_and_verify(
        src_prog,
        &[
            RewriteOp::DecomposeNode {
                node_id: "p_fixed".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "p_fill".to_string(),
            },
        ],
    )
    .expect("decompose progress");
    assert!(!out.contains("(progress "));
    let mut rt = Runtime::new(app).unwrap();
    // 50% shows both fill and rem branches
    let snap = rt.snapshot();
    assert!(find_render_node(&snap.tree, "p_fill_fill").is_some());
    assert!(find_render_node(&snap.tree, "p_fill_rem").is_some());
    // 0% and max=0 guard: no NaN, fill omitted, rem present
    rt.set_state("mx", RuntimeValue::Float(0.0)).unwrap();
    let snap = rt.snapshot();
    assert!(find_render_node(&snap.tree, "p_fill_fill").is_none());
    assert!(find_render_node(&snap.tree, "p_fill_rem").is_some());
    // 100%: fill present, rem omitted
    rt.set_state("mx", RuntimeValue::Float(1.0)).unwrap();
    rt.set_state("val", RuntimeValue::Float(1.0)).unwrap();
    let snap = rt.snapshot();
    assert!(find_render_node(&snap.tree, "p_fill_fill").is_some());
    assert!(find_render_node(&snap.tree, "p_fill_rem").is_none());

    // 4. spinner (zstack base ring + rotating partial-border arc)
    let src_spin = r##"
(app DecompSpin
  (screen Home
    (view
      (vstack :id "root"
        (spinner :id "sp" :size 32 :color "#DC2626")))))
"##;
    let (out, app) = apply_and_verify(
        src_spin,
        &[RewriteOp::DecomposeNode {
            node_id: "sp".to_string(),
        }],
    )
    .expect("decompose spinner");
    assert!(!out.contains("(spinner "));
    assert!(out.contains(":border-top 3"));
    assert!(out.contains(":border-right 3"));
    assert!(out.contains("rotate=360"));
    let rt = Runtime::new(app).unwrap();
    let snap = rt.snapshot();
    assert_eq!(find_render_node(&snap.tree, "sp").unwrap().kind, "zstack");
    assert!(find_render_node(&snap.tree, "sp_track").is_some());
    assert!(find_render_node(&snap.tree, "sp_arc").is_some());

    // 5. segmented: option children + dynamic :options
    let src_seg = r##"
(app DecompSeg
  (screen Home
    (state choice :string "a")
    (state opts : (list :string) ["x" "y"])
    (view
      (vstack :id "root"
        (segmented :id "seg_static" :bind choice
          (option :id "sa" :value "a" :label "A")
          (option :id "sb" :value "b" :label "B"))
        (segmented :id "seg_dyn" :bind choice :options opts)))))
"##
    .replace(": (list :string)", "(list :string)");
    let (out, app) = apply_and_verify(
        &src_seg,
        &[
            RewriteOp::DecomposeNode {
                node_id: "seg_static".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "seg_dyn".to_string(),
            },
        ],
    )
    .expect("decompose segmented");
    assert!(!out.contains("(segmented "));
    let mut rt = Runtime::new(app).unwrap();
    let snap = rt.snapshot();
    let (act, args) = node_on_tap_call(find_render_node(&snap.tree, "sb").unwrap()).unwrap();
    rt.dispatch_action(&act, &args, &host).await.unwrap();
    assert_eq!(
        rt.state().get("choice"),
        Some(&RuntimeValue::Str("b".to_string()))
    );

    // 6. radio-group (option children + dynamic :options)
    let src_rg = r##"
(app DecompRg
  (screen Home
    (state plan :string "free")
    (state opts (list :string) ["free" "pro"])
    (view
      (vstack :id "root"
        (radio-group :id "rg_static" :bind plan
          (option :id "r_free" :value "free" :label "Free")
          (option :id "r_pro" :value "pro" :label "Pro"))
        (radio-group :id "rg_dyn" :bind plan :options opts)))))
"##;
    let (out, app) = apply_and_verify(
        src_rg,
        &[
            RewriteOp::DecomposeNode {
                node_id: "rg_static".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "rg_dyn".to_string(),
            },
        ],
    )
    .expect("decompose radio-group");
    assert!(!out.contains("(radio-group "));
    let mut rt = Runtime::new(app).unwrap();
    let snap = rt.snapshot();
    let (act, args) = node_on_tap_call(find_render_node(&snap.tree, "r_pro").unwrap()).unwrap();
    rt.dispatch_action(&act, &args, &host).await.unwrap();
    assert_eq!(
        rt.state().get("plan"),
        Some(&RuntimeValue::Str("pro".to_string()))
    );

    // 7. stepper (:int and :float clamp coercion + dynamic :disabled + :on-change)
    let src_step = r##"
(app DecompStep
  (screen Home
    (state qty :int 5)
    (state ratio :float 0.5)
    (state locked :bool false)
    (state ticks :int 0)
    (action bump [] (set! ticks (+ ticks 1)))
    (view
      (vstack :id "root"
        (stepper :id "st_int" :bind qty :min 0 :max 6 :step 2 :disabled locked :on-change (call bump) :label "Qty")
        (stepper :id "st_flt" :bind ratio :min 0 :max 1.0 :step 0.25 :label "Ratio")))))
"##;
    let (out, app) = apply_and_verify(
        src_step,
        &[
            RewriteOp::DecomposeNode {
                node_id: "st_int".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "st_flt".to_string(),
            },
        ],
    )
    .expect("decompose stepper");
    assert!(!out.contains("(stepper "));
    let mut rt = Runtime::new(app).unwrap();
    let snap = rt.snapshot();
    let (inc_act, inc_args) =
        node_on_tap_call(find_render_node(&snap.tree, "st_int_inc").unwrap()).unwrap();
    rt.dispatch_action(&inc_act, &inc_args, &host)
        .await
        .unwrap();
    assert_eq!(rt.state().get("qty"), Some(&RuntimeValue::Int(6)));
    assert_eq!(rt.state().get("ticks"), Some(&RuntimeValue::Int(1)));
    let (flt_inc, flt_args) =
        node_on_tap_call(find_render_node(&snap.tree, "st_flt_inc").unwrap()).unwrap();
    rt.dispatch_action(&flt_inc, &flt_args, &host)
        .await
        .unwrap();
    assert_eq!(rt.state().get("ratio"), Some(&RuntimeValue::Float(0.75)));
    rt.set_state("locked", RuntimeValue::Bool(true)).unwrap();
    let (dec_act, dec_args) =
        node_on_tap_call(find_render_node(&snap.tree, "st_int_dec").unwrap()).unwrap();
    rt.dispatch_action(&dec_act, &dec_args, &host)
        .await
        .unwrap();
    assert_eq!(rt.state().get("qty"), Some(&RuntimeValue::Int(6)));

    // 8. disclosure (:label and disclosure-header preserving props)
    let src_disc = r##"
(app DecompDisc
  (screen Home
    (state open1 :bool false)
    (state open2 :bool false)
    (view
      (vstack :id "root"
        (disclosure :id "d_lbl" :bind open1 :label "Details"
          (text :id "d_lbl_b" :value "More info"))
        (disclosure :id "d_rich" :bind open2
          (disclosure-header :id "d_rich_h" :gap 12 :padding 6 :bg "#F3F4F6" :radius 8
            (text :id "d_rich_t" :value "Rich header"))
          (text :id "d_rich_b" :value "Rich body"))))))
"##;
    let (out, app) = apply_and_verify(
        src_disc,
        &[
            RewriteOp::DecomposeNode {
                node_id: "d_lbl".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "d_rich".to_string(),
            },
        ],
    )
    .expect("decompose disclosure");
    assert!(!out.contains("(disclosure "));
    assert!(!out.contains("(disclosure-header "));
    assert!(out.contains(":padding 6"));
    assert!(out.contains(":bg \"#F3F4F6\""));
    let mut rt = Runtime::new(app).unwrap();
    let snap = rt.snapshot();
    assert!(find_render_node(&snap.tree, "d_rich_b").is_none());
    let (act, args) =
        node_on_tap_call(find_render_node(&snap.tree, "d_rich_hdr").unwrap()).unwrap();
    rt.dispatch_action(&act, &args, &host).await.unwrap();
    let snap = rt.snapshot();
    assert!(find_render_node(&snap.tree, "d_rich_b").is_some());

    // 9. tabs with M5 first-non-disabled fallback
    let src_tabs = r##"
(app DecompTabs
  (screen Home
    (state cur :string "nonexistent")
    (view
      (vstack :id "root"
        (tabs :id "tb" :bind cur :position :bottom
          (tab :id "t0" :value "disabled_first" :label "Off" :disabled true
            (text :id "t0_b" :value "Disabled body"))
          (tab :id "t1" :value "active_fallback" :label "Fallback" :size 16 :color "#111827" :accent "#DC2626"
            (text :id "t1_b" :value "Fallback body"))
          (tab :id "t2" :value "third" :label "Third"
            (text :id "t2_b" :value "Third body")))))))
"##;
    let (out, app) = apply_and_verify(
        src_tabs,
        &[RewriteOp::DecomposeNode {
            node_id: "tb".to_string(),
        }],
    )
    .expect("decompose tabs");
    assert!(!out.contains("(tabs "));
    assert!(!out.contains("(tab "));
    let mut rt = Runtime::new(app).unwrap();
    let snap = rt.snapshot();
    // Unmatched state falls back to first non-disabled tab (t1, NOT t0!)
    assert!(find_render_node(&snap.tree, "t1_b").is_some());
    assert!(find_render_node(&snap.tree, "t0_b").is_none());
    let (act, args) = node_on_tap_call(find_render_node(&snap.tree, "t2").unwrap()).unwrap();
    rt.dispatch_action(&act, &args, &host).await.unwrap();
    let snap = rt.snapshot();
    assert!(find_render_node(&snap.tree, "t2_b").is_some());

    // 10. link (single-file automatically adds url/open capability)
    let src_link = r##"
(app DecompLink
  (screen Home
    (view
      (vstack :id "root"
        (link :id "lk" :url "https://example.com" :label "Docs")))))
"##;
    let (out, app) = apply_and_verify(
        src_link,
        &[RewriteOp::DecomposeNode {
            node_id: "lk".to_string(),
        }],
    )
    .expect("decompose link");
    assert!(!out.contains("(link "));
    assert!(out.contains("url/open"));
    let mut rt = Runtime::new(app).unwrap();
    let snap = rt.snapshot();
    let (act, args) = node_on_tap_call(find_render_node(&snap.tree, "lk").unwrap()).unwrap();
    let host = MockCapabilityHost::new();
    rt.dispatch_action(&act, &args, &host).await.unwrap();
    assert_eq!(host.calls().len(), 1);
    assert_eq!(host.calls()[0].capability, "url/open");
}

#[test]
fn decompose_node_multi_screen_scoping_component_rules_and_multifile_link() {
    // with_default_screen qualifies unscoped node_id
    let scoped = RewriteOp::DecomposeNode {
        node_id: "sp".to_string(),
    }
    .with_default_screen("Details");
    assert_eq!(
        scoped,
        RewriteOp::DecomposeNode {
            node_id: "Details::sp".to_string(),
        }
    );

    // Component scope: progress & spinner allowed; toggle rejected
    let comp_src = r##"
(app CompDecomp
  (component Badge [pct :float]
    (view
      (vstack :id "c_root"
        (progress :id "c_prog" :value pct :max 1.0)
        (spinner :id "c_spin" :size 20))))
  (component ToggleCard [flag :bool]
    (view
      (vstack :id "tc_root"
        (toggle :id "tc_tg" :bind flag))))
  (screen Home
    (state on :bool false)
    (view
      (vstack :id "root"
        (Badge :id "b1" :pct 0.5)))))
"##;
    let resolved = refinel_core::resolve_app(comp_src, None, |_| Err("no imports".to_string()))
        .expect("resolve comp app");
    let res = refinel_core::apply_rewrite_to_project_scoped(
        &resolved,
        comp_src,
        &std::collections::BTreeMap::new(),
        Some("Badge"),
        &RewriteOp::DecomposeNode {
            node_id: "c_prog".to_string(),
        },
    )
    .expect("progress inside component");
    assert!(!res.main_source.contains("(progress "));
    assert!(verify_source(&res.main_source).valid);

    let res_spin = refinel_core::apply_rewrite_to_project_scoped(
        &resolved,
        comp_src,
        &std::collections::BTreeMap::new(),
        Some("Badge"),
        &RewriteOp::DecomposeNode {
            node_id: "c_spin".to_string(),
        },
    )
    .expect("spinner inside component");
    assert!(!res_spin.main_source.contains("(spinner "));
    assert!(verify_source(&res_spin.main_source).valid);

    let err = refinel_core::apply_rewrite_to_project_scoped(
        &resolved,
        comp_src,
        &std::collections::BTreeMap::new(),
        Some("ToggleCard"),
        &RewriteOp::DecomposeNode {
            node_id: "tc_tg".to_string(),
        },
    )
    .expect_err("stateful toggle inside component must fail");
    assert!(
        err.to_string().contains("stateful widget"),
        "unexpected error: {err}"
    );

    // Multi-file imported component: decomposing progress patches the component file atomically
    let dir = std::env::temp_dir().join(format!(
        "refinel_decomp_multifile_{}",
        refinel_core::generate_uuid_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let comp_file = dir.join("meter.rfl");
    let main_file = dir.join("app.rfl");
    let comp_src_file = r##"(component Meter [v :float]
  (view
    (vstack :id "meter_root"
      (progress :id "meter_bar" :value v :max 1.0 :width :fill))))
"##;
    let main_src = r##"(app MultiFileDecomp
  (import "meter.rfl")
  (screen Home
    (view
      (vstack :id "home_root"
        (Meter :id "m1" :v 0.4)
        (link :id "home_link" :url "https://refinel.dev" :label "Website"))))
  (screen About
    (view
      (vstack :id "about_root"
        (link :id "about_link" :url "https://example.com" :label "About")))))
"##;
    std::fs::write(&comp_file, comp_src_file).unwrap();
    std::fs::write(&main_file, main_src).unwrap();
    let resolved =
        refinel_core::resolve_app_from_path(main_src, &main_file).expect("resolve multifile app");
    let mut comp_files = std::collections::BTreeMap::new();
    let comp_key = resolved
        .segments
        .iter()
        .find_map(|s| s.file.clone())
        .expect("imported component segment");
    comp_files.insert(comp_key.clone(), comp_src_file.to_string());
    let proj_res = refinel_core::apply_rewrite_to_project_scoped(
        &resolved,
        main_src,
        &comp_files,
        Some("Meter"),
        &RewriteOp::DecomposeNode {
            node_id: "meter_bar".to_string(),
        },
    )
    .expect("decompose progress in imported component");
    assert_eq!(proj_res.main_source, main_src);
    let updated_comp = proj_res.component_files.get(&comp_key).unwrap();
    assert!(!updated_comp.contains("(progress "));
    assert!(updated_comp.contains(":flex"));
    std::fs::write(&comp_file, updated_comp).unwrap();
    let re_resolved =
        refinel_core::resolve_app_from_path(&proj_res.main_source, &main_file).expect("re-resolve");
    let report = refinel_core::verify_app(&re_resolved.virtual_source, &re_resolved.app);
    assert!(
        report.valid,
        "re-resolved multifile app invalid: {:?}",
        report.diagnostics
    );

    // Multi-screen link decompose adds url/open to main file and targets only the scoped screen
    let proj_link = refinel_core::apply_rewrite_to_project_in_screen(
        &re_resolved,
        main_src,
        &proj_res.component_files,
        &RewriteOp::DecomposeNode {
            node_id: "about_link".to_string(),
        },
        Some("About"),
    )
    .expect("decompose link in About screen");
    assert!(proj_link.main_source.contains("url/open"));
    assert!(proj_link.main_source.contains("(link :id \"home_link\""));
    assert!(!proj_link.main_source.contains("(link :id \"about_link\""));
    let _ = std::fs::remove_dir_all(&dir);

    // Screen-root decomposable widget is allowed
    let root_widget = r##"
(app RootToggle
  (screen Home
    (state on :bool false)
    (view
      (toggle :id "root_tg" :bind on :label "Enabled"))))
"##;
    let (out, _app) = apply_and_verify(
        root_widget,
        &[RewriteOp::DecomposeNode {
            node_id: "root_tg".to_string(),
        }],
    )
    .expect("decompose screen-root toggle");
    assert!(!out.contains("(toggle "));

    // Collision-free loop variable when __refinel_opt is already in scope
    let loop_src = r##"
(app LoopCollision
  (screen Home
    (state choice :string "a")
    (state rows (list :string) ["row1"])
    (state opts (list :string) ["a" "b"])
    (view
      (vstack :id "root"
        (for :id "rows_for" [__refinel_opt rows]
          (segmented :id "seg_in_loop" :bind choice :options opts))))))
"##;
    let (out, _app) = apply_and_verify(
        loop_src,
        &[RewriteOp::DecomposeNode {
            node_id: "seg_in_loop".to_string(),
        }],
    )
    .expect("decompose segmented inside colliding for loop");
    assert!(
        out.contains("__refinel_opt_2"),
        "expected collision-free loop var __refinel_opt_2 in: {out}"
    );
}

#[test]
fn decompose_progress_static_max_and_hstack_default_fill_width() {
    // 1. Literal positive :max omits dead (<= (to-float ...) 0.0) guard for Swift 6 -warnings-as-errors;
    //    literal non-positive :max emits 0.0; dynamic :max keeps runtime guard.
    let src = r##"
(app ProgMax
  (screen Home
    (state mx :float 2.0)
    (view
      (vstack :id "root"
        (progress :id "p_pos" :value 0.5 :max 1.0 :width :fill)
        (progress :id "p_zero" :value 0.5 :max 0.0 :width :fill)
        (progress :id "p_dyn" :value 0.5 :max mx :width :fill)))))
"##;
    let (out, _app) = apply_and_verify(
        src,
        &[
            RewriteOp::DecomposeNode {
                node_id: "p_pos".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "p_zero".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "p_dyn".to_string(),
            },
        ],
    )
    .expect("decompose progress variants");
    let pos_line = out
        .lines()
        .find(|l| l.contains("\"p_pos\""))
        .expect("p_pos");
    assert!(
        !pos_line.contains("<= (to-float"),
        "dead guard emitted for positive literal max: {pos_line}"
    );
    assert!(
        pos_line.contains("(clamp (/ (to-float 0.5) 1.0) 0.0 1.0)"),
        "unexpected p_pos: {pos_line}"
    );

    let zero_line = out
        .lines()
        .find(|l| l.contains("\"p_zero\""))
        .expect("p_zero");
    assert!(
        zero_line.contains("(> 0.0 0.0)"),
        "non-positive literal max should use 0.0 ratio: {zero_line}"
    );
    assert!(
        !zero_line.contains("/ (to-float 0.5)"),
        "non-positive literal max should not divide: {zero_line}"
    );

    let dyn_line = out
        .lines()
        .find(|l| l.contains("\"p_dyn\""))
        .expect("p_dyn");
    assert!(
        dyn_line.contains("(<= (to-float mx) 0.0)"),
        "dynamic max must keep guard: {dyn_line}"
    );

    // 2. Decomposed segmented, toggle, stepper emit :width :fill when width is omitted, and keep explicit width
    let layout_src = r##"
(app HStackFill
  (screen Home
    (state on :bool false)
    (state choice :string "a")
    (state qty :int 1)
    (view
      (vstack :id "root"
        (segmented :id "seg_auto" :bind choice
          (option :id "sa" :value "a" :label "Day")
          (option :id "sb" :value "b" :label "Week"))
        (segmented :id "seg_fixed" :bind choice :width 240
          (option :id "sc" :value "a" :label "Day")
          (option :id "sd" :value "b" :label "Week"))
        (toggle :id "tg_auto" :bind on :label "Alerts")
        (stepper :id "st_auto" :bind qty :min 0 :max 10 :step 1 :label "Qty")))))
"##;
    let (out, _app) = apply_and_verify(
        layout_src,
        &[
            RewriteOp::DecomposeNode {
                node_id: "seg_auto".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "seg_fixed".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "tg_auto".to_string(),
            },
            RewriteOp::DecomposeNode {
                node_id: "st_auto".to_string(),
            },
        ],
    )
    .expect("decompose layout widgets");
    for id in ["seg_auto", "tg_auto", "st_auto"] {
        let line = out
            .lines()
            .find(|l| l.contains(&format!("\"{id}\"")))
            .expect(id);
        assert!(
            line.contains(":width :fill"),
            "{id} must default to :width :fill: {line}"
        );
    }
    let seg_line = out
        .lines()
        .find(|l| l.contains("\"seg_auto\""))
        .expect("seg_auto");
    assert!(
        seg_line.contains(":color \"#111827\""),
        "decomposed segmented with hardcoded light pill bg must emit dark fallback text color: {seg_line}"
    );
    let fixed_line = out
        .lines()
        .find(|l| l.contains("\"seg_fixed\""))
        .expect("seg_fixed");
    assert!(
        fixed_line.contains(":width 240"),
        "explicit width must be preserved: {fixed_line}"
    );
    assert!(
        !fixed_line.contains(":width :fill"),
        "explicit width must not also emit :width :fill: {fixed_line}"
    );
}

#[test]
fn verify_rejects_nested_unbounded_same_axis_scroll_containers() {
    let vertical_bad = r#"(app NestedScrollV
  (screen Home
    (view
      (vstack :id "outer" :scroll :vertical
        (vstack :id "inner" :scroll :vertical
          (text :id "body" :value "Nested"))))))"#;
    let repo = verify_source(vertical_bad);
    assert!(
        !repo.valid,
        "expected nested vertical scroll rejection: {:?}",
        repo.diagnostics
    );
    assert!(
        repo.diagnostics
            .iter()
            .any(|d| d.code == "nested_scroll_unbounded")
    );

    let vertical_ok = r#"(app NestedScrollVOk
  (screen Home
    (view
      (vstack :id "outer" :scroll :vertical
        (vstack :id "inner" :scroll :vertical :height 80
          (text :id "body" :value "Nested"))))))"#;
    let repo_ok = verify_source(vertical_ok);
    assert!(
        repo_ok.valid,
        "finite inner vertical scroll should verify: {:?}",
        repo_ok.diagnostics
    );

    let horizontal_bad = r#"(app NestedScrollH
  (screen Home
    (view
      (hstack :id "outer" :scroll :horizontal
        (hstack :id "inner" :scroll :horizontal
          (text :id "body" :value "Nested"))))))"#;
    let hrepo = verify_source(horizontal_bad);
    assert!(
        !hrepo.valid,
        "expected nested horizontal scroll rejection: {:?}",
        hrepo.diagnostics
    );
    assert!(
        hrepo
            .diagnostics
            .iter()
            .any(|d| d.code == "nested_scroll_unbounded")
    );

    let horizontal_ok = r#"(app NestedScrollHOk
  (screen Home
    (view
      (hstack :id "outer" :scroll :horizontal
        (hstack :id "inner" :scroll :horizontal :width 120
          (text :id "body" :value "Nested"))))))"#;
    let hrepo_ok = verify_source(horizontal_ok);
    assert!(
        hrepo_ok.valid,
        "finite inner horizontal scroll should verify: {:?}",
        hrepo_ok.diagnostics
    );

    let percent_bad = r#"(app NestedScrollPct
  (screen Home
    (view
      (vstack :id "outer" :scroll :vertical
        (vstack :id "inner" :scroll :vertical :height 50%
          (text :id "body" :value "Nested"))))))"#;
    let prepo = verify_source(percent_bad);
    assert!(
        !prepo.valid,
        "percent inner scroll height is unbounded: {:?}",
        prepo.diagnostics
    );
}

#[test]
fn verify_rejects_nested_interactive_controls_inside_button_or_link() {
    let button_in_button = r#"(app NestedButton
  (screen Home
    (view
      (vstack :id "root"
        (button :id "outer" :label "Outer"
          (button :id "inner" :label "Inner"))))))"#;
    let rep = verify_source(button_in_button);
    assert!(
        !rep.valid,
        "expected button inside button rejection: {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "nested_interactive_control")
    );

    let button_in_link = r#"(app NestedLink
  (screen Home
    (view
      (vstack :id "root"
        (link :id "outer" :label "Outer" :url "https://example.com"
          (button :id "inner" :label "Inner"))))))"#;
    let lrep = verify_source(button_in_link);
    assert!(
        !lrep.valid,
        "expected button inside link rejection: {:?}",
        lrep.diagnostics
    );
    assert!(
        lrep.diagnostics
            .iter()
            .any(|d| d.code == "nested_interactive_control")
    );
}

mod async_intermediate_commit_tests {
    use super::*;
    use std::future::Future;
    use std::sync::{Arc, Mutex};

    struct ObservingHost {
        snapshot_loading: Arc<Mutex<Option<bool>>>,
        fail: bool,
    }

    impl CapabilityHost for ObservingHost {
        fn invoke(
            &self,
            capability: &str,
            _args: &[RuntimeValue],
        ) -> impl Future<Output = Result<RuntimeValue, RuntimeError>> + Send {
            let snapshot = Arc::clone(&self.snapshot_loading);
            let fail = self.fail;
            let capability = capability.to_string();
            async move {
                let observed = *snapshot.lock().unwrap();
                assert_eq!(
                    observed,
                    Some(true),
                    "await must observe committed loading=true before capability invoke"
                );
                if fail {
                    return Err(RuntimeError::CapabilityFailed {
                        capability,
                        message: "boom".to_string(),
                    });
                }
                Ok(RuntimeValue::some(RuntimeValue::Str("loaded".to_string())))
            }
        }
    }

    const ASYNC_SOURCE: &str = r#"
(app AsyncIntermediate
  (capabilities
    (use storage/get))
  (state loading :bool false)
  (state result :string "")
  (state log :string "")
  (action load []
    (do
      (set! loading true)
      (set! result "")
      (set! log (str log "start;"))
      (let [res (storage/get "key")]
        (do
          (match res
            (case (some value) (set! result value))
            (case none (set! result "none")))
          (set! loading false)
          (set! log (str log "done;"))))))
  (screen Home
    (action on-loading []
      (set! log (str log "loading=" (if loading "1" "0") ";")))
    (on-change loading (call on-loading))
    (view
      (vstack :id "root"
        (text :id "status" :value log)))))
"#;

    #[tokio::test]
    async fn intermediate_commit_at_await_and_observer_callback() {
        let source = ASYNC_SOURCE;
        let app = parse_app(source).expect("parse async app");
        let report = verify_source(source);
        assert!(report.valid, "verify: {:?}", report.diagnostics);
        let mut rt = Runtime::new(app).expect("runtime");
        let snapshot = Arc::new(Mutex::new(None));
        let host = ObservingHost {
            snapshot_loading: Arc::clone(&snapshot),
            fail: false,
        };
        type SeenDiff = (Option<bool>, Option<RuntimeValue>);
        type SeenDiffs = Arc<Mutex<Vec<SeenDiff>>>;
        let seen_diffs: SeenDiffs = Arc::new(Mutex::new(Vec::new()));
        let snap_for_observer = Arc::clone(&snapshot);
        let seen_for_observer = Arc::clone(&seen_diffs);
        let diff = rt
            .dispatch_action_with_observer("load", &[], &host, move |runtime, diff| {
                let loading = runtime
                    .state()
                    .get("loading")
                    .and_then(RuntimeValue::as_bool);
                *snap_for_observer.lock().unwrap() = loading;
                seen_for_observer
                    .lock()
                    .unwrap()
                    .push((loading, diff.state_changes.get("loading").cloned()));
            })
            .await
            .expect("dispatch load");
        let seen_diffs = seen_diffs.lock().unwrap();
        assert_eq!(seen_diffs.len(), 1);
        assert_eq!(seen_diffs[0].0, Some(true));
        assert_eq!(seen_diffs[0].1, Some(RuntimeValue::Bool(true)));
        assert_eq!(rt.state().get("loading"), Some(&RuntimeValue::Bool(false)));
        assert_eq!(
            rt.state().get("result"),
            Some(&RuntimeValue::Str("loaded".to_string()))
        );
        assert_eq!(
            rt.state().get("log"),
            Some(&RuntimeValue::Str(
                "start;loading=1;done;loading=0;".to_string()
            ))
        );
        assert_eq!(
            diff.state_changes.get("loading"),
            Some(&RuntimeValue::Bool(false))
        );
        assert!(
            diff.full_tree.is_some(),
            "cumulative diff must carry final tree"
        );
        assert!(diff.animations.is_empty());
    }

    #[tokio::test]
    async fn capability_failure_preserves_pre_await_committed_state() {
        let app = parse_app(ASYNC_SOURCE).expect("parse async app");
        let mut rt = Runtime::new(app).expect("runtime");
        let snapshot = Arc::new(Mutex::new(None));
        let host = ObservingHost {
            snapshot_loading: Arc::clone(&snapshot),
            fail: true,
        };
        let snap_for_observer = Arc::clone(&snapshot);
        let intermediate_count = Arc::new(Mutex::new(0usize));
        let count_for_observer = Arc::clone(&intermediate_count);
        let err = rt
            .dispatch_action_with_observer("load", &[], &host, move |runtime, _diff| {
                *count_for_observer.lock().unwrap() += 1;
                *snap_for_observer.lock().unwrap() = runtime
                    .state()
                    .get("loading")
                    .and_then(RuntimeValue::as_bool);
            })
            .await
            .expect_err("capability failure must propagate");
        assert!(matches!(err, RuntimeError::CapabilityFailed { .. }));
        assert_eq!(*intermediate_count.lock().unwrap(), 1);
        assert_eq!(rt.state().get("loading"), Some(&RuntimeValue::Bool(true)));
        assert_eq!(
            rt.state().get("log"),
            Some(&RuntimeValue::Str("start;loading=1;".to_string()))
        );
    }
}
