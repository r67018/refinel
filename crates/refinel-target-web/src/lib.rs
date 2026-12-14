use refinel_core::ast::{
    ActionDecl, App, BinaryOp, Expr, LiteralValue, PropValue, Screen, Stmt, TokenCategory, UnaryOp,
    ValueType, ViewKind, ViewNode,
};
use refinel_core::sexpr::format_number;
use refinel_core::{
    CompileError, CompiledBundle, TargetCompiler, TargetId, capability_supported_on,
    verify_app_for_target,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

pub struct WebCompiler;

impl TargetCompiler for WebCompiler {
    fn target(&self) -> TargetId {
        TargetId::Web
    }

    fn compile(&self, app: &App) -> Result<CompiledBundle, CompileError> {
        compile_web(app)
    }
}

pub fn compile_web(app: &App) -> Result<CompiledBundle, CompileError> {
    let report = verify_app_for_target("", app, Some(TargetId::Web));
    if !report.valid {
        return Err(CompileError::VerificationFailed(report));
    }

    if app.screens.is_empty() {
        return Err(CompileError::Internal(
            "app must contain at least one screen".to_string(),
        ));
    }

    let mut seen_caps = HashSet::new();
    let mut permissions = Vec::new();
    for cap in &app.capabilities {
        if !capability_supported_on(&cap.name, TargetId::Web) {
            return Err(CompileError::Internal(format!(
                "capability '{}' is not supported on target 'web'",
                cap.name
            )));
        }
        if seen_caps.insert(cap.name.as_str()) {
            permissions.push(cap.name.clone());
        }
    }

    let mut files = BTreeMap::new();
    files.insert("index.html".to_string(), emit_html(app)?);
    files.insert("styles.css".to_string(), emit_css(app)?);
    files.insert("app.js".to_string(), emit_js(app, &permissions)?);

    Ok(CompiledBundle {
        target: TargetId::Web.as_str().to_string(),
        files,
        permissions,
    })
}

// ---------------------------------------------------------------------------
// 1. HTML Emission (index.html)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum ConstVal {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
}

impl ConstVal {
    fn to_display_string(&self) -> String {
        match self {
            ConstVal::Int(i) => i.to_string(),
            ConstVal::Float(f) => format_number(*f),
            ConstVal::Bool(b) => b.to_string(),
            ConstVal::Str(s) => s.clone(),
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            ConstVal::Int(i) => Some(*i as f64),
            ConstVal::Float(f) => Some(*f),
            _ => None,
        }
    }
}

