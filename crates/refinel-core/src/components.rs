//! Imported component files: resolution, diagnostics remapping, and source editing.
//!
//! Applications import component files with `(import "path.rfl")`. Imported
//! files contain `(component Name ...)` declarations (and optionally nested
//! imports). All components are parsed and expanded by [`crate::component`]
//! before verification, runtime execution, and AOT compilation.

use crate::ast::{
    App, ComponentDecl, ComponentParamKind, LiteralValue, PropValue, TokenCategory, ValueType,
    ViewKind, parse_app_from_sexpr_with_components, parse_import,
};
use crate::document::{ComponentParamSpec, ComponentSpec, PropValueSpec};
use crate::printer::render_component_document;
use crate::sexpr::{SExpr, SExprKind, parse_sexpr, parse_sexprs};
use crate::span::{Span, span_to_line_col};
use crate::target::TargetId;
use crate::verify::{
    Diagnostic, Severity, VerifyReport, source_line_excerpt, verify_app_for_target,
};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct SourceSegment {
    pub file: Option<String>,
    pub source: String,
    pub offset: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedComponent {
    pub name: String,
    pub file: String,
    pub decl: ComponentDecl,
}

#[derive(Debug, Clone)]
pub struct ResolvedApp {
    pub app: App,
    pub main_source: String,
    pub virtual_source: String,
    pub segments: Vec<SourceSegment>,
    pub component_files: BTreeMap<String, String>,
    pub components: Vec<LoadedComponent>,
    pub imports: Vec<String>,
}

impl ResolvedApp {
    pub fn verify(&self, target: Option<TargetId>) -> VerifyReport {
        let mut report = verify_app_for_target(&self.virtual_source, &self.app, target);
        remap_report(&mut report, &self.segments);
        report
    }

    pub fn component_specs(&self) -> Vec<ComponentSpec> {
        self.components
            .iter()
            .map(|component| ComponentSpec::from_decl(&component.decl, &component.file))
            .collect()
    }
}

pub fn normalize_import_path(importing_file: Option<&str>, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("import path cannot be empty".to_string());
    }
    let normalized_separators = trimmed.replace('\\', "/");
    if normalized_separators.starts_with('/')
        || normalized_separators
            .chars()
            .nth(1)
            .is_some_and(|ch| ch == ':')
    {
        return Err(format!(
            "import path '{raw}' must be relative to the project"
        ));
    }
    let mut parts: Vec<&str> = importing_file
        .and_then(|file| file.rsplit_once('/').map(|(dir, _)| dir))
        .map(|dir| dir.split('/').filter(|part| !part.is_empty()).collect())
        .unwrap_or_default();
    for segment in normalized_separators.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(format!("import path '{raw}' escapes the project root"));
                }
            }
            segment if segment.contains('\0') => {
                return Err(format!("import path '{raw}' contains an invalid character"));
            }
            segment => parts.push(segment),
        }
    }
    if parts.is_empty() {
        return Err(format!("import path '{raw}' must name a .rfl file"));
    }
    let key = parts.join("/");
    if !key.ends_with(".rfl") {
        return Err(format!("import path '{raw}' must end with '.rfl'"));
    }
    if let Some(importing) = importing_file
        && key == importing
    {
        return Err(format!("file '{raw}' cannot import itself"));
    }
    Ok(key)
}

pub fn default_component_file_path(name: &str) -> String {
    let mut file_stem = String::new();
    let mut prev_was_lower_or_digit = false;
    for ch in name.chars() {
        if ch.is_ascii_uppercase() {
            if prev_was_lower_or_digit && !file_stem.is_empty() {
                file_stem.push('_');
            }
            file_stem.push(ch.to_ascii_lowercase());
            prev_was_lower_or_digit = false;
        } else if ch.is_ascii_alphanumeric() {
            file_stem.push(ch.to_ascii_lowercase());
            prev_was_lower_or_digit = true;
        } else {
            file_stem.push('_');
            prev_was_lower_or_digit = false;
        }
    }
    if file_stem.is_empty() {
        file_stem.push_str("component");
    }
    format!("components/{file_stem}.rfl")
}

pub fn resolve_app_from_path(
    main_source: &str,
    main_path: &Path,
) -> Result<ResolvedApp, VerifyReport> {
    let root = main_path.parent().unwrap_or_else(|| Path::new("."));
    let main_file_name = main_path
        .file_name()
        .and_then(|name| name.to_str())
        .map(String::from);
    resolve_app(main_source, main_file_name.as_deref(), |rel| {
        std::fs::read_to_string(root.join(rel))
            .map_err(|err| format!("failed to read component file '{rel}': {err}"))
    })
}

