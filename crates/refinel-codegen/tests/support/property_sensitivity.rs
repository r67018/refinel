use crate::{compose_typecheck, swiftc_typecheck_single_bundle};
use refinel_codegen::{compile_compose, compile_swiftui};
use refinel_core::ast::ViewKind;
use refinel_core::{TargetId, parse_app, schema, verify_app_for_target};
use std::collections::BTreeMap;

fn supports_state_blocks(kind: ViewKind) -> bool {
    !matches!(
        kind,
        ViewKind::If
            | ViewKind::For
            | ViewKind::Alert
            | ViewKind::Sheet
            | ViewKind::Dialog
            | ViewKind::Tab
            | ViewKind::Option
            | ViewKind::DisclosureHeader
    )
}

fn default_bind_state(kind: ViewKind) -> Option<&'static str> {
    match kind {
        ViewKind::Toggle
        | ViewKind::Checkbox
        | ViewKind::Disclosure
        | ViewKind::Alert
        | ViewKind::Sheet
        | ViewKind::Dialog => Some("flag_a"),
        ViewKind::Slider => Some("num_a"),
        ViewKind::Stepper => Some("int_a"),
        ViewKind::TextField
        | ViewKind::TextArea
        | ViewKind::PasswordField
        | ViewKind::Select
        | ViewKind::DatePicker
        | ViewKind::Segmented
        | ViewKind::Tabs
        | ViewKind::RadioGroup => Some("str_a"),
        _ => None,
    }
}

fn alt_bind_state(kind: ViewKind) -> Option<&'static str> {
    match kind {
        ViewKind::Toggle
        | ViewKind::Checkbox
        | ViewKind::Disclosure
        | ViewKind::Alert
        | ViewKind::Sheet
        | ViewKind::Dialog => Some("flag_b"),
        ViewKind::Slider => Some("num_b"),
        ViewKind::Stepper => Some("int_b"),
        ViewKind::TextField
        | ViewKind::TextArea
        | ViewKind::PasswordField
        | ViewKind::Select
        | ViewKind::DatePicker
        | ViewKind::Segmented
        | ViewKind::Tabs
        | ViewKind::RadioGroup => Some("str_b"),
        _ => None,
    }
}

