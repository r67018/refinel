use refinel_core::{CompileError, TargetCompiler, TargetId, parse_app};
use refinel_target_gtk4::{Gtk4Compiler, compile_gtk4};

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
fn compiles_counter_example_to_css_reset_gtk4() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    let compiler = Gtk4Compiler;
    assert_eq!(compiler.target(), TargetId::Gtk4);

    let bundle = compiler.compile(&app).expect("gtk4 compile should succeed");
    assert_eq!(bundle.target, "gtk4");
    assert_eq!(bundle.permissions, vec!["clipboard/copy"]);
    assert!(bundle.files.contains_key("style.css"));
    assert!(bundle.files.contains_key("capabilities.rs"));
    assert!(bundle.files.contains_key("home.rs"));

    let css = &bundle.files["style.css"];
    // Section 6 mandatory CSS reset
    assert!(css.contains("button, entry {"));
    assert!(css.contains("all: unset;"));
    assert!(css.contains("box-shadow: none;"));
    assert!(css.contains("border: none;"));
    assert!(css.contains("background-image: none;"));

    // Light & dark token colors
    assert!(css.contains("@define-color refinel_color_bg #F8FAFC;"));
    assert!(css.contains("@media (prefers-color-scheme: dark)"));
    assert!(css.contains("@define-color refinel_color_bg #0F172A;"));

    // Explicit per-node class styles
    assert!(css.contains(".refinel-node-home {"));
    assert!(css.contains("padding: 24px;"));
    assert!(css.contains(".refinel-node-title {"));
    assert!(css.contains("font-size: 28px;"));
    assert!(css.contains("font-weight: 700;"));
    assert!(css.contains(".refinel-node-memo-input {"));
    assert!(css.contains("padding: 10px 12px;"));
    assert!(css.contains(".refinel-node-inc-btn {"));
    assert!(css.contains("padding: 10px 16px;"));
    assert!(css.contains("border-radius: 12px;"));

    let caps = &bundle.files["capabilities.rs"];
    assert!(caps.contains("gtk4::gdk::Display::default()"));
    assert!(caps.contains(".clipboard().set_text(text)"));

    let home = &bundle.files["home.rs"];
    assert!(home.contains("gtk4::CssProvider::new()"));
    assert!(home.contains("include_str!(\"style.css\")"));
    assert!(home.contains("gtk4::style_context_add_provider_for_display"));
    assert!(home.contains("gtk4::Box::new(gtk4::Orientation::Vertical, 16)"));
    assert!(home.contains("gtk4::Box::new(gtk4::Orientation::Horizontal, 8)"));
    // Section 6 mandatory label wrapping
    assert!(home.contains(".set_wrap(true);"));
    assert!(home.contains("gtk4::Button::with_label(\"+1\")"));
    assert!(home.contains("gtk4::Entry::new()"));
    assert!(home.contains("gtk4::Stack::new()"));
    assert!(home.contains(".set_widget_name(\"home\")"));
    assert!(home.contains(".set_widget_name(\"title\")"));
    assert!(home.contains(".set_widget_name(\"memo_input\")"));
    assert!(home.contains(".set_widget_name(\"copied_notice\")"));
    assert!(home.contains(".set_widget_name(\"inc_btn\")"));
    assert!(home.contains(".set_widget_name(\"copy_btn\")"));
    assert!(home.contains("struct HomeState"));
    assert!(home.contains("fn action_increment("));
    assert!(home.contains("fn action_copy_count("));
    assert!(home.contains("gtk4::glib::MainContext::default().spawn_local"));
    assert!(home.contains("capabilities::clipboard_copy(&cap_arg);"));
}

#[test]
fn omits_capabilities_file_when_none_declared() {
    let source = r##"
(app PlainGtk
  (tokens
    (color :bg :light "#FFFFFF" :dark "#101010"))
  (screen Main
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "msg" :value "Hello Linux")))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_gtk4(&app).expect("compile should succeed");

    assert!(!bundle.files.contains_key("capabilities.rs"));
    assert!(bundle.permissions.is_empty());
    let main_rs = &bundle.files["main.rs"];
    assert!(!main_rs.contains("use crate::capabilities;"));
    assert!(main_rs.contains(".set_wrap(true);"));
}

#[test]
fn gtk4_maps_text_wrap_modes_for_static_and_dynamic_text() {
    let source = r##"
(app WrapGtk
  (record Row (id :int) (title :string))
  (screen Home
    (state rows (list Row) [(Row :id 1 :title "Dynamic long label")])
    (view
      (vstack :id "root" :width 200 :gap 8
        (text :id "wrapped" :value "Wrap this long label" :width 120 :wrap :wrap)
        (text :id "single" :value "No wrap" :width 120 :wrap :nowrap)
        (text :id "clamped" :value "Truncate this label" :width 120 :wrap :ellipsis)
        (text :id "legacy" :value "Bool alias" :width 120 :wrap false)
        (for :id "rows_loop" [row rows] :key (. row id)
          (text :id "row_text" :value (. row title) :width 120 :wrap :ellipsis))))))
"##;
    let app = parse_app(source).expect("parse");
    let bundle = compile_gtk4(&app).expect("compile");
    let home = &bundle.files["home.rs"];

    let label_block = |name: &str| {
        let needle = format!("let label_{name} = gtk4::Label::new");
        let start = home
            .find(&needle)
            .unwrap_or_else(|| panic!("missing label {name}"));
        let rest = &home[start..];
        let end = rest.find(".set_widget_name").unwrap_or(rest.len());
        &rest[..end]
    };

    assert!(label_block("wrapped").contains(".set_wrap(true);"));
    assert!(!label_block("wrapped").contains(".set_ellipsize"));
    assert!(label_block("single").contains(".set_wrap(false);"));
    assert!(!label_block("single").contains(".set_ellipsize"));
    let clamped = label_block("clamped");
    assert!(clamped.contains(".set_wrap(false);"));
    assert!(clamped.contains(".set_ellipsize(gtk4::pango::EllipsizeMode::End);"));
    assert!(label_block("legacy").contains(".set_wrap(false);"));

    // For-loop text goes through the dynamic builder and keeps the same wrap behavior.
    assert!(home.contains("let label_row_text = gtk4::Label::new"));
    let row_start = home
        .find("let label_row_text = gtk4::Label::new")
        .expect("row label");
    let row_block = &home[row_start..];
    let row_end = row_block
        .find(".set_widget_name")
        .unwrap_or(row_block.len());
    let row_block = &row_block[..row_end];
    assert!(row_block.contains(".set_wrap(false);"));
    assert!(row_block.contains(".set_ellipsize(gtk4::pango::EllipsizeMode::End);"));

    assert_gtk4_bundle_compiles_with_rustc("text_wrap", &bundle, &["home"]);
}

#[test]
fn supports_native_capabilities_and_multi_screen_scoping() {
    let source = r##"
(app MultiGtk
  (capabilities
    (use haptics/impact)
    (use biometrics/authenticate))
  (tokens
    (color :text :light "#111111" :dark "#EEEEEE"))
  (screen First
    (action buzz []
      (haptics/impact "light"))
    (view
      (vstack :id "root"
        (text :id "label" :value "Screen 1" :font "Inter" :color :color/text)
        (button :id "buzz_btn" :label "Buzz" :on-tap (call buzz)))))
  (screen Second
    (action auth [prompt :string]
      (await (biometrics/authenticate prompt)))
    (view
      (vstack :id "root"
        (button :id "auth_btn" :label "Auth" :on-tap (call auth "Unlock"))))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let bundle = compile_gtk4(&app).expect("compile should succeed");

    assert_eq!(
        bundle.permissions,
        vec!["haptics/impact", "biometrics/authenticate"]
    );
    assert!(bundle.files.contains_key("first.rs"));
    assert!(bundle.files.contains_key("second.rs"));
    let caps = &bundle.files["capabilities.rs"];
    assert!(caps.contains("pub fn haptics_impact("));
    assert!(caps.contains("pub fn biometrics_authenticate("));
    assert!(!caps.contains("clipboard_copy"));

    let css = &bundle.files["style.css"];
    assert!(css.contains(".refinel-screen-first .refinel-node-root"));
    assert!(css.contains(".refinel-screen-second .refinel-node-root"));
    assert!(css.contains("\"Inter\", sans-serif"));
}

#[test]
fn registers_and_dispatches_via_compiler_registry() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    let mut registry = refinel_core::CompilerRegistry::new();
    registry.register(Gtk4Compiler);
    let bundle = registry
        .compile_by_name("gtk", &app)
        .expect("registry should dispatch gtk4 aliases");
    assert_eq!(bundle.target, "gtk4");
    assert!(bundle.files.contains_key("style.css"));
    assert!(bundle.files.contains_key("home.rs"));
}

#[test]
fn rejects_invalid_app_before_codegen() {
    let source = r##"
(app BrokenGtk
  (screen Main
    (view
      (vstack :id "root"
        (text :id "t" :value "bad" :color :color/missing)))))
"##;
    let app = parse_app(source).expect("parse should succeed");
    let err = compile_gtk4(&app).expect_err("unknown color token must fail verification");
    assert!(matches!(err, CompileError::VerificationFailed(_)));
}

#[test]
fn maps_abstract_icons_to_lucide_icon_helper() {
    let source = r##"
(app IconGtkApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :primary :light "#2563EB" :dark "#60A5FA"))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "done_lbl" :value "Saved" :icon :icon/check)
        (button :id "copy_btn" :label "Copy" :icon :icon/copy :bg :color/primary)))))
