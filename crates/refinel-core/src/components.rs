//! Component file resolution, parameterized component expansion, and canonical
//! component source editing.
//!
//! Applications import component modules with `(import "path.rfl")`. Each
//! imported file defines one or more `(component Name ...)` declarations.
//! Components are expanded into ordinary view nodes before verification,
//! runtime execution, and AOT compilation so every existing target renders
//! them without runtime indirection.

use crate::ast::{
    BinaryOp, ComponentDecl, ComponentParam, ComponentParamType, Expr, LetBinding, LiteralValue,
    Pattern, PayloadPattern, PropValue, TokenCategory, UnaryOp, ViewKind, ViewNode,
    parse_app_from_sexpr, parse_component_module_from_sexprs,
};
use crate::document::{ComponentSpec, PropValueSpec};
use crate::printer::render_component_document;
use crate::sexpr::{SExpr, SExprKind, parse_sexpr, parse_sexprs};
use crate::span::{Span, span_to_line_col};
use crate::target::TargetId;
use crate::verify::{
    Diagnostic, Severity, VerifyReport, source_line_excerpt, verify_app_for_target,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

const MAX_COMPONENT_DEPTH: usize = 32;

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
    pub app: crate::ast::App,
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
                    return Err(format!(
                        "import path '{raw}' escapes the project root"
                    ));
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
            let span = err.span;
            return Err(error_report(vec![diagnostic_at(
                main_source,
                "parse_error",
                err.message,
                span,
            )]));
        }
    };
    let raw_app = match parse_app_from_sexpr(main_source, &main_root) {
        Ok(app) => app,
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
        components: Vec::new(),
        loaded: HashSet::new(),
        stack: Vec::new(),
        diagnostics: Vec::new(),
        imports: Vec::new(),
    };

    for import in &raw_app.imports {
        match normalize_import_path(None, &import.path) {
            Ok(key) => {
                if state.is_main_file(&key) {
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

    let mut expanded_app = raw_app.clone();
    let mut expander = Expander {
        components: &state.components,
        virtual_source: &state.virtual_source,
        diagnostics: Vec::new(),
    };
    for screen in &mut expanded_app.screens {
        let mut stack = Vec::new();
        if let Some(view) = expander.expand_host_subtree(&screen.view, None, &mut stack) {
            screen.view = view;
        }
        if !expander.diagnostics.is_empty() {
            break;
        }
    }
    if !expander.diagnostics.is_empty() {
        let mut report = error_report(expander.diagnostics);
        remap_report(&mut report, &state.segments);
        return Err(report);
    }

    Ok(ResolvedApp {
        app: expanded_app,
        main_source: main_source.to_string(),
        virtual_source: state.virtual_source,
        segments: state.segments,
        component_files: state.files,
        components: state.components,
        imports: state.imports,
    })
}

struct ResolveState<F> {
    load: F,
    main_file_name: Option<String>,
    virtual_source: String,
    segments: Vec<SourceSegment>,
    files: BTreeMap<String, String>,
    components: Vec<LoadedComponent>,
    loaded: HashSet<String>,
    stack: Vec<String>,
    diagnostics: Vec<Diagnostic>,
    imports: Vec<String>,
}

impl<F: FnMut(&str) -> Result<String, String>> ResolveState<F> {
    fn is_main_file(&self, key: &str) -> bool {
        self.main_file_name.as_deref() == Some(key)
    }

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
        if self.is_main_file(key) {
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
        let module = match parse_component_module_from_sexprs(&self.virtual_source, &forms) {
            Ok(module) => module,
            Err(err) => {
                let span = err.span();
                let message = match err {
                    crate::ast::ParseError::SExpr(inner) => inner.message,
                    crate::ast::ParseError::Ast { message, .. } => message,
                };
                self.push_virtual_diag("parse_error", message, span);
                return;
            }
        };

        for component in &module.components {
            for param in &component.params {
                if param.name == "id" {
                    self.diagnostics.push(diagnostic_at(
                        &self.virtual_source,
                        "invalid_component_param",
                        "component param cannot be named 'id' because :id selects the instance id",
                        param.name_span,
                    ));
                }
                if let Some(default) = &param.default
                    && let Err(message) = validate_param_value(param, default)
                {
                    self.diagnostics.push(diagnostic_at(
                        &self.virtual_source,
                        "invalid_component_default",
                        message,
                        param.default_span.unwrap_or(param.span),
                    ));
                }
            }
        }

        self.stack.push(key.to_string());
        for import in &module.imports {
            match normalize_import_path(Some(key), &import.path) {
                Ok(dep) => self.load_module(&dep, import.path_span),
                Err(message) => {
                    self.push_virtual_diag("import_error", message, import.path_span);
                }
            }
        }
        self.stack.pop();

        for decl in module.components {
            if self
                .components
                .iter()
                .any(|existing| existing.name == decl.name)
            {
                let message = format!(
                    "duplicate component '{}' (already defined in another file)",
                    decl.name
                );
                self.diagnostics.push(diagnostic_at(
                    &self.virtual_source,
                    "duplicate_component",
                    message,
                    decl.name_span,
                ));
                continue;
            }
            self.components.push(LoadedComponent {
                name: decl.name.clone(),
                file: key.to_string(),
                decl,
            });
        }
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

struct Expander<'a> {
    components: &'a [LoadedComponent],
    virtual_source: &'a str,
    diagnostics: Vec<Diagnostic>,
}

type ParamValues = HashMap<String, PropValue>;
type SubstError = (String, Span);

impl<'a> Expander<'a> {
    fn lookup(&self, name: &str) -> Option<&'a LoadedComponent> {
        self.components.iter().find(|component| component.name == name)
    }

    fn error(&mut self, code: &str, message: impl Into<String>, span: Span) {
        self.diagnostics
            .push(diagnostic_at(self.virtual_source, code, message, span));
    }

    fn fail(&mut self, error: SubstError) {
        self.error("component_error", error.0, error.1);
    }

    fn expand_host_subtree(
        &mut self,
        node: &ViewNode,
        prefix: Option<&str>,
        stack: &mut Vec<String>,
    ) -> Option<ViewNode> {
        let mut id_map = HashMap::new();
        collect_host_id_map(node, prefix, &mut id_map);
        self.expand_host_node(node, prefix, &id_map, stack)
    }

    fn expand_host_node(
        &mut self,
        node: &ViewNode,
        prefix: Option<&str>,
        id_map: &HashMap<String, String>,
        stack: &mut Vec<String>,
    ) -> Option<ViewNode> {
        if node.kind == ViewKind::Component {
            let name = node.component_name.as_deref().unwrap_or("");
            if name == "slot" {
                self.error(
                    "invalid_slot",
                    "(slot) can only be used inside a component template",
                    node.tag_span,
                );
                return None;
            }
            let raw_id = node
                .id
                .as_deref()
                .filter(|id| !id.trim().is_empty())
                .ok_or_else(|| {
                    self.error(
                        "missing_node_id",
                        format!("component '{name}' is missing mandatory :id property"),
                        node.span,
                    );
                })
                .ok()?;
            let final_scope = id_map.get(raw_id).cloned().unwrap_or_else(|| {
                match prefix {
                    Some(prefix) => format!("{prefix}.{raw_id}"),
                    None => raw_id.to_string(),
                }
            });
            let mut invocation = node.clone();
            invocation.id = Some(final_scope.clone());
            rewrite_animate_on_props(&mut invocation.props, id_map);
            return self.expand_component_invocation_scoped(&invocation, &final_scope, stack);
        }

        let mut cloned = node.clone();
        if let Some(id) = &cloned.id
            && let Some(mapped) = id_map.get(id)
        {
            cloned.id = Some(mapped.clone());
        }
        rewrite_animate_on_props(&mut cloned.props, id_map);
        cloned.children = node
            .children
            .iter()
            .map(|child| self.expand_host_node(child, prefix, id_map, stack))
            .collect::<Option<Vec<_>>>()?;
        Some(cloned)
    }

    fn expand_component_invocation_scoped(
        &mut self,
        invocation: &ViewNode,
        final_scope: &str,
        stack: &mut Vec<String>,
    ) -> Option<ViewNode> {
        let name = invocation.component_name.as_deref().unwrap_or("");
        let Some(loaded) = self.lookup(name) else {
            self.error(
                "unknown_component",
                format!(
                    "unknown component '{name}'. Import it with (import \"...\") or define it in a component file"
                ),
                invocation.tag_span,
            );
            return None;
        };
        let decl = loaded.decl.clone();
        if stack.iter().any(|entry| entry == &decl.name) {
            let mut chain = stack.join(" -> ");
            if !chain.is_empty() {
                chain.push_str(" -> ");
            }
            chain.push_str(&decl.name);
            self.error(
                "recursive_component",
                format!("recursive component reference: {chain}"),
                invocation.tag_span,
            );
            return None;
        }
        if stack.len() >= MAX_COMPONENT_DEPTH {
            self.error(
                "component_depth",
                format!("component nesting exceeds {MAX_COMPONENT_DEPTH} levels"),
                invocation.tag_span,
            );
            return None;
        }

        let mut provided: ParamValues = HashMap::new();
        for entry in &invocation.props {
            let Some(param) = decl.params.iter().find(|param| param.name == entry.name) else {
                self.error(
                    "unknown_component_prop",
                    format!("component '{}' has no prop ':{}'", decl.name, entry.name),
                    entry.key_span,
                );
                return None;
            };
            if provided.contains_key(&entry.name) {
                self.error(
                    "duplicate_prop",
                    format!(
                        "duplicate prop ':{}' on component '{}'",
                        entry.name, decl.name
                    ),
                    entry.key_span,
                );
                return None;
            }
            if let Err(message) = validate_param_value(param, &entry.value) {
                self.error("invalid_component_prop", message, entry.value_span);
                return None;
            }
            provided.insert(entry.name.clone(), entry.value.clone());
        }
        let mut params: ParamValues = HashMap::new();
        for param in &decl.params {
            if let Some(value) = provided.remove(&param.name) {
                params.insert(param.name.clone(), value);
            } else if let Some(default) = &param.default {
                params.insert(param.name.clone(), default.clone());
            } else {
                self.error(
                    "missing_component_prop",
                    format!(
                        "component '{}' requires prop ':{}'",
                        decl.name, param.name
                    ),
                    invocation.span,
                );
                return None;
            }
        }

        let template_has_slot = view_contains_slot(&decl.view);
        if !invocation.children.is_empty() && !template_has_slot {
            self.error(
                "unexpected_children",
                format!(
                    "component '{}' does not place children because its view has no (slot)",
                    decl.name
                ),
                invocation.children[0].span,
            );
            return None;
        }
        let mut slot_nodes = Vec::with_capacity(invocation.children.len());
        for child in &invocation.children {
            slot_nodes.push(self.expand_host_subtree(child, Some(final_scope), stack)?);
        }

        if decl.view.kind == ViewKind::Component
            && decl.view.component_name.as_deref() == Some("slot")
        {
            self.error(
                "invalid_slot",
                "component view cannot be a root (slot); wrap it in a layout node",
                decl.view.tag_span,
            );
            return None;
        }

        let mut template_id_map = HashMap::new();
        collect_template_id_map(&decl.view, true, final_scope, &mut template_id_map);
        let empty_bound = HashSet::new();
        stack.push(decl.name.clone());
        let result = self.instantiate_node(
            &decl.view,
            true,
            &params,
            &empty_bound,
            final_scope,
            &template_id_map,
            &slot_nodes,
            stack,
        );
        stack.pop();
        let nodes = result?;
        if nodes.len() != 1 {
            self.error(
                "invalid_component_view",
                format!(
                    "component '{}' must expand to exactly one root view node",
                    decl.name
                ),
                invocation.span,
            );
            return None;
        }
        nodes.into_iter().next()
    }

    #[allow(clippy::too_many_arguments)]
    fn instantiate_node(
        &mut self,
        node: &ViewNode,
        is_root: bool,
        params: &ParamValues,
        bound: &HashSet<String>,
        scope: &str,
        id_map: &HashMap<String, String>,
        slot_nodes: &[ViewNode],
        stack: &mut Vec<String>,
    ) -> Option<Vec<ViewNode>> {
        if node.kind == ViewKind::Component {
            let name = node.component_name.as_deref().unwrap_or("");
            if name == "slot" {
                if is_root {
                    self.error(
                        "invalid_slot",
                        "component view cannot be a root (slot)",
                        node.tag_span,
                    );
                    return None;
                }
                return Some(slot_nodes.to_vec());
            }
            let raw_id = node
                .id
                .as_deref()
                .filter(|id| !id.trim().is_empty())
                .ok_or_else(|| {
                    self.error(
                        "missing_node_id",
                        format!("component '{name}' is missing mandatory :id property"),
                        node.span,
                    );
                })
                .ok()?;
            let final_id = if is_root {
                scope.to_string()
            } else {
                id_map
                    .get(raw_id)
                    .cloned()
                    .unwrap_or_else(|| format!("{scope}.{raw_id}"))
            };
            let mut cloned = node.clone();
            cloned.id = Some(final_id.clone());
            let mut props = cloned.props;
            if let Err(error) = substitute_props(&mut props, params, bound) {
                self.fail(error);
                return None;
            }
            rewrite_animate_on_props(&mut props, id_map);
            cloned.props = props;
            cloned.children = match node
                .children
                .iter()
                .map(|child| substitute_template_keep_ids(child, params, id_map, bound))
                .collect::<Result<Vec<_>, _>>()
            {
                Ok(children) => children,
                Err(error) => {
                    self.fail(error);
                    return None;
                }
            };
            let expanded = self.expand_component_invocation_scoped(&cloned, &final_id, stack)?;
            return Some(vec![expanded]);
        }

        let mut cloned = node.clone();
        if is_root {
            cloned.id = Some(scope.to_string());
        } else if let Some(id) = &cloned.id {
            cloned.id = Some(
                id_map
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| format!("{scope}.{id}")),
            );
        }
        let mut props = cloned.props;
        if let Err(error) = substitute_props(&mut props, params, bound) {
            self.fail(error);
            return None;
        }
        rewrite_animate_on_props(&mut props, id_map);
        cloned.props = props;
        if let Some(condition) = &cloned.condition {
            match substitute_expr(condition, params, bound) {
                Ok(next) => cloned.condition = Some(next),
                Err(error) => {
                    self.fail(error);
                    return None;
                }
            }
        }
        let child_bound = if let Some(for_loop) = &cloned.for_loop {
            match (
                substitute_expr(&for_loop.items, params, bound),
                for_loop
                    .key
                    .as_ref()
                    .map(|key| substitute_expr(key, params, bound))
                    .transpose(),
            ) {
                (Ok(items), Ok(key)) => {
                    let mut next_loop = for_loop.clone();
                    next_loop.items = items;
                    next_loop.key = key;
                    cloned.for_loop = Some(next_loop);
                }
                (Err(error), _) | (_, Err(error)) => {
                    self.fail(error);
                    return None;
                }
            }
            let mut next_bound = bound.clone();
            if let Some(for_loop) = &cloned.for_loop {
                next_bound.insert(for_loop.item_name.clone());
            }
            next_bound
        } else {
            bound.clone()
        };
        let mut children = Vec::with_capacity(node.children.len());
        for child in &node.children {
            let mut expanded = self.instantiate_node(
                child,
                false,
                params,
                &child_bound,
                scope,
                id_map,
                slot_nodes,
                stack,
            )?;
            children.append(&mut expanded);
        }
        cloned.children = children;
        Some(vec![cloned])
    }
}

fn collect_host_id_map(node: &ViewNode, prefix: Option<&str>, out: &mut HashMap<String, String>) {
    if let Some(id) = &node.id {
        let mapped = match (node.kind, prefix) {
            (_, Some(prefix)) => format!("{prefix}.{id}"),
            (_, None) => id.clone(),
        };
        out.insert(id.clone(), mapped);
    }
    if node.kind == ViewKind::Component {
        return;
    }
    for child in &node.children {
        collect_host_id_map(child, prefix, out);
    }
}

fn collect_template_id_map(
    node: &ViewNode,
    is_root: bool,
    scope: &str,
    out: &mut HashMap<String, String>,
) {
    if let Some(id) = &node.id {
        let mapped = if is_root {
            scope.to_string()
        } else {
            format!("{scope}.{id}")
        };
        out.insert(id.clone(), mapped);
    }
    if node.kind == ViewKind::Component {
        return;
    }
    for child in &node.children {
        collect_template_id_map(child, false, scope, out);
    }
}

fn rewrite_animate_on_props(
    props: &mut [crate::ast::PropEntry],
    id_map: &HashMap<String, String>,
) {
    for prop in props {
        if prop.name != "animate-on" {
            continue;
        }
        let PropValue::Literal(LiteralValue::Keyword(raw)) = &prop.value else {
            continue;
        };
        let trimmed = raw.trim().trim_start_matches(':');
        let Some((event, source_id)) = trimmed.split_once('/') else {
            continue;
        };
        if let Some(mapped) = id_map.get(source_id.trim()) {
            prop.value = PropValue::Literal(LiteralValue::Keyword(format!(
                "{}/{}",
                event.trim(),
                mapped
            )));
        }
    }
}

fn view_contains_slot(node: &ViewNode) -> bool {
    if node.kind == ViewKind::Component {
        if node.component_name.as_deref() == Some("slot") {
            return true;
        }
        return node.children.iter().any(view_contains_slot);
    }
    node.children.iter().any(view_contains_slot)
}

fn validate_param_value(param: &ComponentParam, value: &PropValue) -> Result<(), String> {
    let ok = match param.ty {
        ComponentParamType::Any => true,
        ComponentParamType::String => {
            matches!(
                value,
                PropValue::Literal(LiteralValue::Str(_)) | PropValue::Expr { .. }
            )
        }
        ComponentParamType::Number => matches!(
            value,
            PropValue::Literal(LiteralValue::Int(_) | LiteralValue::Float(_))
                | PropValue::Expr { .. }
        ),
        ComponentParamType::Bool => matches!(
            value,
            PropValue::Literal(LiteralValue::Bool(_)) | PropValue::Expr { .. }
        ),
        ComponentParamType::Keyword => matches!(
            value,
            PropValue::Literal(LiteralValue::Keyword(_))
                | PropValue::TokenRef { .. }
                | PropValue::StyleRef { .. }
                | PropValue::IconRef { .. }
        ),
        ComponentParamType::Color => {
            matches!(
                value,
                PropValue::TokenRef {
                    category: TokenCategory::Color,
                    ..
                } | PropValue::Literal(LiteralValue::Str(_))
                    | PropValue::Expr { .. }
            )
        }
        ComponentParamType::Space => {
            matches!(
                value,
                PropValue::TokenRef {
                    category: TokenCategory::Space,
                    ..
                } | PropValue::Literal(LiteralValue::Int(_) | LiteralValue::Float(_))
                    | PropValue::Expr { .. }
            )
        }
        ComponentParamType::Radius => {
            matches!(
                value,
                PropValue::TokenRef {
                    category: TokenCategory::Radius,
                    ..
                } | PropValue::Literal(LiteralValue::Int(_) | LiteralValue::Float(_))
                    | PropValue::Expr { .. }
            )
        }
        ComponentParamType::Style => matches!(value, PropValue::StyleRef { .. }),
        ComponentParamType::Icon => matches!(value, PropValue::IconRef { .. }),
        ComponentParamType::Action => matches!(value, PropValue::ActionCall { .. }),
        ComponentParamType::Bind => matches!(value, PropValue::StateBind { .. }),
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "component prop '{}' expects :{} but got {}",
            param.name,
            param.ty.as_keyword(),
            prop_value_kind(value)
        ))
    }
}