fn prop_pair(kind: ViewKind, prop: &str) -> (&'static str, &'static str) {
    match prop {
        "a11y-hidden" => ("false", "true"),
        "a11y-label" => ("\"First label\"", "\"Second label\""),
        "a11y-role" => (":header", ":button"),
        "accent" => ("\"#2563EB\"", "\"#DC2626\""),
        "align" => match kind {
            ViewKind::Text
            | ViewKind::TextField
            | ViewKind::TextArea
            | ViewKind::PasswordField
            | ViewKind::Select => (":leading", ":trailing"),
            ViewKind::HStack | ViewKind::DisclosureHeader => (":top", ":bottom"),
            _ => (":leading", ":trailing"),
        },
        "alt" => ("\"First alt\"", "\"Second alt\""),
        "animate" => (":fade-in", ":pulse"),
        "animate-on" => (":tap/btn_a", ":tap/btn_b"),
        "aspect-ratio" => ("1.5", "0.75"),
        "backdrop-blur" => ("4", "16"),
        "bg" => ("\"#F1F5F9\"", "\"#DBEAFE\""),
        "bind" => (
            default_bind_state(kind).unwrap_or("str_a"),
            alt_bind_state(kind).unwrap_or("str_b"),
        ),
        "blur" => ("2", "8"),
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => ("1", "4"),
        "border-color" => ("\"#111827\"", "\"#EF4444\""),
        "border-style" => (":dashed", ":dotted"),
        "cancel-label" => ("\"No\"", "\"Abort\""),
        "clip" => ("false", "true"),
        "color" => ("\"#111827\"", "\"#2563EB\""),
        "column-gap" => ("4", "20"),
        "columns" => ("2", "3"),
        "confirm-label" => ("\"Yes\"", "\"Confirm\""),
        "delay" => ("50", "250"),
        "direction" => match kind {
            ViewKind::RadioGroup => (":vertical", ":horizontal"),
            _ => (":vertical", ":horizontal"),
        },
        "disabled" => ("false", "true"),
        "dismissible" => ("true", "false"),
        "duration" => ("150", "450"),
        "easing" => (":ease-in", ":linear"),
        "fit" => (":contain", ":cover"),
        "flex" => ("1", "2"),
        "font" => (":serif", ":mono"),
        "gap" => ("4", "16"),
        "height" => ("40", "88"),
        "icon" => (":icon/star", ":icon/home"),
        "ignores-safe-area" => (":all", ":top"),
        "ime-action" => (":done", ":search"),
        "italic" => ("false", "true"),
        "justify" => (":start", ":space-between"),
        "keyboard-type" => (":default", ":email"),
        "keyframes" => (
            "\"0% opacity=0 y=10; 100% opacity=100 y=0\"",
            "\"0% opacity=0 x=16; 100% opacity=100 x=0\"",
        ),
        "label" => ("\"Alpha\"", "\"Beta\""),
        "layout-direction" => (":ltr", ":rtl"),
        "letter-spacing" => ("0.5", "2.5"),
        "line-height" => ("18", "28"),
        "loop" => (":once", ":infinite"),
        "margin" | "margin-x" | "margin-y" | "margin-top" | "margin-right" | "margin-bottom"
        | "margin-left" => ("4", "16"),
        "max" => match kind {
            ViewKind::DatePicker => ("\"2026-06-30\"", "\"2026-12-31\""),
            _ => ("50", "120"),
        },
        "max-height" => ("120", "260"),
        "max-length" => ("8", "24"),
        "max-lines" => ("1", "3"),
        "max-width" => ("160", "320"),
        "message" => ("\"First message\"", "\"Second message\""),
        "min" => match kind {
            ViewKind::DatePicker => ("\"2025-01-01\"", "\"2025-06-01\""),
            _ => ("0", "10"),
        },
        "min-height" => ("30", "70"),
        "min-width" => ("60", "140"),
        "offset-x" => ("4", "16"),
        "offset-y" => ("4", "16"),
        "on-change" | "on-confirm" | "on-dismiss" | "on-double-tap" | "on-long-press"
        | "on-refresh" | "on-submit" | "on-tap" => ("(call act_a)", "(call act_b)"),
        "opacity" => ("0.9", "0.4"),
        "options" => ("[\"A\" \"B\"]", "[\"X\" \"Y\" \"Z\"]"),
        "orientation" => (":horizontal", ":vertical"),
        "padding" | "padding-x" | "padding-y" | "padding-top" | "padding-right"
        | "padding-bottom" | "padding-left" => ("4", "16"),
        "placeholder" => ("\"First hint\"", "\"Second hint\""),
        "position" => (":top", ":bottom"),
        "radius"
        | "radius-top"
        | "radius-bottom"
        | "radius-top-left"
        | "radius-top-right"
        | "radius-bottom-right"
        | "radius-bottom-left" => ("4", "16"),
        "rotate" => ("10", "45"),
        "row-gap" => ("4", "20"),
        "rows" => ("2", "5"),
        "scale" => ("0.8", "1.25"),
        "scroll" => (":vertical", ":horizontal"),
        "shadow" => ("1", "6"),
        "shadow-blur" => ("4", "12"),
        "shadow-color" => ("\"#000000\"", "\"#2563EB\""),
        "shadow-spread" => ("1", "5"),
        "shadow-x" => ("2", "8"),
        "shadow-y" => ("2", "10"),
        "size" => ("14", "24"),
        "src" => (
            "\"https://example.com/a.png\"",
            "\"https://example.com/b.png\"",
        ),
        "step" => match kind {
            ViewKind::Stepper => ("1", "2"),
            _ => ("0.5", "2"),
        },
        "strikethrough" => ("false", "true"),
        "style" => (":style_a", ":style_b"),
        "tabular-nums" => ("false", "true"),
        "text-transform" => (":uppercase", ":lowercase"),
        "thickness" => ("1", "4"),
        "title" => ("\"Title A\"", "\"Title B\""),
        "transition" => (":fade", ":scale"),
        "transition-duration" => ("150", "400"),
        "transition-easing" => (":ease-in", ":linear"),
        "underline" => ("false", "true"),
        "url" => ("\"https://example.com/a\"", "\"https://example.com/b\""),
        "value" => match kind {
            ViewKind::Progress => ("0.25", "0.75"),
            ViewKind::Option => ("\"opt_a\"", "\"opt_b\""),
            ViewKind::Tab => ("\"tab_a\"", "\"tab_b\""),
            _ => ("\"Hello A\"", "\"Hello B\""),
        },
        "visible" => ("true", "false"),
        "weight" => (":regular", ":bold"),
        "width" => ("80", "160"),
        "wrap" => match kind {
            ViewKind::Text => (":nowrap", ":ellipsis"),
            _ => ("false", "true"),
        },
        "z-index" => ("1", "5"),
        other => panic!("property_sensitivity: no test value pair defined for prop '{other}'"),
    }
}