"##;
    let app = parse_app(source).unwrap();
    let bundle = compile_gtk4(&app).expect("gtk4 icon compilation should succeed");
    let home = &bundle.files["home.rs"];

    assert!(bundle.files["icons_data.rs"].contains("pub fn build_lucide_icon("));
    assert!(
        bundle.files["icons_data.rs"].contains("\"lucide-copy\"")
            || bundle.files["icons_data.rs"].contains("copy")
    );
    assert!(home.contains("build_lucide_icon(\"copy\", 16)"));
    assert!(home.contains("build_lucide_icon(\"check\", 16)"));
    assert!(bundle.files["icons_data.rs"].contains("gtk4::gdk::Texture::from_bytes"));
}

const PURE_LOGIC_APP_RFL: &str = r##"(app TaskBoardApp
  (capabilities
    (use clipboard/copy)
    (use haptics/impact))

  (tokens
    (color :bg        :light "#F8FAFC" :dark "#0F172A")
    (color :surface   :light "#FFFFFF" :dark "#1E293B")
    (color :text      :light "#0F172A" :dark "#F8FAFC")
    (color :primary   :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (space :sm 8)
    (space :md 16)
    (radius :md 10))

  (record Task
    (id :int)
    (title :string)
    (priority :int)
    (done :bool)
    (score :float))

  (enum Filter
    All
    Active
    Done
    (ByTag :string))

  (enum LoadState
    Idle
    (Loaded (list Task))
    (Failed :string))

  (fn make-task [id :int title :string priority :int score :float] Task
    (Task :id id :title (trim title) :priority (clamp priority 1 5) :done false :score score))

  (fn toggle-task [t Task] Task
    (with t
      :done (not (. t done))
      :priority (min 5 (+ (. t priority) 1))))

  (fn is-active [t Task] :bool
    (not (. t done)))

  (fn task-title [t Task] :string
    (. t title))

  (fn filter-label [f Filter] :string
    (match f
      (case Filter/All "All")
      (case Filter/Active "Active")
      (case Filter/Done "Done")
      (case (Filter/ByTag tag) (str "#" (lower (trim tag))))))

  (fn classify-command [raw :string] :string
    (let [clean (lower (trim raw))]
      (match clean
        (case "all" "cmd:all")
        (case "done" "cmd:done")
        (case other (str "custom:" (upper other) ":" (len other))))))

  (fn visible-tasks [tasks (list Task) f Filter] (list Task)
    (match f
      (case Filter/All tasks)
      (case Filter/Active (filter tasks is-active))
      (case Filter/Done (filter tasks (fn [t] (. t done))))
      (case (Filter/ByTag tag)
        (let [needle (lower tag)]
          (filter tasks (fn [t] (contains? (lower (. t title)) needle)))))))

  (fn ranked-titles [tasks (list Task)] (list :string)
    (let [sorted (sort-by-desc tasks (fn [t] (. t priority)))]
      (map sorted task-title)))

  (fn sorted-by-score [tasks (list Task)] (list Task)
    (sort-by tasks (fn [t] (. t score))))

  (fn sorted-by-title [tasks (list Task)] (list Task)
    (sort-by tasks (fn [t] (. t title))))

  (fn sorted-by-done [tasks (list Task)] (list Task)
    (sort-by tasks (fn [t] (. t done))))

  (fn total-priority [tasks (list Task)] :int
    (fold tasks 0 (fn [acc t] (+ acc (. t priority)))))

  (fn total-score [tasks (list Task)] :float
    (fold tasks 0 (fn [acc t] (+ acc (. t score)))))

  (fn numeric-smoke [x :int y :float] :int
    (let [a (abs x)
          b (max a (min 10 (clamp x 0 20)))
          c (mod (+ b 7) 5)
          f (clamp (max (abs y) (min (to-float a) y)) 0.0 100.0)]
      (+ c (to-int f))))

  (fn string-smoke [s :string] :string
    (let [parts (split (replace (trim s) ";" ",") ",")
          non-empty (filter parts (fn [p] (not (empty? (trim p)))))
          cleaned (map non-empty (fn [p] (lower (trim p))))
          joined (join cleaned "|")]
      (if (and (starts-with? joined "a") (ends-with? joined "z"))
        joined
        (str joined ":" (len joined)))))

  (fn list-smoke [xs (list :int)] :int
    (let [rev (reverse (concat (take xs 2) (drop xs 1)))
          with-extra (append rev 99)
          has-99 (contains? with-extra 99)
          first-v (unwrap-or (first with-extra) 0)
          last-v (unwrap-or (last with-extra) 0)
          second-v (unwrap-or (nth with-extra 1) 0)
          found-big (find with-extra (fn [n] (> n 50)))
          any-big (any? with-extra (fn [n] (> n 50)))
          all-pos (all? with-extra (fn [n] (>= n 0)))
          empty-check (empty? (empty-list :int))]
      (+ first-v last-v second-v
         (unwrap-or (map-some found-big (fn [n] (+ n 1))) 0)
         (if (and has-99 any-big all-pos empty-check) (len with-extra) 0))))

  (fn parse-and-double [raw :string] (result :int :string)
    (let [parsed (parse-int raw)
          checked (and-then parsed (fn [n] (if (>= n 0) (ok (* n 2)) (err "negative"))))]
      (map-err (map-ok checked (fn [n] (+ n 1))) (fn [e] (str "ERR:" e)))))

  (fn parse-float-or-zero [raw :string] :float
    (let [r (parse-float raw)]
      (if (is-ok r)
        (unwrap-or r 0.0)
        (if (is-err r) -1.0 0.0))))

  (fn option-chain [xs (list :int)] (option :int)
    (let [head (first xs)]
      (if (is-some head)
        (and-then head (fn [n] (if (> n 0) (some (* n 10)) (none :int))))
        (if (is-none head) (none :int) head))))

  (fn option-result-edge-cases [] :bool
    (and (is-ok (ok 1))
         (is-err (err "boom"))
         (is-none none)
         (empty? [])
         (= (unwrap-or (first []) 42) 42)
         (= (unwrap-or (ok 7) 0) 7)
         (= (unwrap-or (err "x") 9) 9)
         (= (ok 5) (ok 5))))

  (fn load-state-summary [ls LoadState] :string
    (match ls
      (case LoadState/Idle "Idle")
      (case (LoadState/Loaded items) (str "Loaded " (len items)))
      (case (LoadState/Failed msg) (str "Error: " msg))))

  (fn add-ints [a :int b :int] :int
    (+ a b))

  (fn sum-with-fn [xs (list :int)] :int
    (fold xs 0 add-ints))

  (fn match-primitives-and-wrappers [n :int flag :bool opt (option :int) res (result :int :string)] :string
    (let [n-label (match n
                    (case 0 "zero")
                    (case 1 "one")
                    (case other (str "n=" other)))
          b-label (match flag
                    (case true "yes")
                    (case false "no"))
          o-label (match opt
                    (case (some v) (str "some:" v))
                    (case none "none"))
          r-label (match res
                    (case (ok v) (str "ok:" v))
                    (case (err e) (str "err:" e)))
          mixed-list [1 2.5]
          mixed-if (if flag 1 2.5)]
      (str n-label "|" b-label "|" o-label "|" r-label "|" (len mixed-list) "|" (to-int (+ mixed-if 0.5)))))

  (screen Board
    (state tasks (list Task)
      [(make-task 1 "Write GTK4 compiler" 3 4.5)
       (make-task 2 "Ship release" 5 9.0)])
    (state active-filter Filter Filter/All)
    (state load-state LoadState LoadState/Idle)
    (state selected (option Task) none)
    (state memo :string "42")
    (state status :string "Ready")
    (state min-priority :int 2)

    (fn screen-badge [tasks (list Task) f Filter] :string
      (str (filter-label f) " (" (len (visible-tasks tasks f)) ")"))

    (fn screen-summary [tasks (list Task) f Filter] :string
      (str (screen-badge tasks f) " / sum=" (total-priority tasks)))

    (action apply-filter [next Filter]
      (do
        (set! active-filter next)
        (haptics/impact "light")
        (match next
          (case Filter/All (set! status "Showing all"))
          (case Filter/Active (set! status "Showing active"))
          (case Filter/Done (set! status "Showing done"))
          (case (Filter/ByTag tag) (set! status (str "Tag: " (filter-label (Filter/ByTag tag))))))))

    (action parse-and-copy []
      (let [memo (trim memo)
            parsed (parse-and-double memo)]
        (match parsed
          (case (ok n)
            (do
              (set! status (str "Parsed: " n))
              (await (clipboard/copy (str n)))))
          (case (err msg)
            (set! status msg)))))

    (action handle-command []
      (match memo
        (case "clear"
          (do
            (set! tasks [])
            (set! selected none)
            (set! load-state LoadState/Idle)))
        (case "load"
          (set! load-state (LoadState/Loaded tasks)))
        (case other
          (let [next-task (make-task (+ (len tasks) 1) other 4 7.5)]
            (do
              (set! tasks (append tasks next-task))
              (set! selected (some next-task))
              (set! status (classify-command other)))))))

    (action inspect-selected []
      (match selected
        (case (some t)
          (set! status (str "Selected: " (. (toggle-task t) title))))
        (case none
          (set! status "None"))))

    (view
      (vstack :id "root" :gap :space/md :bg :color/bg
        (text :id "header"
              :value (screen-summary tasks active-filter)
              :size 22
              :weight :bold
              :color :color/text)
        (text :id "high_count"
              :value (str "High: " (len (filter tasks (fn [t] (>= (. t priority) min-priority)))))
              :size 14
              :color :color/text)
        (text :id "load_lbl"
              :value (load-state-summary load-state)
              :size 14
              :color :color/text)
        (text :id "status_lbl" :value status :size 14 :color :color/text)
        (text-field :id "cmd_input" :placeholder "Command" :bind memo)
        (hstack :id "actions" :gap :space/sm
          (button :id "tag_btn" :label "Tag" :bg :color/primary :color :color/on-accent :radius :radius/md
                  :on-tap (call apply-filter (Filter/ByTag "GTK4")))
          (button :id "parse_btn" :label "Parse" :bg :color/surface :radius :radius/md
                  :on-tap (call parse-and-copy))
          (button :id "cmd_btn" :label "Run" :bg :color/surface :radius :radius/md
                  :on-tap (call handle-command))
          (button :id "sel_btn" :label "Inspect" :bg :color/surface :radius :radius/md
                  :on-tap (call inspect-selected)))))))
