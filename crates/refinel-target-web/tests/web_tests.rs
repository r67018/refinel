use refinel_core::{
    CompileError, CompilerRegistry, Runtime, RuntimeValue, TargetCompiler, TargetId, parse_app,
};
use refinel_target_web::{WebCompiler, compile_web};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const TASKS_EXAMPLE_RFL: &str = include_str!("../../../examples/tasks.rfl");

const BORDER_RFL: &str = r##"(app BorderApp
  (tokens
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :stroke :light "#0F172A" :dark "#F8FAFC")
    (space :thin 2)
    (radius :md 10))
  (screen Home
    (state memo :string "")
    (state items (list :int) [1 2])
    (view
      (vstack :id "root" :padding 16 :border 1 :border-color :color/stroke
        (box :id "card" :border :space/thin :border-color :color/stroke :radius :radius/md :bg :color/surface
          (text :id "label" :value "Framed" :border 2 :radius 6 :border-color "#FF0000"))
        (button :id "ok" :label "OK" :border 1)
        (text-field :id "memo" :bind memo :placeholder "Memo" :border :space/thin)
        (for :id "rows" [item items]
          (box :id "row" :border 2
            (text :id "row_label" :value (str item) :border 1 :border-color "#00FF00")))))))
"##;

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
    assert!(html.contains(
        "<button class=\"refinel-button\" type=\"button\" data-refinel-id=\"inc_btn\">+1</button>"
    ));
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
    let count_end = js[count_start..]
        .find("function syncState_copied()")
        .unwrap()
        + count_start;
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
    assert!(
        html.contains("<svg class=\"refinel-icon lucide-sparkles\" data-refinel-icon=\"sparkles\"")
    );
    assert!(html.contains("<span class=\"refinel-label\">Copy 0</span>"));

    let css = &bundle.files["styles.css"];
    assert!(css.contains(".refinel-has-icon"));
    assert!(css.contains(".refinel-icon"));

    let js = &bundle.files["app.js"];
    assert!(js.contains(".querySelector('.refinel-label')"));
    assert_valid_js_if_node_available(js);
}

fn task_value(id: i64, title: &str, priority: i64, done: bool) -> RuntimeValue {
    let mut fields = BTreeMap::new();
    fields.insert("id".to_string(), RuntimeValue::Int(id));
    fields.insert("title".to_string(), RuntimeValue::Str(title.to_string()));
    fields.insert("priority".to_string(), RuntimeValue::Int(priority));
    fields.insert("done".to_string(), RuntimeValue::Bool(done));
    RuntimeValue::record("Task", fields)
}

fn format_tasks_canonical(val: &RuntimeValue) -> String {
    match val {
        RuntimeValue::List(items) => items
            .iter()
            .map(|item| match item {
                RuntimeValue::Record { fields, .. } => format!(
                    "{}|{}|{}|{}",
                    fields["id"].as_i64().unwrap(),
                    fields["title"].as_str().unwrap(),
                    fields["priority"].as_i64().unwrap(),
                    fields["done"].as_bool().unwrap()
                ),
                other => panic!("expected Task record, got {other:?}"),
            })
            .collect::<Vec<_>>()
            .join(";"),
        other => panic!("expected Task list, got {other:?}"),
    }
}

fn format_validate_result_canonical(val: &RuntimeValue) -> String {
    match val {
        RuntimeValue::Result { ok: true, value } => format!("ok:{}", value.as_str().unwrap()),
        RuntimeValue::Result { ok: false, value } => match value.as_ref() {
            RuntimeValue::Enum {
                variant, payload, ..
            } => match payload {
                Some(p) => format!("err:{}:{}", variant, p.as_i64().unwrap()),
                None => format!("err:{variant}"),
            },
            other => panic!("expected ValidationError enum, got {other:?}"),
        },
        other => panic!("expected Result, got {other:?}"),
    }
}