fn companion_props_for(
    kind: ViewKind,
    prop: &str,
    in_state: bool,
) -> Vec<(&'static str, &'static str)> {
    let mut comps = Vec::new();
    match prop {
        "radius"
        | "radius-top"
        | "radius-bottom"
        | "radius-top-left"
        | "radius-top-right"
        | "radius-bottom-right"
        | "radius-bottom-left" => {
            if kind == ViewKind::Progress {
                comps.push(("border", "2"));
            } else {
                comps.push(("bg", "\"#F1F5F9\""));
            }
        }
        "border-color" | "border-style" => comps.push(("border", "2")),
        "shadow-color" | "shadow-x" | "shadow-y" | "shadow-spread" => {
            comps.push(("shadow-blur", "8"));
        }
        "animate-on" | "delay" | "loop" | "easing" => comps.push(("animate", ":fade-in")),
        "duration" => {
            if kind == ViewKind::If {
                comps.push(("transition", ":fade"));
            } else {
                comps.push(("animate", ":fade-in"));
            }
        }
        "keyframes" => comps.push(("animate", ":custom")),
        "transition-easing" => {
            comps.push(("transition-duration", "200"));
        }
        "on-refresh" => comps.push(("scroll", ":vertical")),
        _ => {}
    }
    if in_state && prop == "keyframes" {
        comps.push(("keyframes", "\"0% opacity=0; 100% opacity=100\""));
    }
    if in_state && matches!(prop, "transition-duration" | "transition-easing") {
        // Ensure there is an animatable property override in the state block so transition metadata is emitted.
        let anim_prop = if kind == ViewKind::Spacer {
            ("width", "24")
        } else {
            ("opacity", "0.5")
        };
        comps.push(anim_prop);
    }
    comps
}

fn required_base_props(kind: ViewKind) -> Vec<(&'static str, &'static str)> {
    match kind {
        ViewKind::Text => vec![("value", "\"Sample\"")],
        ViewKind::Span => vec![("value", "\"Span\"")],
        ViewKind::Button => vec![("label", "\"Run\"")],
        ViewKind::TextField => vec![("bind", "str_a")],
        ViewKind::TextArea => vec![("bind", "str_a")],
        ViewKind::PasswordField => vec![("bind", "str_a")],
        ViewKind::Image => vec![("src", "\"https://example.com/img.png\"")],
        ViewKind::Icon => vec![("icon", ":icon/star")],
        ViewKind::Toggle => vec![("bind", "flag_a"), ("label", "\"Switch\"")],
        ViewKind::Checkbox => vec![("bind", "flag_a"), ("label", "\"Check\"")],
        ViewKind::Slider => vec![("bind", "num_a"), ("min", "0"), ("max", "100")],
        ViewKind::Select => vec![("bind", "str_a"), ("options", "[\"A\" \"B\"]")],
        ViewKind::DatePicker => vec![("bind", "str_a")],
        ViewKind::Progress => vec![("value", "0.5"), ("max", "1.0")],
        ViewKind::Segmented => vec![("bind", "str_a"), ("options", "[\"A\" \"B\"]")],
        ViewKind::Stepper => vec![
            ("bind", "int_a"),
            ("min", "0"),
            ("max", "100"),
            ("step", "1"),
        ],
        ViewKind::Alert => vec![("bind", "flag_a"), ("title", "\"Alert\"")],
        ViewKind::Sheet => vec![("bind", "flag_a")],
        ViewKind::Dialog => vec![("bind", "flag_a")],
        ViewKind::Tabs => vec![("bind", "str_a")],
        ViewKind::Tab => vec![("value", "\"tab_x\""), ("label", "\"Tab X\"")],
        ViewKind::RadioGroup => vec![("bind", "str_a"), ("options", "[\"A\" \"B\"]")],
        ViewKind::Disclosure => vec![("bind", "flag_a"), ("label", "\"More\"")],
        ViewKind::Option => vec![("value", "\"opt_x\""), ("label", "\"Opt X\"")],
        ViewKind::Link => vec![("url", "\"https://example.com\""), ("label", "\"Open\"")],
        _ => Vec::new(),
    }
}