"##;

#[test]
fn omits_logic_file_when_app_uses_only_primitives() {
    let app = parse_app(COUNTER_RFL).expect("counter.rfl should parse");
    assert!(!app.needs_logic_support());
    let bundle = compile_gtk4(&app).expect("compile should succeed");
    assert!(!bundle.files.contains_key("logic.rs"));
    let home = &bundle.files["home.rs"];
    assert!(!home.contains("use crate::logic::*;"));
}

#[test]
fn compiles_pure_logic_compound_types_and_actions_to_gtk4() {
    let app = parse_app(PURE_LOGIC_APP_RFL).expect("pure logic app should parse");
    assert!(app.needs_logic_support());

    let bundle = compile_gtk4(&app).expect("gtk4 pure logic compile should succeed");
    assert!(bundle.files.contains_key("logic.rs"));
    assert!(bundle.files.contains_key("board.rs"));
    assert!(bundle.files.contains_key("capabilities.rs"));
    assert!(bundle.files.contains_key("style.css"));

    let logic = &bundle.files["logic.rs"];
    assert!(logic.contains("pub struct Task {"));
    assert!(logic.contains("pub enum Filter {"));
    assert!(logic.contains("ByTag(String),"));
    assert!(logic.contains("pub enum LoadState {"));
    assert!(logic.contains("Loaded(Vec<Task>),"));
    assert!(logic.contains("pub fn make_task("));
    assert!(logic.contains("let mut __r = "));
    assert!(logic.contains("refinel_sort_by_desc("));
    assert!(logic.contains("refinel_sort_by("));
    assert!(logic.contains("refinel_fold("));
    assert!(logic.contains("refinel_filter("));
    assert!(logic.contains("refinel_map("));
    assert!(logic.contains("match __scrut.as_str()"));

    let board = &bundle.files["board.rs"];
    assert!(board.contains("use crate::logic::*;"));
    assert!(board.contains("fn screen_badge("));
    assert!(board.contains("fn screen_summary("));
    assert!(board.contains("crate::logic::filter_label("));
    assert!(board.contains("crate::logic::visible_tasks("));
    assert!(board.contains("crate::logic::total_priority("));
    assert!(board.contains("crate::logic::parse_and_double("));
    assert!(board.contains("crate::logic::classify_command("));
    assert!(board.contains("crate::logic::make_task("));
    assert!(board.contains("crate::logic::toggle_task("));
    assert!(board.contains("crate::logic::load_state_summary("));
    assert!(board.contains("tasks: Vec<Task>,"));
    assert!(board.contains("active_filter: Filter,"));
    assert!(board.contains("selected: Option<Task>,"));
    assert!(board.contains("Filter::ByTag(String::from(\"GTK4\"))"));
    assert!(board.contains("match __scrut.as_str()"));
    assert!(board.contains("let other = String::from(other);"));
    assert!(board.contains("gtk4::glib::MainContext::default().spawn_local"));
    assert!(board.contains("capabilities::clipboard_copy(&cap_arg);"));
    assert!(board.contains("capabilities::haptics_impact(&cap_arg);"));
}

#[test]
fn emitted_logic_rs_compiles_with_rustc_and_executes_correctly() {
    let app = parse_app(PURE_LOGIC_APP_RFL).expect("pure logic app should parse");
    let bundle = compile_gtk4(&app).expect("gtk4 pure logic compile should succeed");
    let logic_src = &bundle.files["logic.rs"];

    let tmp_dir = std::env::temp_dir().join(format!(
        "refinel_gtk4_logic_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

    let logic_path = tmp_dir.join("logic.rs");
    let rlib_path = tmp_dir.join("liblogic.rlib");
    std::fs::write(&logic_path, logic_src).expect("write logic.rs");

    // 1. Compile emitted logic.rs directly as a standalone Rust 2021 library
    let output = std::process::Command::new("rustc")
        .arg("--crate-type")
        .arg("lib")
        .arg("--edition")
        .arg("2021")
        .arg("-D")
        .arg("warnings")
        .arg("--crate-name")
        .arg("logic")
        .arg(&logic_path)
        .arg("-o")
        .arg(&rlib_path)
        .output()
        .expect("rustc must be available");

    if !output.status.success() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        panic!(
            "rustc failed to compile emitted logic.rs:\nSTDOUT:\n{}\nSTDERR:\n{}\nSOURCE:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            logic_src
        );
    }

    // 2. Link against liblogic.rlib and execute assertions on the compiled functions
    let driver_path = tmp_dir.join("driver.rs");
    let bin_path = tmp_dir.join("driver_bin");
    let driver_src = r##"
fn main() {
    use logic::*;

    let t1 = make_task(1, String::from("  Alpha  "), 2, 3.5);
    let t2 = make_task(2, String::from("Beta"), 9, 1.5);
    let t3 = toggle_task(make_task(3, String::from("Gamma"), 4, 2.5));
    assert_eq!(t1.title, "Alpha");
    assert_eq!(t2.priority, 5);
    assert!(t3.done);
    assert_eq!(t3.priority, 5);

    let tasks = vec![t1.clone(), t2.clone(), t3.clone()];
    assert_eq!(filter_label(Filter::All), "All");
    assert_eq!(filter_label(Filter::ByTag(String::from("  Urgent "))), "#urgent");
    assert_eq!(classify_command(String::from("  ALL ")), "cmd:all");
    assert_eq!(classify_command(String::from("hello")), "custom:HELLO:5");

    assert_eq!(visible_tasks(tasks.clone(), Filter::Active).len(), 2);
    assert_eq!(visible_tasks(tasks.clone(), Filter::Done).len(), 1);
    assert_eq!(visible_tasks(tasks.clone(), Filter::ByTag(String::from("alp"))).len(), 1);

    let ranked = ranked_titles(tasks.clone());
    assert_eq!(ranked, vec!["Beta", "Gamma", "Alpha"]);

    let by_score = sorted_by_score(tasks.clone());
    assert_eq!(by_score.iter().map(|t| t.id).collect::<Vec<_>>(), vec![2, 3, 1]);

    let by_title = sorted_by_title(vec![t3.clone(), t1.clone(), t2.clone()]);
    assert_eq!(by_title.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), vec!["Alpha", "Beta", "Gamma"]);

    let by_done = sorted_by_done(vec![t3.clone(), t1.clone()]);
    assert!(!by_done[0].done);
    assert!(by_done[1].done);

    assert_eq!(total_priority(tasks.clone()), 12);
    assert!((total_score(tasks.clone()) - 7.5).abs() < 1e-9);

    assert_eq!(numeric_smoke(-4, -2.5), 3);
    assert_eq!(string_smoke(String::from("  a ; B ; z ")), "a|b|z");
    assert_eq!(list_smoke(vec![10, 20, 30]), 254);

    assert_eq!(parse_and_double(String::from("21")), Ok(43));
    assert_eq!(parse_and_double(String::from("-3")), Err(String::from("ERR:negative")));
    assert!((parse_float_or_zero(String::from("3.25")) - 3.25).abs() < 1e-9);
    assert!((parse_float_or_zero(String::from("nope")) - (-1.0)).abs() < 1e-9);

    assert_eq!(option_chain(vec![5, 6]), Some(50));
    assert_eq!(option_chain(vec![-2]), None);
    assert_eq!(option_chain(vec![]), None);
    assert!(option_result_edge_cases());

    assert_eq!(load_state_summary(LoadState::Idle), "Idle");
    assert_eq!(load_state_summary(LoadState::Loaded(tasks)), "Loaded 3");
    assert_eq!(load_state_summary(LoadState::Failed(String::from("net"))), "Error: net");

    assert_eq!(sum_with_fn(vec![1, 2, 3, 4]), 10);
    assert_eq!(
        match_primitives_and_wrappers(0, true, Some(7), Ok(9)),
        "zero|yes|some:7|ok:9|2|1"
    );
    assert_eq!(
        match_primitives_and_wrappers(5, false, None, Err(String::from("no"))),
        "n=5|no|none|err:no|2|3"
    );
}
"##;
    std::fs::write(&driver_path, driver_src).expect("write driver.rs");

    let compile_driver = std::process::Command::new("rustc")
        .arg("--edition")
        .arg("2021")
        .arg("--extern")
        .arg(format!("logic={}", rlib_path.display()))
        .arg(&driver_path)
        .arg("-o")
        .arg(&bin_path)
        .output()
        .expect("rustc driver compile");

    if !compile_driver.status.success() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        panic!(
            "driver failed to compile:\nSTDOUT:\n{}\nSTDERR:\n{}",
            String::from_utf8_lossy(&compile_driver.stdout),
            String::from_utf8_lossy(&compile_driver.stderr)
        );
    }

    let run_driver = std::process::Command::new(&bin_path)
        .output()
        .expect("execute compiled logic driver");
    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert!(
        run_driver.status.success(),
        "compiled logic driver assertions failed:\nSTDOUT:\n{}\nSTDERR:\n{}",
        String::from_utf8_lossy(&run_driver.stdout),
        String::from_utf8_lossy(&run_driver.stderr)
    );
}

