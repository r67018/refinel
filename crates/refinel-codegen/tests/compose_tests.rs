#[path = "support/compose_typecheck.rs"]
mod compose_typecheck;

use refinel_codegen::{ComposeCompiler, compile_compose};
use refinel_core::{CompileError, RewriteOp, TargetCompiler, TargetId, apply_rewrites, parse_app};
use std::collections::BTreeMap;

fn compose_typecheck_bundle(files: &BTreeMap<String, String>, label: &str) {
    compose_typecheck::compose_typecheck_bundle(files, label);
}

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
    assert!(screen.contains("var count by remember { mutableStateOf<Long>(0L) }"));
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
    compose_typecheck_bundle(&bundle.files, "counter_example");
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
    compose_typecheck_bundle(&bundle.files, "native_caps_and_fonts");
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
    compose_typecheck_bundle(&bundle.files, "material_icons");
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
    assert!(logic.contains("data class TooLong(val value: Long) : ValidationError"));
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
    assert!(screen.contains("fun toggleItem(targetId: Long)"));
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
    compose_typecheck_bundle(&bundle.files, "tasks_example");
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
    compose_typecheck_bundle(&bundle.files, "nested_for_loops");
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

    assert!(
        screen.contains(
            "Modifier.fillMaxSize().safeDrawingPadding().testTag(\"root\").padding(0.dp)"
        )
    );
    assert!(screen.contains("Modifier.fillMaxWidth().testTag(\"v_fill\").padding(0.dp)"));
    assert!(screen.contains("Modifier.weight(1f).testTag(\"v_grow\").padding(0.dp)"));
    assert!(screen.contains("Modifier.weight(1f).testTag(\"h_grow\").padding(0.dp)"));
    assert!(screen.contains("Modifier.fillMaxHeight().testTag(\"h_fill\").padding(0.dp)"));
    assert!(
        screen.contains(
            "Modifier.fillMaxWidth().fillMaxHeight().testTag(\"grid_fill\").padding(0.dp)"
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
    compose_typecheck_bundle(&bundle.files, "http_capabilities");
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
    assert!(runtime.contains(
        "LaunchedEffect(keyframes, durationMs, delayMs, loop, curve, replayKey, playOnAppear)"
    ));
    assert!(runtime.contains("withFrameNanos"));
    assert!(runtime.contains("\"infinite\" -> raw - floor(raw)"));
    assert!(runtime.contains("\"alternate\" ->"));
    assert!(runtime.contains("else -> raw.coerceIn(0.0, 1.0)"));
    assert!(runtime.contains("alpha = frame.opacity"));
    assert!(runtime.contains("translationX = frame.x"));
    assert!(runtime.contains("translationY = frame.y"));
    assert!(runtime.contains("scaleX = frame.scale"));
    assert!(runtime.contains("scaleY = frame.scale"));
    assert!(runtime.contains("rotationZ = frame.rotation"));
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
        r#".testTag("title").then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, 0f, 0f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 350, delayMs = 50, loop = "once", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f)))"#,
        r#".testTag("cta").padding(horizontal = 16.dp, vertical = 10.dp).then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 1f, 0f, 0f), RefinelKeyframe(50f, 0.55f, 0f, 0f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 1200, delayMs = 0, loop = "infinite", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f)))"#,
        r#".testTag("card").padding(0.dp).then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, 0f, 18f), RefinelKeyframe(60f, 1f, 0f, -4f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 600, delayMs = 80, loop = "alternate", curve = RefinelCubicBezier(0.2f, 0.9f, 0.1f, 1f)))"#,
        r#".testTag("slide").then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, 0f, 18f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 340, delayMs = 0, loop = "once", curve = RefinelCubicBezier(0.64f, 0f, 0.78f, 0f)))"#,
        r#".testTag("floaty").then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 1f, 0f, 0f), RefinelKeyframe(50f, 1f, 0f, -6f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 900, delayMs = 0, loop = "infinite", curve = RefinelCubicBezier(0.34f, 1.56f, 0.64f, 1f)))"#,
        r#".testTag("ease_io").then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, 0f, 0f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 300, delayMs = 0, loop = "once", curve = RefinelCubicBezier(0.65f, 0f, 0.35f, 1f)))"#,
        r#".testTag("item_label#${__key0}").then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 0f, -12f, 0f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 340, delayMs = 0, loop = "once", curve = RefinelCubicBezier(0f, 0f, 1f, 1f)))"#,
        r#".testTag("notice_box").padding(0.dp).then(refinelAnimated(keyframes = listOf(RefinelKeyframe(0f, 1f, 0f, 0f), RefinelKeyframe(50f, 0.88f, 0f, -10f), RefinelKeyframe(100f, 1f, 0f, 0f)), durationMs = 1400, delayMs = 0, loop = "infinite", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f)))"#,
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
    compose_typecheck_bundle(&bundle.files, "unified_keyframe_animations");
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
    assert!(kotlin.contains(".border(1.dp, RefinelTokens.colorStroke, RoundedCornerShape(0.dp))"));
    assert!(kotlin.contains(
        ".border(RefinelTokens.spaceThin, RefinelTokens.colorStroke, RoundedCornerShape(RefinelTokens.radiusMd))"
    ));
    assert!(
        kotlin.contains(
            ".border(2.dp, RefinelTokens.hexColor(\"#FF0000\"), RoundedCornerShape(6.dp))"
        )
    );
    assert!(
        kotlin.contains(".border(1.dp, RefinelTokens.defaultForeground, RoundedCornerShape(0.dp))")
    );
    assert!(kotlin.contains(
        ".border(RefinelTokens.spaceThin, RefinelTokens.defaultForeground, RoundedCornerShape(0.dp))"
    ));
    assert!(
        kotlin.contains(".border(2.dp, RefinelTokens.defaultForeground, RoundedCornerShape(0.dp))")
    );
    assert!(
        kotlin.contains(
            ".border(1.dp, RefinelTokens.hexColor(\"#00FF00\"), RoundedCornerShape(0.dp))"
        )
    );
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
    assert!(runtime.contains(
        "LaunchedEffect(keyframes, durationMs, delayMs, loop, curve, replayKey, playOnAppear)"
    ));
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
        "loop = \"infinite\", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f), replayKey = __refinelAnimTicks[\"card\"] ?: 0))"
    ));
    assert!(screen.contains(
        "loop = \"once\", curve = RefinelCubicBezier(0.33f, 1f, 0.68f, 1f), replayKey = __refinelAnimTicks[\"cta\"] ?: 0))"
    ));
    assert!(screen.contains(".testTag(\"card\")"));
    assert!(screen.contains(".testTag(\"cta\")"));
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
        screen.contains(".shadow(elevation =")
            && screen.contains("shape = RoundedCornerShape(RefinelTokens.radiusMd)"),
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
    assert!(
        screen.contains("__refinelAnimTicks[\"card\"] = (__refinelAnimTicks[\"card\"] ?: 0) + 1")
    );
    assert!(
        screen
            .contains("__refinelAnimTicks[\"result\"] = (__refinelAnimTicks[\"result\"] ?: 0) + 1")
    );
    assert!(screen.contains("KeyboardActions(onDone ="));
    compose_typecheck_bundle(&bundle.files, "declarative_animation_triggers");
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
    assert!(store.contains("data class Detail(val noteId: Long) : RefinelRoute"));
    assert!(store.contains("val notesState = mutableStateOf<List<Note>>"));
    assert!(store.contains("fun navigate(route: RefinelRoute)"));
    assert!(store.contains("fun replace(route: RefinelRoute)"));
    assert!(store.contains("fun back()"));
    assert!(store.contains("fun goHome()"));
    assert!(store.contains("fun openSettings()"));

    let detail = &bundle.files["DetailScreen.kt"];
    assert!(detail.contains("fun DetailScreen(__refinelStore: RefinelAppStore, noteId: Long)"));
    assert!(detail.contains("var notes by __refinelStore.notesState"));
    assert!(detail.contains("__refinelStore.back()"));
    assert!(detail.contains("__refinelStore.goHome()"));

    let entry = &bundle.files["NotesApp.kt"];
    assert!(
        entry.contains(
            "is RefinelRoute.Detail -> DetailScreen(store, route.noteId, isActive = isTop)"
        )
    );
    let home = &bundle.files["HomeScreen.kt"];
    assert!(home.contains(".clearAndSetSemantics {}"));
    compose_typecheck_bundle(&bundle.files, "navigation_notes");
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
    assert!(screen.contains("Spacer(modifier = Modifier.weight(1f).testTag(\"sp\"))"));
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

    assert!(
        screen.contains("Brush.linearGradient("),
        "missing linearGradient:\n{screen}"
    );
    assert!(screen.contains(".blur(3.dp)"), "missing blur:\n{screen}");
    assert!(
        screen.contains("rotationZ = 15f"),
        "missing rotationZ:\n{screen}"
    );
    assert!(
        screen.contains("scaleX = 1.15f"),
        "missing scaleX:\n{screen}"
    );
    assert!(
        screen.contains("buildAnnotatedString"),
        "missing rich text AnnotatedString:\n{screen}"
    );
    assert!(
        screen.contains("lineHeight = 26.sp"),
        "missing lineHeight:\n{screen}"
    );
    assert!(
        screen.contains("letterSpacing = (0.8f).sp"),
        "missing letterSpacing:\n{screen}"
    );
    assert!(
        screen.contains("maxLines = (3).toInt().coerceAtLeast(1)"),
        "missing maxLines:\n{screen}"
    );
    assert!(
        screen.contains("TextDecoration.Underline"),
        "missing Underline:\n{screen}"
    );
    assert!(
        screen.contains("TextDecoration.LineThrough"),
        "missing LineThrough:\n{screen}"
    );
    assert!(screen.contains("RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp, bottomEnd = 4.dp, bottomStart = 4.dp)"), "missing per-corner RoundedCornerShape:\n{screen}");
    assert!(
        screen.contains("drawWithContent"),
        "missing per-side border drawWithContent:\n{screen}"
    );
    assert!(
        screen.contains("__refinelHovered"),
        "missing hover tracking:\n{screen}"
    );
    assert!(
        screen.contains("__refinelPressed"),
        "missing press tracking:\n{screen}"
    );
    assert!(
        screen.contains("__refinelFocused"),
        "missing focus tracking:\n{screen}"
    );
    compose_typecheck_bundle(&bundle.files, "visual_and_interaction_expression");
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
    assert!(single_home.contains(
        "DisposableEffect(Unit) {\n        onDispose {\n            cleanup()\n        }\n    }"
    ));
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
    assert!(
        entry.contains(
            "is RefinelRoute.Detail -> DetailScreen(store, route.itemId, isActive = isTop)"
        )
    );

    let multi_home = &multi_bundle.files["HomeScreen.kt"];
    assert!(
        multi_home
            .contains("fun HomeScreen(__refinelStore: RefinelAppStore, isActive: Boolean = true)")
    );
    assert!(multi_home.contains("LaunchedEffect(isActive)"));
    assert!(multi_home.contains("__refinelStore.appendLog(\"home-in\")"));
    assert!(multi_home.contains("DisposableEffect(isActive)"));
    assert!(multi_home.contains("__refinelStore.appendLog(\"home-out\")"));

    let multi_detail = &multi_bundle.files["DetailScreen.kt"];
    assert!(multi_detail.contains("import kotlinx.coroutines.MainScope"));
    assert!(multi_detail.contains("fetchDetail(itemId)"));
    assert!(multi_detail.contains("MainScope().launch"));
    assert!(multi_detail.contains("flushDetail()"));
    compose_typecheck_bundle(&single_bundle.files, "lifecycle_single");
    compose_typecheck_bundle(&multi_bundle.files, "lifecycle_multi");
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

