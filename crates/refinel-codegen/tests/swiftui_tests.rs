use refinel_codegen::{SwiftUiCompiler, compile_swiftui};
use refinel_core::{CompileError, CompilerRegistry, TargetCompiler, TargetId, parse_app};
use std::path::PathBuf;
use std::process::Command;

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

#[test]
fn compile_swiftui_generates_pure_self_contained_bundle() {
    let app = parse_app(COUNTER_RFL).unwrap();
    let bundle = compile_swiftui(&app).expect("compile_swiftui should succeed");

    assert_eq!(bundle.target, "swiftui");
    assert_eq!(bundle.permissions, vec!["clipboard/copy".to_string()]);
    assert!(bundle.files.contains_key("RefinelTokens.swift"));
    assert!(bundle.files.contains_key("RefinelCapabilities.swift"));
    assert!(bundle.files.contains_key("HomeView.swift"));
    assert!(bundle.files.contains_key("CounterApp.swift"));

    // Confirm ZERO RefinelDevKit or interpreter dependency across all generated files
    for (name, content) in &bundle.files {
        assert!(
            !content.contains("RefinelDevKit"),
            "generated {name} must not depend on RefinelDevKit"
        );
    }

    let tokens = &bundle.files["RefinelTokens.swift"];
    assert!(tokens.contains("public static let colorOnAccent: Color"));
    assert!(tokens.contains("public static let spaceMd: CGFloat = 16"));
    assert!(tokens.contains("public static let radiusMd: CGFloat = 12"));
    assert!(tokens.contains("UIColor"));
    assert!(tokens.contains("NSColor"));

    let caps = &bundle.files["RefinelCapabilities.swift"];
    assert!(caps.contains("public enum RefinelClipboard"));
    assert!(caps.contains("@MainActor"));
    assert!(caps.contains("UIPasteboard"));
    assert!(caps.contains("NSPasteboard"));
    assert!(!caps.contains("RefinelHaptics"));
    assert!(!caps.contains("RefinelBiometrics"));

    let home = &bundle.files["HomeView.swift"];
    assert!(home.contains("@State private var count: Int = 0"));
    assert!(home.contains("@State private var memo: String = \"\""));
    assert!(home.contains("VStack(alignment: .leading, spacing: RefinelTokens.spaceMd)"));
    assert!(home.contains("HStack(alignment: .center, spacing: RefinelTokens.spaceSm)"));
    assert!(home.contains("TextField(\"Type here\", text: $memo)"));
    assert!(home.contains(".textFieldStyle(.plain)"));
    assert!(home.contains(".font(.system(size: 16, weight: .medium, design: .rounded))"));
    assert!(home.contains(".foregroundStyle(RefinelTokens.colorText)"));
    assert!(home.contains("EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12)"));
    assert!(home.contains("EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16)"));
    assert!(home.contains(".buttonStyle(.plain)"));
    assert!(home.contains(
        "await RefinelClipboard.copy(RefinelRuntime.strConcat([RefinelRuntime.intToText(count)]))"
    ));
    assert!(home.contains(".id(\"home\")"));
    assert!(home.contains(".id(\"memo_input\")"));
    assert!(home.contains(".id(\"badge\")"));
    assert!(home.contains(".id(\"spacer\")"));

    // Root frame MUST come before root background
    let frame_idx = home
        .find(".frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)")
        .expect("root frame missing");
    let bg_idx = home
        .find(".background(RefinelTokens.colorBg)")
        .expect("root bg missing");
    assert!(
        frame_idx < bg_idx,
        "root .frame must precede root .background"
    );

    let entry = &bundle.files["CounterApp.swift"];
    assert!(entry.contains("@main"));
    assert!(entry.contains("struct CounterApp: App"));
    assert!(entry.contains("HomeView()"));
}

#[test]
fn compile_swiftui_omits_capabilities_file_when_unused() {
    let no_caps = r##"
(app SimpleApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#000000")
    (space :md 16))
  (screen Main
    (state count :int 0)
    (action inc []
      (set! count (+ count 1)))
    (view
      (vstack :id "root" :gap :space/md :bg :color/bg
        (text :id "lbl" :value (str count) :size 20)
        (button :id "btn" :label "Add" :on-tap (call inc))))))
"##;
    let app = parse_app(no_caps).unwrap();
    let bundle = compile_swiftui(&app).unwrap();
    assert!(!bundle.files.contains_key("RefinelCapabilities.swift"));
    assert!(bundle.permissions.is_empty());
    assert!(bundle.files.contains_key("RefinelTokens.swift"));
    assert!(bundle.files.contains_key("MainView.swift"));
    assert!(bundle.files.contains_key("SimpleApp.swift"));
}

#[test]
fn compile_swiftui_supports_text_field_and_custom_fonts() {
    let custom_font_app = r##"
(app TypographyApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :ink :light "#111827" :dark "#F8FAFC")
    (space :md 16)
    (radius :sm 8))
  (screen Editor
    (state title-text :string "Draft")
    (state body-text :string "")
    (action reset []
      (set! body-text ""))
    (view
      (vstack :id "root" :gap :space/md :bg :color/bg
        (text :id "heading" :value "Editor" :font "Georgia" :size 24 :weight :bold :color :color/ink)
        (text :id "code_lbl" :value "mono" :font :mono :size 13 :weight :regular)
        (text :id "sys_lbl" :value "sys" :font :system :size 14)
        (text-field :id "title_input"
                    :placeholder "Title"
                    :bind title-text
                    :font "Avenir Next"
                    :size 18
                    :weight :semibold
                    :color :color/ink
                    :align :leading
                    :padding :space/md
                    :width 320
                    :radius :radius/sm)
        (text-field :id "body_input"
                    :bind body-text
                    :font :serif
                    :size 15)
        (button :id "reset_btn"
                :label "Reset"
                :font "Menlo"
                :size 14
                :weight :medium
                :on-tap (call reset))))))
"##;

    let app = parse_app(custom_font_app).unwrap();
    let bundle = compile_swiftui(&app).expect("compile_swiftui should succeed");
    let view = &bundle.files["EditorView.swift"];

    assert!(view.contains("@State private var titleText: String = \"Draft\""));
    assert!(view.contains("@State private var bodyText: String = \"\""));
    assert!(view.contains(".font(Font.custom(\"Georgia\", size: 24).weight(.bold))"));
    assert!(view.contains(".font(.system(size: 13, weight: .regular, design: .monospaced))"));
    assert!(view.contains(".font(.system(size: 14, weight: .regular, design: .default))"));
    assert!(view.contains("TextField(\"Title\", text: $titleText)"));
    assert!(view.contains(".font(Font.custom(\"Avenir Next\", size: 18).weight(.semibold))"));
    assert!(view.contains(".multilineTextAlignment(.leading)"));
    assert!(view.contains(".padding(RefinelTokens.spaceMd)"));
    assert!(view.contains(".frame(width: 320)"));
    assert!(view.contains(
        ".clipShape(RoundedRectangle(cornerRadius: RefinelTokens.radiusSm, style: .continuous))"
    ));
    assert!(view.contains("TextField(\"\", text: $bodyText)"));
    assert!(view.contains(".font(.system(size: 15, weight: .regular, design: .serif))"));
    assert!(view.contains(".padding(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))"));
    assert!(view.contains(".clipShape(RoundedRectangle(cornerRadius: 0, style: .continuous))"));
    assert!(view.contains(".font(Font.custom(\"Menlo\", size: 14).weight(.medium))"));
}

#[test]
fn compile_swiftui_supports_native_haptics_and_biometrics_capabilities() {
    let native_caps = r##"
(app SecureApp
  (capabilities
    (use haptics/impact)
    (use biometrics/authenticate))
  (screen Vault
    (state unlocked :bool false)
    (action pulse []
      (haptics/impact "light"))
    (action unlock []
      (do (await (biometrics/authenticate "Unlock Vault"))
          (set! unlocked true)))
    (view
      (vstack :id "root"
        (button :id "pulse_btn" :label "Pulse" :on-tap (call pulse))
        (button :id "unlock_btn" :label "Unlock" :on-tap (call unlock))))))
"##;

    let app = parse_app(native_caps).unwrap();
    let bundle = compile_swiftui(&app).expect("SwiftUI should support haptics and biometrics");
    assert_eq!(
        bundle.permissions,
        vec![
            "haptics/impact".to_string(),
            "biometrics/authenticate".to_string()
        ]
    );
    let caps = &bundle.files["RefinelCapabilities.swift"];
    assert!(caps.contains("public enum RefinelHaptics"));
    assert!(caps.contains("UIImpactFeedbackGenerator"));
    assert!(caps.contains("NSHapticFeedbackManager"));
    assert!(caps.contains("public enum RefinelBiometrics"));
    assert!(caps.contains("import LocalAuthentication"));
    assert!(caps.contains("LAContext"));
    assert!(!caps.contains("RefinelClipboard"));

    let view = &bundle.files["VaultView.swift"];
    assert!(view.contains("private func pulse() {"));
    assert!(view.contains("RefinelHaptics.impact(\"light\")"));
    assert!(view.contains("private func unlock() async {"));
    assert!(view.contains("await RefinelBiometrics.authenticate(\"Unlock Vault\")"));
}

#[test]
fn swiftui_compiler_registers_and_rejects_invalid_app() {
    let mut registry = CompilerRegistry::new();
    registry.register(SwiftUiCompiler);
    assert_eq!(SwiftUiCompiler.target(), TargetId::SwiftUi);

    let app = parse_app(COUNTER_RFL).unwrap();
    let bundle = registry
        .compile_by_name("swiftui", &app)
        .expect("registry compile should succeed");
    assert_eq!(bundle.target, "swiftui");
    assert!(bundle.files.contains_key("HomeView.swift"));

    let invalid = r#"
(app BrokenApp
  (screen Home
    (view
      (text :value "missing id"))))
"#;
    let bad_app = parse_app(invalid).unwrap();
    let err = SwiftUiCompiler
        .compile(&bad_app)
        .expect_err("invalid app must fail verification before codegen");
    assert!(matches!(err, CompileError::VerificationFailed(_)));
}

#[test]
fn compile_swiftui_maps_abstract_icons_to_sf_symbols_without_anyview() {
    let icon_app = r##"
(app IconApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (radius :md 12))
  (screen Home
    (state ready :bool true)
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "info_lbl" :value "Ready" :icon :icon/info :color :color/text)
        (if :id "cond" ready
          (button :id "copy_btn" :label "Copy" :icon :icon/copy :bg :color/primary :color :color/on-accent :radius :radius/md)
          (button :id "spark_btn" :label "AI" :icon :icon/sparkles))))))
"##;
    let app = parse_app(icon_app).unwrap();
    let bundle = compile_swiftui(&app).expect("SwiftUI icon compilation should succeed");
    let home = &bundle.files["HomeView.swift"];

    assert!(home.contains("HStack(spacing: 6)"));
    assert!(home.contains("Image(systemName: \"doc.on.doc\")"));
    assert!(home.contains("Image(systemName: \"info.circle\")"));
    assert!(home.contains("Image(systemName: \"sparkles\")"));
    assert!(home.contains("if ready {"));
    assert!(home.contains("} else {"));
    assert!(!home.contains("AnyView"));
}

fn allow_skip_native_tests() -> bool {
    std::env::var("REFINEL_ALLOW_SKIP_NATIVE_TESTS").as_deref() == Ok("1")
}

fn skip_swiftc_if_allowed(reason: &str) {
    if allow_skip_native_tests() {
        return;
    }
    if cfg!(target_os = "macos") {
        panic!(
            "swiftc toolchain unavailable for SwiftUI typecheck ({reason}); set REFINEL_ALLOW_SKIP_NATIVE_TESTS=1 to skip explicitly"
        );
    }
}