#[test]
fn emitted_screen_rs_typechecks_and_borrowchecks_with_rustc() {
    let app = parse_app(PURE_LOGIC_APP_RFL).expect("pure logic app should parse");
    let bundle = compile_gtk4(&app).expect("gtk4 pure logic compile should succeed");

    let tmp_dir = std::env::temp_dir().join(format!(
        "refinel_gtk4_screen_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

    for (name, content) in &bundle.files {
        std::fs::write(tmp_dir.join(name), content).expect("write bundle file");
    }

    // Compile a minimal `gtk4` stub crate so emitted board.rs + capabilities.rs + logic.rs
    // can be typechecked and borrowchecked unmodified by rustc.
    let gtk4_stub_rs = r##"#![allow(dead_code, unused_variables, unused_imports)]
pub const STYLE_PROVIDER_PRIORITY_APPLICATION: u32 = 600;
pub enum Orientation { Vertical, Horizontal }
pub enum Align { Fill, Start, Center, End }
pub enum Justification { Left, Center, Right }
#[derive(Clone)] pub struct Widget;
#[derive(Clone)] pub struct Box;
#[derive(Clone)] pub struct Label;
#[derive(Clone)] pub struct Button;
#[derive(Clone)] pub struct Entry;
#[derive(Clone)] pub struct Stack;
#[derive(Clone)] pub struct CssProvider;
#[derive(Clone)] pub struct GString(String);
impl GString {
    pub fn as_str(&self) -> &str { &self.0 }
}
impl std::fmt::Display for GString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}
pub mod prelude {
    use super::*;
    pub trait WidgetExt {
        fn set_widget_name(&self, _: &str) {}
        fn add_css_class(&self, _: &str) {}
        fn remove_css_class(&self, _: &str) {}
        fn set_hexpand(&self, _: bool) {}
        fn set_vexpand(&self, _: bool) {}
        fn set_halign(&self, _: Align) {}
        fn set_valign(&self, _: Align) {}
        fn set_size_request(&self, _: i32, _: i32) {}
        fn set_visible(&self, _: bool) {}
        fn upcast(self) -> Widget where Self: Sized { Widget }
    }
    pub trait BoxExt {
        fn append(&self, _: &impl WidgetExt) {}
    }
    pub trait EditableExt {
        fn text(&self) -> GString { GString(String::new()) }
        fn set_text(&self, _: &str) {}
        fn connect_changed<F: Fn(&Entry) + 'static>(&self, _: F) {}
    }
    pub trait ButtonExt {
        fn set_label(&self, _: &str) {}
        fn set_child(&self, _: Option<&impl WidgetExt>) {}
        fn connect_clicked<F: Fn(&Button) + 'static>(&self, _: F) {}
    }
    impl WidgetExt for Box {}
    impl WidgetExt for Label {}
    impl WidgetExt for Button {}
    impl WidgetExt for Entry {}
    impl WidgetExt for Stack {}
    impl BoxExt for Box {}
    impl EditableExt for Entry {}
    impl ButtonExt for Button {}
}
impl Box { pub fn new(_: Orientation, _: i32) -> Self { Self } }
impl Label {
    pub fn new(_: Option<&str>) -> Self { Self }
    pub fn set_text(&self, _: &str) {}
    pub fn set_wrap(&self, _: bool) {}
    pub fn set_ellipsize(&self, _: pango::EllipsizeMode) {}
    pub fn set_xalign(&self, _: f32) {}
    pub fn set_justify(&self, _: Justification) {}
}
impl Button {
    pub fn new() -> Self { Self }
    pub fn with_label(_: &str) -> Self { Self }
}
impl Entry {
    pub fn new() -> Self { Self }
    pub fn set_placeholder_text(&self, _: Option<&str>) {}
    pub fn set_alignment(&self, _: f32) {}
    pub fn connect_activate<F: Fn(&Entry) + 'static>(&self, _: F) {}
}
impl Stack {
    pub fn new() -> Self { Self }
    pub fn set_vhomogeneous(&self, _: bool) {}
    pub fn set_hhomogeneous(&self, _: bool) {}
    pub fn add_named(&self, _: &impl prelude::WidgetExt, _: Option<&str>) {}
    pub fn set_visible_child_name(&self, _: &str) {}
}
impl CssProvider {
    pub fn new() -> Self { Self }
    pub fn load_from_data(&self, _: &str) {}
}
pub fn style_context_add_provider_for_display(_: &gdk::Display, _: &CssProvider, _: u32) {}
pub mod gdk {
    pub struct Clipboard;
    impl Clipboard { pub fn set_text(&self, _: &str) {} }
    pub struct Display;
    impl Display {
        pub fn default() -> Option<Self> { Some(Self) }
        pub fn clipboard(&self) -> Clipboard { Clipboard }
        pub fn beep(&self) {}
    }
}
pub mod pango {
    pub enum EllipsizeMode { End }
}
pub mod glib {
    pub struct MainContext;
    impl MainContext {
        pub fn default() -> Self { Self }
        pub fn spawn_local<F: std::future::Future<Output = ()> + 'static>(&self, _: F) {}
    }
    pub fn idle_add_local_once<F: FnOnce() + 'static>(_f: F) {}
}
"##;

    let gtk4_src = tmp_dir.join("gtk4_stub.rs");
    let gtk4_rlib = tmp_dir.join("libgtk4.rlib");
    std::fs::write(&gtk4_src, gtk4_stub_rs).expect("write gtk4_stub.rs");

    let stub_out = std::process::Command::new("rustc")
        .arg("--crate-type")
        .arg("lib")
        .arg("--edition")
        .arg("2021")
        .arg("--crate-name")
        .arg("gtk4")
        .arg(&gtk4_src)
        .arg("-o")
        .arg(&gtk4_rlib)
        .output()
        .expect("rustc stub compile");
    assert!(
        stub_out.status.success(),
        "gtk4 stub failed:\n{}",
        String::from_utf8_lossy(&stub_out.stderr)
    );

    let lib_rs = "pub mod capabilities;\npub mod logic;\npub mod board;\n";
    let lib_path = tmp_dir.join("lib.rs");
    let rlib_path = tmp_dir.join("libscreen_check.rlib");
    std::fs::write(&lib_path, lib_rs).expect("write lib.rs");

    let output = std::process::Command::new("rustc")
        .arg("--crate-type")
        .arg("lib")
        .arg("--edition")
        .arg("2021")
        .arg("--extern")
        .arg(format!("gtk4={}", gtk4_rlib.display()))
        .arg(&lib_path)
        .arg("-o")
        .arg(&rlib_path)
        .output()
        .expect("rustc must be available");

    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert!(
        output.status.success(),
        "rustc failed to typecheck/borrowcheck emitted screen + logic + capabilities:\nSTDOUT:\n{}\nSTDERR:\n{}\nBOARD.RS:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        bundle.files["board.rs"]
    );
}

#[test]
fn compiles_tasks_example_to_gtk4_and_rustc_validates_logic() {
    let tasks_rfl = include_str!("../../../examples/tasks.rfl");
    let app = parse_app(tasks_rfl).expect("examples/tasks.rfl should parse");
    let bundle = compile_gtk4(&app).expect("examples/tasks.rfl should compile for gtk4");

    assert!(bundle.files.contains_key("style.css"));
    assert!(bundle.files.contains_key("capabilities.rs"));
    assert!(bundle.files.contains_key("logic.rs"));
    assert!(bundle.files.contains_key("home.rs"));
    assert_eq!(bundle.permissions, vec!["clipboard/copy"]);

    let logic_src = &bundle.files["logic.rs"];
    assert!(logic_src.contains("pub struct Task {"));
    assert!(logic_src.contains("pub enum Filter {"));
    assert!(logic_src.contains("pub enum ValidationError {"));
    assert!(logic_src.contains("pub fn validate_title("));
    assert!(logic_src.contains("pub fn sort_tasks("));

    let home_src = &bundle.files["home.rs"];
    assert!(home_src.contains("use crate::logic::*;"));
    assert!(home_src.contains("fn format_summary("));
    assert!(home_src.contains("fn format_error("));
    assert!(home_src.contains("fn format_task_lines("));
    assert!(home_src.contains("crate::logic::validate_title("));
    assert!(home_src.contains("crate::logic::filter_tasks("));
    assert!(home_src.contains("crate::logic::sort_tasks("));

    let tmp_dir = std::env::temp_dir().join(format!(
        "refinel_gtk4_tasks_example_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let logic_path = tmp_dir.join("logic.rs");
    let rlib_path = tmp_dir.join("libtasks_logic.rlib");
    std::fs::write(&logic_path, logic_src).expect("write logic.rs");

    let output = std::process::Command::new("rustc")
        .arg("--crate-type")
        .arg("lib")
        .arg("--edition")
        .arg("2021")
        .arg("-D")
        .arg("warnings")
        .arg(&logic_path)
        .arg("-o")
        .arg(&rlib_path)
        .output()
        .expect("rustc must be available");

    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert!(
        output.status.success(),
        "rustc failed to compile examples/tasks.rfl logic.rs:\nSTDOUT:\n{}\nSTDERR:\n{}\nSOURCE:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        logic_src
    );
}

fn assert_gtk4_bundle_compiles_with_rustc(
    tag: &str,
    bundle: &refinel_core::CompiledBundle,
    screen_mods: &[&str],
) {
    let tmp_dir = std::env::temp_dir().join(format!(
        "refinel_gtk4_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");

    for (name, content) in &bundle.files {
        std::fs::write(tmp_dir.join(name), content).expect("write bundle file");
    }

    let gtk4_stub_rs = r##"#![allow(dead_code, unused_variables, unused_imports)]
pub const STYLE_PROVIDER_PRIORITY_APPLICATION: u32 = 600;
pub enum Orientation { Vertical, Horizontal }
pub enum Align { Fill, Start, Center, End }
pub enum Justification { Left, Center, Right }
#[derive(Clone)] pub struct Widget;
#[derive(Clone)] pub struct Box;
#[derive(Clone)] pub struct Label;
#[derive(Clone)] pub struct Button;
#[derive(Clone)] pub struct Entry;
#[derive(Clone)] pub struct Stack;
#[derive(Clone)] pub struct Image;
#[derive(Clone)] pub struct CssProvider;
#[derive(Clone)] pub struct GString(String);
impl GString {
    pub fn as_str(&self) -> &str { &self.0 }
}
impl std::fmt::Display for GString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}
pub mod prelude {
    use super::*;
    pub trait WidgetExt {
        fn set_widget_name(&self, _: &str) {}
        fn add_css_class(&self, _: &str) {}
        fn remove_css_class(&self, _: &str) {}
        fn set_hexpand(&self, _: bool) {}
        fn set_vexpand(&self, _: bool) {}
        fn set_halign(&self, _: Align) {}
        fn set_valign(&self, _: Align) {}
        fn set_size_request(&self, _: i32, _: i32) {}
        fn set_visible(&self, _: bool) {}
        fn first_child(&self) -> Option<Widget> { None }
        fn upcast(self) -> Widget where Self: Sized { Widget }
    }
    pub trait BoxExt {
        fn append(&self, _: &impl WidgetExt) {}
        fn remove(&self, _: &impl WidgetExt) {}
    }
    pub trait EditableExt {
        fn text(&self) -> GString { GString(String::new()) }
        fn set_text(&self, _: &str) {}
        fn connect_changed<F: Fn(&Entry) + 'static>(&self, _: F) {}
    }
    pub trait ButtonExt {
        fn set_label(&self, _: &str) {}
        fn set_child(&self, _: Option<&impl WidgetExt>) {}
        fn connect_clicked<F: Fn(&Button) + 'static>(&self, _: F) {}
    }
    pub trait DisplayExt {
        fn clipboard(&self) -> gdk::Clipboard { gdk::Clipboard }
        fn beep(&self) {}
    }
    impl WidgetExt for Widget {}
    impl WidgetExt for Box {}
    impl WidgetExt for Label {}
    impl WidgetExt for Button {}
    impl WidgetExt for Entry {}
    impl WidgetExt for Stack {}
    impl WidgetExt for Image {}
    impl BoxExt for Box {}
    impl EditableExt for Entry {}
    impl ButtonExt for Button {}
    impl DisplayExt for gdk::Display {}
}
impl Box { pub fn new(_: Orientation, _: i32) -> Self { Self } }
impl Label {
    pub fn new(_: Option<&str>) -> Self { Self }
    pub fn set_text(&self, _: &str) {}
    pub fn set_wrap(&self, _: bool) {}
    pub fn set_ellipsize(&self, _: pango::EllipsizeMode) {}
    pub fn set_xalign(&self, _: f32) {}
    pub fn set_justify(&self, _: Justification) {}
}
impl Button {
    pub fn new() -> Self { Self }
    pub fn with_label(_: &str) -> Self { Self }
}
impl Entry {
    pub fn new() -> Self { Self }
    pub fn set_placeholder_text(&self, _: Option<&str>) {}
    pub fn set_alignment(&self, _: f32) {}
    pub fn connect_activate<F: Fn(&Entry) + 'static>(&self, _: F) {}
}
impl Stack {
    pub fn new() -> Self { Self }
    pub fn set_vhomogeneous(&self, _: bool) {}
    pub fn set_hhomogeneous(&self, _: bool) {}
    pub fn add_named(&self, _: &impl prelude::WidgetExt, _: Option<&str>) {}
    pub fn set_visible_child_name(&self, _: &str) {}
}
impl Image {
    pub fn from_paintable(_: Option<&gdk::Texture>) -> Self { Self }
    pub fn from_icon_name(_: &str) -> Self { Self }
    pub fn set_pixel_size(&self, _: i32) {}
}
impl CssProvider {
    pub fn new() -> Self { Self }
    pub fn load_from_data(&self, _: &str) {}
}
pub fn style_context_add_provider_for_display(_: &gdk::Display, _: &CssProvider, _: u32) {}
pub mod gdk {
    pub struct Clipboard;
    impl Clipboard { pub fn set_text(&self, _: &str) {} }
    pub struct Display;
    impl Display {
        pub fn default() -> Option<Self> { Some(Self) }
    }
    pub struct Texture;
    impl Texture {
        pub fn from_bytes(_: &super::glib::Bytes) -> Result<Self, ()> { Ok(Self) }
    }
}
pub mod pango {
    pub enum EllipsizeMode { End }
}
pub mod glib {
    pub struct Bytes;
    impl Bytes {
        pub fn from_static(_: &'static [u8]) -> Self { Self }
    }
    pub struct MainContext;
    impl MainContext {
        pub fn default() -> Self { Self }
        pub fn spawn_local<F: std::future::Future<Output = ()> + 'static>(&self, _: F) {}
    }
    pub fn idle_add_local_once<F: FnOnce() + 'static>(_f: F) {}
}
"##;

    let gtk4_src = tmp_dir.join("gtk4_stub.rs");
    let gtk4_rlib = tmp_dir.join("libgtk4.rlib");
    std::fs::write(&gtk4_src, gtk4_stub_rs).expect("write gtk4_stub.rs");

    let stub_out = std::process::Command::new("rustc")
        .arg("--crate-type")
        .arg("lib")
        .arg("--edition")
        .arg("2021")
        .arg("--crate-name")
        .arg("gtk4")
        .arg(&gtk4_src)
        .arg("-o")
        .arg(&gtk4_rlib)
        .output()
        .expect("rustc stub compile");
    assert!(
        stub_out.status.success(),
        "gtk4 stub failed:\n{}",
        String::from_utf8_lossy(&stub_out.stderr)
    );

    let mut lib_rs = String::new();
    if bundle.files.contains_key("capabilities.rs") {
        lib_rs.push_str("pub mod capabilities;\n");
    }
    if bundle.files.contains_key("logic.rs") {
        lib_rs.push_str("pub mod logic;\n");
    }
    if bundle.files.contains_key("icons_data.rs") {
        lib_rs.push_str("pub mod icons_data;\n");
    }
    for m in screen_mods {
        lib_rs.push_str(&format!("pub mod {m};\n"));
    }

    let lib_path = tmp_dir.join("lib.rs");
    let rlib_path = tmp_dir.join(format!("lib{tag}.rlib"));
    std::fs::write(&lib_path, &lib_rs).expect("write lib.rs");

    let output = std::process::Command::new("rustc")
        .arg("--crate-type")
        .arg("lib")
        .arg("--edition")
        .arg("2021")
        .arg("-D")
        .arg("warnings")
        .arg("--extern")
        .arg(format!("gtk4={}", gtk4_rlib.display()))
        .arg(&lib_path)
        .arg("-o")
        .arg(&rlib_path)
        .output()
        .expect("rustc must be available");

    let _ = std::fs::remove_dir_all(&tmp_dir);

    assert!(
        output.status.success(),
        "rustc -D warnings failed for {tag}:\nSTDOUT:\n{}\nSTDERR:\n{}\nFILES:\n{:#?}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        screen_mods
            .iter()
            .map(|m| (*m, &bundle.files[&format!("{m}.rs")]))
            .collect::<Vec<_>>()
    );
}

const FOR_LIST_APP_RFL: &str = r##"(app ListDemoApp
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
    (radius :md 10))

  (record Item
    (id :int)
    (title :string)
    (done :bool)
    (tags (list :string)))

  (fn toggle-item-in-list [items (list Item) target-id :int] (list Item)
    (map items (fn [it]
      (if (= (. it id) target-id)
        (with it :done (not (. it done)))
        it))))

  (screen ListScreen
    (state items (list Item)
      [(Item :id 1 :title "First" :done false :tags ["ui" "gtk"])
       (Item :id 2 :title "Second" :done true :tags ["rust"])])
    (state item :string "outer-state-shadowed")
    (state last-action :string "none")

    (action toggle-one [id :int]
      (do
        (set! items (toggle-item-in-list items id))
        (set! last-action (str "toggled:" id))))

    (action copy-tag [tag :string]
      (do
        (await (clipboard/copy tag))
        (set! last-action (str "copied:" tag))))

    (view
      (vstack :id "root" :gap :space/md :bg :color/bg
        (text :id "status" :value (str item " / " last-action) :size 16 :color :color/text)

        (vstack :id "keyed_list_wrap" :gap :space/sm
          (for :id "item_list" [item items] :key (. item id)
            (vstack :id "item_card" :gap :space/sm :padding :space/sm :bg :color/surface :radius :radius/md
              (hstack :id "item_header" :gap :space/sm
                (button :id "row_toggle_btn"
                        :label (if (. item done) "Done" "Open")
                        :icon :icon/check
                        :bg :color/primary
                        :color :color/on-accent
                        :radius :radius/md
                        :on-tap (call toggle-one (. item id)))
                (if :id "row_state_badge" (. item done)
                  (text :id "done_lbl" :value (str "[x] " (. item title)) :size 15 :color :color/primary)
                  (text :id "open_lbl" :value (str "[ ] " (. item title)) :size 15 :color :color/text)))
              (hstack :id "tag_bar" :gap :space/sm
                (for :id "tag_list" [tag (. item tags)]
                  (button :id "tag_chip"
                          :label (str "#" tag)
                          :bg :color/bg
                          :color :color/text
                          :radius :radius/md
                          :on-tap (call copy-tag tag)))))))

        (hstack :id "unkeyed_bar" :gap :space/md
          (for :id "plain_chips" [label ["Alpha" "Beta"]]
            (text :id "chip_lbl" :value label :size 13 :color :color/text)))))))
"##;

#[test]
fn compiles_for_loops_keyed_unkeyed_nested_if_and_buttons_to_gtk4() {
    let app = parse_app(FOR_LIST_APP_RFL).expect("for list app should parse");
    assert!(app.needs_logic_support());

    let bundle = compile_gtk4(&app).expect("gtk4 for list compile should succeed");
    assert!(bundle.files.contains_key("style.css"));
    assert!(bundle.files.contains_key("logic.rs"));
    assert!(bundle.files.contains_key("capabilities.rs"));
    assert!(bundle.files.contains_key("list_screen.rs"));

    // CSS traverses into ViewKind::For children so template nodes receive CSS classes
    let css = &bundle.files["style.css"];
    assert!(css.contains(".refinel-node-item-card {"));
    assert!(css.contains(".refinel-node-row-toggle-btn {"));
    assert!(css.contains(".refinel-node-done-lbl {"));
    assert!(css.contains(".refinel-node-open-lbl {"));
    assert!(css.contains(".refinel-node-tag-chip {"));
    assert!(css.contains(".refinel-node-chip-lbl {"));

    let screen = &bundle.files["list_screen.rs"];
    // Parent orientation & spacing inherited by `for` containers
    assert!(
        screen.contains("let for_box_item_list = gtk4::Box::new(gtk4::Orientation::Vertical, 8);")
    );
    assert!(
        screen.contains(
            "let for_box_plain_chips = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);"
        )
    );
    assert!(
        screen.contains("let for_box_tag_list = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);")
    );

    // sync_ui_slot pattern emitted for dynamic row button handlers
    assert!(screen.contains(
        "let sync_ui_slot: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));"
    ));
    assert!(screen.contains("*sync_ui_slot.borrow_mut() = Some(Rc::clone(&sync_ui));"));

    // Clearing and rebuilding dynamic rows, keyed & unkeyed enumeration, nested keys
    assert!(screen.contains("while let Some(child) = for_box_item_list.first_child() {"));
    assert!(screen.contains("for_box_item_list.remove(&child);"));
    assert!(screen.contains("for item in __items_0 {"));
    assert!(screen.contains("let __key_0 = item.clone().id;"));
    assert!(screen.contains("for (__key_1, tag) in __items_1.into_iter().enumerate() {"));
    assert!(screen.contains("&format!(\"tag_chip#{}#{}\", __key_0, __key_1)"));
    assert!(screen.contains("for (__key_0, label) in __items_0.into_iter().enumerate() {"));

    // Loop variable `item` shadows screen state `item` inside loop, while outer `status` reads `st.item`
    assert!(screen.contains("st.item.clone()"));
    assert!(screen.contains("let arg_0 = item.clone().id;"));
    assert!(screen.contains("let arg_0 = tag.clone();"));
    assert!(screen.contains("action_toggle_one(&state, &sync_ui, arg_0);"));
    assert!(screen.contains("action_copy_tag(Rc::clone(&state), sync_ui, arg_0.clone());"));

    // `if` inside `for` builds dynamic gtk4::Widget via upcast
    assert!(
        screen.contains("let if_branch_row_state_badge: gtk4::Widget = if item.clone().done {")
    );

    // CounterApp stays 100% unchanged without sync_ui_slot or first_child clearing
    let counter_app = parse_app(COUNTER_RFL).expect("counter parses");
    let counter_bundle = compile_gtk4(&counter_app).expect("counter compiles");
    assert!(!counter_bundle.files["home.rs"].contains("sync_ui_slot"));
    assert!(!counter_bundle.files["home.rs"].contains("first_child"));

    // Full rustc --edition 2021 -D warnings check across logic.rs + capabilities.rs + list_screen.rs
    assert_gtk4_bundle_compiles_with_rustc("for_list_screen", &bundle, &["list_screen"]);
}

#[test]
fn tasks_example_with_for_list_compiles_cleanly_with_rustc_deny_warnings() {
    let tasks_rfl = include_str!("../../../examples/tasks.rfl");
    let app = parse_app(tasks_rfl).expect("examples/tasks.rfl should parse");
    let bundle = compile_gtk4(&app).expect("examples/tasks.rfl should compile for gtk4");

    let css = &bundle.files["style.css"];
    assert!(css.contains(".refinel-node-task-row {"));
    assert!(css.contains(".refinel-node-task-toggle-btn {"));
    assert!(css.contains(".refinel-node-task-title {"));

    let home = &bundle.files["home.rs"];
    assert!(
        home.contains("let for_box_task_list = gtk4::Box::new(gtk4::Orientation::Vertical, 8);")
    );
    assert!(home.contains("let sync_ui_slot: Rc<RefCell<Option<Rc<dyn Fn()>>>>"));
    assert!(home.contains("action_toggle_item(&state, &sync_ui, arg_0);"));

    // Full rustc --edition 2021 -D warnings check on examples/tasks.rfl
    assert_gtk4_bundle_compiles_with_rustc("tasks_example_full", &bundle, &["home"]);
}

#[test]
fn icon_only_buttons_and_texts_omit_empty_label_and_compile_without_warnings() {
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
    (state dyn_text :string "")
    (state rows (list Row) [(Row :id 1 :lbl "")])
    (action noop [] (set! dyn_label ""))
    (view
      (vstack :id "root" :bg :color/bg
        (button :id "check_btn" :label "" :icon :icon/check :width 32 :height 32 :bg :color/accent :color :color/fg :on-tap (call noop))
        (button :id "dyn_btn" :label dyn_label :icon :icon/star :bg :color/accent :color :color/fg :on-tap (call noop))
        (button :id "add_btn" :label "Add" :icon :icon/plus :bg :color/accent :color :color/fg :on-tap (call noop))
        (text :id "icon_only_txt" :value "" :icon :icon/trash :color :color/accent)
        (text :id "dyn_icon_txt" :value dyn_text :icon :icon/search :color :color/accent)
        (for :id "row_list" [row rows] :key (. row id)
          (hstack :id "row_item"
            (button :id "row_check" :label "" :icon :icon/check :width 32 :height 32 :on-tap (call noop))
            (button :id "row_dyn" :label (. row lbl) :icon :icon/star :on-tap (call noop))
            (text :id "row_icon_txt" :value "" :icon :icon/trash :color :color/accent)
            (text :id "row_dyn_txt" :value (. row lbl) :icon :icon/search :color :color/accent)))))))
"##;

    let app = parse_app(source).expect("icon center app parses");
    let bundle = compile_gtk4(&app).expect("compile_gtk4 succeeds");
    let home = &bundle.files["home.rs"];
    let css = &bundle.files["style.css"];

    assert!(
        css.contains(".refinel-node-check-btn") && css.contains("padding: 0px;"),
        "fixed-size icon-only button should default to 0px padding in GTK4 CSS"
    );
    assert!(
        !home.contains("gtk4::Label::new(Some(\"\"))"),
        "empty static labels/values must not construct unused gtk4::Label alongside icons"
    );
    assert!(home.contains("button_check_btn.set_child(Some(&button_check_btn_icon));"));
    assert!(home.contains("button_dyn_btn_label.set_visible(!__t.is_empty());"));
    assert!(home.contains("label_dyn_icon_txt.set_visible(!__t.is_empty());"));
    assert!(home.contains("button_row_check.set_child(Some(&button_row_check_icon));"));

    assert_gtk4_bundle_compiles_with_rustc("icon_only_centering", &bundle, &["home"]);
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
    (state label :string "Hello")
    (view
      (vstack :id "home" :bg :color/bg :width 420 :height 800
        (box :id "card" :bg :color/surface :width 388 :height 120
          (text :id "title" :value label :color :color/text))))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_gtk4(&app).expect("compile_gtk4 succeeds");
    let css = &bundle.files["style.css"];
    let home = &bundle.files["home.rs"];

    let home_css_start = css.find(".refinel-node-home {").expect("home css");
    let home_css_end = css[home_css_start..].find('}').expect("closing brace") + home_css_start;
    let home_css = &css[home_css_start..=home_css_end];
    assert!(!home_css.contains("min-width: 420px;"));
    assert!(!home_css.contains("min-height: 800px;"));

    let card_css_start = css.find(".refinel-node-card {").expect("card css");
    let card_css_end = css[card_css_start..].find('}').expect("closing brace") + card_css_start;
    let card_css = &css[card_css_start..=card_css_end];
    assert!(card_css.contains("min-width: 388px;"));
    assert!(card_css.contains("min-height: 120px;"));

    assert!(home.contains("vstack_home.set_hexpand(true);"));
    assert!(home.contains("vstack_home.set_vexpand(true);"));
    assert!(!home.contains("vstack_home.set_size_request("));
    assert!(home.contains("box_card.set_size_request(388, 120);"));

    assert_gtk4_bundle_compiles_with_rustc("root_full_viewport", &bundle, &["home"]);
}

