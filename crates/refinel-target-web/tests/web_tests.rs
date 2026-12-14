use refinel_core::{CompileError, CompilerRegistry, TargetCompiler, TargetId, parse_app};
use refinel_target_web::{WebCompiler, compile_web};
use std::io::Write;
use std::process::{Command, Stdio};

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

fn assert_valid_js_if_node_available(js: &str) {
    let Ok(mut child) = Command::new("node")
        .args(["--input-type=module", "--check"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return;
    };
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(js.as_bytes()).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "node --check failed on generated app.js:\n{}\n--- JS ---\n{}",
        String::from_utf8_lossy(&output.stderr),
        js
    );
}

#[test]
fn compile_web_generates_zero_framework_pinpoint_bundle() {
    let app = parse_app(COUNTER_RFL).unwrap();
    let bundle = compile_web(&app).expect("compile_web should succeed for counter.rfl");

    assert_eq!(bundle.target, "web");
    assert_eq!(bundle.permissions, vec!["clipboard/copy".to_string()]);
    assert_eq!(bundle.files.len(), 3);
    assert!(bundle.files.contains_key("index.html"));
    assert!(bundle.files.contains_key("styles.css"));
    assert!(bundle.files.contains_key("app.js"));

    // Assert zero React / VDOM / framework references across all emitted files
    for (name, content) in &bundle.files {
        let lower = content.to_lowercase();
        for forbidden in [
            "react",
            "reactdom",
            "preact",
            "vdom",
            "virtualdom",
            "createelement",
            "refineldevkit",
        ] {
            assert!(
                !lower.contains(forbidden),
                "generated {name} must not contain framework/VDOM reference '{forbidden}'"
            );
        }
    }

    // 1. index.html checks
    let html = &bundle.files["index.html"];
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("<link rel=\"stylesheet\" href=\"./styles.css\">"));
    assert!(html.contains("<script type=\"module\" src=\"./app.js\"></script>"));
    assert!(html.contains("<button class=\"refinel-button\" type=\"button\" data-refinel-id=\"inc_btn\">+1</button>"));
    assert!(html.contains("<button class=\"refinel-button\" type=\"button\" data-refinel-id=\"copy_btn\">Copy</button>"));
    assert!(html.contains("<input class=\"refinel-text-field\" type=\"text\" data-refinel-id=\"memo_input\" placeholder=\"Type here\" value=\"\">"));
    for node_id in [
        "home",
        "title",
        "memo_input",
        "copied_notice",
        "badge",
        "badge_text",
        "spacer",
        "buttons",
        "inc_btn",
        "copy_btn",
    ] {
        assert!(
            html.contains(&format!("data-refinel-id=\"{node_id}\"")),
            "index.html missing data-refinel-id=\"{node_id}\""
        );
    }

    // 2. styles.css checks: reset, tokens, dark mode, flexbox, default paddings, viewport fill
    let css = &bundle.files["styles.css"];
    assert!(css.contains("button, input {"));
    assert!(css.contains("appearance: none;"));
    assert!(css.contains("-webkit-appearance: none;"));
    assert!(css.contains("border: none;"));
    assert!(css.contains("outline: none;"));
    assert!(css.contains("background: transparent;"));
    assert!(css.contains("font: inherit;"));
    assert!(css.contains("color: inherit;"));
    assert!(css.contains("box-sizing: border-box;"));
    assert!(css.contains(":root {"));
    assert!(css.contains("--refinel-color-bg: #F8FAFC;"));
    assert!(css.contains("--refinel-color-on-accent: #FFFFFF;"));
    assert!(css.contains("--refinel-space-md: 16px;"));
    assert!(css.contains("--refinel-radius-md: 12px;"));
    assert!(css.contains("@media (prefers-color-scheme: dark)"));
    assert!(css.contains("--refinel-color-bg: #0F172A;"));
    assert!(css.contains("display: flex;\n  flex-direction: column;"));
    assert!(css.contains("display: flex;\n  flex-direction: row;"));
    assert!(css.contains("display: grid;\n  place-items: center;"));
    assert!(css.contains("padding: 10px 16px;"));
    assert!(css.contains("padding: 10px 12px;"));
    assert!(css.contains("min-height: 100vh;\n  width: 100%;"));
    assert!(css.contains("ui-rounded"));

    // 3. app.js checks: pinpoint DOM updates, clipboard capability, History API routing
    let js = &bundle.files["app.js"];
    assert!(js.contains("function syncState_count()"));
    assert!(js.contains("function syncState_copied()"));
    assert!(js.contains("function syncState_memo()"));
    assert!(js.contains("document.querySelector('[data-refinel-id=\"title\"]')"));
    assert!(js.contains("document.querySelector('[data-refinel-id=\"copied_notice\"]')"));
    assert!(js.contains("document.querySelector('[data-refinel-id=\"memo_input\"]')"));
    assert!(js.contains("navigator.clipboard.writeText"));
    assert!(js.contains("function clipboardCopy(text)"));
    assert!(js.contains("window.history.pushState"));
    assert!(js.contains("window.addEventListener(\"popstate\""));
    assert!(js.contains("export function navigateTo("));

    // Verify syncState_count ONLY mutates title and does NOT touch copied_notice or memo_input
    let count_start = js.find("function syncState_count()").unwrap();
    let count_end = js[count_start..].find("function syncState_copied()").unwrap() + count_start;
    let count_body = &js[count_start..count_end];
    assert!(count_body.contains("data-refinel-id=\"title\""));
    assert!(!count_body.contains("data-refinel-id=\"copied_notice\""));
    assert!(!count_body.contains("data-refinel-id=\"memo_input\""));
    assert_valid_js_if_node_available(js);
}

