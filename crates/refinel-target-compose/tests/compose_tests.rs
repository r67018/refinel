use refinel_core::{CompileError, TargetCompiler, TargetId, parse_app};
use refinel_target_compose::{ComposeCompiler, compile_compose};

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
fn compiles_counter_example_to_unstyled_jetpack_compose() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    let compiler = ComposeCompiler;
    assert_eq!(compiler.target(), TargetId::Compose);

    let bundle = compiler
        .compile(&app)
        .expect("compose compile should succeed");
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
    assert!(screen.contains(
        "verticalArrangement = Arrangement.spacedBy(RefinelTokens.spaceMd, alignment = Alignment.Top)"
    ));
    assert!(screen.contains("Row("));
    assert!(screen.contains(
        "horizontalArrangement = Arrangement.spacedBy(RefinelTokens.spaceSm, alignment = Alignment.Start)"
    ));
    assert!(screen.contains("horizontalAlignment = Alignment.Start"));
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

#[test]
fn compiles_tasks_example_with_logic_records_enums_and_screen_pure_fns() {
    let app = parse_app(TASKS_EXAMPLE_RFL).expect("examples/tasks.rfl should parse");
    let bundle = compile_compose(&app).expect("compose compile should succeed for tasks.rfl");

    assert_eq!(bundle.target, "compose");
    assert_eq!(bundle.permissions, vec!["clipboard/copy"]);
    assert!(bundle.files.contains_key("RefinelTokens.kt"));
    assert!(bundle.files.contains_key("RefinelCapabilities.kt"));
    assert!(bundle.files.contains_key("RefinelLogic.kt"));
    assert!(bundle.files.contains_key("HomeScreen.kt"));
    assert!(bundle.files.contains_key("TasksApp.kt"));

    let logic = &bundle.files["RefinelLogic.kt"];
    assert!(logic.contains("sealed interface RefinelOption<out T>"));
    assert!(logic.contains("sealed interface RefinelResult<out T, out E>"));
    assert!(logic.contains("data class Task("));
    assert!(logic.contains("sealed interface Filter"));
    assert!(logic.contains("data object All : Filter"));
    assert!(logic.contains("data object Active : Filter"));
    assert!(logic.contains("data object Completed : Filter"));
    assert!(logic.contains("sealed interface ValidationError"));
    assert!(logic.contains("data object Empty : ValidationError"));
    assert!(logic.contains("data class TooLong(val value: Int) : ValidationError"));
    assert!(logic.contains("object RefinelLogic"));
    assert!(logic.contains("fun validateTitle("));
    assert!(logic.contains("fun addTask("));
    assert!(logic.contains("fun toggleTask("));
    assert!(logic.contains("fun filterTasks("));
    assert!(logic.contains("fun sortTasks("));
    assert!(logic.contains("when ("));
    assert!(logic.contains(".copy("));
    assert!(logic.contains("sortBy"));
    assert!(logic.contains("RefinelRuntime.sortByDesc("));

    let screen = &bundle.files["HomeScreen.kt"];
    assert!(screen.contains("import androidx.compose.runtime.key"));
    assert!(screen.contains("private fun formatSummary("));
    assert!(screen.contains("private fun formatError("));
    assert!(screen.contains("private fun formatTaskLines("));
    assert!(screen.contains("fun toggleItem(targetId: Int)"));
    assert!(screen.contains("RefinelLogic.validateTitle("));
    assert!(screen.contains("RefinelClipboard.copy(context,"));
    assert!(screen.contains("when ("));
    assert!(screen.contains(
        "for (task in RefinelLogic.sortTasks(RefinelLogic.filterTasks(tasks, activeFilter))) {"
    ));
    assert!(screen.contains("val __key0 = task.id"));
    assert!(screen.contains("key(__key0) {"));
    assert!(screen.contains(".testTag(\"task_row#${__key0}\")"));
    assert!(screen.contains(".testTag(\"task_toggle_btn#${__key0}\")"));
    assert!(screen.contains(".clickable { toggleItem(task.id) }"));
    assert!(screen.contains(".testTag(\"task_title#${__key0}\")"));
    assert!(screen.contains(".testTag(\"task_priority#${__key0}\")"));
}