#[test]
fn compile_web_tasks_example_checks_js_and_matches_rust_runtime_parity() {
    let app = parse_app(TASKS_EXAMPLE_RFL).expect("examples/tasks.rfl should parse");
    let bundle = compile_web(&app).expect("compile_web should succeed for tasks.rfl");

    assert_eq!(bundle.target, "web");
    assert_eq!(bundle.permissions, vec!["clipboard/copy".to_string()]);
    assert_eq!(bundle.files.len(), 3);
    assert!(bundle.files.contains_key("index.html"));
    assert!(bundle.files.contains_key("styles.css"));
    assert!(bundle.files.contains_key("app.js"));

    let html = &bundle.files["index.html"];
    assert!(html.contains("data-refinel-id=\"summary_title\""));
    assert!(html.contains("All · 2 shown · 2 open"));
    assert!(html.contains(
        "data-refinel-id=\"task_list\" data-refinel-kind=\"for\" style=\"display: contents\""
    ));
    assert!(html.contains("class=\"refinel-hstack refinel-node-task_row\""));
    assert!(html.contains("data-refinel-id=\"task_row#2\""));
    assert!(html.contains("data-refinel-id=\"task_row#1\""));
    assert!(html.contains("Ship release"));
    assert!(html.contains("Review layout"));

    let css = &bundle.files["styles.css"];
    assert!(css.contains(".refinel-node-task_row {"));
    assert!(css.contains(".refinel-node-task_toggle_btn {"));
    assert!(css.contains(".refinel-node-task_title {"));

    let js = &bundle.files["app.js"];
    assert!(js.contains("export function fn_validateTitle("));
    assert!(js.contains("export function fn_addTask("));
    assert!(js.contains("export function fn_toggleTask("));
    assert!(js.contains("export function fn_filterTasks("));
    assert!(js.contains("export function fn_sortTasks("));
    assert!(js.contains("function fn_formatSummary("));
    assert!(js.contains("function fn_formatError("));
    assert!(js.contains("function fn_formatTaskLines("));
    assert!(js.contains("function renderFor_0_taskList()"));
    assert!(js.contains("action_toggleItem(task.id);"));
    assert!(js.contains("refinelSortByDesc("));
    assert!(js.contains("clipboardCopy("));
    assert_valid_js_if_node_available(js);

    // Execute generated pure functions in Node and assert exact parity with Rust core Runtime
    if Command::new("node").arg("--version").output().is_err() {
        return;
    }

    let tmp_path: PathBuf = std::env::temp_dir().join(format!(
        "refinel_web_tasks_parity_{}.mjs",
        std::process::id()
    ));
    std::fs::write(&tmp_path, js).expect("write temp app.js module");

    let module_url = format!(
        "file://{}",
        tmp_path.display().to_string().replace('\\', "/")
    );
    let driver = format!(
        r##"
globalThis.window = {{
  location: {{ pathname: "/" }},
  history: {{ pushState() {{}}, replaceState() {{}} }},
  addEventListener() {{}},
}};
globalThis.document = {{
  querySelector: () => null,
  querySelectorAll: () => [],
}};

const mod = await import("{module_url}");

const fmtTasks = (xs) => xs.map((t) => `${{t.id}}|${{t.title}}|${{t.priority}}|${{t.done}}`).join(";");
const fmtValidate = (r) => r.ok
  ? `ok:${{r.value}}`
  : (r.error.value !== undefined ? `err:${{r.error.tag}}:${{r.error.value}}` : `err:${{r.error.tag}}`);

const seed = [
  {{ id: 1, title: "Alpha", priority: 2, done: false }},
  {{ id: 2, title: "Beta", priority: 3, done: true }},
  {{ id: 3, title: "Gamma", priority: 2, done: false }},
];

const added = mod.fn_addTask(seed, 4, "Delta", 99);
const toggled = mod.fn_toggleTask(added, 1);
const active = mod.fn_filterTasks(toggled, {{ tag: "Active" }});
const completed = mod.fn_filterTasks(toggled, {{ tag: "Completed" }});
const sorted = mod.fn_sortTasks(added);

const lines = [
  `validOk=${{fmtValidate(mod.fn_validateTitle("  Ship it  "))}}`,
  `validEmpty=${{fmtValidate(mod.fn_validateTitle("   "))}}`,
  `validTooLong=${{fmtValidate(mod.fn_validateTitle("x".repeat(82)))}}`,
  `added=${{fmtTasks(added)}}`,
  `toggled=${{fmtTasks(toggled)}}`,
  `active=${{fmtTasks(active)}}`,
  `completed=${{fmtTasks(completed)}}`,
  `sorted=${{fmtTasks(sorted)}}`,
];
process.stdout.write(lines.join("\n"));
"##
    );

    let output = Command::new("node")
        .args(["--input-type=module", "-e", &driver])
        .output()
        .expect("run node parity driver");

    let _ = std::fs::remove_file(&tmp_path);

    assert!(
        output.status.success(),
        "node parity execution failed:\nSTDOUT:\n{}\nSTDERR:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let js_stdout = String::from_utf8(output.stdout).expect("utf8 node stdout");
    let js_map: BTreeMap<&str, &str> = js_stdout
        .lines()
        .map(|line| line.split_once('=').expect("key=value line"))
        .collect();

    // Compute ground-truth results using Rust core Runtime
    let rt = Runtime::new(app).unwrap();
    let seed = RuntimeValue::list(vec![
        task_value(1, "Alpha", 2, false),
        task_value(2, "Beta", 3, true),
        task_value(3, "Gamma", 2, false),
    ]);

    let rust_valid_ok = rt
        .call_function("validate-title", &[RuntimeValue::Str("  Ship it  ".into())])
        .unwrap();
    let rust_valid_empty = rt
        .call_function("validate-title", &[RuntimeValue::Str("   ".into())])
        .unwrap();
    let rust_valid_long = rt
        .call_function("validate-title", &[RuntimeValue::Str("x".repeat(82))])
        .unwrap();
    let rust_added = rt
        .call_function(
            "add-task",
            &[
                seed,
                RuntimeValue::Int(4),
                RuntimeValue::Str("Delta".into()),
                RuntimeValue::Int(99),
            ],
        )
        .unwrap();
    let rust_toggled = rt
        .call_function("toggle-task", &[rust_added.clone(), RuntimeValue::Int(1)])
        .unwrap();
    let rust_active = rt
        .call_function(
            "filter-tasks",
            &[
                rust_toggled.clone(),
                RuntimeValue::enum_unit("Filter", "Active"),
            ],
        )
        .unwrap();
    let rust_completed = rt
        .call_function(
            "filter-tasks",
            &[
                rust_toggled.clone(),
                RuntimeValue::enum_unit("Filter", "Completed"),
            ],
        )
        .unwrap();
    let rust_sorted = rt
        .call_function("sort-tasks", std::slice::from_ref(&rust_added))
        .unwrap();

    assert_eq!(
        js_map["validOk"],
        format_validate_result_canonical(&rust_valid_ok)
    );
    assert_eq!(
        js_map["validEmpty"],
        format_validate_result_canonical(&rust_valid_empty)
    );
    assert_eq!(
        js_map["validTooLong"],
        format_validate_result_canonical(&rust_valid_long)
    );
    assert_eq!(js_map["added"], format_tasks_canonical(&rust_added));
    assert_eq!(js_map["toggled"], format_tasks_canonical(&rust_toggled));
    assert_eq!(js_map["active"], format_tasks_canonical(&rust_active));
    assert_eq!(js_map["completed"], format_tasks_canonical(&rust_completed));
    assert_eq!(js_map["sorted"], format_tasks_canonical(&rust_sorted));

    // Specifically verify tie-breaking stability on priority 2 (Alpha before Gamma) and clamped priority 5 (Delta first)
    assert_eq!(
        js_map["sorted"],
        "4|Delta|5|false;2|Beta|3|true;1|Alpha|2|false;3|Gamma|2|false"
    );
}

#[test]
fn compile_web_for_loops_render_handle_clicks_and_rerender_in_node() {
    let app = parse_app(TASKS_EXAMPLE_RFL).expect("examples/tasks.rfl should parse");
    let bundle = compile_web(&app).expect("compile_web should succeed for tasks.rfl");
    let js = &bundle.files["app.js"];
    assert_valid_js_if_node_available(js);

    if Command::new("node").arg("--version").output().is_err() {
        return;
    }

    let tmp_path: PathBuf =
        std::env::temp_dir().join(format!("refinel_web_for_dom_{}.mjs", std::process::id()));
    std::fs::write(&tmp_path, js).expect("write temp tasks app.js");
    let module_url = format!(
        "file://{}",
        tmp_path.display().to_string().replace('\\', "/")
    );

    let driver = format!(
        r##"
class MockElement {{
  constructor(tag, attrs = {{}}) {{
    this.tagName = tag.toUpperCase();
    this.attrs = new Map(Object.entries(attrs));
    this.children = [];
    this.listeners = new Map();
    this.style = {{}};
    this.hidden = false;
    this.className = "";
    this.type = "";
    this.value = "";
    this.placeholder = "";
    this._text = "";
    this.innerHTML = "";
  }}
  get firstChild() {{ return this.children[0] || null; }}
  get textContent() {{
    if (this.children.length > 0) return this.children.map((c) => c.textContent).join("");
    return this._text;
  }}
  set textContent(v) {{
    this._text = String(v);
    this.children = [];
  }}
  setAttribute(k, v) {{ this.attrs.set(k, String(v)); }}
  getAttribute(k) {{ return this.attrs.has(k) ? this.attrs.get(k) : null; }}
  appendChild(child) {{ this.children.push(child); return child; }}
  removeChild(child) {{
    const idx = this.children.indexOf(child);
    if (idx >= 0) this.children.splice(idx, 1);
    return child;
  }}
  addEventListener(evt, fn) {{
    if (!this.listeners.has(evt)) this.listeners.set(evt, []);
    this.listeners.get(evt).push(fn);
  }}
  click() {{
    for (const fn of (this.listeners.get("click") || [])) fn({{ target: this }});
  }}
  _matches(sel) {{
    if (sel.startsWith(".")) {{
      const cls = sel.slice(1);
      return this.className.split(/\s+/).includes(cls);
    }}
    const m = sel.match(/^\[([^=\]]+)="([^"]*)"\]$/);
    if (m) return this.getAttribute(m[1]) === m[2];
    return false;
  }}
  querySelector(sel) {{
    if (sel.startsWith(":scope > ")) {{
      const sub = sel.slice(":scope > ".length);
      return this.children.find((c) => c._matches(sub)) || null;
    }}
    for (const c of this.children) {{
      if (c._matches(sel)) return c;
      const found = c.querySelector(sel);
      if (found) return found;
    }}
    return null;
  }}
  querySelectorAll(sel) {{
    const out = [];
    for (const c of this.children) {{
      if (c._matches(sel)) out.push(c);
      out.push(...c.querySelectorAll(sel));
    }}
    return out;
  }}
}}

const root = new MockElement("main");
const screen = new MockElement("section", {{ "data-refinel-screen": "Home" }});
root.appendChild(screen);
const summaryTitle = new MockElement("span", {{ "data-refinel-id": "summary_title" }});
const taskInput = new MockElement("input", {{ "data-refinel-id": "task_input" }});
const addBtn = new MockElement("button", {{ "data-refinel-id": "add_btn" }});
const filterAll = new MockElement("button", {{ "data-refinel-id": "filter_all_btn" }});
const filterActive = new MockElement("button", {{ "data-refinel-id": "filter_active_btn" }});
const filterCompleted = new MockElement("button", {{ "data-refinel-id": "filter_completed_btn" }});
const emptySwitch = new MockElement("div", {{ "data-refinel-id": "tasks_empty_switch" }});
const thenBranch = new MockElement("div", {{ "data-refinel-branch": "then" }});
const elseBranch = new MockElement("div", {{ "data-refinel-branch": "else" }});
const taskList = new MockElement("div", {{ "data-refinel-id": "task_list", "data-refinel-kind": "for" }});
elseBranch.appendChild(taskList);
emptySwitch.appendChild(thenBranch);
emptySwitch.appendChild(elseBranch);
for (const el of [summaryTitle, taskInput, addBtn, filterAll, filterActive, filterCompleted, emptySwitch]) {{
  screen.appendChild(el);
}}

globalThis.window = {{
  location: {{ pathname: "/" }},
  history: {{ pushState() {{}}, replaceState() {{}} }},
  addEventListener() {{}},
}};
globalThis.document = {{
  createElement: (tag) => new MockElement(tag),
  querySelector: (sel) => root.querySelector(sel),
  querySelectorAll: (sel) => root.querySelectorAll(sel),
}};

await import("{module_url}");

const snapshotRows = () => taskList.children.map((row) => ({{
  id: row.getAttribute("data-refinel-id"),
  sourceId: row.getAttribute("data-refinel-source-id"),
  cls: row.className,
  btnId: row.children[0].getAttribute("data-refinel-id"),
  btnText: row.children[0].querySelector(".refinel-label").textContent,
  title: row.children[1].textContent,
  priority: row.children[2].textContent,
}}));

const initial = {{
  summary: summaryTitle.textContent,
  emptyHidden: thenBranch.hidden,
  listHidden: elseBranch.hidden,
  rows: snapshotRows(),
}};

// Click row #2's toggle button ("Ship release")
taskList.children[0].children[0].click();
const afterToggle = {{
  summary: summaryTitle.textContent,
  rows: snapshotRows(),
}};

// Switch to Active filter (should show only #1)
filterActive.click();
const afterActive = {{
  summary: summaryTitle.textContent,
  rows: snapshotRows(),
}};

// Switch to Completed filter (should show only #2)
filterCompleted.click();
const afterCompleted = {{
  summary: summaryTitle.textContent,
  rows: snapshotRows(),
}};

// Toggle #2 back to open while on Completed -> empty state visible
taskList.children[0].children[0].click();
const afterEmpty = {{
  summary: summaryTitle.textContent,
  emptyHidden: thenBranch.hidden,
  listHidden: elseBranch.hidden,
  rowCount: taskList.children.length,
}};

const fmtRow = (r) => `${{r.id}}|${{r.sourceId}}|${{r.cls}}|${{r.btnId}}|${{r.btnText}}|${{r.title}}|${{r.priority}}`;
const lines = [
  `initSummary=${{initial.summary}}`,
  `initEmpty=${{initial.emptyHidden}},${{initial.listHidden}}`,
  `initRows=${{initial.rows.map(fmtRow).join(";")}}`,
  `toggleSummary=${{afterToggle.summary}}`,
  `toggleRows=${{afterToggle.rows.map(fmtRow).join(";")}}`,
  `activeSummary=${{afterActive.summary}}`,
  `activeRows=${{afterActive.rows.map(fmtRow).join(";")}}`,
  `completedSummary=${{afterCompleted.summary}}`,
  `completedRows=${{afterCompleted.rows.map(fmtRow).join(";")}}`,
  `emptySummary=${{afterEmpty.summary}}`,
  `emptyState=${{afterEmpty.emptyHidden}},${{afterEmpty.listHidden}},${{afterEmpty.rowCount}}`,
];
process.stdout.write(lines.join("\n"));
"##
    );

    let output = Command::new("node")
        .args(["--input-type=module", "-e", &driver])
        .output()
        .expect("run node DOM test");
    let _ = std::fs::remove_file(&tmp_path);

    assert!(
        output.status.success(),
        "node DOM execution failed:\nSTDOUT:\n{}\nSTDERR:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).expect("utf8 node stdout");
    let map: BTreeMap<&str, &str> = stdout
        .lines()
        .map(|line| line.split_once('=').expect("key=value line"))
        .collect();

    // Initial render: sorted by priority desc (#2 P3 before #1 P2)
    assert_eq!(map["initSummary"], "All · 2 shown · 2 open");
    assert_eq!(map["initEmpty"], "true,false");
    assert_eq!(
        map["initRows"],
        "task_row#2|task_row|refinel-hstack refinel-node-task_row|task_toggle_btn#2|Open|Ship release|P3;\
task_row#1|task_row|refinel-hstack refinel-node-task_row|task_toggle_btn#1|Open|Review layout|P2"
    );

    // After toggling row #2 via its own click handler
    assert_eq!(map["toggleSummary"], "All · 2 shown · 1 open");
    assert_eq!(
        map["toggleRows"],
        "task_row#2|task_row|refinel-hstack refinel-node-task_row|task_toggle_btn#2|Done|Ship release|P3;\
task_row#1|task_row|refinel-hstack refinel-node-task_row|task_toggle_btn#1|Open|Review layout|P2"
    );

    // Active filter
    assert_eq!(map["activeSummary"], "Active · 1 shown · 1 open");
    assert_eq!(
        map["activeRows"],
        "task_row#1|task_row|refinel-hstack refinel-node-task_row|task_toggle_btn#1|Open|Review layout|P2"
    );

    // Completed filter
    assert_eq!(map["completedSummary"], "Completed · 1 shown · 1 open");
    assert_eq!(
        map["completedRows"],
        "task_row#2|task_row|refinel-hstack refinel-node-task_row|task_toggle_btn#2|Done|Ship release|P3"
    );

    // Toggling #2 back to open empties Completed view
    assert_eq!(map["emptySummary"], "Completed · 0 shown · 2 open");
    assert_eq!(map["emptyState"], "false,true,0");
}

#[test]
fn compile_web_nested_for_unkeyed_if_and_duplicate_key_dedup() {
    let source = r##"
(app MatrixApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8))

  (record Row
    (group :string)
    (active :bool)
    (cells (list :string)))

  (screen Main
    (state rows (list Row)
      [(Row :group "g" :active true :cells ["a" "b"])
       (Row :group "g" :active false :cells ["c"])])

    (view
      (vstack :id "root" :gap :space/sm :bg :color/bg
        (for :id "outer_list" [row rows] :key (. row group)
          (vstack :id "row_box" :gap :space/sm
            (if :id "row_flag" (. row active)
              (text :id "active_lbl" :value "Active" :color :color/text)
              (text :id "idle_lbl" :value "Idle" :color :color/text))
            (for :id "cell_list" [cell (. row cells)]
              (text :id "cell_lbl" :value cell :color :color/text))))))))
