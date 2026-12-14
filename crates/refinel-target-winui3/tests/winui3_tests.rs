use refinel_core::{CompileError, TargetCompiler, TargetId, parse_app};
use refinel_target_winui3::{WinUi3Compiler, compile_winui3};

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
fn compiles_counter_example_to_unstyled_winui3() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    let compiler = WinUi3Compiler;
    assert_eq!(compiler.target(), TargetId::WinUi3);

    let bundle = compiler.compile(&app).expect("winui3 compile should succeed");
    assert_eq!(bundle.target, "winui3");
    assert_eq!(bundle.permissions, vec!["clipboard/copy"]);
    assert!(bundle.files.contains_key("RefinelTokens.cs"));
    assert!(bundle.files.contains_key("RefinelCapabilities.cs"));
    assert!(bundle.files.contains_key("HomePage.xaml"));
    assert!(bundle.files.contains_key("HomePage.xaml.cs"));

    let tokens = &bundle.files["RefinelTokens.cs"];
    assert!(tokens.contains("public static Color HexColor(string hex)"));
    assert!(tokens.contains("public static Color DynamicColor(string lightHex, string darkHex)"));
    assert!(tokens.contains("public const double SpaceSm = 8;"));
    assert!(tokens.contains("public const double SpaceMd = 16;"));
    assert!(tokens.contains("public const double SpaceLg = 24;"));
    assert!(tokens.contains("public const double RadiusMd = 12;"));

    let caps = &bundle.files["RefinelCapabilities.cs"];
    assert!(
        caps.contains("Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(dataPackage);")
    );

    let xaml = &bundle.files["HomePage.xaml"];
    // Minimal unstyled control templates with zero default WinUI chrome inside single ResourceDictionary
    assert!(xaml.contains("<Page.Resources>\n        <ResourceDictionary>"));
    assert!(xaml.contains("x:Key=\"RefinelPlainButtonStyle\""));
    assert!(xaml.contains("x:Key=\"RefinelPlainTextBoxStyle\""));
    assert!(xaml.contains("<ControlTemplate TargetType=\"Button\">"));
    assert!(xaml.contains("<ControlTemplate TargetType=\"TextBox\">"));
    assert!(xaml.contains("PlaceholderTextContentPresenter"));
    assert!(xaml.contains("BorderThickness=\"0\""));

    // Theme dictionaries for light & dark colors
    assert!(xaml.contains("<ResourceDictionary x:Key=\"Light\">"));
    assert!(xaml.contains("<ResourceDictionary x:Key=\"Dark\">"));
    assert!(xaml.contains("x:Key=\"RefinelColorBgBrush\" Color=\"#F8FAFC\""));
    assert!(xaml.contains("x:Key=\"RefinelColorBgBrush\" Color=\"#0F172A\""));

    // Explicit layout, control styles, and node x:Names
    assert!(xaml.contains("<StackPanel x:Name=\"home\" Orientation=\"Vertical\" Spacing=\"16\" Padding=\"24\""));
    assert!(xaml.contains("<TextBlock x:Name=\"title\""));
    assert!(xaml.contains("<TextBox x:Name=\"memo_input\" Style=\"{StaticResource RefinelPlainTextBoxStyle}\""));
    assert!(xaml.contains("Padding=\"12,10,12,10\""));
    assert!(xaml.contains("<Grid x:Name=\"copied_notice\">"));
    assert!(xaml.contains("<Grid x:Name=\"badge\""));
    assert!(xaml.contains("<StackPanel x:Name=\"buttons\" Orientation=\"Horizontal\" Spacing=\"8\""));
    assert!(xaml.contains("<Button x:Name=\"inc_btn\" Style=\"{StaticResource RefinelPlainButtonStyle}\""));
    assert!(xaml.contains("Padding=\"16,10,16,10\""));
    assert!(xaml.contains("CornerRadius=\"12\""));
    assert!(xaml.contains("<Button x:Name=\"copy_btn\" Style=\"{StaticResource RefinelPlainButtonStyle}\""));

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert!(cs.contains("private int _count = 0;"));
    assert!(cs.contains("private bool _copied = false;"));
    assert!(cs.contains("private string _memo = \"\";"));
    assert!(cs.contains("private void Increment()"));
    assert!(cs.contains("private async Task CopyCountAsync()"));
    assert!(cs.contains("await RefinelClipboard.CopyAsync($\"{_count}\");"));
    assert!(cs.contains("private void OnIncBtnClick(object sender, RoutedEventArgs e)"));
    assert!(cs.contains("private async void OnCopyBtnClick(object sender, RoutedEventArgs e)"));
    assert!(cs.contains("private void OnMemoInputTextChanged(object sender, TextChangedEventArgs e)"));
    assert!(cs.contains("title.Text = $\"Count: {_count}\";"));
    assert!(cs.contains("badge.Visibility = condCopiedNotice ? Visibility.Visible : Visibility.Collapsed;"));
}