fn swiftc_typecheck_bundle_for_sdk(
    files: &std::collections::BTreeMap<String, String>,
    label: &str,
    sdk_name: &str,
    target_triple: Option<&str>,
) {
    if !std::path::Path::new("/usr/bin/swiftc").exists() {
        skip_swiftc_if_allowed("missing /usr/bin/swiftc");
        return;
    }
    let sdk_out = Command::new("/usr/bin/xcrun")
        .args(["--sdk", sdk_name, "--show-sdk-path"])
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output();
    let Ok(sdk_out) = sdk_out else {
        skip_swiftc_if_allowed("failed to invoke xcrun --show-sdk-path");
        return;
    };
    if !sdk_out.status.success() {
        skip_swiftc_if_allowed("xcrun --show-sdk-path failed");
        return;
    }
    let sdk_path = String::from_utf8_lossy(&sdk_out.stdout).trim().to_string();
    if sdk_path.is_empty() {
        skip_swiftc_if_allowed("empty SDK path");
        return;
    }
    let plugin_platform = if sdk_name == "iphonesimulator" {
        "iPhoneOS.platform"
    } else {
        "MacOSX.platform"
    };
    let plugin_path = Command::new("/usr/bin/xcrun")
        .args(["--find", "swiftc"])
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .and_then(|swiftc| {
            std::path::Path::new(&swiftc)
                .ancestors()
                .nth(5)
                .map(|developer| {
                    developer.join(format!(
                        "Platforms/{plugin_platform}/Developer/usr/lib/swift/host/plugins"
                    ))
                })
        })
        .filter(|path| path.is_dir());

    let tmp_dir: PathBuf = std::env::temp_dir().join(format!(
        "refinel_swiftui_typecheck_{}_{}_{}",
        sdk_name,
        label,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir for swiftc typecheck");
    let module_cache = tmp_dir.join("clang-module-cache");
    std::fs::create_dir_all(&module_cache).expect("create temp module cache dir");

    let mut swift_paths = Vec::new();
    for (name, content) in files {
        if name.ends_with(".swift") {
            let p = tmp_dir.join(name);
            std::fs::write(&p, content).expect("write generated swift file");
            swift_paths.push(p);
        }
    }

    let mut command = Command::new("/usr/bin/swiftc");
    command
        .arg("-typecheck")
        .arg("-parse-as-library")
        .arg("-swift-version")
        .arg("6")
        .arg("-warnings-as-errors")
        .arg("-module-cache-path")
        .arg(&module_cache)
        .arg("-sdk")
        .arg(&sdk_path);
    if let Some(triple) = target_triple {
        command.arg("-target").arg(triple);
    }
    if let Some(path) = &plugin_path {
        command.arg("-plugin-path").arg(path);
    } else if let Some(plugin_dir) = std::path::Path::new(&sdk_path)
        .parent()
        .and_then(std::path::Path::parent)
        .map(|developer| developer.join("usr/lib/swift/host/plugins"))
        && plugin_dir.is_dir()
    {
        command.arg("-plugin-path").arg(plugin_dir);
    }
    let output = command
        .args(&swift_paths)
        .env("CLANG_MODULE_CACHE_PATH", &module_cache)
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output()
        .expect("failed to invoke /usr/bin/swiftc");

    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert!(
        output.status.success(),
        "swiftc -typecheck ({sdk_name}) failed for {label}:\nSTDOUT:\n{}\nSTDERR:\n{}\n--- GENERATED FILES ---\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        files
            .iter()
            .map(|(k, v)| format!("=== {k} ===\n{v}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn swiftc_typecheck_bundle(files: &std::collections::BTreeMap<String, String>, label: &str) {
    swiftc_typecheck_bundle_for_sdk(files, label, "macosx", None);
}

fn swiftc_typecheck_bundle_ios(files: &std::collections::BTreeMap<String, String>, label: &str) {
    swiftc_typecheck_bundle_for_sdk(
        files,
        label,
        "iphonesimulator",
        Some("arm64-apple-ios17.0-simulator"),
    );
}

#[test]
fn compile_swiftui_tasks_example_generates_logic_and_passes_swiftc_typecheck() {
    let app = parse_app(TASKS_EXAMPLE_RFL).expect("examples/tasks.rfl should parse");
    let bundle = compile_swiftui(&app).expect("compile_swiftui should succeed for tasks.rfl");

    assert_eq!(bundle.target, "swiftui");
    assert_eq!(bundle.permissions, vec!["clipboard/copy".to_string()]);
    assert!(bundle.files.contains_key("RefinelTokens.swift"));
    assert!(bundle.files.contains_key("RefinelCapabilities.swift"));
    assert!(bundle.files.contains_key("RefinelLogic.swift"));
    assert!(bundle.files.contains_key("HomeView.swift"));
    assert!(bundle.files.contains_key("TasksApp.swift"));

    for (name, content) in &bundle.files {
        assert!(
            !content.contains("RefinelDevKit"),
            "generated {name} must not depend on RefinelDevKit"
        );
    }

    let logic = &bundle.files["RefinelLogic.swift"];
    assert!(logic.contains("public enum RefinelResult<T: Equatable, E: Equatable>: Equatable"));
    assert!(logic.contains("public struct RefinelKeyedItem<K: Hashable, V>: Identifiable"));
    assert!(logic.contains("public static func keyedItems<T, K: Hashable>("));
    assert!(logic.contains("public static func indexedItems<T>("));
    assert!(logic.contains("public struct Task: Equatable"));
    assert!(logic.contains("public enum Filter: Equatable"));
    assert!(logic.contains("public enum ValidationError: Equatable"));
    assert!(logic.contains("case tooLong(Int)"));
    assert!(logic.contains("public enum RefinelLogic"));
    assert!(logic.contains("public static func validateTitle("));
    assert!(logic.contains("public static func addTask("));
    assert!(logic.contains("public static func toggleTask("));
    assert!(logic.contains("public static func filterTasks("));
    assert!(logic.contains("public static func sortTasks("));
    assert!(logic.contains("RefinelRuntime.sortByDesc("));

    let home = &bundle.files["HomeView.swift"];
    assert!(home.contains("@State private var tasks: [Task]"));
    assert!(home.contains("@State private var activeFilter: Filter = Filter.all"));
    assert!(home.contains("private static func formatSummary("));
    assert!(home.contains("private static func formatError("));
    assert!(home.contains("private static func formatTaskLines("));
    assert!(home.contains("RefinelLogic.validateTitle("));
    assert!(home.contains("ForEach(RefinelRuntime.keyedItems("));
    assert!(home.contains("toggleItem(task.id)"));
    assert!(home.contains("_Concurrency.Task {"));
    assert!(home.contains("await RefinelClipboard.copy("));

    swiftc_typecheck_bundle(&bundle.files, "tasks");
}

#[test]
fn compile_swiftui_for_loops_cover_keyed_indexed_if_nested_and_typecheck() {
    let source = r##"
(app BoardApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (space :sm 8)
    (space :md 16)
    (radius :md 8))

  (record Card
    (id :int)
    (title :string)
    (done :bool))

  (record Group
    (name :string)
    (members (list :string)))

  (fn flip-card [cards (list Card) target-id :int] (list Card)
    (map cards
         (fn [c]
           (if (= (. c id) target-id)
             (with c :done (not (. c done)))
             c))))

  (screen Board
    (state cards (list Card)
      [(Card :id 10 :title "Wire list" :done false)
       (Card :id 20 :title "Typecheck" :done true)])
    (state tags (list :string) ["alpha" "beta"])
    (state groups (list Group)
      [(Group :name "Core" :members ["A" "B"])
       (Group :name "UI" :members ["C"])])

    (action toggle-card [target-id :int]
      (set! cards (flip-card cards target-id)))

    (view
      (vstack :id "root" :gap :space/md :padding :space/md :bg :color/bg
        (for :id "card_list" [card cards] :key (. card id)
          (hstack :id "card_row" :gap :space/sm :padding :space/sm :bg :color/surface :radius :radius/md
            (text :id "card_title" :value (. card title) :color :color/text)
            (if :id "card_state" (. card done)
              (text :id "done_lbl" :value "Done" :color :color/primary)
              (button :id "complete_btn" :label "Complete"
                      :bg :color/primary :color :color/on-accent :radius :radius/md
                      :on-tap (call toggle-card (. card id))))))
        (hstack :id "tag_bar" :gap :space/sm
          (for :id "tag_list" [tag tags]
            (text :id "tag_lbl" :value tag :color :color/text)))
        (vstack :id "group_col" :gap :space/sm
          (for :id "group_list" :key (. grp name) [grp groups]
            (vstack :id "group_box" :gap :space/sm :padding :space/sm :bg :color/surface
              (text :id "group_name" :value (. grp name) :weight :bold :color :color/text)
              (for :id "member_list" [member (. grp members)]
                (text :id "member_lbl" :value member :color :color/text)))))))))
"##;

    let app = parse_app(source).expect("for-loop app should parse");
    let bundle = compile_swiftui(&app).expect("compile_swiftui should succeed for for-loop app");

    let logic = &bundle.files["RefinelLogic.swift"];
    assert!(logic.contains("public struct RefinelKeyedItem<K: Hashable, V>: Identifiable"));
    assert!(logic.contains("public static func keyedItems<T, K: Hashable>("));
    assert!(logic.contains("public static func indexedItems<T>("));

    let board = &bundle.files["BoardView.swift"];
    assert!(board.contains(
        "ForEach(RefinelRuntime.keyedItems(cards, { (card: Card) in card.id })) { __entry0 in"
    ));
    assert!(board.contains("let card = __entry0.value"));
    assert!(board.contains("if card.done {"));
    assert!(board.contains("toggleCard(card.id)"));
    assert!(board.contains("ForEach(RefinelRuntime.indexedItems(tags)) { __entry1 in"));
    assert!(board.contains(
        "ForEach(RefinelRuntime.keyedItems(groups, { (grp: Group) in grp.name })) { __entry2 in"
    ));
    assert!(board.contains("ForEach(RefinelRuntime.indexedItems(grp.members)) { __entry3 in"));
    assert!(board.contains(".id(\"member_lbl#\\(__entry2.id)#\\(__entry3.id)\")"));

    swiftc_typecheck_bundle(&bundle.files, "for_loops");
}

#[test]
fn icon_only_buttons_and_texts_omit_empty_label_and_spacing() {
    let source = r##"
(app IconCenterApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :fg :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (state dyn_label :string "")
    (state dyn_text :string "")
    (action noop [] (set! dyn_label ""))
    (view
      (vstack :id "root" :bg :color/bg
        (button :id "check_btn" :label "" :icon :icon/check :width 32 :height 32 :bg :color/accent :color :color/fg :on-tap (call noop))
        (button :id "dyn_btn" :label dyn_label :icon :icon/star :bg :color/accent :color :color/fg :on-tap (call noop))
        (button :id "add_btn" :label "Add" :icon :icon/plus :bg :color/accent :color :color/fg :on-tap (call noop))
        (text :id "icon_only_txt" :value "" :icon :icon/trash :color :color/accent)
        (text :id "dyn_icon_txt" :value dyn_text :icon :icon/search :color :color/accent)))))
"##;

    let app = parse_app(source).expect("icon center app parses");
    let bundle = compile_swiftui(&app).expect("compile_swiftui succeeds");
    let home = &bundle.files["HomeView.swift"];

    assert!(
        !home.contains("Text(\"\")"),
        "empty static labels/values must not emit Text(\"\") alongside icons"
    );
    assert!(home.contains("if !__refinelLabel.isEmpty {"));
    assert!(home.contains("if !__refinelText.isEmpty {"));
    assert!(home.contains("Text(\"Add\")"));
    assert!(home.contains("Image(systemName: \"checkmark\")"));
    assert!(home.contains("Image(systemName: \"trash\")"));

    swiftc_typecheck_bundle(&bundle.files, "icon_only_centering");
}

#[test]
fn root_node_ignores_explicit_width_and_height_and_fills_viewport() {
    let source = r##"
(app RootFullViewportApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#000000")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#FFFFFF"))
  (screen Home
    (view
      (vstack :id "home" :bg :color/bg :width 420 :height 800
        (box :id "card" :bg :color/surface :width 388 :height 120
          (text :id "title" :value "Hello" :color :color/text))))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_swiftui(&app).expect("compile_swiftui succeeds");
    let home = &bundle.files["HomeView.swift"];

    assert!(
        home.contains(".frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)")
    );
    assert!(!home.contains(".frame(width: 420"));
    assert!(!home.contains("height: 800"));
    assert!(home.contains(".frame(width: 388, height: 120, alignment: .topLeading)"));

    swiftc_typecheck_bundle(&bundle.files, "root_full_viewport");
}

#[test]
fn compile_swiftui_maps_fill_to_infinite_frame_axes() {
    let source = r##"
(app FillApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#000000")
    (color :surface :light "#F1F5F9" :dark "#1E293B"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg
        (box :id "width_fill" :bg :color/surface :width :fill)
        (box :id "height_fill" :bg :color/surface :height :fill)
        (box :id "both_fill" :bg :color/surface :width :fill :height :fill)
        (box :id "mixed" :bg :color/surface :width 120 :height :fill)
        (box :id "mixed_other" :bg :color/surface :width :fill :height 80)))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_swiftui(&app).expect("compile_swiftui succeeds");
    let home = &bundle.files["HomeView.swift"];

    assert!(home.contains(".frame(maxWidth: .infinity, alignment: .topLeading)"));
    assert!(home.contains(".frame(maxHeight: .infinity, alignment: .topLeading)"));
    assert!(
        home.contains(".frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)")
    );
    assert!(home.contains(
        ".frame(minWidth: 120, maxWidth: 120, maxHeight: .infinity, alignment: .topLeading)"
    ));
    assert!(home.contains(
        ".frame(maxWidth: .infinity, minHeight: 80, maxHeight: 80, alignment: .topLeading)"
    ));
    assert!(!home.contains("width: :fill"));
    assert!(!home.contains("height: :fill"));

    swiftc_typecheck_bundle(&bundle.files, "fill_frames");
}

#[test]
fn compile_swiftui_maps_stack_main_and_cross_axis_alignment() {
    let source = r##"
(app AlignApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#000000")
    (color :surface :light "#F1F5F9" :dark "#1E293B"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg :height :fill :align :bottom-trailing
        (hstack :id "header" :width :fill :align :leading
          (text :id "logo" :value "Brand"))
        (hstack :id "banner" :width :fill :height 48 :align :trailing
          (text :id "banner_text" :value "Banner"))
        (vstack :id "panel" :width 200 :height 120 :align :bottom)
        (box :id "card" :width 120 :height 80 :align :leading)))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_swiftui(&app).expect("compile_swiftui succeeds");
    let home = &bundle.files["HomeView.swift"];

    assert!(home.contains("VStack(alignment: .trailing, spacing: 0)"));
    assert!(
        home.contains(
            ".frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)"
        )
    );
    assert!(home.contains("HStack(alignment: .center, spacing: 0)"));
    assert!(home.contains(".frame(maxWidth: .infinity, alignment: .leading)"));
    assert!(home.contains(
        ".frame(maxWidth: .infinity, minHeight: 48, maxHeight: 48, alignment: .trailing)"
    ));
    assert!(home.contains(".frame(width: 200, height: 120, alignment: .bottom)"));
    assert!(home.contains(".frame(width: 120, height: 80, alignment: .leading)"));

    swiftc_typecheck_bundle(&bundle.files, "stack_alignment");
}

#[test]
fn compile_swiftui_maps_text_wrap_modes() {
    let source = r##"
(app WrapApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :ink :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg :width 200 :gap 8
        (text :id "wrapped" :value "Wrap this long label across lines" :width 120 :wrap :wrap)
        (text :id "single" :value "Do not wrap this long label" :width 120 :wrap :nowrap)
        (text :id "clamped" :value "Truncate this long label" :width 120 :wrap :ellipsis)
        (text :id "legacy" :value "Bool alias" :width 120 :wrap false)))))
"##;
    let app = parse_app(source).unwrap();
    let bundle = compile_swiftui(&app).expect("compile_swiftui should succeed");
    let home = &bundle.files["HomeView.swift"];

    let block_for = |id: &str, needle: &str| {
        let idx = home
            .find(&format!(".id(\"{id}\")"))
            .unwrap_or_else(|| panic!("missing id {id}"));
        let before = &home[..idx];
        let start = before
            .rfind(needle)
            .unwrap_or_else(|| panic!("missing text needle {needle}"));
        &home[start..idx]
    };

    let single = block_for("single", "Text(\"Do not wrap this long label\")");
    assert!(single.contains(".lineLimit(1)"));
    assert!(single.contains(".fixedSize(horizontal: true, vertical: false)"));

    let clamped = block_for("clamped", "Text(\"Truncate this long label\")");
    assert!(clamped.contains(".lineLimit(1)"));
    assert!(clamped.contains(".truncationMode(.tail)"));
    assert!(!clamped.contains(".fixedSize("));

    let wrapped = block_for("wrapped", "Text(\"Wrap this long label across lines\")");
    assert!(!wrapped.contains(".lineLimit(1)"));
    assert!(!wrapped.contains(".fixedSize("));

    let legacy = block_for("legacy", "Text(\"Bool alias\")");
    assert!(legacy.contains(".lineLimit(1)"));
    assert!(legacy.contains(".fixedSize(horizontal: true, vertical: false)"));

    swiftc_typecheck_bundle(&bundle.files, "text_wrap");
}

#[test]
fn text_field_on_submit_emits_swiftui_on_submit_modifier() {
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
    let bundle = compile_swiftui(&app).expect("compile_swiftui succeeds");
    let home = &bundle.files["HomeView.swift"];

    assert!(
        home.contains(".onSubmit {\n                        submitTask()\n                    }")
            || home.contains(".onSubmit {")
    );
    assert!(home.contains("submitTask()"));
    assert!(home.contains("await copyRow(row.id)"));

    swiftc_typecheck_bundle(&bundle.files, "text_field_on_submit");
}

#[test]
fn compile_swiftui_supports_http_capabilities() {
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
    (state header-count :int 0)
    (state payload :string "")
    (action load []
      (match (http/get "https://example.com/data")
        (case (ok response)
          (do (set! status (. response status))
              (set! header-count (len (. response headers)))
              (set! payload (. response body))))
        (case (err error)
          (set! payload (error-message error)))))
    (action save []
      (match (http/post "https://example.com/data" payload)
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! payload (error-message error)))))
    (action load-with-headers []
      (match (http/get "https://example.com/auth"
               [(HttpHeader :name "Accept" :value "application/json")])
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! payload (error-message error)))))
    (action save-with-headers []
      (match (http/post "https://example.com/auth" payload
               [(HttpHeader :name "Authorization" :value "Bearer token")])
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! payload (error-message error)))))
    (action save-json []
      (match (http/post-json "https://example.com/data" "{\"done\":true}"
               [(HttpHeader :name "Authorization" :value "Bearer token")])
        (case (ok response)
          (set! status (. response status)))
        (case (err error)
          (set! payload (error-message error)))))
    (view
      (vstack :id "root"
        (text :id "status" :value (str status))
        (button :id "load_btn" :label "Load" :on-tap (call load))
        (button :id "save_btn" :label "Save" :on-tap (call save))))))
"##;
    let app = parse_app(source).expect("parse http app");
    let bundle = compile_swiftui(&app).expect("compile http app for swiftui");
    assert_eq!(
        bundle.permissions,
        vec![
            "http/get".to_string(),
            "http/post".to_string(),
            "http/post-json".to_string()
        ]
    );
    let caps = &bundle.files["RefinelCapabilities.swift"];
    assert!(caps.contains("public enum RefinelHttp"));
    assert!(caps.contains("URLSession.shared.data(for: request)"));
    assert!(
        caps.contains(
            "public static func get(_ urlText: String, headers: [HttpHeader] = []) async"
        )
    );
    assert!(caps.contains("public static func post(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async"));
    assert!(caps.contains("public static func postJson(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async"));
    assert!(caps.contains(
        "private static func applyHeaders(_ headers: [HttpHeader], to request: inout URLRequest)"
    ));
    assert!(caps.contains("request.httpMethod = \"POST\""));
    assert!(caps.contains(
        "request.setValue(\"text/plain; charset=utf-8\", forHTTPHeaderField: \"Content-Type\")"
    ));
    assert!(
        caps.contains(
            "request.setValue(\"application/json\", forHTTPHeaderField: \"Content-Type\")"
        )
    );

    let logic = &bundle.files["RefinelLogic.swift"];
    assert!(logic.contains("public struct HttpResponse: Equatable"));
    assert!(logic.contains("public struct HttpHeader: Equatable"));
    assert!(logic.contains("public enum HttpError: Equatable"));
    assert!(logic.contains("case invalidUrl"));
    assert!(logic.contains("case requestFailed(String)"));

    let home = &bundle.files["HomeView.swift"];
    assert!(home.contains("private func load() async {"));
    assert!(home.contains("await RefinelHttp.get(\"https://example.com/data\")"));
    assert!(home.contains("await RefinelHttp.post(\"https://example.com/data\", payload)"));
    assert!(
        home.contains("await RefinelHttp.get(\"https://example.com/auth\", headers: [HttpHeader(")
    );
    assert!(home.contains(
        "await RefinelHttp.post(\"https://example.com/auth\", payload, headers: [HttpHeader("
    ));
    assert!(home.contains("await RefinelHttp.postJson(\"https://example.com/data\", \"{\\\"done\\\":true}\", headers: [HttpHeader("));
    assert!(home.contains("response.status"));
    assert!(home.contains("response.body"));

    swiftc_typecheck_bundle(&bundle.files, "http_capabilities");
}