"##;

    let app = parse_app(source).expect("nested for app should parse");
    let bundle = compile_web(&app).expect("compile_web should succeed for nested for app");

    let html = &bundle.files["index.html"];
    assert!(html.contains(
        "data-refinel-id=\"outer_list\" data-refinel-kind=\"for\" style=\"display: contents\""
    ));
    assert!(html.contains("data-refinel-id=\"row_box#g\""));
    assert!(html.contains("data-refinel-id=\"row_box#g_1\""));
    assert!(html.contains("data-refinel-id=\"cell_lbl#g#0\""));
    assert!(html.contains("data-refinel-id=\"cell_lbl#g#1\""));
    assert!(html.contains("data-refinel-id=\"cell_lbl#g_1#0\""));

    let css = &bundle.files["styles.css"];
    assert!(css.contains(".refinel-node-row_box {"));
    assert!(css.contains(".refinel-node-active_lbl {"));
    assert!(css.contains(".refinel-node-cell_lbl {"));

    let js = &bundle.files["app.js"];
    assert!(js.contains("function renderFor_0_outerList()"));
    assert!(js.contains("const __seen0 = new Map();"));
    assert!(js.contains("const __sfx1 = `${__sfx0}#${__idx1}`;"));
    assert_valid_js_if_node_available(js);
}

#[test]
fn compile_web_hides_empty_label_for_icon_only_buttons_and_text() {
    let source = r##"
(app IconCenterApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :fg :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (state count :int 0)
    (action noop [] (set! count (+ count 1)))
    (view
      (vstack :id "root" :bg :color/bg
        (button :id "check_btn" :label "" :icon :icon/check :width 32 :height 32 :bg :color/accent :color :color/fg :on-tap (call noop))
        (button :id "add_btn" :label "Add" :icon :icon/plus :bg :color/accent :color :color/fg :on-tap (call noop))
        (text :id "badge_icon" :value "" :icon :icon/star :color :color/accent)))))