#[test]
fn compiles_for_loop_with_key_action_args_and_state_shadowing() {
    let source = r##"
(app ListKeyApp
  (capabilities
    (use clipboard/copy))
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8)
    (radius :md 8))
  (record Entry
    (id :int)
    (title :string))
  (screen Home
    (state entry :string "outer-state")
    (state entries (list Entry)
      [(Entry :id 1 :title "Alpha")
       (Entry :id 2 :title "Beta")])
    (state selected :int 0)
    (action pick [id :int]
      (set! selected id))
    (action copy-entry [title :string]
      (await (clipboard/copy title)))
    (view
      (vstack :id "root" :gap :space/sm :bg :color/bg
        (text :id "outer_label" :value entry :color :color/text)
        (for :id "entry_list" [entry entries] :key (. entry id)
          (hstack :id "entry_row" :gap :space/sm :bg :color/surface :radius :radius/md
            (text :id "entry_title" :value (. entry title) :color :color/text)
            (button :id "pick_btn" :label "Pick" :on-tap (call pick (. entry id)))
            (button :id "copy_btn" :label "Copy" :on-tap (call copy-entry (. entry title)))))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_compose(&app).expect("compose compile should succeed");
    let screen = &bundle.files["HomeScreen.kt"];

    // No `if` node in this screen, so `key` import must come from `has_for`
    assert!(screen.contains("import androidx.compose.runtime.key"));
    assert!(screen.contains("for (entry in entries) {"));
    assert!(screen.contains("val __key0 = entry.id"));
    assert!(screen.contains("key(__key0) {"));
    assert!(screen.contains(".testTag(\"outer_label\")"));
    assert!(screen.contains(".testTag(\"entry_row#${__key0}\")"));
    assert!(screen.contains(".testTag(\"entry_title#${__key0}\")"));
    assert!(screen.contains("text = entry.title,"));
    assert!(screen.contains(".clickable { pick(entry.id) }"));
    assert!(screen.contains(".clickable { coroutineScope.launch { copyEntry(entry.title) } }"));
}

#[test]
fn compiles_for_loop_without_key_using_for_each_indexed() {
    let source = r##"
(app UnkeyedListApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8))
  (screen Home
    (state tags (list :string) ["rust" "kotlin"])
    (view
      (hstack :id "root" :gap :space/sm :bg :color/bg
        (for :id "tag_list" [tag tags]
          (text :id "tag_chip" :value tag :color :color/text))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_compose(&app).expect("compose compile should succeed");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("import androidx.compose.runtime.key"));
    assert!(screen.contains("(tags).forEachIndexed { __key0, tag ->"));
    assert!(screen.contains("key(__key0) {"));
    assert!(screen.contains("text = tag,"));
    assert!(screen.contains(".testTag(\"tag_chip#${__key0}\")"));
}

#[test]
fn compiles_nested_for_loops_and_if_inside_for_with_unique_key_vars() {
    let source = r##"
(app NestedForApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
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
    (state groups (list Group)
      [(Group :id "g1" :cells [(Cell :id 10 :label "One" :active true)])])
    (view
      (vstack :id "root" :gap :space/sm :bg :color/bg
        (for :id "group_list" [group groups] :key (. group id)
          (vstack :id "group_col" :gap :space/sm
            (text :id "group_header" :value (. group id) :color :color/text)
            (for :id "cell_list" [cell (. group cells)] :key (. cell id)
              (if :id "cell_switch" (. cell active)
                (text :id "cell_active" :value (. cell label) :color :color/text)
                (text :id "cell_inactive" :value "Hidden" :color :color/text)))))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_compose(&app).expect("compose compile should succeed");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("for (group in groups) {"));
    assert!(screen.contains("val __key0 = group.id"));
    assert!(screen.contains("key(__key0) {"));
    assert!(screen.contains(".testTag(\"group_col#${__key0}\")"));
    assert!(screen.contains(".testTag(\"group_header#${__key0}\")"));
    assert!(screen.contains("for (cell in group.cells) {"));
    assert!(screen.contains("val __key1 = cell.id"));
    assert!(screen.contains("key(__key1) {"));
    assert!(screen.contains("key(\"cell_switch#${__key0}#${__key1}\") {"));
    assert!(screen.contains("if (cell.active) {"));
    assert!(screen.contains(".testTag(\"cell_active#${__key0}#${__key1}\")"));
    assert!(screen.contains(".testTag(\"cell_inactive#${__key0}#${__key1}\")"));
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
    let bundle = compile_compose(&app).expect("compile_compose succeeds");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(
        !screen.contains("text = \"\","),
        "empty static labels/values must not emit BasicText alongside icons"
    );
    assert!(screen.contains("if (refinelLabel.isNotEmpty()) {"));
    assert!(screen.contains("if (refinelText.isNotEmpty()) {"));
    assert!(screen.contains("text = \"Add\","));
    assert!(screen.contains("contentAlignment = Alignment.Center"));
    assert!(
        !screen.contains(".width(32.dp).height(32.dp).clip(RoundedCornerShape(0.dp)).background(RefinelTokens.Color.accent).clickable { noop() }.padding(horizontal = 16.dp, vertical = 10.dp)"),
        "fixed-size icon-only button must not apply horizontal 16.dp default padding that crushes inner width"
    );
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
    let bundle = compile_compose(&app).expect("compile_compose succeeds");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("Modifier.fillMaxSize().background(RefinelTokens.colorBg)"));
    assert!(!screen.contains(".width(420.dp)"));
    assert!(!screen.contains(".height(800.dp)"));
    assert!(screen.contains(".width(388.dp).height(120.dp)"));
}

#[test]
fn compile_compose_maps_fill_to_scope_weight_and_parent_axis_fill() {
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
    let bundle = compile_compose(&app).expect("compile_compose succeeds");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("Modifier.fillMaxSize().padding(0.dp).testTag(\"root\")"));
    assert!(screen.contains("Modifier.fillMaxWidth().padding(0.dp).testTag(\"v_fill\")"));
    assert!(screen.contains("Modifier.weight(1f).padding(0.dp).testTag(\"v_grow\")"));
    assert!(screen.contains("Modifier.weight(1f).padding(0.dp).testTag(\"h_grow\")"));
    assert!(screen.contains("Modifier.fillMaxHeight().padding(0.dp).testTag(\"h_fill\")"));
    assert!(
        screen.contains(
            "Modifier.fillMaxWidth().fillMaxHeight().padding(0.dp).testTag(\"grid_fill\")"
        )
    );
    assert!(!screen.contains("width(:fill"));
    assert!(!screen.contains(".width(:fill)"));
}

#[test]
fn text_field_on_submit_emits_compose_keyboard_actions() {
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
    let bundle = compile_compose(&app).expect("compile_compose succeeds");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("import androidx.compose.foundation.text.KeyboardActions"));
    assert!(screen.contains("import androidx.compose.foundation.text.KeyboardOptions"));
    assert!(screen.contains("import androidx.compose.ui.text.input.ImeAction"));
    assert!(screen.contains("keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),"));
    assert!(screen.contains("keyboardActions = KeyboardActions(onDone = { submitTask() }),"));
    assert!(screen.contains(
        "keyboardActions = KeyboardActions(onDone = { coroutineScope.launch { copyRow(row.id) } }),"
    ));
}

#[test]
fn compile_compose_supports_http_capabilities() {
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
    let bundle = compile_compose(&app).expect("compile http app for compose");
    assert_eq!(
        bundle.permissions,
        vec![
            "http/get".to_string(),
            "http/post".to_string(),
            "http/post-json".to_string()
        ]
    );
    let caps = &bundle.files["RefinelCapabilities.kt"];
    assert!(caps.contains("import java.net.HttpURLConnection"));
    assert!(caps.contains("import kotlinx.coroutines.withContext"));
    assert!(caps.contains("object RefinelHttp"));
    assert!(
        caps.contains("suspend fun get(urlText: String, headers: List<HttpHeader> = emptyList())")
    );
    assert!(caps.contains(
        "suspend fun post(urlText: String, body: String, headers: List<HttpHeader> = emptyList())"
    ));
    assert!(caps.contains("suspend fun postJson(urlText: String, body: String, headers: List<HttpHeader> = emptyList())"));
    assert!(caps.contains("connection.setRequestProperty(header.name, header.value)"));
    assert!(caps.contains("connection.setRequestProperty(\"Content-Type\", contentType)"));
    assert!(caps.contains("HttpError.InvalidUrl"));
    assert!(caps.contains("HttpError.RequestFailed("));
    assert!(caps.contains("HttpResponse(status, responseHeaders, text)"));
    assert!(caps.contains("withContext(Dispatchers.IO)"));

    let logic = &bundle.files["RefinelLogic.kt"];
    assert!(logic.contains("data class HttpResponse("));
    assert!(logic.contains("data class HttpHeader("));
    assert!(logic.contains("sealed interface HttpError"));
    assert!(logic.contains("data object InvalidUrl"));
    assert!(logic.contains("data class RequestFailed(val value: String)"));

    let screen = &bundle.files["HomeScreen.kt"];
    assert!(screen.contains("suspend fun load() {"));
    assert!(screen.contains("RefinelHttp.get(\"https://example.com/data\")"));
    assert!(screen.contains("RefinelHttp.post(\"https://example.com/data\", payload)"));
    assert!(screen.contains("RefinelHttp.get(\"https://example.com/auth\","));
    assert!(screen.contains("RefinelHttp.post(\"https://example.com/auth\", payload,"));
    assert!(
        screen.contains(
            "RefinelHttp.postJson(\"https://example.com/data\", \"{\\\"done\\\":true}\","
        )
    );
    assert!(screen.contains("response.status"));
    assert!(screen.contains("response.body"));
}

#[test]
fn compiles_animations_to_unified_keyframe_helper_and_checks_structure() {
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
    let bundle = compile_compose(&app).expect("compile_compose should succeed for motion app");

    let runtime = &bundle.files["RefinelAnimation.kt"];
    assert!(runtime.contains("data class RefinelKeyframe("));
    assert!(runtime.contains("data class RefinelCubicBezier("));
    assert!(runtime.contains("fun evaluate(t: Float): Float"));
    assert!(runtime.contains("private fun solveU(targetX: Float): Float"));
    assert!(runtime.contains("private fun refinelFrameAtProgress("));
    assert!(runtime.contains("private fun refinelTimelineFrame("));
    assert!(runtime.contains("fun refinelAnimated("));
    assert!(runtime.contains("keyframes: List<RefinelKeyframe>,"));
    assert!(runtime.contains("durationMs: Int,"));
    assert!(runtime.contains("delayMs: Int,"));
    assert!(runtime.contains("loop: String,"));
    assert!(runtime.contains("curve: RefinelCubicBezier"));
    assert!(
        runtime.contains("LaunchedEffect(keyframes, durationMs, delayMs, loop, curve, replayKey, playOnAppear)")
    );
    assert!(runtime.contains("withFrameNanos"));
    assert!(runtime.contains("\"infinite\" -> raw - floor(raw)"));
    assert!(runtime.contains("\"alternate\" ->"));
    assert!(runtime.contains("else -> raw.coerceIn(0.0, 1.0)"));
    assert!(runtime.contains("alpha = frame.opacity"));
    assert!(runtime.contains("translationX = frame.x"));
    assert!(runtime.contains("translationY = frame.y"));
    assert!(!runtime.contains("scaleX"));
    assert!(!runtime.contains("scaleY"));
    assert!(!runtime.contains("animateFloatAsState"));
    assert!(!runtime.contains("infiniteRepeatable"));
    assert!(!runtime.contains("RepeatMode"));
    assert!(!runtime.contains("\"pulse\""));
    assert!(!runtime.contains("\"bounce\""));
    assert!(!runtime.contains("preset =="));

    let screen = &bundle.files["HomeScreen.kt"];
    assert_eq!(
        screen.matches("refinelAnimated(keyframes").count(),
        8,
        "every animated node must emit one unified keyframe modifier\n{screen}"
    );
    let expected_chains = [
        r#".then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, 0f, 0f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 350, delayMs = 50, loop = "once", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f))).testTag("title")"#,
        r#".then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 1f, 0f, 0f), RefinelKeyframe(50f, 0.55f, 0f, 0f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 1200, delayMs = 0, loop = "infinite", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f))).testTag("cta")"#,
        r#".then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, 0f, 18f), RefinelKeyframe(60f, 1f, 0f, -4f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 600, delayMs = 80, loop = "alternate", curve = RefinelCubicBezier(0.2f, 0.9f, 0.1f, 1f))).testTag("card")"#,
        r#".then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, 0f, 18f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 340, delayMs = 0, loop = "once", curve = RefinelCubicBezier(0.64f, 0f, 0.78f, 0f))).testTag("slide")"#,
        r#".then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 1f, 0f, 0f), RefinelKeyframe(50f, 1f, 0f, -6f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 900, delayMs = 0, loop = "infinite", curve = RefinelCubicBezier(0.34f, 1.56f, 0.64f, 1f))).testTag("floaty")"#,
        r#".then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, 0f, 0f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 300, delayMs = 0, loop = "once", curve = RefinelCubicBezier(0.65f, 0f, 0.35f, 1f))).testTag("ease_io")"#,
        r#".then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, -12f, 0f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 340, delayMs = 0, loop = "once", curve = RefinelCubicBezier(0f, 0f, 1f, 1f))).testTag("item_label#${__key0}")"#,
        r#".then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 1f, 0f, 0f), RefinelKeyframe(50f, 0.88f, 0f, -10f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 1400, delayMs = 0, loop = "infinite", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f))).testTag("notice_box")"#,
    ];
    for expected in expected_chains {
        assert!(
            screen.contains(expected),
            "missing generated animation chain {expected}\n{screen}"
        );
    }
    assert!(!screen.contains("scaleX"));
    assert!(!screen.contains("scaleY"));
    assert!(!screen.contains("animateFloatAsState"));
    assert_eq!(screen.matches("loop = \"alternate\"").count(), 1);
    assert_eq!(screen.matches("loop = \"infinite\"").count(), 3);
    assert_eq!(screen.matches("loop = \"once\"").count(), 4);
}

#[test]
fn named_styles_apply_to_compose_views() {
    let src = r##"(app StyleCompose
  (styles
    (style :subtitle :font "Georgia" :size 12 :weight :bold))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "s1" :value "A" :style :style/subtitle)
        (text :id "s2" :value "B" :style :style/subtitle :size 18)))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_compose(&app).expect("compile");
    let kotlin = &bundle.files["HomeScreen.kt"];
    assert!(kotlin.contains("fontSize = 12.sp"));
    assert!(kotlin.contains("fontSize = 18.sp"));
    assert!(kotlin.contains("Typeface.create(\"Georgia\""));
}

