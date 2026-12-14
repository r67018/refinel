use refinel_core::{CompileError, TargetCompiler, TargetId, parse_app};
use refinel_target_compose::{ComposeCompiler, compile_compose};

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
fn compiles_counter_example_to_unstyled_jetpack_compose() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    let compiler = ComposeCompiler;
    assert_eq!(compiler.target(), TargetId::Compose);

    let bundle = compiler.compile(&app).expect("compose compile should succeed");
    assert_eq!(bundle.target, "compose");
    assert_eq!(bundle.permissions, vec!["clipboard/copy"]);
    assert!(bundle.files.contains_key("RefinelTokens.kt"));
    assert!(bundle.files.contains_key("RefinelCapabilities.kt"));
    assert!(bundle.files.contains_key("HomeScreen.kt"));
    assert!(bundle.files.contains_key("CounterApp.kt"));

    let tokens = &bundle.files["RefinelTokens.kt"];
    assert!(tokens.contains("isSystemInDarkTheme()"));
    assert!(tokens.contains("val colorBg: Color"));
    assert!(tokens.contains("\"#F8FAFC\""));
    assert!(tokens.contains("\"#0F172A\""));
    assert!(tokens.contains("val spaceSm: Dp = 8.dp"));
    assert!(tokens.contains("val spaceMd: Dp = 16.dp"));
    assert!(tokens.contains("val spaceLg: Dp = 24.dp"));
    assert!(tokens.contains("val radiusMd: Dp = 12.dp"));

    let caps = &bundle.files["RefinelCapabilities.kt"];
    assert!(caps.contains("ClipboardManager"));
    assert!(caps.contains("ClipData.newPlainText(\"refinel\", text)"));

    let screen = &bundle.files["HomeScreen.kt"];
    // State & coroutine wiring
    assert!(screen.contains("var count by remember { mutableStateOf<Int>(0) }"));
    assert!(screen.contains("var copied by remember { mutableStateOf<Boolean>(false) }"));
    assert!(screen.contains("var memo by remember { mutableStateOf<String>(\"\") }"));
    assert!(screen.contains("val coroutineScope = rememberCoroutineScope()"));
    assert!(screen.contains("fun increment()"));
    assert!(screen.contains("suspend fun copyCount()"));
    assert!(screen.contains("coroutineScope.launch { copyCount() }"));

    // Section 6: bare unstyled controls (ZERO Material default chrome)
    assert!(!screen.contains("androidx.compose.material"));
    assert!(!screen.contains("Button("));
    assert!(!screen.contains("\n    TextField("));
    assert!(screen.contains("BasicText("));
    assert!(screen.contains("BasicTextField("));
    assert!(screen.contains("decorationBox = { innerTextField ->"));
    assert!(screen.contains(".padding(horizontal = 16.dp, vertical = 10.dp)"));
    assert!(screen.contains(".padding(horizontal = 12.dp, vertical = 10.dp)"));
    assert!(screen.contains(".clip(RoundedCornerShape(RefinelTokens.radiusMd))"));
    assert!(screen.contains(".clickable { increment() }"));

    // Layouts, testTags, and conditional keys
    assert!(screen.contains("Column("));
    assert!(screen.contains("verticalArrangement = Arrangement.spacedBy(RefinelTokens.spaceMd)"));
    assert!(screen.contains("Row("));
    assert!(screen.contains("horizontalArrangement = Arrangement.spacedBy(RefinelTokens.spaceSm)"));
    assert!(screen.contains(".testTag(\"home\")"));
    assert!(screen.contains(".testTag(\"title\")"));
    assert!(screen.contains(".testTag(\"memo_input\")"));
    assert!(screen.contains(".testTag(\"inc_btn\")"));
    assert!(screen.contains(".testTag(\"copy_btn\")"));
    assert!(screen.contains("key(\"copied_notice\")"));
}