#[test]
fn compile_gtk4_maps_fill_to_expand_and_fill_alignment() {
    let source = r##"
(app FillApp
  (screen Home
    (state title :string "Hi")
    (view
      (vstack :id "root" :width :fill :height :fill
        (text :id "label" :value title)
        (box :id "width_fill" :width :fill)
        (box :id "height_fill" :height :fill)
        (box :id "both_fill" :width :fill :height :fill)
        (box :id "fixed" :width 120 :height 80)))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_gtk4(&app).expect("compile_gtk4 succeeds");
    let home = &bundle.files["home.rs"];
    let css = &bundle.files["style.css"];

    assert!(home.contains("box_width_fill.set_hexpand(true);"));
    assert!(home.contains("box_width_fill.set_halign(gtk4::Align::Fill);"));
    assert!(!home.contains("box_width_fill.set_size_request("));
    assert!(home.contains("box_height_fill.set_vexpand(true);"));
    assert!(home.contains("box_height_fill.set_valign(gtk4::Align::Fill);"));
    assert!(!home.contains("box_height_fill.set_size_request("));
    assert!(home.contains("box_both_fill.set_hexpand(true);"));
    assert!(home.contains("box_both_fill.set_vexpand(true);"));
    assert!(!home.contains("box_both_fill.set_size_request("));
    assert!(home.contains("box_fixed.set_size_request(120, 80);"));
    assert!(!home.contains("root.set_size_request("));

    let fill_css = gtk_css_rule(css, ".refinel-node-width-fill {");
    assert!(!fill_css.contains("min-width:"));
    let fixed_css = gtk_css_rule(css, ".refinel-node-fixed {");
    assert!(fixed_css.contains("min-width: 120px;"));
    assert!(fixed_css.contains("min-height: 80px;"));

    assert_gtk4_bundle_compiles_with_rustc("fill_expand", &bundle, &["home"]);
}

#[test]
fn text_field_on_submit_emits_gtk4_connect_activate_and_compiles() {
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
      (do (await (clipboard/copy (str id)))
          (set! draft "")))
    (view
      (vstack :id "root"
        (text-field :id "task_input" :placeholder "Add task" :bind draft
                    :on-submit (call submit-task))
        (for :id "row_list" [row rows] :key (. row id)
          (text-field :id "row_input" :bind draft
                      :on-submit (call copy-row (. row id))))))))