#[test]
fn compile_web_omits_clipboard_when_undeclared() {
    let no_caps = r##"
(app PlainWebApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#111827")
    (color :ink :light "#111827" :dark "#F9FAFB")
    (space :md 16))
  (screen Main
    (state count :int 0)
    (action inc []
      (set! count (+ count 1)))
    (view
      (vstack :id "root" :gap :space/md :bg :color/bg
        (text :id "lbl" :value (str "Value: " count) :size 20 :font "Avenir Next" :color :color/ink)
        (button :id "btn" :label "Add" :on-tap (call inc))))))
"##;

    let app = parse_app(no_caps).unwrap();
    let bundle = compile_web(&app).expect("compile_web without capabilities should succeed");
    assert!(bundle.permissions.is_empty());

    let js = &bundle.files["app.js"];
    assert!(!js.contains("clipboardCopy"));
    assert!(!js.contains("navigator.clipboard"));
    assert!(js.contains("function syncState_count()"));
    assert!(js.contains("window.history.pushState"));

    let css = &bundle.files["styles.css"];
    assert!(css.contains("\"Avenir Next\", system-ui, sans-serif"));
}

#[test]
fn compile_web_rejects_unsupported_native_capabilities() {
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

    let app = parse_app(haptics_app).unwrap();
    let err = compile_web(&app).expect_err("web compiler must reject haptics/impact");
    match err {
        CompileError::VerificationFailed(report) => {
            assert!(!report.valid);
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|d| d.code == "E014" || d.code == "unsupported_target_capability"),
                "expected target capability error diagnostic, got: {:?}",
                report.diagnostics
            );
        }
        other => panic!("expected CompileError::VerificationFailed, got {other:?}"),
    }

    let bio_app = r#"
(app BioApp
  (capabilities
    (use biometrics/authenticate))
  (screen Home
    (action unlock []
      (await (biometrics/authenticate "Confirm")))
    (view
      (button :id "btn" :label "Unlock" :on-tap (call unlock)))))
"#;

    let app2 = parse_app(bio_app).unwrap();
    let err2 = compile_web(&app2).expect_err("web compiler must reject biometrics/authenticate");
    assert!(matches!(err2, CompileError::VerificationFailed(_)));
}

#[test]
fn web_compiler_registers_and_supports_multi_screen_routing() {
    let multi = r##"
(app MultiApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (state count :int 1)
    (action inc []
      (set! count (+ count 1)))
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "title" :value (str "Home " count) :font :serif)
        (button :id "go" :label "Inc" :on-tap (call inc)))))
  (screen Settings
    (state name :string "Refinel")
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "title" :value (str "Settings: " name) :font :mono)
        (text-field :id "name_input" :bind name :align :leading)))))