#[test]
fn compile_compose_image_assets_network_and_internet_permission() {
    // 1. Local asset only -> RefinelImage.kt emitted, NO INTERNET permission
    let local_src = r##"
(app LocalImgApp
  (assets
    (image :hero "assets/hero.png"))
  (screen Home
    (view
      (vstack :id "root"
        (image :id "hero_img" :src :asset/hero :alt "Hero banner" :fit :contain :width 200 :height 120)))))
"##;
    let local_app = parse_app(local_src).expect("parse local img");
    let local_bundle = compile_compose(&local_app).expect("compile local img");
    assert!(local_bundle.files.contains_key("RefinelImage.kt"));
    assert!(
        !local_bundle
            .permissions
            .iter()
            .any(|p| p == "android.permission.INTERNET")
    );
    let img_helper = &local_bundle.files["RefinelImage.kt"];
    assert!(img_helper.contains("BitmapFactory.decodeStream"));
    assert!(img_helper.contains("asImageBitmap()"));
    assert!(img_helper.contains("context.assets.open("));
    assert!(img_helper.contains("getIdentifier("));
    assert!(img_helper.contains("HttpURLConnection"));
    let local_screen = &local_bundle.files["HomeScreen.kt"];
    assert!(local_screen.contains("RefinelImage("));
    assert!(local_screen.contains("src = \"assets/hero.png\""));
    assert!(local_screen.contains("alt = \"Hero banner\""));
    assert!(local_screen.contains("contentScale = ContentScale.Fit"));
    assert!(!local_screen.contains("androidx.compose.material"));

    // 2. Literal https:// -> emits android.permission.INTERNET
    let remote_src = r##"
(app RemoteImgApp
  (screen Home
    (view
      (vstack :id "root"
        (image :id "net_img" :src "https://example.com/pic.png" :alt "Remote" :fit :fill)))))
"##;
    let remote_app = parse_app(remote_src).expect("parse remote img");
    let remote_bundle = compile_compose(&remote_app).expect("compile remote img");
    assert!(
        remote_bundle
            .permissions
            .contains(&"android.permission.INTERNET".to_string())
    );
    assert!(remote_bundle.files["HomeScreen.kt"].contains("ContentScale.FillBounds"));

    // 3. Dynamic :src expr -> emits android.permission.INTERNET deduplicated
    let dyn_src = r##"
(app DynImgApp
  (screen Home
    (state pic-url :string "assets/a.png")
    (view
      (vstack :id "root"
        (image :id "dyn1" :src pic-url :alt "Dynamic 1" :fit :cover)
        (image :id "dyn2" :src "https://example.com/b.png" :alt "Dynamic 2")))))
"##;
    let dyn_app = parse_app(dyn_src).expect("parse dyn img");
    let dyn_bundle = compile_compose(&dyn_app).expect("compile dyn img");
    assert_eq!(
        dyn_bundle
            .permissions
            .iter()
            .filter(|p| p.as_str() == "android.permission.INTERNET")
            .count(),
        1
    );
    assert!(dyn_bundle.files["HomeScreen.kt"].contains("src = picUrl"));
    assert!(dyn_bundle.files["HomeScreen.kt"].contains("ContentScale.Crop"));

    compose_typecheck_bundle(&local_bundle.files, "image_local");
    compose_typecheck_bundle(&remote_bundle.files, "image_remote");
    compose_typecheck_bundle(&dyn_bundle.files, "image_dynamic");

    // 4. Bare app without Image omits RefinelImage.kt
    let bare_app = parse_app(COUNTER_RFL).expect("parse counter");
    let bare_bundle = compile_compose(&bare_app).expect("compile counter");
    assert!(!bare_bundle.files.contains_key("RefinelImage.kt"));
}

#[test]
fn compile_compose_date_picker_dialog_with_bounds_and_optin() {
    let src = r##"
(app DatePickerComposeApp
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :ink :light "#0F172A" :dark "#F8FAFC"))
  (state shared-date :string "2026-05-01")
  (screen Home
    (state locked :bool false)
    (state log :string "")
    (action picked [] (set! log shared-date))
    (view
      (vstack :id "root"
        (date-picker :id "due" :bind shared-date :min "2026-01-01" :max "2026-12-31"
                     :placeholder "Pick date" :disabled locked :accent :color/accent
                     :color :color/ink :on-change (call picked))))))
"##;
    let app = parse_app(src).expect("parse date-picker");
    let bundle = compile_compose(&app).expect("compile date-picker");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("@OptIn(ExperimentalMaterial3Api::class)"));
    assert!(screen.contains("import androidx.compose.material3.DatePicker"));
    assert!(screen.contains("import androidx.compose.material3.DatePickerDialog"));
    assert!(screen.contains("import androidx.compose.material3.SelectableDates"));
    assert!(screen.contains("import androidx.compose.material3.rememberDatePickerState"));
    assert!(screen.contains("import java.time.LocalDate"));
    assert!(screen.contains("import java.time.Instant"));
    assert!(screen.contains("import java.time.ZoneOffset"));
    assert!(screen.contains("var sharedDate by __refinelStore.sharedDateState"));
    assert!(screen.contains("object : SelectableDates"));
    assert!(screen.contains("isSelectableDate(utcTimeMillis: Long)"));
    assert!(screen.contains("LocalDate.parse(\"2026-01-01\")"));
    assert!(screen.contains("LocalDate.parse(\"2026-12-31\")"));
    assert!(screen.contains("picked()"));
    assert!(screen.contains("enabled = !(locked)"));
    // Granular Material3 imports: unused controls must NOT be imported
    assert!(!screen.contains("import androidx.compose.material3.Switch"));
    assert!(!screen.contains("import androidx.compose.material3.Checkbox"));
    assert!(!screen.contains("import androidx.compose.material3.Slider"));
    compose_typecheck_bundle(&bundle.files, "date_picker_dialog");
}

#[test]
fn compile_compose_lazy_lists_bundle_safe_keys_and_nested_scroll_fallback() {
    let src = r##"
(app LazyComposeApp
  (record Item (id :int) (name :string))
  (screen Home
    (state items (list Item) [(Item :id 1 :name "One") (Item :id 2 :name "Two")])
    (state tags (list :string) ["a" "b"])
    (state alert-open :bool false)
    (action on-ok [] (set! alert-open false))
    (view
      (vstack :id "outer_lazy" :scroll :vertical :gap 8
        (text :id "header" :value "Title" :width :fill)
        (for :id "item_rows" [item items] :key (. item id)
          (vstack :id "nested_scroll" :scroll :vertical :height 80
            (for :id "inner_tags" [t tags]
              (text :id "inner_tag" :value t))))
        (for :id "unkeyed_tags" [t tags]
          (text :id "unkeyed_row" :value t :width :fill))
        (hstack :id "horiz_lazy" :scroll :horizontal :gap 6
          (for :id "horiz_items" [t tags]
            (text :id "horiz_chip" :value t)))
        (vstack :id "both_scroll" :scroll :both :height 60
          (for :id "both_items" [t tags]
            (text :id "both_row" :value t)))
        (alert :id "confirm_dlg" :bind alert-open :title "Confirm"
               :confirm-label "Yes" :cancel-label "No"
               :on-confirm (call on-ok))))))
"##;
    let app = parse_app(src).expect("parse lazy");
    let bundle = compile_compose(&app).expect("compile lazy");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("import androidx.compose.foundation.lazy.LazyColumn"));
    assert!(screen.contains("import androidx.compose.foundation.lazy.LazyRow"));
    assert!(screen.contains("import androidx.compose.foundation.lazy.items"));
    assert!(screen.contains("import androidx.compose.foundation.lazy.itemsIndexed"));
    assert!(screen.contains("LazyColumn("));
    assert!(screen.contains("LazyRow("));
    // Bundle-safe String keys (never kotlin.Pair)
    assert!(screen.contains("item(key = \"s:header\") {"));
    assert!(screen.contains("key = { item -> \"f:item_rows:${item.id}\" }"));
    assert!(screen.contains("key = { __idx, _ -> \"f:unkeyed_tags:$__idx\" }"));
    assert!(screen.contains("key = { __idx, _ -> \"f:horiz_items:$__idx\" }"));
    assert!(!screen.contains("Pair("));
    // LazyColumn strips .verticalScroll on itself, while nested_scroll falls back to eager Column
    let lazy_col_start = screen.find("LazyColumn(").expect("LazyColumn");
    let lazy_col_header = &screen[lazy_col_start..lazy_col_start + 220];
    assert!(
        !lazy_col_header.contains(".verticalScroll("),
        "LazyColumn must strip .verticalScroll:\n{lazy_col_header}"
    );
    // Direct child of LazyColumn with :width :fill must NOT emit .weight(1f) (not in LazyItemScope)
    assert!(screen.contains(".fillMaxWidth().testTag(\"header\")"));
    // Nested same-axis scrolling vstack inside LazyColumn falls back to eager Column
    assert!(screen.contains("Column("));
    assert!(screen.contains("(tags).forEachIndexed"));
    // Alert must be hoisted OUTSIDE LazyColumn (never inside item { ... })
    assert!(!screen.contains("item(key = \"s:confirm_dlg\")"));
    let alert_pos = screen.find("AlertDialog(").expect("AlertDialog");
    let last_lazy_item = screen
        .rfind("item(key = \"s:both_scroll\")")
        .expect("both_scroll item");
    assert!(
        alert_pos > last_lazy_item,
        "AlertDialog must be hoisted after LazyColumn body"
    );
    compose_typecheck_bundle(&bundle.files, "lazy_lists_and_nested_scroll");
}

#[test]
fn compile_compose_five_new_views_and_alert_single_callback_contract() {
    let src = r##"
(app NewViewsComposeApp
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :ink :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (state tab :string "Day")
    (state qty :int 2)
    (state rate :float 1.5)
    (state show-confirm :bool false)
    (state show-info :bool false)
    (state log :string "")
    (action on-tab [] (set! log tab))
    (action on-qty [] (set! log (str qty)))
    (action confirm-act [] (set! log "confirmed"))
    (action dismiss-act [] (set! log "dismissed"))
    (view
      (vstack :id "root" :gap 12
        (progress :id "prog" :value 3 :max 10 :color :color/accent)
        (segmented :id "seg" :bind tab :options ["Day" "Week" "Month"]
                   :accent :color/accent :on-change (call on-tab))
        (stepper :id "qty_step" :bind qty :label "Qty" :min 0 :max 10 :step 2
                 :accent :color/accent :on-change (call on-qty))
        (stepper :id "rate_step" :bind rate :min 0.0 :max 5.0 :step 0.5)
        (link :id "docs_link" :url "https://example.com/docs" :label "Docs"
              :icon :icon/info :color :color/accent :italic true :underline true)
        (alert :id "confirm_alert" :bind show-confirm :title "Delete?" :message "Cannot undo"
               :confirm-label "Delete" :cancel-label "Cancel"
               :on-confirm (call confirm-act) :on-dismiss (call dismiss-act))
        (alert :id "info_alert" :bind show-info :title "Notice"
               :on-confirm (call confirm-act))))))