"##;

    let app = parse_app(source).expect("icon center app parses");
    let bundle = compile_web(&app).expect("compile_web succeeds");
    let css = &bundle.files["styles.css"];
    assert!(
        css.contains(".refinel-has-icon > .refinel-label:empty {\n  display: none;\n}"),
        "web CSS should hide empty labels inside icon containers so gap does not shift icons"
    );
    assert!(
        css.contains("[data-refinel-id=\"check_btn\"]") && css.contains("padding: 0px;"),
        "fixed-size icon-only button should default to 0px padding instead of 10px 16px"
    );
}

#[test]
fn compile_web_ignores_root_width_and_height_and_fills_viewport() {
    let source = r##"
(app RootFullViewportApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#000000")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#FFFFFF"))
  (screen Home
    (state dyn_w :int 420)
    (view
      (vstack :id "home" :bg :color/bg :width 420 :height dyn_w
        (box :id "card" :bg :color/surface :width 388 :height 120
          (text :id "title" :value "Hello" :color :color/text))))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_web(&app).expect("compile_web succeeds");
    let css = &bundle.files["styles.css"];
    let js = &bundle.files["app.js"];

    let home_start = css.find("[data-refinel-id=\"home\"]").expect("home rule");
    let home_end = css[home_start..].find('}').expect("closing brace") + home_start;
    let home_rule = &css[home_start..=home_end];
    assert!(home_rule.contains("min-height: 100vh;"));
    assert!(home_rule.contains("width: 100%;"));
    assert!(!home_rule.contains("width: 420px;"));
    assert!(!home_rule.contains("\n  height:"));

    let card_start = css.find("[data-refinel-id=\"card\"]").expect("card rule");
    let card_end = css[card_start..].find('}').expect("closing brace") + card_start;
    let card_rule = &css[card_start..=card_end];
    assert!(card_rule.contains("width: 388px;"));
    assert!(card_rule.contains("height: 120px;"));

    assert!(!js.contains("data-refinel-id=\"home\""));
    assert_valid_js_if_node_available(js);
}

#[test]
fn compile_web_maps_fill_to_stack_axis_and_grid_stretch() {
    let source = r##"
(app FillApp
  (screen Home
    (view
      (vstack :id "root" :width :fill :height :fill
        (box :id "v_fill" :width :fill)
        (box :id "v_grow" :height :fill)
        (hstack :id "row"
          (box :id "h_grow" :width :fill)
          (box :id "h_fill" :height :fill))
        (box :id "panel"
          (box :id "grid_fill" :width :fill :height :fill))))))
"##;
    let app = parse_app(source).expect("app parses");
    let bundle = compile_web(&app).expect("compile_web succeeds");
    let css = &bundle.files["styles.css"];

    let root_rule = web_css_rule(css, "[data-refinel-id=\"root\"]");
    assert!(root_rule.contains("min-height: 100vh;"));
    assert!(root_rule.contains("width: 100%;"));
    assert!(!root_rule.contains("flex-grow: 1;"));

    let v_fill = web_css_rule(css, "[data-refinel-id=\"v_fill\"]");
    assert_eq!(web_css_value(v_fill, "width"), "100%");
    assert!(!v_fill.contains("flex-grow"));

    let v_grow = web_css_rule(css, "[data-refinel-id=\"v_grow\"]");
    assert_eq!(web_css_value(v_grow, "flex-grow"), "1");
    assert_eq!(web_css_value(v_grow, "flex-basis"), "0");
    assert_eq!(web_css_value(v_grow, "min-height"), "0");
    assert!(!v_grow.contains("height: 100%"));

    let h_grow = web_css_rule(css, "[data-refinel-id=\"h_grow\"]");
    assert_eq!(web_css_value(h_grow, "flex-grow"), "1");
    assert_eq!(web_css_value(h_grow, "flex-basis"), "0");
    assert_eq!(web_css_value(h_grow, "min-width"), "0");
    assert!(!h_grow.contains("width: 100%"));

    let h_fill = web_css_rule(css, "[data-refinel-id=\"h_fill\"]");
    assert_eq!(web_css_value(h_fill, "height"), "100%");

    let grid_fill = web_css_rule(css, "[data-refinel-id=\"grid_fill\"]");
    assert_eq!(web_css_value(grid_fill, "width"), "100%");
    assert_eq!(web_css_value(grid_fill, "height"), "100%");
    assert_eq!(web_css_value(grid_fill, "justify-self"), "stretch");
    assert_eq!(web_css_value(grid_fill, "align-self"), "stretch");
}

#[test]
fn compile_web_wires_text_field_on_submit_enter_listener() {
    let source = r##"
(app SubmitApp
  (capabilities (use clipboard/copy))
  (record Row (id :int) (label :string))
  (screen Home
    (state draft :string "")
    (state rows (list Row) [(Row :id 1 :label "Alpha")])
    (action submit-task []
      (set! draft ""))
    (action copy-row [id :int]
      (await (clipboard/copy (str id))))
    (view
      (vstack :id "root"
        (text-field :id "task_input" :placeholder "Add task" :bind draft
                    :on-submit (call submit-task))
        (for :id "row_list" [row rows] :key (. row id)
          (text-field :id "row_input" :bind draft
                      :on-submit (call copy-row (. row id))))))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_web(&app).expect("compile_web succeeds");
    let js = &bundle.files["app.js"];

    assert!(js.contains("addEventListener(\"keydown\", (event) => {"));
    assert!(js.contains("if (event.key === \"Enter\" && !event.isComposing)"));
    assert!(js.contains("event.preventDefault();"));
    assert!(js.contains("action_submitTask();"));
    assert!(js.contains("void action_copyRow(row.id);"));
    assert_valid_js_if_node_available(js);
}

#[test]
fn compile_web_prevents_flex_shrink_on_fixed_main_axis_children_and_buttons() {
    let source = r##"
(app FlexShrinkApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (record Row (id :int) (title :string))
  (screen Home
    (state draft :string "")
    (state rows (list Row) [(Row :id 1 :title "Alpha")])
    (action noop [] (set! draft ""))
    (view
      (vstack :id "home" :bg :color/bg
        (hstack :id "input_row" :width 320 :height 48
          (text-field :id "flex_input" :placeholder "Type" :bind draft :height 40 :color :color/text)
          (button :id "submit_btn" :label "" :icon :icon/plus :width 36 :height 36 :on-tap (call noop)))
        (for :id "rows_loop" [row rows] :key (. row id)
          (hstack :id "task_row" :width 320 :gap 64
            (text :id "fixed_title" :value (. row title) :width 220 :color :color/text)
            (button :id "del_btn" :label "" :icon :icon/trash :width 36 :height 36 :on-tap (call noop))))))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_web(&app).expect("compile_web succeeds");
    let css = &bundle.files["styles.css"];

    let rule_for = |selector: &str| -> &str {
        let start = css
            .find(selector)
            .unwrap_or_else(|| panic!("missing CSS rule for {selector}"));
        let end = css[start..].find('}').expect("closing brace") + start;
        &css[start..=end]
    };

    assert!(rule_for("[data-refinel-id=\"input_row\"]").contains("flex-shrink: 0;"));
    assert!(!rule_for("[data-refinel-id=\"flex_input\"]").contains("flex-shrink: 0;"));
    assert!(rule_for("[data-refinel-id=\"submit_btn\"]").contains("flex-shrink: 0;"));
    assert!(!rule_for(".refinel-node-task_row").contains("flex-shrink: 0;"));
    assert!(rule_for(".refinel-node-fixed_title").contains("flex-shrink: 0;"));
    assert!(rule_for(".refinel-node-del_btn").contains("flex-shrink: 0;"));
}

#[test]
fn compile_web_renders_arbitrary_lucide_catalog_icons_and_animations() {
    let source = r##"
(app MotionIconsApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :primary :light "#2563EB" :dark "#60A5FA"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "home_icon" :value "Home" :icon :icon/house :animate :fade-in :duration 400 :easing :ease-out)
        (text :id "heart_icon" :value "" :icon :icon/heart :animate :pulse :duration 920 :loop :infinite)
        (button :id "settings_btn" :label "Settings" :icon :icon/settings :bg :color/primary)))))
"##;
    let app = parse_app(source).expect("parse source");
    let bundle = compile_web(&app).expect("compile web");
    let html = &bundle.files["index.html"];
    assert!(
        html.contains("data-refinel-icon=\"house\""),
        "house icon svg missing: {html}"
    );
    assert!(
        html.contains("data-refinel-icon=\"heart\""),
        "heart icon svg missing"
    );
    assert!(
        html.contains("data-refinel-icon=\"settings\""),
        "settings icon svg missing"
    );
    assert!(html.contains("data-refinel-animate=\"fade-in\""));
    assert!(html.contains("data-refinel-duration=\"400\""));
    assert!(html.contains("data-refinel-easing=\"ease-out\""));
    assert!(html.contains("data-refinel-loop=\"infinite\""));
    let css = &bundle.files["styles.css"];
    assert!(css.contains("@keyframes refinel-fade-in"));
    assert!(css.contains("@keyframes refinel-pulse"));
    assert!(css.contains("data-refinel-animate=\"pulse\""));
    assert!(css.contains("animation-fill-mode: both;"));
    assert!(html.contains("data-refinel-keyframes=\"refinel-fade-in\""));
    assert!(html.contains("data-refinel-keyframes=\"refinel-pulse\""));
    assert_valid_js_if_node_available(&bundle.files["app.js"]);
}

#[test]
fn compile_web_maps_text_wrap_modes_to_css() {
    let source = r##"
(app WrapWebApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (view
      (vstack :id "home" :bg :color/bg :width 200
        (text :id "wrapped" :value "Wrap this long label" :width 120 :wrap :wrap)
        (text :id "single" :value "Keep on one line" :width 120 :wrap :nowrap)
        (text :id "clamped" :value "Truncate this label" :width 120 :wrap :ellipsis)
        (text :id "icon_clamped" :value "Icon label" :icon :icon/star :width 120 :wrap :ellipsis)
        (text :id "bool_off" :value "Bool alias" :width 120 :wrap false)))))
"##;
    let app = parse_app(source).expect("parse wrap app");
    let bundle = compile_web(&app).expect("compile_web succeeds");
    let css = &bundle.files["styles.css"];

    let wrapped = web_css_rule(css, "[data-refinel-id=\"wrapped\"]");
    assert!(!wrapped.contains("white-space"));
    assert!(!wrapped.contains("text-overflow"));

    let single = web_css_rule(css, "[data-refinel-id=\"single\"]");
    assert_eq!(web_css_value(single, "white-space"), "nowrap");
    assert!(!single.contains("text-overflow"));
    assert!(!single.contains("overflow: hidden"));

    let clamped = web_css_rule(css, "[data-refinel-id=\"clamped\"]");
    assert_eq!(web_css_value(clamped, "white-space"), "nowrap");
    assert_eq!(web_css_value(clamped, "overflow"), "hidden");
    assert_eq!(web_css_value(clamped, "text-overflow"), "ellipsis");
    assert_eq!(web_css_value(clamped, "max-width"), "100%");

    let icon_clamped = web_css_rule(css, "[data-refinel-id=\"icon_clamped\"]");
    assert_eq!(web_css_value(icon_clamped, "text-overflow"), "ellipsis");
    let icon_label = web_css_rule(css, "[data-refinel-id=\"icon_clamped\"] > .refinel-label");
    assert_eq!(web_css_value(icon_label, "text-overflow"), "ellipsis");
    assert_eq!(web_css_value(icon_label, "min-width"), "0");

    let bool_off = web_css_rule(css, "[data-refinel-id=\"bool_off\"]");
    assert_eq!(web_css_value(bool_off, "white-space"), "nowrap");

    assert_valid_js_if_node_available(&bundle.files["app.js"]);
}

#[test]
fn compile_web_emits_fetch_helpers_for_http_capabilities() {
    let source = r##"
(app NetApp
  (capabilities
    (use http/get)
    (use http/post)
    (use http/post-json))
  (fn error-message [error HttpError] :string
    (match error
      (case HttpError/InvalidUrl "invalid")
      (case (HttpError/RequestFailed message) message)))
  (screen Home
    (state status :int 0)
    (state body :string "")
    (action load []
      (match (http/get "https://example.com/data")
        (case (ok response)
          (do (set! status (. response status))
              (set! body (. response body))))
        (case (err error)
          (set! body (error-message error)))))
    (action save []
      (match (http/post "https://example.com/data" "payload")
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! body (error-message error)))))
    (action load-with-headers []
      (match (http/get "https://example.com/auth"
               [(HttpHeader :name "Accept" :value "application/json")])
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! body (error-message error)))))
    (action save-with-headers []
      (match (http/post "https://example.com/auth" "payload"
               [(HttpHeader :name "Authorization" :value "Bearer token")])
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! body (error-message error)))))
    (action save-json []
      (match (http/post-json "https://example.com/data" "{\"done\":true}"
               [(HttpHeader :name "Authorization" :value "Bearer token")])
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! body (error-message error)))))
    (view
      (vstack :id "root"
        (text :id "status" :value (str status))
        (button :id "load_btn" :label "Load" :on-tap (call load))
        (button :id "save_btn" :label "Save" :on-tap (call save))))))