#[test]
fn compile_swiftui_animations_emit_unified_keyframes_and_typecheck() {
    let source = r##"
(app MotionSample
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (space :sm 8)
    (space :md 16)
    (radius :md 8))
  (screen Home
    (state show :bool true)
    (state items (list :string) ["Alpha" "Beta"])
    (view
      (vstack :id "root" :gap :space/sm :bg :color/bg
        (text :id "title" :value "Hello" :color :color/text
              :animate :fade-in :duration 350 :delay 50 :easing :ease-out :loop :once)
        (button :id "cta" :label "Go" :bg :color/primary
                :animate :pulse :duration 1200 :loop :infinite)
        (box :id "card" :bg :color/surface :radius :radius/md
             :animate :custom :duration 600 :delay 80 :easing "0.2 0.9 0.1 1" :loop :alternate
             :keyframes "0% opacity=0 y=18; 60% opacity=100 y=-4; 100% opacity=100 y=0")
        (text :id "slide" :value "Up" :color :color/text
              :animate :slide-up :easing :ease-in)
        (text :id "floaty" :value "Float" :color :color/text
              :animate :float :duration 900 :easing :spring)
        (text :id "ease_io" :value "Ease" :color :color/text
              :animate :fade-in :duration 300 :easing :ease-in-out)
        (for :id "item_list" [item items]
          (text :id "item_label" :value item :color :color/text
                :animate :custom :keyframes "0% opacity=0 x=-12; 100% opacity=100 x=0" :easing :linear))
        (if :id "notice" show
          (box :id "notice_box" :height 8 :bg :color/surface :animate :bounce)
          (box :id "notice_empty" :height 0))))))
"##;
    let app = parse_app(source).expect("motion app should parse");
    let bundle = compile_swiftui(&app).expect("compile_swiftui should succeed for motion app");

    let runtime = &bundle.files["RefinelIcons.swift"];
    assert!(runtime.contains("public struct RefinelKeyframe: Equatable, Sendable"));
    assert!(runtime.contains("public struct RefinelCubicBezier: Equatable, Sendable"));
    assert!(runtime.contains("public struct RefinelAnimationSpec: Equatable, Sendable"));
    assert!(runtime.contains("public enum RefinelAnimationLoop: Equatable, Sendable"));
    assert!(runtime.contains("public struct RefinelAnimationModifier: ViewModifier"));
    assert!(runtime.contains("private struct RefinelAnimationDriver: ViewModifier, Animatable"));
    assert!(runtime.contains("nonisolated var animatableData: Double"));
    assert!(runtime.contains("base.repeatForever(autoreverses: false)"));
    assert!(runtime.contains("base.repeatForever(autoreverses: true)"));
    assert!(runtime.contains("return delay > 0 ? looping.delay(delay) : looping"));
    assert!(runtime.contains(".scaleEffect(frame.scale)"));
    assert!(runtime.contains(".rotationEffect(.degrees(frame.rotation))"));
    assert!(runtime.contains(".opacity(frame.opacity)"));
    assert!(runtime.contains(".offset(x: frame.x, y: frame.y)"));
    assert!(runtime.contains("private func solveU(_ targetX: Double) -> Double"));
    assert!(!runtime.contains("scaleValue"));
    assert!(!runtime.contains("easingName"));
    assert!(!runtime.contains("\"pulse\""));
    assert!(!runtime.contains("\"bounce\""));

    let home = &bundle.files["HomeView.swift"];
    assert_eq!(
        home.matches(".modifier(RefinelAnimationModifier(").count(),
        8,
        "every animated node must emit one unified keyframe modifier\n{home}"
    );
    let expected_after_id = [
        (
            ".id(\"title\")",
            ".modifier(RefinelAnimationModifier(keyframes: [RefinelKeyframe(atPercent: 0, opacity: 0, x: 0, y: 0), RefinelKeyframe(atPercent: 100, opacity: 1, x: 0, y: 0)], duration: 0.35, delay: 0.05, curve: RefinelCubicBezier(x1: 0.33, y1: 1, x2: 0.68, y2: 1), loop: .once))",
        ),
        (
            ".id(\"cta\")",
            ".modifier(RefinelAnimationModifier(keyframes: [RefinelKeyframe(atPercent: 0, opacity: 1, x: 0, y: 0), RefinelKeyframe(atPercent: 50, opacity: 0.55, x: 0, y: 0), RefinelKeyframe(atPercent: 100, opacity: 1, x: 0, y: 0)], duration: 1.2, delay: 0, curve: RefinelCubicBezier(x1: 0.33, y1: 1, x2: 0.68, y2: 1), loop: .infinite))",
        ),
        (
            ".id(\"card\")",
            ".modifier(RefinelAnimationModifier(keyframes: [RefinelKeyframe(atPercent: 0, opacity: 0, x: 0, y: 18), RefinelKeyframe(atPercent: 60, opacity: 1, x: 0, y: -4), RefinelKeyframe(atPercent: 100, opacity: 1, x: 0, y: 0)], duration: 0.6, delay: 0.08, curve: RefinelCubicBezier(x1: 0.2, y1: 0.9, x2: 0.1, y2: 1), loop: .alternate))",
        ),
        (
            ".id(\"slide\")",
            ".modifier(RefinelAnimationModifier(keyframes: [RefinelKeyframe(atPercent: 0, opacity: 0, x: 0, y: 18), RefinelKeyframe(atPercent: 100, opacity: 1, x: 0, y: 0)], duration: 0.34, delay: 0, curve: RefinelCubicBezier(x1: 0.64, y1: 0, x2: 0.78, y2: 0), loop: .once))",
        ),
        (
            ".id(\"floaty\")",
            ".modifier(RefinelAnimationModifier(keyframes: [RefinelKeyframe(atPercent: 0, opacity: 1, x: 0, y: 0), RefinelKeyframe(atPercent: 50, opacity: 1, x: 0, y: -6), RefinelKeyframe(atPercent: 100, opacity: 1, x: 0, y: 0)], duration: 0.9, delay: 0, curve: RefinelCubicBezier(x1: 0.34, y1: 1.56, x2: 0.64, y2: 1), loop: .infinite))",
        ),
        (
            ".id(\"ease_io\")",
            ".modifier(RefinelAnimationModifier(keyframes: [RefinelKeyframe(atPercent: 0, opacity: 0, x: 0, y: 0), RefinelKeyframe(atPercent: 100, opacity: 1, x: 0, y: 0)], duration: 0.3, delay: 0, curve: RefinelCubicBezier(x1: 0.65, y1: 0, x2: 0.35, y2: 1), loop: .once))",
        ),
        (
            ".id(\"item_label#\\(__entry0.id)\")",
            ".modifier(RefinelAnimationModifier(keyframes: [RefinelKeyframe(atPercent: 0, opacity: 0, x: -12, y: 0), RefinelKeyframe(atPercent: 100, opacity: 1, x: 0, y: 0)], duration: 0.34, delay: 0, curve: RefinelCubicBezier(x1: 0, y1: 0, x2: 1, y2: 1), loop: .once))",
        ),
        (
            ".id(\"notice_box\")",
            ".modifier(RefinelAnimationModifier(keyframes: [RefinelKeyframe(atPercent: 0, opacity: 1, x: 0, y: 0), RefinelKeyframe(atPercent: 50, opacity: 0.88, x: 0, y: -10), RefinelKeyframe(atPercent: 100, opacity: 1, x: 0, y: 0)], duration: 1.4, delay: 0, curve: RefinelCubicBezier(x1: 0.33, y1: 1, x2: 0.68, y2: 1), loop: .infinite))",
        ),
    ];
    let lines: Vec<&str> = home.lines().collect();
    for (id_marker, expected_modifier) in expected_after_id {
        let idx = lines
            .iter()
            .position(|line| line.contains(id_marker))
            .unwrap_or_else(|| panic!("missing id marker {id_marker}\n{home}"));
        let next = lines.get(idx + 1).unwrap_or(&"");
        assert_eq!(
            next.trim_start(),
            expected_modifier,
            "unexpected animation modifier after {id_marker}"
        );
    }
    assert!(!home.contains("scaleEffect"));
    assert!(!home.contains("preset:"));
    assert_eq!(home.matches("loop: .alternate").count(), 1);
    assert_eq!(home.matches("loop: .infinite").count(), 3);
    assert_eq!(home.matches("loop: .once").count(), 4);

    swiftc_typecheck_bundle(&bundle.files, "animations");
}

#[test]
fn named_styles_apply_to_swiftui_views() {
    let src = r##"(app StyleSwift
  (styles
    (style :subtitle :font "Georgia" :size 12 :weight :bold))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "s1" :value "A" :style :style/subtitle)
        (text :id "s2" :value "B" :style :style/subtitle :size 18)))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_swiftui(&app).expect("compile");
    let swift = &bundle.files["HomeView.swift"];
    assert!(swift.contains("Font.custom(\"Georgia\", size: 12)"));
    assert!(swift.contains("Font.custom(\"Georgia\", size: 18)"));
}

#[test]
fn compiles_borders_and_border_colors() {
    let app = parse_app(BORDER_RFL).expect("parse");
    let bundle = compile_swiftui(&app).expect("compile");
    let home = &bundle.files["HomeView.swift"];
    assert!(home.contains(
        ".overlay(RoundedRectangle(cornerRadius: 0, style: .continuous).strokeBorder(RefinelTokens.colorStroke, lineWidth: 1))"
    ));
    assert!(home.contains(
        ".overlay(RoundedRectangle(cornerRadius: RefinelTokens.radiusMd, style: .continuous).strokeBorder(RefinelTokens.colorStroke, lineWidth: RefinelTokens.spaceThin))"
    ));
    assert!(home.contains(
        ".overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(RefinelTokens.hexColor(\"#FF0000\"), lineWidth: 2))"
    ));
    assert!(home.contains(
        ".overlay(RoundedRectangle(cornerRadius: 0, style: .continuous).strokeBorder(.primary, lineWidth: 1))"
    ));
    assert!(home.contains(
        ".overlay(RoundedRectangle(cornerRadius: 0, style: .continuous).strokeBorder(RefinelTokens.hexColor(\"#00FF00\"), lineWidth: 1))"
    ));
}

#[test]
fn compile_swiftui_actions_replay_animation_modifiers_and_typecheck() {
    let source = r##"
(app AnimateActionSwift
  (screen Home
    (state count :int 0)
    (action bump []
      (do
        (set! count (+ count 1))
        (animate "card")))
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse)
        (button :id "cta" :label (str "Go " count) :animate :fade-in
                :on-tap (call bump))))))
"##;
    let app = parse_app(source).expect("parse animate action app");
    let bundle = compile_swiftui(&app).expect("compile swiftui animate action app");

    let runtime = &bundle.files["RefinelIcons.swift"];
    assert!(runtime.contains("let replayToken: Int"));
    assert!(runtime.contains("replayToken: Int = 0"));
    assert!(runtime.contains(".onChange(of: replayToken)"));
    assert!(runtime.contains("private func replay()"));
    assert!(runtime.contains("import Foundation"));

    let home = &bundle.files["HomeView.swift"];
    assert!(home.contains("@State private var __refinelMotionReplay: [String: Int] = [:]"));
    assert!(home.contains("__refinelMotionReplay[\"card\", default: 0] += 1"));
    assert!(
        home.contains(
            "loop: .infinite, replayToken: __refinelMotionReplay[\"card\", default: 0]))"
        )
    );
    assert!(
        home.contains("loop: .once, replayToken: __refinelMotionReplay[\"cta\", default: 0]))")
    );
    swiftc_typecheck_bundle(&bundle.files, "animate_actions");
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
fn compiles_shadow_strength_to_swiftui_shadow_modifier() {
    let app = parse_app(SHADOW_RFL).unwrap();
    let bundle = compile_swiftui(&app).expect("compile swiftui with shadow");
    let home = &bundle.files["HomeView.swift"];
    assert!(
        home.contains(".shadow(color: Color.black.opacity(0.35), radius: 12, x: 0, y: 4)"),
        "swiftui missing static shadow:\n{home}"
    );
    assert!(
        home.contains(".shadow(color: Color.black.opacity(Swift.min(Swift.max(Double(RefinelRuntime.intAdd(depth, 10)) / 100.0, 0.0), 1.0)), radius: 12, x: 0, y: 4)"),
        "swiftui missing dynamic shadow:\n{home}"
    );
    assert!(
        !home.contains("Color.black.opacity(0), radius: 12"),
        "zero shadow should be omitted"
    );
}

#[test]
fn compile_swiftui_declarative_animation_triggers_and_typecheck() {
    let source = r##"
(app SwiftTriggerApp
  (screen Home
    (state memo :string "")
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/press_btn)
        (text :id "result" :value "Done" :animate :fade-in :animate-on :submit/memo_input)
        (button :id "press_btn" :label "Press")
        (text-field :id "memo_input" :placeholder "Memo" :bind memo)))))
"##;
    let app = parse_app(source).expect("parse swift trigger app");
    let bundle = compile_swiftui(&app).expect("compile swift trigger app");

    let runtime = &bundle.files["RefinelIcons.swift"];
    assert!(runtime.contains("let playOnAppear: Bool"));
    assert!(runtime.contains("playOnAppear: Bool = true"));
    assert!(runtime.contains("_appeared = State(initialValue: !playOnAppear)"));
    assert!(runtime.contains("else if replayToken > 0"));

    let home = &bundle.files["HomeView.swift"];
    assert!(
        home.contains("loop: .infinite, replayToken: __refinelMotionReplay[\"card\", default: 0], playOnAppear: false"),
        "triggered node should start idle:\n{home}"
    );
    assert!(
        home.contains("loop: .once, replayToken: __refinelMotionReplay[\"result\", default: 0], playOnAppear: false"),
        "triggered text should start idle:\n{home}"
    );
    assert!(home.contains("__refinelMotionReplay[\"card\", default: 0] += 1"));
    assert!(home.contains("__refinelMotionReplay[\"result\", default: 0] += 1"));
    assert!(
        home.contains(".onSubmit {"),
        "trigger-only text field should wire onSubmit:\n{home}"
    );

    swiftc_typecheck_bundle(&bundle.files, "animate_triggers");
}

#[test]
fn compiles_component_states_on_same_button_in_swiftui() {
    let source = r##"
(app StateToggleSwift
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
    let app = parse_app(source).expect("parse swift component state app");
    let bundle = compile_swiftui(&app).expect("compile swift component state app");
    let home = &bundle.files["HomeView.swift"];
    assert!(home.contains("if active {"));
    assert!(home.contains("\"On\""));
    assert!(home.contains("\"Off\""));
    swiftc_typecheck_bundle(&bundle.files, "component_states");
}

#[test]
fn compile_swiftui_emits_percent_size_modifier_and_helper() {
    let source = r##"
(app PercentSwiftApp
  (screen Home
    (view
      (vstack :id "root"
        (box :id "half" :width 50% :height 25%)
        (box :id "fixed_mixed" :width 120 :height 40%)))))
"##;
    let app = parse_app(source).expect("parse percent app");
    let bundle = compile_swiftui(&app).expect("compile_swiftui succeeds");
    let home = &bundle.files["HomeView.swift"];
    assert!(
        home.contains(
            ".refinelPercentSize(widthPercent: 50, heightPercent: 25, alignment: .topLeading)"
        ),
        "percent helper call missing:\n{home}"
    );
    assert!(
        home.contains(".frame(width: 120, alignment: .topLeading)")
            && home.contains(
                ".refinelPercentSize(widthPercent: nil, heightPercent: 40, alignment: .topLeading)"
            ),
        "mixed fixed/percent frame missing:\n{home}"
    );
    assert!(!home.contains("width: 50"));
    assert!(!home.contains("height: 25"));
    let layout = &bundle.files["RefinelLayout.swift"];
    assert!(layout.contains("struct RefinelPercentSizeModifier"));
    assert!(layout.contains("struct RefinelProvideParentSizeModifier"));
    swiftc_typecheck_bundle(&bundle.files, "percent_sizes");
}

#[test]
fn compile_swiftui_navigation_shared_state_and_typed_params_typecheck() {
    let source = include_str!("../../../examples/notes.rfl");
    let app = parse_app(source).expect("parse notes.rfl");
    let bundle = compile_swiftui(&app).expect("compile notes.rfl for swiftui");

    assert!(bundle.files.contains_key("RefinelAppStore.swift"));
    assert!(bundle.files.contains_key("HomeView.swift"));
    assert!(bundle.files.contains_key("DetailView.swift"));
    assert!(bundle.files.contains_key("SettingsView.swift"));
    assert!(bundle.files.contains_key("NotesApp.swift"));

    let store = &bundle.files["RefinelAppStore.swift"];
    assert!(store.contains("case detail(noteId: Int)"));
    assert!(store.contains("@Published public var notes: [Note]"));
    assert!(store.contains("public func navigate(_ route: RefinelRoute)"));
    assert!(store.contains("public func replace(_ route: RefinelRoute)"));
    assert!(store.contains("public func back()"));
    assert!(store.contains("public func goHome()"));
    assert!(store.contains("public func openSettings()"));

    let detail = &bundle.files["DetailView.swift"];
    assert!(detail.contains("public init(store: RefinelAppStore, noteId: Int)"));
    assert!(detail.contains("refinelStore.back()"));
    assert!(detail.contains("refinelStore.goHome()"));

    let settings = &bundle.files["SettingsView.swift"];
    assert!(settings.contains("$refinelStore.authorName"));
    assert!(settings.contains("refinelStore.goHome()"));

    swiftc_typecheck_bundle(&bundle.files, "notes_navigation_shared_state");
}

#[test]
fn compile_swiftui_supports_platform_standard_layout_primitives_and_typecheck() {
    let source = r##"
(app LayoutStdSwift
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))
  (screen Home
    (state visible :bool true)
    (state count :int 0)
    (action inc [] (set! count (+ count 1)))
    (view
      (vstack :id "root" :bg :color/bg :padding-x :space/md :padding-y :space/sm :gap :space/sm
        (hstack :id "bar" :width :fill :justify :space-between
          (text :id "title" :value "Header" :color :color/text)
          (spacer :id "sp")
          (button :id "rich_btn" :padding-x 12 :padding-y 8 :bg :color/surface :radius :radius/md :on-tap (call inc)
            (text :id "btn_child" :value (str count) :color :color/text)))
        (if :id "opt" visible
          (box :id "card" :width :fill :padding-x 14 :padding-y 10 :bg :color/surface :radius :radius/md :on-tap (call inc)
            (text :id "msg" :value "Tap me" :color :color/text)))
        (hstack :id "tags" :width :fill :gap :space/sm :wrap true
          (text :id "t1" :value "One" :color :color/text)
          (text :id "t2" :value "Two" :color :color/text))
        (vstack :id "scroller" :width :fill :height 140 :scroll :vertical :gap :space/sm
          (text :id "item1" :value "Row 1" :color :color/text))))))
