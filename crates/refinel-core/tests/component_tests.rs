use refinel_core::ast::{App, LiteralValue, PropValue, TokenCategory, ViewNode};
use refinel_core::{
    MockCapabilityHost, ResolvedPropValue, RewriteError, RewriteOp, Runtime, apply_and_verify,
    parse_app, verify_source,
};

const COMPONENTS_EXAMPLE_RFL: &str = include_str!("../../../examples/components.rfl");

const BASE_TOKENS: &str = r##"
  (tokens
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text    :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))
"##;

fn app_source(body: &str) -> String {
    format!("(app Demo\n{BASE_TOKENS}\n{body})")
}

fn node<'a>(app: &'a App, id: &str) -> &'a ViewNode {
    app.screens[0]
        .view
        .find_by_id(id)
        .unwrap_or_else(|| panic!("node '{id}' not found"))
}

fn errors(source: &str) -> Vec<String> {
    let report = verify_source(source);
    report
        .diagnostics
        .iter()
        .filter(|d| d.severity == refinel_core::Severity::Error)
        .map(|d| d.message.clone())
        .collect()
}

const CARD_APP: &str = r##"
  (component Card [title :string accent :color pad :space on-open :action]
    (view
      (vstack :id "root" :padding pad :bg :color/surface
        (text :id "title" :value title :color accent)
        (text :id "shout" :value (str title "!") :color :color/text)
        (slot)
        (button :id "open" :label "Open" :on-tap (call on-open)))))

  (screen Home
    (state count :int 0)
    (action increment [] (set! count (+ count 1)))
    (view
      (vstack :id "home"
        (Card :id "profile" :title "Ryosei" :accent :color/primary :pad :space/md
              :on-open (call increment)
          (text :id "bio" :value (str count))))))
"##;

#[test]
fn component_instance_is_expanded_with_namespaced_ids() {
    let source = app_source(CARD_APP);
    let report = verify_source(&source);
    assert!(report.valid, "{:?}", report.diagnostics);
    let app = parse_app(&source).expect("parse");

    assert_eq!(app.components.len(), 1);
    let root = node(&app, "profile");
    assert_eq!(root.kind.as_str(), "vstack");
    let instance = root.instance.as_ref().expect("instance info");
    assert_eq!(instance.component, "Card");
    assert_eq!(root.component, None);
    assert_eq!(
        root.prop("padding").map(|p| &p.value),
        Some(&PropValue::TokenRef {
            category: TokenCategory::Space,
            name: "md".to_string(),
            raw: ":space/md".to_string(),
        })
    );

    let title = node(&app, "profile/title");
    assert_eq!(title.component.as_deref(), Some("Card"));
    assert_eq!(
        title.prop("value").map(|p| &p.value),
        Some(&PropValue::Literal(LiteralValue::Str("Ryosei".to_string())))
    );
    let value_span = title.prop("value").unwrap().value_span;
    assert_eq!(value_span.slice(&source), "\"Ryosei\"");
    assert!(matches!(
        title.prop("color").map(|p| &p.value),
        Some(PropValue::TokenRef { name, .. }) if name == "primary"
    ));

    let open = node(&app, "profile/open");
    assert_eq!(
        open.prop("on-tap").map(|p| &p.value),
        Some(&PropValue::ActionCall {
            name: "increment".to_string(),
            args: Vec::new(),
        })
    );

    // Slot content keeps its own id and stays editable from the screen.
    let bio = node(&app, "bio");
    assert_eq!(bio.component, None);
    let child_ids: Vec<_> = root
        .children
        .iter()
        .filter_map(|c| c.id.as_deref())
        .collect();
    assert_eq!(
        child_ids,
        vec!["profile/title", "profile/shout", "bio", "profile/open"]
    );
}

#[tokio::test]
async fn component_instance_renders_and_dispatches_actions() {
    let source = app_source(CARD_APP);
    let mut rt = Runtime::new(parse_app(&source).expect("parse")).expect("runtime");
    let shout = rt.find_rendered_node("profile/shout").expect("rendered");
    let value = shout.props.iter().find(|p| p.name == "value").unwrap();
    assert_eq!(
        value.value,
        ResolvedPropValue::String {
            value: "Ryosei!".to_string()
        }
    );

    let host = MockCapabilityHost::new();
    rt.dispatch_action("increment", &[], &host).await.unwrap();
    let bio = rt.find_rendered_node("bio").expect("rendered");
    let value = bio.props.iter().find(|p| p.name == "value").unwrap();
    assert_eq!(
        value.value,
        ResolvedPropValue::String {
            value: "1".to_string()
        }
    );
}

