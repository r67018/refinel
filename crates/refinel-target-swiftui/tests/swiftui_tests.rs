use refinel_core::{CompileError, CompilerRegistry, TargetCompiler, TargetId, parse_app};
use refinel_target_swiftui::{SwiftUiCompiler, compile_swiftui};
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
    assert!(home.contains("await RefinelClipboard.copy(\"\\(count)\")"));
    assert!(home.contains(".id(\"home\")"));
    assert!(home.contains(".id(\"memo_input\")"));
    assert!(home.contains(".id(\"copied_notice\")"));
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

fn swiftc_typecheck_bundle(files: &std::collections::BTreeMap<String, String>, label: &str) {
    if !std::path::Path::new("/usr/bin/swiftc").exists() {
        return;
    }
    let sdk_out = Command::new("/usr/bin/xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output();
    let Ok(sdk_out) = sdk_out else {
        return;
    };
    if !sdk_out.status.success() {
        return;
    }
    let sdk_path = String::from_utf8_lossy(&sdk_out.stdout).trim().to_string();
    if sdk_path.is_empty() {
        return;
    }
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
                    developer.join("Platforms/MacOSX.platform/Developer/usr/lib/swift/host/plugins")
                })
        })
        .filter(|path| path.is_dir());

    let tmp_dir: PathBuf = std::env::temp_dir().join(format!(
        "refinel_swiftui_typecheck_{}_{}",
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
        .arg("-module-cache-path")
        .arg(&module_cache)
        .arg("-sdk")
        .arg(&sdk_path);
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
        "swiftc -typecheck failed for {label}:\nSTDOUT:\n{}\nSTDERR:\n{}\n--- GENERATED FILES ---\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        files
            .iter()
            .map(|(k, v)| format!("=== {k} ===\n{v}"))
            .collect::<Vec<_>>()
            .join("\n")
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

    assert!(home.contains(".frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)"));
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
    assert!(home.contains(".frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)"));
    assert!(home.contains(".frame(minWidth: 120, maxWidth: 120, maxHeight: .infinity, alignment: .topLeading)"));
    assert!(home.contains(".frame(maxWidth: .infinity, minHeight: 80, maxHeight: 80, alignment: .topLeading)"));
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
    assert!(runtime.contains(".opacity(frame.opacity)"));
    assert!(runtime.contains(".offset(x: frame.x, y: frame.y)"));
    assert!(runtime.contains("private func solveU(_ targetX: Double) -> Double"));
    assert!(!runtime.contains("scaleEffect"));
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
        home.contains(".shadow(color: Color.black.opacity(Swift.min(Swift.max(Double(depth + 10) / 100.0, 0.0), 1.0)), radius: 12, x: 0, y: 4)"),
        "swiftui missing dynamic shadow:\n{home}"
    );
    assert!(!home.contains("Color.black.opacity(0), radius: 12"), "zero shadow should be omitted");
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
    assert!(home.contains(".onSubmit {"), "trigger-only text field should wire onSubmit:\n{home}");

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
        home.contains(".refinelPercentSize(widthPercent: 50, heightPercent: 25, alignment: .topLeading)"),
        "percent helper call missing:\n{home}"
    );
    assert!(
        home.contains(".frame(width: 120, alignment: .topLeading)")
            && home.contains(".refinelPercentSize(widthPercent: nil, heightPercent: 40, alignment: .topLeading)"),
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

    assert!(home.contains("LinearGradient("), "missing LinearGradient:\n{home}");
    assert!(home.contains(".regularMaterial") || home.contains(".thinMaterial"), "missing backdrop blur:\n{home}");
    assert!(home.contains(".blur(radius: 3)"), "missing blur:\n{home}");
    assert!(home.contains(".rotationEffect(.degrees(15))"), "missing rotationEffect:\n{home}");
    assert!(home.contains(".scaleEffect(1.15)"), "missing scaleEffect:\n{home}");
    assert!(home.contains("AttributedString"), "missing rich text AttributedString:\n{home}");
    assert!(home.contains(".tracking(CGFloat(0.8))"), "missing letter-spacing tracking:\n{home}");
    assert!(home.contains(".lineLimit(Swift.max(1, Int(3)))"), "missing max-lines lineLimit:\n{home}");
    assert!(home.contains("UnevenRoundedRectangle("), "missing per-corner UnevenRoundedRectangle:\n{home}");
    assert!(home.contains("__refinelHovered"), "missing hover tracking:\n{home}");
    assert!(home.contains("__refinelPressed"), "missing press tracking:\n{home}");
    assert!(home.contains("__refinelFocused"), "missing focus tracking:\n{home}");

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
    assert!(home.contains("minWidth: 180, maxWidth: 280"));
    assert!(home.contains(".refinelSizeConstraints(maxHeightPercent: 90"));
    assert!(home.contains(".aspectRatio(CGFloat("));

    swiftc_typecheck_bundle(&bundle.files, "responsive_grid_aspect_ratio");
}