pub fn resolve_app<F>(
    main_source: &str,
    main_file_name: Option<&str>,
    load: F,
) -> Result<ResolvedApp, VerifyReport>
where
    F: FnMut(&str) -> Result<String, String>,
{
    let main_root = match parse_sexpr(main_source) {
        Ok(root) => root,
        Err(err) => {
            return Err(error_report(vec![diagnostic_at(
                main_source,
                "parse_error",
                err.message,
                err.span,
            )]));
        }
    };

    let mut state = ResolveState {
        load,
        main_file_name: main_file_name.map(String::from),
        virtual_source: main_source.to_string(),
        segments: vec![SourceSegment {
            file: None,
            source: main_source.to_string(),
            offset: 0,
            end: main_source.len(),
        }],
        files: BTreeMap::new(),
        component_forms: Vec::new(),
        loaded: HashSet::new(),
        stack: Vec::new(),
        diagnostics: Vec::new(),
        imports: Vec::new(),
    };

    let main_items = match main_root.as_list() {
        Some(items) if items.len() >= 2 && items[0].as_symbol() == Some("app") => items,
        _ => {
            return Err(error_report(vec![diagnostic_at(
                main_source,
                "parse_error",
                "top-level form must start with (app <Name> ...)",
                main_root.span,
            )]));
        }
    };
    for section in &main_items[2..] {
        let Some(items) = section.as_list() else {
            continue;
        };
        if items.first().and_then(SExpr::as_symbol) != Some("import") {
            continue;
        }
        let import = match parse_import(main_source, section) {
            Ok(import) => import,
            Err(err) => {
                let span = err.span();
                let message = match err {
                    crate::ast::ParseError::SExpr(inner) => inner.message,
                    crate::ast::ParseError::Ast { message, .. } => message,
                };
                return Err(error_report(vec![diagnostic_at(
                    main_source,
                    "parse_error",
                    message,
                    span,
                )]));
            }
        };
        match normalize_import_path(None, &import.path) {
            Ok(key) => {
                if state.main_file_name.as_deref() == Some(key.as_str()) {
                    state.push_virtual_diag(
                        "import_error",
                        "cannot import the main app file itself",
                        import.path_span,
                    );
                    continue;
                }
                if !state.imports.contains(&key) {
                    state.imports.push(key.clone());
                }
                state.load_module(&key, import.path_span);
            }
            Err(message) => state.push_virtual_diag("import_error", message, import.path_span),
        }
    }

    if !state.diagnostics.is_empty() {
        let mut report = error_report(state.diagnostics);
        remap_report(&mut report, &state.segments);
        return Err(report);
    }

    let app = match parse_app_from_sexpr_with_components(
        &state.virtual_source,
        &main_root,
        &state.component_forms,
    ) {
        Ok(app) => app,
        Err(err) => {
            let span = err.span();
            let message = match err {
                crate::ast::ParseError::SExpr(inner) => inner.message,
                crate::ast::ParseError::Ast { message, .. } => message,
            };
            let mut report = error_report(vec![diagnostic_at(
                &state.virtual_source,
                "parse_error",
                message,
                span,
            )]);
            remap_report(&mut report, &state.segments);
            return Err(report);
        }
    };

    let components = app
        .components
        .iter()
        .filter_map(|decl| {
            let segment = state
                .segments
                .iter()
                .rev()
                .find(|seg| decl.span.start >= seg.offset && decl.span.start <= seg.end)?;
            let file = segment.file.clone()?;
            Some(LoadedComponent {
                name: decl.name.clone(),
                file,
                decl: decl.clone(),
            })
        })
        .collect();

    Ok(ResolvedApp {
        app,
        main_source: main_source.to_string(),
        virtual_source: state.virtual_source,
        segments: state.segments,
        component_files: state.files,
        components,
        imports: state.imports,
    })
}

struct ResolveState<F> {
    load: F,
    main_file_name: Option<String>,
    virtual_source: String,
    segments: Vec<SourceSegment>,
    files: BTreeMap<String, String>,
    component_forms: Vec<SExpr>,
    loaded: HashSet<String>,
    stack: Vec<String>,
    diagnostics: Vec<Diagnostic>,
    imports: Vec<String>,
}

