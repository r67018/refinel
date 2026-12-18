use refinel_core::{
    AnimationLoop, AnimationSpec, CompileError, TargetCompiler, TargetId, parse_app,
};
use refinel_target_winui3::{WinUi3Compiler, compile_winui3};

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
fn compiles_counter_example_to_unstyled_winui3() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    let compiler = WinUi3Compiler;
    assert_eq!(compiler.target(), TargetId::WinUi3);

    let bundle = compiler
        .compile(&app)
        .expect("winui3 compile should succeed");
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
    assert!(xaml.contains("Property=\"BorderThickness\" Value=\"0\""));
    assert!(xaml.contains("BorderThickness=\"{TemplateBinding BorderThickness}\""));

    // Theme dictionaries for light & dark colors
    assert!(xaml.contains("<ResourceDictionary x:Key=\"Light\">"));
    assert!(xaml.contains("<ResourceDictionary x:Key=\"Dark\">"));
    assert!(xaml.contains("x:Key=\"RefinelColorBgBrush\" Color=\"#F8FAFC\""));
    assert!(xaml.contains("x:Key=\"RefinelColorBgBrush\" Color=\"#0F172A\""));

    // Explicit layout, control styles, and node x:Names
    assert!(xaml.contains(
        "<StackPanel x:Name=\"home\" Orientation=\"Vertical\" Spacing=\"16\" Padding=\"24\""
    ));
    assert!(xaml.contains("<TextBlock x:Name=\"title\""));
    assert!(xaml.contains(
        "<TextBox x:Name=\"memo_input\" Style=\"{StaticResource RefinelPlainTextBoxStyle}\""
    ));
    assert!(xaml.contains("Padding=\"12,10,12,10\""));
    assert!(xaml.contains("<Grid x:Name=\"copied_notice\">"));
    assert!(xaml.contains("<Grid x:Name=\"badge\""));
    assert!(
        xaml.contains("<StackPanel x:Name=\"buttons\" Orientation=\"Horizontal\" Spacing=\"8\"")
    );
    assert!(
        xaml.contains(
            "<Button x:Name=\"inc_btn\" Style=\"{StaticResource RefinelPlainButtonStyle}\""
        )
    );
    assert!(xaml.contains("Padding=\"16,10,16,10\""));
    assert!(xaml.contains("CornerRadius=\"12\""));
    assert!(xaml.contains(
        "<Button x:Name=\"copy_btn\" Style=\"{StaticResource RefinelPlainButtonStyle}\""
    ));

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert!(cs.contains("private int _count = 0;"));
    assert!(cs.contains("private bool _copied = false;"));
    assert!(cs.contains("private string _memo = \"\";"));
    assert!(cs.contains("private void Increment()"));
    assert!(cs.contains("private async Task CopyCountAsync()"));
    assert!(cs.contains("await RefinelClipboard.CopyAsync($\"{_count}\");"));
    assert!(cs.contains("private void OnIncBtnClick(object sender, RoutedEventArgs e)"));
    assert!(cs.contains("private async void OnCopyBtnClick(object sender, RoutedEventArgs e)"));
    assert!(
        cs.contains("private void OnMemoInputTextChanged(object sender, TextChangedEventArgs e)")
    );
    assert!(cs.contains("title.Text = $\"Count: {_count}\";"));
    assert!(cs.contains(
        "badge.Visibility = condCopiedNotice ? Visibility.Visible : Visibility.Collapsed;"
    ));
    assert!(!cs.contains("using Microsoft.UI.Text;"));
    assert!(!cs.contains("using Microsoft.UI.Xaml.Media;"));
    assert!(!cs.contains("Rebuild"));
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

#[test]
fn compiles_tasks_example_with_logic_records_enums_and_screen_pure_fns() {
    let app = parse_app(TASKS_EXAMPLE_RFL).expect("examples/tasks.rfl should parse");
    let bundle = compile_winui3(&app).expect("winui3 compile should succeed for tasks.rfl");

    assert_eq!(bundle.target, "winui3");
    assert_eq!(bundle.permissions, vec!["clipboard/copy"]);
    assert!(bundle.files.contains_key("RefinelTokens.cs"));
    assert!(bundle.files.contains_key("RefinelCapabilities.cs"));
    assert!(bundle.files.contains_key("RefinelLogic.cs"));
    assert!(bundle.files.contains_key("HomePage.xaml"));
    assert!(bundle.files.contains_key("HomePage.xaml.cs"));

    let logic = &bundle.files["RefinelLogic.cs"];
    assert!(logic.contains("public abstract record RefinelOption<T>"));
    assert!(logic.contains("public abstract record RefinelResult<T, E>"));
    assert!(logic.contains("public sealed record Task("));
    assert!(logic.contains("public abstract record Filter"));
    assert!(logic.contains("public sealed record All : Filter;"));
    assert!(logic.contains("public sealed record Active : Filter;"));
    assert!(logic.contains("public sealed record Completed : Filter;"));
    assert!(logic.contains("public abstract record ValidationError"));
    assert!(logic.contains("public sealed record TooLong(int Value) : ValidationError;"));
    assert!(logic.contains("public static class RefinelLogic"));
    assert!(logic.contains("public static RefinelResult<string, ValidationError> ValidateTitle("));
    assert!(logic.contains("public static List<Task> AddTask("));
    assert!(logic.contains("public static List<Task> ToggleTask("));
    assert!(logic.contains("public static List<Task> FilterTasks("));
    assert!(logic.contains("public static List<Task> SortTasks("));
    assert!(logic.contains("with {"));
    assert!(logic.contains("switch"));
    assert!(logic.contains("SortBy"));
    assert!(logic.contains("RefinelRuntime.SortByDesc("));

    let xaml = &bundle.files["HomePage.xaml"];
    assert!(
        xaml.contains("<StackPanel x:Name=\"task_list\" Orientation=\"Vertical\" Spacing=\"8\" />")
    );

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert!(cs.contains("using Microsoft.UI.Text;"));
    assert!(cs.contains("using Microsoft.UI.Xaml.Media;"));
    assert!(cs.contains("private static string FormatSummary("));
    assert!(cs.contains("private static string FormatError("));
    assert!(cs.contains("private static string FormatTaskLines("));
    assert!(cs.contains("private void ToggleItem(int targetId)"));
    assert!(cs.contains("RefinelLogic.ValidateTitle("));
    assert!(cs.contains("private async System.Threading.Tasks.Task CopyVisibleAsync()"));
    assert!(cs.contains("await RefinelClipboard.CopyAsync("));
    assert!(cs.contains("switch ("));
    assert!(cs.contains("RebuildTaskList();"));
    assert!(cs.contains("private void RebuildTaskList()"));
    assert!(cs.contains("task_list.Children.Clear();"));
    assert!(cs.contains(
        "foreach (var task in RefinelLogic.SortTasks(RefinelLogic.FilterTasks(_tasks, _activeFilter)))"
    ));
    assert!(cs.contains("Style = (Style)this.Resources[\"RefinelPlainButtonStyle\"],"));
    assert!(cs.contains("Glyph = \"\\uE73E\","));
    assert!(cs.contains("RefinelTokens.DynamicBrush(\"#FFFFFF\", \"#1E293B\")"));
    assert!(cs.contains("= task.Id;"));
    assert!(cs.contains(".Click += (s, e) => { ToggleItem("));
    assert!(cs.contains("Text = task.Title,"));

    let caps = &bundle.files["RefinelCapabilities.cs"];
    assert!(caps.contains("public static System.Threading.Tasks.Task CopyAsync(string text)"));
    assert!(caps.contains("return System.Threading.Tasks.Task.CompletedTask;"));
}