"##;
    let app = parse_app(source).expect("parse http app");
    let bundle = compile_web(&app).expect("compile http app for web");
    assert_eq!(
        bundle.permissions,
        vec![
            "http/get".to_string(),
            "http/post".to_string(),
            "http/post-json".to_string()
        ]
    );
    let js = &bundle.files["app.js"];
    assert!(js.contains("async function refinelHttpRequest"));
    assert!(js.contains(
        "async function refinelHttpRequest(method, urlText, body, contentType, headers)"
    ));
    assert!(js.contains("async function httpGet(url, headers = [])"));
    assert!(js.contains("async function httpPost(url, body, headers = [])"));
    assert!(js.contains("async function httpPostJson(url, body, headers = [])"));
    assert!(js.contains("return { ok: false, error: { tag: \"InvalidUrl\" } };"));
    assert!(js.contains("tag: \"RequestFailed\""));
    assert!(js.contains("new Headers()"));
    assert!(js.contains("headerMap.set(header.name, header.value)"));
    assert!(js.contains("\"text/plain; charset=utf-8\""));
    assert!(js.contains("\"application/json\""));
    assert!(js.contains("const __m = await httpGet(\"https://example.com/data\");"));
    assert!(js.contains("await httpPost(\"https://example.com/data\", \"payload\")"));
    assert!(js.contains("await httpGet(\"https://example.com/auth\","));
    assert!(js.contains("await httpPost(\"https://example.com/auth\", \"payload\","));
    assert!(js.contains("httpPostJson(\"https://example.com/data\", \"{\\\"done\\\":true}\""));
    assert!(js.contains("async function action_load()"));
    assert!(js.contains("async function action_save()"));
    assert!(js.contains("async function action_saveJson()"));
    assert_valid_js_if_node_available(js);
}

fn web_attr_after(html: &str, marker: &str, attr: &str) -> String {
    let start = html
        .find(marker)
        .unwrap_or_else(|| panic!("missing marker {marker}"));
    let rest = &html[start..];
    let needle = format!("{attr}=\"");
    let attr_start = rest
        .find(&needle)
        .unwrap_or_else(|| panic!("missing attribute {attr} after {marker}"))
        + needle.len();
    let attr_end = rest[attr_start..]
        .find('"')
        .expect("closing attribute quote")
        + attr_start;
    rest[attr_start..attr_end].to_string()
}

fn web_css_rule<'a>(css: &'a str, selector: &str) -> &'a str {
    let start = css
        .find(selector)
        .unwrap_or_else(|| panic!("missing CSS rule for {selector}"));
    let end = css[start..].find('}').expect("rule closing brace") + start;
    &css[start..=end]
}

fn web_css_value(rule: &str, property: &str) -> String {
    let needle = format!("{property}: ");
    let start = rule
        .find(&needle)
        .unwrap_or_else(|| panic!("missing declaration {property} in rule:\n{rule}"))
        + needle.len();
    let end = rule[start..].find(';').expect("declaration semicolon") + start;
    rule[start..end].to_string()
}

