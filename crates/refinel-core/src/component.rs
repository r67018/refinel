//! User-defined, stateless components.
//!
//! ```text
//! (component Card [title :string accent :color on-open :action]
//!   (view
//!     (vstack :id "root" :bg accent
//!       (text :id "title" :value title)
//!       (slot)
//!       (button :id "open" :label "Open" :on-tap (call on-open)))))
//!
//! (Card :id "profile" :title "Ryosei" :accent :color/primary :on-open (call open)
//!   (text :id "bio" :value "Hello"))
//! ```
//!
//! Instances are expanded statically while parsing, so every consumer of
//! [`App::screens`](crate::ast::App) only sees built-in view nodes. Node ids
//! inside an instance are namespaced as `<instance-id>/<inner-id>` and the
//! root node takes the instance id.

use crate::ast::{
    ComponentArg, ComponentDecl, ComponentInstance, ComponentParam, ComponentParamKind, Expr,
    LiteralValue, ParseError, Pattern, PayloadPattern, PropEntry, PropValue, TokenCategory,
    ViewKind, ViewNode, parse_animation_trigger_keyword, parse_expr, parse_prop_value, parse_type,
    parse_view_node,
};
use crate::sexpr::SExpr;
use crate::span::Span;
use crate::verify::is_prop_allowed;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Placeholder color used when checking a component body on its own.
pub(crate) const PLACEHOLDER_COLOR: &str = "#000000";

/// Parsing context for view nodes.
pub(crate) struct ViewCtx<'c> {
    pub components: &'c HashMap<String, ComponentDecl>,
    /// The component whose body is being parsed, if any.
    pub current: Option<(&'c str, &'c [ComponentParam])>,
}

impl<'c> ViewCtx<'c> {
    pub fn new(components: &'c HashMap<String, ComponentDecl>) -> Self {
        Self {
            components,
            current: None,
        }
    }

    fn enclosing_param(&self, name: &str) -> Option<&'c ComponentParam> {
        self.current
            .and_then(|(_, params)| params.iter().find(|p| p.name == name))
    }
}

struct ComponentHeader<'s> {
    name: String,
    name_span: Span,
    params: Vec<ComponentParam>,
    body: &'s SExpr,
    span: Span,
}

fn is_reserved_component_name(name: &str) -> bool {
    ViewKind::from_tag(name).is_some() || name == "slot"
}

fn parse_header<'s>(source: &str, expr: &'s SExpr) -> Result<ComponentHeader<'s>, ParseError> {
    let items = expr.as_list().unwrap_or(&[]);
    const FORM: &str =
        "component must have form (component <Name> [<param> <Type> ...] (view <node>)) or (component <Name> (params (<param> <Type> [default]) ...) (view <node>))";
    if items.len() != 3 && items.len() != 4 {
        return Err(ParseError::ast(source, FORM, expr.span));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "component name must be a symbol", items[1].span))?
        .to_string();
    let name_span = items[1].span;
    if is_reserved_component_name(&name) {
        return Err(ParseError::ast(
            source,
            format!("component name '{name}' is reserved for a built-in node"),
            name_span,
        ));
    }
    if name.contains('/') || !name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        return Err(ParseError::ast(
            source,
            format!("component name '{name}' must start with an uppercase letter, like Card"),
            name_span,
        ));
    }

    let (params_expr, view_expr) = if items.len() == 4 {
        (Some(&items[2]), &items[3])
    } else {
        (None, &items[2])
    };
    let mut params: Vec<ComponentParam> = Vec::new();
    if let Some(params_expr) = params_expr {
        if let Some(param_vec) = params_expr.as_vector() {
            if !param_vec.len().is_multiple_of(2) {
                return Err(ParseError::ast(
                    source,
                    "every component parameter needs a type: [<name> <Type> ...]",
                    params_expr.span,
                ));
            }
            for pair in param_vec.chunks(2) {
                let p_name = parse_param_name(source, &pair[0])?;
                ensure_unique_param(source, &params, &p_name, &name, pair[0].span)?;
                let kind = parse_param_kind(source, &pair[1])?;
                params.push(ComponentParam {
                    name: p_name,
                    name_span: pair[0].span,
                    kind,
                    kind_span: pair[1].span,
                    default: None,
                    default_span: None,
                    span: Span::new(pair[0].span.start, pair[1].span.end),
                });
            }
        } else if let Some(list) = params_expr.as_list()
            && list.first().and_then(SExpr::as_symbol) == Some("params")
        {
            for entry in &list[1..] {
                let p_items = entry.as_list().ok_or_else(|| {
                    ParseError::ast(
                        source,
                        "component param must be (<name> <Type> [default])",
                        entry.span,
                    )
                })?;
                if p_items.len() != 2 && p_items.len() != 3 {
                    return Err(ParseError::ast(
                        source,
                        "component param must be (<name> <Type> [default])",
                        entry.span,
                    ));
                }
                let p_name = parse_param_name(source, &p_items[0])?;
                ensure_unique_param(source, &params, &p_name, &name, p_items[0].span)?;
                let kind = parse_param_kind(source, &p_items[1])?;
                let (default, default_span) = if p_items.len() == 3 {
                    (
                        Some(parse_param_default(source, &p_name, &kind, &p_items[2])?),
                        Some(p_items[2].span),
                    )
                } else {
                    (None, None)
                };
                params.push(ComponentParam {
                    name: p_name,
                    name_span: p_items[0].span,
                    kind,
                    kind_span: p_items[1].span,
                    default,
                    default_span,
                    span: entry.span,
                });
            }
        } else {
            return Err(ParseError::ast(
                source,
                "component parameters must be a vector [<name> <Type> ...] or (params (<name> <Type> [default]) ...)",
                params_expr.span,
            ));
        }
    }

    let view = view_expr.as_list().unwrap_or(&[]);
    if view.first().and_then(SExpr::as_symbol) != Some("view") || view.len() != 2 {
        return Err(ParseError::ast(
            source,
            "component body must be (view <node>) with exactly one root node",
            view_expr.span,
        ));
    }

    Ok(ComponentHeader {
        name,
        name_span,
        params,
        body: &view[1],
        span: expr.span,
    })
}