"##;
    let app = parse_app(src).expect("parse 5 views");
    let bundle = compile_compose(&app).expect("compile 5 views");
    let screen = &bundle.files["HomeScreen.kt"];

    // No ExperimentalMaterial3Api OptIn needed (segmented is stable in Material3 1.3.1!)
    assert!(!screen.contains("ExperimentalMaterial3Api"));

    // Progress
    assert!(screen.contains("import androidx.compose.material3.LinearProgressIndicator"));
    assert!(screen.contains("LinearProgressIndicator("));
    assert!(screen.contains("color = RefinelTokens.colorAccent"));

    // Segmented
    assert!(screen.contains("import androidx.compose.material3.SingleChoiceSegmentedButtonRow"));
    assert!(screen.contains("import androidx.compose.material3.SegmentedButton"));
    assert!(screen.contains("SingleChoiceSegmentedButtonRow("));
    assert!(screen.contains("SegmentedButton("));
    assert!(screen.contains("onTab()"));

    // Stepper (int & float)
    assert!(screen.contains("qty.toString()"));
    assert!(screen.contains("rate.toString()"));
    assert!(screen.contains("onQty()"));

    // Link
    assert!(screen.contains("import androidx.compose.ui.platform.LocalUriHandler"));
    assert!(screen.contains("val __uriHandler = LocalUriHandler.current"));
    assert!(screen.contains("refinelIsAllowedExternalUrl(__url)"));
    assert!(screen.contains("__uriHandler.openUri(__url)"));
    assert!(screen.contains("fontStyle = FontStyle.Italic"));
    assert!(screen.contains("TextDecoration.Underline"));

    // Alert: hoisted outside Column, single-callback contract, DialogProperties
    assert!(screen.contains("import androidx.compose.material3.AlertDialog"));
    assert!(screen.contains("import androidx.compose.ui.window.DialogProperties"));
    // Confirm alert has cancel -> dismissOnBackPress = true, dismissOnClickOutside = false
    assert!(screen.contains(
        "properties = DialogProperties(dismissOnBackPress = true, dismissOnClickOutside = false)"
    ));
    assert!(screen.contains("onDismissRequest = { showConfirm = false; dismissAct() }"));
    assert!(screen.contains("TextButton(onClick = { showConfirm = false; confirmAct() })"));
    assert!(screen.contains("TextButton(onClick = { showConfirm = false; dismissAct() })"));
    // Info alert has no cancel -> dismissOnBackPress = false, dismissOnClickOutside = false, empty onDismissRequest
    assert!(screen.contains(
        "properties = DialogProperties(dismissOnBackPress = false, dismissOnClickOutside = false)"
    ));
    assert!(screen.contains("onDismissRequest = {},"));
    // AlertDialog emitted AFTER root Column closing brace
    let link_pos = screen.find("docs_link").expect("docs_link");
    let alert_pos = screen.find("AlertDialog(").expect("AlertDialog");
    assert!(alert_pos > link_pos);
    compose_typecheck_bundle(&bundle.files, "five_new_views_and_alert");
}

#[test]
fn compile_compose_controls_parity_layout_gestures_ime_a11y_and_scale_rotate_anim() {
    let src = r##"
(app ParityComposeApp
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (color :ink :light "#0F172A" :dark "#F8FAFC"))
  (state shared-flag :bool true)
  (screen Home
    (state checked :bool false)
    (state level :float 5.0)
    (state choice :string "")
    (state query :string "")
    (state secret :string "")
    (state bio :string "")
    (state disabled-flag :bool true)
    (action on-act [] (set! checked (not checked)))
    (view
      (vstack :id "root" :padding-top 12 :padding-right 8 :padding-bottom 16 :padding-left 4
              :margin-top 6 :margin-bottom 10 :z-index 2
              :a11y-label "Main container" :a11y-role :header
        (text :id "num_txt" :value "12345" :italic true :tabular-nums true
              :on-long-press (call on-act) :on-double-tap (call on-act)
              :animate :scale-in
              :a11y-hidden true)
        (box :id "rot_box"
             :animate :custom :keyframes "0% opacity=0 scale=0.8 rotate=-15; 100% opacity=100 scale=1.0 rotate=0"
             :a11y-hidden disabled-flag :a11y-role :image)
        (button :id "dis_btn" :label "Submit" :disabled disabled-flag :italic true :tabular-nums true
                :on-tap (call on-act) :a11y-role :button)
        (toggle :id "tog" :label "Enable" :bind shared-flag :disabled disabled-flag
                :accent :color/accent :on-change (call on-act))
        (checkbox :id "chk" :label "Agree" :bind checked :disabled disabled-flag
                  :accent :color/accent :on-change (call on-act))
        (slider :id "sld" :bind level :min 0 :max 10 :step 0.5 :disabled disabled-flag
                :accent :color/accent :on-change (call on-act))
        (select :id "sel" :bind choice :options ["Alpha" "Beta"] :placeholder "Choose..."
                :disabled disabled-flag :accent :color/accent :on-change (call on-act))
        (text-field :id "q_field" :bind query :disabled disabled-flag
                    :ime-action :search :on-submit (call on-act) :italic true :tabular-nums true)
        (password-field :id "pw_field" :bind secret :disabled disabled-flag
                        :ime-action :next :on-submit (call on-act))
        (text-area :id "bio_field" :bind bio :disabled disabled-flag :rows 3)
        (spinner :id "spin" :size 28 :color :color/accent)
        (divider :id "div" :thickness 2 :margin-top 4 :margin-bottom 4)))))
"##;
    let app = parse_app(src).expect("parse parity");
    let bundle = compile_compose(&app).expect("compile parity");
    let screen = &bundle.files["HomeScreen.kt"];

    // 4-sided padding & margin
    assert!(screen.contains(".padding(start = 4.dp, top = 12.dp, end = 8.dp, bottom = 16.dp)"));
    assert!(screen.contains(".padding(start = 0.dp, top = 6.dp, end = 0.dp, bottom = 10.dp)"));
    // z-index
    assert!(screen.contains("import androidx.compose.ui.zIndex"));
    assert!(screen.contains(".zIndex(2f)"));
    // italic & tabular-nums
    assert!(screen.contains("import androidx.compose.ui.text.font.FontStyle"));
    assert!(screen.contains("fontStyle = FontStyle.Italic"));
    assert!(screen.contains("fontFeatureSettings = \"tnum\""));
    // combinedClickable + ExperimentalFoundationApi OptIn
    assert!(screen.contains("@OptIn(ExperimentalFoundationApi::class)"));
    assert!(screen.contains("import androidx.compose.foundation.ExperimentalFoundationApi"));
    assert!(screen.contains("import androidx.compose.foundation.combinedClickable"));
    assert!(screen.contains(
        ".combinedClickable(onClick = {}, onDoubleClick = { onAct() }, onLongClick = { onAct() })"
    ));
    // ime-action
    assert!(screen.contains("keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search)"));
    assert!(screen.contains("keyboardActions = KeyboardActions(onSearch = { onAct() })"));
    assert!(screen.contains("keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next)"));
    assert!(screen.contains("keyboardActions = KeyboardActions(onNext = { onAct() })"));
    // scale-in & rotate keyframes
    assert!(screen.contains("RefinelKeyframe(0f, 0f, 0f, 0f, 0.92f, 0f)"));
    assert!(screen.contains("RefinelKeyframe(0f, 0f, 0f, 0f, 0.8f, -15f)"));
    // disabled + control parity
    assert!(screen.contains(".clickable(enabled = !(disabledFlag)) { onAct() }"));
    assert!(
        screen.contains("SwitchDefaults.colors(checkedTrackColor = RefinelTokens.colorAccent)")
    );
    assert!(screen.contains("CheckboxDefaults.colors(checkedColor = RefinelTokens.colorAccent)"));
    assert!(screen.contains("SliderDefaults.colors(thumbColor = RefinelTokens.colorAccent, activeTrackColor = RefinelTokens.colorAccent)"));
    assert!(screen.contains("steps = __sSteps"));
    assert!(screen.contains("enabled = !(disabledFlag)"));
    assert!(screen.contains(".size(28.dp)"));
    // a11y
    assert!(screen.contains("import androidx.compose.ui.semantics.semantics"));
    assert!(screen.contains("import androidx.compose.ui.semantics.contentDescription"));
    assert!(screen.contains("import androidx.compose.ui.semantics.heading"));
    assert!(screen.contains("import androidx.compose.ui.semantics.Role"));
    assert!(screen.contains("import androidx.compose.ui.semantics.clearAndSetSemantics"));
    assert!(
        screen.contains(
            ".semantics { this.contentDescription = \"Main container\"; this.heading() }"
        )
    );
    assert!(screen.contains(".clearAndSetSemantics {}"));
    assert!(
        screen.contains(".then(if (disabledFlag) Modifier.clearAndSetSemantics {} else Modifier)")
    );
    assert!(screen.contains(".semantics { this.role = Role.Image }"));
    assert!(screen.contains(".semantics { this.role = Role.Button }"));
    compose_typecheck_bundle(&bundle.files, "controls_parity");
}

#[test]
fn compile_compose_a11y_role_qualifies_receiver_when_state_named_role() {
    let src = r##"
(app RoleShadowApp
  (screen Home
    (state role :string "Verifier")
    (state content-description :string "desc")
    (action noop [] (set! role "Done"))
    (view
      (vstack :id "root" :a11y-label content-description :a11y-role :header
        (button :id "act_btn" :label role :on-tap (call noop) :a11y-role :button)
        (box :id "img_box" :a11y-role :image)))))
"##;
    let app = parse_app(src).expect("parse role shadow app");
    let bundle = compile_compose(&app).expect("compile role shadow app");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("var role by remember { mutableStateOf<String>(\"Verifier\") }"));
    assert!(
        screen.contains(
            ".semantics { this.contentDescription = contentDescription; this.heading() }"
        )
    );
    assert!(screen.contains(".semantics { this.role = Role.Button }"));
    assert!(screen.contains(".semantics { this.role = Role.Image }"));
}