fn eval_const_expr(expr: &Expr, env: &HashMap<&str, ConstVal>) -> Option<ConstVal> {
    match expr {
        Expr::Int(i, _) => Some(ConstVal::Int(*i)),
        Expr::Float(f, _) => Some(ConstVal::Float(*f)),
        Expr::Bool(b, _) => Some(ConstVal::Bool(*b)),
        Expr::Str(s, _) => Some(ConstVal::Str(s.clone())),
        Expr::Var(name, _) => env.get(name.as_str()).cloned(),
        Expr::Unary { op, expr, .. } => {
            let v = eval_const_expr(expr, env)?;
            match (op, v) {
                (UnaryOp::Not, ConstVal::Bool(b)) => Some(ConstVal::Bool(!b)),
                (UnaryOp::Neg, ConstVal::Int(i)) => Some(ConstVal::Int(-i)),
                (UnaryOp::Neg, ConstVal::Float(f)) => Some(ConstVal::Float(-f)),
                _ => None,
            }
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let l = eval_const_expr(left, env)?;
            let r = eval_const_expr(right, env)?;
            match op {
                BinaryOp::Add => match (l, r) {
                    (ConstVal::Int(a), ConstVal::Int(b)) => Some(ConstVal::Int(a + b)),
                    (a, b) => Some(ConstVal::Float(a.as_f64()? + b.as_f64()?)),
                },
                BinaryOp::Sub => match (l, r) {
                    (ConstVal::Int(a), ConstVal::Int(b)) => Some(ConstVal::Int(a - b)),
                    (a, b) => Some(ConstVal::Float(a.as_f64()? - b.as_f64()?)),
                },
                BinaryOp::Mul => match (l, r) {
                    (ConstVal::Int(a), ConstVal::Int(b)) => Some(ConstVal::Int(a * b)),
                    (a, b) => Some(ConstVal::Float(a.as_f64()? * b.as_f64()?)),
                },
                BinaryOp::Div => match (l, r) {
                    (ConstVal::Int(a), ConstVal::Int(b)) if b != 0 => Some(ConstVal::Int(a / b)),
                    (a, b) => {
                        let bv = b.as_f64()?;
                        if bv == 0.0 {
                            None
                        } else {
                            Some(ConstVal::Float(a.as_f64()? / bv))
                        }
                    }
                },
                BinaryOp::Eq => match (l, r) {
                    (ConstVal::Int(a), ConstVal::Int(b)) => Some(ConstVal::Bool(a == b)),
                    (ConstVal::Bool(a), ConstVal::Bool(b)) => Some(ConstVal::Bool(a == b)),
                    (ConstVal::Str(a), ConstVal::Str(b)) => Some(ConstVal::Bool(a == b)),
                    (a, b) => Some(ConstVal::Bool(a.as_f64()? == b.as_f64()?)),
                },
                BinaryOp::Neq => match (l, r) {
                    (ConstVal::Int(a), ConstVal::Int(b)) => Some(ConstVal::Bool(a != b)),
                    (ConstVal::Bool(a), ConstVal::Bool(b)) => Some(ConstVal::Bool(a != b)),
                    (ConstVal::Str(a), ConstVal::Str(b)) => Some(ConstVal::Bool(a != b)),
                    (a, b) => Some(ConstVal::Bool(a.as_f64()? != b.as_f64()?)),
                },
                BinaryOp::Lt => Some(ConstVal::Bool(l.as_f64()? < r.as_f64()?)),
                BinaryOp::Lte => Some(ConstVal::Bool(l.as_f64()? <= r.as_f64()?)),
                BinaryOp::Gt => Some(ConstVal::Bool(l.as_f64()? > r.as_f64()?)),
                BinaryOp::Gte => Some(ConstVal::Bool(l.as_f64()? >= r.as_f64()?)),
                BinaryOp::And => match (l, r) {
                    (ConstVal::Bool(a), ConstVal::Bool(b)) => Some(ConstVal::Bool(a && b)),
                    _ => None,
                },
                BinaryOp::Or => match (l, r) {
                    (ConstVal::Bool(a), ConstVal::Bool(b)) => Some(ConstVal::Bool(a || b)),
                    _ => None,
                },
            }
        }
        Expr::StrConcat { args, .. } => {
            let mut buf = String::new();
            for arg in args {
                let v = eval_const_expr(arg, env)?;
                buf.push_str(&v.to_display_string());
            }
            Some(ConstVal::Str(buf))
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => match eval_const_expr(cond, env)? {
            ConstVal::Bool(true) => eval_const_expr(then_expr, env),
            ConstVal::Bool(false) => eval_const_expr(else_expr, env),
            _ => None,
        },
        Expr::CallCapability { .. } | Expr::CallUnknown { .. } => None,
    }
}

fn compute_initial_state(screen: &Screen) -> HashMap<&str, ConstVal> {
    let empty = HashMap::new();
    let mut init = HashMap::new();
    for st in &screen.states {
        if let Some(v) = eval_const_expr(&st.init, &empty) {
            init.insert(st.name.as_str(), v);
        }
    }
    init
}

fn emit_html(app: &App) -> Result<String, CompileError> {
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n");
    out.push_str("<html lang=\"en\">\n");
    out.push_str("<head>\n");
    out.push_str("  <meta charset=\"utf-8\">\n");
    out.push_str("  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    let _ = writeln!(out, "  <title>{}</title>", html_escape(&app.name));
    out.push_str("  <link rel=\"stylesheet\" href=\"./styles.css\">\n");
    out.push_str("</head>\n");
    out.push_str("<body>\n");
    let _ = writeln!(
        out,
        "  <main id=\"refinel-app\" data-refinel-app=\"{}\">",
        html_escape(&app.name)
    );

    for (idx, screen) in app.screens.iter().enumerate() {
        let hidden_attr = if idx == 0 { "" } else { " hidden" };
        let _ = writeln!(
            out,
            "    <section class=\"refinel-screen\" data-refinel-screen=\"{}\"{hidden_attr}>",
            html_escape(&screen.name)
        );
        let init_env = compute_initial_state(screen);
        emit_html_node(&mut out, &screen.view, &init_env, 3, true)?;
        out.push_str("    </section>\n");
    }

    out.push_str("  </main>\n");
    out.push_str("  <script type=\"module\" src=\"./app.js\"></script>\n");
    out.push_str("</body>\n");
    out.push_str("</html>\n");
    Ok(out)
}

fn emit_html_node(
    out: &mut String,
    node: &ViewNode,
    init_env: &HashMap<&str, ConstVal>,
    indent: usize,
    is_root: bool,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(indent);
    let node_id = html_escape(node.id.as_deref().unwrap_or(""));
    let root_cls = if is_root { " refinel-root" } else { "" };

    match node.kind {
        ViewKind::VStack => {
            let _ = writeln!(
                out,
                "{pad}<div class=\"refinel-vstack{root_cls}\" data-refinel-id=\"{node_id}\">"
            );
            for child in &node.children {
                emit_html_node(out, child, init_env, indent + 1, false)?;
            }
            let _ = writeln!(out, "{pad}</div>");
        }
        ViewKind::HStack => {
            let _ = writeln!(
                out,
                "{pad}<div class=\"refinel-hstack{root_cls}\" data-refinel-id=\"{node_id}\">"
            );
            for child in &node.children {
                emit_html_node(out, child, init_env, indent + 1, false)?;
            }
            let _ = writeln!(out, "{pad}</div>");
        }
        ViewKind::Box => {
            if node.children.is_empty() {
                let _ = writeln!(
                    out,
                    "{pad}<div class=\"refinel-box{root_cls}\" data-refinel-id=\"{node_id}\"></div>"
                );
            } else {
                let _ = writeln!(
                    out,
                    "{pad}<div class=\"refinel-box{root_cls}\" data-refinel-id=\"{node_id}\">"
                );
                for child in &node.children {
                    emit_html_node(out, child, init_env, indent + 1, false)?;
                }
                let _ = writeln!(out, "{pad}</div>");
            }
        }
        ViewKind::Text => {
            let initial_text = node
                .prop("value")
                .map(|p| eval_string_prop(&p.value, init_env))
                .unwrap_or_default();
            if let Some(icon_name) = prop_icon(node) {
                let svg = lucide_inline_svg(icon_name);
                let _ = writeln!(
                    out,
                    "{pad}<span class=\"refinel-text refinel-has-icon{root_cls}\" data-refinel-id=\"{node_id}\">{svg}<span class=\"refinel-label\">{}</span></span>",
                    html_escape(&initial_text)
                );
            } else {
                let _ = writeln!(
                    out,
                    "{pad}<span class=\"refinel-text{root_cls}\" data-refinel-id=\"{node_id}\">{}</span>",
                    html_escape(&initial_text)
                );
            }
        }
        ViewKind::Button => {
            let initial_label = node
                .prop("label")
                .map(|p| eval_string_prop(&p.value, init_env))
                .unwrap_or_default();
            if let Some(icon_name) = prop_icon(node) {
                let svg = lucide_inline_svg(icon_name);
                let _ = writeln!(
                    out,
                    "{pad}<button class=\"refinel-button refinel-has-icon{root_cls}\" type=\"button\" data-refinel-id=\"{node_id}\">{svg}<span class=\"refinel-label\">{}</span></button>",
                    html_escape(&initial_label)
                );
            } else {
                let _ = writeln!(
                    out,
                    "{pad}<button class=\"refinel-button{root_cls}\" type=\"button\" data-refinel-id=\"{node_id}\">{}</button>",
                    html_escape(&initial_label)
                );
            }
        }
        ViewKind::TextField => {
            let placeholder = node
                .prop("placeholder")
                .map(|p| eval_string_prop(&p.value, init_env))
                .unwrap_or_default();
            let initial_value = node
                .prop("bind")
                .and_then(|p| match &p.value {
                    PropValue::StateBind { name } => init_env.get(name.as_str()),
                    _ => None,
                })
                .map(ConstVal::to_display_string)
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "{pad}<input class=\"refinel-text-field{root_cls}\" type=\"text\" data-refinel-id=\"{node_id}\" placeholder=\"{}\" value=\"{}\">",
                html_escape(&placeholder),
                html_escape(&initial_value)
            );
        }
        ViewKind::If => {
            let cond_val = node
                .condition
                .as_ref()
                .and_then(|c| eval_const_expr(c, init_env))
                .and_then(|v| match v {
                    ConstVal::Bool(b) => Some(b),
                    _ => None,
                })
                .unwrap_or(false);
            let then_hidden = if cond_val { "" } else { " hidden" };
            let else_hidden = if cond_val { " hidden" } else { "" };

            let _ = writeln!(
                out,
                "{pad}<div class=\"refinel-if\" data-refinel-id=\"{node_id}\">"
            );
            let _ = writeln!(
                out,
                "{pad}  <div class=\"refinel-branch\" data-refinel-branch=\"then\"{then_hidden}>"
            );
            emit_html_node(out, &node.children[0], init_env, indent + 2, is_root)?;
            let _ = writeln!(out, "{pad}  </div>");
            let _ = writeln!(
                out,
                "{pad}  <div class=\"refinel-branch\" data-refinel-branch=\"else\"{else_hidden}>"
            );
            emit_html_node(out, &node.children[1], init_env, indent + 2, is_root)?;
            let _ = writeln!(out, "{pad}  </div>");
            let _ = writeln!(out, "{pad}</div>");
        }
    }

    Ok(())
}

fn eval_string_prop(val: &PropValue, init_env: &HashMap<&str, ConstVal>) -> String {
    match val {
        PropValue::Literal(LiteralValue::Str(s)) => s.clone(),
        PropValue::Expr { expr, .. } => eval_const_expr(expr, init_env)
            .map(|v| v.to_display_string())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------
// 2. CSS Emission (styles.css)
// ---------------------------------------------------------------------------

fn emit_css(app: &App) -> Result<String, CompileError> {
    let mut out = String::new();

    // Complete browser chrome reset
    out.push_str("*, *::before, *::after {\n");
    out.push_str("  box-sizing: border-box;\n");
    out.push_str("}\n\n");

    out.push_str("html, body {\n");
    out.push_str("  margin: 0;\n");
    out.push_str("  padding: 0;\n");
    out.push_str("  width: 100%;\n");
    out.push_str("  min-height: 100vh;\n");
    out.push_str("  font-family: system-ui, -apple-system, BlinkMacSystemFont, \"Segoe UI\", Roboto, sans-serif;\n");
    out.push_str("  -webkit-font-smoothing: antialiased;\n");
    out.push_str("}\n\n");

    out.push_str("button, input {\n");
    out.push_str("  appearance: none;\n");
    out.push_str("  -webkit-appearance: none;\n");
    out.push_str("  border: none;\n");
    out.push_str("  outline: none;\n");
    out.push_str("  background: transparent;\n");
    out.push_str("  margin: 0;\n");
    out.push_str("  padding: 0;\n");
    out.push_str("  font: inherit;\n");
    out.push_str("  color: inherit;\n");
    out.push_str("  box-sizing: border-box;\n");
    out.push_str("}\n\n");

    out.push_str("button {\n");
    out.push_str("  cursor: pointer;\n");
    out.push_str("}\n\n");

    // Tokens: :root (light)
    out.push_str(":root {\n");
    out.push_str("  --refinel-default-text: #0F172A;\n");
    for color in &app.tokens.colors {
        let _ = writeln!(
            out,
            "  --refinel-color-{}: {};",
            css_token_slug(&color.name),
            color.light
        );
    }
    for space in &app.tokens.spaces {
        let _ = writeln!(
            out,
            "  --refinel-space-{}: {}px;",
            css_token_slug(&space.name),
            format_number(space.value)
        );
    }
    for radius in &app.tokens.radii {
        let _ = writeln!(
            out,
            "  --refinel-radius-{}: {}px;",
            css_token_slug(&radius.name),
            format_number(radius.value)
        );
    }
    out.push_str("}\n\n");

    // Tokens: dark mode media query
    out.push_str("@media (prefers-color-scheme: dark) {\n");
    out.push_str("  :root {\n");
    out.push_str("    --refinel-default-text: #F8FAFC;\n");
    for color in &app.tokens.colors {
        let _ = writeln!(
            out,
            "    --refinel-color-{}: {};",
            css_token_slug(&color.name),
            color.dark
        );
    }
    out.push_str("  }\n");
    out.push_str("}\n\n");

    // Explicit layout primitives
    out.push_str(".refinel-screen {\n");
    out.push_str("  min-height: 100vh;\n");
    out.push_str("  width: 100%;\n");
    out.push_str("  display: flex;\n");
    out.push_str("  flex-direction: column;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-screen[hidden] {\n");
    out.push_str("  display: none;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-vstack {\n");
    out.push_str("  display: flex;\n");
    out.push_str("  flex-direction: column;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-hstack {\n");
    out.push_str("  display: flex;\n");
    out.push_str("  flex-direction: row;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-box {\n");
    out.push_str("  display: grid;\n");
    out.push_str("  place-items: center;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-if, .refinel-branch {\n");
    out.push_str("  display: contents;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-branch[hidden] {\n");
    out.push_str("  display: none;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-root {\n");
    out.push_str("  min-height: 100vh;\n");
    out.push_str("  width: 100%;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-has-icon {\n");
    out.push_str("  display: inline-flex;\n");
    out.push_str("  align-items: center;\n");
    out.push_str("  gap: 6px;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-icon {\n");
    out.push_str("  flex-shrink: 0;\n");
    out.push_str("  display: inline-block;\n");
    out.push_str("  vertical-align: middle;\n");
    out.push_str("}\n");

    let multi_screen = app.screens.len() > 1;
    for screen in &app.screens {
        emit_css_node(&mut out, app, &screen.name, multi_screen, &screen.view, true)?;
    }

    Ok(out)
}

fn css_selector(screen_name: &str, multi_screen: bool, node_id: &str) -> String {
    let escaped_id = css_attr_escape(node_id);
    if multi_screen {
        format!(
            "[data-refinel-screen=\"{}\"] [data-refinel-id=\"{escaped_id}\"]",
            css_attr_escape(screen_name)
        )
    } else {
        format!("[data-refinel-id=\"{escaped_id}\"]")
    }
}

fn emit_css_node(
    out: &mut String,
    app: &App,
    screen_name: &str,
    multi_screen: bool,
    node: &ViewNode,
    is_root: bool,
) -> Result<(), CompileError> {
    let node_id = node.id.as_deref().unwrap_or("");
    let selector = css_selector(screen_name, multi_screen, node_id);

    match node.kind {
        ViewKind::VStack => {
            let align = match prop_keyword(node, "align") {
                Some("leading") => "flex-start",
                Some("trailing") => "flex-end",
                _ => "center",
            };
            let gap = emit_css_dimension_prop(app, node.prop("gap"))?
                .unwrap_or_else(|| "0px".to_string());
            let padding = emit_css_dimension_prop(app, node.prop("padding"))?
                .unwrap_or_else(|| "0px".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            out.push_str("  display: flex;\n");
            out.push_str("  flex-direction: column;\n");
            let _ = writeln!(out, "  align-items: {align};");
            if is_root {
                out.push_str("  justify-content: center;\n");
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            let _ = writeln!(out, "  gap: {gap};");
            let _ = writeln!(out, "  padding: {padding};");
            emit_css_box_props(out, app, node)?;
            out.push_str("}\n");

            for child in &node.children {
                emit_css_node(out, app, screen_name, multi_screen, child, false)?;
            }
        }
        ViewKind::HStack => {
            let align = match prop_keyword(node, "align") {
                Some("top") => "flex-start",
                Some("bottom") => "flex-end",
                _ => "center",
            };
            let gap = emit_css_dimension_prop(app, node.prop("gap"))?
                .unwrap_or_else(|| "0px".to_string());
            let padding = emit_css_dimension_prop(app, node.prop("padding"))?
                .unwrap_or_else(|| "0px".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            out.push_str("  display: flex;\n");
            out.push_str("  flex-direction: row;\n");
            let _ = writeln!(out, "  align-items: {align};");
            if is_root {
                out.push_str("  justify-content: center;\n");
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            let _ = writeln!(out, "  gap: {gap};");
            let _ = writeln!(out, "  padding: {padding};");
            emit_css_box_props(out, app, node)?;
            out.push_str("}\n");

            for child in &node.children {
                emit_css_node(out, app, screen_name, multi_screen, child, false)?;
            }
        }
        ViewKind::Box => {
            let padding = emit_css_dimension_prop(app, node.prop("padding"))?
                .unwrap_or_else(|| "0px".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            out.push_str("  display: grid;\n");
            emit_css_box_align(out, prop_keyword(node, "align"));
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            let _ = writeln!(out, "  padding: {padding};");
            emit_css_box_props(out, app, node)?;
            if is_zero_height(node) {
                out.push_str("  overflow: hidden;\n");
            }
            out.push_str("}\n");

            for child in &node.children {
                emit_css_node(out, app, screen_name, multi_screen, child, false)?;
            }
        }
        ViewKind::Text => {
            let font_family = emit_css_font_family(node);
            let font_size = emit_css_dimension_prop(app, node.prop("size"))?
                .unwrap_or_else(|| "16px".to_string());
            let font_weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let color = emit_css_color_prop(app, node.prop("color"))?
                .unwrap_or_else(|| "var(--refinel-default-text)".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            let _ = writeln!(out, "  font-family: {font_family};");
            let _ = writeln!(out, "  font-size: {font_size};");
            let _ = writeln!(out, "  font-weight: {font_weight};");
            let _ = writeln!(out, "  color: {color};");
            if let Some(align_kw) = prop_keyword(node, "align") {
                let _ = writeln!(out, "  text-align: {};", css_text_align(align_kw));
            }
            if let Some(pad) = emit_css_dimension_prop(app, node.prop("padding"))? {
                let _ = writeln!(out, "  padding: {pad};");
            }
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
                out.push_str("  display: grid;\n");
                out.push_str("  place-items: center;\n");
            }
            emit_css_box_props(out, app, node)?;
            out.push_str("}\n");
        }
        ViewKind::Button => {
            let font_family = emit_css_font_family(node);
            let font_size = emit_css_dimension_prop(app, node.prop("size"))?
                .unwrap_or_else(|| "16px".to_string());
            let font_weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            let color = emit_css_color_prop(app, node.prop("color"))?
                .unwrap_or_else(|| "var(--refinel-default-text)".to_string());
            let padding = emit_css_dimension_prop(app, node.prop("padding"))?
                .unwrap_or_else(|| "10px 16px".to_string());
            let radius = emit_css_dimension_prop(app, node.prop("radius"))?
                .unwrap_or_else(|| "0px".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            out.push_str("  display: inline-flex;\n");
            out.push_str("  align-items: center;\n");
            out.push_str("  justify-content: center;\n");
            let _ = writeln!(out, "  font-family: {font_family};");
            let _ = writeln!(out, "  font-size: {font_size};");
            let _ = writeln!(out, "  font-weight: {font_weight};");
            let _ = writeln!(out, "  color: {color};");
            let _ = writeln!(out, "  padding: {padding};");
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            emit_css_dimensions_and_bg(out, app, node)?;
            let _ = writeln!(out, "  border-radius: {radius};");
            out.push_str("}\n");
        }
        ViewKind::TextField => {
            let font_family = emit_css_font_family(node);
            let font_size = emit_css_dimension_prop(app, node.prop("size"))?
                .unwrap_or_else(|| "16px".to_string());
            let font_weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let color = emit_css_color_prop(app, node.prop("color"))?
                .unwrap_or_else(|| "var(--refinel-default-text)".to_string());
            let padding = emit_css_dimension_prop(app, node.prop("padding"))?
                .unwrap_or_else(|| "10px 12px".to_string());
            let radius = emit_css_dimension_prop(app, node.prop("radius"))?
                .unwrap_or_else(|| "0px".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            let _ = writeln!(out, "  font-family: {font_family};");
            let _ = writeln!(out, "  font-size: {font_size};");
            let _ = writeln!(out, "  font-weight: {font_weight};");
            let _ = writeln!(out, "  color: {color};");
            if let Some(align_kw) = prop_keyword(node, "align") {
                let _ = writeln!(out, "  text-align: {};", css_text_align(align_kw));
            }
            let _ = writeln!(out, "  padding: {padding};");
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            emit_css_dimensions_and_bg(out, app, node)?;
            let _ = writeln!(out, "  border-radius: {radius};");
            out.push_str("}\n");
        }
        ViewKind::If => {
            for child in &node.children {
                emit_css_node(out, app, screen_name, multi_screen, child, is_root)?;
            }
        }
    }

    Ok(())
}

fn emit_css_box_align(out: &mut String, align: Option<&str>) {
    match align {
        Some("leading") => {
            out.push_str("  align-items: center;\n");
            out.push_str("  justify-items: start;\n");
        }
        Some("trailing") => {
            out.push_str("  align-items: center;\n");
            out.push_str("  justify-items: end;\n");
        }
        Some("top") => {
            out.push_str("  align-items: start;\n");
            out.push_str("  justify-items: center;\n");
        }
        Some("bottom") => {
            out.push_str("  align-items: end;\n");
            out.push_str("  justify-items: center;\n");
        }
        Some("top-leading") => {
            out.push_str("  align-items: start;\n");
            out.push_str("  justify-items: start;\n");
        }
        Some("top-trailing") => {
            out.push_str("  align-items: start;\n");
            out.push_str("  justify-items: end;\n");
        }
        Some("bottom-leading") => {
            out.push_str("  align-items: end;\n");
            out.push_str("  justify-items: start;\n");
        }
        Some("bottom-trailing") => {
            out.push_str("  align-items: end;\n");
            out.push_str("  justify-items: end;\n");
        }
        _ => {
            out.push_str("  place-items: center;\n");
        }
    }
}

fn emit_css_dimensions_and_bg(
    out: &mut String,
    app: &App,
    node: &ViewNode,
) -> Result<(), CompileError> {
    if let Some(w) = emit_css_dimension_prop(app, node.prop("width"))? {
        let _ = writeln!(out, "  width: {w};");
    }
    if let Some(h) = emit_css_dimension_prop(app, node.prop("height"))? {
        let _ = writeln!(out, "  height: {h};");
    }
    if let Some(bg) = emit_css_color_prop(app, node.prop("bg"))? {
        let _ = writeln!(out, "  background: {bg};");
    }
    Ok(())
}

fn emit_css_box_props(out: &mut String, app: &App, node: &ViewNode) -> Result<(), CompileError> {
    emit_css_dimensions_and_bg(out, app, node)?;
    if let Some(rad) = emit_css_dimension_prop(app, node.prop("radius"))? {
        let _ = writeln!(out, "  border-radius: {rad};");
    }
    Ok(())
}

fn is_zero_height(node: &ViewNode) -> bool {
    matches!(
        node.prop("height").map(|p| &p.value),
        Some(PropValue::Literal(LiteralValue::Int(0)))
    ) || matches!(
        node.prop("height").map(|p| &p.value),
        Some(PropValue::Literal(LiteralValue::Float(f))) if *f == 0.0
    )
}

fn emit_css_color_prop(
    app: &App,
    prop: Option<&refinel_core::ast::PropEntry>,
) -> Result<Option<String>, CompileError> {
    let Some(prop) = prop else {
        return Ok(None);
    };
    match &prop.value {
        PropValue::TokenRef {
            category: TokenCategory::Color,
            name,
            raw,
        } => {
            if app.tokens.find_color(name).is_none() {
                return Err(CompileError::Internal(format!("unknown color token '{raw}'")));
            }
            Ok(Some(format!("var(--refinel-color-{})", css_token_slug(name))))
        }
        PropValue::Literal(LiteralValue::Str(hex)) => Ok(Some(hex.clone())),
        _ => Err(CompileError::Internal(
            "invalid color property value".to_string(),
        )),
    }
}

fn emit_css_dimension_prop(
    app: &App,
    prop: Option<&refinel_core::ast::PropEntry>,
) -> Result<Option<String>, CompileError> {
    let Some(prop) = prop else {
        return Ok(None);
    };
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(Some(format!("{i}px"))),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(Some(format!("{}px", format_number(*f)))),
        PropValue::TokenRef {
            category,
            name,
            raw,
        } => {
            let (exists, prefix) = match category {
                TokenCategory::Space => (app.tokens.find_space(name).is_some(), "space"),
                TokenCategory::Radius => (app.tokens.find_radius(name).is_some(), "radius"),
                TokenCategory::Color => (false, "color"),
            };
            if !exists {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(Some(format!(
                "var(--refinel-{prefix}-{})",
                css_token_slug(name)
            )))
        }
        // Dynamic expression dimensions are updated inline by app.js
        PropValue::Expr { .. } => Ok(None),
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_css_font_family(node: &ViewNode) -> String {
    match node.prop("font").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Str(custom))) => {
            format!("\"{}\", system-ui, sans-serif", css_attr_escape(custom))
        }
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => match kw.as_str() {
            "rounded" => "ui-rounded, \"SF Pro Rounded\", system-ui, sans-serif".to_string(),
            "serif" => "ui-serif, Georgia, Cambria, \"Times New Roman\", serif".to_string(),
            "mono" | "monospaced" => {
                "ui-monospace, \"SFMono-Regular\", Menlo, Monaco, Consolas, monospace".to_string()
            }
            _ => "system-ui, -apple-system, BlinkMacSystemFont, \"Segoe UI\", Roboto, sans-serif"
                .to_string(),
        },
        _ => "system-ui, -apple-system, BlinkMacSystemFont, \"Segoe UI\", Roboto, sans-serif"
            .to_string(),
    }
}

fn css_font_weight(kw: &str) -> &'static str {
    match kw {
        "ultra-light" => "100",
        "thin" => "200",
        "light" => "300",
        "regular" => "400",
        "medium" => "500",
        "semibold" => "600",
        "bold" => "700",
        "heavy" => "800",
        "black" => "900",
        _ => "400",
    }
}

fn css_text_align(kw: &str) -> &'static str {
    match kw {
        "leading" => "left",
        "trailing" => "right",
        _ => "center",
    }
}

fn css_token_slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('-');
        }
    }
    if out.is_empty() {
        "token".to_string()
    } else {
        out
    }
}

// ---------------------------------------------------------------------------
// 3. JavaScript Emission (app.js) — Zero Framework, Pinpoint DOM Updates
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum BindingTarget<'a> {
    TextContent { expr: &'a Expr, has_icon: bool },
    ButtonLabel { expr: &'a Expr, has_icon: bool },
    InputPlaceholder(&'a Expr),
    InputBind { state_name: &'a str },
    IfCondition(&'a Expr),
    StylePx { css_prop: &'static str, expr: &'a Expr },
}

#[derive(Debug, Clone)]
struct ReactiveBinding<'a> {
    node_id: &'a str,
    deps: BTreeSet<String>,
    target: BindingTarget<'a>,
}

struct TapWiring<'a> {
    node_id: &'a str,
    action_name: &'a str,
    args: &'a [Expr],
}

struct InputWiring<'a> {
    node_id: &'a str,
    state_name: &'a str,
}

fn collect_expr_state_deps(
    expr: &Expr,
    state_names: &HashSet<&str>,
    deps: &mut BTreeSet<String>,
) {
    match expr {
        Expr::Var(name, _) => {
            if state_names.contains(name.as_str()) {
                deps.insert(name.clone());
            }
        }
        Expr::Unary { expr, .. } => collect_expr_state_deps(expr, state_names, deps),
        Expr::Binary { left, right, .. } => {
            collect_expr_state_deps(left, state_names, deps);
            collect_expr_state_deps(right, state_names, deps);
        }
        Expr::StrConcat { args, .. }
        | Expr::CallCapability { args, .. }
        | Expr::CallUnknown { args, .. } => {
            for arg in args {
                collect_expr_state_deps(arg, state_names, deps);
            }
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_state_deps(cond, state_names, deps);
            collect_expr_state_deps(then_expr, state_names, deps);
            collect_expr_state_deps(else_expr, state_names, deps);
        }
        Expr::Int(_, _) | Expr::Float(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => {}
    }
}

fn collect_view_analysis<'a>(
    node: &'a ViewNode,
    state_names: &HashSet<&str>,
    bindings: &mut Vec<ReactiveBinding<'a>>,
    taps: &mut Vec<TapWiring<'a>>,
    inputs: &mut Vec<InputWiring<'a>>,
) {
    let node_id = node.id.as_deref().unwrap_or("");

    // Dynamic dimension expression props
    for (prop_name, css_prop) in [
        ("width", "width"),
        ("height", "height"),
        ("padding", "padding"),
        ("gap", "gap"),
        ("radius", "borderRadius"),
        ("size", "fontSize"),
    ] {
        if let Some(p) = node.prop(prop_name)
            && let PropValue::Expr { expr, .. } = &p.value
        {
            let mut deps = BTreeSet::new();
            collect_expr_state_deps(expr, state_names, &mut deps);
            bindings.push(ReactiveBinding {
                node_id,
                deps,
                target: BindingTarget::StylePx { css_prop, expr },
            });
        }
    }

    match node.kind {
        ViewKind::Text => {
            if let Some(p) = node.prop("value")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let mut deps = BTreeSet::new();
                collect_expr_state_deps(expr, state_names, &mut deps);
                bindings.push(ReactiveBinding {
                    node_id,
                    deps,
                    target: BindingTarget::TextContent {
                        expr,
                        has_icon: prop_icon(node).is_some(),
                    },
                });
            }
        }
        ViewKind::Button => {
            if let Some(p) = node.prop("label")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let mut deps = BTreeSet::new();
                collect_expr_state_deps(expr, state_names, &mut deps);
                bindings.push(ReactiveBinding {
                    node_id,
                    deps,
                    target: BindingTarget::ButtonLabel {
                        expr,
                        has_icon: prop_icon(node).is_some(),
                    },
                });
            }
            if let Some(tap) = node.prop("on-tap")
                && let PropValue::ActionCall { name, args } = &tap.value
            {
                taps.push(TapWiring {
                    node_id,
                    action_name: name.as_str(),
                    args: args.as_slice(),
                });
            }
        }
        ViewKind::TextField => {
            if let Some(p) = node.prop("placeholder")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let mut deps = BTreeSet::new();
                collect_expr_state_deps(expr, state_names, &mut deps);
                bindings.push(ReactiveBinding {
                    node_id,
                    deps,
                    target: BindingTarget::InputPlaceholder(expr),
                });
            }
            if let Some(p) = node.prop("bind")
                && let PropValue::StateBind { name } = &p.value
            {
                let mut deps = BTreeSet::new();
                deps.insert(name.clone());
                bindings.push(ReactiveBinding {
                    node_id,
                    deps,
                    target: BindingTarget::InputBind {
                        state_name: name.as_str(),
                    },
                });
                inputs.push(InputWiring {
                    node_id,
                    state_name: name.as_str(),
                });
            }
        }
        ViewKind::If => {
            if let Some(cond) = &node.condition {
                let mut deps = BTreeSet::new();
                collect_expr_state_deps(cond, state_names, &mut deps);
                bindings.push(ReactiveBinding {
                    node_id,
                    deps,
                    target: BindingTarget::IfCondition(cond),
                });
            }
        }
        ViewKind::VStack | ViewKind::HStack | ViewKind::Box => {}
    }

    for child in &node.children {
        collect_view_analysis(child, state_names, bindings, taps, inputs);
    }
}

fn emit_js(app: &App, permissions: &[String]) -> Result<String, CompileError> {
    let mut out = String::new();
    let multi_screen = app.screens.len() > 1;

    // 1. Capabilities (ONLY emitted when declared)
    if permissions.iter().any(|p| p == "clipboard/copy") {
        out.push_str("async function clipboardCopy(text) {\n");
        out.push_str("  if (navigator.clipboard && typeof navigator.clipboard.writeText === \"function\") {\n");
        out.push_str("    await navigator.clipboard.writeText(String(text));\n");
        out.push_str("  }\n");
        out.push_str("}\n\n");
    }

    // 2. Standard History API navigation
    let screen_list: Vec<String> = app
        .screens
        .iter()
        .map(|s| js_string_literal(&s.name))
        .collect();
    let default_screen = js_string_literal(&app.screens[0].name);
    let _ = writeln!(out, "const SCREENS = [{}];", screen_list.join(", "));
    let _ = writeln!(out, "const DEFAULT_SCREEN = {default_screen};\n");

    out.push_str("function screenNameFromPath(pathname) {\n");
    out.push_str("  const slug = pathname.replace(/^\\/+|\\/+$/g, \"\");\n");
    out.push_str("  if (!slug) return DEFAULT_SCREEN;\n");
    out.push_str("  return SCREENS.find((name) => name.toLowerCase() === slug.toLowerCase()) || DEFAULT_SCREEN;\n");
    out.push_str("}\n\n");

    out.push_str("function renderActiveScreen(screenName) {\n");
    out.push_str("  const target = SCREENS.includes(screenName) ? screenName : DEFAULT_SCREEN;\n");
    out.push_str("  for (const section of document.querySelectorAll(\"[data-refinel-screen]\")) {\n");
    out.push_str("    section.hidden = section.getAttribute(\"data-refinel-screen\") !== target;\n");
    out.push_str("  }\n");
    out.push_str("}\n\n");

    out.push_str("export function navigateTo(screenName, { replace = false } = {}) {\n");
    out.push_str("  const target = SCREENS.includes(screenName) ? screenName : DEFAULT_SCREEN;\n");
    out.push_str("  const url = target === DEFAULT_SCREEN ? \"/\" : `/${encodeURIComponent(target.toLowerCase())}`;\n");
    out.push_str("  if (replace) {\n");
    out.push_str("    window.history.replaceState({ screen: target }, \"\", url);\n");
    out.push_str("  } else if (window.location.pathname !== url) {\n");
    out.push_str("    window.history.pushState({ screen: target }, \"\", url);\n");
    out.push_str("  }\n");
    out.push_str("  renderActiveScreen(target);\n");
    out.push_str("}\n\n");

    out.push_str("window.addEventListener(\"popstate\", (event) => {\n");
    out.push_str("  const screen = event.state?.screen || screenNameFromPath(window.location.pathname);\n");
    out.push_str("  renderActiveScreen(screen);\n");
    out.push_str("});\n\n");

    // 3. Per-screen pinpoint state, DOM sync functions, actions, and event wiring
    if !multi_screen {
        emit_screen_js(&mut out, &app.screens[0], false, 0)?;
        out.push_str("\nrenderActiveScreen(screenNameFromPath(window.location.pathname));\n");
        out.push_str("mount();\n");
    } else {
        for screen in &app.screens {
            let setup_fn = format!("setupScreen_{}", pascal_case(&screen.name));
            let _ = writeln!(out, "function {setup_fn}() {{");
            emit_screen_js(&mut out, screen, true, 1)?;
            out.push_str("  mount();\n");
            out.push_str("}\n\n");
        }
        out.push_str("renderActiveScreen(screenNameFromPath(window.location.pathname));\n");
        for screen in &app.screens {
            let setup_fn = format!("setupScreen_{}", pascal_case(&screen.name));
            let _ = writeln!(out, "{setup_fn}();");
        }
    }

    Ok(out)
}

fn emit_screen_js(
    out: &mut String,
    screen: &Screen,
    multi_screen: bool,
    base_indent: usize,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(base_indent);
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    let mut state_names: HashSet<&str> = HashSet::new();
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty);
        state_names.insert(st.name.as_str());
    }
    let actions_map: HashMap<&str, &ActionDecl> = screen
        .actions
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();

    let mut bindings = Vec::new();
    let mut taps = Vec::new();
    let mut inputs = Vec::new();
    collect_view_analysis(&screen.view, &state_names, &mut bindings, &mut taps, &mut inputs);

    // State object
    let empty_params = HashSet::new();
    let empty_types = HashMap::new();
    let _ = writeln!(out, "{pad}const state = {{");
    for st in &screen.states {
        let key = js_ident(&st.name);
        let init_js = emit_js_expr(&st.init, &empty_types, &empty_params, true)?;
        let _ = writeln!(out, "{pad}  {key}: {init_js},");
    }
    let _ = writeln!(out, "{pad}}};\n");

    // Static-analysis pinpoint DOM update function per state variable
    for st in &screen.states {
        let sync_name = sync_fn_name(&st.name);
        let _ = writeln!(out, "{pad}function {sync_name}() {{");
        let matching: Vec<&ReactiveBinding<'_>> = bindings
            .iter()
            .filter(|b| b.deps.contains(&st.name))
            .collect();
        for (idx, binding) in matching.iter().enumerate() {
            emit_binding_mutation(
                out,
                screen,
                multi_screen,
                binding,
                &state_types,
                base_indent + 1,
                idx,
            )?;
        }
        let _ = writeln!(out, "{pad}}}\n");
    }

    // Any stateless dynamic expressions (depend on 0 state vars)
    let stateless_bindings: Vec<&ReactiveBinding<'_>> = bindings
        .iter()
        .filter(|b| b.deps.is_empty())
        .collect();

    // Actions
    for action in &screen.actions {
        let is_async = action.is_async() || stmt_contains_capability(&action.body);
        let fn_name = action_fn_name(&action.name);
        let mut env = state_types.clone();
        let mut params_set = HashSet::new();
        let mut params_js = Vec::with_capacity(action.params.len());
        for param in &action.params {
            let p_ident = js_ident(&param.name);
            let p_ty = param.ty.unwrap_or(ValueType::String);
            env.insert(param.name.as_str(), p_ty);
            params_set.insert(param.name.as_str());
            params_js.push(p_ident);
        }

        let async_kw = if is_async { "async " } else { "" };
        let _ = writeln!(
            out,
            "{pad}{async_kw}function {fn_name}({}) {{",
            params_js.join(", ")
        );
        emit_js_stmt(out, &action.body, &env, &params_set, base_indent + 1)?;
        let _ = writeln!(out, "{pad}}}\n");
    }

    // Mount: wire button click handlers, text-field input handlers, and initial sync
    let _ = writeln!(out, "{pad}function mount() {{");
    for (idx, tap) in taps.iter().enumerate() {
        let selector = js_node_selector(&screen.name, multi_screen, tap.node_id);
        let action_decl = actions_map.get(tap.action_name).copied();
        let is_async = action_decl
            .is_some_and(|a| a.is_async() || stmt_contains_capability(&a.body));
        let fn_name = action_fn_name(tap.action_name);
        let mut arg_strs = Vec::with_capacity(tap.args.len());
        for arg in tap.args {
            arg_strs.push(emit_js_expr(arg, &state_types, &empty_params, true)?);
        }
        let call = format!("{fn_name}({})", arg_strs.join(", "));
        let _ = writeln!(
            out,
            "{pad}  const btn_{idx} = document.querySelector('{selector}');"
        );
        let _ = writeln!(out, "{pad}  if (btn_{idx}) {{");
        let _ = writeln!(out, "{pad}    btn_{idx}.addEventListener(\"click\", () => {{");
        if is_async {
            let _ = writeln!(out, "{pad}      void {call};");
        } else {
            let _ = writeln!(out, "{pad}      {call};");
        }
        let _ = writeln!(out, "{pad}    }});");
        let _ = writeln!(out, "{pad}  }}");
    }

    for (idx, input) in inputs.iter().enumerate() {
        let selector = js_node_selector(&screen.name, multi_screen, input.node_id);
        let st_key = js_ident(input.state_name);
        let sync_name = sync_fn_name(input.state_name);
        let _ = writeln!(
            out,
            "{pad}  const input_{idx} = document.querySelector('{selector}');"
        );
        let _ = writeln!(out, "{pad}  if (input_{idx}) {{");
        let _ = writeln!(
            out,
            "{pad}    input_{idx}.addEventListener(\"input\", (event) => {{"
        );
        let _ = writeln!(out, "{pad}      state.{st_key} = event.target.value;");
        let _ = writeln!(out, "{pad}      {sync_name}();");
        let _ = writeln!(out, "{pad}    }});");
        let _ = writeln!(out, "{pad}  }}");
    }

    for (idx, binding) in stateless_bindings.iter().enumerate() {
        emit_binding_mutation(
            out,
            screen,
            multi_screen,
            binding,
            &state_types,
            base_indent + 1,
            idx,
        )?;
    }

    for st in &screen.states {
        let _ = writeln!(out, "{pad}  {}();", sync_fn_name(&st.name));
    }

    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

fn emit_binding_mutation(
    out: &mut String,
    screen: &Screen,
    multi_screen: bool,
    binding: &ReactiveBinding<'_>,
    state_types: &HashMap<&str, ValueType>,
    indent: usize,
    idx: usize,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(indent);
    let empty_params = HashSet::new();
    let selector = js_node_selector(&screen.name, multi_screen, binding.node_id);
    let var = format!("el_{idx}");

    let _ = writeln!(
        out,
        "{pad}const {var} = document.querySelector('{selector}');"
    );

    match &binding.target {
        BindingTarget::TextContent { expr, has_icon }
        | BindingTarget::ButtonLabel { expr, has_icon } => {
            let js = emit_js_expr(expr, state_types, &empty_params, true)?;
            let _ = writeln!(out, "{pad}if ({var}) {{");
            if *has_icon {
                let _ = writeln!(out, "{pad}  const lbl = {var}.querySelector('.refinel-label');");
                let _ = writeln!(out, "{pad}  if (lbl) lbl.textContent = {js};");
            } else {
                let _ = writeln!(out, "{pad}  {var}.textContent = {js};");
            }
            let _ = writeln!(out, "{pad}}}");
        }
        BindingTarget::InputPlaceholder(expr) => {
            let js = emit_js_expr(expr, state_types, &empty_params, true)?;
            let _ = writeln!(out, "{pad}if ({var}) {{");
            let _ = writeln!(out, "{pad}  {var}.placeholder = {js};");
            let _ = writeln!(out, "{pad}}}");
        }
        BindingTarget::InputBind { state_name } => {
            let st_key = js_ident(state_name);
            let _ = writeln!(
                out,
                "{pad}if ({var} && {var}.value !== state.{st_key}) {{"
            );
            let _ = writeln!(out, "{pad}  {var}.value = state.{st_key};");
            let _ = writeln!(out, "{pad}}}");
        }
        BindingTarget::IfCondition(expr) => {
            let js = emit_js_expr(expr, state_types, &empty_params, true)?;
            let _ = writeln!(out, "{pad}if ({var}) {{");
            let _ = writeln!(out, "{pad}  const cond = Boolean({js});");
            let _ = writeln!(
                out,
                "{pad}  const thenBranch = {var}.querySelector(':scope > [data-refinel-branch=\"then\"]');"
            );
            let _ = writeln!(
                out,
                "{pad}  const elseBranch = {var}.querySelector(':scope > [data-refinel-branch=\"else\"]');"
            );
            let _ = writeln!(out, "{pad}  if (thenBranch) thenBranch.hidden = !cond;");
            let _ = writeln!(out, "{pad}  if (elseBranch) elseBranch.hidden = cond;");
            let _ = writeln!(out, "{pad}}}");
        }
        BindingTarget::StylePx { css_prop, expr } => {
            let js = emit_js_expr(expr, state_types, &empty_params, true)?;
            let _ = writeln!(out, "{pad}if ({var}) {{");
            let _ = writeln!(out, "{pad}  {var}.style.{css_prop} = `${{{js}}}px`;");
            let _ = writeln!(out, "{pad}}}");
        }
    }

    Ok(())
}

fn emit_js_stmt(
    out: &mut String,
    stmt: &Stmt,
    env: &HashMap<&str, ValueType>,
    params: &HashSet<&str>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(indent);
    match stmt {
        Stmt::Do { stmts, .. } => {
            for s in stmts {
                emit_js_stmt(out, s, env, params, indent)?;
            }
            Ok(())
        }
        Stmt::Set { target, value, .. } => {
            let target_key = js_ident(target);
            let sync_name = sync_fn_name(target);
            let val_js = emit_js_expr(value, env, params, true)?;
            let _ = writeln!(out, "{pad}state.{target_key} = {val_js};");
            let _ = writeln!(out, "{pad}{sync_name}();");
            Ok(())
        }
        Stmt::Await { expr, .. } => {
            let code = emit_js_expr(expr, env, params, true)?;
            let _ = writeln!(out, "{pad}await {code};");
            Ok(())
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_js = emit_js_expr(cond, env, params, true)?;
            let _ = writeln!(out, "{pad}if ({cond_js}) {{");
            emit_js_stmt(out, then_branch, env, params, indent + 1)?;
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}}} else {{");
                emit_js_stmt(out, eb, env, params, indent + 1)?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Expr(expr) => match expr {
            Expr::CallCapability { .. } => {
                let code = emit_js_expr(expr, env, params, true)?;
                let _ = writeln!(out, "{pad}await {code};");
                Ok(())
            }
            _ => {
                let code = emit_js_expr(expr, env, params, true)?;
                let _ = writeln!(out, "{pad}{code};");
                Ok(())
            }
        },
    }
}

fn emit_js_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    params: &HashSet<&str>,
    top_level: bool,
) -> Result<String, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(i.to_string()),
        Expr::Float(f, _) => Ok(format_number(*f)),
        Expr::Bool(b, _) => Ok(b.to_string()),
        Expr::Str(s, _) => Ok(js_string_literal(s)),
        Expr::Var(name, _) => {
            let ident = js_ident(name);
            if params.contains(name.as_str()) {
                Ok(ident)
            } else {
                Ok(format!("state.{ident}"))
            }
        }
        Expr::Unary { op, expr, .. } => {
            let inner = emit_js_expr(expr, env, params, false)?;
            let s = match op {
                UnaryOp::Not => format!("!{inner}"),
                UnaryOp::Neg => format!("-{inner}"),
            };
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let l = emit_js_expr(left, env, params, false)?;
            let r = emit_js_expr(right, env, params, false)?;
            if *op == BinaryOp::Div
                && infer_expr_type(left, env) == Some(ValueType::Int)
                && infer_expr_type(right, env) == Some(ValueType::Int)
            {
                return Ok(format!("Math.trunc({l} / {r})"));
            }
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Eq => "===",
                BinaryOp::Neq => "!==",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
            };
            let s = format!("{l} {op_str} {r}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::StrConcat { args, .. } => {
            if args.is_empty() {
                return Ok("\"\"".to_string());
            }
            let mut out = String::from("`");
            for arg in args {
                match arg {
                    Expr::Str(s, _) => push_js_template_escaped(&mut out, s),
                    other => {
                        let inner = emit_js_expr(other, env, params, true)?;
                        let _ = write!(out, "${{{inner}}}");
                    }
                }
            }
            out.push('`');
            Ok(out)
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let c = emit_js_expr(cond, env, params, false)?;
            let t = emit_js_expr(then_expr, env, params, false)?;
            let e = emit_js_expr(else_expr, env, params, false)?;
            let s = format!("{c} ? {t} : {e}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::CallCapability {
            capability, args, ..
        } => match capability.as_str() {
            "clipboard/copy" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("clipboard/copy requires 1 argument".to_string())
                })?;
                let arg_js = emit_js_expr(arg0, env, params, true)?;
                Ok(format!("clipboardCopy({arg_js})"))
            }
            other => Err(CompileError::Internal(format!(
                "unsupported capability '{other}' on target 'web'"
            ))),
        },
        Expr::CallUnknown { name, .. } => Err(CompileError::Internal(format!(
            "unknown function '{name}' cannot be compiled"
        ))),
    }
}

