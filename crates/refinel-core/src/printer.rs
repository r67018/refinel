//! Canonical S-expression rendering for structured document specs.

use crate::ast::{LiteralValue, ScreenHookKind, TokenCategory, ViewKind};
use crate::document::{
    ActionSpec, AssetSpec, BindingSpec, ComponentParamSpec, ComponentSpec, DerivedSpec,
    DocumentSpec, EnumSpec, ExprSpec, FnSpec, NodeSpec, NodeStateSpec, ParamSpec, PatternSpec,
    PayloadPatternSpec, PropValueSpec, RecordSpec, ScreenChangeHookSpec, ScreenHookSpec,
    ScreenSpec, StateSpec, StmtSpec, StyleSpec, TickSpec, TypeSpec,
};
use crate::schema::all_view_kind_tags;
use crate::sexpr::{escape_string, format_number};

fn spaces(count: usize) -> String {
    " ".repeat(count)
}

fn validate_atom(raw: &str, what: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err(format!("{what} cannot be empty"));
    }
    if raw
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '"' | ';' | ','))
    {
        return Err(format!("{what} '{raw}' contains invalid characters"));
    }
    if raw.starts_with(':') {
        return Err(format!("{what} '{raw}' must not start with ':'"));
    }
    if raw.parse::<i64>().is_ok()
        || (raw.contains('.') && raw.parse::<f64>().is_ok())
        || matches!(raw, "true" | "false")
    {
        return Err(format!("{what} '{raw}' is not a valid symbol"));
    }
    Ok(raw.to_string())
}

fn validate_ident(raw: &str, what: &str) -> Result<String, String> {
    let atom = validate_atom(raw, what)?;
    if atom.contains('/') {
        return Err(format!("{what} '{raw}' must not contain '/'"));
    }
    if matches!(atom.as_str(), "none") {
        return Err(format!("{what} '{raw}' is reserved"));
    }
    Ok(atom)
}

fn validate_variable(raw: &str, what: &str) -> Result<String, String> {
    validate_ident(raw, what)
}

fn validate_keyword(raw: &str, what: &str) -> Result<String, String> {
    let trimmed = raw.trim_start_matches(':');
    if trimmed.is_empty() {
        return Err(format!("{what} cannot be empty"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '"' | ';' | ','))
    {
        return Err(format!("{what} '{raw}' contains invalid characters"));
    }
    Ok(trimmed.to_string())
}

fn validate_capability_name(raw: &str) -> Result<String, String> {
    let atom = validate_atom(raw, "capability")?;
    if !atom.contains('/') {
        return Err(format!(
            "capability '{raw}' must have form '<namespace>/<name>'"
        ));
    }
    let Some((prefix, _)) = atom.split_once('/') else {
        unreachable!()
    };
    if prefix
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase())
    {
        return Err(format!(
            "capability '{raw}' must not look like an enum variant"
        ));
    }
    Ok(atom)
}

pub fn render_float(value: f64) -> String {
    if !value.is_finite() {
        return "0.0".to_string();
    }
    let mut out = format!("{value}");
    if !out.contains('.') && !out.contains('e') && !out.contains('E') {
        out.push_str(".0");
    }
    out
}