#[test]
fn stacks_map_two_dimensional_align_keywords_to_axes() {
    let src = r##"(app AlignCompose
  (screen Home
    (view
      (vstack :id "root" :align :bottom-trailing
        (hstack :id "row" :align :leading
          (text :id "label" :value "Brand"))
        (vstack :id "panel" :height 120 :align :bottom)))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_compose(&app).expect("compile_compose succeeds");
    let kotlin = &bundle.files["HomeScreen.kt"];

    assert!(kotlin.contains(
        "verticalArrangement = Arrangement.spacedBy(0.dp, alignment = Alignment.Bottom)"
    ));
    assert!(kotlin.contains("horizontalAlignment = Alignment.End"));
    assert!(kotlin.contains(
        "horizontalArrangement = Arrangement.spacedBy(0.dp, alignment = Alignment.Start)"
    ));
    assert!(kotlin.contains("verticalAlignment = Alignment.CenterVertically"));
}

#[test]
fn compose_maps_text_wrap_modes() {
    let src = r##"(app WrapCompose
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :ink :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg :width 200
        (text :id "wrapped" :value "Wrap this long label" :width 120 :wrap :wrap)
        (text :id "single" :value "Keep on one line" :width 120 :wrap :nowrap)
        (text :id "clamped" :value "Truncate this label" :width 120 :wrap :ellipsis)
        (text :id "legacy" :value "Bool alias" :width 120 :wrap false)))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_compose(&app).expect("compile_compose succeeds");
    let kotlin = &bundle.files["HomeScreen.kt"];

    let block_for = |value: &str| {
        let needle = format!("text = \"{value}\"");
        let start = kotlin
            .find(&needle)
            .unwrap_or_else(|| panic!("missing text block for {value}"));
        let rest = &kotlin[start + needle.len()..];
        let end = rest.find("BasicText(").unwrap_or(rest.len());
        &kotlin[start..start + needle.len() + end]
    };

    let wrapped = block_for("Wrap this long label");
    assert!(!wrapped.contains("softWrap = false"));
    assert!(!wrapped.contains("TextOverflow.Ellipsis"));

    let single = block_for("Keep on one line");
    assert!(single.contains("softWrap = false,"));
    assert!(single.contains("maxLines = 1,"));
    assert!(!single.contains("TextOverflow.Ellipsis"));

    let clamped = block_for("Truncate this label");
    assert!(clamped.contains("softWrap = false,"));
    assert!(clamped.contains("maxLines = 1,"));
    assert!(clamped.contains("overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,"));

    let legacy = block_for("Bool alias");
    assert!(legacy.contains("softWrap = false,"));
    assert!(legacy.contains("maxLines = 1,"));
}