#[test]
fn components_example_is_valid() {
    let report = verify_source(COMPONENTS_EXAMPLE_RFL);
    assert!(report.valid, "{:?}", report.diagnostics);
    let app = parse_app(COMPONENTS_EXAMPLE_RFL).expect("parse");
    assert!(app.screens[0].view.find_by_id("today/title").is_some());
    assert!(app.screens[0].view.find_by_id("count_row/value").is_some());
}

#[test]
fn nested_components_pass_parameters_through() {
    let source = app_source(
        r##"
  (component Label [text :string tint :color]
    (view (text :id "root" :value text :color tint)))

  (component Pair [left :string right :string tint :color]
    (view
      (hstack :id "root"
        (Label :id "l" :text left :tint tint)
        (Label :id "r" :text (str right "?") :tint :color/text))))

  (screen Home
    (state name :string "Ada")
    (view
      (vstack :id "home"
        (Pair :id "p" :left name :right "Who" :tint :color/primary))))
"##,
    );
    let report = verify_source(&source);
    assert!(report.valid, "{:?}", report.diagnostics);
    let app = parse_app(&source).expect("parse");
    let left = node(&app, "p/l");
    assert!(matches!(
        left.prop("value").map(|p| &p.value),
        Some(PropValue::Expr { raw_source, .. }) if raw_source == "name"
    ));
    assert!(matches!(
        left.prop("color").map(|p| &p.value),
        Some(PropValue::TokenRef { name, .. }) if name == "primary"
    ));
    let right = node(&app, "p/r");
    assert!(matches!(
        right.prop("value").map(|p| &p.value),
        Some(PropValue::Expr { raw_source, .. }) if raw_source.contains("\"Who\"")
    ));
    assert_eq!(left.component.as_deref(), Some("Pair"));
}

#[tokio::test]
async fn call_site_expressions_are_not_captured_by_component_bindings() {
    let source = app_source(
        r##"
  (component Tags [prefix :string tags (list :string)]
    (view
      (vstack :id "root"
        (for :id "tag" [item tags] :key item
          (text :id "label" :value (str prefix item))))))

  (screen Home
    (state items (list :string) ["a" "b"])
    (view
      (vstack :id "home"
        (for :id "row" [item items] :key item
          (Tags :id "tags" :prefix item :tags ["x"])))))
"##,
    );
    let report = verify_source(&source);
    assert!(report.valid, "{:?}", report.diagnostics);
    let rt = Runtime::new(parse_app(&source).expect("parse")).expect("runtime");
    let mut values = Vec::new();
    fn collect(node: &refinel_core::RenderNode, out: &mut Vec<String>) {
        if node.kind == "text"
            && let Some(prop) = node.props.iter().find(|p| p.name == "value")
            && let ResolvedPropValue::String { value } = &prop.value
        {
            out.push(value.clone());
        }
        for child in &node.children {
            collect(child, out);
        }
    }
    collect(rt.tree(), &mut values);
    assert_eq!(values, vec!["ax".to_string(), "bx".to_string()]);
}

#[test]
fn animate_on_inside_component_targets_the_instance() {
    let source = app_source(
        r##"
  (component Bump [on-press :action]
    (view
      (vstack :id "root"
        (text :id "dot" :value "*" :animate :pulse :animate-on :tap/btn)
        (button :id "btn" :label "Go" :on-tap (call on-press)))))

  (screen Home
    (action noop [] (do))
    (view
      (vstack :id "home"
        (Bump :id "a" :on-press (call noop))
        (Bump :id "b" :on-press (call noop)))))
"##,
    );
    let report = verify_source(&source);
    assert!(report.valid, "{:?}", report.diagnostics);
    let app = parse_app(&source).expect("parse");
    assert_eq!(node(&app, "a/dot").animate_on(), Some(("tap", "a/btn")));
    assert_eq!(node(&app, "b/dot").animate_on(), Some(("tap", "b/btn")));
}