#[test]
fn compiles_for_loop_with_key_shadowing_buttons_textbox_and_hex_brush() {
    let source = r##"
(app ListWinApp
  (capabilities
    (use clipboard/copy))
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8)
    (space :md 12)
    (radius :md 10))
  (record Entry
    (id :int)
    (title :string))
  (screen Home
    (state entry :string "outer-state")
    (state draft :string "")
    (state selected :int 0)
    (state entries (list Entry)
      [(Entry :id 1 :title "Alpha")
       (Entry :id 2 :title "Beta")])
    (action pick [id :int]
      (set! selected id))
    (action copy-entry [title :string]
      (await (clipboard/copy title)))
    (view
      (vstack :id "root" :gap :space/md :bg :color/bg
        (text :id "outer_label" :value entry :color :color/text)
        (for :id "entry_list" [entry entries] :key (. entry id)
          (hstack :id "entry_row" :gap :space/sm :bg "#EEEEEE" :radius :radius/md
            (text :id "entry_pill" :value (. entry title) :icon :icon/star
                  :bg :color/surface :radius :radius/md :padding :space/sm :color :color/text)
            (text-field :id "entry_input" :bind draft :placeholder (. entry title))
            (button :id "pick_btn" :label "Pick" :on-tap (call pick (. entry id)))
            (button :id "copy_btn" :label "Copy" :icon :icon/copy
                    :on-tap (call copy-entry (. entry title)))))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_winui3(&app).expect("winui3 compile should succeed");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    // Inherits parent VStack orientation & spacing
    assert!(
        xaml.contains(
            "<StackPanel x:Name=\"entry_list\" Orientation=\"Vertical\" Spacing=\"12\" />"
        )
    );

    // Usings & dynamic text-field update guard
    assert!(cs.contains("using Microsoft.UI.Text;"));
    assert!(cs.contains("using Microsoft.UI.Xaml.Media;"));
    assert!(cs.contains("private bool _isUpdatingUi;"));
    assert!(cs.contains("_isUpdatingUi = true;"));

    // Outside loop uses state field `_entry`, inside loop shadows with `entry`
    assert!(cs.contains("outer_label.Text = _entry;"));
    assert!(cs.contains("RebuildEntryList();"));
    assert!(cs.contains("private void RebuildEntryList()"));
    assert!(cs.contains("entry_list.Children.Clear();"));
    assert!(cs.contains("foreach (var entry in _entries)"));
    assert!(cs.contains("Background = RefinelTokens.HexBrush(\"#EEEEEE\"),"));
    assert!(cs.contains("new Border"));
    assert!(cs.contains("Glyph = \"\\uE734\","));
    assert!(cs.contains("Text = entry.Title,"));
    assert!(cs.contains("Style = (Style)this.Resources[\"RefinelPlainTextBoxStyle\"],"));
    assert!(cs.contains("PlaceholderText = entry.Title,"));
    assert!(cs.contains("_draft = "));
    assert!(cs.contains("Style = (Style)this.Resources[\"RefinelPlainButtonStyle\"],"));
    assert!(cs.contains("Glyph = \"\\uE8C8\","));

    // Local per-iteration capture before Click lambdas (sync & async)
    let pick_arg_pos = cs
        .find("= entry.Id;")
        .expect("should capture entry.Id into local var");
    let pick_click_pos = cs
        .find(".Click += (s, e) => { Pick(")
        .expect("should wire sync click lambda");
    assert!(pick_arg_pos < pick_click_pos);

    let copy_arg_pos = cs
        .find("= entry.Title;")
        .expect("should capture entry.Title into local var");
    let copy_click_pos = cs
        .find(".Click += async (s, e) => { await CopyEntryAsync(")
        .expect("should wire async click lambda");
    assert!(copy_arg_pos < copy_click_pos);
}

#[test]
fn compiles_for_loop_without_key_inside_hstack() {
    let source = r##"
(app HorizontalTagsApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8))
  (screen Home
    (state tags (list :string) ["one" "two"])
    (view
      (hstack :id "tag_bar" :gap :space/sm :bg :color/bg
        (for :id "tag_list" [tag tags]
          (text :id "tag_label" :value tag :color :color/text))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_winui3(&app).expect("winui3 compile should succeed");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    assert!(
        xaml.contains(
            "<StackPanel x:Name=\"tag_list\" Orientation=\"Horizontal\" Spacing=\"8\" />"
        )
    );
    assert!(cs.contains("RebuildTagList();"));
    assert!(cs.contains("private void RebuildTagList()"));
    assert!(cs.contains("tag_list.Children.Clear();"));
    assert!(cs.contains("foreach (var tag in _tags)"));
    assert!(cs.contains("Text = tag,"));
}

#[test]
fn compiles_nested_for_and_if_inside_for_in_winui3() {
    let source = r##"
(app NestedWinApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8))
  (record Cell
    (id :int)
    (label :string)
    (active :bool))
  (record Group
    (id :string)
    (cells (list Cell)))
  (screen Home
    (state show :bool true)
    (state groups (list Group)
      [(Group :id "g1" :cells [(Cell :id 1 :label "A" :active true)])])
    (view
      (vstack :id "root" :gap :space/sm :bg :color/bg
        (if :id "groups_toggle" show
          (for :id "group_list" [group groups] :key (. group id)
            (box :id "group_box" :padding :space/sm :bg :color/surface
              (for :id "cell_list" [cell (. group cells)] :key (. cell id)
                (if :id "cell_switch" (. cell active)
                  (text :id "cell_on" :value (. cell label) :color :color/text)
                  (text :id "cell_off" :value "Off" :color :color/text)))))
          (text :id "hidden_label" :value "Hidden" :color :color/text))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_winui3(&app).expect("winui3 compile should succeed");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    // `for` inside `if` branch inherits parent VStack orientation & spacing and gets toggled visibility
    assert!(xaml.contains("<Grid x:Name=\"groups_toggle\">"));
    assert!(
        xaml.contains(
            "<StackPanel x:Name=\"group_list\" Orientation=\"Vertical\" Spacing=\"8\" />"
        )
    );
    assert!(cs.contains(
        "group_list.Visibility = condGroupsToggle ? Visibility.Visible : Visibility.Collapsed;"
    ));
    assert!(cs.contains("RebuildGroupList();"));
    assert!(cs.contains("foreach (var group in _groups)"));
    assert!(cs.contains("new Grid"));
    // Nested `for` inside `box` creates an inner StackPanel so cells don't overlap in Grid
    assert!(cs.contains("new StackPanel"));
    assert!(cs.contains("foreach (var cell in group.Cells)"));
    assert!(cs.contains("if (cell.Active)"));
    assert!(cs.contains("Text = cell.Label,"));
    assert!(cs.contains("Text = \"Off\","));
}

#[test]
fn icon_only_buttons_and_texts_omit_empty_label_and_spacing() {
    let source = r##"
(app IconCenterApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :fg :light "#FFFFFF" :dark "#0F172A"))
  (record Row
    (id :int)
    (lbl :string))
  (screen Home
    (state dyn_label :string "")
    (state rows (list Row) [(Row :id 1 :lbl "")])
    (action noop [] (set! dyn_label ""))
    (view
      (vstack :id "root" :bg :color/bg
        (button :id "check_btn" :label "" :icon :icon/check :width 32 :height 32 :bg :color/accent :color :color/fg :on-tap (call noop))
        (button :id "dyn_btn" :label dyn_label :icon :icon/star :bg :color/accent :color :color/fg :on-tap (call noop))
        (button :id "add_btn" :label "Add" :icon :icon/plus :bg :color/accent :color :color/fg :on-tap (call noop))
        (text :id "icon_only_txt" :value "" :icon :icon/trash :bg :color/accent :color :color/fg)
        (for :id "row_list" [row rows] :key (. row id)
          (hstack :id "row_item"
            (button :id "row_check" :label "" :icon :icon/check :width 32 :height 32 :on-tap (call noop))
            (button :id "row_dyn" :label (. row lbl) :icon :icon/star :on-tap (call noop))
            (text :id "row_icon_txt" :value "" :icon :icon/trash :bg :color/accent :color :color/fg)))))))
"##;

    let app = parse_app(source).expect("icon center app parses");
    let bundle = compile_winui3(&app).expect("compile_winui3 succeeds");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    assert!(
        !xaml.contains("Text=\"\""),
        "empty static labels/values must not emit TextBlock in XAML"
    );
    assert!(xaml.contains("HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\" />"));
    assert!(xaml.contains("x:Name=\"check_btn\"") && xaml.contains("Padding=\"0\""));
    assert!(xaml.contains("Text=\"Add\""));
    assert!(cs.contains("dyn_btn_label.Visibility = string.IsNullOrEmpty(dyn_btn_label.Text) ? Visibility.Collapsed : Visibility.Visible;"));
    assert!(cs.contains("Padding = new Thickness(0),"));
    assert!(
        !cs.contains("Text = \"\","),
        "empty static labels/values inside for-loops must not emit TextBlock"
    );
    assert!(cs.contains("HorizontalAlignment = HorizontalAlignment.Center,"));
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
    (state dyn_w :int 420)
    (view
      (vstack :id "home" :bg :color/bg :width 420 :height dyn_w
        (box :id "card" :bg :color/surface :width 388 :height 120
          (text :id "title" :value "Hello" :color :color/text))))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_winui3(&app).expect("compile_winui3 succeeds");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    let home_line = xaml
        .lines()
        .find(|l| l.contains("x:Name=\"home\""))
        .expect("home element");
    assert!(home_line.contains("HorizontalAlignment=\"Stretch\""));
    assert!(home_line.contains("VerticalAlignment=\"Stretch\""));
    assert!(!home_line.contains("Width=\"420\""));
    assert!(!home_line.contains("Height="));
    assert!(!cs.contains("home.Height ="));

    let card_line = xaml
        .lines()
        .find(|l| l.contains("x:Name=\"card\""))
        .expect("card element");
    assert!(card_line.contains("Width=\"388\""));
    assert!(card_line.contains("Height=\"120\""));
}

#[test]
fn compile_winui3_maps_fill_to_stretch_alignment() {
    let source = r##"
(app FillApp
  (record Row (label :string))
  (screen Home
    (state rows (list Row) [(Row :label "A")])
    (view
      (vstack :id "root" :width :fill :height :fill
        (box :id "width_fill" :width :fill)
        (box :id "height_fill" :height :fill)
        (box :id "both_fill" :width :fill :height :fill)
        (box :id "fixed" :width 120 :height 80)
        (for :id "row_list" [row rows] :key (. row label)
          (box :id "row_fill" :width :fill))))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_winui3(&app).expect("compile_winui3 succeeds");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    let line_for = |name: &str| {
        xaml.lines()
            .find(|l| l.contains(&format!("x:Name=\"{name}\"")))
            .unwrap_or_else(|| panic!("missing element {name}\n{xaml}"))
            .to_string()
    };

    let width_fill = line_for("width_fill");
    assert!(width_fill.contains("HorizontalAlignment=\"Stretch\""));
    assert!(!width_fill.contains("Width="));

    let height_fill = line_for("height_fill");
    assert!(height_fill.contains("VerticalAlignment=\"Stretch\""));
    assert!(!height_fill.contains("Height="));

    let both_fill = line_for("both_fill");
    assert_eq!(both_fill.matches("HorizontalAlignment=\"").count(), 1);
    assert_eq!(both_fill.matches("VerticalAlignment=\"").count(), 1);
    assert!(both_fill.contains("HorizontalAlignment=\"Stretch\""));
    assert!(both_fill.contains("VerticalAlignment=\"Stretch\""));
    assert!(!both_fill.contains("Width="));
    assert!(!both_fill.contains("Height="));

    let fixed = line_for("fixed");
    assert!(fixed.contains("Width=\"120\""));
    assert!(fixed.contains("Height=\"80\""));

    assert!(cs.contains("HorizontalAlignment = HorizontalAlignment.Stretch,"));
    assert!(!cs.contains("rowFill.Width ="));
}

#[test]
fn text_field_on_submit_emits_winui_key_down_handlers() {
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
    let bundle = compile_winui3(&app).expect("compile_winui3 succeeds");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    assert!(xaml.contains("KeyDown=\"OnTaskInputKeyDown\""));
    assert!(cs.contains("using Microsoft.UI.Xaml.Input;"));
    assert!(cs.contains("using Windows.System;"));
    assert!(cs.contains("private void OnTaskInputKeyDown(object sender, KeyRoutedEventArgs e)"));
    assert!(cs.contains("if (e.Key == VirtualKey.Enter)"));
    assert!(cs.contains("SubmitTask();"));
    assert!(cs.contains(".KeyDown += async (s, e) =>"));
    assert!(cs.contains("await CopyRowAsync("));
}

#[test]
fn compile_winui3_supports_http_capabilities() {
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
    let bundle = compile_winui3(&app).expect("compile http app for winui3");
    assert_eq!(
        bundle.permissions,
        vec![
            "http/get".to_string(),
            "http/post".to_string(),
            "http/post-json".to_string()
        ]
    );
    let caps = &bundle.files["RefinelCapabilities.cs"];
    assert!(caps.contains("using System.Threading.Tasks;"));
    assert!(caps.contains("public static class RefinelHttp"));
    assert!(caps.contains("System.Net.Http.HttpClient"));
    assert!(caps.contains("GetAsync(string urlText)"));
    assert!(caps.contains("PostAsync(string urlText, string body)"));
    assert!(caps.contains("PostJsonAsync(string urlText, string body)"));
    assert!(caps.contains("System.Collections.Generic.List<HttpHeader> headers"));
    assert!(caps.contains("private static void ApplyHeaders("));
    assert!(
        caps.contains(
            "new System.Net.Http.HttpRequestMessage(System.Net.Http.HttpMethod.Get, uri)"
        )
    );
    assert!(caps.contains("System.Net.Http.HttpMethod.Post, uri"));
    assert!(caps.contains("MediaTypeHeaderValue.Parse(header.Value)"));
    assert!(caps.contains("new HttpError.InvalidUrl()"));
    assert!(caps.contains("new HttpError.RequestFailed(error.Message)"));
    assert!(caps.contains("new RefinelResult<HttpResponse, HttpError>.Ok("));

    let logic = &bundle.files["RefinelLogic.cs"];
    assert!(logic.contains("public sealed record HttpHeader(string Name, string Value);"));
    assert!(logic.contains(
        "public sealed record HttpResponse(int Status, List<HttpHeader> Headers, string Body)"
    ));
    assert!(logic.contains("public abstract record HttpError"));
    assert!(logic.contains("public sealed record InvalidUrl : HttpError;"));
    assert!(logic.contains("public sealed record RequestFailed(string Value) : HttpError;"));

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert!(cs.contains("private async"));
    assert!(cs.contains("LoadAsync()"));
    assert!(cs.contains("SaveAsync()"));
    assert!(cs.contains("await RefinelHttp.GetAsync(\"https://example.com/data\")"));
    assert!(cs.contains("await RefinelHttp.PostAsync(\"https://example.com/data\", _payload)"));
    assert!(cs.contains("await RefinelHttp.GetAsync(\"https://example.com/auth\","));
    assert!(cs.contains("await RefinelHttp.PostAsync(\"https://example.com/auth\", _payload,"));
    assert!(cs.contains(
        "await RefinelHttp.PostJsonAsync(\"https://example.com/data\", \"{\\\"done\\\":true}\","
    ));
}

fn assert_in_order(haystack: &str, needles: &[&str]) {
    let mut rest = haystack;
    for needle in needles {
        let pos = rest
            .find(needle)
            .unwrap_or_else(|| panic!("expected to find {needle:?} in order"));
        rest = &rest[pos + needle.len()..];
    }
}

fn motion_spec<'a>(cs: &'a str, name: &str) -> &'a str {
    let marker = format!("private static readonly RefinelAnimationSpec {name} = ");
    let start = cs
        .find(&marker)
        .unwrap_or_else(|| panic!("missing animation spec {name}"));
    let rest = &cs[start..];
    let end = rest
        .find("});")
        .unwrap_or_else(|| panic!("animation spec {name} is not terminated"))
        + 3;
    &rest[..end]
}

#[test]
fn compiles_preset_animations_with_duration_delay_loop_and_defaults() {
    let source = r##"
(app PresetAnimApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "heading" :value "Hello" :animate :fade-in :duration 350 :delay 50 :easing :ease-out :loop :once)
        (button :id "cta" :label "Go" :animate :pulse :duration 1200 :loop :infinite)
        (box :id "card" :animate :slide-up :easing :spring
          (text :id "card_title" :value "Card"))))))
"##;
    let app = parse_app(source).expect("parse preset animation app");
    let bundle = compile_winui3(&app).expect("compile preset animation app");

    assert!(bundle.files.contains_key("RefinelAnimation.cs"));
    let xaml = &bundle.files["HomePage.xaml"];
    assert!(xaml.contains("x:Name=\"heading\""));
    assert!(xaml.contains("x:Name=\"cta\""));
    assert!(xaml.contains("x:Name=\"card\""));

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert!(!cs.contains("StartAnimations"));
    assert_in_order(
        cs,
        &[
            "this.InitializeComponent();",
            "UpdateUi();",
            "RefinelAnimation.Play(heading, _animHeading);",
            "RefinelAnimation.Play(cta, _animCta);",
            "RefinelAnimation.Play(card, _animCard);",
        ],
    );

    let heading = motion_spec(cs, "_animHeading");
    assert!(heading.contains("durationMs: 350,"));
    assert!(heading.contains("delayMs: 50,"));
    assert!(heading.contains("loop: RefinelAnimationLoop.Once,"));
    assert!(heading.contains("easing: new RefinelCubicBezier(0.33, 1, 0.68, 1),"));
    assert_in_order(
        heading,
        &[
            "new RefinelKeyframe(0, 0, 0, 0),",
            "new RefinelKeyframe(100, 1, 0, 0),",
        ],
    );

    let cta = motion_spec(cs, "_animCta");
    assert!(cta.contains("durationMs: 1200,"));
    assert!(cta.contains("delayMs: 0,"));
    assert!(cta.contains("loop: RefinelAnimationLoop.Infinite,"));
    assert!(cta.contains("easing: new RefinelCubicBezier(0.33, 1, 0.68, 1),"));
    assert_in_order(
        cta,
        &[
            "new RefinelKeyframe(0, 1, 0, 0),",
            "new RefinelKeyframe(50, 0.55, 0, 0),",
            "new RefinelKeyframe(100, 1, 0, 0),",
        ],
    );

    let card = motion_spec(cs, "_animCard");
    // Defaults come from core: 340ms, once, ease-out; explicit :easing :spring overrides the curve.
    assert!(card.contains("durationMs: 340,"));
    assert!(card.contains("delayMs: 0,"));
    assert!(card.contains("loop: RefinelAnimationLoop.Once,"));
    assert!(card.contains("easing: new RefinelCubicBezier(0.34, 1.56, 0.64, 1),"));
    assert_in_order(
        card,
        &[
            "new RefinelKeyframe(0, 0, 0, 18),",
            "new RefinelKeyframe(100, 1, 0, 0),",
        ],
    );
}