#[test]
fn compiles_borders_and_border_colors() {
    let app = parse_app(BORDER_RFL).expect("parse");
    let bundle = compile_compose(&app).expect("compile_compose succeeds");
    let kotlin = &bundle.files["HomeScreen.kt"];

    assert!(kotlin.contains("import androidx.compose.foundation.border"));
    assert!(kotlin.contains(
        ".border(1.dp, RefinelTokens.colorStroke, RoundedCornerShape(0.dp))"
    ));
    assert!(kotlin.contains(
        ".border(RefinelTokens.spaceThin, RefinelTokens.colorStroke, RoundedCornerShape(RefinelTokens.radiusMd))"
    ));
    assert!(kotlin.contains(
        ".border(2.dp, RefinelTokens.hexColor(\"#FF0000\"), RoundedCornerShape(6.dp))"
    ));
    assert!(kotlin.contains(
        ".border(1.dp, RefinelTokens.defaultForeground, RoundedCornerShape(0.dp))"
    ));
    assert!(kotlin.contains(
        ".border(RefinelTokens.spaceThin, RefinelTokens.defaultForeground, RoundedCornerShape(0.dp))"
    ));
    assert!(kotlin.contains(
        ".border(2.dp, RefinelTokens.defaultForeground, RoundedCornerShape(0.dp))"
    ));
    assert!(kotlin.contains(
        ".border(1.dp, RefinelTokens.hexColor(\"#00FF00\"), RoundedCornerShape(0.dp))"
    ));
}