fn infer_expr_type(expr: &Expr, env: &HashMap<&str, ValueType>) -> Option<ValueType> {
    match expr {
        Expr::Int(_, _) => Some(ValueType::Int),
        Expr::Float(_, _) => Some(ValueType::Float),
        Expr::Bool(_, _) => Some(ValueType::Bool),
        Expr::Str(_, _) | Expr::StrConcat { .. } => Some(ValueType::String),
        Expr::Var(name, _) => env.get(name.as_str()).copied(),
        Expr::Unary { op, expr, .. } => match op {
            UnaryOp::Not => Some(ValueType::Bool),
            UnaryOp::Neg => infer_expr_type(expr, env),
        },
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                match (infer_expr_type(left, env), infer_expr_type(right, env)) {
                    (Some(ValueType::Float), _) | (_, Some(ValueType::Float)) => {
                        Some(ValueType::Float)
                    }
                    (Some(ValueType::Int), Some(ValueType::Int)) => Some(ValueType::Int),
                    _ => None,
                }
            }
            _ => Some(ValueType::Bool),
        },
        Expr::If {
            then_expr,
            else_expr,
            ..
        } => infer_expr_type(then_expr, env).or_else(|| infer_expr_type(else_expr, env)),
        Expr::CallCapability { .. } => Some(ValueType::Unit),
        Expr::CallUnknown { .. } => None,
    }
}