#[test]
fn compile_web_supports_custom_keyframes_and_custom_cubic_bezier_easing() {
    let source = r##"(app CustomMotionApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8))
  (record Row
    (id :int)
    (label :string))
  (screen Home
    (state show :bool true)
    (state rows (list Row)
      [(Row :id 1 :label "Alpha") (Row :id 2 :label "Beta")])
    (action toggle []
      (set! show (not show)))
    (view
      (vstack :id "root" :bg :color/bg :gap :space/sm
        (text :id "heading" :value "Hello" :color :color/text
              :animate :fade-in :duration 350 :delay 50 :easing :ease-out :loop :once)
        (button :id "cta" :label "Go" :on-tap (call toggle)
                :animate :pulse :duration 1200 :loop :infinite)
        (box :id "custom_card"
             :animate :custom :duration 600 :delay 80 :easing "0.33 1 0.68 1" :loop :alternate
             :keyframes "0% opacity=0 y=18; 60% opacity=100 y=-4; 100% opacity=100 y=0"
          (text :id "card_title" :value "Card" :color :color/text))
        (text :id "shared_motion" :value "Echo" :color :color/text
              :animate :custom :duration 420 :easing "0.33 1 0.68 1"
              :keyframes "0% opacity=0 y=18; 60% opacity=100 y=-4; 100% opacity=100 y=0")
        (if :id "notice_if" show
          (text :id "notice" :value "Shown" :color :color/text
                :animate :slide-up :delay 40 :easing :spring)
          (text :id "hidden_notice" :value "Hidden" :color :color/text
                :animate :fade-in))
        (for :id "row_list" [row rows] :key (. row id)
          (if :id "row_state" (> (. row id) 0)
            (button :id "row_btn" :label (. row label) :on-tap (call toggle)
                    :animate :custom :duration 240 :easing "0.2 0.8 0.2 1" :loop :infinite
                    :keyframes "0% x=-12 opacity=40; 100% x=0 opacity=100")
            (text :id "row_empty" :value "None" :color :color/text
                  :animate :fade-in)))))))
"##;
    let app = parse_app(source).expect("custom motion app parses");
    let bundle = compile_web(&app).expect("compile_web succeeds for custom animations");
    let html = &bundle.files["index.html"];
    let css = &bundle.files["styles.css"];
    let js = &bundle.files["app.js"];

    // HTML metadata preserves preset/custom parameters and the effective timing curve.
    assert_eq!(
        web_attr_after(html, "data-refinel-id=\"heading\"", "data-refinel-animate"),
        "fade-in"
    );
    assert_eq!(
        web_attr_after(html, "data-refinel-id=\"heading\"", "data-refinel-duration"),
        "350"
    );
    assert_eq!(
        web_attr_after(html, "data-refinel-id=\"heading\"", "data-refinel-delay"),
        "50"
    );
    assert_eq!(
        web_attr_after(html, "data-refinel-id=\"heading\"", "data-refinel-loop"),
        "once"
    );
    assert_eq!(
        web_attr_after(html, "data-refinel-id=\"heading\"", "data-refinel-easing"),
        "ease-out"
    );
    assert_eq!(
        web_attr_after(
            html,
            "data-refinel-id=\"custom_card\"",
            "data-refinel-animate"
        ),
        "custom"
    );
    assert_eq!(
        web_attr_after(
            html,
            "data-refinel-id=\"custom_card\"",
            "data-refinel-duration"
        ),
        "600"
    );
    assert_eq!(
        web_attr_after(
            html,
            "data-refinel-id=\"custom_card\"",
            "data-refinel-delay"
        ),
        "80"
    );
    assert_eq!(
        web_attr_after(html, "data-refinel-id=\"custom_card\"", "data-refinel-loop"),
        "alternate"
    );
    assert_eq!(
        web_attr_after(
            html,
            "data-refinel-id=\"custom_card\"",
            "data-refinel-easing"
        ),
        "cubic-bezier(0.33, 1, 0.68, 1)"
    );

    // Preset keyframes come from the shared core timeline definitions.
    assert!(css.contains(
        "@keyframes refinel-fade-in { 0% { opacity: 0; transform: translate(0px, 0px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));
    assert!(css.contains(
        "@keyframes refinel-slide-up { 0% { opacity: 0; transform: translate(0px, 18px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));
    assert!(css.contains(
        "@keyframes refinel-pulse { 0% { opacity: 1; transform: translate(0px, 0px); } 50% { opacity: 0.55; transform: translate(0px, 0px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));

    let card_rule = web_css_rule(css, "[data-refinel-id=\"custom_card\"]");
    let custom_name = web_css_value(card_rule, "animation-name");
    assert!(
        custom_name.starts_with("refinel-kf-"),
        "unexpected custom keyframes name: {custom_name}"
    );
    assert_eq!(
        web_attr_after(
            html,
            "data-refinel-id=\"custom_card\"",
            "data-refinel-keyframes"
        ),
        custom_name
    );
    // Identical timelines share one @keyframes definition.
    let shared_rule = web_css_rule(css, "[data-refinel-id=\"shared_motion\"]");
    assert_eq!(web_css_value(shared_rule, "animation-name"), custom_name);
    assert_eq!(
        web_attr_after(
            html,
            "data-refinel-id=\"shared_motion\"",
            "data-refinel-keyframes"
        ),
        custom_name
    );
    assert!(css.contains(&format!(
        "@keyframes {custom_name} {{ 0% {{ opacity: 0; transform: translate(0px, 18px); }} 60% {{ opacity: 1; transform: translate(0px, -4px); }} 100% {{ opacity: 1; transform: translate(0px, 0px); }} }}"
    )));

    // Static custom animation: duration, delay, alternate loop, easing and fill match core.
    assert_eq!(web_css_value(card_rule, "animation-duration"), "600ms");
    assert_eq!(web_css_value(card_rule, "animation-delay"), "80ms");
    assert_eq!(
        web_css_value(card_rule, "animation-timing-function"),
        "cubic-bezier(0.33, 1, 0.68, 1)"
    );
    assert_eq!(
        web_css_value(card_rule, "animation-iteration-count"),
        "infinite"
    );
    assert_eq!(web_css_value(card_rule, "animation-fill-mode"), "both");
    assert_eq!(web_css_value(card_rule, "animation-direction"), "alternate");
    assert_eq!(web_css_value(shared_rule, "animation-duration"), "420ms");
    assert_eq!(web_css_value(shared_rule, "animation-iteration-count"), "1");
    assert_eq!(web_css_value(shared_rule, "animation-fill-mode"), "both");
    assert!(!shared_rule.contains("animation-direction"));

    let heading_rule = web_css_rule(css, "[data-refinel-id=\"heading\"]");
    assert_eq!(
        web_css_value(heading_rule, "animation-name"),
        "refinel-fade-in"
    );
    assert_eq!(web_css_value(heading_rule, "animation-duration"), "350ms");
    assert_eq!(web_css_value(heading_rule, "animation-delay"), "50ms");
    assert_eq!(
        web_css_value(heading_rule, "animation-timing-function"),
        "cubic-bezier(0.33, 1, 0.68, 1)"
    );
    assert_eq!(
        web_css_value(heading_rule, "animation-iteration-count"),
        "1"
    );
    assert_eq!(web_css_value(heading_rule, "animation-fill-mode"), "both");

    let notice_rule = web_css_rule(css, "[data-refinel-id=\"notice\"]");
    assert_eq!(
        web_css_value(notice_rule, "animation-name"),
        "refinel-slide-up"
    );
    assert_eq!(web_css_value(notice_rule, "animation-delay"), "40ms");
    assert_eq!(
        web_css_value(notice_rule, "animation-timing-function"),
        "cubic-bezier(0.34, 1.56, 0.64, 1)"
    );
    assert_eq!(web_css_value(notice_rule, "animation-fill-mode"), "both");

    // Dynamically rendered for/if nodes get per-node CSS and explicit JS animation styles.
    let row_rule = web_css_rule(css, ".refinel-node-row_btn");
    let row_name = web_css_value(row_rule, "animation-name");
    assert!(row_name.starts_with("refinel-kf-"));
    assert_ne!(row_name, custom_name);
    assert_eq!(web_css_value(row_rule, "animation-duration"), "240ms");
    assert_eq!(
        web_css_value(row_rule, "animation-timing-function"),
        "cubic-bezier(0.2, 0.8, 0.2, 1)"
    );
    assert_eq!(
        web_css_value(row_rule, "animation-iteration-count"),
        "infinite"
    );
    assert_eq!(web_css_value(row_rule, "animation-fill-mode"), "both");
    assert!(css.contains(&format!(
        "@keyframes {row_name} {{ 0% {{ opacity: 0.4; transform: translate(-12px, 0px); }} 100% {{ opacity: 1; transform: translate(0px, 0px); }} }}"
    )));
    assert_eq!(css.matches("@keyframes refinel-kf-").count(), 2);

    let row_empty_rule = web_css_rule(css, ".refinel-node-row_empty");
    assert_eq!(
        web_css_value(row_empty_rule, "animation-name"),
        "refinel-fade-in"
    );
    assert_eq!(
        web_css_value(row_empty_rule, "animation-timing-function"),
        "cubic-bezier(0.33, 1, 0.68, 1)"
    );

    assert!(js.contains("function renderFor_0_rowList()"));
    assert!(js.contains(&format!(".style.animationName = \"{row_name}\";")));
    assert!(js.contains(".style.animationName = \"refinel-fade-in\";"));
    assert!(js.contains(".style.animationDuration = \"240ms\";"));
    assert!(js.contains(".style.animationDelay = \"0ms\";"));
    assert!(js.contains(".style.animationTimingFunction = \"cubic-bezier(0.2, 0.8, 0.2, 1)\";"));
    assert!(js.contains(".style.animationTimingFunction = \"cubic-bezier(0.33, 1, 0.68, 1)\";"));
    assert!(js.contains(".style.animationIterationCount = \"infinite\";"));
    assert!(js.contains(".style.animationFillMode = \"both\";"));
    assert_valid_js_if_node_available(js);
}

#[test]
fn named_styles_apply_to_matching_nodes_and_keep_local_overrides() {
    let src = r##"(app StyleWeb
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :accent :light "#2563EB" :dark "#60A5FA"))
  (styles
    (style :subtitle :font "Georgia" :size 12 :color :color/accent))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "s1" :value "A" :style :style/subtitle)
        (text :id "s2" :value "B" :style :style/subtitle :size 18)))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_web(&app).expect("compile");
    let css = &bundle.files["styles.css"];
    let s1 = css.find("[data-refinel-id=\"s1\"]").expect("s1 css");
    let s2 = css.find("[data-refinel-id=\"s2\"]").expect("s2 css");
    let s1_block = &css[s1..s2];
    let s2_block = &css[s2..];
    assert!(s1_block.contains("font-family: \"Georgia\""));
    assert!(s1_block.contains("font-size: 12px"));
    assert!(s1_block.contains("var(--refinel-color-accent)"));
    assert!(s2_block.contains("font-size: 18px"));
}