fn parse_param_name(source: &str, expr: &SExpr) -> Result<String, ParseError> {
    let p_name = expr
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "parameter name must be a symbol", expr.span))?
        .to_string();
    if p_name.contains('/') || matches!(p_name.as_str(), "id" | "none" | "true" | "false") {
        return Err(ParseError::ast(
            source,
            format!("invalid component parameter name '{p_name}'"),
            expr.span,
        ));
    }
    Ok(p_name)
}

fn ensure_unique_param(
    source: &str,
    params: &[ComponentParam],
    p_name: &str,
    component: &str,
    span: Span,
) -> Result<(), ParseError> {
    if params.iter().any(|p| p.name == p_name) {
        return Err(ParseError::ast(
            source,
            format!("duplicate parameter '{p_name}' in component '{component}'"),
            span,
        ));
    }
    Ok(())
}

fn parse_param_kind(source: &str, expr: &SExpr) -> Result<ComponentParamKind, ParseError> {
    Ok(match expr.as_keyword() {
        Some("action") => ComponentParamKind::Action,
        Some("color") => ComponentParamKind::Color,
        Some("space") => ComponentParamKind::Space,
        Some("radius") => ComponentParamKind::Radius,
        _ => ComponentParamKind::Value(parse_type(source, expr)?),
    })
}

fn parse_param_default(
    source: &str,
    name: &str,
    kind: &ComponentParamKind,
    expr: &SExpr,
) -> Result<PropValue, ParseError> {
    if *kind == ComponentParamKind::Action {
        return Err(ParseError::ast(
            source,
            format!("action parameter '{name}' cannot have a default value"),
            expr.span,
        ));
    }
    let value = if expr.as_vector().is_some() {
        PropValue::Expr {
            expr: parse_expr(source, expr)?,
            raw_source: expr.span.slice(source).to_string(),
        }
    } else {
        parse_prop_value(source, "component-arg", expr)?
    };
    if arg_value_matches(kind, &value) && default_type_matches(kind, &value) {
        Ok(value)
    } else {
        Err(ParseError::ast(
            source,
            format!(
                "default value for parameter '{name}' does not match {}",
                kind.display_name()
            ),
            expr.span,
        ))
    }
}

fn default_type_matches(kind: &ComponentParamKind, value: &PropValue) -> bool {
    let ComponentParamKind::Value(ty) = kind else {
        return true;
    };
    match (ty, value) {
        (crate::ast::ValueType::Int, PropValue::Literal(LiteralValue::Int(_))) => true,
        (
            crate::ast::ValueType::Float,
            PropValue::Literal(LiteralValue::Int(_) | LiteralValue::Float(_)),
        ) => true,
        (crate::ast::ValueType::Bool, PropValue::Literal(LiteralValue::Bool(_))) => true,
        (crate::ast::ValueType::String, PropValue::Literal(LiteralValue::Str(_))) => true,
        (crate::ast::ValueType::Unit, _) => false,
        (
            crate::ast::ValueType::Named(_)
            | crate::ast::ValueType::List(_)
            | crate::ast::ValueType::Option(_)
            | crate::ast::ValueType::Result { .. },
            PropValue::Expr { .. },
        ) => true,
        _ => false,
    }
}

fn collect_component_refs(expr: &SExpr, names: &HashSet<&str>, out: &mut Vec<(String, Span)>) {
    if let Some(items) = expr.as_list() {
        if let Some(head) = items.first().and_then(SExpr::as_symbol)
            && names.contains(head)
        {
            out.push((head.to_string(), items[0].span));
        }
        for item in items {
            collect_component_refs(item, names, out);
        }
    } else if let Some(items) = expr.as_vector() {
        for item in items {
            collect_component_refs(item, names, out);
        }
    }
}

