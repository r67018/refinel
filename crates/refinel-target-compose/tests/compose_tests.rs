use refinel_core::{CompileError, TargetCompiler, TargetId, parse_app};
use refinel_target_compose::{ComposeCompiler, compile_compose};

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

    assert!(!screen.contains("text = \"\","), "empty static labels/values must not emit BasicText alongside icons");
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
    assert!(screen.contains("keyboardActions = KeyboardActions(onDone = { coroutineScope.launch { copyRow(row.id) } }),"));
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
    assert!(caps.contains("suspend fun get(urlText: String, headers: List<HttpHeader> = emptyList())"));
    assert!(caps.contains("suspend fun post(urlText: String, body: String, headers: List<HttpHeader> = emptyList())"));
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
    assert!(screen.contains("RefinelHttp.postJson(\"https://example.com/data\", \"{\\\"done\\\":true}\","));
    assert!(screen.contains("response.status"));
    assert!(screen.contains("response.body"));
}
