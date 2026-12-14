use refinel_core::ast::{App, LiteralValue, PropValue, TokenCategory, ViewKind};
use refinel_core::runtime::{ColorTokenSnapshot, NumberTokenSnapshot};
use refinel_core::{
    ColorPair, CompileError, CompiledBundle, CompilerRegistry, MockCapabilityHost, PropProvenance,
    ResolvedPropValue, RewriteError, RewriteOp, Runtime, RuntimeError, RuntimeValue, Severity,
    TargetCompiler, TargetId, apply_and_verify, apply_rewrites, capability_supported_on,
    is_known_icon, known_capabilities, known_icons, parse_app, verify_app_for_target,
    verify_source, verify_source_for_target,
};
use serde_json::json;
use std::collections::BTreeMap;

const COUNTER_EXAMPLE_RFL: &str = include_str!("../../../examples/counter.rfl");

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
    assert!(app.screens[0].view.find_by_id("copy_btn").unwrap().prop("color").is_none());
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
    assert_eq!(diff1.state_changes.get("count"), Some(&RuntimeValue::Int(1)));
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
    assert_eq!(TargetId::all().len(), 5);
    assert_eq!(
        TargetId::all(),
        &[
            TargetId::SwiftUi,
            TargetId::Web,
            TargetId::Compose,
            TargetId::WinUi3,
            TargetId::Gtk4,
        ]
    );

    assert_eq!(TargetId::parse("swiftui"), Some(TargetId::SwiftUi));
    assert_eq!(TargetId::parse("SwiftUI"), Some(TargetId::SwiftUi));
    assert_eq!(TargetId::parse("web"), Some(TargetId::Web));
    assert_eq!(TargetId::parse(" web "), Some(TargetId::Web));
    assert_eq!(TargetId::parse("compose"), Some(TargetId::Compose));
    assert_eq!(TargetId::parse("jetpack-compose"), Some(TargetId::Compose));
    assert_eq!(TargetId::parse("jetpack_compose"), Some(TargetId::Compose));
    assert_eq!(TargetId::parse("winui3"), Some(TargetId::WinUi3));
    assert_eq!(TargetId::parse("winui"), Some(TargetId::WinUi3));
    assert_eq!(TargetId::parse("winui-3"), Some(TargetId::WinUi3));
    assert_eq!(TargetId::parse("gtk4"), Some(TargetId::Gtk4));
    assert_eq!(TargetId::parse("gtk"), Some(TargetId::Gtk4));
    assert_eq!(TargetId::parse("gtk-4"), Some(TargetId::Gtk4));
    assert_eq!(TargetId::parse("flutter"), None);
    assert_eq!(TargetId::parse(""), None);

    assert_eq!(TargetId::SwiftUi.as_str(), "swiftui");
    assert_eq!(TargetId::Web.as_str(), "web");
    assert_eq!(TargetId::Compose.as_str(), "compose");
    assert_eq!(TargetId::WinUi3.as_str(), "winui3");
    assert_eq!(TargetId::Gtk4.as_str(), "gtk4");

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
        target: TargetId::Web,
        file_name: "index.html",
    });
    registry.register(StubCompiler {
        target: TargetId::Compose,
        file_name: "HomeScreen.kt",
    });

    assert_eq!(
        registry.supported_targets(),
        vec!["compose".to_string(), "web".to_string()]
    );

    let web_bundle = registry.compile(TargetId::Web, &app).unwrap();
    assert_eq!(web_bundle.target, "web");
    assert_eq!(web_bundle.files.get("index.html").map(String::as_str), Some("app=CounterApp"));
    assert_eq!(web_bundle.permissions, vec!["clipboard/copy".to_string()]);

    // Alias lookup via compile_by_name
    let compose_bundle = registry.compile_by_name("jetpack-compose", &app).unwrap();
    assert_eq!(compose_bundle.target, "compose");
    assert!(compose_bundle.files.contains_key("HomeScreen.kt"));

    // Known TargetId that is not registered -> UnsupportedTarget
    let unregistered = registry.compile(TargetId::Gtk4, &app).unwrap_err();
    assert!(matches!(unregistered, CompileError::UnsupportedTarget(ref t) if t == "gtk4"));

    // Completely unknown target name -> UnsupportedTarget
    let unknown = registry.compile_by_name("flutter", &app).unwrap_err();
    assert!(matches!(unknown, CompileError::UnsupportedTarget(ref t) if t == "flutter"));
}