#[test]
fn compile_compose_math_builtins_and_seven_new_capabilities() {
    let src = r##"
(app MathAndCapsComposeApp
  (capabilities
    (use http/put-json)
    (use http/patch-json)
    (use http/delete)
    (use storage/get)
    (use storage/set)
    (use storage/remove)
    (use url/open))
  (screen Home
    (state x :float 2.5)
    (state res-str :string "")
    (state opened :bool false)
    (action run-all []
      (do
        (await (storage/set "k" (str (floor x) "," (ceil x) "," (round x) "," (sqrt x) "," (pow x 2))))
        (match (storage/get "k")
          (case (some v) (set! res-str v))
          (case none (set! res-str "none")))
        (await (storage/remove "k"))
        (set! opened (url/open "https://example.com"))
        (match (http/put-json "https://example.com/1" "{\"a\":1}")
          (case (ok r) (set! res-str (. r body)))
          (case (err e) (set! res-str "err")))
        (match (http/patch-json "https://example.com/1" "{\"a\":2}")
          (case (ok r) (set! res-str (. r body)))
          (case (err e) (set! res-str "err")))
        (match (http/delete "https://example.com/1")
          (case (ok r) (set! res-str (. r body)))
          (case (err e) (set! res-str "err")))))
    (view
      (vstack :id "root"
        (text :id "out" :value (str res-str " " opened))
        (button :id "go" :label "Run" :on-tap (call run-all))))))
"##;
    let app = parse_app(src).expect("parse math & caps");
    let bundle = compile_compose(&app).expect("compile math & caps");

    assert_eq!(
        bundle.permissions,
        vec![
            "http/put-json",
            "http/patch-json",
            "http/delete",
            "storage/get",
            "storage/set",
            "storage/remove",
            "url/open",
        ]
    );

    let logic = &bundle.files["RefinelLogic.kt"];
    assert!(logic.contains("fun clampToInt32(x: Double): Long"));
    assert!(logic.contains("fun floor(x: Double): Long = clampToInt32(kotlin.math.floor(x))"));
    assert!(logic.contains("fun ceil(x: Double): Long = clampToInt32(kotlin.math.ceil(x))"));
    assert!(logic.contains("val t = kotlin.math.truncate(x)"));
    assert!(logic.contains("kotlin.math.abs(x - t) >= 0.5"));
    assert!(logic.contains("kotlin.math.sign(x)"));
    assert!(!logic.contains("Math.round"));
    assert!(logic.contains("fun sqrt(x: Double): Double"));
    assert!(logic.contains("fun pow(base: Double, exp: Double): Double"));

    let caps = &bundle.files["RefinelCapabilities.kt"];
    assert!(caps.contains("object RefinelHttp"));
    assert!(caps.contains("suspend fun putJson("));
    assert!(caps.contains("suspend fun patchJson("));
    assert!(caps.contains("suspend fun delete("));
    assert!(caps.contains("object RefinelStorage"));
    assert!(caps.contains("getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)"));
    assert!(caps.contains("object RefinelUrl"));
    assert!(caps.contains("Intent(Intent.ACTION_VIEW, Uri.parse(trimmed))"));
    assert!(caps.contains("refinelIsAllowedExternalUrl(trimmed)"));

    let screen = &bundle.files["HomeScreen.kt"];
    assert!(screen.contains("RefinelRuntime.floor(x)"));
    assert!(screen.contains("RefinelRuntime.ceil(x)"));
    assert!(screen.contains("RefinelRuntime.round(x)"));
    assert!(screen.contains("RefinelRuntime.sqrt(x)"));
    assert!(screen.contains("RefinelRuntime.pow(x, 2.0)"));
    assert!(screen.contains("RefinelStorage.set(context, \"k\","));
    assert!(screen.contains("RefinelStorage.get(context, \"k\")"));
    assert!(screen.contains("RefinelStorage.remove(context, \"k\")"));
    assert!(screen.contains("RefinelUrl.open(context, \"https://example.com\")"));
    assert!(screen.contains("RefinelHttp.putJson("));
    assert!(screen.contains("RefinelHttp.patchJson("));
    assert!(screen.contains("RefinelHttp.delete("));
    compose_typecheck_bundle(&bundle.files, "math_builtins_and_seven_caps");
}

#[test]
fn compile_compose_all_repo_examples_succeed() {
    let examples: &[(&str, &str)] = &[
        ("counter.rfl", include_str!("../../../examples/counter.rfl")),
        ("tasks.rfl", include_str!("../../../examples/tasks.rfl")),
        ("notes.rfl", include_str!("../../../examples/notes.rfl")),
        (
            "components.rfl",
            include_str!("../../../examples/components.rfl"),
        ),
        (
            "components_showcase.rfl",
            include_str!("../../../examples/components_showcase.rfl"),
        ),
        ("runner.rfl", include_str!("../../../examples/runner.rfl")),
    ];
    for (name, src) in examples {
        let app = parse_app(src).unwrap_or_else(|e| panic!("parse {name} failed: {e}"));
        let bundle = compile_compose(&app).unwrap_or_else(|e| panic!("compile {name} failed: {e}"));
        assert!(!bundle.files.is_empty(), "{name} should emit Kotlin files");
        compose_typecheck_bundle(&bundle.files, &format!("example_{name}"));
    }
}

#[test]
fn compile_compose_phase2_sheet_and_dialog_hoisting_order_and_b5_modifier() {
    let src = r##"
(app OverlaysComposeApp
  (screen Home
    (state show-sheet :bool false)
    (state show-dialog :bool false)
    (state show-fixed-dialog :bool false)
    (state dismiss-count :int 0)
    (action on-closed [] (set! dismiss-count (+ dismiss-count 1)))
    (view
      (vstack :id "root" :gap 12
        (dialog :id "early_dlg" :bind show-dialog :on-dismiss (call on-closed)
                :border 2 :border-color "#CBD5E1" :border-style :dashed
                :shadow-color "#1E293B" :shadow-x 0 :shadow-y 6 :shadow-blur 16
                :layout-direction :rtl
          (text :id "dlg_title" :value "Confirm"))
        (dialog :id "fixed_dlg" :bind show-fixed-dialog :width 300 :max-width 360 :dismissible false
          (text :id "fixed_title" :value "Fixed width"))
        (sheet :id "main_sheet" :bind show-sheet :on-dismiss (call on-closed) :radius 20 :gap 8
          (text :id "sheet_title" :value "Bottom Sheet"))
        (button :id "open_btn" :label "Open" :on-tap (call on-closed))))))
"##;
    let app = parse_app(src).expect("parse overlays");
    let bundle = compile_compose(&app).expect("compile overlays");
    let tokens = &bundle.files["RefinelTokens.kt"];
    let screen = &bundle.files["HomeScreen.kt"];

    // Adaptive #FFFFFF / #1C1C1E surface helper reuses dynamicColor (isSystemInDarkTheme)
    assert!(tokens.contains("val defaultSurface: Color"));
    assert!(tokens.contains("dynamicColor(light = \"#FFFFFF\", dark = \"#1C1C1E\")"));

    // Sheet requires ExperimentalMaterial3Api OptIn + dragHandle = null + neutral default containerColor
    assert!(screen.contains("@OptIn(ExperimentalMaterial3Api::class)"));
    assert!(screen.contains("import androidx.compose.material3.ModalBottomSheet"));
    assert!(screen.contains("import androidx.compose.material3.rememberModalBottomSheetState"));
    assert!(screen.contains("dragHandle = null,"));
    assert!(screen.contains("containerColor = RefinelTokens.defaultSurface,"));
    assert!(screen.contains("onDismissRequest = { showSheet = false; onClosed() },"));

    // Dialog uses DialogProperties(usePlatformDefaultWidth = false) and exact B5 modifier order
    assert!(screen.contains("import androidx.compose.ui.window.Dialog"));
    assert!(screen.contains("import androidx.compose.ui.window.DialogProperties"));
    assert!(screen.contains("usePlatformDefaultWidth = false,"));
    assert!(screen.contains("Modifier.padding(horizontal = 24.dp).fillMaxWidth().widthIn(max = 420.dp).refinelDropShadow("));
    assert!(screen.contains("Modifier.padding(horizontal = 24.dp).width(minOf(300.dp, 360.dp)).clip(RoundedCornerShape(16.dp)).background(RefinelTokens.defaultSurface).padding(20.dp)"));
    assert!(screen.contains("dismissOnBackPress = false,"));
    assert!(screen.contains("dismissOnClickOutside = false,"));

    // Strict screen-root hoisting & z-order: root content -> sheet -> dialog (even though dialog appeared earlier in DSL)
    let open_btn_pos = screen.find("\"open_btn\"").expect("open_btn in root");
    let sheet_pos = screen
        .find("ModalBottomSheet(")
        .expect("ModalBottomSheet hoisted");
    let dialog_pos = screen.find("Dialog(").expect("Dialog hoisted");
    assert!(
        open_btn_pos < sheet_pos,
        "sheet must be hoisted after root content"
    );
    assert!(
        sheet_pos < dialog_pos,
        "dialog must be emitted after sheet for sheet < dialog z-order"
    );
    compose_typecheck_bundle(&bundle.files, "sheet_dialog_hoisting");
}

#[test]
fn compile_compose_bare_and_disclosure_zero_material_and_zero_optin() {
    let src = r##"
(app ZeroMaterialPhase2App
  (screen Home
    (state expanded :bool false)
    (state expanded_hdr :bool true)
    (state show-dlg :bool false)
    (state show-banner :bool true)
    (state email :string "")
    (state bio :string "")
    (state secret :string "")
    (action noop [] (set! expanded expanded))
    (view
      (vstack :id "root" :gap 12
        (dialog :id "info_dlg" :bind show-dlg
          (text :id "dlg_t" :value "Dialog without Material3"))
        (disclosure :id "disc" :bind expanded :label "Details" :icon :icon/info :on-change (call noop)
          (text :id "disc_body" :value "Expanded content"))
        (disclosure :id "disc_hdr" :bind expanded_hdr :gap 6
          (disclosure-header :id "disc_hdr_row" :gap 8 :padding 6 :bg "#EFF6FF" :radius 8 :accent "#2563EB"
            (text :id "disc_hdr_title" :value "Billing FAQ" :weight :semibold)
            (text :id "disc_hdr_badge" :value "3" :size 11 :color "#2563EB"))
          (text :id "disc_hdr_body" :value "Invoices are sent monthly."))
        (box :id "rad_card"
             :width 240 :height 120
             :bg (radial-gradient "#FF6B6B" "#4ECDC4")
             :border 2 :border-color "#334155" :border-style :dotted :radius 12
             :shadow-color "#0F172A" :shadow-x 2 :shadow-y 6 :shadow-blur 14
          (text :id "rad_txt" :value "Radial"))
        (text-field :id "email_in" :bind email :keyboard-type :email :ime-action :next :max-length 5 :on-change (call noop))
        (text-area :id "bio_in" :bind bio :keyboard-type :url :max-length 20)
        (password-field :id "pw_in" :bind secret :max-length 8)
        (if :id "fade_if" :transition :fade :duration 300 show-banner
          (text :id "fade_txt" :value "Banner"))))))
"##;
    let app = parse_app(src).expect("parse zero-material disclosure app");
    let bundle = compile_compose(&app).expect("compile zero-material disclosure app");
    let screen = &bundle.files["HomeScreen.kt"];
    let layout = &bundle.files["RefinelLayout.kt"];

    // ZERO Material3 imports & ZERO @OptIn even with disclosure + disclosure-header!
    assert!(
        !screen.contains("androidx.compose.material"),
        "screen using only bare + disclosure features must emit ZERO material imports:\n{screen}"
    );
    assert!(
        !screen.contains("@OptIn"),
        "screen using only bare + disclosure features must emit ZERO @OptIn:\n{screen}"
    );
    assert!(!layout.contains("androidx.compose.material"));

    // Foundation disclosure (RefinelChevronIcon + AnimatedVisibility + disclosure-header)
    assert!(screen.contains("RefinelChevronIcon(expanded = expanded,"));
    assert!(screen.contains("RefinelChevronIcon(expanded = expandedHdr,"));
    assert!(screen.contains("\"Billing FAQ\""));
    assert!(
        screen.contains(
            "expandVertically(tween(220, easing = CubicBezierEasing(0.4f, 0f, 0.2f, 1f)))"
        )
    );

    // Radial gradient (M8)
    assert!(screen.contains("Brush.radialGradient(colorStops = arrayOf("));

    // Dotted inset border with .toPx() and PathEffect.dashPathEffect
    assert!(screen.contains(
        "PathEffect.dashPathEffect(floatArrayOf(0.01f, maxOf(__w * 2.5f, 4.dp.toPx())), 0f)"
    ));
    assert!(screen.contains("translate(__half, __half)"));

    // Structured shadow suppresses legacy .shadow( and uses minSdk-26 refinelDropShadow
    assert!(screen.contains(".refinelDropShadow("));
    assert!(!screen.contains("import androidx.compose.ui.draw.shadow"));
    assert!(layout.contains("Build.VERSION.SDK_INT >= Build.VERSION_CODES.P"));
    assert!(layout.contains("BlurMaskFilter("));

    // KeyboardType merged with ImeAction + Unicode-scalar max-length guarded by if (__trunc != state)
    assert!(screen.contains("keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email, imeAction = ImeAction.Next)"));
    assert!(screen.contains("keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri)"));
    assert!(screen.contains("val __trunc = refinelTruncateScalars(__next, 5); if (__trunc != email) { email = __trunc; noop() }"));
    assert!(screen.contains(
        "val __trunc = refinelTruncateScalars(__next, 20); if (__trunc != bio) { bio = __trunc }"
    ));
    assert!(screen.contains("val __trunc = refinelTruncateScalars(__next, 8); if (__trunc != secret) { secret = __trunc }"));
}