#[test]
fn omits_capabilities_file_when_none_declared() {
    let source = r##"
(app PlainApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#000000"))
  (screen Main
    (state name :string "Refinel")
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "greeting" :value (str "Hello " name))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_compose(&app).expect("compile should succeed");

    assert!(!bundle.files.contains_key("RefinelCapabilities.kt"));
    assert!(bundle.permissions.is_empty());
    let screen = &bundle.files["MainScreen.kt"];
    assert!(!screen.contains("LocalContext"));
    assert!(!screen.contains("rememberCoroutineScope"));
}

#[test]
fn supports_native_capabilities_and_custom_fonts_and_explicit_padding() {
    let source = r##"
(app NativeApp
  (capabilities
    (use haptics/impact)
    (use biometrics/authenticate))
  (tokens
    (color :bg :light "#FFFFFF" :dark "#111111")
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (space :md 16)
    (radius :sm 8))
  (screen Vault
    (state note :string "")
    (action unlock [reason :string]
      (do
        (haptics/impact "medium")
        (await (biometrics/authenticate reason))))
    (view
      (vstack :id "root" :padding :space/md :bg :color/bg
        (text-field :id "note_input" :bind note :placeholder "Secret"
                    :font "Inter" :bg "#EEEEEE" :padding 14 :radius :radius/sm)
        (button :id "unlock_btn" :label "Unlock" :padding 20 :bg :color/accent
                :on-tap (call unlock "Verify identity"))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_compose(&app).expect("compile should succeed");

    assert_eq!(
        bundle.permissions,
        vec!["haptics/impact", "biometrics/authenticate"]
    );
    let caps = &bundle.files["RefinelCapabilities.kt"];
    assert!(caps.contains("object RefinelHaptics"));
    assert!(caps.contains("object RefinelBiometrics"));
    assert!(!caps.contains("object RefinelClipboard"));

    let screen = &bundle.files["VaultScreen.kt"];
    assert!(screen.contains("FontFamily(Typeface.create(\"Inter\", Typeface.NORMAL))"));
    assert!(screen.contains(".padding(14.dp)"));
    assert!(screen.contains(".padding(20.dp)"));
    assert!(screen.contains("RefinelHaptics.impact(context, \"medium\")"));
    assert!(screen.contains("RefinelBiometrics.authenticate(context, reason)"));
}

#[test]
fn registers_and_dispatches_via_compiler_registry() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    let mut registry = refinel_core::CompilerRegistry::new();
    registry.register(ComposeCompiler);
    let bundle = registry
        .compile_by_name("jetpack-compose", &app)
        .expect("registry should dispatch compose aliases");
    assert_eq!(bundle.target, "compose");
    assert!(bundle.files.contains_key("HomeScreen.kt"));
}

#[test]
fn rejects_invalid_app_before_codegen() {
    let source = r##"
(app BrokenApp
  (capabilities
    (use unknown/cap))
  (screen Main
    (view
      (vstack :id "root"
        (text :id "t" :value "hi")))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let err = compile_compose(&app).expect_err("unknown capability must fail verification");
    assert!(matches!(err, CompileError::VerificationFailed(_)));
}

#[test]
fn maps_abstract_icons_to_material_symbols() {
    let source = r##"
(app IconComposeApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "notice" :value "AI Ready" :icon :icon/sparkles)
        (button :id "copy_btn" :label "Copy" :icon :icon/copy :bg :color/primary :color :color/on-accent)))))
"##;
    let app = parse_app(source).unwrap();
    let bundle = compile_compose(&app).expect("compose icon compilation should succeed");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("import androidx.compose.material.icons.Icons"));
    assert!(screen.contains("import androidx.compose.material.icons.rounded.ContentCopy"));
    assert!(screen.contains("import androidx.compose.material.icons.rounded.AutoAwesome"));
    assert!(screen.contains("Icon(Icons.Rounded.ContentCopy, contentDescription = null"));
    assert!(screen.contains("Icon(Icons.Rounded.AutoAwesome, contentDescription = null"));
    assert!(screen.contains("Row("));
}