#[test]
fn component_parse_errors_are_reported() {
    let cases: &[(&str, &str)] = &[
        (
            r#"(component Card [title :string] (view (text :id "t" :value title)))
               (screen Home (view (vstack :id "h" (Card :id "c" :title "x" :foo 3))))"#,
            "has no parameter ':foo'",
        ),
        (
            r#"(component Card [title :string] (view (text :id "t" :value title)))
               (screen Home (view (vstack :id "h" (Card :id "c"))))"#,
            "missing argument(s) :title",
        ),
        (
            r#"(component Card [] (view (vstack :id "t")))
               (screen Home (view (vstack :id "h" (Card :id "c" (text :id "x" :value "y")))))"#,
            "does not accept child nodes",
        ),
        (
            r#"(component Card [] (view (vstack :id "t")))
               (screen Home (view (vstack :id "h" (Card :title "x"))))"#,
            "has no parameter ':title'",
        ),
        (
            r#"(component Card [] (view (vstack :id "t")))
               (screen Home (view (vstack :id "h" (Card))))"#,
            "requires an :id",
        ),
        (
            r#"(component A [] (view (vstack :id "r" (B :id "b"))))
               (component B [] (view (vstack :id "r" (A :id "a"))))
               (screen Home (view (vstack :id "h")))"#,
            "cannot contain itself",
        ),
        (
            r#"(screen Home (view (vstack :id "h" (slot))))"#,
            "(slot) can only be used inside a component",
        ),
        (
            r#"(component Card [] (view (vstack :id "t" (slot) (slot))))
               (screen Home (view (vstack :id "h")))"#,
            "only one (slot)",
        ),
        (
            r#"(component Card [tint :color] (view (text :id "t" :value (str tint))))
               (screen Home (view (vstack :id "h")))"#,
            "can only be used directly as a property value",
        ),
        (
            r#"(component Card [tint :color] (view (text :id "t" :value "x" :color tint)))
               (screen Home (view (vstack :id "h" (Card :id "c" :tint 3))))"#,
            "expects a color token",
        ),
        (
            r#"(component card [] (view (vstack :id "t")))
               (screen Home (view (vstack :id "h")))"#,
            "must start with an uppercase letter",
        ),
        (
            r#"(component Card [on-press :action] (view (button :id "b" :label "x" :on-tap (call on-press 1))))
               (screen Home (view (vstack :id "h")))"#,
            "cannot take arguments here",
        ),
    ];
    for (body, expected) in cases {
        let source = app_source(body);
        let errs = errors(&source);
        assert!(
            errs.iter().any(|e| e.contains(expected)),
            "expected error containing {expected:?} for {body}, got {errs:?}"
        );
    }
}

#[test]
fn component_bodies_are_verified_without_instances() {
    // A body may only see its own parameters, not screen state or actions.
    let source = app_source(
        r#"(component Card [title :string]
             (view (vstack :id "r"
               (text :id "t" :value (str title count))
               (button :id "b" :label "x" :on-tap (call increment)))))
           (screen Home
             (state count :int 0)
             (action increment [] (set! count (+ count 1)))
             (view (vstack :id "h" (Card :id "c" :title "x"))))"#,
    );
    let errs = errors(&source);
    assert!(errs.iter().any(|e| e.contains("count")), "{errs:?}");
    assert!(
        errs.iter()
            .any(|e| e.contains("action 'increment' is not defined")),
        "{errs:?}"
    );

    let source = app_source(
        r#"(component Card [n :int] (view (text :id "t" :value n)))
           (screen Home (view (vstack :id "h")))"#,
    );
    let errs = errors(&source);
    assert!(
        errs.iter().any(|e| e.contains("property ':value'")),
        "{errs:?}"
    );
}

#[test]
fn component_argument_types_are_checked() {
    let source = app_source(
        r#"(component Card [n :int on-press :action] (view (button :id "t" :label (str n) :on-tap (call on-press))))
           (screen Home
             (state label :string "")
             (action bump [step :int] (do))
             (view (vstack :id "h"
               (Card :id "a" :n "three" :on-press (call bump 1))
               (Card :id "b" :n label :on-press (call bump))
               (Card :id "c" :n 3 :on-press (call missing)))))"#,
    );
    let errs = errors(&source);
    assert!(
        errs.iter()
            .any(|e| e.contains("argument ':n' of component 'Card'")),
        "{errs:?}"
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("expects 1 argument(s), got 0")),
        "{errs:?}"
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("action 'missing' is not defined")),
        "{errs:?}"
    );
}