#[test]
fn compiles_custom_keyframes_and_cubic_bezier_easing() {
    let source = r##"
(app CustomAnimApp
  (screen Home
    (view
      (vstack :id "root"
        (box :id "custom_card" :animate :custom :duration 600 :delay 80 :easing "0.33 1 0.68 1" :loop :alternate
          :keyframes "0% opacity=0 x=0 y=18; 60% opacity=100 x=-4 y=-4; 100% opacity=100 x=0 y=0")
        (text :id "glow" :value "Glow" :animate :custom :easing :linear
          :keyframes "0% opacity=100 x=-6; 50% opacity=50 x=6; 100% opacity=100 x=0")))))
"##;
    let app = parse_app(source).expect("parse custom animation app");
    let bundle = compile_winui3(&app).expect("compile custom animation app");
    assert!(bundle.files.contains_key("RefinelAnimation.cs"));

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert_in_order(
        cs,
        &[
            "this.InitializeComponent();",
            "UpdateUi();",
            "RefinelAnimation.Play(custom_card, _animCustomCard);",
            "RefinelAnimation.Play(glow, _animGlow);",
        ],
    );

    let card = motion_spec(cs, "_animCustomCard");
    assert!(card.contains("durationMs: 600,"));
    assert!(card.contains("delayMs: 80,"));
    assert!(card.contains("loop: RefinelAnimationLoop.Alternate,"));
    assert!(card.contains("easing: new RefinelCubicBezier(0.33, 1, 0.68, 1),"));
    assert_in_order(
        card,
        &[
            "new RefinelKeyframe(0, 0, 0, 18),",
            "new RefinelKeyframe(60, 1, -4, -4),",
            "new RefinelKeyframe(100, 1, 0, 0),",
        ],
    );

    let glow = motion_spec(cs, "_animGlow");
    assert!(glow.contains("durationMs: 340,"));
    assert!(glow.contains("delayMs: 0,"));
    assert!(glow.contains("loop: RefinelAnimationLoop.Once,"));
    assert!(glow.contains("easing: new RefinelCubicBezier(0, 0, 1, 1),"));
    assert_in_order(
        glow,
        &[
            "new RefinelKeyframe(0, 1, -6, 0),",
            "new RefinelKeyframe(50, 0.5, 6, 0),",
            "new RefinelKeyframe(100, 1, 0, 0),",
        ],
    );
}

