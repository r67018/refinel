use refinel_core::ast::{
    ActionDecl, App, BinaryOp, Expr, FnDecl, LiteralValue, Pattern, PropValue, Screen, Stmt,
    TokenCategory, UnaryOp, ValueType, ViewKind, ViewNode, is_builtin_pure_fn,
};
use refinel_core::sexpr::format_number;
use refinel_core::{
    AlignAnchor, AnimationKeyframe, AnimationLoop, AnimationPreset, AnimationSpec, CompileError,
    CompiledBundle, RenderNode, ResolvedPropValue, Runtime, TargetCompiler, TargetId, TextWrap,
    capability_supported_on, format_decimal, format_keyframes, infer_expr_type,
    stmt_contains_any_capability, verify_app_for_target,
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
    let resolved = app.prepare_for_compile();
    let app = &resolved;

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
        let mut single_app = app.clone();
        single_app.screens = vec![screen.clone()];
        let rendered_tree = Runtime::new(single_app).ok().map(|rt| rt.tree().clone());
        emit_html_node(
            &mut out,
            &screen.view,
            rendered_tree.as_ref(),
            3,
            true,
            false,
        )?;
        out.push_str("    </section>\n");
    }

    out.push_str("  </main>\n");
    out.push_str("  <script type=\"module\" src=\"./app.js\"></script>\n");
    out.push_str("</body>\n");
    out.push_str("</html>\n");
    Ok(out)
}

fn rendered_prop_string(rendered: Option<&RenderNode>, prop_name: &str) -> Option<String> {
    let node = rendered?;
    let prop = node.props.iter().find(|p| p.name == prop_name)?;
    match &prop.value {
        ResolvedPropValue::String { value } => Some(value.clone()),
        ResolvedPropValue::Asset { path, .. } => Some(path.clone()),
        ResolvedPropValue::StateBind { value, .. } => Some(value.clone()),
        ResolvedPropValue::Number { value } => Some(format_number(*value)),
        _ => None,
    }
}

fn rendered_prop_string_list(rendered: Option<&RenderNode>, prop_name: &str) -> Vec<String> {
    let Some(node) = rendered else {
        return Vec::new();
    };
    match node.props.iter().find(|p| p.name == prop_name).map(|p| &p.value) {
        Some(ResolvedPropValue::StringList { values }) => values.clone(),
        _ => Vec::new(),
    }
}

fn resolve_static_image_src(node: &ViewNode, rendered: Option<&RenderNode>) -> String {
    if let Some(val) = rendered_prop_string(rendered, "src") {
        return val;
    }
    match node.prop("src").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
        _ => String::new(),
    }
}

fn css_animation_keyframes_name(spec: &AnimationSpec) -> String {
    match spec.preset {
        Some(preset) => format!("refinel-{}", preset.keyword()),
        None => {
            let canonical = format_keyframes(&spec.timeline());
            let mut hash: u64 = 0xcbf29ce484222325;
            for byte in canonical.as_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x100000001b3);
            }
            format!("refinel-kf-{hash:016x}")
        }
    }
}

fn animation_keyframes_css(name: &str, keyframes: &[AnimationKeyframe]) -> String {
    let mut out = format!("@keyframes {name} {{");
    for keyframe in keyframes {
        let _ = write!(
            out,
            " {}% {{ opacity: {}; transform: translate({}px, {}px); }}",
            format_decimal(keyframe.at_percent, 2),
            format_decimal(keyframe.opacity, 4),
            format_decimal(keyframe.x, 3),
            format_decimal(keyframe.y, 3),
        );
    }
    out.push_str(" }\n");
    out
}

fn animation_css_declarations(spec: &AnimationSpec) -> Vec<String> {
    let mut declarations = vec![
        format!("animation-name: {};", css_animation_keyframes_name(spec)),
        format!(
            "animation-duration: {}ms;",
            format_decimal(spec.duration_ms, 3)
        ),
        format!("animation-delay: {}ms;", format_decimal(spec.delay_ms, 3)),
        format!("animation-timing-function: {};", spec.timing_function()),
        format!(
            "animation-iteration-count: {};",
            if spec.loop_mode == AnimationLoop::Once {
                "1"
            } else {
                "infinite"
            }
        ),
        "animation-fill-mode: both;".to_string(),
    ];
    if spec.loop_mode == AnimationLoop::Alternate {
        declarations.push("animation-direction: alternate;".to_string());
    }
    declarations
}

fn emit_css_animation_declarations(out: &mut String, node: &ViewNode) {
    let Some(spec) = AnimationSpec::from_view_node(node) else {
        return;
    };
    for declaration in animation_css_declarations(&spec) {
        let _ = writeln!(out, "  {declaration}");
    }
    if node.animate_on().is_some() {
        let frame = spec.resting_frame();
        if (frame.opacity - 1.0).abs() > 1e-4 {
            let _ = writeln!(
                out,
                "  opacity: {};",
                format_decimal(frame.opacity, 4)
            );
        }
        if frame.translate_x.abs() > 1e-4 || frame.translate_y.abs() > 1e-4 {
            let _ = writeln!(
                out,
                "  transform: translate({}px, {}px);",
                format_decimal(frame.translate_x, 3),
                format_decimal(frame.translate_y, 3)
            );
        }
    }
}

fn collect_custom_animation_keyframes(
    node: &ViewNode,
    keyframes: &mut BTreeMap<String, Vec<AnimationKeyframe>>,
) {
    if let Some(spec) = AnimationSpec::from_view_node(node)
        && spec.is_custom()
    {
        keyframes
            .entry(css_animation_keyframes_name(&spec))
            .or_insert_with(|| spec.timeline());
    }
    for child in &node.children {
        collect_custom_animation_keyframes(child, keyframes);
    }
}

fn animation_attributes_inline(node: &ViewNode) -> String {
    let Some(spec) = AnimationSpec::from_view_node(node) else {
        return String::new();
    };
    let animate = match spec.preset {
        Some(preset) => preset.keyword().to_string(),
        None => "custom".to_string(),
    };
    let easing = match spec.curve {
        Some(_) => spec.timing_function(),
        None => spec.easing.keyword().to_string(),
    };
    let trigger_attr = node
        .prop("animate-on")
        .and_then(|prop| match &prop.value {
            PropValue::Literal(LiteralValue::Keyword(raw)) => Some(raw.trim().trim_start_matches(':').to_string()),
            _ => None,
        })
        .map(|trigger| format!(" data-refinel-animate-on=\"{}\"", html_escape(&trigger)))
        .unwrap_or_default();
    format!(
        " data-refinel-animate=\"{}\" data-refinel-duration=\"{}\" data-refinel-delay=\"{}\" data-refinel-loop=\"{}\" data-refinel-easing=\"{}\" data-refinel-keyframes=\"{}\"{trigger_attr}",
        html_escape(&animate),
        format_decimal(spec.duration_ms, 3),
        format_decimal(spec.delay_ms, 3),
        html_escape(spec.loop_mode.keyword()),
        html_escape(&easing),
        html_escape(&css_animation_keyframes_name(&spec)),
    )
}