#[test]
fn rewrites_edit_call_site_args_and_reject_internal_structure_changes() {
    let source = app_source(CARD_APP);

    // Changing a value that came from an argument edits the call site.
    let (updated, _) = apply_and_verify(
        &source,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "profile/title".to_string(),
            prop: "value".to_string(),
            value: LiteralValue::Str("Grace".to_string()),
        }],
    )
    .expect("edit argument");
    assert!(updated.contains(":title \"Grace\""), "{updated}");
    assert!(updated.contains(":value title"), "{updated}");

    // Changing a fixed property edits the definition.
    let (updated, _) = apply_and_verify(
        &source,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "profile/open".to_string(),
            prop: "label".to_string(),
            value: LiteralValue::Str("Go".to_string()),
        }],
    )
    .expect("edit definition");
    assert!(updated.contains(":label \"Go\""), "{updated}");

    // Internal structure is locked.
    let err = apply_and_verify(
        &source,
        &[RewriteOp::Remove {
            target: refinel_core::RemoveTarget::Node,
            name: "profile/open".to_string(),
            screen_name: None,
            category: None,
            shared: false,
        }],
    )
    .unwrap_err();
    assert!(matches!(err, RewriteError::InvalidOp(msg) if msg.contains("component 'Card'")));
    let err = apply_and_verify(
        &source,
        &[RewriteOp::InsertNode {
            target_parent_id: "profile".to_string(),
            index: 0,
            new_sexpr: r#"(text :id "extra" :value "x")"#.to_string(),
        }],
    )
    .unwrap_err();
    assert!(matches!(err, RewriteError::InvalidOp(_)));

    // The instance itself can be removed from the screen.
    let (updated, app) = apply_and_verify(
        &source,
        &[RewriteOp::Remove {
            target: refinel_core::RemoveTarget::Node,
            name: "profile".to_string(),
            screen_name: None,
            category: None,
            shared: false,
        }],
    )
    .expect("remove instance");
    assert!(!updated.contains("(Card :id"), "{updated}");
    assert!(updated.contains("(component Card"), "{updated}");
    assert!(app.screens[0].view.find_by_id("profile").is_none());
}

const BUTTON_APP: &str = r##"
  (component Button [label :string on-press :action]
    (view
      (button :id "root" :label label :bg :color/primary :color :color/surface :radius :radius/md
              :on-tap (call on-press))))

  (screen Home
    (state count :int 0)
    (action increment [] (set! count (+ count 1)))
    (view
      (vstack :id "home"
        (Button :id "plain" :label "Plain" :on-press (call increment))
        (Button :id "save" :label "Save" :on-press (call increment) :width 200 :bg :color/text))))
"##;

#[test]
fn instance_properties_override_the_component_root() {
    let source = app_source(BUTTON_APP);
    let report = verify_source(&source);
    assert!(report.valid, "{:?}", report.diagnostics);
    let app = parse_app(&source).expect("parse");

    let plain = node(&app, "plain");
    assert!(plain.prop("width").is_none());
    assert!(matches!(
        plain.prop("bg").map(|p| &p.value),
        Some(PropValue::TokenRef { name, .. }) if name == "primary"
    ));

    let save = node(&app, "save");
    assert_eq!(
        save.prop("width").map(|p| &p.value),
        Some(&PropValue::Literal(LiteralValue::Int(200)))
    );
    assert!(matches!(
        save.prop("bg").map(|p| &p.value),
        Some(PropValue::TokenRef { name, .. }) if name == "text"
    ));
    assert_eq!(save.props.iter().filter(|p| p.name == "bg").count(), 1);
    // Untouched definition properties are kept.
    assert!(matches!(
        save.prop("radius").map(|p| &p.value),
        Some(PropValue::TokenRef { name, .. }) if name == "md"
    ));
}

#[test]
fn instance_property_overrides_are_verified() {
    let source = app_source(&BUTTON_APP.replace(":width 200", ":width \"wide\""));
    let errs = errors(&source);
    assert!(errs.iter().any(|e| e.contains(":width")), "{errs:?}");

    let source = app_source(&BUTTON_APP.replace(":width 200", ":gap 4"));
    let errs = errors(&source);
    assert!(
        errs.iter()
            .any(|e| e.contains("is not a property of its root 'button' node")),
        "{errs:?}"
    );
}