fn default_children_for(kind: ViewKind, _testing_prop: &str) -> &'static str {
    match kind {
        ViewKind::Grid => {
            "(text :id \"g1\" :value \"1\") (text :id \"g2\" :value \"2\") (text :id \"g3\" :value \"3\") (text :id \"g4\" :value \"4\")"
        }
        ViewKind::VStack | ViewKind::HStack | ViewKind::Box | ViewKind::ZStack => {
            "(text :id \"c1\" :value \"Child 1\") (text :id \"c2\" :value \"Child 2\")"
        }
        ViewKind::Sheet | ViewKind::Dialog | ViewKind::Tab | ViewKind::DisclosureHeader => {
            "(text :id \"inner_txt\" :value \"Inner\")"
        }
        ViewKind::Disclosure => "(text :id \"disc_body\" :value \"Body\")",
        ViewKind::Tabs => {
            "(tab :id \"t1\" :value \"A\" :label \"Tab A\" (text :id \"ta\" :value \"Body A\")) (tab :id \"t2\" :value \"B\" :label \"Tab B\" (text :id \"tb\" :value \"Body B\"))"
        }
        ViewKind::If => "(text :id \"if_t\" :value \"Yes\") (text :id \"if_f\" :value \"No\")",
        ViewKind::For => "(text :id \"for_item\" :value item)",
        _ => "",
    }
}

fn render_props(props: &BTreeMap<&str, &str>) -> String {
    let mut out = String::new();
    for (k, v) in props {
        out.push(' ');
        out.push(':');
        out.push_str(k);
        out.push(' ');
        out.push_str(v);
    }
    out
}