fn emit_html_node(
    out: &mut String,
    node: &ViewNode,
    rendered: Option<&RenderNode>,
    indent: usize,
    is_root: bool,
    in_for: bool,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(indent);
    let raw_id = node.id.as_deref().unwrap_or("");
    let rendered_id = rendered.map(|r| r.id.as_str()).unwrap_or(raw_id);
    let node_id = html_escape(rendered_id);
    let source_id =
        rendered
            .and_then(|r| r.source_id.as_deref())
            .or(if in_for { Some(raw_id) } else { None });
    let node_cls = source_id
        .map(|sid| format!(" {}", css_node_class(sid)))
        .unwrap_or_default();
    let source_attr = source_id
        .map(|sid| format!(" data-refinel-source-id=\"{}\"", html_escape(sid)))
        .unwrap_or_default();
    let root_cls = if is_root { " refinel-root" } else { "" };
    let anim_cls = if refinel_core::AnimationSpec::from_view_node(node).is_some() {
        " refinel-animated"
    } else {
        ""
    };
    let anim_attrs = animation_attributes_inline(node);

    match node.kind {
        ViewKind::VStack => {
            let _ = writeln!(
                out,
                "{pad}<div class=\"refinel-vstack{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}>"
            );
            for (idx, child) in node.children.iter().enumerate() {
                let child_ren = rendered.and_then(|r| r.children.get(idx));
                emit_html_node(out, child, child_ren, indent + 1, false, in_for)?;
            }
            let _ = writeln!(out, "{pad}</div>");
        }
        ViewKind::HStack => {
            let _ = writeln!(
                out,
                "{pad}<div class=\"refinel-hstack{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}>"
            );
            for (idx, child) in node.children.iter().enumerate() {
                let child_ren = rendered.and_then(|r| r.children.get(idx));
                emit_html_node(out, child, child_ren, indent + 1, false, in_for)?;
            }
            let _ = writeln!(out, "{pad}</div>");
        }
        ViewKind::Box | ViewKind::ZStack => {
            if node.children.is_empty() {
                let _ = writeln!(
                    out,
                    "{pad}<div class=\"refinel-box{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}></div>"
                );
            } else {
                let _ = writeln!(
                    out,
                    "{pad}<div class=\"refinel-box{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}>"
                );
                for (idx, child) in node.children.iter().enumerate() {
                    let child_ren = rendered.and_then(|r| r.children.get(idx));
                    emit_html_node(out, child, child_ren, indent + 1, false, in_for)?;
                }
                let _ = writeln!(out, "{pad}</div>");
            }
        }
        ViewKind::Text => {
            let initial_text = rendered_prop_string(rendered, "value")
                .or_else(|| match node.prop("value").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            if let Some(icon_name) = prop_icon(node) {
                let svg = lucide_inline_svg(icon_name);
                let _ = writeln!(
                    out,
                    "{pad}<span class=\"refinel-text refinel-has-icon{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}>{svg}<span class=\"refinel-label\">{}</span></span>",
                    html_escape(&initial_text)
                );
            } else {
                let _ = writeln!(
                    out,
                    "{pad}<span class=\"refinel-text{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}>{}</span>",
                    html_escape(&initial_text)
                );
            }
        }
        ViewKind::Button => {
            let initial_label = rendered_prop_string(rendered, "label")
                .or_else(|| match node.prop("label").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            if let Some(icon_name) = prop_icon(node) {
                let svg = lucide_inline_svg(icon_name);
                let _ = writeln!(
                    out,
                    "{pad}<button class=\"refinel-button refinel-has-icon{root_cls}{anim_cls}{node_cls}\" type=\"button\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}>{svg}<span class=\"refinel-label\">{}</span></button>",
                    html_escape(&initial_label)
                );
            } else {
                let _ = writeln!(
                    out,
                    "{pad}<button class=\"refinel-button{root_cls}{anim_cls}{node_cls}\" type=\"button\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}>{}</button>",
                    html_escape(&initial_label)
                );
            }
        }
        ViewKind::TextField => {
            let placeholder = rendered_prop_string(rendered, "placeholder")
                .or_else(|| match node.prop("placeholder").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            let initial_value = rendered_prop_string(rendered, "bind").unwrap_or_default();
            let disabled_attr = if matches!(
                node.prop("disabled").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            ) {
                " disabled"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "{pad}<input class=\"refinel-text-field{root_cls}{anim_cls}{node_cls}\" type=\"text\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs} placeholder=\"{}\" value=\"{}\"{disabled_attr}>",
                html_escape(&placeholder),
                html_escape(&initial_value)
            );
        }
        ViewKind::TextArea => {
            let placeholder = rendered_prop_string(rendered, "placeholder")
                .or_else(|| match node.prop("placeholder").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            let initial_value = rendered_prop_string(rendered, "bind").unwrap_or_default();
            let rows = match node.prop("rows").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => *i,
                _ => 4,
            };
            let disabled_attr = if matches!(
                node.prop("disabled").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            ) {
                " disabled"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "{pad}<textarea class=\"refinel-text-area{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs} rows=\"{rows}\" placeholder=\"{}\"{disabled_attr}>{}</textarea>",
                html_escape(&placeholder),
                html_escape(&initial_value)
            );
        }
        ViewKind::PasswordField => {
            let placeholder = rendered_prop_string(rendered, "placeholder")
                .or_else(|| match node.prop("placeholder").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            let initial_value = rendered_prop_string(rendered, "bind").unwrap_or_default();
            let disabled_attr = if matches!(
                node.prop("disabled").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            ) {
                " disabled"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "{pad}<input class=\"refinel-password-field{root_cls}{anim_cls}{node_cls}\" type=\"password\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs} placeholder=\"{}\" value=\"{}\"{disabled_attr}>",
                html_escape(&placeholder),
                html_escape(&initial_value)
            );
        }
        ViewKind::Image => {
            let src = resolve_static_image_src(node, rendered);
            let alt = rendered_prop_string(rendered, "alt")
                .or_else(|| match node.prop("alt").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "{pad}<img class=\"refinel-image{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs} src=\"{}\" alt=\"{}\">",
                html_escape(&src),
                html_escape(&alt)
            );
        }
        ViewKind::Toggle => {
            let label = rendered_prop_string(rendered, "label")
                .or_else(|| match node.prop("label").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            let checked = rendered_prop_string(rendered, "bind").as_deref() == Some("true");
            let checked_attr = if checked { " checked" } else { "" };
            let disabled_attr = if matches!(
                node.prop("disabled").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            ) {
                " disabled"
            } else {
                ""
            };
            let label_html = if label.is_empty() {
                String::new()
            } else {
                format!("<span class=\"refinel-control-label\">{}</span>", html_escape(&label))
            };
            let _ = writeln!(
                out,
                "{pad}<label class=\"refinel-toggle{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}>{label_html}<input type=\"checkbox\" role=\"switch\" class=\"refinel-toggle-input\"{checked_attr}{disabled_attr}><span class=\"refinel-toggle-track\"><span class=\"refinel-toggle-thumb\"></span></span></label>"
            );
        }
        ViewKind::Checkbox => {
            let label = rendered_prop_string(rendered, "label")
                .or_else(|| match node.prop("label").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            let checked = rendered_prop_string(rendered, "bind").as_deref() == Some("true");
            let checked_attr = if checked { " checked" } else { "" };
            let disabled_attr = if matches!(
                node.prop("disabled").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            ) {
                " disabled"
            } else {
                ""
            };
            let label_html = if label.is_empty() {
                String::new()
            } else {
                format!("<span class=\"refinel-control-label\">{}</span>", html_escape(&label))
            };
            let _ = writeln!(
                out,
                "{pad}<label class=\"refinel-checkbox{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}><input type=\"checkbox\" class=\"refinel-checkbox-input\"{checked_attr}{disabled_attr}>{label_html}</label>"
            );
        }
        ViewKind::Slider => {
            let min = rendered_prop_string(rendered, "min").unwrap_or_else(|| "0".to_string());
            let max = rendered_prop_string(rendered, "max").unwrap_or_else(|| "100".to_string());
            let step = rendered_prop_string(rendered, "step").unwrap_or_else(|| "any".to_string());
            let value = rendered_prop_string(rendered, "bind").unwrap_or_else(|| min.clone());
            let disabled_attr = if matches!(
                node.prop("disabled").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            ) {
                " disabled"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "{pad}<input class=\"refinel-slider{root_cls}{anim_cls}{node_cls}\" type=\"range\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs} min=\"{}\" max=\"{}\" step=\"{}\" value=\"{}\"{disabled_attr}>",
                html_escape(&min),
                html_escape(&max),
                html_escape(&step),
                html_escape(&value)
            );
        }
        ViewKind::Select => {
            let current = rendered_prop_string(rendered, "bind").unwrap_or_default();
            let placeholder = rendered_prop_string(rendered, "placeholder");
            let options = rendered_prop_string_list(rendered, "options");
            let disabled_attr = if matches!(
                node.prop("disabled").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            ) {
                " disabled"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "{pad}<select class=\"refinel-select{root_cls}{anim_cls}{node_cls}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}{disabled_attr}>"
            );
            if let Some(ph) = placeholder {
                let sel = if current.is_empty() { " selected" } else { "" };
                let _ = writeln!(
                    out,
                    "{pad}  <option value=\"\" disabled{sel}>{}</option>",
                    html_escape(&ph)
                );
            }
            for opt in options {
                let sel = if opt == current { " selected" } else { "" };
                let esc = html_escape(&opt);
                let _ = writeln!(out, "{pad}  <option value=\"{esc}\"{sel}>{esc}</option>");
            }
            let _ = writeln!(out, "{pad}</select>");
        }
        ViewKind::DatePicker => {
            let current = rendered_prop_string(rendered, "bind").unwrap_or_default();
            let min_attr = rendered_prop_string(rendered, "min")
                .map(|m| format!(" min=\"{}\"", html_escape(&m)))
                .unwrap_or_default();
            let max_attr = rendered_prop_string(rendered, "max")
                .map(|m| format!(" max=\"{}\"", html_escape(&m)))
                .unwrap_or_default();
            let disabled_attr = if matches!(
                node.prop("disabled").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            ) {
                " disabled"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "{pad}<input class=\"refinel-date-picker{root_cls}{anim_cls}{node_cls}\" type=\"date\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs} value=\"{}\"{min_attr}{max_attr}{disabled_attr}>",
                html_escape(&current)
            );
        }
        ViewKind::Spinner => {
            let _ = writeln!(
                out,
                "{pad}<div class=\"refinel-spinner{root_cls}{anim_cls}{node_cls}\" role=\"status\" aria-label=\"Loading\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}></div>"
            );
        }
        ViewKind::Divider => {
            let orientation = prop_keyword(node, "orientation").unwrap_or("horizontal");
            let _ = writeln!(
                out,
                "{pad}<div class=\"refinel-divider{root_cls}{anim_cls}{node_cls}\" role=\"separator\" aria-orientation=\"{orientation}\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}></div>"
            );
        }
        ViewKind::If => {
            let cond_val = rendered.and_then(|r| r.active_branch).unwrap_or(false);
            let then_hidden = if cond_val { "" } else { " hidden" };
            let else_hidden = if cond_val { " hidden" } else { "" };
            let then_ren = if cond_val {
                rendered.and_then(|r| r.children.first())
            } else {
                None
            };
            let else_ren = if !cond_val {
                rendered.and_then(|r| r.children.first())
            } else {
                None
            };

            let _ = writeln!(
                out,
                "{pad}<div class=\"refinel-if\" data-refinel-id=\"{node_id}\"{source_attr}{anim_attrs}>"
            );
            let _ = writeln!(
                out,
                "{pad}  <div class=\"refinel-branch\" data-refinel-branch=\"then\"{then_hidden}>"
            );
            emit_html_node(
                out,
                &node.children[0],
                then_ren,
                indent + 2,
                is_root,
                in_for,
            )?;
            let _ = writeln!(out, "{pad}  </div>");
            let _ = writeln!(
                out,
                "{pad}  <div class=\"refinel-branch\" data-refinel-branch=\"else\"{else_hidden}>"
            );
            emit_html_node(
                out,
                &node.children[1],
                else_ren,
                indent + 2,
                is_root,
                in_for,
            )?;
            let _ = writeln!(out, "{pad}  </div>");
            let _ = writeln!(out, "{pad}</div>");
        }
        ViewKind::For => {
            let _ = writeln!(
                out,
                "{pad}<div data-refinel-id=\"{node_id}\"{source_attr} data-refinel-kind=\"for\" style=\"display: contents\">"
            );
            if let (Some(body), Some(ren)) = (node.children.first(), rendered) {
                for item_ren in &ren.children {
                    emit_html_node(out, body, Some(item_ren), indent + 1, false, true)?;
                }
            }
            let _ = writeln!(out, "{pad}</div>");
        }
    }

    Ok(())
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

    out.push_str(".refinel-has-icon > .refinel-label:empty {\n");
    out.push_str("  display: none;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-has-icon > .refinel-label {\n");
    out.push_str("  min-width: 0;\n");
    out.push_str("}\n\n");

    out.push_str(".refinel-icon {\n");
    out.push_str("  flex-shrink: 0;\n");
    out.push_str("  display: inline-block;\n");
    out.push_str("  vertical-align: middle;\n");
    out.push_str("}\n\n");

    out.push_str("/* Refinel motion keyframes */\n");
    for preset in AnimationPreset::ALL {
        let keyframes = AnimationSpec::preset_keyframes(preset);
        out.push_str(&animation_keyframes_css(
            &format!("refinel-{}", preset.keyword()),
            &keyframes,
        ));
    }
    let mut custom_keyframes = BTreeMap::new();
    for screen in &app.screens {
        collect_custom_animation_keyframes(&screen.view, &mut custom_keyframes);
    }
    for (name, keyframes) in &custom_keyframes {
        out.push_str(&animation_keyframes_css(name, keyframes));
    }
    out.push_str(".refinel-animated { animation-duration: 340ms; animation-delay: 0ms; animation-timing-function: cubic-bezier(0.33, 1, 0.68, 1); animation-fill-mode: both; }\n");
    for preset in AnimationPreset::ALL {
        let keyword = preset.keyword();
        let _ = writeln!(
            out,
            ".refinel-animated[data-refinel-animate=\"{keyword}\"] {{ animation-name: refinel-{keyword}; }}"
        );
    }
    out.push_str(".refinel-animated[data-refinel-loop=\"infinite\"] { animation-iteration-count: infinite; }\n");
    out.push_str(".refinel-animated[data-refinel-loop=\"alternate\"] { animation-iteration-count: infinite; animation-direction: alternate; }\n");
    out.push_str(".refinel-animated[data-refinel-easing=\"linear\"] { animation-timing-function: linear; }\n");
    out.push_str(".refinel-animated[data-refinel-easing=\"ease-in\"] { animation-timing-function: cubic-bezier(0.64, 0, 0.78, 0); }\n");
    out.push_str(".refinel-animated[data-refinel-easing=\"ease-in-out\"] { animation-timing-function: cubic-bezier(0.65, 0, 0.35, 1); }\n");
    out.push_str(".refinel-animated[data-refinel-easing=\"spring\"] { animation-timing-function: cubic-bezier(0.34, 1.56, 0.64, 1); }\n\n");
    out.push_str("[data-refinel-animate-on]:not(.refinel-animate-playing) { animation-name: none !important; }\n\n");
    out.push_str(".refinel-image { display: block; max-width: 100%; }\n");
    out.push_str(".refinel-toggle { display: inline-flex; align-items: center; gap: 10px; cursor: pointer; user-select: none; }\n");
    out.push_str(".refinel-toggle-input { position: absolute; opacity: 0; width: 0; height: 0; }\n");
    out.push_str(".refinel-toggle-track { position: relative; display: inline-flex; align-items: center; width: 44px; height: 24px; border-radius: 999px; background: rgba(128,128,128,0.28); transition: background 0.18s ease; flex-shrink: 0; }\n");
    out.push_str(".refinel-toggle-thumb { position: absolute; left: 2px; width: 20px; height: 20px; border-radius: 999px; background: #fff; box-shadow: 0 1px 3px rgba(0,0,0,0.25); transition: transform 0.18s ease; }\n");
    out.push_str(".refinel-toggle-input:checked + .refinel-toggle-track { background: var(--refinel-accent, #2563EB); }\n");
    out.push_str(".refinel-toggle-input:checked + .refinel-toggle-track .refinel-toggle-thumb { transform: translateX(20px); }\n");
    out.push_str(".refinel-checkbox { display: inline-flex; align-items: center; gap: 8px; cursor: pointer; user-select: none; }\n");
    out.push_str(".refinel-checkbox-input { width: 18px; height: 18px; accent-color: var(--refinel-accent, #2563EB); cursor: pointer; }\n");
    out.push_str(".refinel-slider { width: 100%; accent-color: var(--refinel-accent, #2563EB); cursor: pointer; }\n");
    out.push_str(".refinel-select, .refinel-date-picker, .refinel-text-area, .refinel-password-field { border: none; outline: none; font: inherit; background: rgba(128,128,128,0.1); border-radius: 8px; width: 100%; max-width: 100%; }\n");
    out.push_str(".refinel-text-area { resize: vertical; }\n");
    out.push_str("@keyframes refinel-spin { to { transform: rotate(360deg); } }\n");
    out.push_str(".refinel-spinner { display: inline-block; border-radius: 50%; border-style: solid; border-color: rgba(128,128,128,0.22); border-top-color: var(--refinel-spinner-color, #2563EB); animation: refinel-spin 0.85s linear infinite; flex-shrink: 0; }\n");
    out.push_str(".refinel-divider { flex-shrink: 0; }\n\n");

    let multi_screen = app.screens.len() > 1;
    for screen in &app.screens {
        emit_css_node(
            &mut out,
            app,
            &screen.name,
            multi_screen,
            &screen.view,
            true,
            false,
            None,
        )?;
    }

    Ok(out)
}

fn css_node_class(node_id: &str) -> String {
    let mut out = String::from("refinel-node-");
    for ch in node_id.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

fn css_selector(screen_name: &str, multi_screen: bool, node_id: &str, in_for: bool) -> String {
    let target = if in_for {
        format!(".{}", css_node_class(node_id))
    } else {
        format!("[data-refinel-id=\"{}\"]", css_attr_escape(node_id))
    };
    if multi_screen {
        format!(
            "[data-refinel-screen=\"{}\"] {target}",
            css_attr_escape(screen_name)
        )
    } else {
        target
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_css_node(
    out: &mut String,
    app: &App,
    screen_name: &str,
    multi_screen: bool,
    node: &ViewNode,
    is_root: bool,
    in_for: bool,
    parent_stack: Option<ViewKind>,
) -> Result<(), CompileError> {
    let node_id = node.id.as_deref().unwrap_or("");
    let selector = css_selector(screen_name, multi_screen, node_id, in_for);

    match node.kind {
        ViewKind::VStack => {
            let anchor = AlignAnchor::from_keyword(prop_keyword(node, "align"));
            let gap = emit_css_dimension_prop(app, node.prop("gap"))?
                .unwrap_or_else(|| "0px".to_string());
            let padding = emit_css_dimension_prop(app, node.prop("padding"))?
                .unwrap_or_else(|| "0px".to_string());
            let margin = emit_css_dimension_prop(app, node.prop("margin"))?
                .unwrap_or_else(|| "0px".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            out.push_str("  display: flex;\n");
            out.push_str("  flex-direction: column;\n");
            let _ = writeln!(
                out,
                "  align-items: {};",
                css_flex_align(anchor.horizontal)
            );
            let _ = writeln!(
                out,
                "  justify-content: {};",
                css_flex_align(anchor.vertical)
            );
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            let _ = writeln!(out, "  gap: {gap};");
            let _ = writeln!(out, "  padding: {padding};");
            let _ = writeln!(out, "  margin: {margin};");
            emit_css_box_props(out, app, node, is_root, parent_stack)?;
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");

            for child in &node.children {
                emit_css_node(
                    out,
                    app,
                    screen_name,
                    multi_screen,
                    child,
                    false,
                    in_for,
                    Some(ViewKind::VStack),
                )?;
            }
        }
        ViewKind::HStack => {
            let anchor = AlignAnchor::from_keyword(prop_keyword(node, "align"));
            let gap = emit_css_dimension_prop(app, node.prop("gap"))?
                .unwrap_or_else(|| "0px".to_string());
            let padding = emit_css_dimension_prop(app, node.prop("padding"))?
                .unwrap_or_else(|| "0px".to_string());
            let margin = emit_css_dimension_prop(app, node.prop("margin"))?
                .unwrap_or_else(|| "0px".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            out.push_str("  display: flex;\n");
            out.push_str("  flex-direction: row;\n");
            let _ = writeln!(
                out,
                "  align-items: {};",
                css_flex_align(anchor.vertical)
            );
            let _ = writeln!(
                out,
                "  justify-content: {};",
                css_flex_align(anchor.horizontal)
            );
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            let _ = writeln!(out, "  gap: {gap};");
            let _ = writeln!(out, "  padding: {padding};");
            let _ = writeln!(out, "  margin: {margin};");
            emit_css_box_props(out, app, node, is_root, parent_stack)?;
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");

            for child in &node.children {
                emit_css_node(
                    out,
                    app,
                    screen_name,
                    multi_screen,
                    child,
                    false,
                    in_for,
                    Some(ViewKind::HStack),
                )?;
            }
        }
        ViewKind::Box | ViewKind::ZStack => {
            let padding = emit_css_dimension_prop(app, node.prop("padding"))?
                .unwrap_or_else(|| "0px".to_string());
            let margin = emit_css_dimension_prop(app, node.prop("margin"))?
                .unwrap_or_else(|| "0px".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            out.push_str("  display: grid;\n");
            emit_css_box_align(out, prop_keyword(node, "align"));
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            let _ = writeln!(out, "  padding: {padding};");
            let _ = writeln!(out, "  margin: {margin};");
            emit_css_box_props(out, app, node, is_root, parent_stack)?;
            if !is_root && is_zero_height(node) {
                out.push_str("  overflow: hidden;\n");
            }
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");

            for child in &node.children {
                emit_css_node(
                    out,
                    app,
                    screen_name,
                    multi_screen,
                    child,
                    false,
                    in_for,
                    None,
                )?;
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
            match TextWrap::from_node(node) {
                TextWrap::Wrap => {}
                TextWrap::NoWrap => {
                    out.push_str("  white-space: nowrap;\n");
                }
                TextWrap::Ellipsis => {
                    out.push_str("  white-space: nowrap;\n");
                    out.push_str("  overflow: hidden;\n");
                    out.push_str("  text-overflow: ellipsis;\n");
                    out.push_str("  max-width: 100%;\n");
                }
            }
            if let Some(pad) = emit_css_dimension_prop(app, node.prop("padding"))? {
                let _ = writeln!(out, "  padding: {pad};");
            }
            if let Some(margin) = emit_css_dimension_prop(app, node.prop("margin"))? {
                let _ = writeln!(out, "  margin: {margin};");
            }
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
                out.push_str("  display: grid;\n");
                out.push_str("  place-items: center;\n");
            }
            emit_css_box_props(out, app, node, is_root, parent_stack)?;
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");
            if TextWrap::from_node(node) == TextWrap::Ellipsis && prop_icon(node).is_some() {
                let _ = writeln!(out, "\n{selector} > .refinel-label {{");
                out.push_str("  min-width: 0;\n");
                out.push_str("  overflow: hidden;\n");
                out.push_str("  text-overflow: ellipsis;\n");
                out.push_str("  white-space: nowrap;\n");
                out.push_str("}\n");
            }
        }
        ViewKind::Button => {
            let font_family = emit_css_font_family(node);
            let font_size = emit_css_dimension_prop(app, node.prop("size"))?
                .unwrap_or_else(|| "16px".to_string());
            let font_weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            let color = emit_css_color_prop(app, node.prop("color"))?
                .unwrap_or_else(|| "var(--refinel-default-text)".to_string());
            let is_icon_only = prop_icon(node).is_some()
                && matches!(
                    node.prop("label").map(|p| &p.value),
                    Some(PropValue::Literal(LiteralValue::Str(s))) if s.is_empty()
                );
            let has_explicit_size =
                !is_root && (node.prop("width").is_some() || node.prop("height").is_some());
            let padding = match emit_css_dimension_prop(app, node.prop("padding"))? {
                Some(p) => p,
                None if is_icon_only && has_explicit_size => "0px".to_string(),
                None if is_icon_only => "10px".to_string(),
                None => "10px 16px".to_string(),
            };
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
            if let Some(margin) = emit_css_dimension_prop(app, node.prop("margin"))? {
                let _ = writeln!(out, "  margin: {margin};");
            }
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            emit_css_dimensions_and_bg(out, app, node, is_root, parent_stack)?;
            let _ = writeln!(out, "  border-radius: {radius};");
            emit_css_shadow_props(out, app, node)?;
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");
        }
        ViewKind::TextField | ViewKind::TextArea | ViewKind::PasswordField | ViewKind::Select
        | ViewKind::DatePicker => {
            let font_family = emit_css_font_family(node);
            let font_size = emit_css_dimension_prop(app, node.prop("size"))?
                .unwrap_or_else(|| "16px".to_string());
            let font_weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let color = emit_css_color_prop(app, node.prop("color"))?
                .unwrap_or_else(|| "var(--refinel-default-text)".to_string());
            let padding = emit_css_dimension_prop(app, node.prop("padding"))?
                .unwrap_or_else(|| "10px 12px".to_string());
            let radius = emit_css_dimension_prop(app, node.prop("radius"))?
                .unwrap_or_else(|| "8px".to_string());

            let _ = writeln!(out, "\n{selector} {{");
            let _ = writeln!(out, "  font-family: {font_family};");
            let _ = writeln!(out, "  font-size: {font_size};");
            let _ = writeln!(out, "  font-weight: {font_weight};");
            let _ = writeln!(out, "  color: {color};");
            if let Some(accent) = emit_css_color_prop(app, node.prop("accent"))? {
                let _ = writeln!(out, "  --refinel-accent: {accent};");
                let _ = writeln!(out, "  accent-color: {accent};");
            }
            if let Some(align_kw) = prop_keyword(node, "align") {
                let _ = writeln!(out, "  text-align: {};", css_text_align(align_kw));
            }
            let _ = writeln!(out, "  padding: {padding};");
            if let Some(margin) = emit_css_dimension_prop(app, node.prop("margin"))? {
                let _ = writeln!(out, "  margin: {margin};");
            }
            if is_root {
                out.push_str("  min-height: 100vh;\n");
                out.push_str("  width: 100%;\n");
            }
            emit_css_dimensions_and_bg(out, app, node, is_root, parent_stack)?;
            let _ = writeln!(out, "  border-radius: {radius};");
            emit_css_shadow_props(out, app, node)?;
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");
        }
        ViewKind::Image => {
            let fit = match prop_keyword(node, "fit") {
                Some("contain") => "contain",
                Some("fill") => "fill",
                _ => "cover",
            };
            let radius = emit_css_dimension_prop(app, node.prop("radius"))?
                .unwrap_or_else(|| "0px".to_string());
            let _ = writeln!(out, "\n{selector} {{");
            let _ = writeln!(out, "  object-fit: {fit};");
            if let Some(padding) = emit_css_dimension_prop(app, node.prop("padding"))? {
                let _ = writeln!(out, "  padding: {padding};");
            }
            if let Some(margin) = emit_css_dimension_prop(app, node.prop("margin"))? {
                let _ = writeln!(out, "  margin: {margin};");
            }
            emit_css_dimensions_and_bg(out, app, node, is_root, parent_stack)?;
            let _ = writeln!(out, "  border-radius: {radius};");
            emit_css_shadow_props(out, app, node)?;
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");
        }
        ViewKind::Toggle | ViewKind::Checkbox => {
            let font_family = emit_css_font_family(node);
            let font_size = emit_css_dimension_prop(app, node.prop("size"))?
                .unwrap_or_else(|| "15px".to_string());
            let font_weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let color = emit_css_color_prop(app, node.prop("color"))?
                .unwrap_or_else(|| "var(--refinel-default-text)".to_string());
            let _ = writeln!(out, "\n{selector} {{");
            let _ = writeln!(out, "  font-family: {font_family};");
            let _ = writeln!(out, "  font-size: {font_size};");
            let _ = writeln!(out, "  font-weight: {font_weight};");
            let _ = writeln!(out, "  color: {color};");
            if let Some(accent) = emit_css_color_prop(app, node.prop("accent"))? {
                let _ = writeln!(out, "  --refinel-accent: {accent};");
            }
            if let Some(padding) = emit_css_dimension_prop(app, node.prop("padding"))? {
                let _ = writeln!(out, "  padding: {padding};");
            }
            if let Some(margin) = emit_css_dimension_prop(app, node.prop("margin"))? {
                let _ = writeln!(out, "  margin: {margin};");
            }
            emit_css_dimensions_and_bg(out, app, node, is_root, parent_stack)?;
            if let Some(radius) = emit_css_dimension_prop(app, node.prop("radius"))? {
                let _ = writeln!(out, "  border-radius: {radius};");
            }
            emit_css_shadow_props(out, app, node)?;
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");
        }
        ViewKind::Slider => {
            let _ = writeln!(out, "\n{selector} {{");
            if let Some(accent) = emit_css_color_prop(app, node.prop("accent"))?
                .or(emit_css_color_prop(app, node.prop("color"))?)
            {
                let _ = writeln!(out, "  --refinel-accent: {accent};");
                let _ = writeln!(out, "  accent-color: {accent};");
            }
            if let Some(padding) = emit_css_dimension_prop(app, node.prop("padding"))? {
                let _ = writeln!(out, "  padding: {padding};");
            }
            if let Some(margin) = emit_css_dimension_prop(app, node.prop("margin"))? {
                let _ = writeln!(out, "  margin: {margin};");
            }
            emit_css_dimensions_and_bg(out, app, node, is_root, parent_stack)?;
            emit_css_shadow_props(out, app, node)?;
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");
        }
        ViewKind::Spinner => {
            let dim = emit_css_dimension_prop(app, node.prop("size"))?
                .unwrap_or_else(|| "24px".to_string());
            let _ = writeln!(out, "\n{selector} {{");
            let _ = writeln!(out, "  width: {dim};");
            let _ = writeln!(out, "  height: {dim};");
            let _ = writeln!(out, "  border-width: max(2px, calc({dim} * 0.11));");
            if let Some(color) = emit_css_color_prop(app, node.prop("color"))? {
                let _ = writeln!(out, "  --refinel-spinner-color: {color};");
            }
            if let Some(margin) = emit_css_dimension_prop(app, node.prop("margin"))? {
                let _ = writeln!(out, "  margin: {margin};");
            }
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");
        }
        ViewKind::Divider => {
            let vertical = prop_keyword(node, "orientation") == Some("vertical");
            let thickness = emit_css_dimension_prop(app, node.prop("thickness"))?
                .unwrap_or_else(|| "1px".to_string());
            let color = emit_css_color_prop(app, node.prop("color"))?
                .unwrap_or_else(|| "rgba(128, 128, 128, 0.25)".to_string());
            let _ = writeln!(out, "\n{selector} {{");
            let _ = writeln!(out, "  background-color: {color};");
            if vertical {
                let _ = writeln!(out, "  width: {thickness};");
                let _ = writeln!(out, "  align-self: stretch;");
                let _ = writeln!(out, "  min-height: 20px;");
            } else {
                let _ = writeln!(out, "  height: {thickness};");
                let _ = writeln!(out, "  width: 100%;");
            }
            if let Some(margin) = emit_css_dimension_prop(app, node.prop("margin"))? {
                let _ = writeln!(out, "  margin: {margin};");
            }
            emit_css_dimensions_and_bg(out, app, node, is_root, parent_stack)?;
            emit_css_animation_declarations(out, node);
            out.push_str("}\n");
        }
        ViewKind::If => {
            for child in &node.children {
                emit_css_node(
                    out,
                    app,
                    screen_name,
                    multi_screen,
                    child,
                    is_root,
                    in_for,
                    parent_stack,
                )?;
            }
        }
        ViewKind::For => {
            for child in &node.children {
                emit_css_node(
                    out,
                    app,
                    screen_name,
                    multi_screen,
                    child,
                    false,
                    true,
                    parent_stack,
                )?;
            }
        }
    }

    Ok(())
}

fn emit_css_box_align(out: &mut String, align: Option<&str>) {
    let anchor = AlignAnchor::from_keyword(align);
    let _ = writeln!(out, "  align-items: {};", css_grid_align(anchor.vertical));
    let _ = writeln!(
        out,
        "  justify-items: {};",
        css_grid_align(anchor.horizontal)
    );
}

fn css_flex_align(align: refinel_core::AxisAlign) -> &'static str {
    match align {
        refinel_core::AxisAlign::Start => "flex-start",
        refinel_core::AxisAlign::Center => "center",
        refinel_core::AxisAlign::End => "flex-end",
    }
}

fn css_grid_align(align: refinel_core::AxisAlign) -> &'static str {
    match align {
        refinel_core::AxisAlign::Start => "start",
        refinel_core::AxisAlign::Center => "center",
        refinel_core::AxisAlign::End => "end",
    }
}

fn emit_css_dimensions_and_bg(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    is_root: bool,
    parent_stack: Option<ViewKind>,
) -> Result<(), CompileError> {
    if !is_root {
        let width_fill = node.prop("width").is_some_and(|p| p.is_fill());
        let height_fill = node.prop("height").is_some_and(|p| p.is_fill());
        let has_fixed_width = node.prop("width").is_some() && !width_fill;
        let has_fixed_height = node.prop("height").is_some() && !height_fill;
        if width_fill {
            match parent_stack {
                Some(ViewKind::HStack) => {
                    out.push_str("  flex-grow: 1;\n");
                    out.push_str("  flex-basis: 0;\n");
                    out.push_str("  min-width: 0;\n");
                }
                _ => {
                    out.push_str("  width: 100%;\n");
                    if parent_stack.is_none() {
                        out.push_str("  justify-self: stretch;\n");
                    }
                }
            }
        } else if let Some(w) = emit_css_dimension_prop(app, node.prop("width"))? {
            let _ = writeln!(out, "  width: {w};");
        }
        if height_fill {
            match parent_stack {
                Some(ViewKind::VStack) => {
                    out.push_str("  flex-grow: 1;\n");
                    out.push_str("  flex-basis: 0;\n");
                    out.push_str("  min-height: 0;\n");
                }
                _ => {
                    out.push_str("  height: 100%;\n");
                    if parent_stack.is_none() {
                        out.push_str("  align-self: stretch;\n");
                    }
                }
            }
        } else if let Some(h) = emit_css_dimension_prop(app, node.prop("height"))? {
            let _ = writeln!(out, "  height: {h};");
        }
        let prevent_shrink = match parent_stack {
            Some(ViewKind::HStack) => node.kind == ViewKind::Button || has_fixed_width,
            Some(ViewKind::VStack) => {
                node.kind == ViewKind::Button || has_fixed_height
            }
            _ => false,
        };
        if prevent_shrink {
            out.push_str("  flex-shrink: 0;\n");
        }
    }
    if let Some(bg) = emit_css_color_prop(app, node.prop("bg"))? {
        let _ = writeln!(out, "  background: {bg};");
    }
    if node.prop("border").is_some() {
        let width = emit_css_dimension_prop(app, node.prop("border"))?
            .unwrap_or_else(|| "0px".to_string());
        let color = emit_css_color_prop(app, node.prop("border-color"))?
            .unwrap_or_else(|| "var(--refinel-default-text)".to_string());
        let _ = writeln!(out, "  border: {width} solid {color};");
    }
    Ok(())
}

fn emit_css_box_props(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    is_root: bool,
    parent_stack: Option<ViewKind>,
) -> Result<(), CompileError> {
    emit_css_dimensions_and_bg(out, app, node, is_root, parent_stack)?;
    if let Some(rad) = emit_css_dimension_prop(app, node.prop("radius"))? {
        let _ = writeln!(out, "  border-radius: {rad};");
    }
    emit_css_shadow_props(out, app, node)?;
    Ok(())
}

fn emit_css_shadow_props(
    out: &mut String,
    app: &App,
    node: &ViewNode,
) -> Result<(), CompileError> {
    let Some(prop) = node.prop("shadow") else {
        return Ok(());
    };
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => {
            emit_css_shadow_decl(out, *i as f64);
        }
        PropValue::Literal(LiteralValue::Float(f)) => {
            emit_css_shadow_decl(out, *f);
        }
        PropValue::Expr { .. } => {}
        _ => {
            return Err(CompileError::Internal(
                "invalid shadow property value".to_string(),
            ));
        }
    }
    let _ = app;
    Ok(())
}

fn emit_css_shadow_decl(out: &mut String, strength: f64) {
    let alpha = refinel_core::shadow_alpha(strength);
    if alpha <= 0.0 {
        return;
    }
    let _ = writeln!(
        out,
        "  box-shadow: 0 {}px {}px rgba(0, 0, 0, {});",
        format_number(refinel_core::SHADOW_OFFSET_Y),
        format_number(refinel_core::SHADOW_BLUR_RADIUS),
        format_number(alpha)
    );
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
                return Err(CompileError::Internal(format!(
                    "unknown color token '{raw}'"
                )));
            }
            Ok(Some(format!(
                "var(--refinel-color-{})",
                css_token_slug(name)
            )))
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
        PropValue::Literal(LiteralValue::Percent(p)) => {
            Ok(Some(format!("{}%", format_number(*p))))
        }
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
        "leading" | "left" => "left",
        "trailing" | "right" => "right",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputControlKind {
    Text,
    BoolCheck,
    Number,
    Select,
    Date,
}

#[derive(Debug, Clone)]
enum BindingTarget<'a> {
    TextContent {
        expr: &'a Expr,
        has_icon: bool,
    },
    ButtonLabel {
        expr: &'a Expr,
        has_icon: bool,
    },
    InputPlaceholder(&'a Expr),
    InputBind {
        state_name: &'a str,
        kind: InputControlKind,
    },
    ImageSrc(&'a Expr),
    IfCondition(&'a Expr),
    StylePx {
        css_prop: &'static str,
        expr: &'a Expr,
    },
    StyleShadow {
        expr: &'a Expr,
    },
}

#[derive(Debug, Clone)]
struct ReactiveBinding<'a> {
    node_id: &'a str,
    deps: BTreeSet<String>,
    target: BindingTarget<'a>,
}

struct TapWiring<'a> {
    node_id: &'a str,
    action: Option<(&'a str, &'a [Expr])>,
    animation_targets: Vec<String>,
}

struct InputWiring<'a> {
    node_id: &'a str,
    state_name: &'a str,
    kind: InputControlKind,
    on_submit: Option<(&'a str, &'a [Expr])>,
    on_change: Option<(&'a str, &'a [Expr])>,
    animation_targets: Vec<String>,
    change_animation_targets: Vec<String>,
}

struct ForLoopWiring<'a> {
    node: &'a ViewNode,
    node_id: &'a str,
    fn_name: String,
    deps: BTreeSet<String>,
}

#[derive(Clone, Copy)]
struct JsEmitCtx<'a> {
    app: &'a App,
    screen: &'a Screen,
    actions: &'a HashMap<&'a str, &'a ActionDecl>,
}

fn collect_expr_state_deps(
    expr: &Expr,
    state_names: &HashSet<&str>,
    shadowed: &HashSet<&str>,
    deps: &mut BTreeSet<String>,
) {
    match expr {
        Expr::Var(name, _) => {
            if state_names.contains(name.as_str()) && !shadowed.contains(name.as_str()) {
                deps.insert(name.clone());
            }
        }
        Expr::Unary { expr, .. }
        | Expr::FieldAccess { target: expr, .. }
        | Expr::Some(expr, _)
        | Expr::Ok(expr, _)
        | Expr::Err(expr, _) => collect_expr_state_deps(expr, state_names, shadowed, deps),
        Expr::Binary { left, right, .. } => {
            collect_expr_state_deps(left, state_names, shadowed, deps);
            collect_expr_state_deps(right, state_names, shadowed, deps);
        }
        Expr::StrConcat { args, .. }
        | Expr::CallCapability { args, .. }
        | Expr::Call { args, .. } => {
            for arg in args {
                collect_expr_state_deps(arg, state_names, shadowed, deps);
            }
        }
        Expr::ListLiteral { items, .. } => {
            for item in items {
                collect_expr_state_deps(item, state_names, shadowed, deps);
            }
        }
        Expr::RecordConstruct { fields, .. } => {
            for f in fields {
                collect_expr_state_deps(&f.value, state_names, shadowed, deps);
            }
        }
        Expr::RecordUpdate { base, updates, .. } => {
            collect_expr_state_deps(base, state_names, shadowed, deps);
            for u in updates {
                collect_expr_state_deps(&u.value, state_names, shadowed, deps);
            }
        }
        Expr::EnumConstruct { payload, .. } => {
            if let Some(p) = payload {
                collect_expr_state_deps(p, state_names, shadowed, deps);
            }
        }
        Expr::Let { bindings, body, .. } => {
            let mut local = shadowed.clone();
            for b in bindings {
                collect_expr_state_deps(&b.value, state_names, &local, deps);
                local.insert(b.name.as_str());
            }
            collect_expr_state_deps(body, state_names, &local, deps);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_state_deps(scrutinee, state_names, shadowed, deps);
            for arm in arms {
                let mut arm_shadow = shadowed.clone();
                if let Some(b) = pattern_binding_name(&arm.pattern) {
                    arm_shadow.insert(b);
                }
                collect_expr_state_deps(&arm.body, state_names, &arm_shadow, deps);
            }
        }
        Expr::Lambda { params, body, .. } => {
            let mut lam_shadow = shadowed.clone();
            for p in params {
                lam_shadow.insert(p.name.as_str());
            }
            collect_expr_state_deps(body, state_names, &lam_shadow, deps);
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_state_deps(cond, state_names, shadowed, deps);
            collect_expr_state_deps(then_expr, state_names, shadowed, deps);
            collect_expr_state_deps(else_expr, state_names, shadowed, deps);
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::None { .. } => {}
    }
}

fn pattern_binding_name(pattern: &Pattern) -> Option<&str> {
    match pattern {
        Pattern::Binding(name, _) => Some(name.as_str()),
        Pattern::Some { inner, .. } | Pattern::Ok { inner, .. } | Pattern::Err { inner, .. } => {
            inner.binding_name()
        }
        Pattern::EnumVariant {
            payload: Some(inner),
            ..
        } => inner.binding_name(),
        _ => None,
    }
}

fn collect_subtree_state_deps<'a>(
    node: &'a ViewNode,
    state_names: &HashSet<&str>,
    shadowed: &HashSet<&'a str>,
    deps: &mut BTreeSet<String>,
) {
    for prop in &node.props {
        match &prop.value {
            PropValue::Expr { expr, .. } => {
                collect_expr_state_deps(expr, state_names, shadowed, deps);
            }
            PropValue::StateBind { name } if state_names.contains(name.as_str()) => {
                deps.insert(name.clone());
            }
            _ => {}
        }
    }
    if let Some(cond) = &node.condition {
        collect_expr_state_deps(cond, state_names, shadowed, deps);
    }
    if let Some(for_loop) = &node.for_loop {
        collect_expr_state_deps(&for_loop.items, state_names, shadowed, deps);
        let mut loop_shadowed = shadowed.clone();
        loop_shadowed.insert(for_loop.item_name.as_str());
        if let Some(key_expr) = &for_loop.key {
            collect_expr_state_deps(key_expr, state_names, &loop_shadowed, deps);
        }
        for child in &node.children {
            collect_subtree_state_deps(child, state_names, &loop_shadowed, deps);
        }
    } else {
        for child in &node.children {
            collect_subtree_state_deps(child, state_names, shadowed, deps);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_view_analysis<'a>(
    view_root: &'a ViewNode,
    node: &'a ViewNode,
    is_root: bool,
    state_names: &HashSet<&str>,
    bindings: &mut Vec<ReactiveBinding<'a>>,
    taps: &mut Vec<TapWiring<'a>>,
    inputs: &mut Vec<InputWiring<'a>>,
    for_loops: &mut Vec<ForLoopWiring<'a>>,
) {
    let node_id = node.id.as_deref().unwrap_or("");

    if node.kind == ViewKind::For {
        let mut deps = BTreeSet::new();
        collect_subtree_state_deps(node, state_names, &HashSet::new(), &mut deps);
        let fn_name = format!("renderFor_{}_{}", for_loops.len(), raw_camel_ident(node_id));
        for_loops.push(ForLoopWiring {
            node,
            node_id,
            fn_name,
            deps,
        });
        return;
    }

    // Dynamic dimension expression props
    for (prop_name, css_prop) in [
        ("width", "width"),
        ("height", "height"),
        ("padding", "padding"),
        ("margin", "margin"),
        ("gap", "gap"),
        ("radius", "borderRadius"),
        ("border", "borderWidth"),
        ("size", "fontSize"),
    ] {
        if is_root && matches!(prop_name, "width" | "height") {
            continue;
        }
        if let Some(p) = node.prop(prop_name)
            && let PropValue::Expr { expr, .. } = &p.value
        {
            let mut deps = BTreeSet::new();
            collect_expr_state_deps(expr, state_names, &HashSet::new(), &mut deps);
            bindings.push(ReactiveBinding {
                node_id,
                deps,
                target: BindingTarget::StylePx { css_prop, expr },
            });
        }
    }

    if let Some(p) = node.prop("shadow")
        && let PropValue::Expr { expr, .. } = &p.value
    {
        let mut deps = BTreeSet::new();
        collect_expr_state_deps(expr, state_names, &HashSet::new(), &mut deps);
        bindings.push(ReactiveBinding {
            node_id,
            deps,
            target: BindingTarget::StyleShadow { expr },
        });
    }

    match node.kind {
        ViewKind::Text => {
            if let Some(p) = node.prop("value")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let mut deps = BTreeSet::new();
                collect_expr_state_deps(expr, state_names, &HashSet::new(), &mut deps);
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
                collect_expr_state_deps(expr, state_names, &HashSet::new(), &mut deps);
                bindings.push(ReactiveBinding {
                    node_id,
                    deps,
                    target: BindingTarget::ButtonLabel {
                        expr,
                        has_icon: prop_icon(node).is_some(),
                    },
                });
            }
            let action = node.prop("on-tap").and_then(|tap| match &tap.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            let animation_targets =
                refinel_core::collect_animation_trigger_targets(view_root, "tap", node_id);
            if action.is_some() || !animation_targets.is_empty() {
                taps.push(TapWiring {
                    node_id,
                    action,
                    animation_targets,
                });
            }
        }
        ViewKind::TextField | ViewKind::TextArea | ViewKind::PasswordField => {
            if let Some(p) = node.prop("placeholder")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let mut deps = BTreeSet::new();
                collect_expr_state_deps(expr, state_names, &HashSet::new(), &mut deps);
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
                        kind: InputControlKind::Text,
                    },
                });
                let on_submit = if node.kind == ViewKind::TextArea {
                    None
                } else {
                    node.prop("on-submit").and_then(|s| match &s.value {
                        PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                        _ => None,
                    })
                };
                let animation_targets = if node.kind == ViewKind::TextArea {
                    Vec::new()
                } else {
                    refinel_core::collect_animation_trigger_targets(view_root, "submit", node_id)
                };
                inputs.push(InputWiring {
                    node_id,
                    state_name: name.as_str(),
                    kind: InputControlKind::Text,
                    on_submit,
                    on_change: None,
                    animation_targets,
                    change_animation_targets: Vec::new(),
                });
            }
        }
        ViewKind::Toggle | ViewKind::Checkbox | ViewKind::Slider | ViewKind::Select
        | ViewKind::DatePicker => {
            let kind = match node.kind {
                ViewKind::Toggle | ViewKind::Checkbox => InputControlKind::BoolCheck,
                ViewKind::Slider => InputControlKind::Number,
                ViewKind::Select => InputControlKind::Select,
                _ => InputControlKind::Date,
            };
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
                        kind,
                    },
                });
                let on_change = node.prop("on-change").and_then(|s| match &s.value {
                    PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                    _ => None,
                });
                let change_animation_targets = refinel_core::collect_animation_trigger_targets(
                    view_root,
                    "change",
                    node_id,
                );
                inputs.push(InputWiring {
                    node_id,
                    state_name: name.as_str(),
                    kind,
                    on_submit: None,
                    on_change,
                    animation_targets: Vec::new(),
                    change_animation_targets,
                });
            }
        }
        ViewKind::Image => {
            if let Some(p) = node.prop("src")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let mut deps = BTreeSet::new();
                collect_expr_state_deps(expr, state_names, &HashSet::new(), &mut deps);
                bindings.push(ReactiveBinding {
                    node_id,
                    deps,
                    target: BindingTarget::ImageSrc(expr),
                });
            }
        }
        ViewKind::Spinner | ViewKind::Divider => {}
        ViewKind::If => {
            if let Some(cond) = &node.condition {
                let mut deps = BTreeSet::new();
                collect_expr_state_deps(cond, state_names, &HashSet::new(), &mut deps);
                bindings.push(ReactiveBinding {
                    node_id,
                    deps,
                    target: BindingTarget::IfCondition(cond),
                });
            }
        }
        ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Box | ViewKind::For => {}
    }

    let child_is_root = is_root && node.kind == ViewKind::If;
    for child in &node.children {
        collect_view_analysis(
            view_root,
            child,
            child_is_root,
            state_names,
            bindings,
            taps,
            inputs,
            for_loops,
        );
    }
}