impl<F: FnMut(&str) -> Result<String, String>> ResolveState<F> {
    fn push_virtual_diag(&mut self, code: &str, message: impl Into<String>, span: Span) {
        self.diagnostics.push(diagnostic_at(
            &self.virtual_source,
            code,
            message,
            span,
        ));
    }

    fn load_module(&mut self, key: &str, import_span: Span) {
        if self.stack.iter().any(|entry| entry == key) {
            let mut chain = self.stack.join(" -> ");
            if !chain.is_empty() {
                chain.push_str(" -> ");
            }
            chain.push_str(key);
            self.push_virtual_diag(
                "circular_import",
                format!("circular component import: {chain}"),
                import_span,
            );
            return;
        }
        if self.loaded.contains(key) {
            return;
        }
        if self.main_file_name.as_deref() == Some(key) {
            self.push_virtual_diag(
                "import_error",
                format!("cannot import the main app file itself: '{key}'"),
                import_span,
            );
            return;
        }
        let source = match (self.load)(key) {
            Ok(source) => source,
            Err(message) => {
                self.push_virtual_diag(
                    "import_error",
                    format!("failed to load import '{key}': {message}"),
                    import_span,
                );
                return;
            }
        };
        if !self.virtual_source.ends_with('\n') {
            self.virtual_source.push('\n');
        }
        let offset = self.virtual_source.len();
        self.virtual_source.push_str(&source);
        let end = self.virtual_source.len();
        self.segments.push(SourceSegment {
            file: Some(key.to_string()),
            source: source.clone(),
            offset,
            end,
        });
        self.files.insert(key.to_string(), source.clone());

        let mut forms = match parse_sexprs(&source) {
            Ok(forms) => forms,
            Err(err) => {
                let span = Span::new(offset + err.span.start, offset + err.span.end);
                self.push_virtual_diag("parse_error", err.message, span);
                return;
            }
        };
        for form in &mut forms {
            shift_sexpr_spans(form, offset);
        }

        let mut nested_imports = Vec::new();
        let mut module_components = Vec::new();
        for form in &forms {
            let Some(items) = form.as_list() else {
                self.push_virtual_diag(
                    "parse_error",
                    "component file form must be a list (import ...) or (component ...)",
                    form.span,
                );
                continue;
            };
            let Some(head) = items.first().and_then(SExpr::as_symbol) else {
                self.push_virtual_diag("parse_error", "expected form tag", form.span);
                continue;
            };
            match head {
                "import" => match parse_import(&self.virtual_source, form) {
                    Ok(import) => nested_imports.push(import),
                    Err(err) => {
                        let span = err.span();
                        let message = match err {
                            crate::ast::ParseError::SExpr(inner) => inner.message,
                            crate::ast::ParseError::Ast { message, .. } => message,
                        };
                        self.push_virtual_diag("parse_error", message, span);
                    }
                },
                "component" => module_components.push(form.clone()),
                other => self.push_virtual_diag(
                    "parse_error",
                    format!(
                        "unknown component file form '{other}' (expected import or component)"
                    ),
                    form.span,
                ),
            }
        }

        self.stack.push(key.to_string());
        for import in &nested_imports {
            match normalize_import_path(Some(key), &import.path) {
                Ok(dep) => self.load_module(&dep, import.path_span),
                Err(message) => self.push_virtual_diag("import_error", message, import.path_span),
            }
        }
        self.stack.pop();
        self.component_forms.extend(module_components);
        self.loaded.insert(key.to_string());
    }
}

fn shift_sexpr_spans(expr: &mut SExpr, offset: usize) {
    expr.span = Span::new(expr.span.start + offset, expr.span.end + offset);
    match &mut expr.kind {
        SExprKind::List(items) | SExprKind::Vector(items) => {
            for item in items {
                shift_sexpr_spans(item, offset);
            }
        }
        _ => {}
    }
}

fn error_report(diagnostics: Vec<Diagnostic>) -> VerifyReport {
    VerifyReport {
        valid: false,
        diagnostics,
    }
}

fn diagnostic_at(
    source: &str,
    code: &str,
    message: impl Into<String>,
    span: Span,
) -> Diagnostic {
    let loc = span_to_line_col(source, span.start);
    Diagnostic {
        severity: Severity::Error,
        code: code.to_string(),
        message: message.into(),
        span,
        line: loc.line,
        column: loc.column,
        line_text: source_line_excerpt(source, loc.line, loc.column),
        file: None,
    }
}