fn prop_value_kind(value: &PropValue) -> &'static str {
    match value {
        PropValue::Literal(LiteralValue::Str(_)) => "a string",
        PropValue::Literal(LiteralValue::Int(_) | LiteralValue::Float(_)) => "a number",
        PropValue::Literal(LiteralValue::Bool(_)) => "a bool",
        PropValue::Literal(LiteralValue::Keyword(_)) => "a keyword",
        PropValue::TokenRef { .. } => "a token reference",
        PropValue::StyleRef { .. } => "a style reference",
        PropValue::IconRef { .. } => "an icon reference",
        PropValue::ActionCall { .. } => "an action call",
        PropValue::StateBind { .. } => "a state binding",
        PropValue::Expr { .. } => "an expression",
    }
}

fn substitute_props(
    props: &mut [crate::ast::PropEntry],
    params: &ParamValues,
    bound: &HashSet<String>,
) -> Result<(), SubstError> {
    for prop in props {
        let next = substitute_prop_value(&prop.value, params, bound)
            .map_err(|(message, _)| (message, prop.value_span))?;
        prop.value = next;
    }
    Ok(())
}

fn substitute_prop_value(
    value: &PropValue,
    params: &ParamValues,
    bound: &HashSet<String>,
) -> Result<PropValue, SubstError> {
    match value {
        PropValue::Literal(_)
        | PropValue::TokenRef { .. }
        | PropValue::StyleRef { .. }
        | PropValue::IconRef { .. } => Ok(value.clone()),
        PropValue::Expr { expr, raw_source } => {
            if let Expr::Var(name, span) = expr
                && !bound.contains(name)
                && let Some(passed) = params.get(name)
            {
                let _ = span;
                return Ok(passed.clone());
            }
            let next = substitute_expr(expr, params, bound)?;
            Ok(PropValue::Expr {
                expr: next,
                raw_source: raw_source.clone(),
            })
        }
        PropValue::ActionCall { name, args } => {
            let next_args = args
                .iter()
                .map(|arg| substitute_expr(arg, params, bound))
                .collect::<Result<Vec<_>, _>>()?;
            if !bound.contains(name)
                && let Some(passed) = params.get(name)
            {
                let PropValue::ActionCall {
                    name: passed_name,
                    args: passed_args,
                } = passed
                else {
                    return Err((
                        format!("action parameter '{name}' requires an action call"),
                        Span::new(0, 0),
                    ));
                };
                if !next_args.is_empty() {
                    return Err((
                        format!(
                            "action parameter '{name}' cannot receive extra arguments inside a component template"
                        ),
                        Span::new(0, 0),
                    ));
                }
                return Ok(PropValue::ActionCall {
                    name: passed_name.clone(),
                    args: passed_args.clone(),
                });
            }
            Ok(PropValue::ActionCall {
                name: name.clone(),
                args: next_args,
            })
        }
        PropValue::StateBind { name } => {
            if !bound.contains(name)
                && let Some(passed) = params.get(name)
            {
                if matches!(passed, PropValue::StateBind { .. }) {
                    return Ok(passed.clone());
                }
                return Err((
                    format!("state binding parameter '{name}' requires a state binding"),
                    Span::new(0, 0),
                ));
            }
            Ok(value.clone())
        }
    }
}