fn emit_js_pure_runtime(out: &mut String) {
    out.push_str("function refinelEq(a, b) {\n");
    out.push_str("  if (a === b) return true;\n");
    out.push_str("  if (a === null || b === null || typeof a !== \"object\" || typeof b !== \"object\") return false;\n");
    out.push_str("  if (Array.isArray(a) || Array.isArray(b)) {\n");
    out.push_str(
        "    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;\n",
    );
    out.push_str(
        "    for (let i = 0; i < a.length; i++) if (!refinelEq(a[i], b[i])) return false;\n",
    );
    out.push_str("    return true;\n");
    out.push_str("  }\n");
    out.push_str("  const ka = Object.keys(a);\n");
    out.push_str("  const kb = Object.keys(b);\n");
    out.push_str("  if (ka.length !== kb.length) return false;\n");
    out.push_str("  for (const k of ka) if (!Object.prototype.hasOwnProperty.call(b, k) || !refinelEq(a[k], b[k])) return false;\n");
    out.push_str("  return true;\n");
    out.push_str("}\n\n");

    out.push_str("function refinelCmp(a, b) {\n");
    out.push_str("  if (typeof a === \"boolean\" && typeof b === \"boolean\") return (a ? 1 : 0) - (b ? 1 : 0);\n");
    out.push_str("  if (a < b) return -1;\n");
    out.push_str("  if (a > b) return 1;\n");
    out.push_str("  return 0;\n");
    out.push_str("}\n\n");

    out.push_str("function refinelSortBy(items, keyFn) {\n");
    out.push_str("  return items.map((item, idx) => ({ item, idx, key: keyFn(item) }))\n");
    out.push_str("    .sort((a, b) => refinelCmp(a.key, b.key) || (a.idx - b.idx))\n");
    out.push_str("    .map((entry) => entry.item);\n");
    out.push_str("}\n\n");

    out.push_str("function refinelSortByDesc(items, keyFn) {\n");
    out.push_str("  return items.map((item, idx) => ({ item, idx, key: keyFn(item) }))\n");
    out.push_str("    .sort((a, b) => refinelCmp(b.key, a.key) || (a.idx - b.idx))\n");
    out.push_str("    .map((entry) => entry.item);\n");
    out.push_str("}\n\n");

    out.push_str("function refinelParseInt(raw) {\n");
    out.push_str("  const t = String(raw).trim();\n");
    out.push_str("  if (/^[+-]?\\d+$/.test(t)) {\n");
    out.push_str("    const n = Number(t);\n");
    out.push_str("    if (Number.isSafeInteger(n)) return { ok: true, value: n };\n");
    out.push_str("  }\n");
    out.push_str("  return { ok: false, error: `invalid integer: ${t}` };\n");
    out.push_str("}\n\n");

    out.push_str("function refinelParseFloat(raw) {\n");
    out.push_str("  const t = String(raw).trim();\n");
    out.push_str("  if (t.length > 0) {\n");
    out.push_str("    const n = Number(t);\n");
    out.push_str("    if (Number.isFinite(n)) return { ok: true, value: n };\n");
    out.push_str("  }\n");
    out.push_str("  return { ok: false, error: `invalid float: ${t}` };\n");
    out.push_str("}\n\n");

    out.push_str("function refinelNth(items, idx) {\n");
    out.push_str("  return idx >= 0 && idx < items.length ? { some: true, value: items[idx] } : { some: false };\n");
    out.push_str("}\n\n");

    out.push_str("function refinelFind(items, pred) {\n");
    out.push_str(
        "  for (const item of items) if (pred(item)) return { some: true, value: item };\n",
    );
    out.push_str("  return { some: false };\n");
    out.push_str("}\n\n");

    out.push_str("function refinelClamp(x, lo, hi) {\n");
    out.push_str("  return Math.min(Math.max(x, lo), hi);\n");
    out.push_str("}\n\n");

    out.push_str("function refinelUnwrapOr(box, def) {\n");
    out.push_str("  if (\"some\" in box) return box.some ? box.value : def;\n");
    out.push_str("  return box.ok ? box.value : def;\n");
    out.push_str("}\n\n");

    out.push_str("function refinelMapOk(res, fn) {\n");
    out.push_str("  return res.ok ? { ok: true, value: fn(res.value) } : res;\n");
    out.push_str("}\n\n");

    out.push_str("function refinelMapErr(res, fn) {\n");
    out.push_str("  return res.ok ? res : { ok: false, error: fn(res.error) };\n");
    out.push_str("}\n\n");

    out.push_str("function refinelMapSome(opt, fn) {\n");
    out.push_str("  return opt.some ? { some: true, value: fn(opt.value) } : opt;\n");
    out.push_str("}\n\n");

    out.push_str("function refinelAndThen(box, fn) {\n");
    out.push_str("  if (\"some\" in box) return box.some ? fn(box.value) : box;\n");
    out.push_str("  return box.ok ? fn(box.value) : box;\n");
    out.push_str("}\n\n");

    out.push_str("function refinelSplit(s, sep) {\n");
    out.push_str("  return sep === \"\" ? [\"\", ...Array.from(s), \"\"] : s.split(sep);\n");
    out.push_str("}\n\n");
}