pub fn remap_report(report: &mut VerifyReport, segments: &[SourceSegment]) {
    for diag in &mut report.diagnostics {
        let start = diag.span.start;
        let segment = segments
            .iter()
            .rev()
            .find(|segment| start >= segment.offset && start <= segment.end);
        let Some(segment) = segment else {
            continue;
        };
        let local_start = start
            .saturating_sub(segment.offset)
            .min(segment.source.len());
        let local_end = diag
            .span
            .end
            .saturating_sub(segment.offset)
            .min(segment.source.len())
            .max(local_start);
        let loc = span_to_line_col(&segment.source, local_start);
        diag.file = segment.file.clone();
        diag.span = Span::new(local_start, local_end);
        diag.line = loc.line;
        diag.column = loc.column;
        diag.line_text = source_line_excerpt(&segment.source, loc.line, loc.column);
    }
}

pub fn validate_component_spec(component: &ComponentSpec) -> Result<(), String> {
    let name = component.name.trim();
    if name.is_empty()
        || name.contains('/')
        || !name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
    {
        return Err(format!(
            "component name '{name}' must start with an uppercase letter, like Card"
        ));
    }
    if ViewKind::from_tag(name).is_some() || name == "slot" {
        return Err(format!("component name '{name}' is reserved for a built-in node"));
    }
    let mut seen = HashSet::new();
    for param in &component.params {
        let p_name = param.name.as_str();
        if p_name.is_empty()
            || p_name.contains('/')
            || matches!(p_name, "id" | "none" | "true" | "false")
        {
            return Err(format!("invalid component parameter name '{p_name}'"));
        }
        if !seen.insert(p_name) {
            return Err(format!(
                "duplicate parameter '{p_name}' in component '{name}'"
            ));
        }
        if let Some(default) = &param.default {
            validate_param_default(name, param, default)?;
        }
    }
    Ok(())
}

fn prop_value_spec_to_ast(value: &PropValueSpec) -> Result<PropValue, String> {
    match value {
        PropValueSpec::Literal(lit) => Ok(PropValue::Literal(lit.clone())),
        PropValueSpec::TokenRef { category, name } => Ok(PropValue::TokenRef {
            category: *category,
            name: name.clone(),
            raw: format!(":{}/{}", category.as_str(), name),
        }),
        PropValueSpec::StyleRef(name) => Ok(PropValue::StyleRef {
            name: name.clone(),
            raw: format!(":style/{name}"),
        }),
        PropValueSpec::IconRef(name) => Ok(PropValue::IconRef {
            name: name.clone(),
            raw: format!(":icon/{name}"),
        }),
        PropValueSpec::AssetRef(name) => Ok(PropValue::AssetRef {
            name: name.clone(),
            raw: format!(":asset/{name}"),
        }),
        PropValueSpec::LinearGradient { angle, stops } => Ok(PropValue::LinearGradient(
            crate::ast::LinearGradient {
                angle: *angle,
                angle_span: crate::span::Span::new(0, 0),
                stops: stops
                    .iter()
                    .map(|s| crate::ast::GradientStop {
                        color: s.color.clone(),
                        position: s.position,
                        color_span: crate::span::Span::new(0, 0),
                        position_span: None,
                        span: crate::span::Span::new(0, 0),
                    })
                    .collect(),
                span: crate::span::Span::new(0, 0),
            },
        )),
        PropValueSpec::RadialGradient { stops } => Ok(PropValue::RadialGradient(
            crate::ast::RadialGradient {
                stops: stops
                    .iter()
                    .map(|s| crate::ast::GradientStop {
                        color: s.color.clone(),
                        position: s.position,
                        color_span: crate::span::Span::new(0, 0),
                        position_span: None,
                        span: crate::span::Span::new(0, 0),
                    })
                    .collect(),
                span: crate::span::Span::new(0, 0),
            },
        )),
        PropValueSpec::ActionCall { .. } => {
            Err("action parameters cannot have default values".to_string())
        }
        PropValueSpec::StateBind(_) => {
            Err("state bindings cannot be used as component defaults".to_string())
        }
        PropValueSpec::Expr(_) => Err("expression defaults are not supported".to_string()),
    }
}