#[test]
fn compiles_actions_that_replay_node_animations() {
    let source = r##"(app AnimateActionCompose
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
    let bundle = compile_compose(&app).expect("compile compose animate action app");

    let runtime = &bundle.files["RefinelAnimation.kt"];
    assert!(runtime.contains("replayKey: Int = 0"));
    assert!(
        runtime.contains("LaunchedEffect(keyframes, durationMs, delayMs, loop, curve, replayKey, playOnAppear)")
    );
    assert!(runtime.contains("remember(keyframes, durationMs, delayMs, loop, curve, replayKey)"));

    let screen = &bundle.files["HomeScreen.kt"];
    assert!(screen.contains("import androidx.compose.runtime.mutableStateMapOf"));
    assert!(
        screen.contains("val __refinelAnimTicks = remember { mutableStateMapOf<String, Int>() }")
    );
    assert!(
        screen.contains("__refinelAnimTicks[\"card\"] = (__refinelAnimTicks[\"card\"] ?: 0) + 1")
    );
    assert!(screen.contains(
        "loop = \"infinite\", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f), replayKey = __refinelAnimTicks[\"card\"] ?: 0)).testTag(\"card\")"
    ));
    assert!(screen.contains(
        "loop = \"once\", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f), replayKey = __refinelAnimTicks[\"cta\"] ?: 0)).testTag(\"cta\")"
    ));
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
fn compiles_shadow_strength_to_compose_shadow_modifier() {
    let app = parse_app(SHADOW_RFL).unwrap();
    let bundle = compile_compose(&app).expect("compile compose with shadow");
    let screen = &bundle.files["HomeScreen.kt"];
    assert!(screen.contains("import androidx.compose.ui.draw.shadow"));
    assert!(
        screen.contains("Color.Black.copy(alpha = 0.35f)"),
        "compose missing shadow alpha:\n{screen}"
    );
    assert!(
        screen.contains(".shadow(elevation =") && screen.contains("shape = RoundedCornerShape(RefinelTokens.radiusMd)"),
        "compose missing shadow modifier:\n{screen}"
    );
    assert!(
        screen.contains("((depth + 10) / 100f).coerceIn(0f, 1f)")
            || screen.contains("coerceIn(0f, 1f)"),
        "compose missing dynamic shadow alpha:\n{screen}"
    );
    let label_start = screen.find("testTag(\"label\")").unwrap_or(0);
    let _ = label_start;
}

#[test]
fn compiles_declarative_animation_triggers_in_compose() {
    let source = r##"
(app ComposeTriggerApp
  (screen Home
    (state memo :string "")
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/press_btn)
        (text :id "result" :value "Done" :animate :fade-in :animate-on :submit/memo_input)
        (button :id "press_btn" :label "Press")
        (text-field :id "memo_input" :placeholder "Memo" :bind memo)))))
