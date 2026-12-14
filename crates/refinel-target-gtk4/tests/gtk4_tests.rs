use refinel_core::{CompileError, TargetCompiler, TargetId, parse_app};
use refinel_target_gtk4::{Gtk4Compiler, compile_gtk4};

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

    assert!(home.contains("fn build_lucide_icon("));
    assert!(home.contains("\"lucide-copy\""));
    assert!(home.contains("build_lucide_icon(\"copy\", 16)"));
    assert!(home.contains("build_lucide_icon(\"check\", 16)"));
    assert!(home.contains("gtk4::gdk::Texture::from_bytes"));
}