#[test]
fn compiles_dynamic_for_and_if_animation_wiring() {
    let source = r##"
(app DynamicAnimApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B"))
  (screen Home
    (state labels (list :string) ["A" "B"])
    (state show :bool true)
    (state draft :string "")
    (view
      (vstack :id "root" :bg :color/bg
        (for :id "label_list" [label labels]
          (hstack :id "label_row" :animate :slide-up :duration 220
            (text :id "label_pill" :value label :bg :color/surface :radius 8
                  :animate :custom :duration 500 :delay 40 :easing "0.4 0 0.2 1"
                  :keyframes "0% opacity=0 y=12; 100% opacity=100 y=0")
            (button :id "label_btn" :label "Go" :animate :pulse)
            (text-field :id "label_input" :bind draft :animate :fade-in)
            (if :id "label_cond" show
              (text :id "label_on" :value "On" :animate :slide-left)
              (text :id "label_off" :value "Off" :animate :fade-in))))))))
"##;
    let app = parse_app(source).expect("parse dynamic animation app");
    let bundle = compile_winui3(&app).expect("compile dynamic animation app");
    assert!(bundle.files.contains_key("RefinelAnimation.cs"));
    let xaml = &bundle.files["HomePage.xaml"];
    assert!(
        xaml.contains(
            "<StackPanel x:Name=\"label_list\" Orientation=\"Vertical\" Spacing=\"0\" />"
        )
    );

    let cs = &bundle.files["HomePage.xaml.cs"];
    // No static node is animated, so the page constructor stays animation-free.
    let constructor_start = cs.find("public HomePage()").expect("constructor");
    let update_start = cs.find("private void UpdateUi()").expect("UpdateUi");
    let constructor = &cs[constructor_start..update_start];
    assert!(constructor.contains("this.InitializeComponent();"));
    assert!(constructor.contains("UpdateUi();"));
    assert!(!constructor.contains("RefinelAnimation.Play"));

    let rebuild = cs
        .split("private void RebuildLabelList()")
        .nth(1)
        .expect("should emit RebuildLabelList");
    assert_in_order(
        rebuild,
        &[
            "label_list.Children.Clear();",
            "__stack0.Children.Add(__border2);",
            "RefinelAnimation.Play(__border2, _animLabelPill);",
            "__stack0.Children.Add(__btn3);",
            "RefinelAnimation.Play(__btn3, _animLabelBtn);",
            "__stack0.Children.Add(__textBox4);",
            "RefinelAnimation.Play(__textBox4, _animLabelInput);",
            "if (_show)",
            "__stack0.Children.Add(__text5);",
            "RefinelAnimation.Play(__text5, _animLabelOn);",
            "__stack0.Children.Add(__text6);",
            "RefinelAnimation.Play(__text6, _animLabelOff);",
            "label_list.Children.Add(__stack0);",
            "RefinelAnimation.Play(__stack0, _animLabelRow);",
        ],
    );

    // Text with a background/radius animates its outer Border container, matching the visibility target.
    assert!(rebuild.contains("var __border2 = new Border"));
    assert!(!rebuild.contains("RefinelAnimation.Play(__text1,"));

    assert!(motion_spec(cs, "_animLabelRow").contains("durationMs: 220,"));
    let pill = motion_spec(cs, "_animLabelPill");
    assert!(pill.contains("delayMs: 40,"));
    assert!(pill.contains("easing: new RefinelCubicBezier(0.4, 0, 0.2, 1),"));
    assert!(motion_spec(cs, "_animLabelBtn").contains("loop: RefinelAnimationLoop.Infinite,"));
    assert!(motion_spec(cs, "_animLabelInput").contains("loop: RefinelAnimationLoop.Once,"));
    assert!(motion_spec(cs, "_animLabelOn").contains("new RefinelKeyframe(0, 0, 18, 0),"));
    assert!(motion_spec(cs, "_animLabelOff").contains("new RefinelKeyframe(0, 0, 0, 0),"));
}