fn emit_js_animation_trigger_runtime(out: &mut String, pad: &str) {
    let _ = writeln!(out, "{pad}const __refinelPendingAnimations = [];");
    let _ = writeln!(out, "{pad}function __refinelFlushAnimations() {{");
    let _ = writeln!(
        out,
        "{pad}  const pending = __refinelPendingAnimations.splice(0);"
    );
    let _ = writeln!(out, "{pad}  for (const nodeId of pending) {{");
    let _ = writeln!(
        out,
        "{pad}    for (const el of document.querySelectorAll(\"[data-refinel-id], [data-refinel-source-id]\")) {{"
    );
    let _ = writeln!(
        out,
        "{pad}      if (el.getAttribute(\"data-refinel-id\") !== nodeId && el.getAttribute(\"data-refinel-source-id\") !== nodeId) continue;"
    );
    let _ = writeln!(
        out,
        "{pad}      if (el.hasAttribute(\"data-refinel-animate-on\")) {{"
    );
    let _ = writeln!(
        out,
        "{pad}        el.classList.remove(\"refinel-animate-playing\");"
    );
    let _ = writeln!(out, "{pad}        void el.offsetWidth;");
    let _ = writeln!(
        out,
        "{pad}        el.classList.add(\"refinel-animate-playing\");"
    );
    let _ = writeln!(out, "{pad}        continue;");
    let _ = writeln!(out, "{pad}      }}");
    let _ = writeln!(
        out,
        "{pad}      const keys = [\"animationName\", \"animationDuration\", \"animationDelay\", \"animationTimingFunction\", \"animationIterationCount\", \"animationDirection\", \"animationFillMode\"];"
    );
    let _ = writeln!(
        out,
        "{pad}      const saved = keys.map((key) => el.style[key]);"
    );
    let _ = writeln!(out, "{pad}      el.style.animation = \"none\";");
    let _ = writeln!(out, "{pad}      void el.offsetWidth;");
    let _ = writeln!(
        out,
        "{pad}      for (let i = 0; i < keys.length; i++) el.style[keys[i]] = saved[i];"
    );
    let _ = writeln!(out, "{pad}    }}");
    let _ = writeln!(out, "{pad}  }}");
    let _ = writeln!(out, "{pad}}}");
    let _ = writeln!(out);
}

fn emit_js_trigger_animation_call(out: &mut String, targets: &[String], pad: &str) {
    if targets.is_empty() {
        return;
    }
    for target in targets {
        let _ = writeln!(
            out,
            "{pad}__refinelPendingAnimations.push({});",
            js_string_literal(target)
        );
    }
    let _ = writeln!(out, "{pad}__refinelFlushAnimations();");
}

fn pure_fn_js_name(name: &str) -> String {
    format!("fn_{}", raw_camel_ident(name))
}