"##;

    let mut registry = CompilerRegistry::new();
    registry.register(WebCompiler);
    assert_eq!(WebCompiler.target(), TargetId::Web);

    let app = parse_app(multi).unwrap();
    let bundle = registry
        .compile_by_name("web", &app)
        .expect("registry web compile should succeed");

    let html = &bundle.files["index.html"];
    assert!(html.contains("data-refinel-screen=\"Home\""));
    assert!(html.contains("data-refinel-screen=\"Settings\" hidden"));

    let css = &bundle.files["styles.css"];
    assert!(css.contains("[data-refinel-screen=\"Home\"] [data-refinel-id=\"title\"]"));
    assert!(css.contains("[data-refinel-screen=\"Settings\"] [data-refinel-id=\"title\"]"));
    assert!(css.contains("ui-serif"));
    assert!(css.contains("ui-monospace"));
    assert!(css.contains("text-align: left;"));

    let js = &bundle.files["app.js"];
    assert!(js.contains("const SCREENS = [\"Home\", \"Settings\"];"));
    assert!(js.contains("function setupScreen_Home()"));
    assert!(js.contains("function setupScreen_Settings()"));
    assert!(js.contains("window.history.pushState"));
    assert!(js.contains("window.addEventListener(\"popstate\""));
    assert_valid_js_if_node_available(js);
}

#[test]
fn compile_web_handles_action_params_dynamic_props_and_escaping() {
    let rich = r##"
(app RichApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#000000"))
  (screen Home
    (state count :int 4)
    (state width-px :int 120)
    (state note :string "<unsafe> & `tpl` ${x}")
    (action step [delta :int]
      (do
        (if (> delta 0)
          (set! count (/ (+ count delta) 2))
          (set! count 0))
        (set! width-px (+ width-px 10))))
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "summary" :value (str "n=" count " note=" note) :width width-px)
        (text-field :id "note_in" :placeholder (str "Hint: " count) :bind note)
        (button :id "step_btn" :label (str "Step " count) :on-tap (call step 2))))))
"##;

    let app = parse_app(rich).unwrap();
    let bundle = compile_web(&app).expect("rich app should compile for web");

    let html = &bundle.files["index.html"];
    assert!(html.contains("&lt;unsafe&gt; &amp; `tpl` ${x}"));

    let js = &bundle.files["app.js"];
    assert!(js.contains("function action_step(delta)"));
    assert!(js.contains("Math.trunc((state.count + delta) / 2)"));
    assert!(js.contains("el_0.style.width = `${state.widthPx}px`;"));
    assert!(js.contains("syncState_count();"));
    assert!(js.contains("syncState_widthPx();"));
    assert!(js.contains("action_step(2);"));
    // Template literal escaping for backticks / dollar-brace in literal strings
    assert!(js.contains("note: \"<unsafe> & `tpl` ${x}\""));
    assert_valid_js_if_node_available(js);
}

#[test]
fn compile_web_maps_abstract_icons_to_inline_lucide_svg() {
    let icon_app = r##"
(app IconWebApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (state count :int 0)
    (action bump []
      (set! count (+ count 1)))
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "hint" :value "AI Hint" :icon :icon/sparkles)
        (button :id "copy_btn" :label (str "Copy " count) :icon :icon/copy
                :bg :color/primary :color :color/on-accent :on-tap (call bump))))))
"##;
    let app = parse_app(icon_app).unwrap();
    let bundle = compile_web(&app).expect("web icon compilation should succeed");

    let html = &bundle.files["index.html"];
    assert!(html.contains("<svg class=\"refinel-icon lucide-copy\" data-refinel-icon=\"copy\""));
    assert!(html.contains("<svg class=\"refinel-icon lucide-sparkles\" data-refinel-icon=\"sparkles\""));
    assert!(html.contains("<span class=\"refinel-label\">Copy 0</span>"));

    let css = &bundle.files["styles.css"];
    assert!(css.contains(".refinel-has-icon"));
    assert!(css.contains(".refinel-icon"));

    let js = &bundle.files["app.js"];
    assert!(js.contains(".querySelector('.refinel-label')"));
    assert_valid_js_if_node_available(js);
}