#[test]
fn animates_text_containers_icon_rows_and_root_in_xaml_targets() {
    let source = r##"
(app ContainerAnimApp
  (tokens
    (color :surface :light "#F1F5F9" :dark "#1E293B"))
  (screen Home
    (state draft :string "")
    (view
      (vstack :id "home" :animate :fade-in :duration 200
        (text :id "plain_text" :value "Plain" :animate :slide-up)
        (text :id "pill_text" :value "Pill" :bg :color/surface :radius 10 :animate :slide-left)
        (text :id "icon_text" :value "Icon" :icon :icon/star :animate :slide-right)
        (text :id "icon_pill" :value "" :icon :icon/check :bg :color/surface :radius 10 :animate :pulse)
        (button :id "action_btn" :label "Act" :animate :fade-in)
        (text-field :id "name_field" :bind draft :animate :fade-in)))))
"##;
    let app = parse_app(source).expect("parse container animation app");
    let bundle = compile_winui3(&app).expect("compile container animation app");
    let xaml = &bundle.files["HomePage.xaml"];
    assert!(xaml.contains("x:Name=\"home\""));
    assert!(xaml.contains("x:Name=\"plain_text\""));
    assert!(xaml.contains("x:Name=\"pill_text_container\""));
    assert!(xaml.contains("x:Name=\"icon_text_container\""));
    assert!(xaml.contains("x:Name=\"icon_pill_container\""));
    assert!(xaml.contains("x:Name=\"action_btn\""));
    assert!(xaml.contains("x:Name=\"name_field\""));

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert_in_order(
        cs,
        &[
            "this.InitializeComponent();",
            "UpdateUi();",
            "RefinelAnimation.Play(plain_text, _animPlainText);",
            "RefinelAnimation.Play(pill_text_container, _animPillText);",
            "RefinelAnimation.Play(icon_text_container, _animIconText);",
            "RefinelAnimation.Play(icon_pill_container, _animIconPill);",
            "RefinelAnimation.Play(action_btn, _animActionBtn);",
            "RefinelAnimation.Play(name_field, _animNameField);",
            "RefinelAnimation.Play(home, _animHome);",
        ],
    );
}