#[test]
fn editing_an_instance_root_writes_overrides_at_the_call_site() {
    let source = app_source(BUTTON_APP);

    // An existing override is edited in place.
    let (updated, _) = apply_and_verify(
        &source,
        &[RewriteOp::SetNodePropLiteral {
            node_id: "save".to_string(),
            prop: "width".to_string(),
            value: LiteralValue::Int(240),
        }],
    )
    .expect("edit override");
    assert!(updated.contains(":width 240 :bg :color/text"), "{updated}");

    // A property from the definition becomes a new override for this instance only.
    let (updated, app) = apply_and_verify(
        &source,
        &[RewriteOp::SetNodePropToken {
            node_id: "plain".to_string(),
            prop: "radius".to_string(),
            token_ref: ":radius/md".to_string(),
        }],
    )
    .expect("add override");
    assert!(
        updated.contains(
            "(Button :id \"plain\" :label \"Plain\" :on-press (call increment) :radius :radius/md)"
        ),
        "{updated}"
    );
    assert_eq!(
        updated.matches(":radius :radius/md").count(),
        2,
        "{updated}"
    );
    assert!(node(&app, "save").prop("radius").is_some());

    // Removing an override restores the definition value.
    let (updated, app) = apply_and_verify(
        &source,
        &[RewriteOp::RemoveNodeProp {
            node_id: "save".to_string(),
            prop: "bg".to_string(),
        }],
    )
    .expect("remove override");
    assert!(!updated.contains(":bg :color/text"), "{updated}");
    assert!(matches!(
        node(&app, "save").prop("bg").map(|p| &p.value),
        Some(PropValue::TokenRef { name, .. }) if name == "primary"
    ));

    // Definition properties and arguments cannot be removed per instance.
    for prop in ["radius", "label"] {
        let err = apply_and_verify(
            &source,
            &[RewriteOp::RemoveNodeProp {
                node_id: "plain".to_string(),
                prop: prop.to_string(),
            }],
        )
        .unwrap_err();
        assert!(matches!(err, RewriteError::InvalidOp(_)), "{prop}: {err:?}");
    }
}

#[test]
fn component_preview_and_scoped_rewrites_edit_imported_and_inline_definitions() {
    use refinel_core::{
        RuntimeValue, apply_rewrite_to_project_scoped, build_component_preview_app,
        resolve_app_from_path,
    };
    use std::collections::BTreeMap;
    use std::path::Path;

    let example_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/imported_components.rfl");
    let source = std::fs::read_to_string(&example_path).expect("read imported_components.rfl");
    let resolved =
        resolve_app_from_path(&source, &example_path).expect("resolve imported_components.rfl");

    // Screen runtime exposes components metadata and component_name on instance nodes.
    let screen_rt = Runtime::new(resolved.app.clone()).expect("screen runtime");
    let screen_snap = screen_rt.snapshot();
    assert_eq!(screen_snap.tokens.screens, vec!["Home".to_string()]);
    assert!(
        screen_snap
            .tokens
            .components
            .iter()
            .any(|c| c.name == "StatCard")
    );
    let inst_root = screen_snap
        .tree
        .find_by_id("live_stat")
        .expect("live_stat root");
    assert_eq!(inst_root.component_name.as_deref(), Some("StatCard"));
    let inst_child = screen_snap
        .tree
        .find_by_id("live_stat/label")
        .expect("live_stat/label child");
    assert_eq!(inst_child.component_name.as_deref(), Some("StatCard"));

    // Standalone component preview preserves real internal IDs and accepts param overrides.
    let mut overrides = BTreeMap::new();
    overrides.insert(
        "label".to_string(),
        RuntimeValue::Str("REVENUE".to_string()),
    );
    overrides.insert("value".to_string(), RuntimeValue::Str("$99".to_string()));
    let preview_app =
        build_component_preview_app(&resolved.app, "StatCard", &overrides).expect("preview app");
    let preview_rt = Runtime::new(preview_app).expect("preview runtime");
    let preview_snap = preview_rt.snapshot();
    assert_eq!(preview_snap.screen, "StatCard");
    assert_eq!(preview_snap.tree.id, "card");
    assert!(preview_snap.tree.find_by_id("label").is_some());
    assert!(preview_snap.tree.find_by_id("__slot_preview").is_some());

    // Scoped property edit writes directly into components/stat_card.rfl.
    let prop_res = apply_rewrite_to_project_scoped(
        &resolved,
        &resolved.main_source,
        &resolved.component_files,
        Some("StatCard"),
        &RewriteOp::SetNodePropLiteral {
            node_id: "card".to_string(),
            prop: "width".to_string(),
            value: LiteralValue::Int(320),
        },
    )
    .expect("scoped property edit");
    assert_eq!(prop_res.main_source, resolved.main_source);
    let updated_comp = prop_res
        .component_files
        .get("components/stat_card.rfl")
        .expect("stat_card.rfl");
    assert!(updated_comp.contains(":width 320"), "{updated_comp}");

    // Scoped structural edit inserts a new node directly inside components/stat_card.rfl.
    let struct_res = apply_rewrite_to_project_scoped(
        &resolved,
        &resolved.main_source,
        &resolved.component_files,
        Some("StatCard"),
        &RewriteOp::InsertNode {
            target_parent_id: "card".to_string(),
            index: 1,
            new_sexpr: r#"(text :id "badge" :value "NEW" :size 11)"#.to_string(),
        },
    )
    .expect("scoped structural insert");
    let updated_comp = struct_res
        .component_files
        .get("components/stat_card.rfl")
        .expect("stat_card.rfl");
    assert!(updated_comp.contains(":id \"badge\""), "{updated_comp}");
}