#[test]
fn compile_compose_native_material3_tabs_and_radio_group() {
    let src = r##"
(app NativeMaterial3TabsAndRadioApp
  (screen Home
    (state tab-val :string "")
    (state bottom-tab :string "home")
    (state radio-val :string "A")
    (action noop [] (set! tab-val tab-val))
    (view
      (vstack :id "root" :gap 12
        (tabs :id "top_tabs" :bind tab-val :position :top :on-change (call noop)
          (tab :id "t1" :value "one" :label "One" :icon :icon/star :disabled true
            (text :id "t1_body" :value "Body 1"))
          (tab :id "t2" :value "two" :label "Two" :icon :icon/settings :weight :bold :size 15 :color "#111827" :accent "#2563EB"
            (text :id "t2_body" :value "Body 2")))
        (tabs :id "bot_tabs" :bind bottom-tab :position :bottom :height 200 :accent "#7C3AED"
          (tab :id "b1" :value "home" :label "Home" :icon :icon/home
            (text :id "b1_body" :value "Home"))
          (tab :id "b2" :value "profile" :label "Profile" :icon :icon/user
            (text :id "b2_body" :value "Profile")))
        (radio-group :id "rg_v" :bind radio-val :options ["A" "B" "A"] :direction :vertical :gap 10 :accent "#059669" :on-change (call noop))
        (radio-group :id "rg_h" :bind radio-val :options ["X" "Y"] :direction :horizontal)))))
"##;
    let app = parse_app(src).expect("parse native material3 tabs/radio app");
    let bundle = compile_compose(&app).expect("compile native material3 tabs/radio app");
    let screen = &bundle.files["HomeScreen.kt"];

    // Zero @OptIn (all Material3 1.3.1 APIs used here are stable!)
    assert!(
        !screen.contains("@OptIn"),
        "tabs/radio-group must emit ZERO @OptIn:\n{screen}"
    );

    // Granular Material3 imports
    assert!(screen.contains("import androidx.compose.material3.Tab\n"));
    assert!(screen.contains("import androidx.compose.material3.TabRow\n"));
    assert!(screen.contains("import androidx.compose.material3.TabRowDefaults\n"));
    assert!(
        screen.contains("import androidx.compose.material3.TabRowDefaults.tabIndicatorOffset\n")
    );
    assert!(screen.contains("import androidx.compose.material3.NavigationBar\n"));
    assert!(screen.contains("import androidx.compose.material3.NavigationBarItem\n"));
    assert!(screen.contains("import androidx.compose.material3.NavigationBarItemDefaults\n"));
    assert!(screen.contains("import androidx.compose.material3.RadioButton\n"));
    assert!(screen.contains("import androidx.compose.material3.RadioButtonDefaults\n"));
    assert!(screen.contains("import androidx.compose.foundation.selection.selectable\n"));
    assert!(screen.contains("import androidx.compose.foundation.selection.selectableGroup\n"));
    assert!(screen.contains("import androidx.compose.ui.semantics.Role\n"));

    // Native Material3 TabRow + Tab + M5 fallback + per-tab overrides
    assert!(screen.contains("TabRow("));
    assert!(screen.contains("TabRowDefaults.SecondaryIndicator("));
    assert!(screen.contains("Modifier.tabIndicatorOffset("));
    assert!(screen.contains("fontSize = 15.sp, fontWeight = FontWeight.Bold"));
    assert!(screen.contains(".indexOfFirst { !it }.let { if (it >= 0) it else 0 }).coerceIn(0,"));
    assert!(screen.contains("RefinelVectorIcon("));

    // Native Material3 NavigationBar + NavigationBarItem
    assert!(screen.contains("NavigationBar {"));
    assert!(screen.contains("NavigationBarItem("));
    assert!(screen.contains("NavigationBarItemDefaults.colors("));

    // Native Material3 RadioButton + selectableGroup + selectable Role.RadioButton
    assert!(screen.contains(".selectableGroup()"));
    assert!(screen.contains("Modifier.selectable(selected = __rgSelected, enabled = !("));
    assert!(screen.contains("role = Role.RadioButton"));
    assert!(screen.contains("RadioButton(selected = __rgSelected, onClick = null,"));
    assert!(screen.contains("RadioButtonDefaults.colors(selectedColor ="));

    // Verify granular import isolation on single-widget screens
    let top_only = r##"
(app TopTabsOnly
  (screen Home
    (state t :string "a")
    (view
      (tabs :id "tabs" :bind t :position :top
        (tab :id "ta" :value "a" :label "A" (text :id "a1" :value "A"))
        (tab :id "tb" :value "b" :label "B" (text :id "b1" :value "B"))))))
"##;
    let top_bundle = compile_compose(&parse_app(top_only).unwrap()).unwrap();
    let top_screen = &top_bundle.files["HomeScreen.kt"];
    assert!(top_screen.contains("import androidx.compose.material3.TabRow\n"));
    assert!(!top_screen.contains("TabRowDefaults"));
    assert!(!top_screen.contains("NavigationBar"));
    assert!(!top_screen.contains("RadioButton"));

    let bot_only = r##"
(app BotTabsOnly
  (screen Home
    (state t :string "a")
    (view
      (tabs :id "tabs" :bind t :position :bottom
        (tab :id "ta" :value "a" :label "A" (text :id "a1" :value "A"))
        (tab :id "tb" :value "b" :label "B" (text :id "b1" :value "B"))))))
"##;
    let bot_bundle = compile_compose(&parse_app(bot_only).unwrap()).unwrap();
    let bot_screen = &bot_bundle.files["HomeScreen.kt"];
    assert!(bot_screen.contains("import androidx.compose.material3.NavigationBar\n"));
    assert!(!bot_screen.contains("NavigationBarItemDefaults"));
    assert!(!bot_screen.contains("TabRow"));
    assert!(!bot_screen.contains("RadioButton"));

    let radio_only = r##"
(app RadioOnly
  (screen Home
    (state r :string "a")
    (view
      (radio-group :id "rg" :bind r :options ["a" "b"]))))
"##;
    let radio_bundle = compile_compose(&parse_app(radio_only).unwrap()).unwrap();
    let radio_screen = &radio_bundle.files["HomeScreen.kt"];
    assert!(radio_screen.contains("import androidx.compose.material3.RadioButton\n"));
    assert!(!radio_screen.contains("RadioButtonDefaults"));
    assert!(!radio_screen.contains("TabRow"));
    assert!(!radio_screen.contains("NavigationBar"));

    compose_typecheck_bundle(&bundle.files, "material3_tabs_and_radio");
    compose_typecheck_bundle(&top_bundle.files, "top_tabs_only");
    compose_typecheck_bundle(&bot_bundle.files, "bot_tabs_only");
    compose_typecheck_bundle(&radio_bundle.files, "radio_only");
}

#[test]
fn compile_compose_hybrid_option_children_and_rich_primitive_labels() {
    let src = r##"
(app HybridRichControlsApp
  (screen Home
    (state seg :string "free")
    (state plan :string "pro")
    (state tier :string "std")
    (state alerts :bool true)
    (state tos :bool false)
    (state qty :int 2)
    (state faq_open :bool false)
    (view
      (vstack :id "root" :gap 12
        (segmented :id "seg_ctrl" :bind seg
          (option :id "seg_free" :value "free" :label "Free" :icon :icon/circle)
          (option :id "seg_pro" :value "pro" :accent "#2563EB"
            (hstack :id "seg_pro_row" :gap 4 :align :center
              (text :id "seg_pro_t" :value "Pro" :weight :bold)
              (text :id "seg_pro_b" :value "NEW" :size 10 :color "#2563EB"))))
        (radio-group :id "rg_rich" :bind plan :direction :vertical
          (option :id "rg_free" :value "free" :label "Free" :icon :icon/circle)
          (option :id "rg_pro" :value "pro" :accent "#059669"
            (hstack :id "rg_pro_row" :gap 6 :align :center
              (text :id "rg_pro_name" :value "Pro Plan" :weight :bold)
              (text :id "rg_pro_price" :value "$9/mo" :size 12 :color "#6B7280"))))
        (select :id "sel_rich" :bind tier :placeholder "Pick tier"
          (option :id "sel_std" :value "std" :label "Standard" :icon :icon/star)
          (option :id "sel_ent" :value "ent" :disabled true
            (text :id "sel_ent_t" :value "Enterprise" :weight :semibold)))
        (toggle :id "alerts" :bind alerts
          (hstack :id "alerts_lbl" :gap 6 :align :center
            (text :id "alerts_t" :value "Push alerts" :weight :medium)
            (text :id "alerts_b" :value "Beta" :size 10 :color "#2563EB")))
        (checkbox :id "tos" :bind tos
          (text :id "tos_t" :value "I accept the terms" :size 14))
        (stepper :id "qty" :bind qty :min 0 :max 10 :step 1
          (text :id "qty_t" :value "Guests" :weight :semibold))
        (link :id "docs" :url "https://example.com"
          (hstack :id "docs_row" :gap 4 :align :center
            (text :id "docs_t" :value "Read docs" :color "#2563EB")
            (text :id "docs_arrow" :value "->" :color "#2563EB")))
        (disclosure :id "faq" :bind faq_open
          (disclosure-header :id "faq_hdr" :gap 6
            (text :id "faq_title" :value "FAQ" :weight :bold))
          (text :id "faq_body" :value "Answer"))))))
"##;
    let app = parse_app(src).expect("parse hybrid rich controls");
    let bundle = compile_compose(&app).expect("compile hybrid rich controls");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("SingleChoiceSegmentedButtonRow("));
    assert!(screen.contains(
        "SegmentedButtonDefaults.colors(activeContainerColor = RefinelTokens.hexColor(\"#2563EB\"))"
    ));
    assert!(screen.contains("\"seg_pro_row\""));
    assert!(screen.contains(
        "RadioButtonDefaults.colors(selectedColor = RefinelTokens.hexColor(\"#059669\"))"
    ));
    assert!(screen.contains("\"rg_pro_row\""));
    assert!(screen.contains("leadingIcon = { RefinelVectorIcon("));
    assert!(screen.contains("enabled = !((false) || (true))"));
    assert!(screen.contains("\"alerts_lbl\""));
    assert!(screen.contains("\"tos_t\""));
    assert!(screen.contains("\"qty_t\""));
    assert!(screen.contains("\"docs_row\""));
    assert!(screen.contains("\"faq_hdr\""));
    assert!(screen.contains("LocalUriHandler"));
    compose_typecheck_bundle(&bundle.files, "hybrid_option_children");
}