#[test]
fn stacks_default_to_leading_alignment() {
    let src = r##"(app CenteredStacks
  (tokens
    (color :bg :light "#FFFFFF" :dark "#111827")
    (space :sm 8))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg
        (hstack :id "header" :width :fill :align :center
          (text :id "logo" :value "Brand"))
        (vstack :id "panel" :width 200 :height 120)))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_web(&app).expect("compile");
    let css = &bundle.files["styles.css"];

    let root = web_css_rule(css, "[data-refinel-id=\"root\"]");
    assert_eq!(web_css_value(root, "align-items"), "flex-start");
    assert_eq!(web_css_value(root, "justify-content"), "center");

    let header = web_css_rule(css, "[data-refinel-id=\"header\"]");
    assert_eq!(web_css_value(header, "align-items"), "center");
    assert_eq!(web_css_value(header, "justify-content"), "center");

    let panel = web_css_rule(css, "[data-refinel-id=\"panel\"]");
    assert_eq!(web_css_value(panel, "align-items"), "flex-start");
    assert_eq!(web_css_value(panel, "justify-content"), "center");
}

#[test]
fn stacks_map_two_dimensional_align_keywords_to_axes() {
    let src = r##"(app AlignStacks
  (tokens
    (color :bg :light "#FFFFFF" :dark "#111827"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg :align :top-leading
        (hstack :id "row" :width :fill :align :leading
          (text :id "label" :value "Brand"))
        (vstack :id "panel" :width 200 :height 120 :align :bottom-trailing)))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_web(&app).expect("compile");
    let css = &bundle.files["styles.css"];

    let root = web_css_rule(css, "[data-refinel-id=\"root\"]");
    assert_eq!(web_css_value(root, "align-items"), "flex-start");
    assert_eq!(web_css_value(root, "justify-content"), "flex-start");

    let row = web_css_rule(css, "[data-refinel-id=\"row\"]");
    assert_eq!(web_css_value(row, "align-items"), "center");
    assert_eq!(web_css_value(row, "justify-content"), "flex-start");

    let panel = web_css_rule(css, "[data-refinel-id=\"panel\"]");
    assert_eq!(web_css_value(panel, "align-items"), "flex-end");
    assert_eq!(web_css_value(panel, "justify-content"), "flex-end");
}

#[test]
fn stacks_support_left_and_right_align_aliases() {
    let src = r##"(app AliasAlignStacks
  (screen Home
    (view
      (vstack :id "root" :align :top-leading
        (vstack :id "left_stack" :width 200 :align :left
          (text :id "a" :value "A"))
        (vstack :id "right_stack" :width 200 :align :right
          (text :id "b" :value "B"))
        (hstack :id "right_row" :width 200 :align :right
          (text :id "c" :value "C"))))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_web(&app).expect("compile");
    let css = &bundle.files["styles.css"];

    let left_stack = web_css_rule(css, "[data-refinel-id=\"left_stack\"]");
    assert_eq!(web_css_value(left_stack, "align-items"), "flex-start");
    assert_eq!(web_css_value(left_stack, "justify-content"), "center");

    let right_stack = web_css_rule(css, "[data-refinel-id=\"right_stack\"]");
    assert_eq!(web_css_value(right_stack, "align-items"), "flex-end");

    let right_row = web_css_rule(css, "[data-refinel-id=\"right_row\"]");
    assert_eq!(web_css_value(right_row, "align-items"), "center");
    assert_eq!(web_css_value(right_row, "justify-content"), "flex-end");
}

#[test]
fn compiles_borders_and_border_colors() {
    let app = parse_app(BORDER_RFL).expect("parse");
    let bundle = compile_web(&app).expect("compile");
    let css = &bundle.files["styles.css"];

    let root = web_css_rule(css, "[data-refinel-id=\"root\"]");
    assert_eq!(
        web_css_value(root, "border"),
        "1px solid var(--refinel-color-stroke)"
    );

    let card = web_css_rule(css, "[data-refinel-id=\"card\"]");
    assert_eq!(
        web_css_value(card, "border"),
        "var(--refinel-space-thin) solid var(--refinel-color-stroke)"
    );

    let label = web_css_rule(css, "[data-refinel-id=\"label\"]");
    assert_eq!(web_css_value(label, "border"), "2px solid #FF0000");

    let ok = web_css_rule(css, "[data-refinel-id=\"ok\"]");
    assert_eq!(
        web_css_value(ok, "border"),
        "1px solid var(--refinel-default-text)"
    );

    let memo = web_css_rule(css, "[data-refinel-id=\"memo\"]");
    assert_eq!(
        web_css_value(memo, "border"),
        "var(--refinel-space-thin) solid var(--refinel-default-text)"
    );

    let row = web_css_rule(css, ".refinel-node-row");
    assert_eq!(
        web_css_value(row, "border"),
        "2px solid var(--refinel-default-text)"
    );
    let row_label = web_css_rule(css, ".refinel-node-row_label");
    assert_eq!(web_css_value(row_label, "border"), "1px solid #00FF00");
}

#[test]
fn compile_web_actions_can_replay_node_animations() {
    let src = r##"(app AnimateActionWeb
  (tokens (color :bg :light "#FFFFFF" :dark "#0F172A"))
  (record Row (id :int) (label :string))
  (screen Home
    (state count :int 0)
    (state rows (list Row) [(Row :id 1 :label "A")])
    (action bump []
      (do
        (set! count (+ count 1))
        (animate "card")
        (animate "row_btn")))
    (view
      (vstack :id "root" :bg :color/bg
        (box :id "card" :animate :pulse)
        (for :id "row_list" [row rows] :key (. row id)
          (button :id "row_btn" :label (. row label) :animate :fade-in
                  :on-tap (call bump)))
        (button :id "cta" :label (str "Go " count) :on-tap (call bump))))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_web(&app).expect("compile web animate action app");
    let js = &bundle.files["app.js"];

    assert!(js.contains("const __refinelPendingAnimations = [];"));
    assert!(js.contains("function __refinelFlushAnimations()"));
    assert!(js.contains("data-refinel-source-id"));
    assert!(js.contains("el.style.animation = \"none\";"));
    assert!(js.contains("__refinelPendingAnimations.push(\"card\");"));
    assert!(js.contains("__refinelPendingAnimations.push(\"row_btn\");"));

    let bump_start = js
        .find("function action_bump()")
        .expect("action_bump emitted");
    let bump_tail = &js[bump_start..];
    let bump_end = bump_tail.find("\n  }\n").expect("action_bump ends");
    let bump_body = &bump_tail[..bump_end];
    assert!(bump_body.contains("state.count = state.count + 1;"));
    assert!(bump_body.contains("__refinelPendingAnimations.push(\"card\");"));
    assert!(bump_body.contains("__refinelPendingAnimations.push(\"row_btn\");"));
    assert!(bump_body.contains("__refinelFlushAnimations();"));
    assert_valid_js_if_node_available(js);

    let counter = compile_web(&parse_app(COUNTER_RFL).expect("counter")).expect("counter web");
    assert!(!counter.files["app.js"].contains("__refinelPendingAnimations"));
}

const SHADOW_RFL: &str = r##"(app ShadowApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (space :md 16)
    (radius :md 12))
  (screen Home
    (state depth :int 20)
    (view
      (vstack :id "root" :bg :color/bg :padding :space/md
        (box :id "card" :padding :space/md :bg :color/surface :radius :radius/md :shadow 35
          (text :id "label" :value "Hello" :shadow 0))
        (button :id "btn" :label "Go" :bg :color/surface :shadow (+ depth 10))))))