"##;
    let app = parse_app(source).expect("parse");
    let bundle = compile_swiftui(&app).expect("compile_swiftui");
    let home = &bundle.files["HomeView.swift"];

    assert!(home.contains("Spacer(minLength: 0)"));
    assert!(home.contains("RefinelFlowLayout(spacing: RefinelTokens.spaceSm)"));
    assert!(home.contains("ScrollView(.vertical)"));
    assert!(home.contains(".onTapGesture {"));
    assert!(home.contains(".padding(.horizontal, 14)"));
    assert!(home.contains(".padding(.vertical, 10)"));
    assert!(!home.contains("} else {"));

    swiftc_typecheck_bundle(&bundle.files, "platform_standard_layout");
}

#[test]
fn compile_swiftui_visual_and_interaction_expression_and_typecheck() {
    let source = r##"
(app VisualSwiftShowcase
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :accent :light "#7C3AED" :dark "#A78BFA")
    (color :border :light "#CBD5E1" :dark "#334155")
    (space :md 16)
    (radius :lg 20))
  (screen Home
    (state query :string "")
    (view
      (vstack :id "root" :bg :color/bg :padding :space/md :gap 12
        (box :id "hero" :width :fill :padding 20 :radius 16
             :bg (linear-gradient 135 :color/primary (stop :color/accent 60%) "#EC4899")
          (vstack :id "glass" :padding 14 :backdrop-blur 16 :opacity 0.92 :radius-top :radius/lg
            (text :id "rotated_icon" :value "Star" :icon :icon/star :rotate 15 :scale 1.15 :color :color/text)
            (text :id "blurred_hint" :value "Soft" :blur 3 :opacity 60% :color :color/text)))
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
            :opacity 0.85)
          (text :id "hover_status" :color :color/text
                :value (if (hovered? "hover_card") "Hovered!" "Idle")))
        (text-field :id "search_input" :placeholder "Search..." :bind query
                    :bg :color/surface :color :color/text :radius 10
                    :border 1 :border-color :color/border
          (when :focused (focused?)
            :border 2
            :border-color :color/primary))))))
"##;
    let app = parse_app(source).expect("parse");
    let bundle = compile_swiftui(&app).expect("compile_swiftui");
    let home = &bundle.files["HomeView.swift"];

    assert!(
        home.contains("LinearGradient("),
        "missing LinearGradient:\n{home}"
    );
    assert!(
        home.contains(".regularMaterial") || home.contains(".thinMaterial"),
        "missing backdrop blur:\n{home}"
    );
    assert!(home.contains(".blur(radius: 3)"), "missing blur:\n{home}");
    assert!(
        home.contains(".rotationEffect(.degrees(15))"),
        "missing rotationEffect:\n{home}"
    );
    assert!(
        home.contains(".scaleEffect(1.15)"),
        "missing scaleEffect:\n{home}"
    );
    assert!(
        home.contains("AttributedString"),
        "missing rich text AttributedString:\n{home}"
    );
    assert!(
        home.contains(".tracking(CGFloat(0.8))"),
        "missing letter-spacing tracking:\n{home}"
    );
    assert!(
        home.contains(".lineLimit(Swift.max(1, Int(3)))"),
        "missing max-lines lineLimit:\n{home}"
    );
    assert!(
        home.contains("UnevenRoundedRectangle("),
        "missing per-corner UnevenRoundedRectangle:\n{home}"
    );
    assert!(
        home.contains("__refinelHovered"),
        "missing hover tracking:\n{home}"
    );
    assert!(
        home.contains("__refinelPressed"),
        "missing press tracking:\n{home}"
    );
    assert!(
        home.contains("__refinelFocused"),
        "missing focus tracking:\n{home}"
    );

    swiftc_typecheck_bundle(&bundle.files, "visual_and_interaction_expression");
}

#[test]
fn compile_swiftui_screen_lifecycle_hooks_single_and_multi_screen_typecheck() {
    let single_src = r##"
(app SingleLifecycleSwift
  (capabilities
    (use http/get))
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (state body-text :string "Loading...")
    (state cleaned :bool false)
    (action load []
      (match (http/get "https://api.example.com/items")
        (case (ok res) (set! body-text (. res body)))
        (case (err e) (set! body-text "Error"))))
    (action cleanup []
      (set! cleaned true))
    (on-appear (call load))
    (on-disappear (call cleanup))
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "status" :value body-text :color :color/text)))))
"##;
    let single_app = parse_app(single_src).expect("parse single");
    let single_bundle = compile_swiftui(&single_app).expect("compile single");
    let single_home = &single_bundle.files["HomeView.swift"];
    assert!(single_home.contains(".onAppear {"));
    assert!(single_home.contains("await load()"));
    assert!(single_home.contains(".onDisappear {"));
    assert!(single_home.contains("cleanup()"));
    assert!(!single_home.contains("isActive"));
    swiftc_typecheck_bundle(&single_bundle.files, "single_lifecycle_swift");

    let multi_src = r##"
(app MultiLifecycleSwift
  (capabilities
    (use http/get))
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (state log :string "")
  (action append-log [msg :string]
    (set! log (str log msg ";")))
  (screen Home
    (action open-detail [] (navigate Detail 7))
    (on-appear (call append-log "home-in"))
    (on-disappear (call append-log "home-out"))
    (view
      (vstack :id "home_root" :bg :color/bg
        (text :id "log_txt" :value log :color :color/text)
        (button :id "open_btn" :label "Detail" :on-tap (call open-detail)))))
  (screen Detail [item-id :int]
    (state detail-body :string "")
    (action fetch-detail [id :int]
      (match (http/get (str "https://api.example.com/items/" id))
        (case (ok res) (set! detail-body (. res body)))
        (case (err e) (set! detail-body "Failed"))))
    (action go-back [] (back))
    (on-appear (call fetch-detail item-id))
    (on-disappear (call append-log "detail-out"))
    (view
      (vstack :id "detail_root" :bg :color/bg
        (text :id "detail_txt" :value detail-body :color :color/text)
        (button :id "back_btn" :label "Back" :on-tap (call go-back))))))
"##;
    let multi_app = parse_app(multi_src).expect("parse multi");
    let multi_bundle = compile_swiftui(&multi_app).expect("compile multi");
    let app_file = &multi_bundle.files["MultiLifecycleSwift.swift"];
    assert!(app_file.contains("routeView(for: entry.route, isActive: isTop)"));
    assert!(app_file.contains("HomeView(store: store, isActive: isActive)"));
    assert!(app_file.contains("DetailView(store: store, itemId: itemId, isActive: isActive)"));

    let multi_home = &multi_bundle.files["HomeView.swift"];
    assert!(multi_home.contains("public init(store: RefinelAppStore, isActive: Bool = true)"));
    assert!(multi_home.contains(".onChange(of: isActive) { _, active in"));
    assert!(multi_home.contains("refinelStore.appendLog(\"home-in\")"));
    assert!(multi_home.contains("refinelStore.appendLog(\"home-out\")"));

    let multi_detail = &multi_bundle.files["DetailView.swift"];
    assert!(multi_detail.contains("await fetchDetail(itemId)"));
    assert!(multi_detail.contains("refinelStore.appendLog(\"detail-out\")"));

    swiftc_typecheck_bundle(&multi_bundle.files, "multi_lifecycle_swift");
}

#[test]
fn compile_swiftui_node_and_screen_on_change_hooks_typecheck() {
    let source = r##"
(app OnChangeSwift
  (capabilities
    (use http/get))
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (state query :string "")
    (state notes :string "")
    (state secret :string "")
    (state status :string "")
    (action fetch-results [q :string]
      (match (http/get (str "https://api.example.com/search?q=" q))
        (case (ok res) (set! status (. res body)))
        (case (err e) (set! status "err"))))
    (action mark-edited []
      (set! status "edited"))
    (on-change query (call fetch-results query))
    (view
      (vstack :id "root" :bg :color/bg
        (text-field :id "q" :bind query :on-change (call mark-edited))
        (text-area :id "notes" :bind notes :on-change (call mark-edited))
        (password-field :id "pw" :bind secret :on-change (call mark-edited))
        (text :id "status" :value status :color :color/text)))))
"##;
    let app = parse_app(source).expect("parse");
    let bundle = compile_swiftui(&app).expect("compile");
    let home = &bundle.files["HomeView.swift"];
    assert!(home.contains(".onChange(of: query) { _, _ in"));
    assert!(home.contains("await fetchResults(query)"));
    assert!(home.contains(".onChange(of: notes) { _, _ in"));
    assert!(home.contains(".onChange(of: secret) { _, _ in"));
    swiftc_typecheck_bundle(&bundle.files, "on_change_swift");
}

#[test]
fn compile_swiftui_grid_constraints_aspect_ratio_and_viewport_typecheck() {
    let source = r##"
(app ResponsiveSwiftApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :md 16)
    (radius :md 12))
  (screen Home
    (state items (list :string) ["One" "Two" "Three"])
    (state last-width :float 0.0)
    (action record [] (set! last-width viewport-width))
    (view
      (vstack :id "root" :bg :color/bg :padding :space/md :gap :space/md :align :top
        (hstack :id "shell" :width :fill :gap :space/md
          (if :id "sidebar_if" (>= viewport-width 768)
            (vstack :id "sidebar" :width 220 :min-width 180 :max-width 280 :bg :color/surface :padding :space/md :radius :radius/md
              (text :id "nav_title" :value "Sidebar" :color :color/text)))
          (vstack :id "main" :width :fill :max-width 720 :min-height 120 :max-height 90% :gap :space/md
            (image :id "hero" :src "hero.png" :width :fill :aspect-ratio "16:9" :radius :radius/md)
            (box :id "square" :width 120 :aspect-ratio 1 :bg :color/surface :radius :radius/md)
            (grid :id "cards"
                  :columns (if (< viewport-width 640) 1 2)
                  :gap :space/md
                  :column-gap 12
                  :row-gap 20
              (for :id "cards_loop" [item items] :key item
                (box :id "card" :width :fill :padding :space/md :bg :color/surface :radius :radius/md
                  (text :id "card_txt" :value item :color :color/text))))
            (button :id "rec_btn" :label (str last-width) :on-tap (call record))))))))
"##;

    let app = parse_app(source).expect("parse");
    let bundle = compile_swiftui(&app).expect("compile_swiftui");
    let home = &bundle.files["HomeView.swift"];

    assert!(home.contains("GeometryReader { refinelViewportProxy in"));
    assert!(home.contains("let refinelViewportWidth = Double(refinelViewportProxy.size.width)"));
    assert!(home.contains("LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12"));
    assert!(home.contains("maxWidth: 720"));
    assert!(home.contains("Swift.min((Swift.max(220, 180)), 280)"));
    assert!(home.contains(".refinelSizeConstraints(maxHeightPercent: 90"));
    assert!(home.contains(".aspectRatio(CGFloat("));

    swiftc_typecheck_bundle(&bundle.files, "responsive_grid_aspect_ratio");
    swiftc_typecheck_bundle_ios(&bundle.files, "responsive_grid_aspect_ratio");
}

#[test]
fn compile_swiftui_new_views_progress_segmented_stepper_link_typecheck_macos_and_ios() {
    let source = r##"
(app NewViewsSwiftApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (space :md 16)
    (radius :md 10))
  (state shared-qty :int 2)
  (screen Home
    (state done :float 35.0)
    (state total :float 100.0)
    (state tab :string "Day")
    (state temp :float 21.5)
    (state locked :bool false)
    (state link-url :string "https://example.com/docs")
    (state link-text :string "Docs")
    (state changes :int 0)
    (action on-changed [] (set! changes (+ changes 1)))
    (view
      (vstack :id "root" :bg :color/bg :padding :space/md :gap 12
        (progress :id "bar" :value done :max total :color :color/primary :width :fill :height 8)
        (progress :id "bar_default_max" :value 0.65 :color "#10B981")
        (segmented :id "seg" :bind tab :options ["Day" "Week" "Month"]
                   :accent :color/primary :disabled locked :on-change (call on-changed))
        (stepper :id "qty_step" :bind shared-qty :label "Qty" :min 0 :max 10 :step 1
                 :accent :color/primary :disabled locked :on-change (call on-changed))
        (stepper :id "temp_step" :bind temp :min 10.0 :max 35.0 :step 0.5
                 :color :color/text :on-change (call on-changed))
        (link :id "docs_link" :url link-url :label link-text :icon :icon/info
              :color :color/primary :underline true :italic true)
        (link :id "icon_only_link" :url "mailto:hello@example.com" :icon :icon/share :color :color/primary)
        (link :id "label_only_link" :url "https://example.com" :label "Visit" :weight :semibold :size 15)
        (text :id "status" :value (str changes) :color :color/text)))))
"##;

    let app = parse_app(source).expect("parse new views app");
    let bundle = compile_swiftui(&app).expect("compile new views app");
    let home = &bundle.files["HomeView.swift"];

    // Progress
    assert!(home.contains("ProgressView(value: Swift.min(Swift.max(Double(done), 0.0)"));
    assert!(home.contains(".progressViewStyle(.linear)"));
    assert!(home.contains(".tint(RefinelTokens.colorPrimary)"));
    // Segmented
    assert!(home.contains(".pickerStyle(.segmented)"));
    assert!(home.contains(".labelsHidden()"));
    assert!(home.contains(".disabled(locked)"));
    // Stepper showing live value in label on both int (shared) and float (local)
    assert!(home.contains("Stepper(value: $refinelStore.sharedQty, in: 0...10, step: 1)"));
    assert!(home.contains("Text(\"Qty: \\(refinelStore.sharedQty)\")"));
    assert!(home.contains("Stepper(value: $temp, in: Double(10)...Swift.max(Double(10), Double(35)), step: Double(0.5))"));
    assert!(home.contains("Text(\"\\(temp)\")"));
    // Link with scheme check
    assert!(home.contains("RefinelExternalURL.validated(linkUrl)"));
    assert!(home.contains("Link(destination: __url)"));
    assert!(home.contains("RefinelExternalURL.validated(\"mailto:hello@example.com\")"));

    swiftc_typecheck_bundle(&bundle.files, "new_views");
    swiftc_typecheck_bundle_ios(&bundle.files, "new_views");
}