#[tokio::test]
async fn shared_navbar_component_uses_app_actions_and_shared_state_and_preserves_document_instances()
 {
    use refinel_core::document::DocumentSpec;
    use refinel_core::printer::render_document;

    let source = app_source(
        r##"
  (state user-name :string "Alex")

  (action go-home [] (replace Home))
  (action go-settings [] (replace Settings))

  (component AppNavBar [active :string]
    (view
      (hstack :id "root" :gap :space/md :bg :color/surface :radius :radius/md
        (text :id "brand" :value user-name :color :color/text)
        (button :id "home_tab" :label "Home" :bg :color/surface :color :color/text
                :on-tap (call go-home)
                (when :active (= active "Home") :bg :color/primary))
        (button :id "settings_tab" :label "Settings" :bg :color/surface :color :color/text
                :on-tap (call go-settings)
                (when :active (= active "Settings") :bg :color/primary)))))

  (screen Home
    (view
      (vstack :id "root"
        (AppNavBar :id "nav" :active "Home")
        (text :id "heading" :value "Home Screen" :color :color/text))))

  (screen Settings
    (view
      (vstack :id "root"
        (AppNavBar :id "nav" :active "Settings")
        (text :id "heading" :value "Settings Screen" :color :color/text))))
"##,
    );

    let report = verify_source(&source);
    assert!(report.valid, "{:?}", report.diagnostics);
    let app = parse_app(&source).expect("parse shared navbar app");

    // Structured DocumentSpec must preserve unexpanded AppNavBar instances on every screen.
    let doc = DocumentSpec::from_app(&app);
    assert_eq!(doc.actions.len(), 2);
    assert_eq!(doc.components.len(), 1);
    assert_eq!(doc.components[0].name, "AppNavBar");
    assert_eq!(doc.screens[0].view.children[0].kind, "AppNavBar");
    assert_eq!(doc.screens[1].view.children[0].kind, "AppNavBar");
    let printed = render_document(&doc).expect("render document");
    assert!(
        printed.contains("(AppNavBar :id \"nav\" :active \"Home\")"),
        "{printed}"
    );
    assert!(
        printed.contains("(AppNavBar :id \"nav\" :active \"Settings\")"),
        "{printed}"
    );
    let reparsed = parse_app(&printed).expect("reparse rendered document");
    assert_eq!(DocumentSpec::from_app(&reparsed), doc);

    // Runtime dispatches shared app actions directly from the shared navbar component.
    let mut rt = Runtime::new(app).expect("runtime");
    assert_eq!(rt.active_screen(), "Home");
    let brand = rt.tree().find_by_id("nav/brand").expect("brand node");
    assert_eq!(
        brand
            .props
            .iter()
            .find(|p| p.name == "value")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::String {
            value: "Alex".to_string()
        })
    );

    let host = MockCapabilityHost::new();
    let diff = rt
        .dispatch_action("go-settings", &[], &host)
        .await
        .expect("go-settings");
    assert_eq!(diff.screen.as_deref(), Some("Settings"));
    assert_eq!(rt.active_screen(), "Settings");

    let diff = rt
        .dispatch_action("go-home", &[], &host)
        .await
        .expect("go-home");
    assert_eq!(diff.screen.as_deref(), Some("Home"));
    assert_eq!(rt.active_screen(), "Home");
}