#[test]
fn omits_animation_helper_and_wiring_when_no_node_is_animated() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    let bundle = compile_winui3(&app).expect("winui3 compile should succeed");
    assert!(!bundle.files.contains_key("RefinelAnimation.cs"));
    let cs = &bundle.files["HomePage.xaml.cs"];
    assert!(!cs.contains("RefinelAnimation"));
    assert!(!cs.contains("_anim"));
}

#[test]
fn emits_storyboard_helper_covering_winui_animation_semantics() {
    let source = r##"
(app HelperAnimApp
  (screen Home
    (view
      (vstack :id "root"
        (text :id "title" :value "Hi" :animate :fade-in :duration 400 :delay 60 :loop :alternate)))))
"##;
    let app = parse_app(source).expect("parse helper animation app");
    let bundle = compile_winui3(&app).expect("compile helper animation app");
    let helper = &bundle.files["RefinelAnimation.cs"];
    assert!(helper.starts_with(
        "using System;\nusing Microsoft.UI.Xaml;\nusing Microsoft.UI.Xaml.Media;\nusing Microsoft.UI.Xaml.Media.Animation;\nusing Windows.Foundation;\n\nnamespace HelperAnimApp"
    ));
    assert!(helper.contains("public enum RefinelAnimationLoop"));
    assert!(helper.contains("public readonly struct RefinelCubicBezier"));
    assert!(helper.contains("public readonly struct RefinelKeyframe"));
    assert!(helper.contains("public sealed class RefinelAnimationSpec"));
    assert!(
        helper.contains(
            "public static void Play(FrameworkElement element, RefinelAnimationSpec spec)"
        )
    );
    assert!(helper.contains("if (element.RenderTransform is TranslateTransform existing)"));
    assert!(helper.contains(
        "element.RenderTransform = new TranslateTransform { X = first.X, Y = first.Y };"
    ));
    assert!(helper.contains("element.Opacity = first.Opacity;"));
    assert!(helper.contains("FillBehavior = FillBehavior.HoldEnd,"));
    assert!(helper.contains("storyboard.BeginTime = TimeSpan.FromMilliseconds(spec.DelayMs);"));
    assert!(helper.contains(
        "storyboard.RepeatBehavior = new RepeatBehavior { Type = RepeatBehaviorType.Forever };"
    ));
    assert!(helper.contains("storyboard.AutoReverse = true;"));
    assert!(helper.contains("Storyboard.SetTarget(opacity, element);"));
    assert!(helper.contains("Storyboard.SetTargetProperty(opacity, \"Opacity\");"));
    assert!(helper.contains("Storyboard.SetTargetProperty(translateX, \"X\");"));
    assert!(helper.contains("Storyboard.SetTargetProperty(translateY, \"Y\");"));
    assert!(
        helper.contains("Duration = new Duration(TimeSpan.FromMilliseconds(spec.DurationMs)),")
    );
    assert!(helper.contains("EnableDependentAnimation = true,"));
    assert!(helper.contains("new SplineDoubleKeyFrame"));
    assert!(helper.contains("KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(keyTimeMs)),"));
    assert!(helper.contains("ControlPoint1 = new Point(spec.Easing.X1, spec.Easing.Y1),"));
    assert!(helper.contains("ControlPoint2 = new Point(spec.Easing.X2, spec.Easing.Y2),"));
    assert!(helper.contains("element.Loaded += OnLoaded;"));
    assert!(helper.contains("element.Unloaded += OnUnloaded;"));
    assert!(helper.contains("if (element.IsLoaded)"));
    assert!(helper.contains("storyboard.Stop();"));
}

fn pascal_ident(raw: &str) -> String {
    raw.split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect()
}

#[test]
fn compiles_every_preset_with_core_default_keyframes() {
    let presets = [
        "fade-in",
        "slide-up",
        "slide-down",
        "slide-left",
        "slide-right",
        "pulse",
        "float",
        "bounce",
        "shake",
    ];
    let mut nodes = String::new();
    for preset in presets {
        nodes.push_str(&format!(
            "        (text :id \"{preset}\" :value \"{preset}\" :animate :{preset})\n"
        ));
    }
    let source = format!(
        "(app AllPresetsApp\n  (screen Home\n    (view\n      (vstack :id \"root\"\n{nodes}      ))))\n"
    );
    let app = parse_app(&source).expect("parse all presets app");
    let bundle = compile_winui3(&app).expect("compile all presets app");
    let cs = &bundle.files["HomePage.xaml.cs"];
    for preset in presets {
        let field = format!("_anim{}", pascal_ident(preset));
        let block = motion_spec(cs, &field);
        let spec = AnimationSpec::from_parts(Some(preset), None, None, None, None)
            .expect("preset should be recognized by core");
        assert!(block.contains(&format!(
            "durationMs: {},",
            refinel_core::format_decimal(spec.duration_ms, 4)
        )));
        assert!(block.contains(&format!(
            "delayMs: {},",
            refinel_core::format_decimal(spec.delay_ms, 4)
        )));
        let loop_name = match spec.loop_mode {
            AnimationLoop::Once => "Once",
            AnimationLoop::Infinite => "Infinite",
            AnimationLoop::Alternate => "Alternate",
        };
        assert!(block.contains(&format!("loop: RefinelAnimationLoop.{loop_name},")));
        let curve = spec.easing_curve();
        assert!(block.contains(&format!(
            "easing: new RefinelCubicBezier({}, {}, {}, {}),",
            refinel_core::format_decimal(curve.x1, 4),
            refinel_core::format_decimal(curve.y1, 4),
            refinel_core::format_decimal(curve.x2, 4),
            refinel_core::format_decimal(curve.y2, 4)
        )));
        for keyframe in spec.timeline() {
            assert!(block.contains(&format!(
                "new RefinelKeyframe({}, {}, {}, {}),",
                refinel_core::format_decimal(keyframe.at_percent, 4),
                refinel_core::format_decimal(keyframe.opacity, 4),
                refinel_core::format_decimal(keyframe.x, 4),
                refinel_core::format_decimal(keyframe.y, 4)
            )));
        }
        let target = preset.replace('-', "_");
        assert!(cs.contains(&format!("RefinelAnimation.Play({target}, {field});")));
    }
}