#[test]
fn compile_swiftui_alert_hoisting_zero_footprint_and_single_callback_macos_and_ios() {
    let source = r##"
(app AlertSwiftApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (state global-alert :bool false)
  (screen Home
    (state show-confirm :bool false)
    (state show-info :bool false)
    (state confirm-count :int 0)
    (state dismiss-count :int 0)
    (action open-confirm [] (set! show-confirm true))
    (action did-confirm [] (set! confirm-count (+ confirm-count 1)))
    (action did-dismiss [] (set! dismiss-count (+ dismiss-count 1)))
    (view
      (vstack :id "root" :bg :color/bg :gap 12
        (text :id "counts" :value (str confirm-count "/" dismiss-count) :color :color/text)
        (button :id "trigger" :label "Delete" :on-tap (call open-confirm))
        (alert :id "delete_alert"
               :bind show-confirm
               :title "Delete item?"
               :message "This action cannot be undone."
               :confirm-label "Delete"
               :cancel-label "Cancel"
               :on-confirm (call did-confirm)
               :on-dismiss (call did-dismiss))
        (hstack :id "row" :gap 8
          (text :id "row_lbl" :value "Info" :color :color/text)
          (alert :id "info_alert"
                 :bind show-info
                 :title "Notice"
                 :on-confirm (call did-confirm)))
        (box :id "shared_box"
          (text :id "box_lbl" :value "Box" :color :color/text)
          (alert :id "global_dlg"
                 :bind global-alert
                 :title "Global"
                 :cancel-label "Close"
                 :on-dismiss (call did-dismiss)))))))
"##;

    let app = parse_app(source).expect("parse alert app");
    let bundle = compile_swiftui(&app).expect("compile alert app");
    let home = &bundle.files["HomeView.swift"];

    // Hoisted out of VStack/HStack/ZStack bodies: ZERO Color.clear and ZERO alert child inside stack
    assert!(
        !home.contains("Color.clear"),
        "alert must not emit Color.clear:\n{home}"
    );
    assert!(
        !home.contains(".id(\"delete_alert\")"),
        "hoisted alert must not emit child node:\n{home}"
    );
    assert!(
        !home.contains(".id(\"info_alert\")"),
        "hoisted alert must not emit child node:\n{home}"
    );
    assert!(
        !home.contains(".id(\"global_dlg\")"),
        "hoisted alert must not emit child node:\n{home}"
    );

    // Confirm sets state false + fires ONLY on-confirm; cancel sets state false + fires ONLY on-dismiss
    assert!(home.contains(".alert(\"Delete item?\", isPresented: $showConfirm)"));
    assert!(home.contains("Button(\"Delete\") {\n                showConfirm = false\n                didConfirm()\n            }"));
    assert!(home.contains("Button(\"Cancel\", role: .cancel) {\n                showConfirm = false\n                didDismiss()\n            }"));
    assert!(
        home.contains(
            "} message: {\n            Text(\"This action cannot be undone.\")\n        }"
        )
    );

    // Alert without cancel-label has only confirm button
    let info_start = home
        .find(".alert(\"Notice\", isPresented: $showInfo)")
        .expect("info alert");
    let info_slice = &home[info_start..info_start + 220.min(home.len() - info_start)];
    assert!(info_slice.contains("Button(\"OK\")"));
    assert!(info_slice.contains("showInfo = false"));
    assert!(
        !info_slice.contains("role: .cancel"),
        "alert without :cancel-label must not emit cancel button:\n{info_slice}"
    );

    // Shared state alert bind
    assert!(home.contains(".alert(\"Global\", isPresented: $refinelStore.globalAlert)"));
    assert!(home.contains("refinelStore.globalAlert = false"));

    swiftc_typecheck_bundle(&bundle.files, "alerts_hoisted");
    swiftc_typecheck_bundle_ios(&bundle.files, "alerts_hoisted");
}

#[test]
fn compile_swiftui_lazy_stacks_and_nested_scroll_eager_fallback_macos_and_ios() {
    let source = r##"
(app LazyScrollSwiftApp
  (screen Home
    (state items (list :string) ["A" "B" "C"])
    (view
      (vstack :id "root" :gap 12
        (vstack :id "lazy_v" :scroll :vertical :height 200
          (for :id "lv_for" [item items] :key item
            (text :id "lv_txt" :value item)))
        (hstack :id "lazy_h" :scroll :horizontal :height 60
          (for :id "lh_for" [item items] :key item
            (text :id "lh_txt" :value item)))
        (vstack :id "both_scroll" :scroll :both :height 150
          (for :id "both_for" [item items]
            (text :id "both_txt" :value item)))
        (vstack :id "outer_v" :scroll :vertical :height 200
          (vstack :id "nested_v" :scroll :vertical :height 120
            (for :id "nv_for" [item items]
              (text :id "nv_txt" :value item)))
          (hstack :id "cross_h" :scroll :horizontal :height 50
            (for :id "ch_for" [item items]
              (text :id "ch_txt" :value item))))
        (hstack :id "outer_h" :scroll :horizontal :height 80
          (hstack :id "nested_h" :scroll :horizontal :height 60 :width 120
            (for :id "nh_for" [item items]
              (text :id "nh_txt" :value item))))))))
"##;

    let app = parse_app(source).expect("parse lazy scroll app");
    let bundle = compile_swiftui(&app).expect("compile lazy scroll app");
    let home = &bundle.files["HomeView.swift"];

    // Top-level vertical scroll with `for` -> LazyVStack (only 1 LazyVStack in the file!)
    assert_eq!(
        home.matches("LazyVStack(").count(),
        1,
        "expected exactly 1 LazyVStack (nested_v and both_scroll must stay eager):\n{home}"
    );
    // Top-level horizontal scroll + cross-axis horizontal scroll inside vertical scroll -> 2 LazyHStack (nested_h must stay eager!)
    assert_eq!(
        home.matches("LazyHStack(").count(),
        2,
        "expected exactly 2 LazyHStack (lazy_h + cross_h; nested_h must stay eager):\n{home}"
    );

    swiftc_typecheck_bundle(&bundle.files, "lazy_stacks_and_nested_fallback");
    swiftc_typecheck_bundle_ios(&bundle.files, "lazy_stacks_and_nested_fallback");
}

#[test]
fn compile_swiftui_cat10_controls_parity_4sided_spacing_zindex_typography_gestures_ime_a11y_and_scale_rotate_anim()
 {
    let source = r##"
(app FullParitySwiftApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (space :sm 8))
  (state shared-flag :bool true)
  (state shared-slider :int 40)
  (state shared-date :string "2025-06-15")
  (screen Home
    (state is-disabled :bool true)
    (state dynamic-tabular :bool true)
    (state name :string "")
    (state bio :string "")
    (state secret :string "")
    (state checked :bool false)
    (state choice :string "")
    (state img-src :string "https://example.com/pic.png")
    (state events :int 0)
    (action bump [] (set! events (+ events 1)))
    (view
      (vstack :id "root" :bg :color/bg
              :padding 10 :padding-x 16 :padding-top 24
              :margin 4 :margin-y 12 :margin-bottom 20
              :gap 8
        (text :id "heading" :value "Dashboard" :size 24 :weight :bold :italic true :tabular-nums true
              :z-index 5 :a11y-label "Main Heading" :a11y-role :header
              :on-double-tap (call bump) :on-long-press (call bump)
              :animate :scale-in :duration 400)
        (text :id "dyn_num" :value (str events) :tabular-nums dynamic-tabular :a11y-hidden true)
        (text :id "rich_italic" :size 15 :color :color/text
          (span :id "sp_it" :value "Italic " :italic true)
          (span :id "sp_tn" :value "1234" :tabular-nums true))
        (box :id "gesture_box" :bg :color/surface :padding-left 12 :margin-right 6 :z-index 2
             :on-tap (call bump) :on-double-tap (call bump) :on-long-press (call bump)
             :animate :custom :keyframes "0% opacity=0 scale=0.8 rotate=-15; 100% opacity=100 scale=1.0 rotate=0"
          (text :id "gb_lbl" :value "Touch"))
        (image :id "dyn_img" :src img-src :alt "Hero banner" :fit :contain :width 120 :height 80
               :on-long-press (call bump) :a11y-role :image)
        (button :id "dis_btn" :label "Disabled" :disabled is-disabled :a11y-role :button :on-tap (call bump))
        (text-field :id "tf" :bind name :placeholder "Search" :ime-action :search :disabled is-disabled :italic true :on-submit (call bump))
        (text-area :id "ta" :bind bio :placeholder "Bio" :disabled is-disabled :on-change (call bump))
        (password-field :id "pf" :bind secret :placeholder "Pass" :ime-action :go :disabled is-disabled :on-submit (call bump))
        (toggle :id "tog" :label "Enable" :bind shared-flag :accent :color/primary :disabled is-disabled :on-change (call bump))
        (checkbox :id "chk" :label "Agree" :bind checked :accent :color/primary :disabled is-disabled :on-change (call bump))
        (slider :id "sld" :bind shared-slider :min 0 :max 100 :step 5 :accent :color/primary :disabled is-disabled :on-change (call bump))
        (select :id "sel" :bind choice :options ["One" "Two"] :placeholder "Pick one" :accent :color/primary :disabled is-disabled :on-change (call bump))
        (date-picker :id "dp" :bind shared-date :min "2025-01-01" :max "2025-12-31" :accent :color/primary :disabled is-disabled :on-change (call bump))
        (spinner :id "spn" :size 20 :color :color/primary :padding 4)
        (divider :id "div" :thickness 2 :color :color/primary :margin-top 8)))))
"##;

    let app = parse_app(source).expect("parse full parity app");
    let bundle = compile_swiftui(&app).expect("compile full parity app");
    let home = &bundle.files["HomeView.swift"];

    // 4-sided padding & margin precedence:
    // root: padding=10, padding-x=16, padding-top=24 -> top:24, leading:16, bottom:10, trailing:16
    assert!(
        home.contains(".padding(EdgeInsets(top: 24, leading: 16, bottom: 10, trailing: 16))"),
        "wrong 4-sided padding precedence:\n{home}"
    );
    // root: margin=4, margin-y=12, margin-bottom=20 -> top:12, leading:4, bottom:20, trailing:4
    assert!(
        home.contains(".padding(EdgeInsets(top: 12, leading: 4, bottom: 20, trailing: 4))"),
        "wrong 4-sided margin precedence:\n{home}"
    );

    // z-index, italic, tabular-nums
    assert!(home.contains(".zIndex(5)"));
    assert!(home.contains(".zIndex(2)"));
    assert!(home.contains(".italic(true)"));
    assert!(home.contains(".monospacedDigit()"));
    assert!(home.contains(".modifier(RefinelTabularNumsModifier(enabled: dynamicTabular))"));
    assert!(home.contains("__segFont = __segFont.italic()"));
    assert!(home.contains("__segFont = __segFont.monospacedDigit()"));

    // Gestures: double-tap BEFORE single tap
    let dt_idx = home
        .find(".onTapGesture(count: 2)")
        .expect("double tap missing");
    let st_idx = home.find(".onTapGesture {").expect("single tap missing");
    assert!(
        dt_idx < st_idx,
        "double-tap gesture should precede single-tap gesture"
    );
    assert!(home.contains(".onLongPressGesture {"));

    // IME actions
    assert!(home.contains(".submitLabel(.search)"));
    assert!(home.contains(".submitLabel(.go)"));

    // A11y
    assert!(home.contains(".accessibilityLabel(\"Main Heading\")"));
    assert!(home.contains(".accessibilityHidden(true)"));
    assert!(home.contains(".accessibilityAddTraits(.isHeader)"));
    assert!(home.contains(".accessibilityAddTraits(.isButton)"));
    assert!(home.contains(".accessibilityAddTraits(.isImage)"));
    assert!(home.contains(".accessibilityLabel(\"Hero banner\")"));

    // Dynamic image & DatePicker with min/max & shared state
    assert!(home.contains("RefinelImageView(src: imgSrc, fit: .fit)"));
    assert!(home.contains("RefinelDatePickerView("));
    assert!(home.contains("minDate: \"2025-01-01\""));
    assert!(home.contains("maxDate: \"2025-12-31\""));
    assert!(home.contains("refinelStore.sharedDate"));
    assert!(home.contains("refinelStore.sharedSlider"));

    // Scale & rotate keyframes + :scale-in preset
    assert!(home.contains("scale: 0.92"));
    assert!(home.contains("scale: 0.8, rotation: -15"));

    swiftc_typecheck_bundle(&bundle.files, "full_parity");
    swiftc_typecheck_bundle_ios(&bundle.files, "full_parity");
}