#[test]
fn app_level_actions_reject_duplicates_and_screen_only_animate() {
    let dup_screen_action = app_source(
        r##"
  (action go-home [] (replace Home))
  (screen Home
    (action go-home [] (replace Home))
    (view (vstack :id "root")))
"##,
    );
    let errs = errors(&dup_screen_action);
    assert!(
        errs.iter()
            .any(|e| e.contains("duplicates an app-level shared action")),
        "{errs:?}"
    );

    let animate_in_app_action = app_source(
        r##"
  (action pulse-root [] (animate "root"))
  (screen Home
    (view (vstack :id "root" :animate :pulse)))
"##,
    );
    let errs = errors(&animate_in_app_action);
    assert!(
        errs.iter().any(|e| e.contains("animate target 'root'")),
        "{errs:?}"
    );
}

#[tokio::test]
async fn screen_metadata_navigation_graph_param_memory_and_non_destructive_preview() {
    use refinel_core::RuntimeValue;
    let source = include_str!("../../../examples/notes.rfl");
    let app = parse_app(source).expect("parse notes.rfl");
    let mut rt = Runtime::new(app).expect("runtime");

    let snap = rt.snapshot();
    assert_eq!(snap.tokens.screen_summaries.len(), 3);
    let home = snap
        .tokens
        .screen_summaries
        .iter()
        .find(|s| s.name == "Home")
        .expect("Home summary");
    assert!(home.navigates_to.contains(&"Detail".to_string()));
    assert!(home.navigates_to.contains(&"Settings".to_string()));
    assert!(home.used_components.contains(&"NotesNavBar".to_string()));

    let settings = snap
        .tokens
        .screen_summaries
        .iter()
        .find(|s| s.name == "Settings")
        .expect("Settings summary");
    assert_eq!(settings.primary_heading.as_deref(), Some("Settings"));
    assert!(settings.searchable_texts.iter().any(|t| t == "Author Name"));
    assert!(settings.navigated_from.contains(&"Home".to_string()));

    let navbar = snap
        .tokens
        .components
        .iter()
        .find(|c| c.name == "NotesNavBar")
        .expect("NotesNavBar summary");
    assert_eq!(navbar.used_in_screens, vec!["Home", "Detail", "Settings"]);

    // Type local draft on Home, navigate to Detail(2) to record real param note-id=2, then go back.
    rt.set_state("draft-title", RuntimeValue::Str("Keep me".to_string()))
        .expect("set draft-title");
    let host = MockCapabilityHost::new();
    rt.dispatch_action("open-detail", &[RuntimeValue::Int(2)], &host)
        .await
        .expect("navigate Detail(2)");
    assert_eq!(rt.active_screen(), "Detail");
    rt.navigate_back().expect("back to Home");
    assert_eq!(rt.active_screen(), "Home");

    let rev_before = rt.revision();
    let draft_before = rt.state().get("draft-title").cloned();

    // Non-destructive preview of Detail uses remembered note-id=2 and leaves live runtime untouched.
    let detail_preview = rt.preview_screen("Detail").expect("preview Detail");
    assert_eq!(detail_preview.screen, "Detail");
    assert_eq!(
        detail_preview.state.get("note-id"),
        Some(&RuntimeValue::Int(2))
    );
    assert_eq!(
        detail_preview.state.get("edit-title"),
        Some(&RuntimeValue::Str("Check mobile targets".to_string()))
    );
    assert_eq!(rt.active_screen(), "Home");
    assert_eq!(rt.revision(), rev_before);
    assert_eq!(rt.state().get("draft-title").cloned(), draft_before);
    assert!(!rt.can_go_back());

    // Direct select_screen also restores the remembered real parameter.
    rt.select_screen("Detail").expect("select Detail");
    assert_eq!(rt.state().get("note-id"), Some(&RuntimeValue::Int(2)));
    assert_eq!(
        rt.state().get("edit-title"),
        Some(&RuntimeValue::Str("Check mobile targets".to_string()))
    );
}