fn emit_js_pure_fn(
    out: &mut String,
    app: &App,
    screen: Option<&Screen>,
    f: &FnDecl,
    export: bool,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(indent);
    let fn_name = pure_fn_js_name(&f.name);
    let mut env: HashMap<&str, ValueType> = HashMap::new();
    let mut locals: HashSet<&str> = HashSet::new();
    let mut params_js = Vec::with_capacity(f.params.len());
    for p in &f.params {
        env.insert(p.name.as_str(), p.ty.clone());
        locals.insert(p.name.as_str());
        params_js.push(js_ident(&p.name));
    }
    let exp_prefix = if export { "export " } else { "" };
    let _ = writeln!(
        out,
        "{pad}{exp_prefix}function {fn_name}({}) {{",
        params_js.join(", ")
    );
    let body_js = emit_js_expr(&f.body, app, screen, &env, &locals, true)?;
    let _ = writeln!(out, "{pad}  return {body_js};");
    let _ = writeln!(out, "{pad}}}\n");
    Ok(())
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
    if permissions
        .iter()
        .any(|p| p == "http/get" || p == "http/post" || p == "http/post-json")
    {
        out.push_str(
            r#"async function refinelHttpRequest(method, urlText, body, contentType, headers) {
  let url;
  try {
    url = new URL(String(urlText));
  } catch (_error) {
    return { ok: false, error: { tag: "InvalidUrl" } };
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    return { ok: false, error: { tag: "InvalidUrl" } };
  }
  try {
    const headerMap = new Headers();
    if (contentType !== undefined) {
      headerMap.set("content-type", String(contentType));
    }
    for (const header of headers || []) {
      if (!header || typeof header.name !== "string" || typeof header.value !== "string") {
        return { ok: false, error: { tag: "RequestFailed", value: "invalid HTTP header" } };
      }
      headerMap.set(header.name, header.value);
    }
    const init = { method, headers: headerMap };
    if (body !== undefined) {
      init.body = String(body);
    }
    const response = await fetch(url, init);
    const responseHeaders = [];
    response.headers.forEach((value, name) => {
      responseHeaders.push({ name, value });
    });
    const text = await response.text();
    return { ok: true, value: { status: response.status, headers: responseHeaders, body: text } };
  } catch (error) {
    return { ok: false, error: { tag: "RequestFailed", value: String(error) } };
  }
}

"#,
        );
        if permissions.iter().any(|p| p == "http/get") {
            out.push_str(
                "async function httpGet(url, headers = []) {\n  return refinelHttpRequest(\"GET\", url, undefined, undefined, headers);\n}\n\n",
            );
        }
        if permissions.iter().any(|p| p == "http/post") {
            out.push_str(
                "async function httpPost(url, body, headers = []) {\n  return refinelHttpRequest(\"POST\", url, body, \"text/plain; charset=utf-8\", headers);\n}\n\n",
            );
        }
        if permissions.iter().any(|p| p == "http/post-json") {
            out.push_str(
                "async function httpPostJson(url, body, headers = []) {\n  return refinelHttpRequest(\"POST\", url, body, \"application/json\", headers);\n}\n\n",
            );
        }
    }

    // 1b. Pure runtime helpers & app-level pure functions (ONLY emitted when needed)
    if app.needs_logic_support() {
        emit_js_pure_runtime(&mut out);
        for f in &app.functions {
            emit_js_pure_fn(&mut out, app, None, f, true, 0)?;
        }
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
    out.push_str(
        "  for (const section of document.querySelectorAll(\"[data-refinel-screen]\")) {\n",
    );
    out.push_str(
        "    section.hidden = section.getAttribute(\"data-refinel-screen\") !== target;\n",
    );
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
    out.push_str(
        "  const screen = event.state?.screen || screenNameFromPath(window.location.pathname);\n",
    );
    out.push_str("  renderActiveScreen(screen);\n");
    out.push_str("});\n\n");

    // 3. Per-screen pinpoint state, DOM sync functions, actions, and event wiring
    if !multi_screen {
        emit_screen_js(&mut out, app, &app.screens[0], false, 0)?;
        out.push_str("\nrenderActiveScreen(screenNameFromPath(window.location.pathname));\n");
        out.push_str("mount();\n");
    } else {
        for screen in &app.screens {
            let setup_fn = format!("setupScreen_{}", pascal_case(&screen.name));
            let _ = writeln!(out, "function {setup_fn}() {{");
            emit_screen_js(&mut out, app, screen, true, 1)?;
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
    app: &App,
    screen: &Screen,
    multi_screen: bool,
    base_indent: usize,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(base_indent);
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    let mut state_names: HashSet<&str> = HashSet::new();
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty.clone());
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
    let mut for_loops = Vec::new();
    collect_view_analysis(
        &screen.view,
        &screen.view,
        true,
        &state_names,
        &mut bindings,
        &mut taps,
        &mut inputs,
        &mut for_loops,
    );

    // Screen-level pure functions
    for f in &screen.functions {
        emit_js_pure_fn(out, app, Some(screen), f, false, base_indent)?;
    }

    // State object
    let empty_params = HashSet::new();
    let empty_types = HashMap::new();
    let _ = writeln!(out, "{pad}const state = {{");
    for st in &screen.states {
        let key = js_ident(&st.name);
        let init_js = emit_js_expr(
            &st.init,
            app,
            Some(screen),
            &empty_types,
            &empty_params,
            true,
        )?;
        let _ = writeln!(out, "{pad}  {key}: {init_js},");
    }
    let _ = writeln!(out, "{pad}}};\n");

    let has_animation_actions = screen.actions.iter().any(|a| a.body.contains_animate())
        || refinel_core::view_has_animation_trigger(&screen.view);
    if has_animation_actions {
        emit_js_animation_trigger_runtime(out, &pad);
    }

    // Dynamic list renderers (ONLY emitted when screen contains `for` loops)
    let js_ctx = JsEmitCtx {
        app,
        screen,
        actions: &actions_map,
    };
    for fl in &for_loops {
        let selector = js_node_selector(&screen.name, multi_screen, fl.node_id);
        let _ = writeln!(out, "{pad}function {}() {{", fl.fn_name);
        let _ = writeln!(
            out,
            "{pad}  const __container = document.querySelector('{selector}');"
        );
        let _ = writeln!(out, "{pad}  if (!__container) return;");
        let _ = writeln!(
            out,
            "{pad}  while (__container.firstChild) __container.removeChild(__container.firstChild);"
        );
        let mut el_counter = 0usize;
        emit_js_for_loop(
            out,
            &js_ctx,
            fl.node,
            "__container",
            None,
            &state_types,
            &empty_params,
            base_indent + 1,
            0,
            &mut el_counter,
        )?;
        let _ = writeln!(out, "{pad}}}\n");
    }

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
                app,
                screen,
                multi_screen,
                binding,
                &state_types,
                base_indent + 1,
                idx,
            )?;
        }
        for fl in &for_loops {
            if fl.deps.contains(&st.name) {
                let _ = writeln!(out, "{pad}  {}();", fl.fn_name);
            }
        }
        let _ = writeln!(out, "{pad}}}\n");
    }

    // Any stateless dynamic expressions (depend on 0 state vars)
    let stateless_bindings: Vec<&ReactiveBinding<'_>> =
        bindings.iter().filter(|b| b.deps.is_empty()).collect();

    // Actions
    for action in &screen.actions {
        let is_async = action.is_async() || stmt_contains_any_capability(&action.body);
        let fn_name = action_fn_name(&action.name);
        let mut env = state_types.clone();
        let mut params_set = HashSet::new();
        let mut params_js = Vec::with_capacity(action.params.len());
        for param in &action.params {
            let p_ident = js_ident(&param.name);
            let p_ty = param.ty.clone().unwrap_or(ValueType::String);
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
        emit_js_stmt(
            out,
            &action.body,
            app,
            screen,
            &env,
            &params_set,
            base_indent + 1,
        )?;
        if action.body.contains_animate() {
            let _ = writeln!(out, "{pad}  __refinelFlushAnimations();");
        }
        let _ = writeln!(out, "{pad}}}\n");
    }

    // Mount: wire button click handlers, text-field input handlers, and initial sync
    let _ = writeln!(out, "{pad}function mount() {{");
    for (idx, tap) in taps.iter().enumerate() {
        let selector = js_node_selector(&screen.name, multi_screen, tap.node_id);
        let _ = writeln!(
            out,
            "{pad}  const btn_{idx} = document.querySelector('{selector}');"
        );
        let _ = writeln!(out, "{pad}  if (btn_{idx}) {{");
        let _ = writeln!(
            out,
            "{pad}    btn_{idx}.addEventListener(\"click\", () => {{"
        );
        if let Some((action_name, args)) = tap.action {
            let action_decl = actions_map.get(action_name).copied();
            let is_async = action_decl
                .is_some_and(|a| a.is_async() || stmt_contains_any_capability(&a.body));
            let fn_name = action_fn_name(action_name);
            let mut arg_strs = Vec::with_capacity(args.len());
            for arg in args {
                arg_strs.push(emit_js_expr(
                    arg,
                    app,
                    Some(screen),
                    &state_types,
                    &empty_params,
                    true,
                )?);
            }
            let call = format!("{fn_name}({})", arg_strs.join(", "));
            if is_async {
                let _ = writeln!(out, "{pad}      void {call};");
            } else {
                let _ = writeln!(out, "{pad}      {call};");
            }
        }
        emit_js_trigger_animation_call(
            out,
            &tap.animation_targets,
            &format!("{pad}      "),
        );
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
        let ctrl_var = if input.kind == InputControlKind::BoolCheck {
            let _ = writeln!(
                out,
                "{pad}    const ctrl_{idx} = input_{idx}.querySelector('input') || input_{idx};"
            );
            format!("ctrl_{idx}")
        } else {
            format!("input_{idx}")
        };
        let ev_name = match input.kind {
            InputControlKind::BoolCheck | InputControlKind::Select | InputControlKind::Date => {
                "change"
            }
            InputControlKind::Text | InputControlKind::Number => "input",
        };
        let is_int_state = matches!(state_types.get(input.state_name), Some(ValueType::Int));
        let value_read = match input.kind {
            InputControlKind::BoolCheck => "Boolean(event.target.checked)",
            InputControlKind::Number if is_int_state => "Math.round(Number(event.target.value))",
            InputControlKind::Number => "Number(event.target.value)",
            InputControlKind::Text | InputControlKind::Select | InputControlKind::Date => {
                "event.target.value"
            }
        };
        let _ = writeln!(
            out,
            "{pad}    {ctrl_var}.addEventListener(\"{ev_name}\", (event) => {{"
        );
        let _ = writeln!(out, "{pad}      state.{st_key} = {value_read};");
        let _ = writeln!(out, "{pad}      {sync_name}();");
        if let Some((action_name, args)) = input.on_change {
            let action_decl = actions_map.get(action_name).copied();
            let is_async = action_decl
                .is_some_and(|a| a.is_async() || stmt_contains_any_capability(&a.body));
            let fn_name = action_fn_name(action_name);
            let mut arg_strs = Vec::with_capacity(args.len());
            for arg in args {
                arg_strs.push(emit_js_expr(
                    arg,
                    app,
                    Some(screen),
                    &state_types,
                    &empty_params,
                    true,
                )?);
            }
            let call = format!("{fn_name}({})", arg_strs.join(", "));
            if is_async {
                let _ = writeln!(out, "{pad}      void {call};");
            } else {
                let _ = writeln!(out, "{pad}      {call};");
            }
        }
        emit_js_trigger_animation_call(
            out,
            &input.change_animation_targets,
            &format!("{pad}      "),
        );
        let _ = writeln!(out, "{pad}    }});");
        if input.on_submit.is_some() || !input.animation_targets.is_empty() {
            let _ = writeln!(
                out,
                "{pad}    {ctrl_var}.addEventListener(\"keydown\", (event) => {{"
            );
            let _ = writeln!(
                out,
                "{pad}      if (event.key === \"Enter\" && !event.isComposing) {{"
            );
            let _ = writeln!(out, "{pad}        event.preventDefault();");
            if let Some((action_name, args)) = input.on_submit {
                let action_decl = actions_map.get(action_name).copied();
                let is_async = action_decl
                    .is_some_and(|a| a.is_async() || stmt_contains_any_capability(&a.body));
                let fn_name = action_fn_name(action_name);
                let mut arg_strs = Vec::with_capacity(args.len());
                for arg in args {
                    arg_strs.push(emit_js_expr(
                        arg,
                        app,
                        Some(screen),
                        &state_types,
                        &empty_params,
                        true,
                    )?);
                }
                let call = format!("{fn_name}({})", arg_strs.join(", "));
                if is_async {
                    let _ = writeln!(out, "{pad}        void {call};");
                } else {
                    let _ = writeln!(out, "{pad}        {call};");
                }
            }
            emit_js_trigger_animation_call(
                out,
                &input.animation_targets,
                &format!("{pad}        "),
            );
            let _ = writeln!(out, "{pad}      }}");
            let _ = writeln!(out, "{pad}    }});");
        }
        let _ = writeln!(out, "{pad}  }}");
    }

    for (idx, binding) in stateless_bindings.iter().enumerate() {
        emit_binding_mutation(
            out,
            app,
            screen,
            multi_screen,
            binding,
            &state_types,
            base_indent + 1,
            idx,
        )?;
    }

    for fl in &for_loops {
        if fl.deps.is_empty() {
            let _ = writeln!(out, "{pad}  {}();", fl.fn_name);
        }
    }

    for st in &screen.states {
        let _ = writeln!(out, "{pad}  {}();", sync_fn_name(&st.name));
    }

    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_js_for_loop(
    out: &mut String,
    ctx: &JsEmitCtx<'_>,
    node: &ViewNode,
    container_var: &str,
    parent_sfx: Option<&str>,
    env: &HashMap<&str, ValueType>,
    locals: &HashSet<&str>,
    indent: usize,
    depth: usize,
    el_counter: &mut usize,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(indent);
    let for_loop = node
        .for_loop
        .as_ref()
        .ok_or_else(|| CompileError::Internal("for view node missing for_loop".to_string()))?;
    let body = node
        .children
        .first()
        .ok_or_else(|| CompileError::Internal("for view node missing body child".to_string()))?;

    let items_ty = infer_expr_type(ctx.app, Some(ctx.screen), &for_loop.items, env, None);
    let elem_ty = match items_ty {
        Some(ValueType::List(inner)) => Some(*inner),
        _ => None,
    };
    let items_js = emit_js_expr(
        &for_loop.items,
        ctx.app,
        Some(ctx.screen),
        env,
        locals,
        true,
    )?;
    let item_ident = js_ident(&for_loop.item_name);

    let mut loop_env = env.clone();
    if let Some(ty) = elem_ty {
        loop_env.insert(for_loop.item_name.as_str(), ty);
    }
    let mut loop_locals = locals.clone();
    loop_locals.insert(for_loop.item_name.as_str());

    let items_var = format!("__items{depth}");
    let idx_var = format!("__idx{depth}");
    let sfx_var = format!("__sfx{depth}");

    let _ = writeln!(out, "{pad}const {items_var} = {items_js};");
    if for_loop.key.is_some() {
        let _ = writeln!(out, "{pad}const __seen{depth} = new Map();");
    }
    let _ = writeln!(
        out,
        "{pad}for (let {idx_var} = 0; {idx_var} < {items_var}.length; {idx_var}++) {{"
    );
    let _ = writeln!(out, "{pad}  const {item_ident} = {items_var}[{idx_var}];");
    if let Some(key_expr) = &for_loop.key {
        let key_js = emit_js_expr(
            key_expr,
            ctx.app,
            Some(ctx.screen),
            &loop_env,
            &loop_locals,
            true,
        )?;
        let _ = writeln!(out, "{pad}  const __rawKey{depth} = String({key_js});");
        let _ = writeln!(
            out,
            "{pad}  const __cnt{depth} = __seen{depth}.get(__rawKey{depth}) || 0;"
        );
        let _ = writeln!(
            out,
            "{pad}  __seen{depth}.set(__rawKey{depth}, __cnt{depth} + 1);"
        );
        let _ = writeln!(
            out,
            "{pad}  const __key{depth} = __cnt{depth} === 0 ? __rawKey{depth} : `${{__rawKey{depth}}}_${{__cnt{depth}}}`;"
        );
        match parent_sfx {
            Some(ps) => {
                let _ = writeln!(
                    out,
                    "{pad}  const {sfx_var} = `${{{ps}}}#${{__key{depth}}}`;"
                );
            }
            None => {
                let _ = writeln!(out, "{pad}  const {sfx_var} = `#${{__key{depth}}}`;");
            }
        }
    } else {
        match parent_sfx {
            Some(ps) => {
                let _ = writeln!(out, "{pad}  const {sfx_var} = `${{{ps}}}#${{{idx_var}}}`;");
            }
            None => {
                let _ = writeln!(out, "{pad}  const {sfx_var} = `#${{{idx_var}}}`;");
            }
        }
    }

    emit_js_dynamic_node(
        out,
        ctx,
        body,
        container_var,
        &sfx_var,
        &loop_env,
        &loop_locals,
        indent + 1,
        depth + 1,
        el_counter,
    )?;
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

fn emit_js_dynamic_string_prop(
    prop: Option<&refinel_core::ast::PropEntry>,
    ctx: &JsEmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
    locals: &HashSet<&str>,
) -> Result<String, CompileError> {
    match prop.map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Str(s))) => Ok(js_string_literal(s)),
        Some(PropValue::Expr { expr, .. }) => {
            let js = emit_js_expr(expr, ctx.app, Some(ctx.screen), env, locals, true)?;
            Ok(format!("String({js})"))
        }
        _ => Ok("\"\"".to_string()),
    }
}