#[test]
fn compile_swiftui_math_builtins_and_runtime_edge_cases_macos_and_ios() {
    let source = r##"
(app MathSwiftApp
  (fn compute-all [x :float y :float] :string
    (str (floor x) "," (ceil x) "," (round x) "," (sqrt y) "," (pow x y)))
  (screen Home
    (state val :float 2.5)
    (state exp :float 3.0)
    (view
      (vstack :id "root"
        (text :id "out" :value (compute-all val exp))
        (text :id "direct" :value (str (floor 3.9) (ceil 3.1) (round -2.5) (sqrt 9) (pow 2 3)))))))
"##;

    let app = parse_app(source).expect("parse math app");
    let bundle = compile_swiftui(&app).expect("compile math app");
    let logic = &bundle.files["RefinelLogic.swift"];
    assert!(logic.contains("public static func clampToInt32(_ x: Double) -> Int"));
    assert!(logic.contains("public static func floor(_ x: Double) -> Int"));
    assert!(logic.contains("public static func ceil(_ x: Double) -> Int"));
    assert!(logic.contains("public static func round(_ x: Double) -> Int"));
    assert!(logic.contains("public static func sqrt(_ x: Double) -> Double"));
    assert!(logic.contains("public static func pow(_ base: Double, _ exp: Double) -> Double"));

    swiftc_typecheck_bundle(&bundle.files, "math_builtins");
    swiftc_typecheck_bundle_ios(&bundle.files, "math_builtins");

    // Compile and execute RefinelRuntime math edge cases with swiftc on macOS!
    if std::path::Path::new("/usr/bin/swiftc").exists() {
        let tmp_dir =
            std::env::temp_dir().join(format!("refinel_swift_math_exec_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
        let logic_path = tmp_dir.join("RefinelLogic.swift");
        let main_path = tmp_dir.join("main.swift");
        let bin_path = tmp_dir.join("math_check");
        std::fs::write(&logic_path, logic).expect("write RefinelLogic.swift");
        let driver = r#"
import Foundation

precondition(RefinelRuntime.round(0.49999999999999994) == 0, "0.49999999999999994 -> 0")
precondition(RefinelRuntime.round(0.5) == 1, "0.5 -> 1")
precondition(RefinelRuntime.round(-0.5) == -1, "-0.5 -> -1")
precondition(RefinelRuntime.round(2.5) == 3, "2.5 -> 3")
precondition(RefinelRuntime.round(-2.5) == -3, "-2.5 -> -3")
precondition(RefinelRuntime.round(Double.nan) == 0, "NaN -> 0")
precondition(RefinelRuntime.round(Double.infinity) == 2_147_483_647, "+Inf -> Int32.max")
precondition(RefinelRuntime.round(-Double.infinity) == -2_147_483_648, "-Inf -> Int32.min")
precondition(RefinelRuntime.round(4503599627370497.0) == 2_147_483_647, "2^52+1 -> Int32.max")
precondition(RefinelRuntime.floor(3.9) == 3)
precondition(RefinelRuntime.floor(-3.1) == -4)
precondition(RefinelRuntime.floor(Double.nan) == 0)
precondition(RefinelRuntime.floor(Double.infinity) == 2_147_483_647)
precondition(RefinelRuntime.floor(-Double.infinity) == -2_147_483_648)
precondition(RefinelRuntime.ceil(3.1) == 4)
precondition(RefinelRuntime.ceil(-3.9) == -3)
precondition(RefinelRuntime.ceil(Double.nan) == 0)
precondition(RefinelRuntime.sqrt(9.0) == 3.0)
precondition(RefinelRuntime.sqrt(-4.0) == 0.0)
precondition(RefinelRuntime.sqrt(Double.nan) == 0.0)
precondition(RefinelRuntime.sqrt(Double.infinity) == 0.0)
precondition(RefinelRuntime.pow(2.0, 3.0) == 8.0)
precondition(RefinelRuntime.pow(-2.0, 0.5) == 0.0)
precondition(RefinelRuntime.pow(10.0, 400.0) == 0.0)
print("MATH_OK")
"#;
        std::fs::write(&main_path, driver).expect("write main.swift");

        let compile_out = Command::new("/usr/bin/swiftc")
            .arg("-warnings-as-errors")
            .arg(&logic_path)
            .arg(&main_path)
            .arg("-o")
            .arg(&bin_path)
            .env_remove("DEVELOPER_DIR")
            .env_remove("SDKROOT")
            .env_remove("MACOSX_DEPLOYMENT_TARGET")
            .output()
            .expect("invoke swiftc");
        assert!(
            compile_out.status.success(),
            "math runtime swiftc failed:\n{}",
            String::from_utf8_lossy(&compile_out.stderr)
        );
        let run_out = Command::new(&bin_path).output().expect("run math_check");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert!(
            run_out.status.success()
                && String::from_utf8_lossy(&run_out.stdout).contains("MATH_OK"),
            "math_check failed:\nSTDOUT: {}\nSTDERR: {}",
            String::from_utf8_lossy(&run_out.stdout),
            String::from_utf8_lossy(&run_out.stderr)
        );
    }
}

#[test]
fn compile_swiftui_all_7_new_capabilities_macos_and_ios() {
    let source = r##"
(app Caps7SwiftApp
  (capabilities
    (use http/put-json)
    (use http/patch-json)
    (use http/delete)
    (use storage/get)
    (use storage/set)
    (use storage/remove)
    (use url/open))
  (screen Home
    (state status :int 0)
    (state saved :string "")
    (state opened :bool false)
    (action do-put []
      (match (http/put-json "https://example.com/item/1" "{\"a\":1}")
        (case (ok res) (set! status (. res status)))
        (case (err e) (set! status 0))))
    (action do-patch []
      (match (http/patch-json "https://example.com/item/1" "{\"a\":2}"
               [(HttpHeader :name "X-Test" :value "1")])
        (case (ok res) (set! status (. res status)))
        (case (err e) (set! status 0))))
    (action do-delete []
      (match (http/delete "https://example.com/item/1")
        (case (ok res) (set! status (. res status)))
        (case (err e) (set! status 0))))
    (action do-storage []
      (do
        (await (storage/set "token" "abc"))
        (set! saved (unwrap-or (storage/get "token") "none"))
        (await (storage/remove "token"))))
    (action do-open []
      (do
        (set! opened (url/open "https://example.com"))
        (await (url/open "mailto:hi@example.com"))))
    (view
      (vstack :id "root"
        (text :id "st" :value (str status ":" saved ":" opened))
        (button :id "b1" :label "Put" :on-tap (call do-put))
        (button :id "b2" :label "Patch" :on-tap (call do-patch))
        (button :id "b3" :label "Del" :on-tap (call do-delete))
        (button :id "b4" :label "Store" :on-tap (call do-storage))
        (button :id "b5" :label "Open" :on-tap (call do-open))))))
"##;

    let app = parse_app(source).expect("parse caps7 app");
    let bundle = compile_swiftui(&app).expect("compile caps7 app");
    assert_eq!(
        bundle.permissions,
        vec![
            "http/put-json".to_string(),
            "http/patch-json".to_string(),
            "http/delete".to_string(),
            "storage/get".to_string(),
            "storage/set".to_string(),
            "storage/remove".to_string(),
            "url/open".to_string(),
        ]
    );
    assert!(bundle.files.contains_key("RefinelLogic.swift"));
    let caps = &bundle.files["RefinelCapabilities.swift"];
    assert!(caps.contains("public static func putJson("));
    assert!(caps.contains("request.httpMethod = \"PUT\""));
    assert!(caps.contains("public static func patchJson("));
    assert!(caps.contains("request.httpMethod = \"PATCH\""));
    assert!(caps.contains("public static func delete("));
    assert!(caps.contains("request.httpMethod = \"DELETE\""));
    assert!(caps.contains("public enum RefinelStorage"));
    assert!(caps.contains("UserDefaults.standard.string(forKey:"));
    assert!(caps.contains("UserDefaults.standard.set(value, forKey:"));
    assert!(caps.contains("UserDefaults.standard.removeObject(forKey:"));
    assert!(caps.contains("public enum RefinelUrl"));
    assert!(caps.contains("RefinelExternalURL.validated(urlText)"));
    assert!(caps.contains("#if os(macOS)"));
    assert!(caps.contains("NSWorkspace.shared.open(url)"));
    assert!(caps.contains("#elseif canImport(UIKit)"));
    assert!(caps.contains("await UIApplication.shared.open(url)"));

    swiftc_typecheck_bundle(&bundle.files, "caps7");
    swiftc_typecheck_bundle_ios(&bundle.files, "caps7");
}

#[test]
fn compile_swiftui_phase2_overlays_views_and_hoisting_macos_and_ios() {
    let source = r##"
(app Phase2OverlaysApp
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :card   :light "#F8FAFC" :dark "#1E293B")
    (color :ink    :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (state sheet-open :bool false)
    (state plain-sheet-open :bool false)
    (state dialog-open :bool false)
    (state fixed-dialog-open :bool false)
    (state locked-dialog-open :bool false)
    (state can-dismiss :bool true)
    (state active-tab :string "")
    (state bottom-tab :string "home")
    (state radio-val :string "A")
    (state expanded :bool false)
    (state dismiss-count :int 0)
    (state tab-changes :int 0)

    (action on-closed [] (set! dismiss-count (+ dismiss-count 1)))
    (action on-tab [] (set! tab-changes (+ tab-changes 1)))
    (action open-sheet [] (set! sheet-open true))
    (action open-dialog [] (set! dialog-open true))

    (view
      (vstack :id "root" :gap 12 :padding 16
        (button :id "open_s" :label "Sheet" :on-tap (call open-sheet))
        (button :id "open_d" :label "Dialog" :on-tap (call open-dialog))

        (sheet :id "detail_sheet" :bind sheet-open :on-dismiss (call on-closed) :gap 8 :layout-direction :rtl
          (text :id "sh_title" :value "Sheet Title"))

        (sheet :id "plain_sheet" :bind plain-sheet-open :bg (radial-gradient (stop :color/card 0%) (stop :color/accent 100%)) :radius 20
          (text :id "sh2_title" :value "Plain Sheet"))

        (dialog :id "confirm_dialog" :bind dialog-open :on-dismiss (call on-closed) :gap 10 :border 1 :border-style :dashed
          (text :id "dlg_title" :value "Confirm?"))

        (dialog :id "fixed_dialog" :bind fixed-dialog-open :width 300 :max-width 420 :dismissible can-dismiss :bg :color/card :shadow-color "#00000044" :shadow-y 8 :shadow-blur 20
          (text :id "fdlg_title" :value "Fixed Width"))

        (dialog :id "locked_dialog" :bind locked-dialog-open :dismissible false
          (text :id "ldlg_title" :value "Locked"))

        (tabs :id "top_tabs" :bind active-tab :position :top :accent :color/accent :color :color/ink :on-change (call on-tab) :layout-direction :ltr
          (tab :id "t1" :value "first" :label "First" :icon :icon/star :disabled true
            (text :id "t1_body" :value "Body 1"))
          (tab :id "t2" :value "second" :label "Second" :icon :icon/info
            (text :id "t2_body" :value "Body 2")))

        (tabs :id "bottom_tabs" :bind bottom-tab :position :bottom :height 200
          (tab :id "bt1" :value "home" :label "Home" :icon :icon/heart
            (text :id "bt1_body" :value "Home Body"))
          (tab :id "bt2" :value "settings" :label "Settings" :icon :icon/settings
            (text :id "bt2_body" :value "Settings Body")))

        (radio-group :id "rg_v" :bind radio-val :options ["A" "B" "A"] :direction :vertical :gap 10 :accent :color/accent :on-change (call on-tab))
        (radio-group :id "rg_h" :bind radio-val :options ["X" "Y"] :direction :horizontal)

        (disclosure :id "disc" :bind expanded :label "More Info" :icon :icon/info :accent :color/accent :gap 8 :on-change (call on-tab) :layout-direction :rtl
          (text :id "disc_body" :value "Details here"))))))
"##;

    let app = parse_app(source).expect("parse phase2 overlays");
    let bundle = compile_swiftui(&app).expect("compile phase2 overlays");
    let home = &bundle.files["HomeView.swift"];
    let layout = &bundle.files["RefinelLayout.swift"];

    // Sheet hoisting: zero layout footprint inside root VStack, hoisted at screen root
    assert!(home.contains("Color.clear.allowsHitTesting(false).sheet(isPresented: Binding("));
    assert!(home.contains("#if os(iOS)\n                .presentationDetents([.medium, .large])\n                .presentationDragIndicator(.hidden)\n                #endif"));
    assert!(home.contains(
        ".presentationBackground(RefinelTokens.dynamicColor(light: \"#FFFFFF\", dark: \"#1C1C1E\"))"
    ));
    assert!(home.contains("if __wasOpen && !__newVal {"));

    // macOS Escape button attached via .background { ... }, NOT inside VStack children (zero extra gap)
    assert!(home.contains(
        "#if os(macOS)\n                .background {\n                    Button(\"\") {"
    ));
    assert!(home.contains(".keyboardShortcut(.cancelAction)"));

    // Dialog hoisting above sheet (A1): dialog overlay emitted inside each sheet AND guarded at root with !(anySheetOpen)
    assert!(home.contains(".overlay {\n            if !(sheetOpen || plainSheetOpen) {"));
    assert!(
        home.matches(".overlay {").count() >= 3,
        "expected dialog .overlay inside both sheets + guarded root overlay"
    );
    assert!(home.contains("if !(dialogOpen || fixedDialogOpen || lockedDialogOpen) {"));
    assert!(home.contains(".frame(maxWidth: CGFloat(420))"));
    assert!(home.contains(".frame(width: Swift.min(CGFloat(300), CGFloat(420)))"));
    assert!(home.contains(".padding(.horizontal, 24)"));
    assert!(home.contains(
        ".background(RefinelTokens.dynamicColor(light: \"#FFFFFF\", dark: \"#1C1C1E\"))"
    ));

    // Tabs use binding with disabled guard; macOS custom tab header with identifiable tab items.
    assert!(home.contains("let __refinelTabBinding_"));
    assert!(home.contains("return \"second\""));
    assert!(home.contains(".id(\"t1\")"));
    assert!(home.contains(".id(\"t2\")"));
    assert!(home.contains("if __next == \"first\" { return }"));
    assert!(home.contains(".pickerStyle(.segmented)"));

    // RadioGroup native macOS Picker(.radioGroup) + horizontal layout + iOS fallback
    assert!(home.contains("#if os(macOS)"));
    assert!(home.contains(".pickerStyle(.radioGroup)"));
    assert!(home.contains(".horizontalRadioGroupLayout()"));
    assert!(home.contains("ForEach(Array(([\"A\", \"B\", \"A\"]).enumerated()), id: \\.offset)"));
    assert!(home.contains(".frame(width: 20, height: 20)"));
    assert!(home.contains(".frame(width: 10, height: 10)"));

    // Disclosure native DisclosureGroup; dead RefinelDisclosureChevron removed
    assert!(home.contains("DisclosureGroup(isExpanded:"));
    assert!(!layout.contains("RefinelDisclosureChevron"));
    assert!(!home.contains("RefinelDisclosureChevron"));

    swiftc_typecheck_bundle(&bundle.files, "phase2_overlays");
    swiftc_typecheck_bundle_ios(&bundle.files, "phase2_overlays");
}

#[test]
fn compile_swiftui_phase2_flex_refresh_styling_input_transitions_rtl_macos_and_ios() {
    let source = r##"
(app Phase2LayoutStyleApp
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :glow   :light "#F59E0B" :dark "#FBBF24")
    (color :deep   :light "#1E1B4B" :dark "#0F172A"))
  (screen Home
    (state weight :float 2.0)
    (state email :string "")
    (state notes :string "")
    (state secret :string "")
    (state max-len :int 5)
    (state show-banner :bool true)
    (state show-card :bool false)
    (state active :bool false)
    (state refreshed :int 0)

    (action do-refresh [] (set! refreshed (+ refreshed 1)))
    (action on-email-change [] (set! refreshed (+ refreshed 1)))

    (view
      (vstack :id "root" :scroll :vertical :on-refresh (call do-refresh) :gap 12 :padding 16
        (hstack :id "flex_row" :gap 8 :height 60 :layout-direction :rtl
          (box :id "f1" :flex 1 :bg (radial-gradient (stop :color/glow 0%) (stop :color/deep 100%))
               :border 2 :border-style :dashed :border-color :color/accent :radius 12
            (text :id "f1_t" :value "Flex 1"))
          (spacer :id "fixed_sp" :width 12)
          (spacer :id "grow_sp")
          (box :id "f2" :flex weight :bg "#FFFFFF"
               :border-top 2 :border-bottom 2 :border-style :dotted :border-color "#334155"
               :shadow 30 :shadow-color "#2563EB44" :shadow-x 2 :shadow-y 6 :shadow-blur 14
            (when :active active :bg (radial-gradient "#FF0000" "#0000FF"))
            (text :id "f2_t" :value "Flex 2")))

        (vstack :id "flex_col" :height 180 :gap 6
          (box :id "v1" :flex 1 :bg "#E2E8F0" (text :id "v1_t" :value "Top"))
          (spacer :id "v_fixed_sp" :height 10)
          (box :id "v2" :flex 2 :bg "#CBD5E1" (text :id "v2_t" :value "Bottom")))

        (box :id "legacy_shadow_card" :shadow 20 :bg "#FFFFFF"
          (text :id "lsc_t" :value "Legacy"))

        (text-field :id "email_in" :bind email :placeholder "Email"
                    :keyboard-type :email :max-length 5 :on-change (call on-email-change))
        (text-field :id "num_in" :bind email :placeholder "Num" :keyboard-type :number)
        (text-field :id "dec_in" :bind email :placeholder "Dec" :keyboard-type :decimal)
        (text-field :id "phone_in" :bind email :placeholder "Phone" :keyboard-type :phone)
        (text-field :id "def_in" :bind email :placeholder "Default" :keyboard-type :default)
        (text-area :id "notes_in" :bind notes :placeholder "Notes"
                   :keyboard-type :url :max-length max-len)
        (password-field :id "pw_in" :bind secret :placeholder "PIN" :max-length 8)

        (toggle :id "tog_in" :label "Active" :bind active)
        (box :id "motion_target" :animate :fade-in :animate-on :change/tog_in
          (text :id "mt_t" :value "Ping"))

        (if :id "banner_if" :transition :slide-down :duration 300 show-banner
          (box :id "banner" :bg :color/accent :padding 8
            (text :id "banner_t" :value "Banner")))

        (if :id "fade_if" :transition :fade :duration 180 show-banner
          (text :id "fade_t" :value "Fade"))
        (if :id "scale_if" :transition :scale show-banner
          (text :id "scale_t" :value "Scale"))
        (if :id "up_if" :transition :slide-up show-banner
          (text :id "up_t" :value "Up"))
        (if :id "right_if" :transition :slide-right show-banner
          (text :id "right_t" :value "Right"))

        (zstack :id "z_host"
          (if :id "card_if" :transition :slide-left :duration 200 show-card
            (box :id "slide_card" :bg "#FFFFFF" (text :id "sc_t" :value "Slide"))))))))
"##;

    let app = parse_app(source).expect("parse phase2 layout/style");
    let bundle = compile_swiftui(&app).expect("compile phase2 layout/style");
    let home = &bundle.files["HomeView.swift"];
    let layout = &bundle.files["RefinelLayout.swift"];

    // RefinelFlexStackLayout + explicit-size Spacer guard (M7)
    assert!(layout.contains("struct RefinelFlexStackLayout: Layout"));
    assert!(home.contains("RefinelFlexStackLayout(isHorizontal: true"));
    assert!(home.contains("RefinelFlexStackLayout(isHorizontal: false"));
    assert!(home.contains(".layoutValue(key: RefinelFlexKey.self, value: 1)"));
    // fixed_sp has explicit :width 12 -> must NOT get RefinelFlexKey
    let fixed_sp_idx = home.find(".id(\"fixed_sp\")").expect("fixed_sp missing");
    let grow_sp_idx = home.find(".id(\"grow_sp\")").expect("grow_sp missing");
    assert!(
        !home[fixed_sp_idx..grow_sp_idx].contains("RefinelFlexKey"),
        "explicit-width Spacer must not get implicit RefinelFlexKey"
    );
    let grow_slice_end = (grow_sp_idx + 120).min(home.len());
    assert!(
        home[grow_sp_idx..grow_slice_end]
            .contains(".layoutValue(key: RefinelFlexKey.self, value: 1)"),
        "unsized Spacer in flex stack must get RefinelFlexKey 1"
    );

    // Pull-to-refresh
    assert!(home.contains(".refreshable {"));

    // Radial gradient min(w, h) / 2 (M8)
    assert!(layout.contains("struct RefinelRadialGradientView: View"));
    assert!(layout.contains("Swift.min(proxy.size.width, proxy.size.height) / 2.0"));
    assert!(home.contains("RefinelRadialGradientView(stops:"));

    // Border styles (dashed & dotted inset)
    assert!(home.contains("lineCap: .butt, dash:"));
    assert!(home.contains("lineCap: .round, dash: [0.01,"));

    // Structured shadow suppresses legacy shadow; legacy-only keeps default
    assert!(
        home.contains(
            ".shadow(color: RefinelTokens.hexColor(\"#2563EB44\"), radius: 14, x: 2, y: 6)"
        )
    );
    assert!(home.contains(".shadow(color: Color.black.opacity(0.2), radius: 12, x: 0, y: 4)"));

    // iOS-guarded keyboardType (all 6 variants)
    for kt in [
        ".emailAddress",
        ".numberPad",
        ".decimalPad",
        ".phonePad",
        ".default",
        ".URL",
    ] {
        let needle = format!(
            "#if os(iOS)\n                    .keyboardType({kt})\n                    #endif"
        );
        let needle_ta = format!(
            "#if os(iOS)\n                        .keyboardType({kt})\n                        #endif"
        );
        assert!(
            home.contains(&needle) || home.contains(&needle_ta),
            "missing #if os(iOS)-guarded .keyboardType({kt}) in:\n{home}"
        );
    }

    // Unicode-scalar max-length post-write truncation + old-value overflow suppression (M9, A2)
    assert!(home.contains(".onChange(of: email) { __old, __val in"));
    assert!(home.contains("let __maxLen = 5"));
    assert!(home.contains(
        "let __trunc = String(String.UnicodeScalarView(__val.unicodeScalars.prefix(__maxLen)))"
    ));
    assert!(home.contains("if __trunc != __val {"));
    assert!(home.contains("if __trunc != __old {"));
    assert!(home.contains("if __old.unicodeScalars.count > __maxLen {"));
    assert!(home.contains("onEmailChange()"));
    assert!(home.contains("__refinelMotionReplay[\"motion_target\", default: 0] += 1"));

    // Bare if :transition (NO ZStack wrapper! M1) + :scale 0.85 parity (A3) + enclosing .animation(.timingCurve(...), value:)
    assert!(home.contains("if showBanner {\n"));
    assert!(home.contains(".transition(.scale(scale: 0.85).combined(with: .opacity))"));
    assert!(home.contains(".transition(.move(edge: .top).combined(with: .opacity))"));
    assert!(home.contains(".transition(.move(edge: .trailing).combined(with: .opacity))"));
    assert!(home.contains(
        ".animation(.timingCurve(0.4, 0.0, 0.2, 1.0, duration: 0.3), value: showBanner)"
    ));
    assert!(
        home.contains(
            ".animation(.timingCurve(0.4, 0.0, 0.2, 1.0, duration: 0.2), value: showCard)"
        )
    );
    assert!(!home.contains("ZStack {\n                if showBanner"));

    // RTL layout direction
    assert!(home.contains(".environment(\\.layoutDirection, LayoutDirection.rightToLeft)"));

    swiftc_typecheck_bundle(&bundle.files, "phase2_layout_style");
    swiftc_typecheck_bundle_ios(&bundle.files, "phase2_layout_style");
}