#[test]
fn verify_for_target_enforces_capability_support_matrix() {
    assert_eq!(
        known_capabilities(),
        &["clipboard/copy", "haptics/impact", "biometrics/authenticate"]
    );

    for &target in TargetId::all() {
        assert!(capability_supported_on("clipboard/copy", target));
        assert!(!capability_supported_on("foo/bar", target));
    }
    assert!(!capability_supported_on("haptics/impact", TargetId::Web));
    assert!(!capability_supported_on(
        "biometrics/authenticate",
        TargetId::Web
    ));
    for target in [
        TargetId::SwiftUi,
        TargetId::Compose,
        TargetId::WinUi3,
        TargetId::Gtk4,
    ] {
        assert!(capability_supported_on("haptics/impact", target));
        assert!(capability_supported_on("biometrics/authenticate", target));
    }

    // 1. clipboard/copy passes on Web, SwiftUi, and all other targets
    for &target in TargetId::all() {
        let rep = verify_source_for_target(COUNTER_RFL, Some(target));
        assert!(
            rep.valid,
            "counter.rfl (clipboard/copy) should verify for {}: {:?}",
            target, rep.diagnostics
        );
    }

    // 2. haptics/impact passes on native targets, fails with E014 on Web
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
    for target in [
        TargetId::SwiftUi,
        TargetId::Compose,
        TargetId::WinUi3,
        TargetId::Gtk4,
    ] {
        let rep = verify_source_for_target(haptics_app, Some(target));
        assert!(
            rep.valid,
            "haptics/impact should verify on {}: {:?}",
            target, rep.diagnostics
        );
    }
    let haptics_web = verify_source_for_target(haptics_app, Some(TargetId::Web));
    assert!(!haptics_web.valid);
    let e014_diags: Vec<_> = haptics_web
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.code == "E014")
        .collect();
    assert!(
        e014_diags.len() >= 2,
        "expected E014 on both (use ...) and call site, got: {:?}",
        haptics_web.diagnostics
    );
    assert!(e014_diags.iter().all(|d| {
        d.message.contains("haptics/impact") && d.message.contains("web")
    }));

    // StubCompiler using verify_app_for_target("", app, Some(Web)) rejects haptics/impact
    let haptics_ast = parse_app(haptics_app).unwrap();
    let app_web_rep = verify_app_for_target("", &haptics_ast, Some(TargetId::Web));
    assert!(!app_web_rep.valid);
    assert!(app_web_rep.diagnostics.iter().any(|d| d.code == "E014"));

    // 3. biometrics/authenticate passes on SwiftUi/native, fails with E014 on Web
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
    assert!(verify_source_for_target(bio_app, Some(TargetId::SwiftUi)).valid);
    let bio_web = verify_source_for_target(bio_app, Some(TargetId::Web));
    assert!(!bio_web.valid);
    assert!(
        bio_web
            .diagnostics
            .iter()
            .any(|d| d.code == "E014"
                && d.message.contains("biometrics/authenticate")
                && d.message.contains("web"))
    );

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
    let unknown_web = verify_source_for_target(unknown_cap_app, Some(TargetId::Web));
    assert!(!unknown_web.valid);
    assert!(
        unknown_web
            .diagnostics
            .iter()
            .any(|d| d.code == "unknown_capability")
    );
    assert!(
        !unknown_web.diagnostics.iter().any(|d| d.code == "E014"),
        "unknown capability should not emit E014"
    );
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
    assert!(parse_err.to_string().contains(":bind must be a state symbol"));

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

    let err_type = rt
        .set_state("memo", RuntimeValue::Int(42))
        .unwrap_err();
    assert!(matches!(err_type, RuntimeError::TypeError(_)));

    // set_state on bool flips `if` branch and produces full_tree
    let flip_diff = rt.set_state("copied", RuntimeValue::Bool(true)).unwrap();
    assert_eq!(flip_diff.revision, 2);
    assert!(flip_diff.full_tree.is_some());
    assert_eq!(
        rt.find_rendered_node("copied_notice").unwrap().active_branch,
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
    assert_eq!(known_icons().len(), 15);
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
    let icon_prop = rendered_btn.props.iter().find(|p| p.name == "icon").unwrap();
    assert_eq!(
        icon_prop.value,
        ResolvedPropValue::Icon {
            name: "copy".to_string(),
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
        json!({"type": "icon", "name": "copy"})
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