/// Parses every `(component ...)` section, expanding nested instances in
/// dependency order. Returned declarations keep source order.
pub(crate) fn parse_components(
    source: &str,
    exprs: &[&SExpr],
) -> Result<Vec<ComponentDecl>, ParseError> {
    let mut headers: Vec<ComponentHeader> = Vec::with_capacity(exprs.len());
    for expr in exprs {
        let header = parse_header(source, expr)?;
        if headers.iter().any(|h| h.name == header.name) {
            return Err(ParseError::ast(
                source,
                format!("duplicate component '{}'", header.name),
                header.name_span,
            ));
        }
        headers.push(header);
    }

    let names: HashSet<&str> = headers.iter().map(|h| h.name.as_str()).collect();
    let deps: Vec<Vec<(String, Span)>> = headers
        .iter()
        .map(|h| {
            let mut out = Vec::new();
            collect_component_refs(h.body, &names, &mut out);
            out
        })
        .collect();
    let index: HashMap<&str, usize> = headers
        .iter()
        .enumerate()
        .map(|(i, h)| (h.name.as_str(), i))
        .collect();

    // Depth-first topological order with cycle detection.
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        None,
        Visiting,
        Done,
    }
    fn visit(
        source: &str,
        i: usize,
        headers: &[ComponentHeader],
        deps: &[Vec<(String, Span)>],
        index: &HashMap<&str, usize>,
        marks: &mut [Mark],
        order: &mut Vec<usize>,
    ) -> Result<(), ParseError> {
        marks[i] = Mark::Visiting;
        for (dep, span) in &deps[i] {
            let j = index[dep.as_str()];
            match marks[j] {
                Mark::Done => {}
                Mark::Visiting => {
                    return Err(ParseError::ast(
                        source,
                        format!(
                            "component '{}' cannot contain itself through '{dep}'",
                            headers[i].name
                        ),
                        *span,
                    ));
                }
                Mark::None => visit(source, j, headers, deps, index, marks, order)?,
            }
        }
        marks[i] = Mark::Done;
        order.push(i);
        Ok(())
    }
    let mut marks = vec![Mark::None; headers.len()];
    let mut order = Vec::with_capacity(headers.len());
    for i in 0..headers.len() {
        if marks[i] == Mark::None {
            visit(source, i, &headers, &deps, &index, &mut marks, &mut order)?;
        }
    }

    let mut parsed: HashMap<String, ComponentDecl> = HashMap::new();
    for i in order {
        let header = &headers[i];
        let ctx = ViewCtx {
            components: &parsed,
            current: Some((header.name.as_str(), header.params.as_slice())),
        };
        let view = parse_view_node(source, header.body, &ctx)?;
        if view.is_slot {
            return Err(ParseError::ast(
                source,
                "(slot) cannot be the root of a component; put it inside a stack or box",
                view.span,
            ));
        }
        let slot_spans = collect_slot_spans(&view);
        if slot_spans.len() > 1 {
            return Err(ParseError::ast(
                source,
                format!("component '{}' can contain only one (slot)", header.name),
                slot_spans[1],
            ));
        }
        let decl = ComponentDecl {
            name: header.name.clone(),
            name_span: header.name_span,
            params: header.params.clone(),
            view,
            span: header.span,
        };
        // Surface misuse of parameters even when the component has no instance yet.
        check_view_for(&decl).map_err(|e| ParseError::ast(source, e.message, e.span))?;
        parsed.insert(decl.name.clone(), decl);
    }

    Ok(headers
        .iter()
        .map(|h| parsed.remove(&h.name).expect("component parsed"))
        .collect())
}

fn collect_slot_spans(node: &ViewNode) -> Vec<Span> {
    fn visit(node: &ViewNode, out: &mut Vec<Span>) {
        if node.is_slot {
            out.push(node.span);
        }
        for child in &node.children {
            visit(child, out);
        }
    }
    let mut out = Vec::new();
    visit(node, &mut out);
    out
}

/// Builds the `(slot)` marker node.
pub(crate) fn slot_marker(
    source: &str,
    items: &[SExpr],
    span: Span,
    ctx: &ViewCtx,
) -> Result<ViewNode, ParseError> {
    if ctx.current.is_none() {
        return Err(ParseError::ast(
            source,
            "(slot) can only be used inside a component definition",
            span,
        ));
    }
    if items.len() > 1 {
        return Err(ParseError::ast(
            source,
            "(slot) takes no properties or children",
            items[1].span,
        ));
    }
    Ok(ViewNode {
        id: None,
        id_span: None,
        kind: ViewKind::Box,
        tag_span: items[0].span,
        props: Vec::new(),
        states: Vec::new(),
        condition: None,
        for_loop: None,
        children: Vec::new(),
        span,
        props_insert_offset: items[0].span.end,
        component: None,
        instance: None,
        is_slot: true,
    })
}

fn parse_action_arg(
    source: &str,
    param: &ComponentParam,
    val: &SExpr,
    ctx: &ViewCtx,
) -> Result<PropValue, ParseError> {
    let message = format!(
        "parameter ':{}' expects a callback like (call <action>)",
        param.name
    );
    let items = val
        .as_list()
        .ok_or_else(|| ParseError::ast(source, message.clone(), val.span))?;
    if items.len() < 2 || items[0].as_symbol() != Some("call") {
        return Err(ParseError::ast(source, message, val.span));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "action name must be a symbol", items[1].span))?
        .to_string();
    let mut args = Vec::new();
    for arg in &items[2..] {
        args.push(parse_expr(source, arg)?);
    }
    if !args.is_empty()
        && ctx
            .enclosing_param(&name)
            .is_some_and(|p| p.kind == ComponentParamKind::Action)
    {
        return Err(ParseError::ast(
            source,
            format!(
                "callback '{name}' cannot take arguments here; pass them where the component is used"
            ),
            val.span,
        ));
    }
    Ok(PropValue::ActionCall { name, args })
}

fn passes_enclosing_param(value: &PropValue, kind: &ComponentParamKind, ctx: &ViewCtx) -> bool {
    match value {
        PropValue::Expr {
            expr: Expr::Var(name, _),
            ..
        } => ctx.enclosing_param(name).is_some_and(|p| &p.kind == kind),
        _ => false,
    }
}