fn substitute_template_keep_ids(
    node: &ViewNode,
    params: &ParamValues,
    id_map: &HashMap<String, String>,
    bound: &HashSet<String>,
) -> Result<ViewNode, SubstError> {
    let mut cloned = node.clone();
    let mut props = cloned.props;
    substitute_props(&mut props, params, bound)?;
    rewrite_animate_on_props(&mut props, id_map);
    cloned.props = props;
    if let Some(condition) = &cloned.condition {
        cloned.condition = Some(substitute_expr(condition, params, bound)?);
    }
    let child_bound = if let Some(for_loop) = &cloned.for_loop {
        let items = substitute_expr(&for_loop.items, params, bound)?;
        let key = for_loop
            .key
            .as_ref()
            .map(|key| substitute_expr(key, params, bound))
            .transpose()?;
        let mut next_loop = for_loop.clone();
        next_loop.items = items;
        next_loop.key = key;
        cloned.for_loop = Some(next_loop);
        let mut next_bound = bound.clone();
        if let Some(for_loop) = &cloned.for_loop {
            next_bound.insert(for_loop.item_name.clone());
        }
        next_bound
    } else {
        bound.clone()
    };
    cloned.children = node
        .children
        .iter()
        .map(|child| substitute_template_keep_ids(child, params, id_map, &child_bound))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(cloned)
}