"##;

    let app = parse_app(source).expect("app parses");
    let bundle = compile_gtk4(&app).expect("compile_gtk4 succeeds");
    let home = &bundle.files["home.rs"];

    assert!(home.contains("entry_task_input.connect_activate(move |_| {"));
    assert!(home.contains("action_submit_task(&state, &sync_ui);"));
    assert!(home.contains("entry_row_input.connect_activate(move |_| {"));
    assert!(home.contains("action_copy_row(Rc::clone(&state), sync_ui, arg_0);"));

    assert_gtk4_bundle_compiles_with_rustc("text_field_on_submit", &bundle, &["home"]);
}

fn gtk_css_rule<'a>(css: &'a str, selector: &str) -> &'a str {
    let start = css
        .find(selector)
        .unwrap_or_else(|| panic!("missing CSS rule for {selector}"));
    let end = css[start..].find('}').expect("rule closing brace") + start;
    &css[start..=end]
}

fn gtk_css_value(rule: &str, property: &str) -> String {
    let needle = format!("{property}: ");
    let start = rule
        .find(&needle)
        .unwrap_or_else(|| panic!("missing declaration {property} in rule:\n{rule}"))
        + needle.len();
    let end = rule[start..].find(';').expect("declaration semicolon") + start;
    rule[start..end].to_string()
}