fn build_rfl<'a>(
    kind: ViewKind,
    prop: &'a str,
    val: &'static str,
    in_state: bool,
    omnibus_props: Option<BTreeMap<&'a str, &'static str>>,
    omnibus_state_block: Option<&'static str>,
) -> String {
    let is_root = prop == "ignores-safe-area";
    let mut base: BTreeMap<&'a str, &'static str> = BTreeMap::new();
    for (k, v) in required_base_props(kind) {
        base.insert(k, v);
    }
    if let Some(extra) = omnibus_props {
        for (k, v) in extra {
            base.insert(k, v);
        }
    } else {
        for (k, v) in companion_props_for(kind, prop, in_state) {
            if in_state
                && matches!(prop, "transition-duration" | "transition-easing")
                && matches!(k, "opacity" | "width")
            {
                continue;
            }
            base.insert(k, v);
        }
        if !in_state && !prop.is_empty() {
            base.insert(prop, val);
        }
    }

    // Avoid invalid prop combinations when testing specific props on widgets.
    if prop == "options" {
        base.remove("option_children");
    }
    if prop == "max-lines" {
        base.remove("wrap");
    }
    if kind == ViewKind::DatePicker && prop == "min" {
        base.insert("max", "\"2026-12-31\"");
    }
    if kind == ViewKind::DatePicker && prop == "max" {
        base.insert("min", "\"2025-01-01\"");
    }
    if kind == ViewKind::Alert && prop == "on-dismiss" {
        base.insert("cancel-label", "\"Cancel\"");
    }
    if kind == ViewKind::Text && prop == "value" {
        base.remove("icon");
    }
    if kind == ViewKind::Select && prop == "bind" {
        base.insert("options", "[\"A\" \"B\"]");
    }
    if kind == ViewKind::Segmented && prop == "options" {
        base.insert("bind", "str_a");
    }
    if kind == ViewKind::Button && prop == "label" && val == "\"\"" {
        base.insert("icon", ":icon/star");
    }
    if kind == ViewKind::Text && prop == "text-transform" {
        base.insert("value", "\"Hello World\"");
    }
    if kind == ViewKind::Button && prop == "text-transform" {
        base.insert("label", "\"Hello World\"");
    }
    if kind == ViewKind::Link && prop == "text-transform" {
        base.insert("label", "\"Hello World\"");
    }
    if kind == ViewKind::Span && prop == "text-transform" {
        base.insert("value", "\"Hello World\"");
    }
    if kind == ViewKind::Disclosure && prop == "label" {
        // Keep base label cleanly replaced.
    }
    // `min`/`max` companions for slider and stepper so bounds stay valid.
    if matches!(kind, ViewKind::Slider | ViewKind::Stepper) {
        if prop == "min" {
            base.insert("max", "100");
        } else if prop == "max" {
            base.insert("min", "0");
        }
    }
    if kind == ViewKind::VStack && prop == "direction" {
        // Keep valid vertical/horizontal stack direction.
    }
    if kind == ViewKind::Text && prop == "align" {
        base.insert("width", "200");
    }

    let state_block = if let Some(block) = omnibus_state_block {
        block.to_string()
    } else if in_state {
        let mut st_props: BTreeMap<&'a str, &'static str> = BTreeMap::new();
        st_props.insert(prop, val);
        for (k, v) in companion_props_for(kind, prop, true) {
            if matches!(prop, "transition-duration" | "transition-easing")
                && matches!(k, "opacity" | "width")
            {
                st_props.insert(k, v);
            }
        }
        format!(" (when :hover (hovered? \"t\"){})", render_props(&st_props))
    } else if prop == "transition-duration" || prop == "transition-easing" {
        if kind == ViewKind::Spacer {
            " (when :hover (hovered? \"t\") :width 24)".to_string()
        } else {
            " (when :hover (hovered? \"t\") :opacity 0.5)".to_string()
        }
    } else {
        String::new()
    };

    let props_str = render_props(&base);
    let children_str = default_children_for(kind, prop);

    let target_expr = match kind {
        ViewKind::If => format!("(if :id \"t\"{props_str} flag_a {children_str})"),
        ViewKind::For => format!("(for :id \"t\" [item list_items] :key item {children_str})"),
        ViewKind::Span => {
            format!("(text :id \"host\" :value \"Pre \" (span :id \"t\"{props_str}{state_block}))")
        }
        ViewKind::Option => format!(
            "(segmented :id \"host\" :bind str_a (option :id \"t\"{props_str}) (option :id \"other\" :value \"other\" :label \"Other\"))"
        ),
        ViewKind::Tab => format!(
            "(tabs :id \"host\" :bind str_a (tab :id \"t\"{props_str} {children_str}) (tab :id \"other\" :value \"other\" :label \"Other\" (text :id \"ot\" :value \"Other\")))"
        ),
        ViewKind::DisclosureHeader => format!(
            "(disclosure :id \"host\" :bind flag_a (disclosure-header :id \"t\"{props_str} {children_str}) (text :id \"db\" :value \"Body\"))"
        ),
        ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog => {
            format!("({} :id \"t\"{props_str} {children_str})", kind.as_str())
        }
        _ => format!(
            "({} :id \"t\"{props_str}{state_block} {children_str})",
            kind.as_str()
        ),
    };

    let root_view = if is_root && !matches!(kind, ViewKind::If | ViewKind::For) {
        target_expr
    } else if prop == "flex" {
        format!("(hstack :id \"root\" {target_expr} (text :id \"sib\" :value \"Sib\"))")
    } else if prop == "animate-on" {
        format!(
            "(vstack :id \"root\" (button :id \"btn_a\" :label \"A\" :on-tap (call act_a)) (button :id \"btn_b\" :label \"B\" :on-tap (call act_b)) {target_expr})"
        )
    } else {
        format!("(vstack :id \"root\" {target_expr})")
    };

    let (style_a_decl, style_b_decl) = if kind == ViewKind::Spacer {
        ("(style :style_a :width 40)", "(style :style_b :width 80)")
    } else {
        (
            "(style :style_a :opacity 0.8)",
            "(style :style_b :opacity 0.4)",
        )
    };

    format!(
        r##"(app SensApp
  (styles
    {style_a_decl}
    {style_b_decl})
  (screen Home
    (state flag_a :bool false)
    (state flag_b :bool true)
    (state str_a :string "A")
    (state str_b :string "B")
    (state num_a :float 10.0)
    (state num_b :float 20.0)
    (state int_a :int 10)
    (state int_b :int 20)
    (state list_items (list :string) ["one" "two"])
    (action act_a [] (set! int_a 1))
    (action act_b [] (set! int_a 2))
    (view
      {root_view})))"##
    )
}