#[test]
fn compile_swiftui_phase2_derived_strings_and_caps_runtime_macos_and_ios() {
    let source = r##"
(app Phase2DerivedCapsApp
  (capabilities
    (use device/uuid)
    (use clock/now-ms))
  (state base :int 10)
  (derived quad :int (* doubled 2))
  (derived doubled :int (* base 2))
  (screen Home
    (state sample :string "a😀b")
    (state items (list :int) [1 2 3])
    (state last-id :string "")
    (state last-ts :float 0.0)
    (derived summary :string (str label "=" total))
    (derived total :int (+ quad (len sample) (len items)))
    (derived label :string (str (substring sample 1 2) "@" (index-of sample "b")))
    (on-change summary (call bump-id))
    (action bump-id []
      (do
        (set! last-id (device/uuid))
        (set! last-ts (clock/now-ms))))
    (action check-shadow []
      (let [quad 99]
        (set! sample (str quad ":" doubled))))
    (view
      (vstack :id "root" :gap 8
        (text :id "sum" :value summary)
        (text :id "meta" :value (str last-id ":" last-ts ":" (index-of sample "") ":" (index-of sample "z")))
        (button :id "go" :label "Go" :on-tap (call bump-id))
        (button :id "sh" :label "Shadow" :on-tap (call check-shadow))))))
"##;

    let app = parse_app(source).expect("parse phase2 derived/caps");
    let bundle = compile_swiftui(&app).expect("compile phase2 derived/caps");

    assert_eq!(
        bundle.permissions,
        vec!["device/uuid".to_string(), "clock/now-ms".to_string()]
    );

    // RefinelAppStore: topo-sorted (doubled before quad), bare inside store (B3)
    let store = &bundle.files["RefinelAppStore.swift"];
    let d_pos = store
        .find("public var doubled: Int")
        .expect("app derived doubled missing");
    let q_pos = store
        .find("public var quad: Int")
        .expect("app derived quad missing");
    assert!(
        d_pos < q_pos,
        "app deriveds must be emitted in topological order"
    );
    assert!(
        !store.contains("refinelStore."),
        "store must not prefix self with refinelStore."
    );

    // HomeView: refinelStore.quad / refinelStore.doubled, topo-sorted screen deriveds, local shadow intact
    let home = &bundle.files["HomeView.swift"];
    assert!(home.contains("refinelStore.quad"));
    assert!(home.contains("refinelStore.doubled"));
    let total_pos = home
        .find("private var total: Int")
        .expect("screen derived total missing");
    let label_pos = home
        .find("private var label: String")
        .expect("screen derived label missing");
    let sum_pos = home
        .find("private var summary: String")
        .expect("screen derived summary missing");
    assert!(
        total_pos < sum_pos && label_pos < sum_pos,
        "screen deriveds must be topo-sorted"
    );
    // Local `let quad = 99` must NOT turn into `refinelStore.quad` inside checkShadow
    assert!(home.contains("let quad = 99"));
    assert!(home.contains("RefinelRuntime.strConcat([RefinelRuntime.intToText(quad), \":\", RefinelRuntime.intToText(refinelStore.doubled)])"));

    // Unicode-scalar len for String, .count for List
    assert!(home.contains("RefinelRuntime.strLen(sample)"));
    assert!(home.contains("RefinelRuntime.listLen(items)"));
    assert!(home.contains("RefinelRuntime.substring(sample, 1, 2)"));
    assert!(home.contains("RefinelRuntime.indexOf(sample, \"b\")"));

    // Capabilities
    let caps = &bundle.files["RefinelCapabilities.swift"];
    assert!(caps.contains("public enum RefinelDevice"));
    assert!(caps.contains("UUID().uuidString.lowercased()"));
    assert!(caps.contains("public enum RefinelClock"));
    assert!(caps.contains("Date().timeIntervalSince1970 * 1000.0"));

    swiftc_typecheck_bundle(&bundle.files, "phase2_derived_caps");
    swiftc_typecheck_bundle_ios(&bundle.files, "phase2_derived_caps");

    // Runtime execution check for Unicode-scalar len, substring, indexOf + device/uuid + clock/now-ms
    if std::path::Path::new("/usr/bin/swiftc").exists() {
        let tmp_dir =
            std::env::temp_dir().join(format!("refinel_swift_p2_str_exec_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
        let logic_path = tmp_dir.join("RefinelLogic.swift");
        let caps_path = tmp_dir.join("RefinelCapabilities.swift");
        let main_path = tmp_dir.join("main.swift");
        let bin_path = tmp_dir.join("str_check");
        std::fs::write(&logic_path, &bundle.files["RefinelLogic.swift"]).expect("write logic");
        std::fs::write(&caps_path, caps).expect("write caps");
        let driver = r#"
import Foundation

let s = "a😀b"
precondition((s).unicodeScalars.count == 3, "len emoji")
precondition(RefinelRuntime.substring(s, 1, 2) == "😀", "substring emoji")
precondition(RefinelRuntime.substring(s, 0, 1) == "a", "substring start")
precondition(RefinelRuntime.substring(s, 2, 3) == "b", "substring end")
precondition(RefinelRuntime.substring(s, -5, 99) == "a😀b", "substring clamp")
precondition(RefinelRuntime.substring(s, 2, 1) == "", "substring inverted")
precondition(RefinelRuntime.indexOf(s, "a") == 0, "indexOf a")
precondition(RefinelRuntime.indexOf(s, "😀") == 1, "indexOf emoji")
precondition(RefinelRuntime.indexOf(s, "b") == 2, "indexOf b")
precondition(RefinelRuntime.indexOf(s, "z") == -1, "indexOf missing")
precondition(RefinelRuntime.indexOf(s, "") == 0, "indexOf empty needle")
precondition(RefinelRuntime.indexOf("", "") == 0, "indexOf empty both")
precondition(RefinelRuntime.indexOf("", "a") == -1, "indexOf empty hay")

let sem = DispatchSemaphore(value: 0)
Task.detached {
    let id = await RefinelDevice.uuid()
    precondition(id.count == 36 && id == id.lowercased(), "uuid v4 format")
    let ts = await RefinelClock.nowMs()
    precondition(ts > 1_000_000_000_000.0, "clock nowMs epoch")
    sem.signal()
}
sem.wait()
print("P2_RUNTIME_OK")
"#;
        std::fs::write(&main_path, driver).expect("write main.swift");

        let compile_out = Command::new("/usr/bin/swiftc")
            .arg("-swift-version")
            .arg("6")
            .arg("-warnings-as-errors")
            .arg(&logic_path)
            .arg(&caps_path)
            .arg(&main_path)
            .arg("-o")
            .arg(&bin_path)
            .env_remove("DEVELOPER_DIR")
            .env_remove("SDKROOT")
            .env_remove("MACOSX_DEPLOYMENT_TARGET")
            .output()
            .expect("invoke swiftc");
        assert!(
            compile_out.status.success(),
            "p2 runtime swiftc failed:\n{}",
            String::from_utf8_lossy(&compile_out.stderr)
        );
        let run_out = Command::new(&bin_path).output().expect("run str_check");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert!(
            run_out.status.success()
                && String::from_utf8_lossy(&run_out.stdout).contains("P2_RUNTIME_OK"),
            "str_check failed:\nSTDOUT: {}\nSTDERR: {}",
            String::from_utf8_lossy(&run_out.stdout),
            String::from_utf8_lossy(&run_out.stderr)
        );
    }
}

#[test]
fn compile_swiftui_hybrid_native_controls_and_primitive_children_macos_and_ios() {
    let source = r##"
(app HybridControlsApp
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :card   :light "#F1F5F9" :dark "#1E293B")
    (color :ink    :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (state notify :bool true)
    (state accepted :bool false)
    (state qty :int 2)
    (state seg-text :string "day")
    (state seg-icon :string "list")
    (state seg-mixed :string "all")
    (state seg-rich :string "free")
    (state plan :string "free")
    (state plan-rich :string "starter")
    (state sel-plain :string "us")
    (state sel-icon :string "mail")
    (state sel-rich :string "dark")
    (state faq-open :bool false)
    (state active-tab :string "a")
    (state lock-pro :bool true)
    (state changes :int 0)

    (action bumped [] (set! changes (+ changes 1)))

    (view
      (vstack :id "root" :scroll :vertical :gap 14 :padding 16
        ;; Rich primitive label children on toggle, checkbox, stepper, link
        (toggle :id "tog_rich" :bind notify :accent :color/accent :on-change (call bumped)
          (hstack :id "tog_lbl" :gap 6 :align :center
            (text :id "tog_title" :value "Push Alerts" :weight :semibold :color :color/ink)
            (text :id "tog_badge" :value "Beta" :size 11 :color :color/accent)))

        (checkbox :id "cb_plain" :bind accepted :label "Remember me" :accent :color/accent :on-change (call bumped))
        (checkbox :id "cb_rich" :bind accepted :accent :color/accent
          (hstack :id "cb_lbl" :gap 6 :align :center
            (text :id "cb_title" :value "Accept terms" :size 14 :color :color/ink)
            (text :id "cb_req" :value "*" :color :color/accent)))

        (stepper :id "step_rich" :bind qty :min 0 :max 10 :step 1 :accent :color/accent :on-change (call bumped)
          (hstack :id "step_lbl" :gap 6 :align :center
            (text :id "step_title" :value "Guests" :weight :semibold)
            (text :id "step_hint" :value "max 10" :size 11 :color :color/accent)))

        (link :id "link_rich" :url "https://example.com"
          (hstack :id "link_row" :gap 4 :align :center
            (text :id "link_txt" :value "Documentation" :color :color/accent)
            (text :id "link_arr" :value "->" :color :color/accent)))

        ;; Segmented: text-only native, icon-only native, mixed icon+label hybrid, rich primitive hybrid
        (segmented :id "seg_t" :bind seg-text :accent :color/accent :on-change (call bumped)
          (option :id "st_day" :value "day" :label "Day")
          (option :id "st_wk" :value "week" :label "Week" :disabled lock-pro))

        (segmented :id "seg_i" :bind seg-icon
          (option :id "si_list" :value "list" :icon :icon/search)
          (option :id "si_star" :value "star" :icon :icon/star))

        (segmented :id "seg_m" :bind seg-mixed :accent :color/accent :on-change (call bumped)
          (option :id "sm_all" :value "all" :label "All" :icon :icon/star)
          (option :id "sm_fav" :value "fav" :label "Fav" :icon :icon/heart :disabled true))

        (segmented :id "seg_r" :bind seg-rich :accent :color/accent
          (option :id "sr_free" :value "free"
            (text :id "sr_f_t" :value "Free" :weight :bold))
          (option :id "sr_pro" :value "pro" :disabled lock-pro
            (hstack :id "sr_p_row" :gap 4 :align :center
              (text :id "sr_p_t" :value "Pro")
              (text :id "sr_p_b" :value "NEW" :size 10 :color :color/accent))))

        ;; RadioGroup: plain option nodes (macOS native .radioGroup) and rich primitive options
        (radio-group :id "rg_plain" :bind plan :direction :horizontal :accent :color/accent :on-change (call bumped)
          (option :id "rgp_free" :value "free" :label "Free")
          (option :id "rgp_team" :value "team" :label "Team" :disabled lock-pro))

        (radio-group :id "rg_rich" :bind plan-rich :direction :vertical :gap 10 :accent :color/accent :on-change (call bumped)
          (option :id "rgr_s" :value "starter"
            (hstack :id "rgr_s_row" :gap 6 :align :center
              (text :id "rgr_s_t" :value "Starter" :weight :semibold)
              (text :id "rgr_s_p" :value "$9" :size 12 :color :color/accent)))
          (option :id "rgr_e" :value "enterprise" :disabled true
            (text :id "rgr_e_t" :value "Enterprise")))

        ;; Select: plain option nodes (Picker .menu), icon options (Menu), rich options (Menu)
        (select :id "sel_p" :bind sel-plain :placeholder "Region" :on-change (call bumped)
          (option :id "sp_us" :value "us" :label "US")
          (option :id "sp_eu" :value "eu" :label "EU" :disabled lock-pro))

        (select :id "sel_i" :bind sel-icon :placeholder "Channel" :on-change (call bumped)
          (option :id "si_mail" :value "mail" :label "Email" :icon :icon/info)
          (option :id "si_star2" :value "star" :label "Priority" :icon :icon/star :disabled true))

        (select :id "sel_r" :bind sel-rich :placeholder "Theme" :on-change (call bumped)
          (option :id "sr_dark" :value "dark"
            (hstack :id "sr_d_row" :gap 6 :align :center
              (text :id "sr_d_t" :value "Dark")
              (text :id "sr_d_tag" :value "OLED" :size 10 :color :color/accent)))
          (option :id "sr_light" :value "light" :disabled lock-pro
            (text :id "sr_l_t" :value "Light")))

        ;; Disclosure with custom disclosure-header primitive subtree
        (disclosure :id "faq" :bind faq-open :gap 8 :on-change (call bumped)
          (disclosure-header :id "faq_hdr" :gap 8 :padding 8 :bg :color/card :radius 10 :accent :color/accent
            (text :id "faq_title" :value "Billing FAQ" :weight :semibold)
            (text :id "faq_count" :value "3" :size 11 :color :color/accent))
          (text :id "faq_body" :value "Invoices are sent monthly."))

        ;; Tabs with per-tab visual override props (compile-safe under Swift 6)
        (tabs :id "styled_tabs" :bind active-tab :position :top :accent :color/accent
          (tab :id "tab_a" :value "a" :label "Alpha" :icon :icon/star :weight :bold :size 15 :color :color/ink :accent :color/accent
            (text :id "tab_a_body" :value "Alpha panel"))
          (tab :id "tab_b" :value "b" :label "Beta" :font :rounded
            (text :id "tab_b_body" :value "Beta panel")))))))
"##;

    let app = parse_app(source).expect("parse hybrid controls");
    let bundle = compile_swiftui(&app).expect("compile hybrid controls");
    let home = &bundle.files["HomeView.swift"];
    let layout = &bundle.files["RefinelLayout.swift"];

    // Toggle uses native switch style (macOS defaults to checkbox otherwise)
    assert!(home.contains(".toggleStyle(.switch)"));
    // Checkbox native macOS style + iOS fallback
    assert!(home.contains(".toggleStyle(.checkbox)"));
    assert!(home.contains("checkmark.square.fill"));

    // Stepper rich children keep live value display
    assert!(home.contains("Text(\"\\(qty)\")"));
    assert!(home.contains(".monospacedDigit()"));

    // Select uses native Menu with .disabled for icon/rich options, Picker(.menu) for plain
    assert!(home.contains("Menu {"));
    assert!(home.contains(".pickerStyle(.menu)"));
    assert!(home.contains(".disabled(lockPro)"));
    assert!(home.contains(".disabled(true)"));

    // Segmented uses native Picker(.segmented) for text-only & icon-only, hybrid HStack for mixed/rich
    assert!(home.contains(".pickerStyle(.segmented)"));
    assert!(home.contains(
        "accessibilityAddTraits((segMixed == \"all\") ? [.isButton, .isSelected] : .isButton)"
    ));
    assert!(home.contains(
        "accessibilityAddTraits((segRich == \"free\") ? [.isButton, .isSelected] : .isButton)"
    ));

    // RadioGroup uses native macOS .radioGroup for plain, accessible rows for rich
    assert!(home.contains(".pickerStyle(.radioGroup)"));
    assert!(home.contains(
        "accessibilityAddTraits((planRich == \"starter\") ? [.isButton, .isSelected] : .isButton)"
    ));

    // Disclosure uses native DisclosureGroup with custom disclosure-header label
    assert!(home.contains("DisclosureGroup(isExpanded:"));
    assert!(home.contains("\"Billing FAQ\""));
    assert!(!layout.contains("RefinelDisclosureChevron"));

    // Tabs render a custom identifiable header on macOS (shared with Compose/Studio semantics)
    assert!(home.contains(".id(\"tab_a\")"));
    assert!(home.contains(".id(\"tab_b\")"));
    assert!(home.contains("Button(action: { __refinelTabBinding_"));

    swiftc_typecheck_bundle(&bundle.files, "hybrid_native_controls");
    swiftc_typecheck_bundle_ios(&bundle.files, "hybrid_native_controls");
}

#[test]
fn compile_swiftui_decomposed_all_ten_widgets_and_spinner_arc_macos_and_ios() {
    let mut source = r##"
(app DecomposedSwiftApp
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :ink    :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (state flag :bool false)
    (state agreed :bool true)
    (state prog :float 0.45)
    (state seg :string "a")
    (state qty :int 3)
    (state choice :string "x")
    (state open-faq :bool false)
    (state tab :string "t1")
    (state lock :bool false)
    (state bumps :int 0)

    (action on-bump [] (set! bumps (+ bumps 1)))

    (view
      (vstack :id "root" :scroll :vertical :gap 12 :padding 16
        (toggle :id "w_toggle" :label "Alerts" :bind flag :accent :color/accent :on-change (call on-bump))
        (checkbox :id "w_checkbox" :label "Agree" :bind agreed :accent :color/accent :disabled lock)
        (progress :id "w_progress" :value prog :max 1.0 :accent :color/accent)
        (spinner :id "w_spinner" :size 28 :color :color/accent)
        (segmented :id "w_segmented" :bind seg :accent :color/accent
          (option :id "seg_a" :value "a" :label "A")
          (option :id "seg_b" :value "b" :label "B"))
        (stepper :id "w_stepper" :label "Qty" :bind qty :min 0 :max 10 :step 1 :disabled lock)
        (radio-group :id "w_radio" :bind choice :direction :vertical :accent :color/accent
          (option :id "rad_x" :value "x" :label "X")
          (option :id "rad_y" :value "y" :label "Y"))
        (disclosure :id "w_disclosure" :label "More" :bind open-faq :accent :color/accent
          (text :id "disc_txt" :value "Details"))
        (tabs :id "w_tabs" :bind tab :position :top :accent :color/accent
          (tab :id "tab_1" :value "t1" :label "One"
            (text :id "tab_1_t" :value "Body 1"))
          (tab :id "tab_2" :value "t2" :label "Two"
            (text :id "tab_2_t" :value "Body 2")))
        (link :id "w_link" :url "https://example.com" :label "Docs" :color :color/accent)))))
"##
    .to_string();

    for id in [
        "w_toggle",
        "w_checkbox",
        "w_progress",
        "w_spinner",
        "w_segmented",
        "w_stepper",
        "w_radio",
        "w_disclosure",
        "w_tabs",
        "w_link",
    ] {
        source = refinel_core::apply_rewrites(
            &source,
            &[refinel_core::RewriteOp::DecomposeNode {
                node_id: id.to_string(),
            }],
        )
        .unwrap_or_else(|e| panic!("decompose {id} failed: {e}"));
    }

    let app = parse_app(&source).expect("parse decomposed app");
    let bundle = compile_swiftui(&app).expect("compile decomposed app");
    let home = &bundle.files["HomeView.swift"];
    let layout = &bundle.files["RefinelLayout.swift"];

    // Decomposed spinner uses rounded partial-border arc mask instead of flat Rectangle bars
    assert!(layout.contains("struct RefinelBorderSideMask: Shape"));
    assert!(
        home.contains("RefinelBorderSideMask(top: true, right: true, bottom: false, left: false)"),
        "expected rounded spinner arc mask in:\n{home}"
    );

    swiftc_typecheck_bundle(&bundle.files, "decomposed_all_ten");
    swiftc_typecheck_bundle_ios(&bundle.files, "decomposed_all_ten");
}