fn stmt_contains_capability(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Do { stmts, .. } => stmts.iter().any(stmt_contains_capability),
        Stmt::Set { value, .. } | Stmt::Await { expr: value, .. } | Stmt::Expr(value) => {
            expr_contains_capability(value)
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            expr_contains_capability(cond)
                || stmt_contains_capability(then_branch)
                || else_branch
                    .as_deref()
                    .is_some_and(stmt_contains_capability)
        }
    }
}

fn expr_contains_capability(expr: &Expr) -> bool {
    match expr {
        Expr::CallCapability { .. } => true,
        Expr::Unary { expr, .. } => expr_contains_capability(expr),
        Expr::Binary { left, right, .. } => {
            expr_contains_capability(left) || expr_contains_capability(right)
        }
        Expr::StrConcat { args, .. } | Expr::CallUnknown { args, .. } => {
            args.iter().any(expr_contains_capability)
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            expr_contains_capability(cond)
                || expr_contains_capability(then_expr)
                || expr_contains_capability(else_expr)
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _) => false,
    }
}

// ---------------------------------------------------------------------------
// 4. Shared Helpers & Escaping
// ---------------------------------------------------------------------------

fn prop_keyword<'a>(node: &'a ViewNode, prop_name: &str) -> Option<&'a str> {
    node.prop(prop_name).and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
        _ => None,
    })
}