fn parse_component_arg(
    source: &str,
    component: &str,
    param: &ComponentParam,
    val: &SExpr,
    ctx: &ViewCtx,
) -> Result<PropValue, ParseError> {
    if param.kind == ComponentParamKind::Action {
        return parse_action_arg(source, param, val, ctx);
    }
    // A neutral property name keeps parse_prop_value from applying the special
    // handling of :bind, :style, and :on-tap. List literals are only valid as
    // component arguments, so they are parsed as expressions here.
    let value = if val.as_vector().is_some() {
        PropValue::Expr {
            expr: parse_expr(source, val)?,
            raw_source: val.span.slice(source).to_string(),
        }
    } else {
        parse_prop_value(source, "component-arg", val)?
    };
    let ok = arg_value_matches(&param.kind, &value)
        || passes_enclosing_param(&value, &param.kind, ctx);
    if !ok {
        let expected = match &param.kind {
            ComponentParamKind::Value(ty) => format!("a {} value", ty.display_name()),
            ComponentParamKind::Color => {
                "a color token like :color/primary or a hex color".to_string()
            }
            ComponentParamKind::Space => "a space token like :space/md or a number".to_string(),
            ComponentParamKind::Radius => "a radius token like :radius/md or a number".to_string(),
            ComponentParamKind::Action => unreachable!(),
        };
        return Err(ParseError::ast(
            source,
            format!(
                "argument ':{}' of component '{component}' expects {expected}",
                param.name
            ),
            val.span,
        ));
    }
    Ok(value)
}

fn arg_value_matches(kind: &ComponentParamKind, value: &PropValue) -> bool {
    match (kind, value) {
        (ComponentParamKind::Value(_), PropValue::Literal(LiteralValue::Keyword(_))) => false,
        (ComponentParamKind::Value(_), PropValue::Literal(_) | PropValue::Expr { .. }) => true,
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
        )
        | (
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
        (ComponentParamKind::Action, PropValue::ActionCall { .. }) => true,
        _ => false,
    }
}