#[test]
fn compiles_preset_and_custom_keyframe_animations_to_gtk4_css() {
    let source = r##"(app GtkMotionApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (record Row
    (id :int)
    (label :string))
  (screen Home
    (state count :int 0)
    (state rows (list Row) [(Row :id 1 :label "Alpha")])
    (action bump []
      (set! count (+ count 1)))
    (view
      (vstack :id "root" :bg :color/bg
        (text :id "heading" :value "Hello" :color :color/text
              :animate :fade-in :duration 350 :delay 50 :easing :ease-out :loop :once)
        (button :id "cta" :label (str "Go " count) :on-tap (call bump)
                :animate :pulse :duration 1200 :loop :infinite)
        (text :id "notice" :value "Notice" :color :color/text
              :animate :slide-up :delay 40 :easing :spring)
        (box :id "custom_card"
             :animate :custom :duration 600 :delay 80 :easing "0.33 1 0.68 1" :loop :alternate
             :keyframes "0% opacity=0 y=18; 60% opacity=100 y=-4; 100% opacity=100 y=0"
          (text :id "card_title" :value "Card" :color :color/text))
        (text :id "shared_motion" :value "Echo" :color :color/text
              :animate :custom :duration 420 :easing "0.33 1 0.68 1"
              :keyframes "0% opacity=0 y=18; 60% opacity=100 y=-4; 100% opacity=100 y=0")
        (for :id "row_list" [row rows] :key (. row id)
          (button :id "row_btn" :label (. row label) :on-tap (call bump)
                  :animate :custom :duration 240 :easing "0.2 0.8 0.2 1" :loop :infinite
                  :keyframes "0% x=-12 opacity=40; 100% x=0 opacity=100"))))))