#[test]
fn compile_compose_all_ten_decomposed_widgets() {
    let mut src = r##"
(app AllTenDecomposedApp
  (screen Home
    (state tog :bool false)
    (state chk :bool true)
    (state pct :float 50.0)
    (state seg :string "a")
    (state qty :int 2)
    (state rg :string "x")
    (state open_d :bool false)
    (state tab_v :string "t1")
    (view
      (vstack :id "root" :gap 8
        (toggle :id "w_toggle" :bind tog :label "Alerts")
        (checkbox :id "w_checkbox" :bind chk :label "Accept")
        (progress :id "w_progress_fill" :value pct :max 100.0 :width :fill)
        (progress :id "w_progress_fixed" :value pct :max 100.0 :width 200)
        (spinner :id "w_spinner" :size 24 :color "#2563EB")
        (segmented :id "w_segmented" :bind seg :options ["a" "b"])
        (stepper :id "w_stepper" :bind qty :min 0 :max 10 :step 1 :label "Qty")
        (radio-group :id "w_radio" :bind rg :options ["x" "y"])
        (disclosure :id "w_disclosure" :bind open_d :label "More"
          (text :id "w_disc_body" :value "Details"))
        (tabs :id "w_tabs" :bind tab_v :position :top
          (tab :id "wt1" :value "t1" :label "One" (text :id "wt1_b" :value "1"))
          (tab :id "wt2" :value "t2" :label "Two" (text :id "wt2_b" :value "2")))
        (link :id "w_link" :url "https://example.com" :label "Docs")))))
"##
    .to_string();

    for node_id in [
        "w_toggle",
        "w_checkbox",
        "w_progress_fill",
        "w_progress_fixed",
        "w_spinner",
        "w_segmented",
        "w_stepper",
        "w_radio",
        "w_disclosure",
        "w_tabs",
        "w_link",
    ] {
        src = apply_rewrites(
            &src,
            &[RewriteOp::DecomposeNode {
                node_id: node_id.to_string(),
            }],
        )
        .unwrap_or_else(|e| panic!("decompose {node_id} failed: {e}"));
    }

    let app = parse_app(&src).expect("parse fully decomposed app");
    let bundle = compile_compose(&app).expect("compile fully decomposed app");
    let screen = &bundle.files["HomeScreen.kt"];

    // All 10 widgets decomposed -> ZERO Material3 imports!
    assert!(
        !screen.contains("androidx.compose.material"),
        "decomposed screen must emit ZERO material imports:\n{screen}"
    );
    // Decomposed spinner uses smooth drawArc for circular partial borders
    assert!(
        screen.contains("drawArc("),
        "decomposed spinner must draw smooth arcs:\n{screen}"
    );
    assert!(screen.contains("StrokeCap.Round"));
    // Decomposed progress :fill uses clamped positive weight() inside Row
    assert!(
        screen.contains(".weight("),
        "decomposed progress :fill must use weight():\n{screen}"
    );
    assert!(screen.contains(".coerceAtLeast(0.001f)"));
    compose_typecheck_bundle(&bundle.files, "all_ten_decomposed_widgets");
}

#[test]
fn compile_compose_phase2_flex_rtl_pull_refresh_and_spacer_guard() {
    let src = r##"
(app LayoutAndRefreshApp
  (capabilities
    (use clock/now-ms))
  (screen Home
    (state last-sync :float 0.0)
    (action do-refresh [] (set! last-sync (clock/now-ms)))
    (view
      (vstack :id "root" :gap 8
        (hstack :id "split_row" :gap 8 :width :fill
          (vstack :id "rtl_flex_col" :flex 1 :layout-direction :rtl :bg "#EFF6FF"
            (text :id "rtl_lbl" :value "RTL Flex 1"))
          (box :id "flex2_box" :flex 2 :bg "#F0FDF4"
            (text :id "f2_lbl" :value "Flex 2"))
          (spacer :id "fixed_sp" :width 16)
          (spacer :id "auto_sp"))
        (vstack :id "feed" :flex 1 :scroll :vertical :on-refresh (call do-refresh) :layout-direction :rtl
          (text :id "feed_item" :value (str last-sync)))))))
"##;
    let app = parse_app(src).expect("parse layout & refresh");
    let bundle = compile_compose(&app).expect("compile layout & refresh");
    let screen = &bundle.files["HomeScreen.kt"];

    // PullToRefreshBox requires ExperimentalMaterial3Api OptIn + PullToRefreshBox import
    assert!(screen.contains("@OptIn(ExperimentalMaterial3Api::class)"));
    assert!(screen.contains("import androidx.compose.material3.pulltorefresh.PullToRefreshBox"));
    assert!(screen.contains("import androidx.compose.runtime.CompositionLocalProvider"));
    assert!(screen.contains("import androidx.compose.ui.platform.LocalLayoutDirection"));
    assert!(screen.contains("import androidx.compose.ui.unit.LayoutDirection"));

    // M13: CompositionLocalProvider wraps flex container directly WITHOUT Box wrapper!
    let rtl_idx = screen
        .find("CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Rtl) {\n")
        .expect("CompositionLocalProvider for rtl_flex_col");
    let after_rtl = &screen[rtl_idx..];
    let next_line = after_rtl.lines().nth(1).unwrap_or("").trim();
    assert_eq!(
        next_line, "Column(",
        "CompositionLocalProvider must wrap Column directly without a Box wrapper"
    );
    assert!(screen.contains("modifier = Modifier.weight(1f, fill = true)"));
    assert!(screen.contains("Modifier.weight(2f, fill = true)"));

    // m9: PullToRefreshBox receives .weight(1f, fill = true) on its OUTER modifier, not inside its BoxScope!
    assert!(screen.contains("PullToRefreshBox("));
    assert!(screen.contains("modifier = Modifier.weight(1f, fill = true),"));
    assert!(screen.contains("try { doRefresh() } finally {"));

    // Explicit-sized Spacer skips implicit .weight(1f); unsized Spacer gets .weight(1f)
    assert!(screen.contains("Spacer(modifier = Modifier.width(16.dp).testTag(\"fixed_sp\"))"));
    assert!(screen.contains("Spacer(modifier = Modifier.weight(1f).testTag(\"auto_sp\"))"));
    compose_typecheck_bundle(&bundle.files, "flex_rtl_pull_refresh");
}

#[test]
fn compile_compose_phase2_transitions_b4_fully_qualified_in_zstack_and_box() {
    let src = r##"
(app TransitionsB4App
  (screen Home
    (state show-a :bool true)
    (state show-b :bool true)
    (state show-c :bool true)
    (view
      (vstack :id "root" :gap 8
        (if :id "direct_if" :transition :slide-down :duration 200 show-a
          (text :id "direct_txt" :value "Direct in VStack"))
        (zstack :id "zs"
          (if :id "zstack_if" :transition :slide-left :duration 250 show-b
            (text :id "zstack_txt" :value "Inside ZStack")))
        (box :id "bx"
          (if :id "box_if" :transition :scale :duration 180 show-c
            (text :id "box_txt" :value "Inside Box")))))))
"##;
    let app = parse_app(src).expect("parse transitions B4");
    let bundle = compile_compose(&app).expect("compile transitions B4");
    let screen = &bundle.files["HomeScreen.kt"];

    // Direct child of Column uses unqualified AnimatedVisibility (not prefixed with androidx.compose.animation.)
    assert!(screen.contains("\n            AnimatedVisibility(\n                visible = showA,"));
    assert!(!screen.contains(
        "androidx.compose.animation.AnimatedVisibility(\n                visible = showA,"
    ));
    // Nested inside ZStack and Box MUST use fully-qualified androidx.compose.animation.AnimatedVisibility (B4)
    assert!(screen.contains(
        "androidx.compose.animation.AnimatedVisibility(\n                    visible = showB,"
    ));
    assert!(screen.contains(
        "androidx.compose.animation.AnimatedVisibility(\n                    visible = showC,"
    ));
    // RTL-aware horizontal slide + CubicBezierEasing(0.4f, 0f, 0.2f, 1f)
    assert!(screen.contains("val __isRtl = LocalLayoutDirection.current == LayoutDirection.Rtl"));
    assert!(screen.contains("initialOffsetX = { if (__isRtl) -it else it }"));
    assert!(screen.contains("CubicBezierEasing(0.4f, 0f, 0.2f, 1f)"));
    compose_typecheck_bundle(&bundle.files, "transitions_b4_zstack_box");
}

#[test]
fn compile_compose_phase2_derived_topo_order_b1_b3_and_unicode_strings_and_caps() {
    let src = r##"
(app DerivedStringsCapsApp
  (capabilities
    (use device/uuid)
    (use clock/now-ms))
  (fn double-it [n :int] :int (* n 2))
  (state base :int 5)
  (derived app-sum :int (+ app-doubled 1))
  (derived app-doubled :int (double-it base))
  (screen Home
    (state sample :string "a😀b")
    (state last-id :string "")
    (state last-ts :float 0.0)
    (derived summary :string (str "sum=" local-total " sub=" (substring sample 1 2) " idx=" (index-of sample "b") " len=" (len sample)))
    (derived local-total :int (+ app-sum 10))
    (action refresh-meta []
      (do
        (set! last-id (device/uuid))
        (set! last-ts (clock/now-ms))))
    (on-change local-total (call refresh-meta))
    (view
      (vstack :id "root" :gap 8
        (text :id "out" :value (str summary " id=" last-id " ts=" last-ts))
        (button :id "go" :label "Refresh" :on-tap (call refresh-meta))))))
"##;
    let app = parse_app(src).expect("parse derived + strings + caps");
    let bundle = compile_compose(&app).expect("compile derived + strings + caps");
    let store = &bundle.files["RefinelAppStore.kt"];
    let screen = &bundle.files["HomeScreen.kt"];
    let logic = &bundle.files["RefinelLogic.kt"];
    let caps = &bundle.files["RefinelCapabilities.kt"];

    // B3: RefinelAppStore emits private var accessors even though app.actions is empty,
    // and emits app deriveds in topo order (appDoubled BEFORE appSum), qualifying RefinelLogic.doubleIt!
    assert!(store.contains("private var base: Long"));
    let app_doubled_pos = store
        .find("val appDoubled: Long\n        get() = RefinelLogic.doubleIt(base)")
        .expect("appDoubled on store");
    let app_sum_pos = store
        .find("val appSum: Long\n        get() = RefinelRuntime.intAdd(appDoubled, 1L)")
        .expect("appSum on store");
    assert!(
        app_doubled_pos < app_sum_pos,
        "app deriveds must be topo-sorted"
    );

    // B1: Screen local derived functions emitted in strict topo order (localTotal BEFORE summary)
    // AFTER state declarations and BEFORE actions & effects!
    let state_pos = screen
        .find("var lastTs by remember")
        .expect("screen state decl");
    let local_total_pos = screen
        .find(
            "fun __derived_localTotal(): Long = RefinelRuntime.intAdd(__refinelStore.appSum, 10L)",
        )
        .expect("screen localTotal derived");
    let summary_pos = screen
        .find("fun __derived_summary(): String =")
        .expect("screen summary derived");
    let action_pos = screen
        .find("suspend fun refreshMeta()")
        .expect("screen action");
    let effect_pos = screen
        .find("LaunchedEffect(__derived_localTotal())")
        .expect("on-change effect");
    assert!(
        state_pos < local_total_pos,
        "deriveds must appear after state declarations"
    );
    assert!(
        local_total_pos < summary_pos,
        "screen deriveds must be topo-sorted (B1)"
    );
    assert!(
        summary_pos < action_pos,
        "deriveds must appear before screen actions (B1)"
    );
    assert!(
        action_pos < effect_pos,
        "effects must appear after deriveds and actions"
    );
    assert!(screen.contains("__derived_summary()"));

    // Unicode-scalar string runtime helpers in RefinelLogic.kt
    assert!(logic.contains("fun strLen(s: String): Long = s.codePointCount(0, s.length).toLong()"));
    assert!(logic.contains("fun substring(s: String, start: Long, end: Long): String"));
    assert!(logic.contains("s.offsetByCodePoints(0, lo.toInt())"));
    assert!(logic.contains("fun indexOf(s: String, needle: String): Long"));
    assert!(logic.contains("s.codePointCount(0, utf16Idx).toLong()"));

    // New capabilities: device/uuid & clock/now-ms
    assert_eq!(bundle.permissions, vec!["device/uuid", "clock/now-ms"]);
    assert!(
        caps.contains("java.util.UUID.randomUUID().toString().lowercase(java.util.Locale.ROOT)")
    );
    assert!(caps.contains("System.currentTimeMillis().toDouble()"));
    assert!(screen.contains("RefinelDevice.uuid()"));
    assert!(screen.contains("RefinelClock.nowMs()"));
}