"##;

#[test]
fn compiles_shadow_strength_to_css_and_dynamic_js() {
    let app = parse_app(SHADOW_RFL).unwrap();
    let bundle = compile_web(&app).expect("compile web with shadow");
    let css = &bundle.files["styles.css"];
    assert!(
        css.contains("box-shadow: 0 4px 12px rgba(0, 0, 0, 0.35);"),
        "css missing static shadow:\n{css}"
    );
    let js = &bundle.files["app.js"];
    assert!(
        js.contains("boxShadow") && js.contains("__shadowStrength"),
        "js missing dynamic shadow update:\n{js}"
    );
    assert_valid_js_if_node_available(js);
}

#[test]
fn compile_web_declarative_animation_triggers_idle_and_replay() {
    let source = r##"
(app WebTriggerApp
  (screen Home
    (state memo :string "")
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/press_btn)
        (text :id "result" :value "Done" :animate :fade-in :animate-on :submit/memo_input)
        (button :id "press_btn" :label "Press")
        (text-field :id "memo_input" :placeholder "Memo" :bind memo)))))
"##;
    let app = parse_app(source).expect("parse web trigger app");
    let bundle = compile_web(&app).expect("compile web trigger app");
    let html = &bundle.files["index.html"];
    let css = &bundle.files["styles.css"];
    let js = &bundle.files["app.js"];

    assert!(
        css.contains("[data-refinel-animate-on]:not(.refinel-animate-playing) { animation-name: none !important; }"),
        "missing trigger idle suppression rule:\n{css}"
    );
    assert!(
        html.contains("data-refinel-animate-on=\"tap/press_btn\""),
        "missing tap trigger attribute in html:\n{html}"
    );
    assert!(
        html.contains("data-refinel-animate-on=\"submit/memo_input\""),
        "missing submit trigger attribute in html:\n{html}"
    );
    assert!(js.contains("el.classList.remove(\"refinel-animate-playing\");"));
    assert!(js.contains("el.classList.add(\"refinel-animate-playing\");"));
    assert!(
        js.contains("__refinelPendingAnimations.push(\"card\");"),
        "missing tap animation push:\n{js}"
    );
    assert!(
        js.contains("__refinelPendingAnimations.push(\"result\");"),
        "missing submit animation push:\n{js}"
    );
    assert!(
        js.contains("document.querySelector('[data-refinel-id=\"press_btn\"]')"),
        "trigger-only button should be wired in mount:\n{js}"
    );
    assert!(
        js.contains("input_0.addEventListener(\"keydown\""),
        "trigger-only text field should have enter listener:\n{js}"
    );
    assert_valid_js_if_node_available(js);
}

#[test]
fn compile_web_dynamic_loop_declarative_animation_triggers() {
    let source = r##"
(app WebDynamicTriggerApp
  (record Item
    (id :int)
    (lbl :string))
  (screen Home
    (state items (list Item) [(Item :id 1 :lbl "Alpha") (Item :id 2 :lbl "Beta")])
    (view
      (vstack :id "root"
        (for :id "rows" [item items] :key (. item id)
          (hstack :id "row"
            (box :id "row_card" :animate :fade-in :animate-on :tap/press_row
              (text :id "row_label" :value (. item lbl)))
            (button :id "press_row" :label "Press")))))))
"##;
    let app = parse_app(source).expect("parse web dynamic trigger app");
    let bundle = compile_web(&app).expect("compile web dynamic trigger app");
    let js = &bundle.files["app.js"];
    assert!(
        js.contains("data-refinel-animate-on"),
        "dynamic triggered node should carry trigger attribute:\n{js}"
    );
    assert!(
        js.contains("__refinelPendingAnimations.push(\"row_card\");"),
        "dynamic trigger handler should push target:\n{js}"
    );
    assert!(
        js.contains("addEventListener(\"click\""),
        "dynamic button trigger handler should be wired:\n{js}"
    );
    assert_valid_js_if_node_available(js);
}

#[test]
fn compiles_component_states_on_same_button_in_web() {
    let source = r##"
(app StateToggleWeb
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#E2E8F0" :dark "#1E293B")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (radius :md 14))
  (screen Home
    (state active :bool false)
    (action toggle []
      (set! active (not active)))
    (view
      (vstack :id "root" :bg :color/bg
        (button :id "toggle_btn" :label "Off" :bg :color/surface :color :color/text
                :radius :radius/md :on-tap (call toggle)
          (when :on active
            :label "On"
            :bg :color/primary
            :color :color/on-accent))))))
"##;
    let app = parse_app(source).expect("parse web component state app");
    let bundle = compile_web(&app).expect("compile web component state app");
    let css = &bundle.files["styles.css"];
    let js = &bundle.files["app.js"];
    assert!(css.contains("var(--refinel-color-primary)"));
    assert!(css.contains("var(--refinel-color-surface)"));
    assert!(css.contains("border-radius: var(--refinel-radius-md);"));
    assert_valid_js_if_node_available(js);
}

#[test]
fn compile_web_emits_css_percent_width_and_height() {
    let source = r##"
(app PercentWebApp
  (screen Home
    (view
      (vstack :id "root" :width 100% :height 100%
        (box :id "half" :width 50% :height 25%)))))
"##;
    let app = parse_app(source).expect("parse percent app");
    let bundle = compile_web(&app).expect("compile_web succeeds");
    let css = &bundle.files["styles.css"];
    let half = web_css_rule(css, "[data-refinel-id=\"half\"]");
    assert_eq!(web_css_value(half, "width"), "50%");
    assert_eq!(web_css_value(half, "height"), "25%");
    let root = web_css_rule(css, "[data-refinel-id=\"root\"]");
    assert_eq!(web_css_value(root, "width"), "100%");
    assert!(!root.contains("width: 100%;") || root.contains("min-height: 100vh"));
}