fn validate_param_default(
    component: &str,
    param: &ComponentParamSpec,
    default: &PropValueSpec,
) -> Result<(), String> {
    let value = prop_value_spec_to_ast(default)?;
    let ok = match (&param.kind, &value) {
        (ComponentParamKind::Action, _) => false,
        (ComponentParamKind::Value(ValueType::Int), PropValue::Literal(LiteralValue::Int(_))) => {
            true
        }
        (
            ComponentParamKind::Value(ValueType::Float),
            PropValue::Literal(LiteralValue::Int(_) | LiteralValue::Float(_)),
        ) => true,
        (
            ComponentParamKind::Value(ValueType::Bool),
            PropValue::Literal(LiteralValue::Bool(_)),
        ) => true,
        (
            ComponentParamKind::Value(ValueType::String),
            PropValue::Literal(LiteralValue::Str(_)),
        ) => true,
        (ComponentParamKind::Value(ValueType::Unit), _) => false,
        (
            ComponentParamKind::Value(
                ValueType::Named(_)
                | ValueType::List(_)
                | ValueType::Option(_)
                | ValueType::Result { .. },
            ),
            PropValue::Literal(lit),
        ) if !matches!(lit, LiteralValue::Keyword(_)) => true,
        (ComponentParamKind::Value(_), _) => false,
        (ComponentParamKind::Color, PropValue::Literal(LiteralValue::Str(_))) => true,
        (
            ComponentParamKind::Color,
            PropValue::TokenRef {
                category: TokenCategory::Color,
                ..
            },
        ) => true,
        (
            ComponentParamKind::Space,
            PropValue::TokenRef {
                category: TokenCategory::Space,
                ..
            },
        ) => true,
        (
            ComponentParamKind::Radius,
            PropValue::TokenRef {
                category: TokenCategory::Radius,
                ..
            },
        ) => true,
        (
            ComponentParamKind::Space | ComponentParamKind::Radius,
            PropValue::Literal(LiteralValue::Int(_) | LiteralValue::Float(_)),
        ) => true,
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "default value for parameter '{}' of component '{component}' does not match {}",
            param.name,
            param.kind.display_name()
        ))
    }
}

pub fn upsert_component_source(source: &str, component: &ComponentSpec) -> Result<String, String> {
    validate_component_spec(component)?;
    let rendered = render_component_document(component)?;
    if source.trim().is_empty() {
        let mut out = rendered;
        out.push('\n');
        return Ok(out);
    }
    let forms = parse_sexprs(source).map_err(|err| err.to_string())?;
    let mut existing = None;
    for form in &forms {
        if let Some(items) = form.as_list()
            && items.len() >= 2
            && items[0].as_symbol() == Some("component")
            && items[1].as_symbol() == Some(component.name.as_str())
        {
            existing = Some(form.span);
            break;
        }
    }
    if let Some(span) = existing {
        Ok(format!(
            "{}{}{}",
            &source[..span.start],
            rendered,
            &source[span.end..]
        ))
    } else {
        let mut out = source.trim_end().to_string();
        out.push_str("\n\n");
        out.push_str(&rendered);
        out.push('\n');
        Ok(out)
    }
}

pub fn remove_component_source(source: &str, name: &str) -> Result<Option<String>, String> {
    let forms = parse_sexprs(source).map_err(|err| err.to_string())?;
    let mut spans = Vec::new();
    for form in &forms {
        if let Some(items) = form.as_list()
            && items.len() >= 2
            && items[0].as_symbol() == Some("component")
            && items[1].as_symbol() == Some(name)
        {
            let line_start = source[..form.span.start]
                .rfind('\n')
                .map(|idx| idx + 1)
                .unwrap_or(0);
            let line_end = source[form.span.end..]
                .find('\n')
                .map(|rel| form.span.end + rel + 1)
                .unwrap_or(source.len());
            spans.push((line_start, line_end));
        }
    }
    if spans.is_empty() {
        return Err(format!("component '{name}' not found"));
    }
    spans.sort_by_key(|(start, _)| std::cmp::Reverse(*start));
    let mut out = source.to_string();
    for (start, end) in spans {
        out.replace_range(start..end, "");
    }
    let has_components = parse_sexprs(&out)
        .map(|remaining| {
            remaining.iter().any(|form| {
                form.as_list()
                    .and_then(|items| items.first())
                    .and_then(SExpr::as_symbol)
                    == Some("component")
            })
        })
        .unwrap_or(false);
    if !has_components {
        return Ok(None);
    }
    Ok(Some(format!("{}\n", out.trim())))
}

pub fn parse_component_param_kind(value: &serde_json::Value) -> Result<ComponentParamKind, String> {
    crate::document::component_param_kind_from_json(value)
}

pub fn render_component_spec(component: &ComponentSpec) -> Result<String, String> {
    render_component_document(component)
}