#[test]
fn compile_compose_bare_counter_emits_zero_material_imports() {
    let src = include_str!("../../../examples/counter.rfl");
    let app = parse_app(src).expect("parse counter");
    let bundle = compile_compose(&app).expect("compile counter");
    for (filename, content) in &bundle.files {
        assert!(
            !content.contains("androidx.compose.material"),
            "bare counter file {filename} must emit ZERO material imports"
        );
        assert!(
            !content.contains("@OptIn"),
            "bare counter file {filename} must emit ZERO @OptIn"
        );
    }
}

#[test]
fn compile_compose_phase2c_clip_and_offset_modifiers() {
    let src = r##"
(app ClipOffsetApp
  (screen Home
    (state clipped :bool false)
    (state dx :int 12)
    (state active :bool false)
    (view
      (vstack :id "root"
        (box :id "static_clip" :width 120 :height 80 :clip true :shadow-blur 8 :offset-x -6 :offset-y 14
          (text :id "t1" :value "Clipped"))
        (box :id "dyn_clip" :width 100 :height 60 :clip clipped :offset-x dx
          (when :on active :offset-y 20)
          (text :id "t2" :value "Dynamic"))
        (text :id "offset_leaf" :value "Moved" :offset-x 4 :offset-y -8)))))
"##;
    let app = parse_app(src).expect("parse clip/offset app");
    let bundle = compile_compose(&app).expect("compile clip/offset app");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("import androidx.compose.foundation.layout.offset\n"));
    // Shadow must be emitted BEFORE clip so drop shadow is never clipped off
    let shadow_pos = screen.find(".refinelDropShadow(").expect("drop shadow");
    let clip_pos = screen
        .find(".clip(RoundedCornerShape(0.dp))")
        .expect("zero-radius clip");
    assert!(shadow_pos < clip_pos, "shadow must come before clip");
    assert!(screen.contains(".offset(x = -6.dp, y = 14.dp)"));
    assert!(screen.contains(".offset(x = (RefinelRuntime.clampLongToInt32(dx)).dp, y = 20.dp)"));
    assert!(screen.contains(".offset(x = (RefinelRuntime.clampLongToInt32(dx)).dp, y = 0.dp)"));
    assert!(
        screen
            .contains(".then(if (clipped) Modifier.clip(RoundedCornerShape(0.dp)) else Modifier)")
    );
    assert!(screen.contains(".offset(x = 4.dp, y = -8.dp)"));
}

#[test]
fn compile_compose_phase2c_standalone_icon_node_and_filled_vector_icons() {
    let src = r##"
(app StandaloneIconApp
  (screen Home
    (state tapped :int 0)
    (action bump [] (set! tapped (+ tapped 1)))
    (action held [] (set! tapped (+ tapped 10)))
    (action dbl [] (set! tapped (+ tapped 100)))
    (view
      (vstack :id "root" :gap 8
        (icon :id "default_ic" :icon :icon/star)
        (icon :id "styled_ic"
              :icon :icon/rocket
              :size 32
              :color "#2563EB"
              :bg "#EFF6FF"
              :padding 8
              :margin 4
              :radius 10
              :clip true
              :border 1
              :border-color "#BFDBFE"
              :shadow-blur 6
              :blur 1
              :opacity 0.9
              :scale 1.1
              :rotate 15
              :offset-x 2
              :offset-y -3
              :z-index 2
              :a11y-label "Launch"
              :on-tap (call bump)
              :on-long-press (call held)
              :on-double-tap (call dbl))
        (icon :id "hidden_ic" :icon :icon/check :visible false)))))
"##;
    let app = parse_app(src).expect("parse standalone icon app");
    let bundle = compile_compose(&app).expect("compile standalone icon app");
    let icon_kt = &bundle.files["RefinelIcon.kt"];
    let screen = &bundle.files["HomeScreen.kt"];

    // RefinelVectorIcon supports filled shapes and caches parsed Path with remember
    assert!(icon_kt.contains(
        "data class RefinelIconShape(val pathData: String, val filled: Boolean = false)"
    ));
    assert!(icon_kt.contains("remember(pathData) { refinelLucidePath(pathData) }"));
    assert!(icon_kt.contains(
        "remember(shapes) { shapes.map { refinelLucidePath(it.pathData) to it.filled } }"
    ));
    assert!(icon_kt.contains("drawPath(path, color, style = Fill)"));
    assert!(icon_kt.contains("Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round)"));

    // Defaults: 24.dp and primary text color
    assert!(screen.contains("size = 24.dp, color = RefinelTokens.defaultForeground"));
    // Styled standalone icon with full modifiers and combinedClickable
    assert!(screen.contains("size = 32.dp, color = RefinelTokens.hexColor(\"#2563EB\")"));
    assert!(screen.contains(".combinedClickable("));
    assert!(screen.contains("onClick = { bump() }"));
    assert!(screen.contains("onDoubleClick = { dbl() }"));
    assert!(screen.contains("onLongClick = { held() }"));
    assert!(screen.contains(".offset(x = 2.dp, y = -3.dp)"));
    assert!(screen.contains(".zIndex(2f)"));
    assert!(screen.contains("contentDescription = \"Launch\""));
    assert!(!screen.contains("\"hidden_ic\""));
    compose_typecheck_bundle(&bundle.files, "standalone_icon_and_filled_vectors");
}

#[test]
fn compile_compose_phase2c_shadow_spread_and_uneven_simple_shadow_radius() {
    let src = r##"
(app ShadowSpreadApp
  (screen Home
    (view
      (vstack :id "root" :gap 12
        (box :id "spread_pos" :width 100 :height 60 :shadow-spread 4 :radius 10)
        (box :id "spread_neg" :width 100 :height 60 :shadow-spread -3 :radius-top-left 12)
        (box :id "simple_uneven" :width 100 :height 60 :shadow 40 :radius-top-left 16 :radius-bottom-right 4)))))
"##;
    let app = parse_app(src).expect("parse shadow spread app");
    let bundle = compile_compose(&app).expect("compile shadow spread app");
    let layout = &bundle.files["RefinelLayout.kt"];
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(layout.contains("spread: Dp = 0.dp"));
    assert!(layout.contains("RectF(dx - s, dy - s, size.width + dx + s, size.height + dy + s)"));
    assert!(layout.contains("(topLeft.toPx().coerceAtLeast(0f) + s).coerceAtLeast(0f)"));
    assert!(screen.contains("spread = 4.dp"));
    assert!(screen.contains("spread = -3.dp"));
    // Simple :shadow preserves individual corner radii instead of uniform radius
    assert!(screen.contains("shape = RoundedCornerShape(topStart = 16.dp, topEnd = 0.dp, bottomEnd = 4.dp, bottomStart = 0.dp)"));
}

#[test]
fn compile_compose_phase2c_when_property_transitions() {
    let src = r##"
(app TransitionPropsApp
  (screen Home
    (state active :bool false)
    (view
      (vstack :id "root"
        (box :id "card"
             :width 120
             :height 80
             :bg "#FFFFFF"
             :border 1
             :border-color "#CBD5E1"
             :border-top 2
             :radius 8
             :radius-top-left 8
             :opacity 0.6
             :scale 1.0
             :rotate 0
             :offset-x 0
             :shadow-x 0
             :shadow-blur 4
             :shadow-spread 0
             :transition-duration 240
             :transition-easing :spring
             (when :on active
               :bg "#2563EB"
               :border-color "#1D4ED8"
               :radius 20
               :radius-top-left 20
               :opacity 1.0
               :scale 1.05
               :rotate 4
               :offset-x 10
               :shadow-x 2
               :shadow-blur 12
               :shadow-spread 3)
             (text :id "lbl"
                   :value "Toggle"
                   :color "#0F172A"
                   :transition-duration 180
                   :transition-easing "cubic-bezier(0.2, 0.8, 0.2, 1)"
                   (when :on active :color "#FFFFFF")))))))
"##;
    let app = parse_app(src).expect("parse transition props app");
    let bundle = compile_compose(&app).expect("compile transition props app");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("import androidx.compose.animation.animateColorAsState\n"));
    assert!(screen.contains("import androidx.compose.animation.core.animateDpAsState\n"));
    assert!(screen.contains("import androidx.compose.animation.core.animateFloatAsState\n"));
    assert!(screen.contains("import androidx.compose.animation.core.CubicBezierEasing\n"));
    assert!(screen.contains("import androidx.compose.animation.core.tween\n"));
    assert!(screen.contains("animateColorAsState(targetValue ="));
    assert!(screen.contains("animateDpAsState(targetValue ="));
    assert!(screen.contains("animateFloatAsState(targetValue ="));
    // :spring easing curve
    assert!(screen.contains("CubicBezierEasing(0.34f, 1.56f, 0.64f, 1f)"));
    // Custom cubic-bezier curve
    assert!(screen.contains("CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)"));
    // Per-side rounded border hoists corner radii outside drawWithContent
    assert!(screen.contains("val __tl = "));
    assert!(screen.contains("__tl.toPx() >= __rMax"));
    compose_typecheck_bundle(&bundle.files, "when_property_transitions");
}

#[test]
fn compile_compose_phase2c_two_branch_if_uses_animated_content() {
    let two_branch_src = r##"
(app TwoBranchIfApp
  (screen Home
    (state on :bool true)
    (view
      (vstack :id "root"
        (if :id "sw" :transition :fade :duration 300 on
          (text :id "yes" :value "ON")
          (text :id "no" :value "OFF"))))))
"##;
    let app = parse_app(two_branch_src).expect("parse two branch if app");
    let bundle = compile_compose(&app).expect("compile two branch if app");
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(screen.contains("import androidx.compose.animation.AnimatedContent\n"));
    assert!(screen.contains("import androidx.compose.animation.togetherWith\n"));
    assert!(screen.contains("AnimatedContent("));
    assert!(screen.contains("togetherWith"));
    assert!(!screen.contains("import androidx.compose.animation.AnimatedVisibility\n"));

    let one_branch_src = r##"
(app OneBranchIfApp
  (screen Home
    (state on :bool true)
    (view
      (vstack :id "root"
        (if :id "sw" :transition :fade :duration 200 on
          (text :id "yes" :value "ON"))))))
"##;
    let one_bundle = compile_compose(&parse_app(one_branch_src).unwrap()).unwrap();
    let one_screen = &one_bundle.files["HomeScreen.kt"];
    assert!(one_screen.contains("import androidx.compose.animation.AnimatedVisibility\n"));
    assert!(!one_screen.contains("AnimatedContent"));
    assert!(!one_screen.contains("togetherWith"));
    compose_typecheck_bundle(&bundle.files, "two_branch_if_animated_content");
    compose_typecheck_bundle(&one_bundle.files, "one_branch_if_animated_visibility");
}