fn emit_js_animation(out: &mut String, el_var: &str, node: &ViewNode, pad: &str) {
    if let Some(prop) = node.prop("animate-on")
        && let PropValue::Literal(LiteralValue::Keyword(raw)) = &prop.value
    {
        let _ = writeln!(
            out,
            "{pad}{el_var}.setAttribute(\"data-refinel-animate-on\", {});",
            js_string_literal(raw.trim().trim_start_matches(':'))
        );
    }
    let Some(spec) = AnimationSpec::from_view_node(node) else {
        return;
    };
    let _ = writeln!(
        out,
        "{pad}{el_var}.style.animationName = {};",
        js_string_literal(&css_animation_keyframes_name(&spec))
    );
    let _ = writeln!(
        out,
        "{pad}{el_var}.style.animationDuration = \"{}ms\";",
        format_decimal(spec.duration_ms, 3)
    );
    let _ = writeln!(
        out,
        "{pad}{el_var}.style.animationDelay = \"{}ms\";",
        format_decimal(spec.delay_ms, 3)
    );
    let _ = writeln!(
        out,
        "{pad}{el_var}.style.animationTimingFunction = {};",
        js_string_literal(&spec.timing_function())
    );
    let _ = writeln!(
        out,
        "{pad}{el_var}.style.animationIterationCount = \"{}\";",
        if spec.loop_mode == AnimationLoop::Once {
            "1"
        } else {
            "infinite"
        }
    );
    if spec.loop_mode == AnimationLoop::Alternate {
        let _ = writeln!(
            out,
            "{pad}{el_var}.style.animationDirection = \"alternate\";"
        );
    }
    let _ = writeln!(out, "{pad}{el_var}.style.animationFillMode = \"both\";");
}

fn emit_js_dynamic_style_props(
    out: &mut String,
    el_var: &str,
    node: &ViewNode,
    ctx: &JsEmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
    locals: &HashSet<&str>,
    pad: &str,
) -> Result<(), CompileError> {
    for (prop_name, css_prop) in [
        ("width", "width"),
        ("height", "height"),
        ("padding", "padding"),
        ("margin", "margin"),
        ("gap", "gap"),
        ("radius", "borderRadius"),
        ("border", "borderWidth"),
        ("size", "fontSize"),
    ] {
        if let Some(p) = node.prop(prop_name)
            && let PropValue::Expr { expr, .. } = &p.value
        {
            let js = emit_js_expr(expr, ctx.app, Some(ctx.screen), env, locals, true)?;
            let _ = writeln!(out, "{pad}{el_var}.style.{css_prop} = `${{{js}}}px`;");
        }
    }
    if let Some(p) = node.prop("shadow")
        && let PropValue::Expr { expr, .. } = &p.value
    {
        let js = emit_js_expr(expr, ctx.app, Some(ctx.screen), env, locals, true)?;
        let _ = writeln!(out, "{pad}{{");
        let _ = writeln!(out, "{pad}  const __shadowStrength = Number({js});");
        let _ = writeln!(
            out,
            "{pad}  {el_var}.style.boxShadow = __shadowStrength > 0 ? `0 {}px {}px rgba(0, 0, 0, ${{Math.min(Math.max(__shadowStrength / 100, 0), 1)}})` : \"none\";",
            format_number(refinel_core::SHADOW_OFFSET_Y),
            format_number(refinel_core::SHADOW_BLUR_RADIUS),
        );
        let _ = writeln!(out, "{pad}}}");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_js_dynamic_node(
    out: &mut String,
    ctx: &JsEmitCtx<'_>,
    node: &ViewNode,
    parent_var: &str,
    sfx_var: &str,
    env: &HashMap<&str, ValueType>,
    locals: &HashSet<&str>,
    indent: usize,
    depth: usize,
    el_counter: &mut usize,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(indent);
    let raw_id = node.id.as_deref().unwrap_or("");
    let el_idx = *el_counter;
    *el_counter += 1;
    let el_var = format!("__el{el_idx}");
    let node_cls = css_node_class(raw_id);
    let src_lit = js_string_literal(raw_id);
    let mut id_tpl = String::from("`");
    push_js_template_escaped(&mut id_tpl, raw_id);
    let _ = write!(id_tpl, "${{{sfx_var}}}`");

    match node.kind {
        ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Box => {
            let base_cls = match node.kind {
                ViewKind::VStack => "refinel-vstack",
                ViewKind::HStack => "refinel-hstack",
                ViewKind::ZStack | ViewKind::Box => "refinel-box",
                _ => unreachable!(),
            };
            let _ = writeln!(
                out,
                "{pad}const {el_var} = document.createElement(\"div\");"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.className = {};",
                js_string_literal(&format!("{base_cls} {node_cls}"))
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-id\", {id_tpl});"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-source-id\", {src_lit});"
            );
            emit_js_dynamic_style_props(out, &el_var, node, ctx, env, locals, &pad)?;
            emit_js_animation(out, &el_var, node, &pad);
            for child in &node.children {
                emit_js_dynamic_node(
                    out, ctx, child, &el_var, sfx_var, env, locals, indent, depth, el_counter,
                )?;
            }
            let _ = writeln!(out, "{pad}{parent_var}.appendChild({el_var});");
        }
        ViewKind::Text => {
            let text_js = emit_js_dynamic_string_prop(node.prop("value"), ctx, env, locals)?;
            let _ = writeln!(
                out,
                "{pad}const {el_var} = document.createElement(\"span\");"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-id\", {id_tpl});"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-source-id\", {src_lit});"
            );
            emit_js_dynamic_style_props(out, &el_var, node, ctx, env, locals, &pad)?;
            emit_js_animation(out, &el_var, node, &pad);
            if let Some(icon_name) = prop_icon(node) {
                let svg_lit = js_string_literal(&lucide_inline_svg(icon_name));
                let _ = writeln!(
                    out,
                    "{pad}{el_var}.className = {};",
                    js_string_literal(&format!("refinel-text refinel-has-icon {node_cls}"))
                );
                let _ = writeln!(out, "{pad}{el_var}.innerHTML = {svg_lit};");
                let _ = writeln!(
                    out,
                    "{pad}const __lbl{el_idx} = document.createElement(\"span\");"
                );
                let _ = writeln!(out, "{pad}__lbl{el_idx}.className = \"refinel-label\";");
                let _ = writeln!(out, "{pad}__lbl{el_idx}.textContent = {text_js};");
                let _ = writeln!(out, "{pad}{el_var}.appendChild(__lbl{el_idx});");
            } else {
                let _ = writeln!(
                    out,
                    "{pad}{el_var}.className = {};",
                    js_string_literal(&format!("refinel-text {node_cls}"))
                );
                let _ = writeln!(out, "{pad}{el_var}.textContent = {text_js};");
            }
            let _ = writeln!(out, "{pad}{parent_var}.appendChild({el_var});");
        }
        ViewKind::Button => {
            let label_js = emit_js_dynamic_string_prop(node.prop("label"), ctx, env, locals)?;
            let _ = writeln!(
                out,
                "{pad}const {el_var} = document.createElement(\"button\");"
            );
            let _ = writeln!(out, "{pad}{el_var}.type = \"button\";");
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-id\", {id_tpl});"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-source-id\", {src_lit});"
            );
            emit_js_dynamic_style_props(out, &el_var, node, ctx, env, locals, &pad)?;
            emit_js_animation(out, &el_var, node, &pad);
            if let Some(icon_name) = prop_icon(node) {
                let svg_lit = js_string_literal(&lucide_inline_svg(icon_name));
                let _ = writeln!(
                    out,
                    "{pad}{el_var}.className = {};",
                    js_string_literal(&format!("refinel-button refinel-has-icon {node_cls}"))
                );
                let _ = writeln!(out, "{pad}{el_var}.innerHTML = {svg_lit};");
                let _ = writeln!(
                    out,
                    "{pad}const __lbl{el_idx} = document.createElement(\"span\");"
                );
                let _ = writeln!(out, "{pad}__lbl{el_idx}.className = \"refinel-label\";");
                let _ = writeln!(out, "{pad}__lbl{el_idx}.textContent = {label_js};");
                let _ = writeln!(out, "{pad}{el_var}.appendChild(__lbl{el_idx});");
            } else {
                let _ = writeln!(
                    out,
                    "{pad}{el_var}.className = {};",
                    js_string_literal(&format!("refinel-button {node_cls}"))
                );
                let _ = writeln!(out, "{pad}{el_var}.textContent = {label_js};");
            }
            let tap_targets =
                refinel_core::collect_animation_trigger_targets(&ctx.screen.view, "tap", raw_id);
            let has_tap_action = node.prop("on-tap").is_some();
            if has_tap_action || !tap_targets.is_empty() {
                let _ = writeln!(out, "{pad}{el_var}.addEventListener(\"click\", () => {{");
                if let Some(tap) = node.prop("on-tap")
                    && let PropValue::ActionCall { name, args } = &tap.value
                {
                    let action_decl = ctx.actions.get(name.as_str()).copied();
                    let is_async = action_decl
                        .is_some_and(|a| a.is_async() || stmt_contains_any_capability(&a.body));
                    let fn_name = action_fn_name(name);
                    let mut arg_strs = Vec::with_capacity(args.len());
                    for arg in args {
                        arg_strs.push(emit_js_expr(
                            arg,
                            ctx.app,
                            Some(ctx.screen),
                            env,
                            locals,
                            true,
                        )?);
                    }
                    let call = format!("{fn_name}({})", arg_strs.join(", "));
                    if is_async {
                        let _ = writeln!(out, "{pad}  void {call};");
                    } else {
                        let _ = writeln!(out, "{pad}  {call};");
                    }
                }
                emit_js_trigger_animation_call(
                    out,
                    &tap_targets,
                    &format!("{pad}  "),
                );
                let _ = writeln!(out, "{pad}}});");
            }
            let _ = writeln!(out, "{pad}{parent_var}.appendChild({el_var});");
        }
        ViewKind::TextField | ViewKind::TextArea | ViewKind::PasswordField => {
            let ph_js = emit_js_dynamic_string_prop(node.prop("placeholder"), ctx, env, locals)?;
            let (tag, cls) = match node.kind {
                ViewKind::TextArea => ("textarea", "refinel-text-area"),
                ViewKind::PasswordField => ("input", "refinel-password-field"),
                _ => ("input", "refinel-text-field"),
            };
            let _ = writeln!(out, "{pad}const {el_var} = document.createElement(\"{tag}\");");
            if node.kind == ViewKind::TextField {
                let _ = writeln!(out, "{pad}{el_var}.type = \"text\";");
            } else if node.kind == ViewKind::PasswordField {
                let _ = writeln!(out, "{pad}{el_var}.type = \"password\";");
            }
            let _ = writeln!(
                out,
                "{pad}{el_var}.className = {};",
                js_string_literal(&format!("{cls} {node_cls}"))
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-id\", {id_tpl});"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-source-id\", {src_lit});"
            );
            emit_js_dynamic_style_props(out, &el_var, node, ctx, env, locals, &pad)?;
            emit_js_animation(out, &el_var, node, &pad);
            let _ = writeln!(out, "{pad}{el_var}.placeholder = {ph_js};");
            if let Some(p) = node.prop("bind")
                && let PropValue::StateBind { name } = &p.value
            {
                let st_key = js_ident(name);
                let sync_name = sync_fn_name(name);
                let _ = writeln!(out, "{pad}{el_var}.value = state.{st_key};");
                let _ = writeln!(
                    out,
                    "{pad}{el_var}.addEventListener(\"input\", (event) => {{"
                );
                let _ = writeln!(out, "{pad}  state.{st_key} = event.target.value;");
                let _ = writeln!(out, "{pad}  {sync_name}();");
                let _ = writeln!(out, "{pad}}});");
            }
            let submit_targets = refinel_core::collect_animation_trigger_targets(
                &ctx.screen.view,
                "submit",
                raw_id,
            );
            let has_submit_action = node.prop("on-submit").is_some();
            if has_submit_action || !submit_targets.is_empty() {
                let _ = writeln!(
                    out,
                    "{pad}{el_var}.addEventListener(\"keydown\", (event) => {{"
                );
                let _ = writeln!(
                    out,
                    "{pad}  if (event.key === \"Enter\" && !event.isComposing) {{"
                );
                let _ = writeln!(out, "{pad}    event.preventDefault();");
                if let Some(submit) = node.prop("on-submit")
                    && let PropValue::ActionCall { name, args } = &submit.value
                {
                    let action_decl = ctx.actions.get(name.as_str()).copied();
                    let is_async = action_decl
                        .is_some_and(|a| a.is_async() || stmt_contains_any_capability(&a.body));
                    let fn_name = action_fn_name(name);
                    let mut arg_strs = Vec::with_capacity(args.len());
                    for arg in args {
                        arg_strs.push(emit_js_expr(
                            arg,
                            ctx.app,
                            Some(ctx.screen),
                            env,
                            locals,
                            true,
                        )?);
                    }
                    let call = format!("{fn_name}({})", arg_strs.join(", "));
                    if is_async {
                        let _ = writeln!(out, "{pad}    void {call};");
                    } else {
                        let _ = writeln!(out, "{pad}    {call};");
                    }
                }
                emit_js_trigger_animation_call(
                    out,
                    &submit_targets,
                    &format!("{pad}    "),
                );
                let _ = writeln!(out, "{pad}  }}");
                let _ = writeln!(out, "{pad}}});");
            }
            let _ = writeln!(out, "{pad}{parent_var}.appendChild({el_var});");
        }
        ViewKind::Image => {
            let src_js = match node.prop("src").map(|p| &p.value) {
                Some(PropValue::AssetRef { name, .. }) => js_string_literal(
                    ctx.app
                        .find_asset(name)
                        .map(|a| a.path.as_str())
                        .unwrap_or(""),
                ),
                _ => emit_js_dynamic_string_prop(node.prop("src"), ctx, env, locals)?,
            };
            let alt_js = emit_js_dynamic_string_prop(node.prop("alt"), ctx, env, locals)?;
            let _ = writeln!(out, "{pad}const {el_var} = document.createElement(\"img\");");
            let _ = writeln!(
                out,
                "{pad}{el_var}.className = {};",
                js_string_literal(&format!("refinel-image {node_cls}"))
            );
            let _ = writeln!(out, "{pad}{el_var}.src = {src_js};");
            let _ = writeln!(out, "{pad}{el_var}.alt = {alt_js};");
            let _ = writeln!(out, "{pad}{el_var}.setAttribute(\"data-refinel-id\", {id_tpl});");
            emit_js_dynamic_style_props(out, &el_var, node, ctx, env, locals, &pad)?;
            emit_js_animation(out, &el_var, node, &pad);
            let _ = writeln!(out, "{pad}{parent_var}.appendChild({el_var});");
        }
        ViewKind::Toggle | ViewKind::Checkbox | ViewKind::Slider | ViewKind::Select
        | ViewKind::DatePicker | ViewKind::Spinner | ViewKind::Divider => {
            let tag = match node.kind {
                ViewKind::Select => "select",
                ViewKind::Slider | ViewKind::DatePicker => "input",
                ViewKind::Toggle | ViewKind::Checkbox => "label",
                _ => "div",
            };
            let cls = format!("refinel-{} {node_cls}", node.kind.as_str());
            let _ = writeln!(out, "{pad}const {el_var} = document.createElement(\"{tag}\");");
            if node.kind == ViewKind::Slider {
                let _ = writeln!(out, "{pad}{el_var}.type = \"range\";");
            } else if node.kind == ViewKind::DatePicker {
                let _ = writeln!(out, "{pad}{el_var}.type = \"date\";");
            }
            let _ = writeln!(out, "{pad}{el_var}.className = {};", js_string_literal(&cls));
            let _ = writeln!(out, "{pad}{el_var}.setAttribute(\"data-refinel-id\", {id_tpl});");
            emit_js_dynamic_style_props(out, &el_var, node, ctx, env, locals, &pad)?;
            emit_js_animation(out, &el_var, node, &pad);
            let _ = writeln!(out, "{pad}{parent_var}.appendChild({el_var});");
        }
        ViewKind::If => {
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            if node.children.len() < 2 {
                return Err(CompileError::Internal(
                    "if view node missing branches".to_string(),
                ));
            }
            let cond_js = emit_js_expr(cond, ctx.app, Some(ctx.screen), env, locals, true)?;
            let _ = writeln!(
                out,
                "{pad}const {el_var} = document.createElement(\"div\");"
            );
            let _ = writeln!(out, "{pad}{el_var}.className = \"refinel-if\";");
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-id\", {id_tpl});"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-source-id\", {src_lit});"
            );
            let _ = writeln!(out, "{pad}if (Boolean({cond_js})) {{");
            emit_js_dynamic_node(
                out,
                ctx,
                &node.children[0],
                &el_var,
                sfx_var,
                env,
                locals,
                indent + 1,
                depth,
                el_counter,
            )?;
            let _ = writeln!(out, "{pad}}} else {{");
            emit_js_dynamic_node(
                out,
                ctx,
                &node.children[1],
                &el_var,
                sfx_var,
                env,
                locals,
                indent + 1,
                depth,
                el_counter,
            )?;
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}{parent_var}.appendChild({el_var});");
        }
        ViewKind::For => {
            let _ = writeln!(
                out,
                "{pad}const {el_var} = document.createElement(\"div\");"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-id\", {id_tpl});"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-source-id\", {src_lit});"
            );
            let _ = writeln!(
                out,
                "{pad}{el_var}.setAttribute(\"data-refinel-kind\", \"for\");"
            );
            let _ = writeln!(out, "{pad}{el_var}.style.display = \"contents\";");
            emit_js_for_loop(
                out,
                ctx,
                node,
                &el_var,
                Some(sfx_var),
                env,
                locals,
                indent,
                depth,
                el_counter,
            )?;
            let _ = writeln!(out, "{pad}{parent_var}.appendChild({el_var});");
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_binding_mutation(
    out: &mut String,
    app: &App,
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
            let js = emit_js_expr(expr, app, Some(screen), state_types, &empty_params, true)?;
            let _ = writeln!(out, "{pad}if ({var}) {{");
            if *has_icon {
                let _ = writeln!(
                    out,
                    "{pad}  const lbl = {var}.querySelector('.refinel-label');"
                );
                let _ = writeln!(out, "{pad}  if (lbl) lbl.textContent = {js};");
            } else {
                let _ = writeln!(out, "{pad}  {var}.textContent = {js};");
            }
            let _ = writeln!(out, "{pad}}}");
        }
        BindingTarget::InputPlaceholder(expr) => {
            let js = emit_js_expr(expr, app, Some(screen), state_types, &empty_params, true)?;
            let _ = writeln!(out, "{pad}if ({var}) {{");
            let _ = writeln!(out, "{pad}  {var}.placeholder = {js};");
            let _ = writeln!(out, "{pad}}}");
        }
        BindingTarget::InputBind { state_name, kind } => {
            let st_key = js_ident(state_name);
            match kind {
                InputControlKind::BoolCheck => {
                    let _ = writeln!(out, "{pad}if ({var}) {{");
                    let _ = writeln!(
                        out,
                        "{pad}  const __inp = {var}.querySelector('input') || {var};"
                    );
                    let _ = writeln!(
                        out,
                        "{pad}  if (__inp.checked !== Boolean(state.{st_key})) __inp.checked = Boolean(state.{st_key});"
                    );
                    let _ = writeln!(out, "{pad}}}");
                }
                InputControlKind::Number => {
                    let _ = writeln!(
                        out,
                        "{pad}if ({var} && Number({var}.value) !== state.{st_key}) {{"
                    );
                    let _ = writeln!(out, "{pad}  {var}.value = String(state.{st_key});");
                    let _ = writeln!(out, "{pad}}}");
                }
                InputControlKind::Text | InputControlKind::Select | InputControlKind::Date => {
                    let _ = writeln!(out, "{pad}if ({var} && {var}.value !== state.{st_key}) {{");
                    let _ = writeln!(out, "{pad}  {var}.value = state.{st_key};");
                    let _ = writeln!(out, "{pad}}}");
                }
            }
        }
        BindingTarget::ImageSrc(expr) => {
            let js = emit_js_expr(expr, app, Some(screen), state_types, &empty_params, true)?;
            let _ = writeln!(out, "{pad}if ({var}) {{");
            let _ = writeln!(out, "{pad}  {var}.src = {js};");
            let _ = writeln!(out, "{pad}}}");
        }
        BindingTarget::IfCondition(expr) => {
            let js = emit_js_expr(expr, app, Some(screen), state_types, &empty_params, true)?;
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
            let js = emit_js_expr(expr, app, Some(screen), state_types, &empty_params, true)?;
            let _ = writeln!(out, "{pad}if ({var}) {{");
            let _ = writeln!(out, "{pad}  {var}.style.{css_prop} = `${{{js}}}px`;");
            let _ = writeln!(out, "{pad}}}");
        }
        BindingTarget::StyleShadow { expr } => {
            let js = emit_js_expr(expr, app, Some(screen), state_types, &empty_params, true)?;
            let _ = writeln!(out, "{pad}if ({var}) {{");
            let _ = writeln!(out, "{pad}  const __shadowStrength = Number({js});");
            let _ = writeln!(
                out,
                "{pad}  {var}.style.boxShadow = __shadowStrength > 0 ? `0 {}px {}px rgba(0, 0, 0, ${{Math.min(Math.max(__shadowStrength / 100, 0), 1)}})` : \"none\";",
                format_number(refinel_core::SHADOW_OFFSET_Y),
                format_number(refinel_core::SHADOW_BLUR_RADIUS),
            );
            let _ = writeln!(out, "{pad}}}");
        }
    }

    Ok(())
}