"##;
    let app = parse_app(source).expect("parse compose trigger app");
    let bundle = compile_compose(&app).expect("compile compose trigger app");

    let runtime = &bundle.files["RefinelAnimation.kt"];
    assert!(runtime.contains("playOnAppear: Boolean = true"));
    assert!(runtime.contains("if (!playOnAppear && replayKey == 0) return@LaunchedEffect"));
    assert!(runtime.contains("refinelFrameAtProgress(keyframes, curve, 1f)"));

    let screen = &bundle.files["HomeScreen.kt"];
    assert!(screen.contains("import androidx.compose.runtime.mutableStateMapOf"));
    assert!(screen.contains("import androidx.compose.foundation.text.KeyboardActions"));
    assert!(screen.contains(
        "loop = \"infinite\", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f), replayKey = __refinelAnimTicks[\"card\"] ?: 0, playOnAppear = false"
    ));
    assert!(screen.contains(
        "loop = \"once\", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f), replayKey = __refinelAnimTicks[\"result\"] ?: 0, playOnAppear = false"
    ));
    assert!(screen.contains("__refinelAnimTicks[\"card\"] = (__refinelAnimTicks[\"card\"] ?: 0) + 1"));
    assert!(screen.contains("__refinelAnimTicks[\"result\"] = (__refinelAnimTicks[\"result\"] ?: 0) + 1"));
    assert!(screen.contains("KeyboardActions(onDone ="));
}