#[test]
fn omits_capabilities_file_when_none_declared() {
    let source = r##"
(app SimpleWin
  (tokens
    (color :bg :light "#FFFFFF" :dark "#000000"))
  (screen Main
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "hello" :value "Hello & <WinUI>")))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_winui3(&app).expect("compile should succeed");

    assert!(!bundle.files.contains_key("RefinelCapabilities.cs"));
    assert!(bundle.permissions.is_empty());
    let xaml = &bundle.files["MainPage.xaml"];
    assert!(xaml.contains("Text=\"Hello &amp; &lt;WinUI&gt;\""));
}

#[test]
fn supports_native_capabilities_rgba_hex_and_text_with_bg() {
    let source = r##"
(app SecureWin
  (capabilities
    (use haptics/impact)
    (use biometrics/authenticate))
  (tokens
    (color :badge :light "#11223380" :dark "#445566CC")
    (radius :pill 99))
  (screen Lock
    (action verify [msg :string]
      (do
        (haptics/impact "heavy")
        (await (biometrics/authenticate msg))))
    (view
      (box :id "root"
        (text :id "pill" :value "Locked" :bg :color/badge :radius :radius/pill :padding 8 :font "Inter")
        (button :id "unlock" :label "Unlock" :on-tap (call verify "Confirm"))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_winui3(&app).expect("compile should succeed");

    assert_eq!(
        bundle.permissions,
        vec!["haptics/impact", "biometrics/authenticate"]
    );
    let caps = &bundle.files["RefinelCapabilities.cs"];
    assert!(caps.contains("public static class RefinelHaptics"));
    assert!(caps.contains("public static class RefinelBiometrics"));
    assert!(!caps.contains("RefinelClipboard"));

    let xaml = &bundle.files["LockPage.xaml"];
    // #RRGGBBAA converted to XAML #AARRGGBB
    assert!(xaml.contains("Color=\"#80112233\""));
    assert!(xaml.contains("Color=\"#CC445566\""));
    assert!(xaml.contains("<Border x:Name=\"pill_container\""));
    assert!(xaml.contains("FontFamily=\"Inter\""));
}

#[test]
fn registers_and_dispatches_via_compiler_registry() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    let mut registry = refinel_core::CompilerRegistry::new();
    registry.register(WinUi3Compiler);
    let bundle = registry
        .compile_by_name("winui", &app)
        .expect("registry should dispatch winui3 aliases");
    assert_eq!(bundle.target, "winui3");
    assert!(bundle.files.contains_key("HomePage.xaml"));
    assert!(bundle.files.contains_key("HomePage.xaml.cs"));
}

#[test]
fn rejects_invalid_app_before_codegen() {
    let source = r##"
(app BrokenWin
  (screen Main
    (view
      (vstack
        (text :id "t" :value "missing parent id")))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let err = compile_winui3(&app).expect_err("missing node id must fail verification");
    assert!(matches!(err, CompileError::VerificationFailed(_)));
}

#[test]
fn maps_abstract_icons_to_fluent_font_icons() {
    let source = r##"
(app IconWinApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (state count :int 1)
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "status" :value "Info" :icon :icon/info)
        (button :id "copy_btn" :label (str "Copy " count) :icon :icon/copy :bg :color/primary :color :color/on-accent)))))
"##;
    let app = parse_app(source).unwrap();
    let bundle = compile_winui3(&app).expect("winui3 icon compilation should succeed");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    assert!(xaml.contains("FontIcon FontFamily=\"Segoe Fluent Icons\" Glyph=\"&#xE8C8;\""));
    assert!(xaml.contains("FontIcon FontFamily=\"Segoe Fluent Icons\" Glyph=\"&#xE946;\""));
    assert!(xaml.contains("x:Name=\"copy_btn_label\""));
    assert!(cs.contains("copy_btn_label.Text = $\"Copy {_count}\";"));
}