fn emit_js_pattern_cond_and_bind<'a>(
    pattern: &'a Pattern,
    scrut_var: &str,
    scrut_ty: Option<&ValueType>,
    app: &App,
    arm_env: &mut HashMap<&'a str, ValueType>,
    arm_locals: &mut HashSet<&'a str>,
) -> (String, Option<String>) {
    match pattern {
        Pattern::Wildcard(_) => ("true".to_string(), None),
        Pattern::Binding(name, _) => {
            if let Some(ty) = scrut_ty {
                arm_env.insert(name.as_str(), ty.clone());
            }
            arm_locals.insert(name.as_str());
            (
                "true".to_string(),
                Some(format!("const {} = {scrut_var};", js_ident(name))),
            )
        }
        Pattern::Int(i, _) => (format!("{scrut_var} === {i}"), None),
        Pattern::Bool(b, _) => (format!("{scrut_var} === {b}"), None),
        Pattern::Str(s, _) => (format!("{scrut_var} === {}", js_string_literal(s)), None),
        Pattern::None(_) => (format!("!{scrut_var}.some"), None),
        Pattern::Some { inner, .. } => {
            let bind = inner.binding_name().map(|name| {
                if let Some(ValueType::Option(t)) = scrut_ty {
                    arm_env.insert(name, (**t).clone());
                }
                arm_locals.insert(name);
                format!("const {} = {scrut_var}.value;", js_ident(name))
            });
            (format!("{scrut_var}.some"), bind)
        }
        Pattern::Ok { inner, .. } => {
            let bind = inner.binding_name().map(|name| {
                if let Some(ValueType::Result { ok, .. }) = scrut_ty {
                    arm_env.insert(name, (**ok).clone());
                }
                arm_locals.insert(name);
                format!("const {} = {scrut_var}.value;", js_ident(name))
            });
            (format!("{scrut_var}.ok"), bind)
        }
        Pattern::Err { inner, .. } => {
            let bind = inner.binding_name().map(|name| {
                if let Some(ValueType::Result { err, .. }) = scrut_ty {
                    arm_env.insert(name, (**err).clone());
                }
                arm_locals.insert(name);
                format!("const {} = {scrut_var}.error;", js_ident(name))
            });
            (format!("!{scrut_var}.ok"), bind)
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let bind = payload.as_ref().and_then(|pp| {
                pp.binding_name().map(|name| {
                    if let Some(en) = app.find_enum(enum_name)
                        && let Some(v) = en.find_variant(variant)
                        && let Some(p_ty) = &v.payload
                    {
                        arm_env.insert(name, p_ty.clone());
                    }
                    arm_locals.insert(name);
                    format!("const {} = {scrut_var}.value;", js_ident(name))
                })
            });
            (
                format!("{scrut_var}.tag === {}", js_string_literal(variant)),
                bind,
            )
        }
    }
}

fn emit_js_stmt(
    out: &mut String,
    stmt: &Stmt,
    app: &App,
    screen: &Screen,
    env: &HashMap<&str, ValueType>,
    locals: &HashSet<&str>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "  ".repeat(indent);
    match stmt {
        Stmt::Do { stmts, .. } => {
            for s in stmts {
                emit_js_stmt(out, s, app, screen, env, locals, indent)?;
            }
            Ok(())
        }
        Stmt::Set { target, value, .. } => {
            let target_key = js_ident(target);
            let sync_name = sync_fn_name(target);
            let val_js = emit_js_expr(value, app, Some(screen), env, locals, true)?;
            let _ = writeln!(out, "{pad}state.{target_key} = {val_js};");
            let _ = writeln!(out, "{pad}{sync_name}();");
            Ok(())
        }
        Stmt::Await { expr, .. } => {
            let code = emit_js_expr(expr, app, Some(screen), env, locals, true)?;
            if matches!(expr, Expr::CallCapability { .. }) {
                let _ = writeln!(out, "{pad}{code};");
            } else {
                let _ = writeln!(out, "{pad}await {code};");
            }
            Ok(())
        }
        Stmt::Animate { node_id, .. } => {
            let _ = writeln!(
                out,
                "{pad}__refinelPendingAnimations.push({});",
                js_string_literal(node_id)
            );
            Ok(())
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_js = emit_js_expr(cond, app, Some(screen), env, locals, true)?;
            let _ = writeln!(out, "{pad}if ({cond_js}) {{");
            emit_js_stmt(out, then_branch, app, screen, env, locals, indent + 1)?;
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}}} else {{");
                emit_js_stmt(out, eb, app, screen, env, locals, indent + 1)?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Let { bindings, body, .. } => {
            let mut next_env = env.clone();
            let mut next_locals = locals.clone();
            let _ = writeln!(out, "{pad}{{");
            for b in bindings {
                let val_js =
                    emit_js_expr(&b.value, app, Some(screen), &next_env, &next_locals, true)?;
                let _ = writeln!(out, "{pad}  const {} = {val_js};", js_ident(&b.name));
                if let Some(ty) = infer_expr_type(app, Some(screen), &b.value, &next_env, None) {
                    next_env.insert(b.name.as_str(), ty);
                }
                next_locals.insert(b.name.as_str());
            }
            emit_js_stmt(out, body, app, screen, &next_env, &next_locals, indent + 1)?;
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(app, Some(screen), scrutinee, env, None);
            let scrut_js = emit_js_expr(scrutinee, app, Some(screen), env, locals, true)?;
            let _ = writeln!(out, "{pad}{{");
            let _ = writeln!(out, "{pad}  const __m = {scrut_js};");
            for (idx, arm) in arms.iter().enumerate() {
                let mut arm_env = env.clone();
                let mut arm_locals = locals.clone();
                let (cond, bind) = emit_js_pattern_cond_and_bind(
                    &arm.pattern,
                    "__m",
                    scrut_ty.as_ref(),
                    app,
                    &mut arm_env,
                    &mut arm_locals,
                );
                let kw = if idx == 0 { "if" } else { "} else if" };
                let _ = writeln!(out, "{pad}  {kw} ({cond}) {{");
                if let Some(b) = bind {
                    let _ = writeln!(out, "{pad}    {b}");
                }
                emit_js_stmt(
                    out,
                    &arm.body,
                    app,
                    screen,
                    &arm_env,
                    &arm_locals,
                    indent + 2,
                )?;
            }
            if !arms.is_empty() {
                let _ = writeln!(out, "{pad}  }}");
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Expr(expr) => match expr {
            Expr::CallCapability { .. } => {
                let code = emit_js_expr(expr, app, Some(screen), env, locals, true)?;
                let _ = writeln!(out, "{pad}{code};");
                Ok(())
            }
            _ => {
                let code = emit_js_expr(expr, app, Some(screen), env, locals, true)?;
                let _ = writeln!(out, "{pad}{code};");
                Ok(())
            }
        },
    }
}

fn emit_js_expr(
    expr: &Expr,
    app: &App,
    screen: Option<&Screen>,
    env: &HashMap<&str, ValueType>,
    locals: &HashSet<&str>,
    top_level: bool,
) -> Result<String, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(i.to_string()),
        Expr::Float(f, _) => Ok(format_number(*f)),
        Expr::Bool(b, _) => Ok(b.to_string()),
        Expr::Str(s, _) => Ok(js_string_literal(s)),
        Expr::Var(name, _) => {
            let ident = js_ident(name);
            if locals.contains(name.as_str()) {
                Ok(ident)
            } else {
                Ok(format!("state.{ident}"))
            }
        }
        Expr::ListLiteral { items, .. } => {
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(emit_js_expr(item, app, screen, env, locals, true)?);
            }
            Ok(format!("[{}]", parts.join(", ")))
        }
        Expr::RecordConstruct { fields, .. } => {
            let mut parts = Vec::with_capacity(fields.len());
            for f in fields {
                let val_js = emit_js_expr(&f.value, app, screen, env, locals, true)?;
                parts.push(format!("{}: {val_js}", js_ident(&f.name)));
            }
            Ok(format!("({{ {} }})", parts.join(", ")))
        }
        Expr::FieldAccess { target, field, .. } => {
            let t = emit_js_expr(target, app, screen, env, locals, false)?;
            Ok(format!("{t}.{}", js_ident(field)))
        }
        Expr::RecordUpdate { base, updates, .. } => {
            let base_js = emit_js_expr(base, app, screen, env, locals, true)?;
            let mut parts = vec![format!("...{base_js}")];
            for u in updates {
                let val_js = emit_js_expr(&u.value, app, screen, env, locals, true)?;
                parts.push(format!("{}: {val_js}", js_ident(&u.name)));
            }
            Ok(format!("({{ {} }})", parts.join(", ")))
        }
        Expr::EnumConstruct {
            variant, payload, ..
        } => {
            let tag = js_string_literal(variant);
            match payload {
                None => Ok(format!("({{ tag: {tag} }})")),
                Some(p) => {
                    let p_js = emit_js_expr(p, app, screen, env, locals, true)?;
                    Ok(format!("({{ tag: {tag}, value: {p_js} }})"))
                }
            }
        }
        Expr::Some(inner, _) => {
            let v = emit_js_expr(inner, app, screen, env, locals, true)?;
            Ok(format!("({{ some: true, value: {v} }})"))
        }
        Expr::None { .. } => Ok("({ some: false })".to_string()),
        Expr::Ok(inner, _) => {
            let v = emit_js_expr(inner, app, screen, env, locals, true)?;
            Ok(format!("({{ ok: true, value: {v} }})"))
        }
        Expr::Err(inner, _) => {
            let v = emit_js_expr(inner, app, screen, env, locals, true)?;
            Ok(format!("({{ ok: false, error: {v} }})"))
        }
        Expr::Let { bindings, body, .. } => {
            let mut next_env = env.clone();
            let mut next_locals = locals.clone();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let val_js = emit_js_expr(&b.value, app, screen, &next_env, &next_locals, true)?;
                stmts.push(format!("const {} = {val_js};", js_ident(&b.name)));
                if let Some(ty) = infer_expr_type(app, screen, &b.value, &next_env, None) {
                    next_env.insert(b.name.as_str(), ty);
                }
                next_locals.insert(b.name.as_str());
            }
            let body_js = emit_js_expr(body, app, screen, &next_env, &next_locals, true)?;
            stmts.push(format!("return {body_js};"));
            Ok(format!("(() => {{ {} }})()", stmts.join(" ")))
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(app, screen, scrutinee, env, None);
            let scrut_js = emit_js_expr(scrutinee, app, screen, env, locals, true)?;
            let mut branches = Vec::with_capacity(arms.len());
            for arm in arms {
                let mut arm_env = env.clone();
                let mut arm_locals = locals.clone();
                let (cond, bind) = emit_js_pattern_cond_and_bind(
                    &arm.pattern,
                    "__m",
                    scrut_ty.as_ref(),
                    app,
                    &mut arm_env,
                    &mut arm_locals,
                );
                let body_js = emit_js_expr(&arm.body, app, screen, &arm_env, &arm_locals, true)?;
                let bind_prefix = bind.map(|b| format!("{b} ")).unwrap_or_default();
                branches.push(format!("if ({cond}) {{ {bind_prefix}return {body_js}; }}"));
            }
            Ok(format!(
                "((__m) => {{ {} }})({scrut_js})",
                branches.join(" ")
            ))
        }
        Expr::Lambda { .. } => Err(CompileError::Internal(
            "inline lambda cannot appear outside higher-order pure call".to_string(),
        )),
        Expr::Unary { op, expr, .. } => {
            let inner = emit_js_expr(expr, app, screen, env, locals, false)?;
            let s = match op {
                UnaryOp::Not => format!("!{inner}"),
                UnaryOp::Neg => format!("-{inner}"),
            };
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let l = emit_js_expr(left, app, screen, env, locals, false)?;
            let r = emit_js_expr(right, app, screen, env, locals, false)?;
            let lt = infer_expr_type(app, screen, left, env, None);
            let rt = infer_expr_type(app, screen, right, env, None);
            if *op == BinaryOp::Div && lt == Some(ValueType::Int) && rt == Some(ValueType::Int) {
                return Ok(format!("Math.trunc({l} / {r})"));
            }
            if matches!(op, BinaryOp::Eq | BinaryOp::Neq) {
                let both_prim = lt.as_ref().is_some_and(ValueType::is_primitive)
                    && rt.as_ref().is_some_and(ValueType::is_primitive);
                if !both_prim {
                    let call = format!("refinelEq({l}, {r})");
                    return Ok(if *op == BinaryOp::Eq {
                        call
                    } else {
                        format!("!{call}")
                    });
                }
            }
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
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
                        let inner = emit_js_expr(other, app, screen, env, locals, true)?;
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
            let c = emit_js_expr(cond, app, screen, env, locals, false)?;
            let t = emit_js_expr(then_expr, app, screen, env, locals, false)?;
            let e = emit_js_expr(else_expr, app, screen, env, locals, false)?;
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
                let arg_js = emit_js_expr(arg0, app, screen, env, locals, true)?;
                Ok(format!("await clipboardCopy({arg_js})"))
            }
            "http/get" => {
                if args.is_empty() || args.len() > 2 {
                    return Err(CompileError::Internal(
                        "http/get expects a URL and optional headers".to_string(),
                    ));
                }
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("http/get requires 1 argument".to_string())
                })?;
                let url_js = emit_js_expr(arg0, app, screen, env, locals, true)?;
                if let Some(headers) = args.get(1) {
                    let headers_js = emit_js_expr(headers, app, screen, env, locals, true)?;
                    Ok(format!("await httpGet({url_js}, {headers_js})"))
                } else {
                    Ok(format!("await httpGet({url_js})"))
                }
            }
            "http/post" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err(CompileError::Internal(
                        "http/post expects a URL, a body, and optional headers".to_string(),
                    ));
                }
                let (Some(url), Some(body)) = (args.first(), args.get(1)) else {
                    return Err(CompileError::Internal(
                        "http/post requires 2 arguments".to_string(),
                    ));
                };
                let url_js = emit_js_expr(url, app, screen, env, locals, true)?;
                let body_js = emit_js_expr(body, app, screen, env, locals, true)?;
                if let Some(headers) = args.get(2) {
                    let headers_js = emit_js_expr(headers, app, screen, env, locals, true)?;
                    Ok(format!("await httpPost({url_js}, {body_js}, {headers_js})"))
                } else {
                    Ok(format!("await httpPost({url_js}, {body_js})"))
                }
            }
            "http/post-json" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err(CompileError::Internal(
                        "http/post-json expects a URL, a JSON body, and optional headers"
                            .to_string(),
                    ));
                }
                let (Some(url), Some(body)) = (args.first(), args.get(1)) else {
                    return Err(CompileError::Internal(
                        "http/post-json requires 2 arguments".to_string(),
                    ));
                };
                let url_js = emit_js_expr(url, app, screen, env, locals, true)?;
                let body_js = emit_js_expr(body, app, screen, env, locals, true)?;
                if let Some(headers) = args.get(2) {
                    let headers_js = emit_js_expr(headers, app, screen, env, locals, true)?;
                    Ok(format!(
                        "await httpPostJson({url_js}, {body_js}, {headers_js})"
                    ))
                } else {
                    Ok(format!("await httpPostJson({url_js}, {body_js})"))
                }
            }
            other => Err(CompileError::Internal(format!(
                "unsupported capability '{other}' on target 'web'"
            ))),
        },
        Expr::Call { name, args, .. } => {
            if is_builtin_pure_fn(name) {
                emit_js_builtin(name, args, app, screen, env, locals)
            } else if app.resolve_function(screen, name).is_some() {
                let mut call_args = Vec::with_capacity(args.len());
                for arg in args {
                    call_args.push(emit_js_expr(arg, app, screen, env, locals, true)?);
                }
                Ok(format!(
                    "{}({})",
                    pure_fn_js_name(name),
                    call_args.join(", ")
                ))
            } else {
                Err(CompileError::Internal(format!(
                    "unknown function '{name}' cannot be compiled"
                )))
            }
        }
    }
}