fn prop_value_to_expr(value: &PropValue, span: Span) -> Result<Expr, SubstError> {
    match value {
        PropValue::Literal(LiteralValue::Str(s)) => Ok(Expr::Str(s.clone(), span)),
        PropValue::Literal(LiteralValue::Int(i)) => Ok(Expr::Int(*i, span)),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(Expr::Float(*f, span)),
        PropValue::Literal(LiteralValue::Bool(b)) => Ok(Expr::Bool(*b, span)),
        PropValue::Literal(LiteralValue::Keyword(kw)) => {
            Ok(Expr::Str(format!(":{kw}"), span))
        }
        PropValue::Expr { expr, .. } => Ok(expr.clone()),
        _ => Err((
            "token, style, icon, action, or state-binding props cannot be used inside an expression"
                .to_string(),
            span,
        )),
    }
}

fn substitute_expr(
    expr: &Expr,
    params: &ParamValues,
    bound: &HashSet<String>,
) -> Result<Expr, SubstError> {
    match expr {
        Expr::Int(_, _) | Expr::Float(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => Ok(expr.clone()),
        Expr::Var(name, span) => {
            if !bound.contains(name)
                && let Some(passed) = params.get(name)
            {
                return prop_value_to_expr(passed, *span);
            }
            Ok(expr.clone())
        }
        Expr::ListLiteral {
            items,
            elem_ty,
            span,
        } => Ok(Expr::ListLiteral {
            items: items
                .iter()
                .map(|item| substitute_expr(item, params, bound))
                .collect::<Result<Vec<_>, _>>()?,
            elem_ty: elem_ty.clone(),
            span: *span,
        }),
        Expr::RecordConstruct {
            type_name,
            fields,
            span,
        } => Ok(Expr::RecordConstruct {
            type_name: type_name.clone(),
            fields: fields
                .iter()
                .map(|field| {
                    Ok(crate::ast::FieldInit {
                        name: field.name.clone(),
                        name_span: field.name_span,
                        value: substitute_expr(&field.value, params, bound)?,
                        span: field.span,
                    })
                })
                .collect::<Result<Vec<_>, SubstError>>()?,
            span: *span,
        }),
        Expr::FieldAccess {
            target,
            field,
            field_span,
            span,
        } => Ok(Expr::FieldAccess {
            target: Box::new(substitute_expr(target, params, bound)?),
            field: field.clone(),
            field_span: *field_span,
            span: *span,
        }),
        Expr::RecordUpdate {
            base,
            updates,
            span,
        } => Ok(Expr::RecordUpdate {
            base: Box::new(substitute_expr(base, params, bound)?),
            updates: updates
                .iter()
                .map(|field| {
                    Ok(crate::ast::FieldInit {
                        name: field.name.clone(),
                        name_span: field.name_span,
                        value: substitute_expr(&field.value, params, bound)?,
                        span: field.span,
                    })
                })
                .collect::<Result<Vec<_>, SubstError>>()?,
            span: *span,
        }),
        Expr::EnumConstruct {
            enum_name,
            variant,
            payload,
            span,
        } => Ok(Expr::EnumConstruct {
            enum_name: enum_name.clone(),
            variant: variant.clone(),
            payload: payload
                .as_ref()
                .map(|inner| substitute_expr(inner, params, bound).map(Box::new))
                .transpose()?,
            span: *span,
        }),
        Expr::Some(inner, span) => Ok(Expr::Some(
            Box::new(substitute_expr(inner, params, bound)?),
            *span,
        )),
        Expr::None { ty, span } => Ok(Expr::None {
            ty: ty.clone(),
            span: *span,
        }),
        Expr::Ok(inner, span) => Ok(Expr::Ok(
            Box::new(substitute_expr(inner, params, bound)?),
            *span,
        )),
        Expr::Err(inner, span) => Ok(Expr::Err(
            Box::new(substitute_expr(inner, params, bound)?),
            *span,
        )),
        Expr::Let {
            bindings,
            body,
            span,
        } => {
            let mut next_bound = bound.clone();
            let mut next_bindings = Vec::with_capacity(bindings.len());
            for binding in bindings {
                let value = substitute_expr(&binding.value, params, &next_bound)?;
                next_bindings.push(LetBinding {
                    name: binding.name.clone(),
                    name_span: binding.name_span,
                    value,
                    span: binding.span,
                });
                next_bound.insert(binding.name.clone());
            }
            Ok(Expr::Let {
                bindings: next_bindings,
                body: Box::new(substitute_expr(body, params, &next_bound)?),
                span: *span,
            })
        }
        Expr::Match {
            scrutinee,
            arms,
            span,
        } => {
            let scrutinee = Box::new(substitute_expr(scrutinee, params, bound)?);
            let mut next_arms = Vec::with_capacity(arms.len());
            for arm in arms {
                let mut arm_bound = bound.clone();
                collect_pattern_bindings(&arm.pattern, &mut arm_bound);
                next_arms.push(crate::ast::ExprMatchArm {
                    pattern: arm.pattern.clone(),
                    body: substitute_expr(&arm.body, params, &arm_bound)?,
                    span: arm.span,
                });
            }
            Ok(Expr::Match {
                scrutinee,
                arms: next_arms,
                span: *span,
            })
        }
        Expr::Lambda { params: lparams, body, span } => {
            let mut next_bound = bound.clone();
            for param in lparams {
                next_bound.insert(param.name.clone());
            }
            Ok(Expr::Lambda {
                params: lparams.clone(),
                body: Box::new(substitute_expr(body, params, &next_bound)?),
                span: *span,
            })
        }
        Expr::Binary {
            op,
            left,
            right,
            span,
        } => Ok(Expr::Binary {
            op: *op,
            left: Box::new(substitute_expr(left, params, bound)?),
            right: Box::new(substitute_expr(right, params, bound)?),
            span: *span,
        }),
        Expr::Unary { op, expr, span } => Ok(Expr::Unary {
            op: *op,
            expr: Box::new(substitute_expr(expr, params, bound)?),
            span: *span,
        }),
        Expr::StrConcat { args, span } => Ok(Expr::StrConcat {
            args: args
                .iter()
                .map(|arg| substitute_expr(arg, params, bound))
                .collect::<Result<Vec<_>, _>>()?,
            span: *span,
        }),
        Expr::CallCapability {
            capability,
            args,
            span,
        } => Ok(Expr::CallCapability {
            capability: capability.clone(),
            args: args
                .iter()
                .map(|arg| substitute_expr(arg, params, bound))
                .collect::<Result<Vec<_>, _>>()?,
            span: *span,
        }),
        Expr::Call { name, args, span } => Ok(Expr::Call {
            name: name.clone(),
            args: args
                .iter()
                .map(|arg| substitute_expr(arg, params, bound))
                .collect::<Result<Vec<_>, _>>()?,
            span: *span,
        }),
        Expr::If {
            cond,
            then_expr,
            else_expr,
            span,
        } => Ok(Expr::If {
            cond: Box::new(substitute_expr(cond, params, bound)?),
            then_expr: Box::new(substitute_expr(then_expr, params, bound)?),
            else_expr: Box::new(substitute_expr(else_expr, params, bound)?),
            span: *span,
        }),
    }
}

fn collect_pattern_bindings(pattern: &Pattern, bound: &mut HashSet<String>) {
    match pattern {
        Pattern::Binding(name, _) => {
            bound.insert(name.clone());
        }
        Pattern::Some { inner, .. }
        | Pattern::Ok { inner, .. }
        | Pattern::Err { inner, .. } => {
            if let PayloadPattern::Binding(name, _) = inner {
                bound.insert(name.clone());
            }
        }
        Pattern::EnumVariant { payload, .. } => {
            if let Some(PayloadPattern::Binding(name, _)) = payload {
                bound.insert(name.clone());
            }
        }
        Pattern::Wildcard(_)
        | Pattern::Int(_, _)
        | Pattern::Bool(_, _)
        | Pattern::Str(_, _)
        | Pattern::None(_) => {}
    }
}

pub fn validate_component_spec(component: &ComponentSpec) -> Result<(), String> {
    if !crate::ast::is_valid_component_name(&component.name) {
        return Err(format!(
            "component name '{}' must be PascalCase starting with an uppercase letter",
            component.name
        ));
    }
    let mut seen = HashSet::new();
    for param in &component.params {
        if !crate::ast::is_valid_component_param_name(&param.name) {
            return Err(format!(
                "component param name '{}' must use lower-case letters, digits, '_' or '-'",
                param.name
            ));
        }
        if param.name == "id" {
            return Err(
                "component param cannot be named 'id' because :id selects the instance id"
                    .to_string(),
            );
        }
        if !seen.insert(param.name.as_str()) {
            return Err(format!("duplicate component param '{}'", param.name));
        }
        if let Some(default) = &param.default {
            let ast_value = prop_value_spec_to_ast(default)?;
            let dummy_param = ComponentParam {
                name: param.name.clone(),
                name_span: Span::new(0, 0),
                ty: param.ty,
                ty_span: None,
                default: None,
                default_span: None,
                span: Span::new(0, 0),
            };
            validate_param_value(&dummy_param, &ast_value)?;
        }
    }
    Ok(())
}

fn prop_value_spec_to_ast(value: &PropValueSpec) -> Result<PropValue, String> {
    Ok(match value {
        PropValueSpec::Literal(lit) => PropValue::Literal(lit.clone()),
        PropValueSpec::TokenRef { category, name } => PropValue::TokenRef {
            category: *category,
            name: name.clone(),
            raw: format!(":{}/{}", category.as_str(), name),
        },
        PropValueSpec::StyleRef(name) => PropValue::StyleRef {
            name: name.clone(),
            raw: format!(":style/{name}"),
        },
        PropValueSpec::IconRef(name) => PropValue::IconRef {
            name: name.clone(),
            raw: format!(":icon/{name}"),
        },
        PropValueSpec::ActionCall { name, args } => PropValue::ActionCall {
            name: name.clone(),
            args: args_to_ast_exprs(args)?,
        },
        PropValueSpec::StateBind(name) => PropValue::StateBind { name: name.clone() },
        PropValueSpec::Expr(expr) => PropValue::Expr {
            expr: expr_spec_to_ast(expr, Span::new(0, 0))?,
            raw_source: String::new(),
        },
    })
}

fn args_to_ast_exprs(args: &[crate::document::ExprSpec]) -> Result<Vec<Expr>, String> {
    args.iter()
        .map(|arg| expr_spec_to_ast(arg, Span::new(0, 0)))
        .collect()
}

fn expr_spec_to_ast(
    expr: &crate::document::ExprSpec,
    span: Span,
) -> Result<Expr, String> {
    use crate::document::{ExprSpec, PatternSpec, PayloadPatternSpec};
    let _ = PatternSpec::from_ast;
    let _ = PayloadPatternSpec::Wildcard;
    Ok(match expr {
        ExprSpec::Int(value) => Expr::Int(*value, span),
        ExprSpec::Float(value) => Expr::Float(*value, span),
        ExprSpec::Bool(value) => Expr::Bool(*value, span),
        ExprSpec::Str(value) => Expr::Str(value.clone(), span),
        ExprSpec::Var(name) => Expr::Var(name.clone(), span),
        ExprSpec::List { items, elem_type } => Expr::ListLiteral {
            items: args_to_ast_exprs(items)?,
            elem_ty: elem_type
                .as_ref()
                .map(type_spec_to_ast)
                .transpose()?,
            span,
        },
        ExprSpec::Record { type_name, fields } => Expr::RecordConstruct {
            type_name: type_name.clone(),
            fields: fields
                .iter()
                .map(|(name, value)| {
                    Ok(crate::ast::FieldInit {
                        name: name.clone(),
                        name_span: span,
                        value: expr_spec_to_ast(value, span)?,
                        span,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
            span,
        },
        ExprSpec::Field { target, field } => Expr::FieldAccess {
            target: Box::new(expr_spec_to_ast(target, span)?),
            field: field.clone(),
            field_span: span,
            span,
        },
        ExprSpec::RecordUpdate { base, updates } => Expr::RecordUpdate {
            base: Box::new(expr_spec_to_ast(base, span)?),
            updates: updates
                .iter()
                .map(|(name, value)| {
                    Ok(crate::ast::FieldInit {
                        name: name.clone(),
                        name_span: span,
                        value: expr_spec_to_ast(value, span)?,
                        span,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
            span,
        },
        ExprSpec::EnumVariant {
            enum_name,
            variant,
            payload,
        } => Expr::EnumConstruct {
            enum_name: enum_name.clone(),
            variant: variant.clone(),
            payload: payload
                .as_ref()
                .map(|inner| expr_spec_to_ast(inner, span).map(Box::new))
                .transpose()?,
            span,
        },
        ExprSpec::Some(inner) => Expr::Some(Box::new(expr_spec_to_ast(inner, span)?), span),
        ExprSpec::None { ty } => Expr::None {
            ty: ty.as_ref().map(type_spec_to_ast).transpose()?,
            span,
        },
        ExprSpec::Ok(inner) => Expr::Ok(Box::new(expr_spec_to_ast(inner, span)?), span),
        ExprSpec::Err(inner) => Expr::Err(Box::new(expr_spec_to_ast(inner, span)?), span),
        ExprSpec::Let { bindings, body } => Expr::Let {
            bindings: bindings
                .iter()
                .map(|binding| {
                    Ok(LetBinding {
                        name: binding.name.clone(),
                        name_span: span,
                        value: expr_spec_to_ast(&binding.value, span)?,
                        span,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
            body: Box::new(expr_spec_to_ast(body, span)?),
            span,
        },
        ExprSpec::Match { scrutinee, arms } => Expr::Match {
            scrutinee: Box::new(expr_spec_to_ast(scrutinee, span)?),
            arms: arms
                .iter()
                .map(|arm| {
                    Ok(crate::ast::ExprMatchArm {
                        pattern: pattern_spec_to_ast(&arm.pattern, span)?,
                        body: expr_spec_to_ast(&arm.body, span)?,
                        span,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
            span,
        },
        ExprSpec::Lambda { params, body } => Expr::Lambda {
            params: params
                .iter()
                .map(|param| {
                    Ok(crate::ast::ParamDecl {
                        name: param.name.clone(),
                        ty: param.ty.as_ref().map(type_spec_to_ast).transpose()?,
                        span,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
            body: Box::new(expr_spec_to_ast(body, span)?),
            span,
        },
        ExprSpec::Binary { op, left, right } => Expr::Binary {
            op: parse_binary_op(op)?,
            left: Box::new(expr_spec_to_ast(left, span)?),
            right: Box::new(expr_spec_to_ast(right, span)?),
            span,
        },
        ExprSpec::Unary { op, expr } => Expr::Unary {
            op: parse_unary_op(op)?,
            expr: Box::new(expr_spec_to_ast(expr, span)?),
            span,
        },
        ExprSpec::StrConcat { args } => Expr::StrConcat {
            args: args_to_ast_exprs(args)?,
            span,
        },
        ExprSpec::CallCapability { name, args } => Expr::CallCapability {
            capability: name.clone(),
            args: args_to_ast_exprs(args)?,
            span,
        },
        ExprSpec::Call { name, args } => Expr::Call {
            name: name.clone(),
            args: args_to_ast_exprs(args)?,
            span,
        },
        ExprSpec::If {
            cond,
            then_expr,
            else_expr,
        } => Expr::If {
            cond: Box::new(expr_spec_to_ast(cond, span)?),
            then_expr: Box::new(expr_spec_to_ast(then_expr, span)?),
            else_expr: Box::new(expr_spec_to_ast(else_expr, span)?),
            span,
        },
    })
}

fn pattern_spec_to_ast(pattern: &crate::document::PatternSpec, span: Span) -> Result<Pattern, String> {
    use crate::document::{PatternSpec, PayloadPatternSpec};
    let payload = |payload: &PayloadPatternSpec| match payload {
        PayloadPatternSpec::Wildcard => PayloadPattern::Wildcard(span),
        PayloadPatternSpec::Binding(name) => PayloadPattern::Binding(name.clone(), span),
    };
    Ok(match pattern {
        PatternSpec::Wildcard => Pattern::Wildcard(span),
        PatternSpec::Binding(name) => Pattern::Binding(name.clone(), span),
        PatternSpec::Int(value) => Pattern::Int(*value, span),
        PatternSpec::Bool(value) => Pattern::Bool(*value, span),
        PatternSpec::Str(value) => Pattern::Str(value.clone(), span),
        PatternSpec::None => Pattern::None(span),
        PatternSpec::Some { binding } => Pattern::Some {
            inner: payload(binding),
            span,
        },
        PatternSpec::Ok { binding } => Pattern::Ok {
            inner: payload(binding),
            span,
        },
        PatternSpec::Err { binding } => Pattern::Err {
            inner: payload(binding),
            span,
        },
        PatternSpec::EnumVariant {
            enum_name,
            variant,
            payload: inner,
        } => Pattern::EnumVariant {
            enum_name: enum_name.clone(),
            variant: variant.clone(),
            payload: inner.as_ref().map(payload),
            span,
        },
    })
}

fn type_spec_to_ast(ty: &crate::document::TypeSpec) -> Result<crate::ast::ValueType, String> {
    use crate::ast::ValueType;
    use crate::document::TypeSpec;
    Ok(match ty {
        TypeSpec::Int => ValueType::Int,
        TypeSpec::Float => ValueType::Float,
        TypeSpec::Bool => ValueType::Bool,
        TypeSpec::String => ValueType::String,
        TypeSpec::Unit => ValueType::Unit,
        TypeSpec::Named(name) => ValueType::Named(name.clone()),
        TypeSpec::List(inner) => {
            ValueType::List(Box::new(type_spec_to_ast(inner)?))
        }
        TypeSpec::Option(inner) => {
            ValueType::Option(Box::new(type_spec_to_ast(inner)?))
        }
        TypeSpec::Result { ok, err } => ValueType::Result {
            ok: Box::new(type_spec_to_ast(ok)?),
            err: Box::new(type_spec_to_ast(err)?),
        },
    })
}

fn parse_binary_op(op: &str) -> Result<BinaryOp, String> {
    Ok(match op {
        "+" | "add" => BinaryOp::Add,
        "-" | "sub" => BinaryOp::Sub,
        "*" | "mul" => BinaryOp::Mul,
        "/" | "div" => BinaryOp::Div,
        "%" | "mod" => BinaryOp::Mod,
        "==" | "eq" => BinaryOp::Eq,
        "!=" | "neq" => BinaryOp::Neq,
        "<" | "lt" => BinaryOp::Lt,
        "<=" | "lte" => BinaryOp::Lte,
        ">" | "gt" => BinaryOp::Gt,
        ">=" | "gte" => BinaryOp::Gte,
        "&&" | "and" => BinaryOp::And,
        "||" | "or" => BinaryOp::Or,
        other => return Err(format!("unknown binary operator '{other}'")),
    })
}

fn parse_unary_op(op: &str) -> Result<UnaryOp, String> {
    Ok(match op {
        "!" | "not" => UnaryOp::Not,
        "-" | "neg" => UnaryOp::Neg,
        other => return Err(format!("unknown unary operator '{other}'")),
    })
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

pub fn component_files_from_resolved(resolved: &ResolvedApp) -> BTreeMap<String, String> {
    resolved.component_files.clone()
}