#[test]
fn compiles_component_states_on_same_button_in_compose() {
    let source = r##"
(app StateToggleCompose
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
    let app = parse_app(source).expect("parse compose component state app");
    let bundle = compile_compose(&app).expect("compile compose component state app");
    let screen = &bundle.files["HomeScreen.kt"];
    assert!(screen.contains("if (active) {"));
    assert!(screen.contains("\"On\""));
    assert!(screen.contains("\"Off\""));
}

#[test]
fn compile_compose_emits_fractional_fill_for_percent_sizes() {
    let source = r##"
(app PercentComposeApp
  (screen Home
    (view
      (vstack :id "root"
        (box :id "half" :width 50% :height 25%)))))
"##;
    let app = parse_app(source).expect("parse percent app");
    let bundle = compile_compose(&app).expect("compile_compose succeeds");
    let screen = &bundle.files["HomeScreen.kt"];
    assert!(
        screen.contains(".fillMaxWidth(0.5f).fillMaxHeight(0.25f)"),
        "compose percent modifiers missing:\n{screen}"
    );
    assert!(!screen.contains(":width 50%"));
}

#[test]
fn compile_compose_navigation_shared_state_and_typed_params() {
    let source = include_str!("../../../examples/notes.rfl");
    let app = parse_app(source).expect("parse notes.rfl");
    let bundle = compile_compose(&app).expect("compile notes.rfl for compose");

    assert!(bundle.files.contains_key("RefinelAppStore.kt"));
    assert!(bundle.files.contains_key("HomeScreen.kt"));
    assert!(bundle.files.contains_key("DetailScreen.kt"));
    assert!(bundle.files.contains_key("SettingsScreen.kt"));
    assert!(bundle.files.contains_key("NotesApp.kt"));

    let store = &bundle.files["RefinelAppStore.kt"];
    assert!(store.contains("data class Detail(val noteId: Int) : RefinelRoute"));
    assert!(store.contains("val notesState = mutableStateOf<List<Note>>"));
    assert!(store.contains("fun navigate(route: RefinelRoute)"));
    assert!(store.contains("fun replace(route: RefinelRoute)"));
    assert!(store.contains("fun back()"));
    assert!(store.contains("fun goHome()"));
    assert!(store.contains("fun openSettings()"));

    let detail = &bundle.files["DetailScreen.kt"];
    assert!(detail.contains("fun DetailScreen(__refinelStore: RefinelAppStore, noteId: Int)"));
    assert!(detail.contains("var notes by __refinelStore.notesState"));
    assert!(detail.contains("__refinelStore.back()"));
    assert!(detail.contains("__refinelStore.goHome()"));

    let entry = &bundle.files["NotesApp.kt"];
    assert!(entry.contains("is RefinelRoute.Detail -> DetailScreen(store, route.noteId)"));
    assert!(entry.contains("Modifier.layout { _, _ -> layout(0, 0) {} }"));
}

#[test]
fn compile_compose_supports_platform_standard_layout_primitives() {
    let source = r##"
(app LayoutStdCompose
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
    let bundle = compile_compose(&app).expect("compile_compose");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("Arrangement.SpaceBetween"));
    assert!(screen.contains("Spacer(modifier = Modifier.weight(1f))"));
    assert!(screen.contains("FlowRow("));
    assert!(screen.contains(".verticalScroll(rememberScrollState())"));
    assert!(screen.contains(".clickable { inc() }"));
    assert!(screen.contains(".padding(horizontal = 14.dp, vertical = 10.dp)"));
    assert!(!screen.contains("} else {"));
}

#[test]
fn compile_compose_visual_and_interaction_expression() {
    let source = r##"
(app VisualComposeShowcase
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
    let bundle = compile_compose(&app).expect("compile_compose");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("Brush.linearGradient("), "missing linearGradient:\n{screen}");
    assert!(screen.contains(".blur(3.dp)"), "missing blur:\n{screen}");
    assert!(screen.contains("rotationZ = 15f"), "missing rotationZ:\n{screen}");
    assert!(screen.contains("scaleX = 1.15f"), "missing scaleX:\n{screen}");
    assert!(screen.contains("buildAnnotatedString"), "missing rich text AnnotatedString:\n{screen}");
    assert!(screen.contains("lineHeight = 26.sp"), "missing lineHeight:\n{screen}");
    assert!(screen.contains("letterSpacing = (0.8f).sp"), "missing letterSpacing:\n{screen}");
    assert!(screen.contains("maxLines = (3).toInt().coerceAtLeast(1)"), "missing maxLines:\n{screen}");
    assert!(screen.contains("TextDecoration.Underline"), "missing Underline:\n{screen}");
    assert!(screen.contains("TextDecoration.LineThrough"), "missing LineThrough:\n{screen}");
    assert!(screen.contains("RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp, bottomEnd = 4.dp, bottomStart = 4.dp)"), "missing per-corner RoundedCornerShape:\n{screen}");
    assert!(screen.contains("drawWithContent"), "missing per-side border drawWithContent:\n{screen}");
    assert!(screen.contains("__refinelHovered"), "missing hover tracking:\n{screen}");
    assert!(screen.contains("__refinelPressed"), "missing press tracking:\n{screen}");
    assert!(screen.contains("__refinelFocused"), "missing focus tracking:\n{screen}");
}

#[test]
fn compile_compose_screen_lifecycle_hooks_single_and_multi_screen() {
    let single_src = r##"
(app SingleLifecycleCompose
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
    let single_bundle = compile_compose(&single_app).expect("compile single");
    let single_home = &single_bundle.files["HomeScreen.kt"];
    assert!(single_home.contains("import androidx.compose.runtime.LaunchedEffect"));
    assert!(single_home.contains("import androidx.compose.runtime.DisposableEffect"));
    assert!(single_home.contains("LaunchedEffect(Unit) {\n        load()\n    }"));
    assert!(single_home.contains("DisposableEffect(Unit) {\n        onDispose {\n            cleanup()\n        }\n    }"));
    assert!(!single_home.contains("isActive"));

    let multi_src = r##"
(app MultiLifecycleCompose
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
    (action flush-detail []
      (match (http/get "https://api.example.com/leave")
        (case (ok res) (set! detail-body (. res body)))
        (case (err e) (set! detail-body "Done"))))
    (action go-back [] (back))
    (on-appear (call fetch-detail item-id))
    (on-disappear (call flush-detail))
    (view
      (vstack :id "detail_root" :bg :color/bg
        (text :id "detail_txt" :value detail-body :color :color/text)
        (button :id "back_btn" :label "Back" :on-tap (call go-back))))))
"##;
    let multi_app = parse_app(multi_src).expect("parse multi");
    let multi_bundle = compile_compose(&multi_app).expect("compile multi");
    let entry = &multi_bundle.files["MultiLifecycleCompose.kt"];
    assert!(entry.contains("is RefinelRoute.Home -> HomeScreen(store, isActive = isTop)"));
    assert!(entry.contains("is RefinelRoute.Detail -> DetailScreen(store, route.itemId, isActive = isTop)"));

    let multi_home = &multi_bundle.files["HomeScreen.kt"];
    assert!(multi_home.contains("fun HomeScreen(__refinelStore: RefinelAppStore, isActive: Boolean = true)"));
    assert!(multi_home.contains("LaunchedEffect(isActive)"));
    assert!(multi_home.contains("__refinelStore.appendLog(\"home-in\")"));
    assert!(multi_home.contains("DisposableEffect(isActive)"));
    assert!(multi_home.contains("__refinelStore.appendLog(\"home-out\")"));

    let multi_detail = &multi_bundle.files["DetailScreen.kt"];
    assert!(multi_detail.contains("import kotlinx.coroutines.MainScope"));
    assert!(multi_detail.contains("fetchDetail(itemId)"));
    assert!(multi_detail.contains("MainScope().launch"));
    assert!(multi_detail.contains("flushDetail()"));
}

#[test]
fn compile_compose_node_and_screen_on_change_hooks() {
    let source = r##"
(app OnChangeCompose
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
    let bundle = compile_compose(&app).expect("compile");
    let home = &bundle.files["HomeScreen.kt"];
    assert!(home.contains("import androidx.compose.runtime.LaunchedEffect"));
    assert!(home.contains("var __refinelWatchInit0 by remember { mutableStateOf(false) }"));
    assert!(home.contains("LaunchedEffect(query)"));
    assert!(home.contains("fetchResults(query)"));
    assert!(home.contains("onValueChange = { query = it; markEdited() }"));
    assert!(home.contains("onValueChange = { notes = it; markEdited() }"));
    assert!(home.contains("onValueChange = { secret = it; markEdited() }"));
}

#[test]
fn compile_compose_grid_constraints_aspect_ratio_and_viewport() {
    let source = r##"
(app ResponsiveComposeApp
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
            (box :id "hero" :width :fill :aspect-ratio "16:9" :bg :color/surface :radius :radius/md)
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
    let bundle = compile_compose(&app).expect("compile_compose");
    assert!(bundle.files.contains_key("RefinelLayout.kt"));
    let layout = &bundle.files["RefinelLayout.kt"];
    assert!(layout.contains("fun RefinelGrid("));
    assert!(layout.contains("fun Modifier.refinelPercentConstraints("));

    let screen = &bundle.files["HomeScreen.kt"];
    assert!(screen.contains("BoxWithConstraints(modifier = Modifier.fillMaxSize())"));
    assert!(screen.contains("val refinelViewportWidth = maxWidth.value.toDouble()"));
    assert!(screen.contains("RefinelGrid("));
    assert!(screen.contains("columnGap = 12.dp"));
    assert!(screen.contains("rowGap = 20.dp"));
    assert!(screen.contains(".widthIn(min = Dp.Unspecified, max = 720.dp)"));
    assert!(screen.contains(".widthIn(min = 180.dp, max = 280.dp)"));
    assert!(screen.contains(".refinelPercentConstraints(maxHeightFraction = 0.9f)"));
    assert!(screen.contains(".aspectRatio("));
}
