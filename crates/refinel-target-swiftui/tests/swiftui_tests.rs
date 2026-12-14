use refinel_core::{CompileError, CompilerRegistry, TargetCompiler, TargetId, parse_app};
use refinel_target_swiftui::{SwiftUiCompiler, compile_swiftui};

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
    assert!(home.contains("VStack(alignment: .center, spacing: RefinelTokens.spaceMd)"));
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
        .find(".frame(maxWidth: .infinity, maxHeight: .infinity)")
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