fn compile_and_verify(
    label: &str,
    rfl: &str,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let app = parse_app(rfl).unwrap_or_else(|e| panic!("{label}: parse failed: {e}\nRFL:\n{rfl}"));
    for target in [None, Some(TargetId::SwiftUi), Some(TargetId::Compose)] {
        let report = verify_app_for_target(rfl, &app, target);
        assert!(
            report.valid,
            "{label}: verify failed for {target:?}: {:?}\nRFL:\n{rfl}",
            report.diagnostics
        );
    }
    let swift = compile_swiftui(&app)
        .unwrap_or_else(|e| panic!("{label}: compile_swiftui failed: {e}\nRFL:\n{rfl}"));
    let compose = compile_compose(&app)
        .unwrap_or_else(|e| panic!("{label}: compile_compose failed: {e}\nRFL:\n{rfl}"));
    (swift.files, compose.files)
}

fn build_omnibus_rfl(kind: ViewKind) -> String {
    let allowed = schema::allowed_props_for_view(kind);
    let mut props: BTreeMap<&'static str, &'static str> = BTreeMap::new();
    for (k, v) in required_base_props(kind) {
        props.insert(k, v);
    }
    for &prop in allowed {
        if props.contains_key(prop) {
            continue;
        }
        // Skip mutually exclusive / redundant longhand overrides so omnibus stays realistic & valid.
        if matches!(
            prop,
            "options"
                | "padding-x"
                | "padding-y"
                | "padding-top"
                | "padding-right"
                | "padding-bottom"
                | "padding-left"
                | "margin-x"
                | "margin-y"
                | "margin-top"
                | "margin-right"
                | "margin-bottom"
                | "margin-left"
                | "border-top"
                | "border-right"
                | "border-bottom"
                | "border-left"
                | "radius-top"
                | "radius-bottom"
                | "radius-top-left"
                | "radius-top-right"
                | "radius-bottom-right"
                | "radius-bottom-left"
                | "shadow"
                | "keyframes"
                | "ignores-safe-area"
                | "flex"
                | "style"
                | "wrap"
                | "visible"
                | "direction"
                | "animate-on"
                | "aspect-ratio"
                | "min-width"
                | "max-width"
                | "min-height"
                | "max-height"
                | "on-refresh"
        ) {
            continue;
        }
        if kind == ViewKind::If && prop == "duration" {
            props.insert("transition", ":fade");
            props.insert("duration", "250");
            continue;
        }
        if prop == "border-color" || prop == "border-style" {
            props.insert("border", "2");
        }
        if prop == "shadow-color"
            || prop == "shadow-x"
            || prop == "shadow-y"
            || prop == "shadow-spread"
        {
            props.insert("shadow-blur", "8");
        }
        if matches!(prop, "delay" | "loop" | "easing")
            || (prop == "duration" && kind != ViewKind::If)
        {
            props.insert("animate", ":fade-in");
        }
        let (v, _) = prop_pair(kind, prop);
        props.insert(prop, v);
    }
    if kind == ViewKind::Text {
        props.remove("icon");
    }
    if kind == ViewKind::DatePicker {
        props.insert("min", "\"2025-01-01\"");
        props.insert("max", "\"2026-12-31\"");
    }
    if kind == ViewKind::Alert {
        props.insert("cancel-label", "\"Cancel\"");
    }
    if matches!(kind, ViewKind::Slider | ViewKind::Stepper) {
        props.insert("min", "0");
        props.insert("max", "100");
    }
    if kind == ViewKind::Link {
        props.remove("icon");
    }
    if kind == ViewKind::Button {
        props.remove("icon");
    }
    let in_state = supports_state_blocks(kind);
    let omnibus_state_block = if in_state {
        if kind == ViewKind::Spacer {
            Some(
                " (when :hover (hovered? \"t\") :width 24 :transition-duration 200 :transition-easing :ease-in)",
            )
        } else {
            Some(
                " (when :hover (hovered? \"t\") :opacity 0.5 :transition-duration 200 :transition-easing :ease-in)",
            )
        }
    } else {
        None
    };
    build_rfl(kind, "", "", false, Some(props), omnibus_state_block)
}