/// Parses `(<Component> :id "..." :<param> <value> ... <child>...)` and
/// returns the expanded view tree.
pub(crate) fn parse_instance(
    source: &str,
    expr: &SExpr,
    items: &[SExpr],
    decl: &ComponentDecl,
    ctx: &ViewCtx,
) -> Result<ViewNode, ParseError> {
    let mut id: Option<(String, Span)> = None;
    let mut args: Vec<ComponentArg> = Vec::new();
    let mut overrides: Vec<PropEntry> = Vec::new();
    let mut props_insert_offset = items[0].span.end;
    let mut idx = 1;
    while idx < items.len() {
        let Some(key) = items[idx].as_keyword() else {
            break;
        };
        let key_span = items[idx].span;
        let Some(val) = items.get(idx + 1) else {
            return Err(ParseError::ast(
                source,
                format!("property ':{key}' is missing a value"),
                key_span,
            ));
        };
        props_insert_offset = val.span.end;
        if key == "id" {
            let raw = val.as_str().ok_or_else(|| {
                ParseError::ast(source, ":id value must be a string literal", val.span)
            })?;
            id = Some((raw.to_string(), val.span));
        } else if decl.find_param(key).is_none() && is_prop_allowed(decl.view.kind, key) {
            // A built-in property of the root node overrides the definition
            // for this instance only.
            if overrides.iter().any(|p| p.name == key) {
                return Err(ParseError::ast(
                    source,
                    format!("duplicate property ':{key}'"),
                    key_span,
                ));
            }
            overrides.push(PropEntry {
                name: key.to_string(),
                key_span,
                value_span: val.span,
                full_span: Span::new(key_span.start, val.span.end),
                value: parse_prop_value(source, key, val)?,
                style_origin: None,
            });
        } else {
            let param = decl.find_param(key).ok_or_else(|| {
                let available = if decl.params.is_empty() {
                    "it takes no parameters".to_string()
                } else {
                    format!(
                        "parameters: {}",
                        decl.params
                            .iter()
                            .map(|p| format!(":{}", p.name))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                ParseError::ast(
                    source,
                    format!(
                        "component '{}' has no parameter ':{key}', and ':{key}' is not a property of its root '{}' node ({available})",
                        decl.name,
                        decl.view.kind.as_str()
                    ),
                    key_span,
                )
            })?;
            if args.iter().any(|a| a.name == key) {
                return Err(ParseError::ast(
                    source,
                    format!("duplicate argument ':{key}'"),
                    key_span,
                ));
            }
            let value = parse_component_arg(source, &decl.name, param, val, ctx)?;
            args.push(ComponentArg {
                name: key.to_string(),
                kind: param.kind.clone(),
                value,
                explicit: true,
                key_span,
                value_span: val.span,
            });
        }
        idx += 2;
    }

    let (id, id_span) = id.ok_or_else(|| {
        ParseError::ast(
            source,
            format!("component '{}' requires an :id", decl.name),
            expr.span,
        )
    })?;
    if id.trim().is_empty() {
        return Err(ParseError::ast(
            source,
            "view node :id cannot be empty",
            id_span,
        ));
    }
    let missing: Vec<String> = decl
        .params
        .iter()
        .filter(|p| p.default.is_none() && !args.iter().any(|a| a.name == p.name))
        .map(|p| format!(":{}", p.name))
        .collect();
    if !missing.is_empty() {
        return Err(ParseError::ast(
            source,
            format!(
                "component '{}' is missing argument(s) {}",
                decl.name,
                missing.join(", ")
            ),
            expr.span,
        ));
    }
    for param in &decl.params {
        if !args.iter().any(|arg| arg.name == param.name)
            && let Some(default) = &param.default
        {
            args.push(ComponentArg {
                name: param.name.clone(),
                kind: param.kind.clone(),
                value: default.clone(),
                explicit: false,
                key_span: param.name_span,
                value_span: param.default_span.unwrap_or(param.span),
            });
        }
    }

    let mut children = Vec::new();
    for child in &items[idx..] {
        children.push(parse_view_node(source, child, ctx)?);
    }
    if !children.is_empty() && !decl.has_slot() {
        return Err(ParseError::ast(
            source,
            format!(
                "component '{}' does not accept child nodes; add (slot) to its definition",
                decl.name
            ),
            children[0].span,
        ));
    }

    let call = CallSite {
        id,
        id_span,
        args,
        overrides,
        props_insert_offset,
        span: expr.span,
    };
    expand(decl, ctx, call, children).map_err(|e| ParseError::ast(source, e.message, e.span))
}

struct CallSite {
    id: String,
    id_span: Span,
    args: Vec<ComponentArg>,
    overrides: Vec<PropEntry>,
    /// Where new instance properties are written at the call site.
    props_insert_offset: usize,
    span: Span,
}

fn expand(
    decl: &ComponentDecl,
    ctx: &ViewCtx,
    call: CallSite,
    children: Vec<ViewNode>,
) -> Result<ViewNode, SubstError> {
    let CallSite {
        id,
        id_span,
        args,
        overrides,
        props_insert_offset,
        span: call_span,
    } = call;
    let mut root = decl.view.clone();
    let original_root_id = root.id.clone();
    let mut body_ids = HashSet::new();
    collect_ids(&root, &mut body_ids);

    let bindings: Vec<ArgValue> = args
        .iter()
        .map(|a| ArgValue {
            name: a.name.clone(),
            kind: a.kind.clone(),
            value: a.value.clone(),
            span: Some(a.value_span),
        })
        .collect();
    substitute(&mut root, bindings)?;

    prefix_ids(
        &mut root,
        true,
        &id,
        original_root_id.as_deref(),
        &body_ids,
        &decl.name,
    );
    root.id = Some(id);
    root.id_span = Some(id_span);
    root.span = call_span;
    root.props_insert_offset = props_insert_offset;
    // Overrides are applied after substitution because they belong to the
    // call site scope, not the component body.
    let instance_overrides = overrides.clone();
    for prop in overrides {
        match root.props.iter_mut().find(|p| p.name == prop.name) {
            Some(existing) => *existing = prop,
            None => root.props.push(prop),
        }
    }
    let slot_children = children.clone();
    root.component = ctx.current.map(|(name, _)| name.to_string());
    root.instance = Some(Box::new(ComponentInstance {
        component: decl.name.clone(),
        args,
        overrides: instance_overrides,
        slot_children,
        call_span,
    }));

    let mut pending = Some(children);
    fill_slot(&mut root, &mut pending);
    Ok(root)
}

/// The component body with parameters replaced by type-correct placeholders
/// and the slot removed, used to check the definition on its own.
pub fn component_check_view(decl: &ComponentDecl) -> ViewNode {
    check_view_for(decl).unwrap_or_else(|_| decl.view.clone())
}

fn check_view_for(decl: &ComponentDecl) -> Result<ViewNode, SubstError> {
    let bindings = decl
        .params
        .iter()
        .map(|p| ArgValue {
            name: p.name.clone(),
            kind: p.kind.clone(),
            value: match &p.kind {
                ComponentParamKind::Value(_) => PropValue::Expr {
                    expr: Expr::Var(p.name.clone(), p.name_span),
                    raw_source: p.name.clone(),
                },
                ComponentParamKind::Action => PropValue::ActionCall {
                    name: p.name.clone(),
                    args: Vec::new(),
                },
                ComponentParamKind::Color => {
                    PropValue::Literal(LiteralValue::Str(PLACEHOLDER_COLOR.to_string()))
                }
                ComponentParamKind::Space | ComponentParamKind::Radius => {
                    PropValue::Literal(LiteralValue::Int(0))
                }
            },
            span: None,
        })
        .collect();
    let mut view = decl.view.clone();
    substitute(&mut view, bindings)?;
    let mut none = Some(Vec::new());
    fill_slot(&mut view, &mut none);
    Ok(view)
}

fn collect_ids(node: &ViewNode, out: &mut HashSet<String>) {
    if let Some(id) = &node.id {
        out.insert(id.clone());
    }
    for child in &node.children {
        collect_ids(child, out);
    }
}

fn prefix_ids(
    node: &mut ViewNode,
    is_root: bool,
    instance_id: &str,
    original_root_id: Option<&str>,
    body_ids: &HashSet<String>,
    component: &str,
) {
    let map_id = |raw: &str| -> String {
        if Some(raw) == original_root_id {
            instance_id.to_string()
        } else {
            format!("{instance_id}/{raw}")
        }
    };
    if !is_root && let Some(id) = node.id.as_mut() {
        *id = map_id(id);
    }
    for prop in node
        .props
        .iter_mut()
        .chain(node.states.iter_mut().flat_map(|s| s.props.iter_mut()))
    {
        if prop.name != "animate-on" {
            continue;
        }
        if let PropValue::Literal(LiteralValue::Keyword(kw)) = &mut prop.value
            && let Some((event, source_id)) = parse_animation_trigger_keyword(kw)
            && body_ids.contains(source_id)
        {
            let colon = if kw.starts_with(':') { ":" } else { "" };
            *kw = format!("{colon}{event}/{}", map_id(source_id));
        }
    }
    if node.component.is_none() {
        node.component = Some(component.to_string());
    }
    for child in &mut node.children {
        prefix_ids(
            child,
            false,
            instance_id,
            original_root_id,
            body_ids,
            component,
        );
    }
}

/// Replaces the slot marker with `children`. Returns true when a slot exists.
fn fill_slot(node: &mut ViewNode, children: &mut Option<Vec<ViewNode>>) -> bool {
    if let Some(pos) = node.children.iter().position(|c| c.is_slot) {
        let replacement = children.take().unwrap_or_default();
        node.children.splice(pos..=pos, replacement);
        return true;
    }
    node.children
        .iter_mut()
        .any(|child| fill_slot(child, children))
}

// ---------------------------------------------------------------------------
// Capture-avoiding substitution of component parameters.
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub(crate) struct SubstError {
    pub message: String,
    pub span: Span,
}

struct ArgValue {
    name: String,
    kind: ComponentParamKind,
    value: PropValue,
    /// Call-site span of the value, if any.
    span: Option<Span>,
}

#[derive(Clone)]
enum Bound {
    Arg(Rc<ArgValue>),
    Renamed(String),
    Shadowed,
}

type Scope = HashMap<String, Bound>;

struct SubstState {
    actions: HashMap<String, Rc<ArgValue>>,
    /// Variables referenced by argument values; body binders with these names
    /// are renamed so the arguments keep referring to the call site.
    arg_vars: HashSet<String>,
    used: HashSet<String>,
}

impl SubstState {
    fn fresh(&mut self, base: &str) -> String {
        let mut k = 1;
        loop {
            let candidate = format!("{base}-{k}");
            if !self.used.contains(&candidate) {
                self.used.insert(candidate.clone());
                return candidate;
            }
            k += 1;
        }
    }

    fn bind(&mut self, name: &mut String, scope: &mut Scope) {
        if self.arg_vars.contains(name.as_str()) {
            let fresh = self.fresh(name);
            scope.insert(name.clone(), Bound::Renamed(fresh.clone()));
            *name = fresh;
        } else {
            scope.insert(name.clone(), Bound::Shadowed);
        }
    }
}

fn substitute(root: &mut ViewNode, bindings: Vec<ArgValue>) -> Result<(), SubstError> {
    let mut scope = Scope::new();
    let mut state = SubstState {
        actions: HashMap::new(),
        arg_vars: HashSet::new(),
        used: HashSet::new(),
    };
    for binding in bindings {
        match &binding.value {
            PropValue::Expr { expr, .. } => collect_vars(expr, &mut state.arg_vars),
            PropValue::ActionCall { args, .. } => {
                for arg in args {
                    collect_vars(arg, &mut state.arg_vars);
                }
            }
            _ => {}
        }
        let name = binding.name.clone();
        let binding = Rc::new(binding);
        if binding.kind == ComponentParamKind::Action {
            state.actions.insert(name, binding);
        } else {
            scope.insert(name, Bound::Arg(binding));
        }
    }
    state.used.extend(state.arg_vars.iter().cloned());
    collect_view_names(root, &mut state.used);
    subst_view(root, &scope, &mut state)
}

fn collect_vars(expr: &Expr, out: &mut HashSet<String>) {
    visit_expr_names(expr, &mut |name| {
        out.insert(name.to_string());
    });
}

fn collect_view_names(node: &ViewNode, out: &mut HashSet<String>) {
    let mut push = |name: &str| {
        out.insert(name.to_string());
    };
    for prop in node
        .props
        .iter()
        .chain(node.states.iter().flat_map(|s| s.props.iter()))
    {
        match &prop.value {
            PropValue::Expr { expr, .. } => visit_expr_names(expr, &mut push),
            PropValue::ActionCall { args, .. } => {
                for arg in args {
                    visit_expr_names(arg, &mut push);
                }
            }
            _ => {}
        }
    }
    for state in &node.states {
        visit_expr_names(&state.condition, &mut push);
    }
    if let Some(cond) = &node.condition {
        visit_expr_names(cond, &mut push);
    }
    if let Some(for_loop) = &node.for_loop {
        push(&for_loop.item_name);
        visit_expr_names(&for_loop.items, &mut push);
        if let Some(key) = &for_loop.key {
            visit_expr_names(key, &mut push);
        }
    }
    for child in &node.children {
        collect_view_names(child, out);
    }
}

/// Visits variable references and binder names in an expression.
fn visit_expr_names(expr: &Expr, f: &mut dyn FnMut(&str)) {
    match expr {
        Expr::Int(..) | Expr::Float(..) | Expr::Bool(..) | Expr::Str(..) | Expr::None { .. } => {}
        Expr::Var(name, _) => f(name),
        Expr::ListLiteral { items, .. }
        | Expr::StrConcat { args: items, .. }
        | Expr::CallCapability { args: items, .. }
        | Expr::Call { args: items, .. } => {
            for item in items {
                visit_expr_names(item, f);
            }
        }
        Expr::RecordConstruct { fields, .. } => {
            for field in fields {
                visit_expr_names(&field.value, f);
            }
        }
        Expr::RecordUpdate { base, updates, .. } => {
            visit_expr_names(base, f);
            for field in updates {
                visit_expr_names(&field.value, f);
            }
        }
        Expr::FieldAccess { target: inner, .. }
        | Expr::Some(inner, _)
        | Expr::Ok(inner, _)
        | Expr::Err(inner, _)
        | Expr::Unary { expr: inner, .. } => visit_expr_names(inner, f),
        Expr::EnumConstruct { payload, .. } => {
            if let Some(payload) = payload {
                visit_expr_names(payload, f);
            }
        }
        Expr::Let { bindings, body, .. } => {
            for binding in bindings {
                f(&binding.name);
                visit_expr_names(&binding.value, f);
            }
            visit_expr_names(body, f);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            visit_expr_names(scrutinee, f);
            for arm in arms {
                if let Some(name) = pattern_binding(&arm.pattern) {
                    f(name);
                }
                visit_expr_names(&arm.body, f);
            }
        }
        Expr::Lambda { params, body, .. } => {
            for param in params {
                f(&param.name);
            }
            visit_expr_names(body, f);
        }
        Expr::Binary { left, right, .. } => {
            visit_expr_names(left, f);
            visit_expr_names(right, f);
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            visit_expr_names(cond, f);
            visit_expr_names(then_expr, f);
            visit_expr_names(else_expr, f);
        }
    }
}

fn pattern_binding(pattern: &Pattern) -> Option<&str> {
    match pattern {
        Pattern::Binding(name, _) => Some(name),
        Pattern::Some { inner, .. } | Pattern::Ok { inner, .. } | Pattern::Err { inner, .. } => {
            inner.binding_name()
        }
        Pattern::EnumVariant {
            payload: Some(payload),
            ..
        } => payload.binding_name(),
        _ => None,
    }
}

fn pattern_binding_mut(pattern: &mut Pattern) -> Option<&mut String> {
    fn payload_mut(payload: &mut PayloadPattern) -> Option<&mut String> {
        match payload {
            PayloadPattern::Binding(name, _) => Some(name),
            PayloadPattern::Wildcard(_) => None,
        }
    }
    match pattern {
        Pattern::Binding(name, _) => Some(name),
        Pattern::Some { inner, .. } | Pattern::Ok { inner, .. } | Pattern::Err { inner, .. } => {
            payload_mut(inner)
        }
        Pattern::EnumVariant {
            payload: Some(payload),
            ..
        } => payload_mut(payload),
        _ => None,
    }
}

fn non_value_use_error(arg: &ArgValue, span: Span) -> SubstError {
    SubstError {
        message: format!(
            "parameter '{}' is a {} and can only be used directly as a property value",
            arg.name,
            arg.kind.display_name()
        ),
        span,
    }
}

fn arg_as_expr(arg: &ArgValue, var_span: Span) -> Result<Expr, SubstError> {
    if !matches!(arg.kind, ComponentParamKind::Value(_)) {
        return Err(non_value_use_error(arg, var_span));
    }
    let span = arg.span.unwrap_or(var_span);
    match &arg.value {
        PropValue::Expr { expr, .. } => Ok(expr.clone()),
        PropValue::Literal(LiteralValue::Str(s)) => Ok(Expr::Str(s.clone(), span)),
        PropValue::Literal(LiteralValue::Int(i)) => Ok(Expr::Int(*i, span)),
        PropValue::Literal(LiteralValue::Float(v)) => Ok(Expr::Float(*v, span)),
        PropValue::Literal(LiteralValue::Bool(b)) => Ok(Expr::Bool(*b, span)),
        _ => Err(SubstError {
            message: format!(
                "argument for '{}' cannot be used inside an expression",
                arg.name
            ),
            span,
        }),
    }
}

fn subst_expr(expr: &mut Expr, scope: &Scope, st: &mut SubstState) -> Result<(), SubstError> {
    match expr {
        Expr::Int(..) | Expr::Float(..) | Expr::Bool(..) | Expr::Str(..) | Expr::None { .. } => {}
        Expr::Var(name, span) => match scope.get(name.as_str()) {
            Some(Bound::Arg(arg)) => *expr = arg_as_expr(arg, *span)?,
            Some(Bound::Renamed(new_name)) => *name = new_name.clone(),
            Some(Bound::Shadowed) | None => {
                if let Some(arg) = st.actions.get(name.as_str()) {
                    return Err(non_value_use_error(arg, *span));
                }
            }
        },
        Expr::ListLiteral { items, .. }
        | Expr::StrConcat { args: items, .. }
        | Expr::CallCapability { args: items, .. }
        | Expr::Call { args: items, .. } => {
            for item in items {
                subst_expr(item, scope, st)?;
            }
        }
        Expr::RecordConstruct { fields, .. } => {
            for field in fields {
                subst_expr(&mut field.value, scope, st)?;
            }
        }
        Expr::RecordUpdate { base, updates, .. } => {
            subst_expr(base, scope, st)?;
            for field in updates {
                subst_expr(&mut field.value, scope, st)?;
            }
        }
        Expr::FieldAccess { target: inner, .. }
        | Expr::Some(inner, _)
        | Expr::Ok(inner, _)
        | Expr::Err(inner, _)
        | Expr::Unary { expr: inner, .. } => subst_expr(inner, scope, st)?,
        Expr::EnumConstruct { payload, .. } => {
            if let Some(payload) = payload {
                subst_expr(payload, scope, st)?;
            }
        }
        Expr::Let { bindings, body, .. } => {
            let mut inner = scope.clone();
            for binding in bindings {
                subst_expr(&mut binding.value, &inner, st)?;
                st.bind(&mut binding.name, &mut inner);
            }
            subst_expr(body, &inner, st)?;
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            subst_expr(scrutinee, scope, st)?;
            for arm in arms {
                let mut inner = scope.clone();
                if let Some(name) = pattern_binding_mut(&mut arm.pattern) {
                    st.bind(name, &mut inner);
                }
                subst_expr(&mut arm.body, &inner, st)?;
            }
        }
        Expr::Lambda { params, body, .. } => {
            let mut inner = scope.clone();
            for param in params {
                st.bind(&mut param.name, &mut inner);
            }
            subst_expr(body, &inner, st)?;
        }
        Expr::Binary { left, right, .. } => {
            subst_expr(left, scope, st)?;
            subst_expr(right, scope, st)?;
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            subst_expr(cond, scope, st)?;
            subst_expr(then_expr, scope, st)?;
            subst_expr(else_expr, scope, st)?;
        }
    }
    Ok(())
}

fn render_expr_source(expr: &Expr) -> Option<String> {
    crate::printer::render_expr(&crate::document::ExprSpec::from_ast(expr)).ok()
}

fn subst_prop_value(
    value: &mut PropValue,
    value_span: &mut Span,
    scope: &Scope,
    st: &mut SubstState,
) -> Result<(), SubstError> {
    match value {
        PropValue::Expr {
            expr: Expr::Var(name, var_span),
            raw_source,
        } => match scope.get(name.as_str()) {
            Some(Bound::Arg(arg)) => {
                if arg.kind == ComponentParamKind::Action {
                    return Err(non_value_use_error(arg, *var_span));
                }
                let arg = Rc::clone(arg);
                *value = arg.value.clone();
                if let Some(span) = arg.span {
                    *value_span = span;
                }
            }
            Some(Bound::Renamed(new_name)) => {
                *name = new_name.clone();
                *raw_source = new_name.clone();
            }
            Some(Bound::Shadowed) | None => {
                if let Some(arg) = st.actions.get(name.as_str()) {
                    return Err(non_value_use_error(arg, *var_span));
                }
            }
        },
        PropValue::Expr { expr, raw_source } => {
            let before = expr.clone();
            subst_expr(expr, scope, st)?;
            if *expr != before
                && let Some(rendered) = render_expr_source(expr)
            {
                *raw_source = rendered;
            }
        }
        PropValue::ActionCall { name, args } => {
            if let Some(arg) = st.actions.get(name.as_str()) {
                if !args.is_empty() {
                    return Err(SubstError {
                        message: format!(
                            "callback '{name}' cannot take arguments here; pass them where the component is used"
                        ),
                        span: *value_span,
                    });
                }
                let arg = Rc::clone(arg);
                *value = arg.value.clone();
                if let Some(span) = arg.span {
                    *value_span = span;
                }
            } else {
                for arg in args {
                    subst_expr(arg, scope, st)?;
                }
            }
        }
        PropValue::StateBind { name } => {
            if let Some(Bound::Arg(arg)) = scope.get(name.as_str()) {
                match &arg.value {
                    PropValue::Expr {
                        expr: Expr::Var(state, _),
                        ..
                    } => *name = state.clone(),
                    PropValue::StateBind { name: state } => *name = state.clone(),
                    _ => {
                        return Err(SubstError {
                            message: format!(
                                "':bind' needs a state, so pass a state name for ':{}'",
                                arg.name
                            ),
                            span: arg.span.unwrap_or(*value_span),
                        });
                    }
                }
                if let Some(span) = arg.span {
                    *value_span = span;
                }
            }
        }
        PropValue::Literal(_)
        | PropValue::TokenRef { .. }
        | PropValue::StyleRef { .. }
        | PropValue::IconRef { .. }
        | PropValue::AssetRef { .. } => {}
    }
    Ok(())
}

fn subst_view(node: &mut ViewNode, scope: &Scope, st: &mut SubstState) -> Result<(), SubstError> {
    if node.is_slot {
        return Ok(());
    }
    for prop in &mut node.props {
        subst_prop_value(&mut prop.value, &mut prop.value_span, scope, st)?;
    }
    for state in &mut node.states {
        let before = state.condition.clone();
        subst_expr(&mut state.condition, scope, st)?;
        if state.condition != before
            && let Some(rendered) = render_expr_source(&state.condition)
        {
            state.condition_raw = rendered;
        }
        for prop in &mut state.props {
            subst_prop_value(&mut prop.value, &mut prop.value_span, scope, st)?;
        }
    }
    if let Some(instance) = node.instance.as_mut() {
        for arg in &mut instance.args {
            subst_prop_value(&mut arg.value, &mut arg.value_span, scope, st)?;
        }
        for prop in &mut instance.overrides {
            subst_prop_value(&mut prop.value, &mut prop.value_span, scope, st)?;
        }
        for child in &mut instance.slot_children {
            subst_view(child, scope, st)?;
        }
    }
    if let Some(cond) = node.condition.as_mut() {
        subst_expr(cond, scope, st)?;
    }
    if let Some(for_loop) = node.for_loop.as_mut() {
        subst_expr(&mut for_loop.items, scope, st)?;
        let mut inner = scope.clone();
        st.bind(&mut for_loop.item_name, &mut inner);
        if let Some(key) = for_loop.key.as_mut() {
            subst_expr(key, &inner, st)?;
        }
        for child in &mut node.children {
            subst_view(child, &inner, st)?;
        }
        return Ok(());
    }
    for child in &mut node.children {
        subst_view(child, scope, st)?;
    }
    Ok(())
}