#[test]
fn compiles_static_if_branch_animations_from_xaml_names() {
    let source = r##"
(app StaticIfAnimApp
  (screen Home
    (state show :bool true)
    (view
      (vstack :id "root"
        (if :id "toggle" show
          (text :id "on_label" :value "On" :animate :fade-in :duration 250)
          (text :id "off_label" :value "Off" :animate :slide-up :duration 450))))))
"##;
    let app = parse_app(source).expect("parse static if animation app");
    let bundle = compile_winui3(&app).expect("compile static if animation app");
    let xaml = &bundle.files["HomePage.xaml"];
    assert!(xaml.contains("<Grid x:Name=\"toggle\">"));
    assert!(xaml.contains("x:Name=\"on_label\""));
    assert!(xaml.contains("x:Name=\"off_label\""));

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert_in_order(
        cs,
        &[
            "this.InitializeComponent();",
            "UpdateUi();",
            "RefinelAnimation.Play(on_label, _animOnLabel);",
            "RefinelAnimation.Play(off_label, _animOffLabel);",
        ],
    );
    assert!(motion_spec(cs, "_animOnLabel").contains("durationMs: 250,"));
    assert!(motion_spec(cs, "_animOffLabel").contains("durationMs: 450,"));
}

#[test]
fn named_styles_apply_to_winui3_views() {
    let src = r##"(app StyleWinUi
  (styles
    (style :subtitle :font "Georgia" :size 12 :weight :bold))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "s1" :value "A" :style :style/subtitle)
        (text :id "s2" :value "B" :style :style/subtitle :size 18)))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_winui3(&app).expect("compile");
    let xaml = &bundle.files["HomePage.xaml"];
    assert!(xaml.contains("x:Name=\"s1\""));
    assert!(xaml.contains("FontSize=\"12\""));
    assert!(xaml.contains("FontSize=\"18\""));
    assert!(xaml.contains("FontFamily=\"Georgia\""));
}

#[test]
fn winui3_maps_text_wrap_modes_for_static_and_dynamic_text() {
    let src = r##"(app WrapWinUi
  (record Row (id :int) (title :string))
  (screen Home
    (state rows (list Row) [(Row :id 1 :title "Dynamic long label")])
    (view
      (vstack :id "root"
        (text :id "wrapped" :value "Wrap this long label" :wrap :wrap)
        (text :id "single" :value "No wrap" :wrap :nowrap)
        (text :id "clamped" :value "Truncate this label" :wrap :ellipsis)
        (text :id "legacy" :value "Bool alias" :wrap false)
        (for :id "rows_loop" [row rows] :key (. row id)
          (text :id "row_text" :value (. row title) :wrap :ellipsis))))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_winui3(&app).expect("compile");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    let xaml_block = |id: &str| {
        let needle = format!("<TextBlock x:Name=\"{id}\"");
        let start = xaml
            .find(&needle)
            .unwrap_or_else(|| panic!("missing static TextBlock {id}"));
        let end = xaml[start..].find("/>").expect("self closing TextBlock") + start;
        &xaml[start..=end]
    };

    let wrapped = xaml_block("wrapped");
    assert!(wrapped.contains("TextWrapping=\"Wrap\""));
    assert!(!wrapped.contains("TextTrimming"));

    let single = xaml_block("single");
    assert!(single.contains("TextWrapping=\"NoWrap\""));
    assert!(!single.contains("TextTrimming"));

    let clamped = xaml_block("clamped");
    assert!(clamped.contains("TextWrapping=\"NoWrap\""));
    assert!(clamped.contains("TextTrimming=\"CharacterEllipsis\""));

    let legacy = xaml_block("legacy");
    assert!(legacy.contains("TextWrapping=\"NoWrap\""));

    assert!(cs.contains("TextWrapping = TextWrapping.NoWrap,"));
    assert!(cs.contains("TextTrimming = TextTrimming.CharacterEllipsis,"));
}

#[test]
fn compiles_borders_and_border_colors() {
    let app = parse_app(BORDER_RFL).expect("parse");
    let bundle = compile_winui3(&app).expect("compile");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];

    assert!(xaml.contains(
        "x:Key=\"RefinelDefaultBorderBrush\" Color=\"#0F172A\""
    ));
    assert!(xaml.contains(
        "x:Key=\"RefinelDefaultBorderBrush\" Color=\"#F8FAFC\""
    ));
    assert_eq!(
        xaml.matches("BorderThickness=\"{TemplateBinding BorderThickness}\"")
            .count(),
        2
    );

    let root_line = xaml
        .lines()
        .find(|line| line.contains("x:Name=\"root\""))
        .expect("root line");
    assert!(root_line.contains("BorderThickness=\"1\""));
    assert!(root_line.contains("BorderBrush=\"{ThemeResource RefinelColorStrokeBrush}\""));

    let card_line = xaml
        .lines()
        .find(|line| line.contains("x:Name=\"card\""))
        .expect("card line");
    assert!(card_line.contains("BorderThickness=\"2\""));
    assert!(card_line.contains("BorderBrush=\"{ThemeResource RefinelColorStrokeBrush}\""));

    let label_line = xaml
        .lines()
        .find(|line| line.contains("x:Name=\"label_container\""))
        .expect("label wrapper line");
    assert!(label_line.contains("BorderThickness=\"2\""));
    assert!(label_line.contains("BorderBrush=\"#FF0000\""));

    let ok_line = xaml
        .lines()
        .find(|line| line.contains("x:Name=\"ok\""))
        .expect("button line");
    assert!(ok_line.contains("BorderThickness=\"1\""));
    assert!(ok_line.contains("BorderBrush=\"{ThemeResource RefinelDefaultBorderBrush}\""));

    let memo_line = xaml
        .lines()
        .find(|line| line.contains("x:Name=\"memo\""))
        .expect("text field line");
    assert!(memo_line.contains("BorderThickness=\"2\""));
    assert!(memo_line.contains("BorderBrush=\"{ThemeResource RefinelDefaultBorderBrush}\""));

    assert!(cs.contains("BorderThickness = new Thickness(2)"));
    assert!(cs.contains("BorderBrush = RefinelTokens.DynamicBrush(\"#0F172A\", \"#F8FAFC\")"));
    assert!(cs.contains("BorderBrush = RefinelTokens.HexBrush(\"#00FF00\")"));
}

#[test]
fn compiles_actions_that_replay_static_and_dynamic_animations() {
    let source = r##"
(app AnimateActionWinUi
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
      (vstack :id "root"
        (box :id "card" :animate :pulse)
        (for :id "row_list" [row rows] :key (. row id)
          (button :id "row_btn" :label (. row label) :animate :fade-in
                  :on-tap (call bump)))
        (button :id "cta" :label (str "Go " count) :animate :fade-in
                :on-tap (call bump))))))