"##;
    let app = parse_app(source).expect("gtk motion app parses");
    let bundle = compile_gtk4(&app).expect("compile_gtk4 succeeds for custom animations");
    let css = &bundle.files["style.css"];

    // Preset keyframes come from core: opacity plus translate X/Y, not layout margins.
    assert!(css.contains(
        "@keyframes refinel-fade-in { 0% { opacity: 0; transform: translate(0px, 0px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));
    assert!(css.contains(
        "@keyframes refinel-slide-up { 0% { opacity: 0; transform: translate(0px, 18px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));
    assert!(css.contains(
        "@keyframes refinel-slide-down { 0% { opacity: 0; transform: translate(0px, -18px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));
    assert!(css.contains(
        "@keyframes refinel-pulse { 0% { opacity: 1; transform: translate(0px, 0px); } 50% { opacity: 0.55; transform: translate(0px, 0px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));
    assert!(css.contains(
        "@keyframes refinel-float { 0% { opacity: 1; transform: translate(0px, 0px); } 50% { opacity: 1; transform: translate(0px, -6px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));
    assert!(css.contains(
        "@keyframes refinel-bounce { 0% { opacity: 1; transform: translate(0px, 0px); } 50% { opacity: 0.88; transform: translate(0px, -10px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));
    assert!(css.contains(
        "@keyframes refinel-shake { 0% { opacity: 1; transform: translate(0px, 0px); } 25% { opacity: 1; transform: translate(-6px, 0px); } 75% { opacity: 1; transform: translate(6px, 0px); } 100% { opacity: 1; transform: translate(0px, 0px); } }"
    ));
    assert!(!css.contains("margin-top: 18px"));
    assert!(!css.contains("margin-left: -6px"));

    // Identical custom timelines share one @keyframes definition.
    assert_eq!(css.matches("@keyframes refinel-kf-").count(), 2);

    // Static per-node rules carry duration, delay, loop, fill and easing from core.
    let heading_rule = gtk_css_rule(css, ".refinel-node-heading {");
    assert_eq!(
        gtk_css_value(heading_rule, "animation-name"),
        "refinel-fade-in"
    );
    assert_eq!(gtk_css_value(heading_rule, "animation-duration"), "350ms");
    assert_eq!(gtk_css_value(heading_rule, "animation-delay"), "50ms");
    assert_eq!(
        gtk_css_value(heading_rule, "animation-timing-function"),
        "cubic-bezier(0.33, 1, 0.68, 1)"
    );
    assert_eq!(
        gtk_css_value(heading_rule, "animation-iteration-count"),
        "1"
    );
    assert_eq!(gtk_css_value(heading_rule, "animation-fill-mode"), "both");

    let cta_rule = gtk_css_rule(css, ".refinel-node-cta {");
    assert_eq!(gtk_css_value(cta_rule, "animation-name"), "refinel-pulse");
    assert_eq!(gtk_css_value(cta_rule, "animation-duration"), "1200ms");
    assert_eq!(gtk_css_value(cta_rule, "animation-delay"), "0ms");
    assert_eq!(
        gtk_css_value(cta_rule, "animation-timing-function"),
        "cubic-bezier(0.33, 1, 0.68, 1)"
    );
    assert_eq!(
        gtk_css_value(cta_rule, "animation-iteration-count"),
        "infinite"
    );
    assert_eq!(gtk_css_value(cta_rule, "animation-fill-mode"), "both");

    let notice_rule = gtk_css_rule(css, ".refinel-node-notice {");
    assert_eq!(
        gtk_css_value(notice_rule, "animation-name"),
        "refinel-slide-up"
    );
    assert_eq!(gtk_css_value(notice_rule, "animation-delay"), "40ms");
    assert_eq!(
        gtk_css_value(notice_rule, "animation-timing-function"),
        "cubic-bezier(0.34, 1.56, 0.64, 1)"
    );
    assert_eq!(gtk_css_value(notice_rule, "animation-fill-mode"), "both");

    let card_rule = gtk_css_rule(css, ".refinel-node-custom-card {");
    let custom_name = gtk_css_value(card_rule, "animation-name");
    assert!(
        custom_name.starts_with("refinel-kf-"),
        "unexpected custom keyframes name: {custom_name}"
    );
    assert_eq!(gtk_css_value(card_rule, "animation-duration"), "600ms");
    assert_eq!(gtk_css_value(card_rule, "animation-delay"), "80ms");
    assert_eq!(
        gtk_css_value(card_rule, "animation-timing-function"),
        "cubic-bezier(0.33, 1, 0.68, 1)"
    );
    assert_eq!(
        gtk_css_value(card_rule, "animation-iteration-count"),
        "infinite"
    );
    assert_eq!(gtk_css_value(card_rule, "animation-fill-mode"), "both");
    assert_eq!(gtk_css_value(card_rule, "animation-direction"), "alternate");
    assert!(css.contains(&format!(
        "@keyframes {custom_name} {{ 0% {{ opacity: 0; transform: translate(0px, 18px); }} 60% {{ opacity: 1; transform: translate(0px, -4px); }} 100% {{ opacity: 1; transform: translate(0px, 0px); }} }}"
    )));

    let shared_rule = gtk_css_rule(css, ".refinel-node-shared-motion {");
    assert_eq!(gtk_css_value(shared_rule, "animation-name"), custom_name);
    assert_eq!(gtk_css_value(shared_rule, "animation-duration"), "420ms");
    assert_eq!(gtk_css_value(shared_rule, "animation-iteration-count"), "1");
    assert_eq!(gtk_css_value(shared_rule, "animation-fill-mode"), "both");
    assert!(!shared_rule.contains("animation-direction"));

    // Loop body nodes are styled through their generated class rule as widgets are rebuilt.
    let row_rule = gtk_css_rule(css, ".refinel-node-row-btn {");
    let row_name = gtk_css_value(row_rule, "animation-name");
    assert!(row_name.starts_with("refinel-kf-"));
    assert_ne!(row_name, custom_name);
    assert_eq!(gtk_css_value(row_rule, "animation-duration"), "240ms");
    assert_eq!(gtk_css_value(row_rule, "animation-delay"), "0ms");
    assert_eq!(
        gtk_css_value(row_rule, "animation-timing-function"),
        "cubic-bezier(0.2, 0.8, 0.2, 1)"
    );
    assert_eq!(
        gtk_css_value(row_rule, "animation-iteration-count"),
        "infinite"
    );
    assert_eq!(gtk_css_value(row_rule, "animation-fill-mode"), "both");
    assert!(css.contains(&format!(
        "@keyframes {row_name} {{ 0% {{ opacity: 0.4; transform: translate(-12px, 0px); }} 100% {{ opacity: 1; transform: translate(0px, 0px); }} }}"
    )));

    assert_gtk4_bundle_compiles_with_rustc("animations", &bundle, &["home"]);
}

#[test]
fn named_styles_apply_to_gtk4_views() {
    let src = r##"(app StyleGtk
  (styles
    (style :subtitle :font "Georgia" :size 12 :weight :bold))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "s1" :value "A" :style :style/subtitle)
        (text :id "s2" :value "B" :style :style/subtitle :size 18)))))
"##;
    let app = parse_app(src).expect("parse");
    let bundle = compile_gtk4(&app).expect("compile");
    let css = &bundle.files["style.css"];
    assert!(css.contains(".refinel-node-s1"));
    assert!(css.contains("font-size: 12px"));
    assert!(css.contains("font-size: 18px"));
    assert!(css.contains("font-family: \"Georgia\", sans-serif"));
}

#[test]
fn compiles_borders_and_border_colors() {
    let app = parse_app(BORDER_RFL).expect("parse");
    let bundle = compile_gtk4(&app).expect("compile");
    let css = &bundle.files["style.css"];

    assert!(css.contains("@define-color refinel_default_border #0F172A;"));
    assert!(css.contains("@define-color refinel_default_border #F8FAFC;"));
    assert!(css.contains(".refinel-node-root {"));
    assert!(css.contains("border: 1px solid @refinel_color_stroke;"));
    assert!(css.contains(".refinel-node-card {"));
    assert!(css.contains("border: 2px solid @refinel_color_stroke;"));
    assert!(css.contains(".refinel-node-label {"));
    assert!(css.contains("border: 2px solid #FF0000;"));
    assert!(css.contains(".refinel-node-ok {"));
    assert!(css.contains("border: 1px solid @refinel_default_border;"));
    assert!(css.contains(".refinel-node-memo {"));
    let memo_rule = gtk_css_rule(css, ".refinel-node-memo");
    assert!(memo_rule.contains("border: 2px solid @refinel_default_border;"));
    assert!(css.contains(".refinel-node-row {"));
    assert!(css.contains("border: 2px solid @refinel_default_border;"));
    assert!(css.contains(".refinel-node-row-label {"));
    assert!(css.contains("border: 1px solid #00FF00;"));
}

#[test]
fn compiles_actions_that_replay_gtk4_animations() {
    let source = r##"(app AnimateActionGtk
  (screen Home
    (state count :int 0)
    (action bump []
      (do
        (set! count (+ count 1))
        (animate "card")))
    (view
      (vstack :id "root"
        (text :id "label" :value (str count))
        (box :id "card" :animate :pulse)
        (button :id "cta" :label (str "Go " count) :animate :fade-in
                :on-tap (call bump))))))
"##;
    let app = parse_app(source).expect("parse animate action app");
    let bundle = compile_gtk4(&app).expect("compile gtk4 animate action app");
    let home = &bundle.files["home.rs"];

    assert!(
        home.contains("type RefinelMotionTarget = (&'static str, gtk4::Widget, &'static str);")
    );
    assert!(home.contains("fn refinel_restart_animation(widget: &gtk4::Widget, css_class: &str)"));
    assert!(home.contains("fn refinel_flush_animations("));
    assert!(home.contains(
        "let motion_targets: Rc<RefCell<Vec<RefinelMotionTarget>>> = Rc::new(RefCell::new(Vec::new()));"
    ));
    assert!(home.contains(
        "let pending_animations: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));"
    ));
    assert!(home.contains(
        "fn action_bump(state: &Rc<RefCell<HomeState>>, sync_ui: &Rc<dyn Fn()>, animations: &Rc<RefCell<Vec<String>>>)"
    ));
    assert!(home.contains("animations.borrow_mut().push(String::from(\"card\"));"));
    assert!(home.contains("motion_targets.borrow_mut().push((\"card\","));
    assert!(home.contains("\"refinel-node-card\"));"));
    assert!(home.contains("motion_targets.borrow_mut().push((\"cta\","));
    assert!(home.contains("refinel_flush_animations(&motion_targets, &pending_animations);"));
    assert!(home.contains("action_bump(&state, &sync_ui, &animations);"));
    assert!(home.contains("gtk4::glib::idle_add_local_once"));

    assert_gtk4_bundle_compiles_with_rustc("animate_actions", &bundle, &["home"]);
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
fn compiles_shadow_strength_to_gtk_css() {
    let app = parse_app(SHADOW_RFL).unwrap();
    let bundle = compile_gtk4(&app).expect("compile gtk4 with shadow");
    let css = &bundle.files["style.css"];
    assert!(
        css.contains("box-shadow: 0 4px 12px rgba(0, 0, 0, 0.35);"),
        "gtk css missing shadow:\n{css}"
    );
    let flat_rule = css
        .split(".refinel-node-label {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .unwrap_or("");
    assert!(!flat_rule.contains("box-shadow"), "zero shadow must not emit box-shadow");
}

#[test]
fn compiles_declarative_animation_triggers_in_gtk4() {
    let source = r##"
(app GtkTriggerApp
  (screen Home
    (state memo :string "")
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/press_btn)
        (text :id "result" :value "Done" :animate :fade-in :animate-on :submit/memo_input)
        (button :id "press_btn" :label "Press")
        (text-field :id "memo_input" :placeholder "Memo" :bind memo)))))
"##;
    let app = parse_app(source).expect("parse gtk trigger app");
    let bundle = compile_gtk4(&app).expect("compile gtk trigger app");

    let css = &bundle.files["style.css"];
    let base_card = css
        .split(".refinel-node-card {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("card base rule");
    assert!(
        !base_card.contains("animation-name"),
        "triggered node base rule must not start animation:\n{css}"
    );
    let active_card = css
        .split(".refinel-node-card.refinel-animation-active {")
        .nth(1)
        .and_then(|rest| rest.split('}').next())
        .expect("card active animation rule");
    assert!(active_card.contains("animation-name: refinel-pulse;"), "active rule:\n{css}");

    let home = &bundle.files["home.rs"];
    assert!(home.contains("motion_targets.borrow_mut().push((\"card\","));
    assert!(home.contains("\"refinel-animation-active\"));"));
    assert!(home.contains(".connect_clicked(move |_| {"), "trigger-only button handler missing:\n{home}");
    assert!(home.contains("animations.borrow_mut().push(\"card\".to_string());"));
    assert!(home.contains(".connect_activate(move |_| {"), "trigger-only entry handler missing:\n{home}");
    assert!(home.contains("animations.borrow_mut().push(\"result\".to_string());"));

    assert_gtk4_bundle_compiles_with_rustc("declarative_animation_triggers", &bundle, &["home"]);
}

#[test]
fn compiles_dynamic_loop_declarative_animation_triggers_in_gtk4() {
    let source = r##"
(app GtkDynamicTriggerApp
  (record Item
    (id :int)
    (lbl :string))
  (screen Home
    (state items (list Item) [(Item :id 1 :lbl "Alpha") (Item :id 2 :lbl "Beta")])
    (view
      (vstack :id "root"
        (for :id "rows" [item items] :key (. item id)
          (hstack :id "row"
            (box :id "row_card" :animate :fade-in :animate-on :tap/press_row
              (text :id "row_label" :value (. item lbl)))
            (button :id "press_row" :label "Press")))))))
"##;
    let app = parse_app(source).expect("parse gtk dynamic trigger app");
    let bundle = compile_gtk4(&app).expect("compile gtk dynamic trigger app");
    let home = &bundle.files["home.rs"];
    assert!(home.contains("animations.borrow_mut().push(\"row_card\".to_string());"));
    assert!(home.contains("motion_targets.borrow_mut().push((\"row_card\","));
    assert!(home.contains("\"refinel-animation-active\"));"));
    assert_gtk4_bundle_compiles_with_rustc("dynamic_triggers", &bundle, &["home"]);
}

#[test]
fn compiles_component_states_on_same_button_in_gtk4() {
    let source = r##"
(app StateToggleGtk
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
    let app = parse_app(source).expect("parse gtk component state app");
    let bundle = compile_gtk4(&app).expect("compile gtk component state app");
    let css = &bundle.files["style.css"];
    assert!(css.contains(".refinel-node-toggle-btn--state-0"));
    assert!(css.contains(".refinel-node-toggle-btn--state-1"));
    assert_gtk4_bundle_compiles_with_rustc("component_states", &bundle, &["home"]);
}

#[test]
fn compile_gtk4_emits_css_percent_min_dimensions() {
    let source = r##"
(app PercentGtkApp
  (screen Home
    (view
      (vstack :id "root"
        (box :id "half" :width 50% :height 25%)))))
"##;
    let app = parse_app(source).expect("parse percent app");
    let bundle = compile_gtk4(&app).expect("compile_gtk4 succeeds");
    let css = &bundle.files["style.css"];
    let half = gtk_css_rule(css, ".refinel-node-half {");
    assert!(half.contains("min-width: 50%;"), "half css:\n{half}");
    assert!(half.contains("min-height: 25%;"), "half css:\n{half}");
    let home = &bundle.files["home.rs"];
    assert!(!home.contains("box_half.set_size_request(50"));
    assert!(home.contains("box_half.add_css_class(\"refinel-node-half\");"));
}