fn emit_js_callback(
    cb: &Expr,
    param_tys: &[Option<ValueType>],
    app: &App,
    screen: Option<&Screen>,
    env: &HashMap<&str, ValueType>,
    locals: &HashSet<&str>,
) -> Result<String, CompileError> {
    match cb {
        Expr::Lambda { params, body, .. } => {
            let mut body_env = env.clone();
            let mut body_locals = locals.clone();
            let mut p_names = Vec::with_capacity(params.len());
            for (idx, p) in params.iter().enumerate() {
                let ty =
                    p.ty.clone()
                        .or_else(|| param_tys.get(idx).and_then(|t| t.clone()));
                if let Some(t) = ty {
                    body_env.insert(p.name.as_str(), t);
                }
                body_locals.insert(p.name.as_str());
                p_names.push(js_ident(&p.name));
            }
            let body_js = emit_js_expr(body, app, screen, &body_env, &body_locals, true)?;
            Ok(format!("({}) => {body_js}", p_names.join(", ")))
        }
        Expr::Var(fn_name, _) => Ok(pure_fn_js_name(fn_name)),
        _ => Err(CompileError::Internal(
            "expected lambda or pure function callback".to_string(),
        )),
    }
}

fn emit_js_builtin(
    name: &str,
    args: &[Expr],
    app: &App,
    screen: Option<&Screen>,
    env: &HashMap<&str, ValueType>,
    locals: &HashSet<&str>,
) -> Result<String, CompileError> {
    match name {
        "abs" => {
            let a = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            Ok(format!("Math.abs({a})"))
        }
        "min" | "max" => {
            let a = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let b = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("Math.{name}({a}, {b})"))
        }
        "clamp" => {
            let x = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let lo = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            let hi = emit_js_expr(&args[2], app, screen, env, locals, true)?;
            Ok(format!("refinelClamp({x}, {lo}, {hi})"))
        }
        "to-float" => {
            let a = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            Ok(format!("Number({a})"))
        }
        "to-int" => {
            let a = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            Ok(format!("Math.trunc({a})"))
        }
        "trim" => {
            let s = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            Ok(format!("{s}.trim()"))
        }
        "lower" => {
            let s = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            Ok(format!("{s}.toLowerCase()"))
        }
        "upper" => {
            let s = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            Ok(format!("{s}.toUpperCase()"))
        }
        "starts-with?" => {
            let s = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let p = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("{s}.startsWith({p})"))
        }
        "ends-with?" => {
            let s = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let p = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("{s}.endsWith({p})"))
        }
        "contains?" => {
            let t0 = infer_expr_type(app, screen, &args[0], env, None);
            if t0 == Some(ValueType::String) {
                let s = emit_js_expr(&args[0], app, screen, env, locals, false)?;
                let sub = emit_js_expr(&args[1], app, screen, env, locals, true)?;
                Ok(format!("{s}.includes({sub})"))
            } else {
                let xs = emit_js_expr(&args[0], app, screen, env, locals, false)?;
                let needle = emit_js_expr(&args[1], app, screen, env, locals, true)?;
                Ok(format!("{xs}.some((__x) => refinelEq(__x, {needle}))"))
            }
        }
        "replace" => {
            let s = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let from = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            let to = emit_js_expr(&args[2], app, screen, env, locals, true)?;
            Ok(format!("{s}.replaceAll({from}, {to})"))
        }
        "split" => {
            let s = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let sep = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("refinelSplit({s}, {sep})"))
        }
        "join" => {
            let xs = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let sep = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("{xs}.join({sep})"))
        }
        "parse-int" => {
            let s = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            Ok(format!("refinelParseInt({s})"))
        }
        "parse-float" => {
            let s = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            Ok(format!("refinelParseFloat({s})"))
        }
        "len" => {
            let t0 = infer_expr_type(app, screen, &args[0], env, None);
            let a = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            if t0 == Some(ValueType::String) {
                Ok(format!("Array.from({a}).length"))
            } else {
                Ok(format!("{a}.length"))
            }
        }
        "empty?" => {
            let a = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            Ok(format!("({a}.length === 0)"))
        }
        "first" => {
            let xs = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            Ok(format!("refinelNth({xs}, 0)"))
        }
        "last" => {
            let xs = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            Ok(format!(
                "((__l) => __l.length > 0 ? {{ some: true, value: __l[__l.length - 1] }} : {{ some: false }})({xs})"
            ))
        }
        "nth" => {
            let xs = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let idx = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("refinelNth({xs}, {idx})"))
        }
        "append" => {
            let xs = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let item = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("[...{xs}, {item}]"))
        }
        "concat" => {
            let a = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let b = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("[...{a}, ...{b}]"))
        }
        "reverse" => {
            let xs = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            Ok(format!("[...{xs}].reverse()"))
        }
        "take" => {
            let xs = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let n = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("{xs}.slice(0, Math.max(0, {n}))"))
        }
        "drop" => {
            let xs = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let n = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("{xs}.slice(Math.max(0, {n}))"))
        }
        "map" => {
            let elem_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::List(t)) => Some(*t),
                _ => None,
            };
            let xs = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let cb = emit_js_callback(&args[1], &[elem_ty], app, screen, env, locals)?;
            Ok(format!("{xs}.map({cb})"))
        }
        "filter" => {
            let elem_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::List(t)) => Some(*t),
                _ => None,
            };
            let xs = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let cb = emit_js_callback(&args[1], &[elem_ty], app, screen, env, locals)?;
            Ok(format!("{xs}.filter({cb})"))
        }
        "find" => {
            let elem_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::List(t)) => Some(*t),
                _ => None,
            };
            let xs = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let cb = emit_js_callback(&args[1], &[elem_ty], app, screen, env, locals)?;
            Ok(format!("refinelFind({xs}, {cb})"))
        }
        "any?" => {
            let elem_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::List(t)) => Some(*t),
                _ => None,
            };
            let xs = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let cb = emit_js_callback(&args[1], &[elem_ty], app, screen, env, locals)?;
            Ok(format!("{xs}.some({cb})"))
        }
        "all?" => {
            let elem_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::List(t)) => Some(*t),
                _ => None,
            };
            let xs = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let cb = emit_js_callback(&args[1], &[elem_ty], app, screen, env, locals)?;
            Ok(format!("{xs}.every({cb})"))
        }
        "sort-by" | "sort-by-desc" => {
            let elem_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::List(t)) => Some(*t),
                _ => None,
            };
            let xs = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let cb = emit_js_callback(&args[1], &[elem_ty], app, screen, env, locals)?;
            let helper = if name == "sort-by" {
                "refinelSortBy"
            } else {
                "refinelSortByDesc"
            };
            Ok(format!("{helper}({xs}, {cb})"))
        }
        "fold" => {
            let elem_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::List(t)) => Some(*t),
                _ => None,
            };
            let init_ty = infer_expr_type(app, screen, &args[1], env, None);
            let xs = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            let init = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            let cb = emit_js_callback(&args[2], &[init_ty, elem_ty], app, screen, env, locals)?;
            Ok(format!("{xs}.reduce({cb}, {init})"))
        }
        "is-ok" => {
            let r = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            Ok(format!("Boolean({r}.ok)"))
        }
        "is-err" => {
            let r = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            Ok(format!("(!{r}.ok)"))
        }
        "is-some" => {
            let o = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            Ok(format!("Boolean({o}.some)"))
        }
        "is-none" => {
            let o = emit_js_expr(&args[0], app, screen, env, locals, false)?;
            Ok(format!("(!{o}.some)"))
        }
        "unwrap-or" => {
            let b = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let d = emit_js_expr(&args[1], app, screen, env, locals, true)?;
            Ok(format!("refinelUnwrapOr({b}, {d})"))
        }
        "map-ok" => {
            let ok_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::Result { ok, .. }) => Some(*ok),
                _ => None,
            };
            let r = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let cb = emit_js_callback(&args[1], &[ok_ty], app, screen, env, locals)?;
            Ok(format!("refinelMapOk({r}, {cb})"))
        }
        "map-err" => {
            let err_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::Result { err, .. }) => Some(*err),
                _ => None,
            };
            let r = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let cb = emit_js_callback(&args[1], &[err_ty], app, screen, env, locals)?;
            Ok(format!("refinelMapErr({r}, {cb})"))
        }
        "map-some" => {
            let inner_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::Option(t)) => Some(*t),
                _ => None,
            };
            let o = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let cb = emit_js_callback(&args[1], &[inner_ty], app, screen, env, locals)?;
            Ok(format!("refinelMapSome({o}, {cb})"))
        }
        "and-then" => {
            let inner_ty = match infer_expr_type(app, screen, &args[0], env, None) {
                Some(ValueType::Result { ok, .. }) => Some(*ok),
                Some(ValueType::Option(t)) => Some(*t),
                _ => None,
            };
            let b = emit_js_expr(&args[0], app, screen, env, locals, true)?;
            let cb = emit_js_callback(&args[1], &[inner_ty], app, screen, env, locals)?;
            Ok(format!("refinelAndThen({b}, {cb})"))
        }
        other => Err(CompileError::Internal(format!(
            "unsupported pure built-in '{other}' in web target"
        ))),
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
    let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
    let Some(entry) = refinel_core::lookup_icon(canonical) else {
        return String::new();
    };
    let mut body = String::new();
    for shape in &entry.paths {
        if shape.filled {
            let _ = write!(
                body,
                "<path d=\"{}\" fill=\"currentColor\" stroke=\"none\"/>",
                html_escape(&shape.d)
            );
        } else {
            let _ = write!(body, "<path d=\"{}\"/>", html_escape(&shape.d));
        }
    }
    format!(
        "<svg class=\"refinel-icon lucide-{canonical}\" data-refinel-icon=\"{canonical}\" xmlns=\"http://www.w3.org/2000/svg\" width=\"1em\" height=\"1em\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\">{body}</svg>"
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
    let raw = css_selector(screen_name, multi_screen, node_id, false);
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