#[test]
fn compiles_phase_2b_expressiveness_features_and_typechecks() {
    let source = r##"
(app Phase2B
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :surface :light "#FFFFFF" :dark "#1C1C1E")
    (color :ink :light "#111827" :dark "#F9FAFB")
    (space :s8 8)
    (radius :r12 12))
  (screen Home
    (state active :bool false)
    (state clipped :bool true)
    (state show-a :bool true)
    (state open-sheet :bool false)
    (state open-dialog :bool false)
    (state tab :string "one")
    (state choice :string "x")
    (action toggle-active []
      (set! active (not active)))
    (action flip-branch []
      (set! show-a (not show-a)))
    (view
      (vstack :id "root" :gap 12 :padding 16 :ignores-safe-area :top
        (box :id "card" :bg :color/surface :clip true :shadow-spread 4 :shadow-blur 8 :shadow-x 0 :shadow-y 2 :border 1 :border-color :color/ink :margin 8 :rotate 5 :offset-x 10 :offset-y -6 :transition-duration 250 :transition-easing :ease-in-out
          (when :on active :opacity 0.7 :offset-x 20 :shadow-spread -2)
          (text :id "t1" :value "hello's world" :text-transform :capitalize :on-tap (call toggle-active)))
        (box :id "dyn_clip" :clip clipped
          (text :id "t_dyn" :value "Clipped" :text-transform :uppercase
            (span :id "sp1" :value " sub" :text-transform :lowercase)))
        (icon :id "ic_star" :icon :icon/star :size 28 :color :color/accent :padding 4 :bg :color/surface :radius :radius/r12 :clip true :shadow-spread 2 :border 1 :border-color :color/accent :margin 4 :blur 1 :opacity 0.9 :scale 1.1 :rotate 15 :offset-x 2 :offset-y 3 :z-index 2 :on-tap (call toggle-active) :a11y-label "Favorite")
        (button :id "btn_icon" :label "tap me" :icon :icon/star :color :color/accent :text-transform :uppercase :on-tap (call flip-branch))
        (link :id "lnk_icon" :url "https://example.com" :label "read more" :icon :icon/star :color :color/accent :text-transform :capitalize)
        (if :id "if_branch" :transition :fade :duration 200 show-a
          (text :id "branch_a" :value "Branch A")
          (text :id "branch_b" :value "Branch B"))
        (grid :id "g1" :columns 2 :gap 8 :bg :color/surface :clip true :shadow-spread 3 :border 1 :border-color :color/ink :on-tap (call toggle-active)
          (text :id "g_item" :value "Grid cell"))
        (tabs :id "tabs1" :bind tab
          (tab :id "tab1" :value "one" :label "first tab" :text-transform :uppercase
            (text :id "tab1_body" :value "One"))
          (tab :id "tab2" :value "two" :label "second tab"
            (text :id "tab2_body" :value "Two")))
        (radio-group :id "rg1" :bind choice
          (option :id "rg_opt1" :value "x" :label "option x" :text-transform :capitalize))
        (sheet :id "sh1" :bind open-sheet :max-height 420 :backdrop-blur 12 :opacity 0.95 :border 1 :border-color :color/ink :shadow-spread 4 :clip true
          (text :id "sh_txt" :value "Sheet"))
        (dialog :id "dlg1" :bind open-dialog :max-height 320 :backdrop-blur 8 :opacity 0.98 :shadow-spread 6 :border 1 :border-color :color/ink :clip true
          (text :id "dlg_txt" :value "Dialog"))))))
"##;

    let app = parse_app(source).expect("parse phase2b app");
    let bundle = compile_swiftui(&app).expect("compile phase2b app");
    let home = &bundle.files["HomeView.swift"];
    let icons = &bundle.files["RefinelIcons.swift"];
    let layout = &bundle.files["RefinelLayout.swift"];

    // 1. clip (even at radius 0, before shadow) & offset after rotationEffect
    assert!(layout.contains("struct RefinelConditionalClipModifier"));
    let rot_pos = home
        .find(".rotationEffect(.degrees(5))")
        .expect("rotate emitted");
    let off_pos = home[rot_pos..]
        .find(".offset(x: 20, y: -6)")
        .map(|i| rot_pos + i)
        .expect("active branch offset emitted");
    assert!(off_pos > rot_pos, "offset must come after rotationEffect");
    assert!(
        home.contains(".offset(x: 10, y: -6)"),
        "base branch offset emitted"
    );
    assert!(home.contains("RefinelConditionalClipModifier(enabled: clipped"));

    // 2. Standalone icon node & RefinelVectorIcon filled/color support
    assert!(icons.contains("struct RefinelVectorIconShape"));
    assert!(icons.contains("var color: Color = .primary"));
    assert!(icons.contains("context.fill(scaled, with: .color(color))"));
    assert!(icons.contains("lineCap: .round"));
    assert!(icons.contains("lineJoin: .round"));
    assert!(
        home.contains(
            "RefinelVectorIcon(name: \"star\", size: 28, color: RefinelTokens.colorAccent"
        )
    );

    // 3. shadow-spread (negative/positive/dynamic)
    assert!(
        home.contains(".padding(-CGFloat(-2))"),
        "active branch negative spread"
    );
    assert!(
        home.contains(".padding(-CGFloat(4))"),
        "base branch positive spread"
    );
    assert!(home.contains(".blur(radius: CGFloat(8))"));

    // 4. when state transition interpolation
    assert!(home.contains(
        ".animation(Animation.timingCurve(0.65, 0, 0.35, 1, duration: 0.25), value: active)"
    ));

    // 5. 2-branch if transition
    let if_pos = home.find("if showA {").expect("if branch emitted");
    let else_pos = home[if_pos..]
        .find("} else {")
        .expect("else branch emitted");
    assert!(home[if_pos..if_pos + else_pos].contains(".transition(.opacity)"));
    assert!(home[if_pos + else_pos..].contains(".transition(.opacity)"));

    // 6. text-transform helper & applications
    assert!(layout.contains("public func refinelApplyTextTransform("));
    assert!(layout.contains("scalar != \"'\""));
    assert!(home.contains("refinelApplyTextTransform(\"hello's world\", \"capitalize\")"));
    assert!(home.contains("refinelApplyTextTransform(\"Clipped\", \"uppercase\")"));
    assert!(home.contains("refinelApplyTextTransform(\" sub\", \"lowercase\")"));
    assert!(home.contains("refinelApplyTextTransform(\"tap me\", \"uppercase\")"));
    assert!(home.contains("refinelApplyTextTransform(\"read more\", \"capitalize\")"));
    assert!(home.contains("refinelApplyTextTransform(\"first tab\", \"uppercase\")"));
    assert!(home.contains("refinelApplyTextTransform(\"option x\", \"capitalize\")"));

    // 7. ignores-safe-area & dialog modifier order (clip -> shadow -> border) & text on-tap
    assert!(home.contains(".ignoresSafeArea(.all, edges: .top)"));
    let dlg_pos = home.find("\"dlg1\"").expect("dialog emitted");
    let dlg_clip = home[..dlg_pos].rfind(".clipShape(").expect("dialog clip");
    let dlg_shadow = home[dlg_clip..dlg_pos]
        .find(".padding(-CGFloat(6))")
        .expect("dialog shadow spread");
    let dlg_border = home[dlg_clip..dlg_pos]
        .find(".strokeBorder(")
        .expect("dialog border");
    assert!(
        dlg_shadow < dlg_border,
        "dialog shadow must come before border"
    );
    assert!(home.contains(".onTapGesture {"));

    swiftc_typecheck_bundle(&bundle.files, "phase_2b_expressiveness");
    swiftc_typecheck_bundle_ios(&bundle.files, "phase_2b_expressiveness");
}

#[test]
fn compiles_ignores_safe_area_variants_and_icon_only_defaults() {
    for (kw, expected) in [
        ("true", ".ignoresSafeArea(.all, edges: .all)"),
        (":all", ".ignoresSafeArea(.all, edges: .all)"),
        (":bottom", ".ignoresSafeArea(.all, edges: .bottom)"),
        (":horizontal", ".ignoresSafeArea(.all, edges: .horizontal)"),
        (":vertical", ".ignoresSafeArea(.all, edges: .vertical)"),
    ] {
        let source = format!(
            r##"
(app SafeAreaTest
  (screen Home
    (view
      (vstack :id "root" :ignores-safe-area {kw}
        (icon :id "ic" :icon :icon/heart)))))
"##
        );
        let app = parse_app(&source).expect("parse safe area app");
        let bundle = compile_swiftui(&app).expect("compile safe area app");
        let home = &bundle.files["HomeView.swift"];
        assert!(
            home.contains(expected),
            "expected `{expected}` for `{kw}` in:\n{home}"
        );
        // Default icon size is 24 and default color is .primary.
        assert!(home.contains("RefinelVectorIcon(name: \"heart\", size: 24, color: .primary"));
    }

    let source_false = r##"
(app SafeAreaFalse
  (screen Home
    (view
      (vstack :id "root" :ignores-safe-area false
        (text :id "t" :value "hi")))))
"##;
    let app = parse_app(source_false).expect("parse");
    let bundle = compile_swiftui(&app).expect("compile");
    assert!(!bundle.files["HomeView.swift"].contains(".ignoresSafeArea("));
}

#[test]
fn swiftui_clip_dialog_blur_and_nested_when_animation_regressions() {
    let src = r##"
(app SwiftReviewFixes
  (screen Home
    (state a :bool false)
    (state b :bool false)
    (state show-dlg :bool false)
    (view
      (vstack :id "root" :gap 8
        (box :id "radius_only" :radius 12 :bg "#EEEEEE"
          (text :id "ro_t" :value "free"))
        (box :id "radius_clip_false" :radius 12 :clip false :bg "#DDDDDD"
          (text :id "rcf_t" :value "unclipped"))
        (box :id "nested_when" :padding 8 :transition-duration 250 :transition-easing :ease-out
          (when :on a :padding 16)
          (when :compact b :opacity 0.5)
          (text :id "nw_t" :value "nested"))
        (dialog :id "blur_dlg" :bind show-dlg :backdrop-blur 12
          (text :id "bd_t" :value "glass"))))))
"##;
    let bundle = compile_swiftui(&parse_app(src).unwrap()).unwrap();
    let home = &bundle.files["HomeView.swift"];

    // 1. Container with radius only or explicit `:clip false` uses rounded background without `.clipShape`.
    assert!(
        home.contains("in: RoundedRectangle(cornerRadius: 12, style: .continuous)"),
        "expected rounded background shape without clipping children:\n{home}"
    );
    assert!(
        !home.contains(".clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))"),
        "containers with radius only or :clip false must not emit clipShape:\n{home}"
    );

    // 2. Dialog with `:backdrop-blur > 0` and no `:bg` must not cover material with opaque white/dark background.
    let dlg_pos = home.find("\"blur_dlg\"").expect("blur_dlg emitted");
    let dlg_start = home[..dlg_pos].rfind("if showDlg").unwrap_or(0);
    let dlg_slice = &home[dlg_start..dlg_pos];
    assert!(
        dlg_slice.contains(".thinMaterial"),
        "expected blur material in dialog:\n{dlg_slice}"
    );
    assert!(
        !dlg_slice.contains("dynamicColor(light: \"#FFFFFF\", dark: \"#1C1C1E\")"),
        "opaque default bg must not overwrite dialog blur material:\n{dlg_slice}"
    );

    // 3. Nested `when` emits `.animation(...)` for BOTH outer and inner conditions.
    assert!(
        home.contains("value: a)"),
        "expected animation for outer when condition `a`:\n{home}"
    );
    assert!(
        home.matches("Animation.timingCurve(0.33, 1, 0.68, 1, duration: 0.25)")
            .count()
            >= 3,
        "expected animations for outer and inner nested when branches:\n{home}"
    );

    swiftc_typecheck_bundle(&bundle.files, "swiftui_review_fixes");
}