fn prop_icon(node: &ViewNode) -> Option<&str> {
    node.prop("icon").and_then(|p| match &p.value {
        PropValue::IconRef { name, .. } => Some(name.as_str()),
        _ => None,
    })
}

fn lucide_inline_svg(icon_name: &str) -> String {
    let (lucide_name, body) = match icon_name {
        "copy" => (
            "lucide-copy",
            "<rect x=\"9\" y=\"9\" width=\"12\" height=\"12\" rx=\"2\"/><rect x=\"3\" y=\"3\" width=\"12\" height=\"12\" rx=\"2\"/>",
        ),
        "plus" => (
            "lucide-plus",
            "<line x1=\"12\" y1=\"5\" x2=\"12\" y2=\"19\"/><line x1=\"5\" y1=\"12\" x2=\"19\" y2=\"12\"/>",
        ),
        "check" => ("lucide-check", "<polyline points=\"5 12 10 17 19 7\"/>"),
        "trash" => (
            "lucide-trash-2",
            "<line x1=\"4\" y1=\"6\" x2=\"20\" y2=\"6\"/><rect x=\"6\" y=\"6\" width=\"12\" height=\"14\" rx=\"1\"/><line x1=\"9\" y1=\"3\" x2=\"15\" y2=\"3\"/>",
        ),
        "edit" => (
            "lucide-pencil",
            "<polygon points=\"16 3 21 8 8 21 3 21 3 16 16 3\"/>",
        ),
        "search" => (
            "lucide-search",
            "<circle cx=\"11\" cy=\"11\" r=\"7\"/><line x1=\"16\" y1=\"16\" x2=\"21\" y2=\"21\"/>",
        ),
        "settings" => (
            "lucide-settings",
            "<circle cx=\"12\" cy=\"12\" r=\"3\"/><circle cx=\"12\" cy=\"12\" r=\"8\"/>",
        ),
        "close" => (
            "lucide-x",
            "<line x1=\"6\" y1=\"6\" x2=\"18\" y2=\"18\"/><line x1=\"18\" y1=\"6\" x2=\"6\" y2=\"18\"/>",
        ),
        "arrow-right" => (
            "lucide-arrow-right",
            "<line x1=\"5\" y1=\"12\" x2=\"19\" y2=\"12\"/><polyline points=\"13 6 19 12 13 18\"/>",
        ),
        "sparkles" => (
            "lucide-sparkles",
            "<polygon points=\"12 3 14 10 21 12 14 14 12 21 10 14 3 12 10 10 12 3\"/>",
        ),
        "refresh" => (
            "lucide-refresh-cw",
            "<circle cx=\"12\" cy=\"12\" r=\"7\"/><polyline points=\"17 5 19 9 15 9\"/>",
        ),
        "share" => (
            "lucide-share-2",
            "<circle cx=\"18\" cy=\"5\" r=\"2\"/><circle cx=\"6\" cy=\"12\" r=\"2\"/><circle cx=\"18\" cy=\"19\" r=\"2\"/><line x1=\"8\" y1=\"11\" x2=\"16\" y2=\"6\"/><line x1=\"8\" y1=\"13\" x2=\"16\" y2=\"18\"/>",
        ),
        "heart" => (
            "lucide-heart",
            "<path d=\"M12 20 L4 12 A4 4 0 0 1 12 7 A4 4 0 0 1 20 12 Z\"/>",
        ),
        "star" => (
            "lucide-star",
            "<polygon points=\"12 3 15 9 21 10 16 14 18 20 12 17 6 20 8 14 3 10 9 9 12 3\"/>",
        ),
        _ => (
            "lucide-info",
            "<circle cx=\"12\" cy=\"12\" r=\"9\"/><line x1=\"12\" y1=\"11\" x2=\"12\" y2=\"16\"/><circle cx=\"12\" cy=\"8\" r=\"1\"/>",
        ),
    };
    format!(
        "<svg class=\"refinel-icon {lucide_name}\" data-refinel-icon=\"{icon_name}\" xmlns=\"http://www.w3.org/2000/svg\" width=\"1em\" height=\"1em\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\">{body}</svg>"
    )
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn css_attr_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

fn js_node_selector(screen_name: &str, multi_screen: bool, node_id: &str) -> String {
    let raw = css_selector(screen_name, multi_screen, node_id);
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn js_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn push_js_template_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '`' => out.push_str("\\`"),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
}

fn sync_fn_name(state_name: &str) -> String {
    format!("syncState_{}", raw_camel_ident(state_name))
}

fn action_fn_name(action_name: &str) -> String {
    format!("action_{}", raw_camel_ident(action_name))
}

fn pascal_case(raw: &str) -> String {
    let mut out = String::new();
    for part in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    if out.is_empty() {
        "Screen".to_string()
    } else {
        out
    }
}

fn raw_camel_ident(raw: &str) -> String {
    let mut out = String::new();
    let mut first_part = true;
    for part in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            if first_part {
                out.push(first.to_ascii_lowercase());
                first_part = false;
            } else {
                out.push(first.to_ascii_uppercase());
            }
            out.extend(chars);
        }
    }
    if out.is_empty() {
        return "_unnamed".to_string();
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

fn js_ident(raw: &str) -> String {
    let ident = raw_camel_ident(raw);
    if is_js_keyword(&ident) {
        format!("_{ident}")
    } else {
        ident
    }
}

fn is_js_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "let"
            | "new"
            | "null"
            | "return"
            | "static"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
    )
}