fn split_enum_name(enum_name: &str, variant: &str) -> Result<(), String> {
    let enum_atom = validate_atom(enum_name, "enum name")?;
    if !enum_atom
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase())
    {
        return Err(format!(
            "enum name '{enum_name}' must start with an uppercase letter"
        ));
    }
    let variant_atom = validate_atom(variant, "enum variant")?;
    if variant_atom.contains('/') {
        return Err(format!("enum variant '{variant}' must not contain '/'"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

pub fn render_type(ty: &TypeSpec) -> Result<String, String> {
    match ty {
        TypeSpec::Int => Ok(":int".to_string()),
        TypeSpec::Float => Ok(":float".to_string()),
        TypeSpec::Bool => Ok(":bool".to_string()),
        TypeSpec::String => Ok(":string".to_string()),
        TypeSpec::Unit => Ok(":unit".to_string()),
        TypeSpec::Named(name) => {
            let atom = validate_atom(name, "type name")?;
            if atom.contains('/') || matches!(atom.as_str(), "list" | "option" | "result") {
                return Err(format!("invalid type name '{name}'"));
            }
            Ok(atom)
        }
        TypeSpec::List(inner) => Ok(format!("(list {})", render_type(inner)?)),
        TypeSpec::Option(inner) => Ok(format!("(option {})", render_type(inner)?)),
        TypeSpec::Result { ok, err } => Ok(format!(
            "(result {} {})",
            render_type(ok)?,
            render_type(err)?
        )),
    }
}

// ---------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------

fn render_param_list(params: &[ParamSpec], require_type: bool) -> Result<String, String> {
    let mut parts = Vec::new();
    for param in params {
        let name = validate_variable(&param.name, "parameter name")?;
        parts.push(name);
        match &param.ty {
            Some(ty) => parts.push(render_type(ty)?),
            None if require_type => {
                return Err(format!(
                    "parameter '{}' requires an explicit type",
                    param.name
                ));
            }
            None => {}
        }
    }
    Ok(parts.join(" "))
}

fn render_bindings(bindings: &[BindingSpec]) -> Result<String, String> {
    if bindings.is_empty() {
        return Err("let bindings must contain at least one binding".to_string());
    }
    let mut parts = Vec::new();
    for binding in bindings {
        parts.push(validate_variable(&binding.name, "binding name")?);
        parts.push(render_expr(&binding.value)?);
    }
    Ok(parts.join(" "))
}

fn render_fields(fields: &std::collections::BTreeMap<String, ExprSpec>) -> Result<String, String> {
    let mut parts = Vec::new();
    for (name, value) in fields {
        let name = validate_keyword(name, "field name")?;
        parts.push(format!(":{name}"));
        parts.push(render_expr(value)?);
    }
    Ok(parts.join(" "))
}

static BINARY_OPS: &[&str] = &[
    "+", "-", "*", "/", "mod", "=", "!=", "<", "<=", ">", ">=", "and", "or",
];

pub fn render_expr(expr: &ExprSpec) -> Result<String, String> {
    match expr {
        ExprSpec::Int(value) => Ok(value.to_string()),
        ExprSpec::Float(value) => Ok(render_float(*value)),
        ExprSpec::Bool(value) => Ok(value.to_string()),
        ExprSpec::Str(value) => Ok(escape_string(value)),
        ExprSpec::Var(name) => validate_variable(name, "variable name"),
        ExprSpec::List { items, elem_type } => {
            if items.is_empty() {
                if let Some(elem_type) = elem_type {
                    return Ok(format!("(empty-list {})", render_type(elem_type)?));
                }
                return Ok("[]".to_string());
            }
            if elem_type.is_some() {
                return Err("'elem_type' is only supported for empty list expressions".to_string());
            }
            let rendered = items
                .iter()
                .map(render_expr)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(format!("[{}]", rendered.join(" ")))
        }
        ExprSpec::Record { type_name, fields } => {
            let type_name = validate_ident(type_name, "record type")?;
            if fields.is_empty() {
                return Err(format!(
                    "record construction '{type_name}' requires at least one field"
                ));
            }
            let fields = render_fields(fields)?;
            Ok(format!("({type_name} {fields})"))
        }
        ExprSpec::Field { target, field } => {
            let field = validate_atom(field, "field name")?;
            if field.contains('/') {
                return Err(format!("field name '{field}' must not contain '/'"));
            }
            Ok(format!("(. {} {field})", render_expr(target)?))
        }
        ExprSpec::RecordUpdate { base, updates } => {
            if updates.is_empty() {
                return Err("record update requires at least one field".to_string());
            }
            let updates = render_fields(updates)?;
            Ok(format!("(with {} {updates})", render_expr(base)?))
        }
        ExprSpec::EnumVariant {
            enum_name,
            variant,
            payload,
        } => {
            split_enum_name(enum_name, variant)?;
            match payload {
                Some(payload) => Ok(format!("({enum_name}/{variant} {})", render_expr(payload)?)),
                None => Ok(format!("{enum_name}/{variant}")),
            }
        }
        ExprSpec::Some(inner) => Ok(format!("(some {})", render_expr(inner)?)),
        ExprSpec::None { ty } => match ty {
            Some(ty) => Ok(format!("(none {})", render_type(ty)?)),
            None => Ok("none".to_string()),
        },
        ExprSpec::Ok(inner) => Ok(format!("(ok {})", render_expr(inner)?)),
        ExprSpec::Err(inner) => Ok(format!("(err {})", render_expr(inner)?)),
        ExprSpec::Let { bindings, body } => Ok(format!(
            "(let [{}] {})",
            render_bindings(bindings)?,
            render_expr(body)?
        )),
        ExprSpec::Match { scrutinee, arms } => {
            if arms.is_empty() {
                return Err("match expression requires at least one arm".to_string());
            }
            let mut out = format!("(match {}", render_expr(scrutinee)?);
            for arm in arms {
                out.push_str(&format!(
                    " (case {} {})",
                    render_pattern(&arm.pattern)?,
                    render_expr(&arm.body)?
                ));
            }
            out.push(')');
            Ok(out)
        }
        ExprSpec::Lambda { params, body } => Ok(format!(
            "(fn [{}] {})",
            render_param_list(params, false)?,
            render_expr(body)?
        )),
        ExprSpec::Binary { op, left, right } => {
            if !BINARY_OPS.contains(&op.as_str()) {
                return Err(format!("unknown binary operator '{op}'"));
            }
            Ok(format!(
                "({op} {} {})",
                render_expr(left)?,
                render_expr(right)?
            ))
        }
        ExprSpec::Unary { op, expr } => match op.as_str() {
            "not" => Ok(format!("(not {})", render_expr(expr)?)),
            "neg" => Ok(format!("(- {})", render_expr(expr)?)),
            other => Err(format!(
                "unknown unary operator '{other}' (expected 'not' or 'neg')"
            )),
        },
        ExprSpec::StrConcat { args } => {
            let args = args
                .iter()
                .map(render_expr)
                .collect::<Result<Vec<_>, _>>()?;
            if args.is_empty() {
                Ok("(str)".to_string())
            } else {
                Ok(format!("(str {})", args.join(" ")))
            }
        }
        ExprSpec::CallCapability { name, args } => {
            let name = validate_capability_name(name)?;
            let args = args
                .iter()
                .map(render_expr)
                .collect::<Result<Vec<_>, _>>()?;
            if args.is_empty() {
                Ok(format!("({name})"))
            } else {
                Ok(format!("({name} {})", args.join(" ")))
            }
        }
        ExprSpec::InteractionQuery { kind, target } => {
            let fn_name = kind.as_fn_name();
            if let Some(target) = target {
                Ok(format!("({fn_name} {})", escape_string(target)))
            } else {
                Ok(format!("({fn_name})"))
            }
        }
        ExprSpec::Call { name, args } => {
            let name = validate_ident(name, "function name")?;
            if matches!(
                name.as_str(),
                "+" | "-"
                    | "*"
                    | "/"
                    | "mod"
                    | "="
                    | "!="
                    | "<"
                    | "<="
                    | ">"
                    | ">="
                    | "and"
                    | "or"
                    | "not"
                    | "str"
                    | "if"
                    | "empty-list"
                    | "some"
                    | "none"
                    | "ok"
                    | "err"
                    | "with"
                    | "let"
                    | "match"
                    | "fn"
            ) {
                return Err(format!("'{name}' is not a valid function call name"));
            }
            let args = args
                .iter()
                .map(render_expr)
                .collect::<Result<Vec<_>, _>>()?;
            if args.is_empty() {
                Ok(format!("({name})"))
            } else {
                Ok(format!("({name} {})", args.join(" ")))
            }
        }
        ExprSpec::If {
            cond,
            then_expr,
            else_expr,
        } => Ok(format!(
            "(if {} {} {})",
            render_expr(cond)?,
            render_expr(then_expr)?,
            render_expr(else_expr)?
        )),
    }
}

// ---------------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------------

fn render_payload(payload: &PayloadPatternSpec, what: &str) -> Result<String, String> {
    match payload {
        PayloadPatternSpec::Wildcard => Ok("_".to_string()),
        PayloadPatternSpec::Binding(name) => validate_variable(name, what),
    }
}

pub fn render_pattern(pattern: &PatternSpec) -> Result<String, String> {
    match pattern {
        PatternSpec::Wildcard => Ok("_".to_string()),
        PatternSpec::Binding(name) => validate_variable(name, "pattern binding"),
        PatternSpec::Int(value) => Ok(value.to_string()),
        PatternSpec::Bool(value) => Ok(value.to_string()),
        PatternSpec::Str(value) => Ok(escape_string(value)),
        PatternSpec::None => Ok("none".to_string()),
        PatternSpec::Some { binding } => Ok(format!(
            "(some {})",
            render_payload(binding, "pattern binding")?
        )),
        PatternSpec::Ok { binding } => Ok(format!(
            "(ok {})",
            render_payload(binding, "pattern binding")?
        )),
        PatternSpec::Err { binding } => Ok(format!(
            "(err {})",
            render_payload(binding, "pattern binding")?
        )),
        PatternSpec::EnumVariant {
            enum_name,
            variant,
            payload,
        } => {
            split_enum_name(enum_name, variant)?;
            match payload {
                Some(payload) => Ok(format!(
                    "({enum_name}/{variant} {})",
                    render_payload(payload, "pattern binding")?
                )),
                None => Ok(format!("{enum_name}/{variant}")),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Statements
// ---------------------------------------------------------------------------

pub fn render_stmt(stmt: &StmtSpec, indent: usize) -> Result<String, String> {
    match stmt {
        StmtSpec::Do { statements } => {
            let mut out = "(do".to_string();
            for child in statements {
                let rendered = render_stmt(child, indent + 2)?;
                out.push('\n');
                out.push_str(&spaces(indent + 2));
                out.push_str(&rendered);
            }
            out.push(')');
            Ok(out)
        }
        StmtSpec::Set { target, value } => Ok(format!(
            "(set! {} {})",
            validate_variable(target, "state name")?,
            render_expr(value)?
        )),
        StmtSpec::Await { expr } => Ok(format!("(await {})", render_expr(expr)?)),
        StmtSpec::Animate { node_id } => {
            if node_id.trim().is_empty() {
                return Err("animate statement requires a non-empty node id".to_string());
            }
            Ok(format!("(animate {})", escape_string(node_id)))
        }
        StmtSpec::Navigate { screen, args } => {
            let screen = validate_ident(screen, "screen name")?;
            if args.is_empty() {
                Ok(format!("(navigate {screen})"))
            } else {
                let rendered_args = args
                    .iter()
                    .map(render_expr)
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(format!("(navigate {screen} {})", rendered_args.join(" ")))
            }
        }
        StmtSpec::Replace { screen, args } => {
            let screen = validate_ident(screen, "screen name")?;
            if args.is_empty() {
                Ok(format!("(replace {screen})"))
            } else {
                let rendered_args = args
                    .iter()
                    .map(render_expr)
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(format!("(replace {screen} {})", rendered_args.join(" ")))
            }
        }
        StmtSpec::Back => Ok("(back)".to_string()),
        StmtSpec::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let mut out = format!("(if {}", render_expr(cond)?);
            out.push('\n');
            out.push_str(&spaces(indent + 2));
            out.push_str(&render_stmt(then_branch, indent + 2)?);
            if let Some(else_branch) = else_branch {
                out.push('\n');
                out.push_str(&spaces(indent + 2));
                out.push_str(&render_stmt(else_branch, indent + 2)?);
            }
            out.push(')');
            Ok(out)
        }
        StmtSpec::Let { bindings, body } => Ok(format!(
            "(let [{}]\n{}{})",
            render_bindings(bindings)?,
            spaces(indent + 2),
            render_stmt(body, indent + 2)?
        )),
        StmtSpec::Match { scrutinee, arms } => {
            if arms.is_empty() {
                return Err("match statement requires at least one arm".to_string());
            }
            let mut out = format!("(match {}", render_expr(scrutinee)?);
            for arm in arms {
                out.push('\n');
                out.push_str(&spaces(indent + 2));
                out.push_str(&format!("(case {}\n", render_pattern(&arm.pattern)?));
                out.push_str(&spaces(indent + 4));
                out.push_str(&render_stmt(&arm.body, indent + 4)?);
                out.push(')');
            }
            out.push(')');
            Ok(out)
        }
        StmtSpec::Expr(expr) => render_expr(expr),
    }
}

// ---------------------------------------------------------------------------
// Property values and view nodes
// ---------------------------------------------------------------------------

fn render_action_call(name: &str, args: &[ExprSpec]) -> Result<String, String> {
    let name = validate_ident(name, "action name")?;
    if args.is_empty() {
        return Ok(format!("(call {name})"));
    }
    let args = args
        .iter()
        .map(render_expr)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(format!("(call {name} {})", args.join(" ")))
}

pub fn render_prop_value(prop_name: &str, value: &PropValueSpec) -> Result<String, String> {
    if prop_name == "bind" {
        let name = match value {
            PropValueSpec::StateBind(name) => name.as_str(),
            PropValueSpec::Literal(LiteralValue::Str(name)) => name.as_str(),
            PropValueSpec::Expr(ExprSpec::Var(name)) => name.as_str(),
            _ => {
                return Err(
                    "':bind' requires a state name string or {\"bind\": \"state\"}".to_string(),
                );
            }
        };
        return validate_variable(name, "bound state name");
    }

    if matches!(
        prop_name,
        "on-tap"
            | "on-submit"
            | "on-change"
            | "on-long-press"
            | "on-double-tap"
            | "on-confirm"
            | "on-dismiss"
            | "on-refresh"
    ) {
        return match value {
            PropValueSpec::ActionCall { name, args } => render_action_call(name, args),
            PropValueSpec::Literal(LiteralValue::Str(name)) => render_action_call(name, &[]),
            PropValueSpec::Expr(ExprSpec::Call { name, args }) => render_action_call(name, args),
            _ => Err(format!(
                "':{prop_name}' requires an action call like {{\"action\": \"name\", \"args\": [...]}}"
            )),
        };
    }

    if prop_name == "style" {
        return match value {
            PropValueSpec::StyleRef(name) => {
                let name = name.trim_start_matches(':').trim_start_matches("style/");
                let name = validate_keyword(name, "style name")?;
                Ok(format!(":style/{name}"))
            }
            PropValueSpec::Literal(LiteralValue::Keyword(kw)) => {
                let kw = validate_keyword(kw, "style reference")?;
                Ok(format!(":{kw}"))
            }
            _ => Err(
                "':style' requires a style reference string like \":style/subtitle\"".to_string(),
            ),
        };
    }

    match value {
        PropValueSpec::Literal(lit) => match lit {
            LiteralValue::Str(s) => Ok(escape_string(s)),
            LiteralValue::Int(i) => Ok(i.to_string()),
            LiteralValue::Float(f) => Ok(render_float(*f)),
            LiteralValue::Percent(f) => Ok(format!("{}%", format_number(*f))),
            LiteralValue::Bool(b) => Ok(b.to_string()),
            LiteralValue::Keyword(k) => {
                let kw = validate_keyword(k, "keyword value")?;
                Ok(format!(":{kw}"))
            }
        },
        PropValueSpec::TokenRef { category, name } => {
            let category = match category {
                TokenCategory::Color => "color",
                TokenCategory::Space => "space",
                TokenCategory::Radius => "radius",
            };
            let name = validate_keyword(name, "token name")?;
            Ok(format!(":{category}/{name}"))
        }
        PropValueSpec::StyleRef(name) => {
            let name = name.trim_start_matches(':').trim_start_matches("style/");
            let name = validate_keyword(name, "style name")?;
            Ok(format!(":style/{name}"))
        }
        PropValueSpec::IconRef(name) => {
            let name = name.trim_start_matches(':').trim_start_matches("icon/");
            let name = validate_keyword(name, "icon name")?;
            Ok(format!(":icon/{name}"))
        }
        PropValueSpec::AssetRef(name) => {
            let name = name.trim_start_matches(':').trim_start_matches("asset/");
            let name = validate_keyword(name, "asset name")?;
            Ok(format!(":asset/{name}"))
        }
        PropValueSpec::LinearGradient { angle, stops } => {
            if stops.len() < 2 {
                return Err("linear_gradient requires at least 2 color stops".to_string());
            }
            let mut parts = Vec::with_capacity(stops.len() + 2);
            parts.push("linear-gradient".to_string());
            parts.push(format_number(*angle));
            for stop in stops {
                let color_sexpr = stop.color.to_sexpr_string();
                if let Some(pos) = stop.position {
                    parts.push(format!(
                        "(stop {color_sexpr} {}%)",
                        format_number(pos * 100.0)
                    ));
                } else {
                    parts.push(color_sexpr);
                }
            }
            Ok(format!("({})", parts.join(" ")))
        }
        PropValueSpec::RadialGradient { stops } => {
            if stops.len() < 2 {
                return Err("radial_gradient requires at least 2 color stops".to_string());
            }
            let mut parts = Vec::with_capacity(stops.len() + 1);
            parts.push("radial-gradient".to_string());
            for stop in stops {
                let color_sexpr = stop.color.to_sexpr_string();
                if let Some(pos) = stop.position {
                    parts.push(format!(
                        "(stop {color_sexpr} {}%)",
                        format_number(pos * 100.0)
                    ));
                } else {
                    parts.push(color_sexpr);
                }
            }
            Ok(format!("({})", parts.join(" ")))
        }
        PropValueSpec::ActionCall { name, args } => render_action_call(name, args),
        PropValueSpec::StateBind(name) => validate_variable(name, "bound state name"),
        PropValueSpec::Expr(expr) => render_expr(expr),
    }
}

fn render_props(
    props: &std::collections::BTreeMap<String, PropValueSpec>,
    reject_key: bool,
) -> Result<String, String> {
    let mut out = String::new();
    for (name, value) in props {
        let clean = validate_keyword(name, "property name")?;
        if clean == "id" {
            return Err("use the node's 'id' field instead of an ':id' property".to_string());
        }
        if reject_key && clean == "key" {
            return Err(
                "use the 'for' object's 'key' field instead of a ':key' property".to_string(),
            );
        }
        out.push_str(&format!(" :{clean} {}", render_prop_value(&clean, value)?));
    }
    Ok(out)
}

pub fn render_node_state(state: &NodeStateSpec) -> Result<String, String> {
    let name = state
        .name
        .trim()
        .trim_start_matches(':')
        .trim_start_matches("state/");
    let name = validate_keyword(name, "state name")?;
    if name.contains('/') {
        return Err(format!("state name '{name}' must not contain '/'"));
    }
    let cond = render_expr(&state.when)?;
    let props = render_props(&state.props, false)?;
    Ok(format!("(when :{name} {cond}{props})"))
}

pub fn render_node(node: &NodeSpec, indent: usize) -> Result<String, String> {
    let builtin_kind = ViewKind::from_tag(&node.kind);
    let is_slot = node.kind == "slot";
    let is_custom_component = builtin_kind.is_none()
        && !is_slot
        && !node.kind.contains('/')
        && node
            .kind
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_uppercase());
    if builtin_kind.is_none() && !is_slot && !is_custom_component {
        return Err(format!(
            "unknown view kind '{}' (allowed: {}, or a component name, or slot)",
            node.kind,
            all_view_kind_tags().join(", ")
        ));
    }
    if is_slot {
        if node.id.is_some()
            || !node.props.is_empty()
            || !node.states.is_empty()
            || !node.children.is_empty()
            || node.condition.is_some()
            || node.for_loop.is_some()
        {
            return Err(
                "(slot) takes no id, properties, states, conditions, loops, or children"
                    .to_string(),
            );
        }
        return Ok("(slot)".to_string());
    }
    if builtin_kind == Some(ViewKind::For) && node.condition.is_some() {
        return Err("'for' node cannot have a 'condition'".to_string());
    }
    if builtin_kind == Some(ViewKind::If) && node.for_loop.is_some() {
        return Err("'if' node cannot have a 'for' object".to_string());
    }
    if matches!(builtin_kind, Some(ViewKind::If) | Some(ViewKind::For)) && !node.states.is_empty() {
        return Err(format!(
            "'{}' node cannot define component state overrides",
            node.kind
        ));
    }
    if !matches!(builtin_kind, Some(ViewKind::If) | Some(ViewKind::For))
        && (node.condition.is_some() || node.for_loop.is_some())
    {
        return Err(format!(
            "'{}' node cannot have 'condition' or 'for' fields",
            node.kind
        ));
    }

    let tag = builtin_kind
        .map(|kind| kind.as_str())
        .unwrap_or(node.kind.as_str());
    let mut out = format!("({tag}");
    if let Some(id) = &node.id {
        out.push_str(&format!(" :id {}", escape_string(id)));
    }
    out.push_str(&render_props(
        &node.props,
        builtin_kind == Some(ViewKind::For),
    )?);

    match builtin_kind {
        Some(ViewKind::If) => {
            let condition = node
                .condition
                .as_ref()
                .ok_or_else(|| "'if' node requires a 'condition' expression".to_string())?;
            if !(1..=2).contains(&node.children.len()) {
                return Err(
                    "'if' node requires 1 or 2 children: [then-node] or [then-node, else-node]"
                        .to_string(),
                );
            }
            out.push(' ');
            out.push_str(&render_expr(condition)?);
            for child in &node.children {
                out.push('\n');
                out.push_str(&spaces(indent + 2));
                out.push_str(&render_node(child, indent + 2)?);
            }
            out.push(')');
            Ok(out)
        }
        Some(ViewKind::For) => {
            let for_loop = node
                .for_loop
                .as_ref()
                .ok_or_else(|| "'for' node requires a 'for' object".to_string())?;
            if node.children.len() != 1 {
                return Err("'for' node requires exactly 1 body child".to_string());
            }
            let item = validate_variable(&for_loop.item, "for loop item name")?;
            let items = render_expr(&for_loop.items)?;
            out.push_str(&format!(" [{item} {items}]"));
            if let Some(key) = &for_loop.key {
                out.push_str(&format!(" :key {}", render_expr(key)?));
            }
            out.push('\n');
            out.push_str(&spaces(indent + 2));
            out.push_str(&render_node(&node.children[0], indent + 2)?);
            out.push(')');
            Ok(out)
        }
        _ => {
            for state in &node.states {
                out.push('\n');
                out.push_str(&spaces(indent + 2));
                out.push_str(&render_node_state(state)?);
            }
            for child in &node.children {
                out.push('\n');
                out.push_str(&spaces(indent + 2));
                out.push_str(&render_node(child, indent + 2)?);
            }
            out.push(')');
            Ok(out)
        }
    }
}

// ---------------------------------------------------------------------------
// Declarations and screens
// ---------------------------------------------------------------------------

fn normalize_decl_name(raw: &str, prefix: &str) -> String {
    let trimmed = raw.trim().trim_start_matches(':');
    let with_prefix = format!("{prefix}/");
    trimmed
        .strip_prefix(&with_prefix)
        .unwrap_or(trimmed)
        .to_string()
}

pub fn render_style(style: &StyleSpec) -> Result<String, String> {
    let name = normalize_decl_name(&style.name, "style");
    let name = validate_keyword(&name, "style name")?;
    let mut out = format!("(style :{name}");
    for (prop, value) in &style.props {
        let prop = validate_keyword(prop, "style property name")?;
        out.push_str(&format!(" :{prop} {}", render_prop_value(&prop, value)?));
    }
    out.push(')');
    Ok(out)
}

pub fn render_record(record: &RecordSpec) -> Result<String, String> {
    let name = validate_ident(&record.name, "record name")?;
    if record.fields.is_empty() {
        return Err(format!("record '{name}' requires at least one field"));
    }
    let mut out = format!("(record {name}");
    for field in &record.fields {
        let field_name = validate_atom(&field.name, "record field name")?;
        out.push_str(&format!("\n  ({field_name} {})", render_type(&field.ty)?));
    }
    out.push(')');
    Ok(out)
}

pub fn render_enum(decl: &EnumSpec) -> Result<String, String> {
    let name = validate_ident(&decl.name, "enum name")?;
    if !name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        return Err(format!(
            "enum name '{name}' must start with an uppercase letter"
        ));
    }
    if decl.variants.is_empty() {
        return Err(format!("enum '{name}' requires at least one variant"));
    }
    let mut out = format!("(enum {name}");
    for variant in &decl.variants {
        let variant_name = validate_atom(&variant.name, "enum variant name")?;
        if variant_name.contains('/') {
            return Err(format!(
                "enum variant '{}' must not contain '/'",
                variant.name
            ));
        }
        match &variant.payload {
            Some(payload) => {
                out.push_str(&format!("\n  ({variant_name} {})", render_type(payload)?));
            }
            None => {
                out.push_str(&format!("\n  {variant_name}"));
            }
        }
    }
    out.push(')');
    Ok(out)
}

pub fn render_function(function: &FnSpec) -> Result<String, String> {
    let name = validate_ident(&function.name, "function name")?;
    let params = render_param_list(&function.params, true)?;
    let ret = render_type(&function.return_type)?;
    let body = render_expr(&function.body)?;
    Ok(format!("(fn {name} [{params}] {ret} {body})"))
}

pub fn render_state(state: &StateSpec) -> Result<String, String> {
    let name = validate_variable(&state.name, "state name")?;
    Ok(format!(
        "(state {name} {} {})",
        render_type(&state.ty)?,
        render_expr(&state.initial)?
    ))
}

pub fn render_derived(derived: &DerivedSpec) -> Result<String, String> {
    let name = validate_variable(&derived.name, "derived name")?;
    Ok(format!(
        "(derived {name} {} {})",
        render_type(&derived.ty)?,
        render_expr(&derived.expr)?
    ))
}

pub fn render_action(action: &ActionSpec, indent: usize) -> Result<String, String> {
    let name = validate_ident(&action.name, "action name")?;
    let params = render_param_list(&action.params, false)?;
    let body = render_stmt(&action.body, indent + 2)?;
    Ok(format!(
        "(action {name} [{params}]\n{}{})",
        spaces(indent + 2),
        body
    ))
}

pub fn render_tick(tick: &TickSpec) -> Result<String, String> {
    let (kw, ms) = match (tick.every_ms, tick.once_ms) {
        (Some(ms), None) => (":every", ms),
        (None, Some(ms)) => (":once", ms),
        (Some(_), Some(_)) => {
            return Err("on-tick cannot specify both ':every' and ':once'".to_string());
        }
        (None, None) => {
            return Err("on-tick requires ':every' (every_ms) or ':once' (once_ms)".to_string());
        }
    };
    if !ms.is_finite() || ms <= 0.0 {
        return Err(format!(
            "on-tick '{kw}' must be a positive finite number in milliseconds, got {ms}"
        ));
    }
    let mut out = format!("(on-tick {kw} {}", format_number(ms));
    if let Some(when) = &tick.when {
        out.push_str(&format!(" :when {}", render_expr(when)?));
    }
    if let Some(key) = &tick.key {
        out.push_str(&format!(" :key {}", render_expr(key)?));
    }
    out.push(' ');
    out.push_str(&render_action_call(&tick.action, &tick.args)?);
    out.push(')');
    Ok(out)
}

pub fn render_screen_hook(kind: ScreenHookKind, hook: &ScreenHookSpec) -> Result<String, String> {
    let form = kind.form_name();
    let call = render_action_call(&hook.action, &hook.args)?;
    Ok(format!("({form} {call})"))
}

pub fn render_screen_change_hook(hook: &ScreenChangeHookSpec) -> Result<String, String> {
    let watch = render_expr(&hook.watch)?;
    let call = render_action_call(&hook.action, &hook.args)?;
    Ok(format!("(on-change {watch} {call})"))
}

pub fn render_screen(screen: &ScreenSpec, indent: usize) -> Result<String, String> {
    let name = validate_ident(&screen.name, "screen name")?;
    let mut out = if screen.params.is_empty() {
        format!("(screen {name}")
    } else {
        let params = render_param_list(&screen.params, true)?;
        format!("(screen {name} [{params}]")
    };
    for state in &screen.states {
        out.push('\n');
        out.push_str(&spaces(indent + 2));
        out.push_str(&render_state(state)?);
    }
    for derived in &screen.derived {
        out.push('\n');
        out.push_str(&spaces(indent + 2));
        out.push_str(&render_derived(derived)?);
    }
    for function in &screen.functions {
        out.push('\n');
        out.push_str(&spaces(indent + 2));
        out.push_str(&render_function(function)?);
    }
    for action in &screen.actions {
        out.push('\n');
        out.push_str(&spaces(indent + 2));
        out.push_str(&render_action(action, indent + 2)?);
    }
    for tick in &screen.ticks {
        out.push('\n');
        out.push_str(&spaces(indent + 2));
        out.push_str(&render_tick(tick)?);
    }
    for hook in &screen.on_appear {
        out.push('\n');
        out.push_str(&spaces(indent + 2));
        out.push_str(&render_screen_hook(ScreenHookKind::Appear, hook)?);
    }
    for hook in &screen.on_disappear {
        out.push('\n');
        out.push_str(&spaces(indent + 2));
        out.push_str(&render_screen_hook(ScreenHookKind::Disappear, hook)?);
    }
    for hook in &screen.on_change {
        out.push('\n');
        out.push_str(&spaces(indent + 2));
        out.push_str(&render_screen_change_hook(hook)?);
    }
    out.push('\n');
    out.push_str(&spaces(indent + 2));
    let view = render_node(&screen.view, indent + 4)?;
    out.push_str(&format!("(view\n{}{})", spaces(indent + 4), view));
    out.push(')');
    Ok(out)
}

pub fn render_capabilities(names: &[String]) -> Result<String, String> {
    if names.is_empty() {
        return Ok("(capabilities)".to_string());
    }
    let mut out = "(capabilities".to_string();
    for name in names {
        let name = validate_capability_name(name)?;
        out.push_str(&format!("\n  (use {name})"));
    }
    out.push(')');
    Ok(out)
}

pub fn render_color_token(name: &str, light: &str, dark: &str) -> Result<String, String> {
    let name = normalize_decl_name(name, "color");
    let name = validate_keyword(&name, "color token name")?;
    Ok(format!(
        "(color :{name} :light {} :dark {})",
        escape_string(light),
        escape_string(dark)
    ))
}

pub fn render_number_token(
    category: TokenCategory,
    name: &str,
    value: f64,
) -> Result<String, String> {
    let (tag, prefix) = match category {
        TokenCategory::Space => ("space", "space"),
        TokenCategory::Radius => ("radius", "radius"),
        TokenCategory::Color => {
            return Err("use render_color_token for color tokens".to_string());
        }
    };
    let name = normalize_decl_name(name, prefix);
    let name = validate_keyword(&name, "token name")?;
    let value = if value.is_finite() {
        format_number(value)
    } else {
        return Err("token value must be a finite number".to_string());
    };
    Ok(format!("({tag} :{name} {value})"))
}

pub fn render_tokens_section(entries: &[String]) -> String {
    if entries.is_empty() {
        return "(tokens)".to_string();
    }
    let mut out = "(tokens".to_string();
    for entry in entries {
        out.push_str(&format!("\n  {entry}"));
    }
    out.push(')');
    out
}

pub fn render_asset(asset: &AssetSpec) -> Result<String, String> {
    let name = normalize_decl_name(&asset.name, "asset");
    let name = validate_keyword(&name, "asset name")?;
    Ok(format!("(image :{name} {})", escape_string(&asset.path)))
}

pub fn render_assets_section(assets: &[AssetSpec]) -> Result<String, String> {
    if assets.is_empty() {
        return Ok("(assets)".to_string());
    }
    let mut out = "(assets".to_string();
    for asset in assets {
        out.push_str(&format!("\n  {}", render_asset(asset)?));
    }
    out.push(')');
    Ok(out)
}

pub fn render_styles_section(styles: &[StyleSpec]) -> Result<String, String> {
    if styles.is_empty() {
        return Ok("(styles)".to_string());
    }
    let mut out = "(styles".to_string();
    for style in styles {
        out.push_str(&format!("\n  {}", render_style(style)?));
    }
    out.push(')');
    Ok(out)
}

/// Renders a structured screen with two-space canonical indentation starting at column 0.
pub fn render_screen_document(screen: &ScreenSpec) -> Result<String, String> {
    render_screen(screen, 0)
}

/// Renders a structured node with two-space canonical indentation starting at column 0.
pub fn render_node_document(node: &NodeSpec) -> Result<String, String> {
    render_node(node, 0)
}

fn render_component_param_kind(kind: &crate::ast::ComponentParamKind) -> Result<String, String> {
    use crate::ast::{ComponentParamKind, ValueType};
    fn render_value_type(ty: &ValueType) -> String {
        match ty {
            ValueType::Int => ":int".to_string(),
            ValueType::Float => ":float".to_string(),
            ValueType::Bool => ":bool".to_string(),
            ValueType::String => ":string".to_string(),
            ValueType::Unit => ":unit".to_string(),
            ValueType::Named(name) => name.clone(),
            ValueType::List(inner) => format!("(list {})", render_value_type(inner)),
            ValueType::Option(inner) => format!("(option {})", render_value_type(inner)),
            ValueType::Result { ok, err } => {
                format!(
                    "(result {} {})",
                    render_value_type(ok),
                    render_value_type(err)
                )
            }
        }
    }
    Ok(match kind {
        ComponentParamKind::Value(ty) => render_value_type(ty),
        ComponentParamKind::Color => ":color".to_string(),
        ComponentParamKind::Space => ":space".to_string(),
        ComponentParamKind::Radius => ":radius".to_string(),
        ComponentParamKind::Action => ":action".to_string(),
    })
}

fn render_component_param(param: &ComponentParamSpec) -> Result<String, String> {
    let name = validate_atom(&param.name, "component param name")?;
    let mut out = format!("({name} {}", render_component_param_kind(&param.kind)?);
    if let Some(default) = &param.default {
        out.push(' ');
        out.push_str(&render_prop_value("value", default)?);
    }
    out.push(')');
    Ok(out)
}

pub fn render_component_document(component: &ComponentSpec) -> Result<String, String> {
    render_component(component, 0)
}

pub fn render_component(component: &ComponentSpec, indent: usize) -> Result<String, String> {
    let name = validate_atom(&component.name, "component name")?;
    if name.contains('/') || !name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        return Err(format!(
            "component name '{name}' must start with an uppercase letter, like Card"
        ));
    }
    if ViewKind::from_tag(&name).is_some() || name == "slot" {
        return Err(format!(
            "component name '{name}' is reserved for a built-in node"
        ));
    }
    let mut out = format!("(component {name}");
    if !component.params.is_empty() {
        let mut seen = std::collections::HashSet::new();
        let mut section = format!("\n{}(params", spaces(indent + 2));
        for param in &component.params {
            if !seen.insert(param.name.as_str()) {
                return Err(format!("duplicate component param '{}'", param.name));
            }
            section.push('\n');
            section.push_str(&spaces(indent + 4));
            section.push_str(&render_component_param(param)?);
        }
        section.push(')');
        out.push_str(&section);
    }
    let view = render_node(&component.view, indent + 4)?;
    out.push_str(&format!(
        "\n{}(view\n{}{}))",
        spaces(indent + 2),
        spaces(indent + 4),
        view
    ));
    Ok(out)
}

fn indent_multiline(block: &str, indent: usize) -> String {
    let prefix = spaces(indent);
    block
        .lines()
        .map(|line| format!("{prefix}{line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Renders an entire structured `DocumentSpec` to canonical `.rfl` source text.
pub fn render_document(doc: &DocumentSpec) -> Result<String, String> {
    let app_name = validate_ident(&doc.app_name, "app name")?;
    let mut sections: Vec<String> = Vec::new();

    if !doc.capabilities.is_empty() {
        sections.push(indent_multiline(
            &render_capabilities(&doc.capabilities)?,
            2,
        ));
    }

    if !doc.assets.is_empty() {
        sections.push(indent_multiline(&render_assets_section(&doc.assets)?, 2));
    }

    if !doc.tokens.is_empty() {
        let mut entries = Vec::new();
        for color in &doc.tokens.colors {
            entries.push(render_color_token(&color.name, &color.light, &color.dark)?);
        }
        for space in &doc.tokens.spaces {
            entries.push(render_number_token(
                TokenCategory::Space,
                &space.name,
                space.value,
            )?);
        }
        for radius in &doc.tokens.radii {
            entries.push(render_number_token(
                TokenCategory::Radius,
                &radius.name,
                radius.value,
            )?);
        }
        sections.push(indent_multiline(&render_tokens_section(&entries), 2));
    }

    if !doc.styles.is_empty() {
        sections.push(indent_multiline(&render_styles_section(&doc.styles)?, 2));
    }

    for record in &doc.records {
        sections.push(indent_multiline(&render_record(record)?, 2));
    }

    for decl in &doc.enums {
        sections.push(indent_multiline(&render_enum(decl)?, 2));
    }

    for function in &doc.functions {
        sections.push(indent_multiline(&render_function(function)?, 2));
    }

    for state in &doc.states {
        sections.push(indent_multiline(&render_state(state)?, 2));
    }

    for derived in &doc.derived {
        sections.push(indent_multiline(&render_derived(derived)?, 2));
    }

    for action in &doc.actions {
        sections.push(indent_multiline(&render_action(action, 0)?, 2));
    }

    for component in &doc.components {
        if component.file.is_empty() {
            sections.push(indent_multiline(&render_component(component, 0)?, 2));
        }
    }

    for screen in &doc.screens {
        sections.push(format!("  {}", render_screen(screen, 2)?));
    }

    if sections.is_empty() {
        Ok(format!("(app {app_name})\n"))
    } else {
        Ok(format!("(app {app_name}\n{})\n", sections.join("\n\n")))
    }
}