pub fn verify_kind_property_sensitivity(kind: ViewKind) {
    let allowed = schema::allowed_props_for_view(kind);
    let kind_name = kind.as_str();
    let mut failures = Vec::new();

    for &prop in allowed {
        let (val_a, val_b) = prop_pair(kind, prop);
        let rfl_a = build_rfl(kind, prop, val_a, false, None, None);
        let rfl_b = build_rfl(kind, prop, val_b, false, None, None);
        let label = format!("sensitivity/{kind_name}/base/{prop}");
        let (swift_a, compose_a) = compile_and_verify(&format!("{label}#a"), &rfl_a);
        let (swift_b, compose_b) = compile_and_verify(&format!("{label}#b"), &rfl_b);
        if swift_a == swift_b {
            failures.push(format!(
                "{label}: SwiftUI output identical for {val_a} vs {val_b}"
            ));
        }
        if compose_a == compose_b {
            failures.push(format!(
                "{label}: Compose output identical for {val_a} vs {val_b}"
            ));
        }

        if supports_state_blocks(kind) && prop != "bind" {
            let srfl_a = build_rfl(kind, prop, val_a, true, None, None);
            let srfl_b = build_rfl(kind, prop, val_b, true, None, None);
            let slabel = format!("sensitivity/{kind_name}/state/{prop}");
            let (sswift_a, scompose_a) = compile_and_verify(&format!("{slabel}#a"), &srfl_a);
            let (sswift_b, scompose_b) = compile_and_verify(&format!("{slabel}#b"), &srfl_b);
            if sswift_a == sswift_b {
                failures.push(format!(
                    "{slabel}: SwiftUI output identical for (when :hover :{prop} {val_a} vs {val_b})"
                ));
            }
            if scompose_a == scompose_b {
                failures.push(format!(
                    "{slabel}: Compose output identical for (when :hover :{prop} {val_a} vs {val_b})"
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "property sensitivity failures for ViewKind::{kind:?} ({} failure(s)):\n{}",
        failures.len(),
        failures.join("\n")
    );

    let omnibus_rfl = build_omnibus_rfl(kind);
    let omnibus_label = format!("omnibus/{kind_name}");
    let (swift_files, compose_files) = compile_and_verify(&omnibus_label, &omnibus_rfl);
    swiftc_typecheck_single_bundle(&omnibus_label, &swift_files);
    compose_typecheck::compose_typecheck_bundle(&compose_files, &omnibus_label);
}