#[test]
fn compile_compose_phase2c_text_transform_helper_and_nodes() {
    let src = r##"
(app TextTransformApp
  (screen Home
    (state tab :string "a")
    (state opt :string "x")
    (state open :bool false)
    (view
      (vstack :id "root" :gap 8
        (text :id "t_up" :value "hello" :text-transform :uppercase)
        (text :id "t_cap" :value "don't stop" :text-transform :capitalize)
        (text :id "t_plain" :value "untouched" :text-transform :none)
        (text :id "t_rich" :value "prefix " :text-transform :uppercase
          (span :id "sp" :value "world" :text-transform :capitalize))
        (button :id "btn" :label "submit" :text-transform :uppercase)
        (link :id "lnk" :url "https://example.com" :label "learn more" :text-transform :capitalize)
        (tabs :id "tabs" :bind tab
          (tab :id "ta" :value "a" :label "alpha" :text-transform :uppercase
            (text :id "ta_body" :value "A")))
        (select :id "sel" :bind opt
          (option :id "ox" :value "x" :label "item one" :text-transform :capitalize))
        (disclosure :id "disc" :bind open :label "more info"
          (disclosure-header :id "disc_hdr" :text-transform :lowercase
            (text :id "disc_title" :value "More Info" :text-transform :lowercase))
          (text :id "disc_body" :value "Details"))))))
"##;
    let app = parse_app(src).expect("parse text transform app");
    let bundle = compile_compose(&app).expect("compile text transform app");
    let layout = &bundle.files["RefinelLayout.kt"];
    let screen = &bundle.files["HomeScreen.kt"];

    assert!(layout.contains("fun refinelApplyTextTransform(text: String, mode: String): String"));
    assert!(layout.contains("!Character.isLetterOrDigit(cp) && cp != '\\''.code"));
    assert!(screen.contains("refinelApplyTextTransform(\"hello\", \"uppercase\")"));
    assert!(screen.contains("refinelApplyTextTransform(\"don't stop\", \"capitalize\")"));
    assert!(!screen.contains("refinelApplyTextTransform(\"untouched\""));
    assert!(screen.contains("refinelApplyTextTransform(\"world\", \"capitalize\")"));
    assert!(screen.contains("refinelApplyTextTransform(\"submit\", \"uppercase\")"));
    assert!(screen.contains("refinelApplyTextTransform(\"learn more\", \"capitalize\")"));
    assert!(screen.contains("refinelApplyTextTransform(\"alpha\", \"uppercase\")"));
    assert!(screen.contains("refinelApplyTextTransform(\"item one\", \"capitalize\")"));
    assert!(screen.contains("refinelApplyTextTransform(\"More Info\", \"lowercase\")"));
}

#[test]
fn compile_compose_phase2c_ignores_safe_area_and_node_parity() {
    let cases = [
        ("true", None, None),
        (":all", None, None),
        (":none", Some(".safeDrawingPadding()"), None),
        (
            ":top",
            None,
            Some("WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal"),
        ),
        (
            ":bottom",
            None,
            Some("WindowInsetsSides.Top + WindowInsetsSides.Horizontal"),
        ),
        (":horizontal", None, Some("WindowInsetsSides.Vertical")),
        (":vertical", None, Some("WindowInsetsSides.Horizontal")),
    ];
    for (val, expect_safe, expect_only) in cases {
        let src = format!(
            r##"(app SafeAreaApp
  (screen Home
    (view
      (vstack :id "root" :ignores-safe-area {val}
        (text :id "t" :value "hi")))))"##
        );
        let bundle = compile_compose(&parse_app(&src).unwrap()).unwrap();
        let screen = &bundle.files["HomeScreen.kt"];
        if let Some(expected) = expect_safe {
            assert!(
                screen.contains(expected),
                "case {val}: missing {expected}\n{screen}"
            );
            assert!(!screen.contains("windowInsetsPadding("));
        } else if let Some(sides) = expect_only {
            assert!(
                screen.contains(&format!(
                    ".windowInsetsPadding(WindowInsets.safeDrawing.only({sides}))"
                )),
                "case {val}: missing sides {sides}\n{screen}"
            );
            assert!(
                screen.contains("import androidx.compose.foundation.layout.WindowInsetsSides\n")
            );
            assert!(!screen.contains(".safeDrawingPadding()"));
        } else {
            assert!(!screen.contains(".safeDrawingPadding()"), "case {val}");
            assert!(!screen.contains("windowInsetsPadding("), "case {val}");
        }
    }

    // Node parity: grid visual props & gestures, text/image/icon on-tap & animate-on, sheet/dialog props
    let parity_src = r##"
(app ParityApp
  (screen Home
    (state show-sheet :bool false)
    (state show-dialog :bool false)
    (action ping [] (set! show-sheet false))
    (view
      (vstack :id "root" :gap 8
        (grid :id "g" :columns 2 :backdrop-blur 6 :blur 1 :border-top 1 :radius-top-left 10
              :shadow-spread 2 :opacity 0.9 :scale 1.0 :rotate 0
              :on-tap (call ping) :on-long-press (call ping) :on-double-tap (call ping)
          (text :id "t_tap" :value "Tap me" :on-tap (call ping))
          (image :id "img_tap" :src "https://example.com/a.png" :on-tap (call ping)))
        (icon :id "ic_trigger" :icon :icon/bell :animate :pulse :animate-on :tap/t_tap)
        (sheet :id "sh" :bind show-sheet :max-height 400 :backdrop-blur 8 :border 1
               :radius-top-left 20 :shadow-spread 2 :opacity 0.95 :clip true
          (text :id "sh_t" :value "Sheet"))
        (dialog :id "dlg" :bind show-dialog :max-height 360 :backdrop-blur 4 :border-top 1
                :radius-bottom-right 18 :shadow-spread 3 :opacity 0.98 :clip false
          (text :id "dlg_t" :value "Dialog"))))))
"##;
    let bundle = compile_compose(&parse_app(parity_src).unwrap()).unwrap();
    let screen = &bundle.files["HomeScreen.kt"];
    assert!(screen.contains("import androidx.compose.foundation.clickable\n"));
    assert!(screen.contains("import androidx.compose.foundation.ExperimentalFoundationApi\n"));
    assert!(screen.contains("import androidx.compose.foundation.combinedClickable\n"));
    assert!(screen.contains("__refinelAnimTicks[\"ic_trigger\"]"));
    assert!(screen.contains(".heightIn(max = 400.dp)"));
    assert!(screen.contains(".heightIn(max = 360.dp)"));
    assert!(screen.contains("spread = 2.dp"));
    assert!(screen.contains("spread = 3.dp"));
    assert!(screen.contains("alpha = 0.95f"));
    assert!(screen.contains("alpha = 0.98f"));
}

#[test]
fn compose_transition_restore_clip_text_transform_and_dialog_blur_regressions() {
    let src = r##"
(app ComposeReviewFixes
  (screen Home
    (state active :bool false)
    (state inner :bool false)
    (state choice :string "a")
    (state show-dlg :bool false)
    (view
      (vstack :id "root" :gap 8
        (box :id "interp_only" :bg "#FFFFFF" :opacity 1.0 :transition-duration 200
          (when :on active :bg "#2563EB" :opacity 0.5)
          (text :id "inner_when_txt" :value "hi"
            (when :on inner :value "bye")))
        (box :id "non_interp" :padding 8 :transition-duration 200
          (when :on active :padding 24)
          (text :id "non_interp_txt" :value "pad"))
        (box :id "radius_no_clip" :radius 12 :bg "#EEEEEE"
          (text :id "rnc_t" :value "free"))
        (box :id "radius_clip_false" :radius 12 :clip false :bg "#DDDDDD"
          (text :id "rcf_t" :value "unclipped"))
        (text :id "parent_tt" :value "head " :text-transform :uppercase
          (span :id "child_span_inherit" :value "tail")
          (span :id "child_span_override" :value "Low" :text-transform :lowercase))
        (select :id "sel_tt" :bind choice
          (option :id "opt_inherit" :value "a" :label "alpha" :text-transform :uppercase))
        (dialog :id "blur_dlg" :bind show-dlg :backdrop-blur 12
          (text :id "bd_t" :value "glass"))))))
"##;
    let bundle = compile_compose(&parse_app(src).unwrap()).unwrap();
    let screen = &bundle.files["HomeScreen.kt"];

    // 1. Interpolated-only `when` restores transition animations and preserves child's own `when`.
    assert!(
        screen.contains("animateColorAsState("),
        "expected animated bg:\n{screen}"
    );
    assert!(
        screen.contains("animateFloatAsState("),
        "expected animated opacity:\n{screen}"
    );
    assert!(
        screen.contains("if (inner)"),
        "expected inner child when preserved:\n{screen}"
    );

    // 2. Non-interpolated `when` keeps `__state_if_` expansion so padding override takes effect.
    assert!(
        screen.contains("if (active)"),
        "expected active branch for padding:\n{screen}"
    );
    assert!(
        screen.contains(".padding(24.dp)"),
        "expected active padding 24.dp:\n{screen}"
    );

    // 3. Radius without explicit `:clip true` shapes background without clipping children.
    let rnc_idx = screen.find("\"radius_no_clip\"").unwrap();
    let rnc_slice = &screen[screen[..rnc_idx].rfind("Modifier").unwrap()..rnc_idx];
    assert!(
        !rnc_slice.contains(".clip("),
        "container with radius and no clip must not clip children: {rnc_slice}"
    );
    assert!(
        rnc_slice.contains(".background(") && rnc_slice.contains("RoundedCornerShape(12.dp)"),
        "container background should still use rounded shape: {rnc_slice}"
    );

    let rcf_idx = screen.find("\"radius_clip_false\"").unwrap();
    let rcf_slice = &screen[screen[..rcf_idx].rfind("Modifier").unwrap()..rcf_idx];
    assert!(
        !rcf_slice.contains(".clip("),
        "container with explicit :clip false must not clip: {rcf_slice}"
    );

    // 4. Span and option inherit parent `:text-transform` when unset.
    assert!(
        screen.contains("refinelApplyTextTransform(\"tail\", \"uppercase\")"),
        "span should inherit parent uppercase:\n{screen}"
    );
    assert!(
        screen.contains("refinelApplyTextTransform(\"Low\", \"lowercase\")"),
        "span explicit override must win:\n{screen}"
    );
    assert!(
        screen.contains("refinelApplyTextTransform(\"alpha\", \"uppercase\")"),
        "option should inherit parent uppercase:\n{screen}"
    );

    // 5. Dialog with `:backdrop-blur > 0` and no `:bg` must not add opaque defaultSurface.
    let dlg_idx = screen.find("\"blur_dlg\"").unwrap();
    let dlg_start = screen[..dlg_idx]
        .rfind("var ")
        .or_else(|| screen[..dlg_idx].rfind("val "))
        .unwrap_or(0);
    let dlg_slice = &screen[dlg_start..dlg_idx];
    assert!(
        !dlg_slice.contains("RefinelTokens.defaultSurface"),
        "blurred dialog without bg must not paint opaque defaultSurface: {dlg_slice}"
    );
}
