use refinel_core::{CompileError, TargetCompiler, TargetId, parse_app};
use refinel_target_winui3::{WinUi3Compiler, compile_winui3};

const TASKS_EXAMPLE_RFL: &str = include_str!("../../../examples/tasks.rfl");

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
    assert!(xaml.contains("<StackPanel x:Name=\"task_list\" Orientation=\"Vertical\" Spacing=\"8\" />"));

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
    assert!(xaml.contains("<StackPanel x:Name=\"entry_list\" Orientation=\"Vertical\" Spacing=\"12\" />"));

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
    let pick_arg_pos = cs.find("= entry.Id;").expect("should capture entry.Id into local var");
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

    assert!(xaml.contains("<StackPanel x:Name=\"tag_list\" Orientation=\"Horizontal\" Spacing=\"8\" />"));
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
    assert!(xaml.contains("<StackPanel x:Name=\"group_list\" Orientation=\"Vertical\" Spacing=\"8\" />"));
    assert!(cs.contains("group_list.Visibility = condGroupsToggle ? Visibility.Visible : Visibility.Collapsed;"));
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

    assert!(!xaml.contains("Text=\"\""), "empty static labels/values must not emit TextBlock in XAML");
    assert!(xaml.contains("HorizontalAlignment=\"Center\" VerticalAlignment=\"Center\" />"));
    assert!(xaml.contains("x:Name=\"check_btn\"") && xaml.contains("Padding=\"0\""));
    assert!(xaml.contains("Text=\"Add\""));
    assert!(cs.contains("dyn_btn_label.Visibility = string.IsNullOrEmpty(dyn_btn_label.Text) ? Visibility.Collapsed : Visibility.Visible;"));
    assert!(cs.contains("Padding = new Thickness(0),"));
    assert!(!cs.contains("Text = \"\","), "empty static labels/values inside for-loops must not emit TextBlock");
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
    assert!(caps.contains("new System.Net.Http.HttpRequestMessage(System.Net.Http.HttpMethod.Get, uri)"));
    assert!(caps.contains("System.Net.Http.HttpMethod.Post, uri"));
    assert!(caps.contains("MediaTypeHeaderValue.Parse(header.Value)"));
    assert!(caps.contains("new HttpError.InvalidUrl()"));
    assert!(caps.contains("new HttpError.RequestFailed(error.Message)"));
    assert!(caps.contains("new RefinelResult<HttpResponse, HttpError>.Ok("));

    let logic = &bundle.files["RefinelLogic.cs"];
    assert!(logic.contains("public sealed record HttpHeader(string Name, string Value);"));
    assert!(logic.contains("public sealed record HttpResponse(int Status, List<HttpHeader> Headers, string Body)"));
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
    assert!(cs.contains("await RefinelHttp.PostJsonAsync(\"https://example.com/data\", \"{\\\"done\\\":true}\","));
}