"##;
    let app = parse_app(source).expect("parse animate action app");
    let bundle = compile_winui3(&app).expect("compile winui animate action app");

    let helper = &bundle.files["RefinelAnimation.cs"];
    assert!(helper.contains(
        "public static void Replay(FrameworkElement element, RefinelAnimationSpec spec)"
    ));
    assert!(helper.contains("PlayInternal(element, spec, true);"));
    assert!(helper.contains("PlayInternal(element, spec, false);"));

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert!(cs.contains("using System.Collections.Generic;"));
    assert!(cs.contains(
        "private readonly Dictionary<string, RefinelAnimationSpec> __refinelMotionSpecs = new();"
    ));
    assert!(cs.contains("private void RegisterRefinelMotion(string nodeId, FrameworkElement element, RefinelAnimationSpec spec, bool playOnAppear)"));
    assert!(cs.contains("private void ReplayRefinelMotion(string nodeId)"));
    assert!(cs.contains("private void FlushRefinelAnimations()"));
    assert!(cs.contains("RegisterRefinelMotion(\"card\", card, _animCard, true);"));
    assert!(cs.contains("RegisterRefinelMotion(\"cta\", cta, _animCta, true);"));
    assert!(cs.contains("RegisterRefinelMotion(\"row_btn\","));
    assert!(cs.contains("__refinelPendingAnimations.Add(\"card\");"));
    assert!(cs.contains("__refinelPendingAnimations.Add(\"row_btn\");"));
    assert!(cs.contains("RefinelAnimation.Replay(element, spec);"));
    let action_start = cs
        .find("private void Bump()")
        .expect("bump action method emitted");
    let action_body = &cs[action_start..];
    let update_idx = action_body.find("UpdateUi();").expect("UpdateUi call");
    let flush_idx = action_body
        .find("FlushRefinelAnimations();")
        .expect("FlushRefinelAnimations call");
    assert!(update_idx < flush_idx);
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
fn compiles_shadow_strength_with_refinel_shadow_helper() {
    let app = parse_app(SHADOW_RFL).unwrap();
    let bundle = compile_winui3(&app).expect("compile winui3 with shadow");
    let shadow = bundle
        .files
        .get("RefinelShadow.cs")
        .expect("RefinelShadow.cs emitted when shadow used");
    assert!(shadow.contains("CreateDropShadow"));
    assert!(shadow.contains("shadow.Opacity = (float)alpha;"));
    assert!(shadow.contains("shadow.BlurRadius = 12f;"));
    let cs = &bundle.files["HomePage.xaml.cs"];
    assert!(
        cs.contains("RefinelShadow.Apply(card, 35);"),
        "winui3 missing static shadow call:\n{cs}"
    );
    assert!(
        cs.contains("RefinelShadow.Apply(btn,"),
        "winui3 missing dynamic shadow call:\n{cs}"
    );
}

#[test]
fn compiles_declarative_animation_triggers_in_winui3() {
    let source = r##"
(app WinUiTriggerApp
  (screen Home
    (state memo :string "")
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/press_btn)
        (text :id "result" :value "Done" :animate :fade-in :animate-on :submit/memo_input)
        (button :id "press_btn" :label "Press")
        (text-field :id "memo_input" :placeholder "Memo" :bind memo)))))
"##;
    let app = parse_app(source).expect("parse winui trigger app");
    let bundle = compile_winui3(&app).expect("compile winui trigger app");

    let helper = &bundle.files["RefinelAnimation.cs"];
    assert!(helper.contains("public static void Rest(FrameworkElement element, RefinelAnimationSpec spec)"));
    assert!(helper.contains("element.Opacity = Math.Max(0.0, Math.Min(1.0, last.Opacity));"));

    let xaml = &bundle.files["HomePage.xaml"];
    assert!(xaml.contains("Click=\"OnPressBtnClick\""), "trigger-only button should have Click:\n{xaml}");
    assert!(xaml.contains("KeyDown=\"OnMemoInputKeyDown\""), "trigger-only textbox should have KeyDown:\n{xaml}");

    let cs = &bundle.files["HomePage.xaml.cs"];
    assert!(cs.contains("RegisterRefinelMotion(string nodeId, FrameworkElement element, RefinelAnimationSpec spec, bool playOnAppear)"));
    assert!(cs.contains("if (playOnAppear) RefinelAnimation.Play(element, spec); else RefinelAnimation.Rest(element, spec);"));
    assert!(cs.contains("RegisterRefinelMotion(\"card\", card, _animCard, false);"));
    assert!(cs.contains("RegisterRefinelMotion(\"result\", result, _animResult, false);"));
    assert!(cs.contains("private void OnPressBtnClick(object sender, RoutedEventArgs e)"));
    assert!(cs.contains("ReplayRefinelMotion(\"card\");"));
    assert!(cs.contains("private void OnMemoInputKeyDown(object sender, KeyRoutedEventArgs e)"));
    assert!(cs.contains("ReplayRefinelMotion(\"result\");"));
}

#[test]
fn compiles_component_states_on_same_button_in_winui3() {
    let source = r##"
(app StateToggleWinUi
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
    let app = parse_app(source).expect("parse winui component state app");
    let bundle = compile_winui3(&app).expect("compile winui component state app");
    let xaml = &bundle.files["HomePage.xaml"];
    assert!(xaml.contains("toggle_btn__state_0"));
    assert!(xaml.contains("toggle_btn__state_1"));
}

#[test]
fn compile_winui3_applies_percent_size_helper() {
    let source = r##"
(app PercentWinUiApp
  (record Row (label :string))
  (screen Home
    (state rows (list Row) [(Row :label "A")])
    (view
      (vstack :id "root"
        (box :id "half" :width 50% :height 25%)
        (for :id "rows" [row rows] :key (. row label)
          (box :id "row_half" :width 60%))))))
"##;
    let app = parse_app(source).expect("parse percent app");
    let bundle = compile_winui3(&app).expect("compile_winui3 succeeds");
    let xaml = &bundle.files["HomePage.xaml"];
    let cs = &bundle.files["HomePage.xaml.cs"];
    let half_line = xaml
        .lines()
        .find(|l| l.contains("x:Name=\"half\""))
        .expect("half element");
    assert!(!half_line.contains("Width=\"50\""), "half line:\n{half_line}");
    assert!(!half_line.contains("Height=\"25\""), "half line:\n{half_line}");
    assert!(
        cs.contains("RefinelPercentSize.Apply(half, 50, 25);"),
        "static percent helper call missing:\n{cs}"
    );
    assert!(
        cs.contains("RefinelPercentSize.Apply(__grid") || cs.contains("RefinelPercentSize.Apply(__border"),
        "dynamic percent helper call missing:\n{cs}"
    );
    let helper = &bundle.files["RefinelPercentSize.cs"];
    assert!(helper.contains("public static class RefinelPercentSize"));
    assert!(helper.contains("public static void Apply(FrameworkElement element, double? widthPercent, double? heightPercent)"));
    assert!(helper.contains("Parent.ActualWidth * widthPercent / 100.0"));
    assert!(helper.contains("Parent.ActualHeight * heightPercent / 100.0"));
}
