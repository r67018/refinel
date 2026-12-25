use crate::modes::{DecodeFailure, FailureStage};
use refinel_core::ast::{LiteralValue, TokenCategory};
use refinel_core::document::{
    ActionSpec, BindingSpec, ColorTokenSpec, DerivedSpec, DocumentSpec, EnumSpec, EnumVariantSpec,
    ExprMatchArmSpec, ExprSpec, FnSpec, ForSpec, GradientStopSpec, NodeSpec, NodeStateSpec,
    NumberTokenSpec, ParamSpec, PatternSpec, PayloadPatternSpec, PropValueSpec, RecordFieldSpec,
    RecordSpec, ScreenSpec, StateSpec, StmtMatchArmSpec, StmtSpec, StyleSpec, TickSpec, TokensSpec,
    TypeSpec,
};
use refinel_core::sexpr::format_number;
use std::collections::{BTreeMap, HashSet};

// ---------------------------------------------------------------------------
// Identifier Bijection (kebab-case <-> camelCase / snake_case)
// ---------------------------------------------------------------------------

const KEYWORD_ONLY_PROPS: &[&str] = &["weight", "align", "wrap", "animate", "loop", "easing"];
const LAYOUT_PERCENT_PROPS: &[&str] = &[
    "width", "height", "size", "padding", "margin", "gap", "radius",
];

fn is_pascal(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

pub fn to_camel_case(s: &str) -> String {
    if s.is_empty() || is_pascal(s) {
        return s.to_string();
    }
    match s {
        "empty?" => return "isEmpty".to_string(),
        "contains?" => return "contains".to_string(),
        "starts-with?" => return "startsWith".to_string(),
        "ends-with?" => return "endsWith".to_string(),
        "any?" => return "any".to_string(),
        "all?" => return "all".to_string(),
        _ => {}
    }
    let clean = s.strip_suffix('?').unwrap_or(s);
    let mut out = String::with_capacity(clean.len());
    let mut capitalize_next = false;
    for ch in clean.chars() {
        if ch == '-' {
            capitalize_next = true;
        } else if capitalize_next {
            out.push(ch.to_ascii_uppercase());
            capitalize_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn ident_to_kebab(s: &str) -> String {
    if s.is_empty() || is_pascal(s) {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 4);
    for (i, &ch) in chars.iter().enumerate() {
        if ch == '_' {
            out.push('-');
        } else if ch.is_ascii_uppercase() {
            let prev = if i > 0 { Some(chars[i - 1]) } else { None };
            let next = chars.get(i + 1).copied();
            if let Some(p) = prev
                && (p.is_ascii_lowercase()
                    || p.is_ascii_digit()
                    || (p.is_ascii_uppercase() && next.is_some_and(|n| n.is_ascii_lowercase())))
            {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn call_name_to_kebab(s: &str) -> String {
    if is_pascal(s) {
        return s.to_string();
    }
    match s {
        "isEmpty" => "empty?".to_string(),
        "contains" => "contains?".to_string(),
        "startsWith" => "starts-with?".to_string(),
        "endsWith" => "ends-with?".to_string(),
        "any" => "any?".to_string(),
        "all" => "all?".to_string(),
        "sortBy" => "sort-by".to_string(),
        "sortByDesc" => "sort-by-desc".to_string(),
        "parseInt" => "parse-int".to_string(),
        "parseFloat" => "parse-float".to_string(),
        "toInt" => "to-int".to_string(),
        "toFloat" => "to-float".to_string(),
        "unwrapOr" => "unwrap-or".to_string(),
        "isOk" => "is-ok".to_string(),
        "isErr" => "is-err".to_string(),
        "isSome" => "is-some".to_string(),
        "isNone" => "is-none".to_string(),
        "mapOk" => "map-ok".to_string(),
        "mapErr" => "map-err".to_string(),
        "mapSome" => "map-some".to_string(),
        "andThen" => "and-then".to_string(),
        other => ident_to_kebab(other),
    }
}

fn is_keyword_prop(prop_kebab: &str) -> bool {
    KEYWORD_ONLY_PROPS.contains(&prop_kebab)
}

fn is_layout_percent_prop(prop_kebab: &str) -> bool {
    LAYOUT_PERCENT_PROPS.contains(&prop_kebab)
}

fn escape_double_quoted(s: &str) -> String {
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

fn escape_template_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '`' => out.push_str("\\`"),
            '$' if chars.peek() == Some(&'{') => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn escape_jsx_attr_string(s: &str) -> String {
    if !s.contains('"') && !s.contains('\\') && !s.contains('\n') && !s.contains('\r') {
        format!("\"{s}\"")
    } else {
        format!("{{{}}}", escape_double_quoted(s))
    }
}

// ---------------------------------------------------------------------------
// Encoder: DocumentSpec -> canonical TS-DSL
// ---------------------------------------------------------------------------

pub fn encode_document(doc: &DocumentSpec) -> Result<String, String> {
    let mut out = String::new();
    out.push_str(&format!("app {} {{\n", doc.app_name));

    if !doc.capabilities.is_empty() {
        let caps: Vec<String> = doc
            .capabilities
            .iter()
            .map(|c| escape_double_quoted(c))
            .collect();
        out.push_str(&format!("  capabilities: [{}];\n\n", caps.join(", ")));
    }

    if !doc.tokens.is_empty() {
        out.push_str("  tokens {\n");
        for c in &doc.tokens.colors {
            out.push_str(&format!(
                "    color {} = {{ light: {}, dark: {} }};\n",
                to_camel_case(&c.name),
                escape_double_quoted(&c.light),
                escape_double_quoted(&c.dark)
            ));
        }
        for s in &doc.tokens.spaces {
            out.push_str(&format!(
                "    space {} = {};\n",
                to_camel_case(&s.name),
                format_number(s.value)
            ));
        }
        for r in &doc.tokens.radii {
            out.push_str(&format!(
                "    radius {} = {};\n",
                to_camel_case(&r.name),
                format_number(r.value)
            ));
        }
        out.push_str("  }\n\n");
    }

    for st in &doc.styles {
        let props: Vec<String> = st
            .props
            .iter()
            .map(|(k, v)| format!("{}: {}", to_camel_case(k), fmt_prop_expr_value(k, v)))
            .collect();
        out.push_str(&format!(
            "  style {} = {{ {} }};\n",
            to_camel_case(&st.name),
            props.join(", ")
        ));
    }
    if !doc.styles.is_empty() {
        out.push('\n');
    }

    for rec in &doc.records {
        out.push_str(&format!("  type {} = {{\n", rec.name));
        for f in &rec.fields {
            out.push_str(&format!(
                "    {}: {};\n",
                to_camel_case(&f.name),
                fmt_type(&f.ty)
            ));
        }
        out.push_str("  };\n\n");
    }

    for en in &doc.enums {
        let all_unit = en.variants.iter().all(|v| v.payload.is_none());
        if all_unit && en.variants.len() <= 5 {
            let vars: Vec<String> = en.variants.iter().map(|v| v.name.clone()).collect();
            out.push_str(&format!("  enum {} {{ {} }}\n\n", en.name, vars.join(", ")));
        } else {
            out.push_str(&format!("  enum {} {{\n", en.name));
            for v in &en.variants {
                match &v.payload {
                    Some(ty) => out.push_str(&format!("    {}({}),\n", v.name, fmt_type(ty))),
                    None => out.push_str(&format!("    {},\n", v.name)),
                }
            }
            out.push_str("  }\n\n");
        }
    }

    for func in &doc.functions {
        out.push_str(&fmt_fn(func, 1));
        out.push('\n');
    }

    for d in &doc.derived {
        out.push_str(&format!(
            "  derived {}: {} = {};\n",
            to_camel_case(&d.name),
            fmt_type(&d.ty),
            fmt_expr(&d.expr, 0)
        ));
    }
    if !doc.derived.is_empty() {
        out.push('\n');
    }

    for (idx, screen) in doc.screens.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(&format!("  screen {} {{\n", screen.name));
        for st in &screen.states {
            out.push_str(&format!(
                "    state {}: {} = {};\n",
                to_camel_case(&st.name),
                fmt_type(&st.ty),
                fmt_expr(&st.initial, 0)
            ));
        }
        for d in &screen.derived {
            out.push_str(&format!(
                "    derived {}: {} = {};\n",
                to_camel_case(&d.name),
                fmt_type(&d.ty),
                fmt_expr(&d.expr, 0)
            ));
        }
        if !screen.states.is_empty() || !screen.derived.is_empty() {
            out.push('\n');
        }

        for func in &screen.functions {
            out.push_str(&fmt_fn(func, 2));
            out.push('\n');
        }

        for action in &screen.actions {
            out.push_str(&fmt_action(action, 2));
            out.push('\n');
        }

        for tick in &screen.ticks {
            let (mode, ms) = if let Some(ms) = tick.every_ms {
                ("every", ms)
            } else {
                ("once", tick.once_ms.unwrap_or(1000.0))
            };
            let mut line = format!("    tick {mode}({})", format_number(ms));
            if let Some(w) = &tick.when {
                line.push_str(&format!(" when ({})", fmt_expr(w, 0)));
            }
            if let Some(k) = &tick.key {
                line.push_str(&format!(" key ({})", fmt_expr(k, 0)));
            }
            let args: Vec<String> = tick.args.iter().map(|a| fmt_expr(a, 0)).collect();
            line.push_str(&format!(
                " {{ {}({}); }}\n",
                to_camel_case(&tick.action),
                args.join(", ")
            ));
            out.push_str(&line);
        }
        if !screen.ticks.is_empty() {
            out.push('\n');
        }

        out.push_str("    view {\n");
        out.push_str(&fmt_node(&screen.view, 3));
        out.push_str("    }\n");
        out.push_str("  }\n");
    }

    out.push('}');
    Ok(out)
}

fn fmt_type(ty: &TypeSpec) -> String {
    match ty {
        TypeSpec::Int => "int".to_string(),
        TypeSpec::Float => "float".to_string(),
        TypeSpec::Bool => "bool".to_string(),
        TypeSpec::String => "string".to_string(),
        TypeSpec::Unit => "unit".to_string(),
        TypeSpec::Named(name) => name.clone(),
        TypeSpec::List(inner) => match inner.as_ref() {
            TypeSpec::Result { .. } => format!("Array<{}>", fmt_type(inner)),
            _ => format!("{}[]", fmt_type(inner)),
        },
        TypeSpec::Option(inner) => format!("Option<{}>", fmt_type(inner)),
        TypeSpec::Result { ok, err } => format!("Result<{}, {}>", fmt_type(ok), fmt_type(err)),
    }
}

fn fmt_params(params: &[ParamSpec]) -> String {
    params
        .iter()
        .map(|p| match &p.ty {
            Some(ty) => format!("{}: {}", to_camel_case(&p.name), fmt_type(ty)),
            None => to_camel_case(&p.name),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn indent_str(level: usize) -> String {
    "  ".repeat(level)
}

fn fmt_fn(func: &FnSpec, indent: usize) -> String {
    let ind = indent_str(indent);
    let mut out = format!(
        "{ind}function {}({}): {} {{\n",
        to_camel_case(&func.name),
        fmt_params(&func.params),
        fmt_type(&func.return_type)
    );
    out.push_str(&fmt_expr_block_body(&func.body, indent + 1));
    out.push_str(&format!("{ind}}}\n"));
    out
}

fn fmt_expr_block_body(expr: &ExprSpec, indent: usize) -> String {
    let ind = indent_str(indent);
    match expr {
        ExprSpec::Let { bindings, body } => {
            let mut out = String::new();
            for b in bindings {
                out.push_str(&format!(
                    "{ind}const {} = {};\n",
                    to_camel_case(&b.name),
                    fmt_expr(&b.value, 0)
                ));
            }
            out.push_str(&fmt_expr_block_body(body, indent));
            out
        }
        ExprSpec::If {
            cond,
            then_expr,
            else_expr,
        } => {
            let mut out = format!("{ind}if ({}) {{\n", fmt_expr(cond, 0));
            out.push_str(&fmt_expr_block_body(then_expr, indent + 1));
            let mut cur_else = else_expr.as_ref();
            while let ExprSpec::If {
                cond: ec,
                then_expr: et,
                else_expr: ee,
            } = cur_else
            {
                out.push_str(&format!("{ind}}} else if ({}) {{\n", fmt_expr(ec, 0)));
                out.push_str(&fmt_expr_block_body(et, indent + 1));
                cur_else = ee.as_ref();
            }
            out.push_str(&format!("{ind}}} else {{\n"));
            out.push_str(&fmt_expr_block_body(cur_else, indent + 1));
            out.push_str(&format!("{ind}}}\n"));
            out
        }
        ExprSpec::Match { scrutinee, arms } => {
            let mut out = format!("{ind}match ({}) {{\n", fmt_expr(scrutinee, 0));
            for arm in arms {
                let pat = fmt_pattern(&arm.pattern);
                if matches!(arm.body, ExprSpec::Let { .. } | ExprSpec::Match { .. })
                    || matches!(&arm.body, ExprSpec::If { then_expr, else_expr, .. }
                        if matches!(then_expr.as_ref(), ExprSpec::Let { .. } | ExprSpec::Match { .. })
                        || matches!(else_expr.as_ref(), ExprSpec::Let { .. } | ExprSpec::Match { .. }))
                {
                    out.push_str(&format!("{ind}  case {pat} => {{\n"));
                    out.push_str(&fmt_expr_block_body(&arm.body, indent + 2));
                    out.push_str(&format!("{ind}  }},\n"));
                } else {
                    out.push_str(&format!(
                        "{ind}  case {pat} => {},\n",
                        fmt_expr(&arm.body, 0)
                    ));
                }
            }
            out.push_str(&format!("{ind}}}\n"));
            out
        }
        other => format!("{ind}return {};\n", fmt_expr(other, 0)),
    }
}

fn binary_prec(op: &str) -> (u8, &'static str, bool) {
    // (precedence, ts_symbol, strict_rhs_parens)
    match op {
        "or" => (2, "||", false),
        "and" => (3, "&&", false),
        "=" => (4, "===", true),
        "!=" => (4, "!==", true),
        "<" => (5, "<", true),
        "<=" => (5, "<=", true),
        ">" => (5, ">", true),
        ">=" => (5, ">=", true),
        "+" => (6, "+", false),
        "-" => (6, "-", true),
        "*" => (7, "*", false),
        "/" => (7, "/", true),
        "mod" => (7, "%", true),
        _ => (6, "+", true),
    }
}

fn expr_prec(expr: &ExprSpec) -> u8 {
    match expr {
        ExprSpec::If { .. } => 1,
        ExprSpec::Binary { op, .. } => binary_prec(op).0,
        ExprSpec::Unary { .. } => 8,
        ExprSpec::Field { .. } => 9,
        ExprSpec::Call { name, args } => {
            if is_method_sugar_call(name, args) {
                9
            } else {
                10
            }
        }
        ExprSpec::Lambda { .. } => 0,
        _ => 10,
    }
}

fn is_method_sugar_call(name: &str, args: &[ExprSpec]) -> bool {
    matches!(
        (name, args.len()),
        ("len", 1)
            | ("trim", 1)
            | ("lower", 1)
            | ("upper", 1)
            | ("reverse", 1)
            | ("map", 2)
            | ("filter", 2)
            | ("find", 2)
            | ("any?", 2)
            | ("all?", 2)
            | ("sort-by", 2)
            | ("sort-by-desc", 2)
            | ("append", 2)
            | ("concat", 2)
            | ("take", 2)
            | ("drop", 2)
            | ("contains?", 2)
            | ("starts-with?", 2)
            | ("ends-with?", 2)
            | ("split", 2)
            | ("join", 2)
            | ("fold", 3)
            | ("replace", 3)
    )
}

fn fmt_expr_paren(expr: &ExprSpec, min_prec: u8) -> String {
    let s = fmt_expr(expr, 0);
    if expr_prec(expr) < min_prec {
        format!("({s})")
    } else {
        s
    }
}

fn fmt_expr_paren_strict(expr: &ExprSpec, min_prec: u8) -> String {
    let s = fmt_expr(expr, 0);
    if expr_prec(expr) <= min_prec {
        format!("({s})")
    } else {
        s
    }
}

fn fmt_expr(expr: &ExprSpec, indent: usize) -> String {
    match expr {
        ExprSpec::Int(v) => v.to_string(),
        ExprSpec::Float(v) => format_number(*v),
        ExprSpec::Bool(b) => b.to_string(),
        ExprSpec::Str(s) => escape_double_quoted(s),
        ExprSpec::Var(name) => to_camel_case(name),
        ExprSpec::List { items, elem_type } => {
            if items.is_empty() {
                if let Some(ty) = elem_type {
                    return format!("([] as {}[])", fmt_type(ty));
                }
                return "[]".to_string();
            }
            let rendered: Vec<String> = items.iter().map(|i| fmt_expr(i, indent)).collect();
            format!("[{}]", rendered.join(", "))
        }
        ExprSpec::Record { type_name, fields } => {
            let rendered: Vec<String> = fields
                .iter()
                .map(|(k, v)| format!("{}: {}", to_camel_case(k), fmt_expr(v, indent)))
                .collect();
            format!("{type_name}({{ {} }})", rendered.join(", "))
        }
        ExprSpec::Field { target, field } => {
            format!("{}.{}", fmt_expr_paren(target, 9), to_camel_case(field))
        }
        ExprSpec::RecordUpdate { base, updates } => {
            let rendered: Vec<String> = updates
                .iter()
                .map(|(k, v)| format!("{}: {}", to_camel_case(k), fmt_expr(v, indent)))
                .collect();
            format!(
                "{{ ...{}, {} }}",
                fmt_expr_paren(base, 1),
                rendered.join(", ")
            )
        }
        ExprSpec::EnumVariant {
            enum_name,
            variant,
            payload,
        } => match payload {
            Some(p) => format!("{enum_name}.{variant}({})", fmt_expr(p, indent)),
            None => format!("{enum_name}.{variant}"),
        },
        ExprSpec::Some(inner) => format!("Some({})", fmt_expr(inner, indent)),
        ExprSpec::None { ty } => match ty {
            Some(t) => format!("None<{}>()", fmt_type(t)),
            None => "None".to_string(),
        },
        ExprSpec::Ok(inner) => format!("Ok({})", fmt_expr(inner, indent)),
        ExprSpec::Err(inner) => format!("Err({})", fmt_expr(inner, indent)),
        ExprSpec::StrConcat { args } => {
            let mut out = String::from("`");
            for arg in args {
                match arg {
                    ExprSpec::Str(s) => out.push_str(&escape_template_text(s)),
                    other => {
                        out.push_str("${");
                        out.push_str(&fmt_expr(other, indent));
                        out.push('}');
                    }
                }
            }
            out.push('`');
            out
        }
        ExprSpec::Binary { op, left, right } => {
            let (prec, sym, strict_rhs) = binary_prec(op);
            let l = fmt_expr_paren(left, prec);
            let r = if strict_rhs {
                fmt_expr_paren_strict(right, prec)
            } else {
                fmt_expr_paren(right, prec)
            };
            format!("{l} {sym} {r}")
        }
        ExprSpec::Unary { op, expr } => {
            let sym = if op == "not" { "!" } else { "-" };
            format!("{sym}{}", fmt_expr_paren(expr, 8))
        }
        ExprSpec::If {
            cond,
            then_expr,
            else_expr,
        } => format!(
            "{} ? {} : {}",
            fmt_expr_paren_strict(cond, 1),
            fmt_expr_paren(then_expr, 1),
            fmt_expr_paren(else_expr, 1)
        ),
        ExprSpec::Lambda { params, body } => {
            let ps = fmt_params(params);
            if matches!(body.as_ref(), ExprSpec::Let { .. } | ExprSpec::Match { .. }) {
                let ind = indent_str(indent + 1);
                format!(
                    "({ps}) => {{\n{}{ind}}}",
                    fmt_expr_block_body(body, indent + 2)
                )
            } else {
                format!("({ps}) => {}", fmt_expr(body, indent))
            }
        }
        ExprSpec::Let { bindings, body } => {
            let ind = indent_str(indent + 1);
            let mut out = String::from("{\n");
            for b in bindings {
                out.push_str(&format!(
                    "{ind}const {} = {};\n",
                    to_camel_case(&b.name),
                    fmt_expr(&b.value, indent + 1)
                ));
            }
            out.push_str(&fmt_expr_block_body(body, indent + 1));
            out.push_str(&format!("{}}}", indent_str(indent)));
            out
        }
        ExprSpec::Match { scrutinee, arms } => {
            let mut out = format!("match ({}) {{ ", fmt_expr(scrutinee, indent));
            let rendered_arms: Vec<String> = arms
                .iter()
                .map(|arm| {
                    format!(
                        "case {} => {}",
                        fmt_pattern(&arm.pattern),
                        fmt_expr(&arm.body, indent)
                    )
                })
                .collect();
            out.push_str(&rendered_arms.join(", "));
            out.push_str(" }");
            out
        }
        ExprSpec::CallCapability { name, args } => {
            let rendered: Vec<String> = args.iter().map(|a| fmt_expr(a, indent)).collect();
            let dotted = name
                .split('/')
                .map(to_camel_case)
                .collect::<Vec<_>>()
                .join(".");
            format!("{dotted}({})", rendered.join(", "))
        }
        ExprSpec::Call { name, args } => {
            if is_method_sugar_call(name, args) {
                let target = fmt_expr_paren(&args[0], 9);
                return match (name.as_str(), args.len()) {
                    ("len", 1) => format!("{target}.length"),
                    ("trim", 1) => format!("{target}.trim()"),
                    ("lower", 1) => format!("{target}.toLowerCase()"),
                    ("upper", 1) => format!("{target}.toUpperCase()"),
                    ("reverse", 1) => format!("{target}.reverse()"),
                    ("map", 2) => format!("{target}.map({})", fmt_expr(&args[1], indent)),
                    ("filter", 2) => format!("{target}.filter({})", fmt_expr(&args[1], indent)),
                    ("find", 2) => format!("{target}.find({})", fmt_expr(&args[1], indent)),
                    ("any?", 2) => format!("{target}.some({})", fmt_expr(&args[1], indent)),
                    ("all?", 2) => format!("{target}.every({})", fmt_expr(&args[1], indent)),
                    ("sort-by", 2) => format!("{target}.sortBy({})", fmt_expr(&args[1], indent)),
                    ("sort-by-desc", 2) => {
                        format!("{target}.sortByDesc({})", fmt_expr(&args[1], indent))
                    }
                    ("append", 2) => format!("{target}.append({})", fmt_expr(&args[1], indent)),
                    ("concat", 2) => format!("{target}.concat({})", fmt_expr(&args[1], indent)),
                    ("take", 2) => format!("{target}.take({})", fmt_expr(&args[1], indent)),
                    ("drop", 2) => format!("{target}.drop({})", fmt_expr(&args[1], indent)),
                    ("contains?", 2) => {
                        format!("{target}.includes({})", fmt_expr(&args[1], indent))
                    }
                    ("starts-with?", 2) => {
                        format!("{target}.startsWith({})", fmt_expr(&args[1], indent))
                    }
                    ("ends-with?", 2) => {
                        format!("{target}.endsWith({})", fmt_expr(&args[1], indent))
                    }
                    ("split", 2) => format!("{target}.split({})", fmt_expr(&args[1], indent)),
                    ("join", 2) => format!("{target}.join({})", fmt_expr(&args[1], indent)),
                    ("fold", 3) => format!(
                        "{target}.reduce({}, {})",
                        fmt_expr(&args[2], indent),
                        fmt_expr(&args[1], indent)
                    ),
                    ("replace", 3) => format!(
                        "{target}.replace({}, {})",
                        fmt_expr(&args[1], indent),
                        fmt_expr(&args[2], indent)
                    ),
                    _ => unreachable!(),
                };
            }
            let rendered: Vec<String> = args.iter().map(|a| fmt_expr(a, indent)).collect();
            format!("{}({})", to_camel_case(name), rendered.join(", "))
        }
        ExprSpec::InteractionQuery { kind, target } => {
            let fn_name = match kind {
                refinel_core::ast::InteractionQueryKind::Hovered => "isHovered",
                refinel_core::ast::InteractionQueryKind::Pressed => "isPressed",
                refinel_core::ast::InteractionQueryKind::Focused => "isFocused",
            };
            match target {
                Some(id) => format!("{fn_name}({})", escape_double_quoted(id)),
                None => format!("{fn_name}()"),
            }
        }
    }
}

fn fmt_pattern(pat: &PatternSpec) -> String {
    match pat {
        PatternSpec::Wildcard => "_".to_string(),
        PatternSpec::Binding(name) => to_camel_case(name),
        PatternSpec::Int(v) => v.to_string(),
        PatternSpec::Bool(b) => b.to_string(),
        PatternSpec::Str(s) => escape_double_quoted(s),
        PatternSpec::None => "None".to_string(),
        PatternSpec::Some { binding } => format!("Some({})", fmt_payload_pattern(binding)),
        PatternSpec::Ok { binding } => format!("Ok({})", fmt_payload_pattern(binding)),
        PatternSpec::Err { binding } => format!("Err({})", fmt_payload_pattern(binding)),
        PatternSpec::EnumVariant {
            enum_name,
            variant,
            payload,
        } => match payload {
            Some(p) => format!("{enum_name}.{variant}({})", fmt_payload_pattern(p)),
            None => format!("{enum_name}.{variant}"),
        },
    }
}

fn fmt_payload_pattern(p: &PayloadPatternSpec) -> String {
    match p {
        PayloadPatternSpec::Wildcard => "_".to_string(),
        PayloadPatternSpec::Binding(name) => to_camel_case(name),
    }
}

fn fmt_action(action: &ActionSpec, indent: usize) -> String {
    let ind = indent_str(indent);
    let mut out = format!(
        "{ind}action {}({}) {{\n",
        to_camel_case(&action.name),
        fmt_params(&action.params)
    );
    out.push_str(&fmt_stmt(&action.body, indent + 1));
    out.push_str(&format!("{ind}}}\n"));
    out
}

fn fmt_stmt(stmt: &StmtSpec, indent: usize) -> String {
    let ind = indent_str(indent);
    match stmt {
        StmtSpec::Do { statements } => {
            let mut out = String::new();
            for s in statements {
                out.push_str(&fmt_stmt(s, indent));
            }
            out
        }
        StmtSpec::Let { bindings, body } => {
            let mut out = String::new();
            for b in bindings {
                out.push_str(&format!(
                    "{ind}const {} = {};\n",
                    to_camel_case(&b.name),
                    fmt_expr(&b.value, indent)
                ));
            }
            out.push_str(&fmt_stmt(body, indent));
            out
        }
        StmtSpec::Set { target, value } => {
            format!(
                "{ind}{} = {};\n",
                to_camel_case(target),
                fmt_expr(value, indent)
            )
        }
        StmtSpec::Await { expr } => {
            format!("{ind}await {};\n", fmt_expr(expr, indent))
        }
        StmtSpec::Animate { node_id } => {
            format!("{ind}animate({});\n", escape_double_quoted(node_id))
        }
        StmtSpec::Navigate { screen, args } => {
            let rendered: Vec<String> = args.iter().map(|a| fmt_expr(a, indent)).collect();
            if rendered.is_empty() {
                format!("{ind}navigate({screen});\n")
            } else {
                format!("{ind}navigate({screen}, {});\n", rendered.join(", "))
            }
        }
        StmtSpec::Replace { screen, args } => {
            let rendered: Vec<String> = args.iter().map(|a| fmt_expr(a, indent)).collect();
            if rendered.is_empty() {
                format!("{ind}replace({screen});\n")
            } else {
                format!("{ind}replace({screen}, {});\n", rendered.join(", "))
            }
        }
        StmtSpec::Back => format!("{ind}back();\n"),
        StmtSpec::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let mut out = format!("{ind}if ({}) {{\n", fmt_expr(cond, indent));
            out.push_str(&fmt_stmt(then_branch, indent + 1));
            if let Some(el) = else_branch {
                let mut cur = el.as_ref();
                loop {
                    if let StmtSpec::If {
                        cond: ec,
                        then_branch: et,
                        else_branch: ee,
                    } = cur
                    {
                        out.push_str(&format!("{ind}}} else if ({}) {{\n", fmt_expr(ec, indent)));
                        out.push_str(&fmt_stmt(et, indent + 1));
                        if let Some(next_el) = ee {
                            cur = next_el.as_ref();
                            continue;
                        }
                        break;
                    }
                    out.push_str(&format!("{ind}}} else {{\n"));
                    out.push_str(&fmt_stmt(cur, indent + 1));
                    break;
                }
            }
            out.push_str(&format!("{ind}}}\n"));
            out
        }
        StmtSpec::Match { scrutinee, arms } => {
            let mut out = format!("{ind}match ({}) {{\n", fmt_expr(scrutinee, indent));
            for arm in arms {
                out.push_str(&format!(
                    "{ind}  case {} => {{\n",
                    fmt_pattern(&arm.pattern)
                ));
                out.push_str(&fmt_stmt(&arm.body, indent + 2));
                out.push_str(&format!("{ind}  }}\n"));
            }
            out.push_str(&format!("{ind}}}\n"));
            out
        }
        StmtSpec::Expr(e) => format!("{ind}{};\n", fmt_expr(e, indent)),
    }
}

fn fmt_prop_expr_value(prop_kebab: &str, prop: &PropValueSpec) -> String {
    match prop {
        PropValueSpec::Literal(lit) => match lit {
            LiteralValue::Str(s) => escape_double_quoted(s),
            LiteralValue::Int(i) => i.to_string(),
            LiteralValue::Float(f) => format_number(*f),
            LiteralValue::Percent(f) => format!("\"{}%\"", format_number(*f)),
            LiteralValue::Bool(b) => b.to_string(),
            LiteralValue::Keyword(k) => {
                let clean = k.trim_start_matches(':');
                if is_keyword_prop(prop_kebab) {
                    escape_double_quoted(clean)
                } else {
                    escape_double_quoted(&format!(":{clean}"))
                }
            }
        },
        PropValueSpec::TokenRef { category, name } => {
            let cat = match category {
                TokenCategory::Color => "color",
                TokenCategory::Space => "space",
                TokenCategory::Radius => "radius",
            };
            format!("{cat}.{}", to_camel_case(name))
        }
        PropValueSpec::StyleRef(name) => {
            let clean = name.trim_start_matches(':').trim_start_matches("style/");
            format!("style.{}", to_camel_case(clean))
        }
        PropValueSpec::IconRef(name) => {
            let clean = name.trim_start_matches(':').trim_start_matches("icon/");
            format!("icon.{}", to_camel_case(clean))
        }
        PropValueSpec::AssetRef(name) => {
            let clean = name.trim_start_matches(':').trim_start_matches("asset/");
            format!("asset.{}", to_camel_case(clean))
        }
        PropValueSpec::StateBind(name) => to_camel_case(name),
        PropValueSpec::ActionCall { name, args } => {
            let fn_name = to_camel_case(name);
            if args.is_empty() {
                fn_name
            } else {
                let rendered: Vec<String> = args.iter().map(|a| fmt_expr(a, 0)).collect();
                format!("() => {fn_name}({})", rendered.join(", "))
            }
        }
        PropValueSpec::Expr(expr) => fmt_expr(expr, 0),
        PropValueSpec::LinearGradient { angle, stops } => {
            let rendered_stops: Vec<String> = stops
                .iter()
                .map(|s| {
                    let c = match &s.color {
                        refinel_core::ast::GradientColor::Token { name, .. } => {
                            format!("color.{}", to_camel_case(name))
                        }
                        refinel_core::ast::GradientColor::Hex(hex) => escape_double_quoted(hex),
                    };
                    match s.position {
                        Some(p) => format!("[{c}, {}]", format_number(p)),
                        None => c,
                    }
                })
                .collect();
            format!(
                "linearGradient({}, [{}])",
                format_number(*angle),
                rendered_stops.join(", ")
            )
        }
        PropValueSpec::RadialGradient { stops } => {
            let rendered_stops: Vec<String> = stops
                .iter()
                .map(|s| {
                    let c = match &s.color {
                        refinel_core::ast::GradientColor::Token { name, .. } => {
                            format!("color.{}", to_camel_case(name))
                        }
                        refinel_core::ast::GradientColor::Hex(hex) => escape_double_quoted(hex),
                    };
                    match s.position {
                        Some(p) => format!("[{c}, {}]", format_number(p)),
                        None => c,
                    }
                })
                .collect();
            format!("radialGradient([{}])", rendered_stops.join(", "))
        }
    }
}

fn fmt_prop_attr(prop_kebab: &str, prop: &PropValueSpec) -> String {
    let key = to_camel_case(prop_kebab);
    match prop {
        PropValueSpec::Literal(LiteralValue::Str(s)) => {
            if s.starts_with(':') {
                format!("{key}={{{}}}", escape_double_quoted(s))
            } else {
                format!("{key}={}", escape_jsx_attr_string(s))
            }
        }
        PropValueSpec::Literal(LiteralValue::Percent(f)) => {
            format!("{key}=\"{}%\"", format_number(*f))
        }
        PropValueSpec::Literal(LiteralValue::Keyword(k)) => {
            let clean = k.trim_start_matches(':');
            if is_keyword_prop(prop_kebab) {
                format!("{key}=\"{clean}\"")
            } else {
                format!("{key}=\":{clean}\"")
            }
        }
        other => format!("{key}={{{}}}", fmt_prop_expr_value(prop_kebab, other)),
    }
}

fn fmt_node(node: &NodeSpec, indent: usize) -> String {
    let ind = indent_str(indent);
    let tag = to_camel_case(&node.kind);
    let mut attrs = Vec::new();
    if let Some(id) = &node.id {
        attrs.push(format!("id={}", escape_jsx_attr_string(id)));
    }

    if node.kind == "if" {
        if let Some(cond) = &node.condition {
            attrs.push(format!("when={{{}}}", fmt_expr(cond, indent)));
        }
    } else if node.kind == "for"
        && let Some(fl) = &node.for_loop
    {
        attrs.push(format!("each={{{}}}", fmt_expr(&fl.items, indent)));
        attrs.push(format!(
            "as={}",
            escape_jsx_attr_string(&to_camel_case(&fl.item))
        ));
        if let Some(k) = &fl.key {
            attrs.push(format!("key={{{}}}", fmt_expr(k, indent)));
        }
    }

    for (k, v) in &node.props {
        if k != "on-tap" && k != "on-submit" {
            attrs.push(fmt_prop_attr(k, v));
        }
    }
    for (k, v) in &node.props {
        if k == "on-tap" || k == "on-submit" {
            attrs.push(fmt_prop_attr(k, v));
        }
    }

    if !node.states.is_empty() {
        let mut st_entries = Vec::new();
        for st in &node.states {
            let mut fields = vec![format!("when: {}", fmt_expr(&st.when, indent))];
            for (pk, pv) in &st.props {
                fields.push(format!(
                    "{}: {}",
                    to_camel_case(pk),
                    fmt_prop_expr_value(pk, pv)
                ));
            }
            st_entries.push(format!(
                "{}: {{ {} }}",
                to_camel_case(&st.name),
                fields.join(", ")
            ));
        }
        attrs.push(format!("states={{{{ {} }}}}", st_entries.join(", ")));
    }

    let attr_str = if attrs.is_empty() {
        String::new()
    } else {
        format!(" {}", attrs.join(" "))
    };

    if node.children.is_empty() {
        format!("{ind}<{tag}{attr_str} />\n")
    } else {
        let mut out = format!("{ind}<{tag}{attr_str}>\n");
        for child in &node.children {
            out.push_str(&fmt_node(child, indent + 1));
        }
        out.push_str(&format!("{ind}</{tag}>\n"));
        out
    }
}

// ---------------------------------------------------------------------------
// Lexer (with nested template-literal interpolation support)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String),
    TemplateNoSub(String),
    TemplateHead(String),
    TemplateMiddle(String),
    TemplateTail(String),
    // Delimiters & punctuation
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Colon,
    Dot,
    DotDotDot,
    Question,
    Arrow,     // =>
    TagClose,  // </
    SelfClose, // />
    Eq,        // =
    EqEq,      // ==
    EqEqEq,    // ===
    BangEq,    // !=
    BangEqEq,  // !==
    Lt,        // <
    LtEq,      // <=
    Gt,        // >
    GtEq,      // >=
    AndAnd,    // &&
    OrOr,      // ||
    Plus,      // +
    PlusEq,    // +=
    Minus,     // -
    MinusEq,   // -=
    Star,      // *
    Slash,     // /
    Percent,   // %
    Bang,      // !
    Eof,
}

#[derive(Debug, Clone)]
struct SpannedTok {
    tok: Tok,
    line: usize,
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
    brace_stack: Vec<usize>,
    pending_template_tail: bool,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src: src.as_bytes(),
            pos: 0,
            line: 1,
            brace_stack: Vec::new(),
            pending_template_tail: false,
        }
    }

    fn peek_char(&self) -> Option<char> {
        if self.pos >= self.src.len() {
            return None;
        }
        std::str::from_utf8(&self.src[self.pos..])
            .ok()
            .and_then(|s| s.chars().next())
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn peek_byte(&self, offset: usize) -> Option<u8> {
        self.src.get(self.pos + offset).copied()
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), String> {
        loop {
            match self.peek_byte(0) {
                Some(b' ' | b'\t' | b'\r') => self.pos += 1,
                Some(b'\n') => {
                    self.pos += 1;
                    self.line += 1;
                }
                Some(b'/') if self.peek_byte(1) == Some(b'/') => {
                    self.pos += 2;
                    while let Some(b) = self.peek_byte(0) {
                        self.pos += 1;
                        if b == b'\n' {
                            self.line += 1;
                            break;
                        }
                    }
                }
                Some(b'/') if self.peek_byte(1) == Some(b'*') => {
                    let start_line = self.line;
                    self.pos += 2;
                    let mut closed = false;
                    while let Some(b) = self.peek_byte(0) {
                        if b == b'\n' {
                            self.line += 1;
                            self.pos += 1;
                        } else if b == b'*' && self.peek_byte(1) == Some(b'/') {
                            self.pos += 2;
                            closed = true;
                            break;
                        } else {
                            self.pos += 1;
                        }
                    }
                    if !closed {
                        return Err(format!("unterminated block comment at line {start_line}"));
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn read_escape(&mut self) -> Result<char, String> {
        let Some(ch) = self.next_char() else {
            return Err(format!(
                "unterminated escape sequence at line {}",
                self.line
            ));
        };
        Ok(match ch {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '\\' => '\\',
            '"' => '"',
            '\'' => '\'',
            '`' => '`',
            '$' => '$',
            '0' => '\0',
            other => other,
        })
    }

    fn read_string(&mut self, quote: char) -> Result<String, String> {
        let start_line = self.line;
        let mut buf = String::new();
        while let Some(ch) = self.next_char() {
            if ch == quote {
                return Ok(buf);
            }
            if ch == '\\' {
                buf.push(self.read_escape()?);
            } else {
                buf.push(ch);
            }
        }
        Err(format!("unterminated string literal at line {start_line}"))
    }

    fn read_template_chunk(&mut self, is_head: bool) -> Result<Tok, String> {
        let start_line = self.line;
        let mut buf = String::new();
        while let Some(ch) = self.next_char() {
            if ch == '`' {
                return Ok(if is_head {
                    Tok::TemplateNoSub(buf)
                } else {
                    Tok::TemplateTail(buf)
                });
            }
            if ch == '\\' {
                buf.push(self.read_escape()?);
                continue;
            }
            if ch == '$' && self.peek_byte(0) == Some(b'{') {
                self.pos += 1;
                self.brace_stack.push(0);
                return Ok(if is_head {
                    Tok::TemplateHead(buf)
                } else {
                    Tok::TemplateMiddle(buf)
                });
            }
            buf.push(ch);
        }
        Err(format!(
            "unterminated template literal at line {start_line}"
        ))
    }

    fn read_number(&mut self) -> Result<Tok, String> {
        let start = self.pos;
        let line = self.line;
        let mut is_float = false;
        while let Some(b) = self.peek_byte(0) {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.peek_byte(0) == Some(b'.') && self.peek_byte(1).is_some_and(|b| b.is_ascii_digit())
        {
            is_float = true;
            self.pos += 1;
            while let Some(b) = self.peek_byte(0) {
                if b.is_ascii_digit() {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        if matches!(self.peek_byte(0), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek_byte(0), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            while let Some(b) = self.peek_byte(0) {
                if b.is_ascii_digit() {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        let slice = std::str::from_utf8(&self.src[start..self.pos]).map_err(|e| e.to_string())?;
        if is_float {
            let v = slice
                .parse::<f64>()
                .map_err(|e| format!("invalid float '{slice}' at line {line}: {e}"))?;
            Ok(Tok::Float(v))
        } else {
            let v = slice
                .parse::<i64>()
                .map_err(|e| format!("invalid integer '{slice}' at line {line}: {e}"))?;
            Ok(Tok::Int(v))
        }
    }

    fn tokenize(mut self) -> Result<Vec<SpannedTok>, String> {
        let mut out = Vec::new();
        loop {
            if self.pending_template_tail {
                self.pending_template_tail = false;
                let line = self.line;
                let tok = self.read_template_chunk(false)?;
                out.push(SpannedTok { tok, line });
                continue;
            }
            self.skip_ws_and_comments()?;
            let line = self.line;
            let Some(b) = self.peek_byte(0) else {
                if !self.brace_stack.is_empty() {
                    return Err(format!("unclosed template interpolation at line {line}"));
                }
                out.push(SpannedTok {
                    tok: Tok::Eof,
                    line,
                });
                return Ok(out);
            };

            let tok = match b {
                b'(' => {
                    self.pos += 1;
                    Tok::LParen
                }
                b')' => {
                    self.pos += 1;
                    Tok::RParen
                }
                b'{' => {
                    self.pos += 1;
                    if let Some(top) = self.brace_stack.last_mut() {
                        *top += 1;
                    }
                    Tok::LBrace
                }
                b'}' => {
                    self.pos += 1;
                    if let Some(top) = self.brace_stack.last_mut() {
                        if *top == 0 {
                            self.brace_stack.pop();
                            self.pending_template_tail = true;
                            continue;
                        } else {
                            *top -= 1;
                        }
                    }
                    Tok::RBrace
                }
                b'[' => {
                    self.pos += 1;
                    Tok::LBracket
                }
                b']' => {
                    self.pos += 1;
                    Tok::RBracket
                }
                b',' => {
                    self.pos += 1;
                    Tok::Comma
                }
                b';' => {
                    self.pos += 1;
                    Tok::Semi
                }
                b':' => {
                    self.pos += 1;
                    Tok::Colon
                }
                b'?' => {
                    self.pos += 1;
                    Tok::Question
                }
                b'.' => {
                    if self.peek_byte(1) == Some(b'.') && self.peek_byte(2) == Some(b'.') {
                        self.pos += 3;
                        Tok::DotDotDot
                    } else {
                        self.pos += 1;
                        Tok::Dot
                    }
                }
                b'=' => {
                    if self.peek_byte(1) == Some(b'=') && self.peek_byte(2) == Some(b'=') {
                        self.pos += 3;
                        Tok::EqEqEq
                    } else if self.peek_byte(1) == Some(b'=') {
                        self.pos += 2;
                        Tok::EqEq
                    } else if self.peek_byte(1) == Some(b'>') {
                        self.pos += 2;
                        Tok::Arrow
                    } else {
                        self.pos += 1;
                        Tok::Eq
                    }
                }
                b'!' => {
                    if self.peek_byte(1) == Some(b'=') && self.peek_byte(2) == Some(b'=') {
                        self.pos += 3;
                        Tok::BangEqEq
                    } else if self.peek_byte(1) == Some(b'=') {
                        self.pos += 2;
                        Tok::BangEq
                    } else {
                        self.pos += 1;
                        Tok::Bang
                    }
                }
                b'<' => {
                    if self.peek_byte(1) == Some(b'/') {
                        self.pos += 2;
                        Tok::TagClose
                    } else if self.peek_byte(1) == Some(b'=') {
                        self.pos += 2;
                        Tok::LtEq
                    } else {
                        self.pos += 1;
                        Tok::Lt
                    }
                }
                b'>' => {
                    if self.peek_byte(1) == Some(b'=') {
                        self.pos += 2;
                        Tok::GtEq
                    } else {
                        self.pos += 1;
                        Tok::Gt
                    }
                }
                b'&' if self.peek_byte(1) == Some(b'&') => {
                    self.pos += 2;
                    Tok::AndAnd
                }
                b'|' if self.peek_byte(1) == Some(b'|') => {
                    self.pos += 2;
                    Tok::OrOr
                }
                b'+' => {
                    if self.peek_byte(1) == Some(b'=') {
                        self.pos += 2;
                        Tok::PlusEq
                    } else {
                        self.pos += 1;
                        Tok::Plus
                    }
                }
                b'-' => {
                    if self.peek_byte(1) == Some(b'=') {
                        self.pos += 2;
                        Tok::MinusEq
                    } else {
                        self.pos += 1;
                        Tok::Minus
                    }
                }
                b'*' => {
                    self.pos += 1;
                    Tok::Star
                }
                b'/' => {
                    if self.peek_byte(1) == Some(b'>') {
                        self.pos += 2;
                        Tok::SelfClose
                    } else {
                        self.pos += 1;
                        Tok::Slash
                    }
                }
                b'%' => {
                    self.pos += 1;
                    Tok::Percent
                }
                b'"' => {
                    self.pos += 1;
                    Tok::Str(self.read_string('"')?)
                }
                b'\'' => {
                    self.pos += 1;
                    Tok::Str(self.read_string('\'')?)
                }
                b'`' => {
                    self.pos += 1;
                    self.read_template_chunk(true)?
                }
                b'0'..=b'9' => self.read_number()?,
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                    let start = self.pos;
                    self.pos += 1;
                    while let Some(c) = self.peek_byte(0) {
                        if c.is_ascii_alphanumeric() || c == b'_' {
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                    let slice = std::str::from_utf8(&self.src[start..self.pos])
                        .map_err(|e| e.to_string())?;
                    Tok::Ident(slice.to_string())
                }
                _ => {
                    let ch = self.peek_char().unwrap_or('?');
                    return Err(format!("unexpected character '{ch}' at line {line}"));
                }
            };
            out.push(SpannedTok { tok, line });
        }
    }
}

// ---------------------------------------------------------------------------
// Parser: TS-DSL tokens -> DocumentSpec
// ---------------------------------------------------------------------------

struct Parser {
    toks: Vec<SpannedTok>,
    pos: usize,
    enum_names: HashSet<String>,
    capabilities: HashSet<String>,
}

impl Parser {
    fn new(toks: Vec<SpannedTok>) -> Self {
        let mut enum_names = HashSet::new();
        enum_names.insert("HttpError".to_string());
        for i in 0..toks.len().saturating_sub(1) {
            if matches!(&toks[i].tok, Tok::Ident(k) if k == "enum")
                && let Tok::Ident(name) = &toks[i + 1].tok
                && is_pascal(name)
            {
                enum_names.insert(name.clone());
            }
        }
        Self {
            toks,
            pos: 0,
            enum_names,
            capabilities: HashSet::new(),
        }
    }

    fn cur(&self) -> &Tok {
        self.toks.get(self.pos).map(|t| &t.tok).unwrap_or(&Tok::Eof)
    }

    fn cur_line(&self) -> usize {
        self.toks.get(self.pos).map(|t| t.line).unwrap_or(0)
    }

    fn peek(&self, offset: usize) -> &Tok {
        self.toks
            .get(self.pos + offset)
            .map(|t| &t.tok)
            .unwrap_or(&Tok::Eof)
    }

    fn bump(&mut self) -> Tok {
        let tok = self.cur().clone();
        if self.pos < self.toks.len() {
            self.pos += 1;
        }
        tok
    }

    fn is_kw(&self, kw: &str) -> bool {
        matches!(self.cur(), Tok::Ident(s) if s == kw)
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        if self.is_kw(kw) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_tok(&mut self, expected: &Tok) -> bool {
        if self.cur() == expected {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_opt_sep(&mut self) {
        while matches!(self.cur(), Tok::Semi | Tok::Comma) {
            self.bump();
        }
    }

    fn expect_tok(&mut self, expected: &Tok, what: &str) -> Result<(), String> {
        if self.cur() == expected {
            self.bump();
            Ok(())
        } else {
            Err(format!(
                "line {}: expected {what}, got {:?}",
                self.cur_line(),
                self.cur()
            ))
        }
    }

    fn expect_kw(&mut self, kw: &str) -> Result<(), String> {
        if self.is_kw(kw) {
            self.bump();
            Ok(())
        } else {
            Err(format!(
                "line {}: expected '{kw}', got {:?}",
                self.cur_line(),
                self.cur()
            ))
        }
    }

    fn expect_ident(&mut self, what: &str) -> Result<String, String> {
        match self.cur().clone() {
            Tok::Ident(s) => {
                self.bump();
                Ok(s)
            }
            other => Err(format!(
                "line {}: expected {what}, got {other:?}",
                self.cur_line()
            )),
        }
    }

    fn expect_str(&mut self, what: &str) -> Result<String, String> {
        match self.cur().clone() {
            Tok::Str(s) | Tok::TemplateNoSub(s) => {
                self.bump();
                Ok(s)
            }
            other => Err(format!(
                "line {}: expected {what}, got {other:?}",
                self.cur_line()
            )),
        }
    }

    fn expect_number(&mut self, what: &str) -> Result<f64, String> {
        let neg = self.eat_tok(&Tok::Minus);
        let val = match self.cur().clone() {
            Tok::Int(i) => {
                self.bump();
                i as f64
            }
            Tok::Float(f) => {
                self.bump();
                f
            }
            other => {
                return Err(format!(
                    "line {}: expected {what}, got {other:?}",
                    self.cur_line()
                ));
            }
        };
        Ok(if neg { -val } else { val })
    }

    // -----------------------------------------------------------------------
    // Top-level app
    // -----------------------------------------------------------------------

    fn parse_app(&mut self) -> Result<DocumentSpec, String> {
        self.eat_kw("export");
        self.expect_kw("app")?;
        let app_name = self.expect_ident("app name")?;
        self.expect_tok(&Tok::LBrace, "'{'")?;

        let mut capabilities = Vec::new();
        let mut tokens = TokensSpec::default();
        let mut styles = Vec::new();
        let mut records = Vec::new();
        let mut enums = Vec::new();
        let mut functions = Vec::new();
        let mut app_derived = Vec::new();
        let mut screens = Vec::new();

        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            self.eat_kw("export");
            if self.eat_kw("capabilities") {
                self.eat_tok(&Tok::Colon);
                self.eat_tok(&Tok::Eq);
                self.expect_tok(&Tok::LBracket, "'['")?;
                while !matches!(self.cur(), Tok::RBracket | Tok::Eof) {
                    let cap = self.expect_str("capability string")?;
                    self.capabilities.insert(cap.clone());
                    capabilities.push(cap);
                    self.eat_tok(&Tok::Comma);
                }
                self.expect_tok(&Tok::RBracket, "']'")?;
                self.eat_opt_sep();
            } else if self.eat_kw("tokens") {
                tokens = self.parse_tokens()?;
                self.eat_opt_sep();
            } else if self.eat_kw("style") {
                styles.push(self.parse_style()?);
                self.eat_opt_sep();
            } else if self.is_kw("type") || self.is_kw("record") || self.is_kw("interface") {
                records.push(self.parse_record()?);
                self.eat_opt_sep();
            } else if self.is_kw("enum") {
                enums.push(self.parse_enum()?);
                self.eat_opt_sep();
            } else if self.is_kw("function") || self.is_kw("fn") {
                functions.push(self.parse_fn()?);
                self.eat_opt_sep();
            } else if self.eat_kw("derived") {
                let d_name = ident_to_kebab(&self.expect_ident("derived name")?);
                self.expect_tok(&Tok::Colon, "':'")?;
                let ty = self.parse_type()?;
                self.expect_tok(&Tok::Eq, "'='")?;
                let expr = self.parse_expr()?;
                self.eat_opt_sep();
                app_derived.push(DerivedSpec {
                    name: d_name,
                    ty,
                    expr,
                });
            } else if self.is_kw("screen") {
                screens.push(self.parse_screen()?);
                self.eat_opt_sep();
            } else {
                return Err(format!(
                    "line {}: unexpected top-level declaration token {:?}",
                    self.cur_line(),
                    self.cur()
                ));
            }
        }

        self.expect_tok(&Tok::RBrace, "'}'")?;
        if !matches!(self.cur(), Tok::Eof) {
            return Err(format!(
                "line {}: unexpected trailing token {:?}",
                self.cur_line(),
                self.cur()
            ));
        }

        Ok(DocumentSpec {
            app_name,
            imports: Vec::new(),
            components: Vec::new(),
            capabilities,
            assets: Vec::new(),
            tokens,
            styles,
            records,
            enums,
            functions,
            states: Vec::new(),
            derived: app_derived,
            actions: Vec::new(),
            screens,
        })
    }

    fn parse_tokens(&mut self) -> Result<TokensSpec, String> {
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let mut tokens = TokensSpec::default();
        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            let cat = self.expect_ident("token category (color, space, radius)")?;
            let name = ident_to_kebab(&self.expect_ident("token name")?);
            if !self.eat_tok(&Tok::Eq) {
                self.expect_tok(&Tok::Colon, "'=' or ':'")?;
            }
            match cat.as_str() {
                "color" => {
                    self.expect_tok(&Tok::LBrace, "'{'")?;
                    let mut light = None;
                    let mut dark = None;
                    while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
                        let k = self.expect_ident("light or dark")?;
                        self.expect_tok(&Tok::Colon, "':'")?;
                        let v = self.expect_str("color hex string")?;
                        match k.as_str() {
                            "light" => light = Some(v),
                            "dark" => dark = Some(v),
                            other => {
                                return Err(format!(
                                    "line {}: unknown color token key '{other}'",
                                    self.cur_line()
                                ));
                            }
                        }
                        self.eat_opt_sep();
                    }
                    self.expect_tok(&Tok::RBrace, "'}'")?;
                    tokens.colors.push(ColorTokenSpec {
                        name,
                        light: light.ok_or("color token missing 'light'")?,
                        dark: dark.ok_or("color token missing 'dark'")?,
                    });
                }
                "space" => {
                    let value = self.expect_number("space token value")?;
                    tokens.spaces.push(NumberTokenSpec { name, value });
                }
                "radius" => {
                    let value = self.expect_number("radius token value")?;
                    tokens.radii.push(NumberTokenSpec { name, value });
                }
                other => {
                    return Err(format!(
                        "line {}: unknown token category '{other}'",
                        self.cur_line()
                    ));
                }
            }
            self.eat_opt_sep();
        }
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(tokens)
    }

    fn parse_style(&mut self) -> Result<StyleSpec, String> {
        let name = ident_to_kebab(&self.expect_ident("style name")?);
        self.eat_tok(&Tok::Eq);
        let props = self.parse_prop_object()?;
        Ok(StyleSpec { name, props })
    }

    fn parse_record(&mut self) -> Result<RecordSpec, String> {
        let _kw = self.bump(); // type | record | interface
        let name = self.expect_ident("record type name")?;
        self.eat_tok(&Tok::Eq);
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let mut fields = Vec::new();
        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            let field_name = ident_to_kebab(&self.expect_ident("record field name")?);
            self.expect_tok(&Tok::Colon, "':'")?;
            let ty = self.parse_type()?;
            fields.push(RecordFieldSpec {
                name: field_name,
                ty,
            });
            self.eat_opt_sep();
        }
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(RecordSpec { name, fields })
    }

    fn parse_enum(&mut self) -> Result<EnumSpec, String> {
        self.expect_kw("enum")?;
        let name = self.expect_ident("enum name")?;
        self.enum_names.insert(name.clone());
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let mut variants = Vec::new();
        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            let vname = self.expect_ident("enum variant name")?;
            let payload = if self.eat_tok(&Tok::LParen) {
                let ty = self.parse_type()?;
                self.expect_tok(&Tok::RParen, "')'")?;
                Some(ty)
            } else {
                None
            };
            variants.push(EnumVariantSpec {
                name: vname,
                payload,
            });
            self.eat_opt_sep();
        }
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(EnumSpec { name, variants })
    }

    fn parse_type(&mut self) -> Result<TypeSpec, String> {
        let base_name = self.expect_ident("type name")?;
        let mut ty = match base_name.as_str() {
            "int" => TypeSpec::Int,
            "float" => TypeSpec::Float,
            "bool" | "boolean" => TypeSpec::Bool,
            "string" => TypeSpec::String,
            "unit" | "void" => TypeSpec::Unit,
            "List" | "Array" | "list" => {
                self.expect_tok(&Tok::Lt, "'<'")?;
                let inner = self.parse_type()?;
                self.expect_tok(&Tok::Gt, "'>'")?;
                TypeSpec::List(Box::new(inner))
            }
            "Option" | "option" => {
                self.expect_tok(&Tok::Lt, "'<'")?;
                let inner = self.parse_type()?;
                self.expect_tok(&Tok::Gt, "'>'")?;
                TypeSpec::Option(Box::new(inner))
            }
            "Result" | "result" => {
                self.expect_tok(&Tok::Lt, "'<'")?;
                let ok = self.parse_type()?;
                self.expect_tok(&Tok::Comma, "','")?;
                let err = self.parse_type()?;
                self.expect_tok(&Tok::Gt, "'>'")?;
                TypeSpec::Result {
                    ok: Box::new(ok),
                    err: Box::new(err),
                }
            }
            other => TypeSpec::Named(other.to_string()),
        };
        while self.eat_tok(&Tok::LBracket) {
            self.expect_tok(&Tok::RBracket, "']'")?;
            ty = TypeSpec::List(Box::new(ty));
        }
        Ok(ty)
    }

    fn parse_params(&mut self, require_types: bool) -> Result<Vec<ParamSpec>, String> {
        self.expect_tok(&Tok::LParen, "'('")?;
        let mut params = Vec::new();
        while !matches!(self.cur(), Tok::RParen | Tok::Eof) {
            let name = ident_to_kebab(&self.expect_ident("parameter name")?);
            let ty = if self.eat_tok(&Tok::Colon) {
                Some(self.parse_type()?)
            } else if require_types {
                return Err(format!(
                    "line {}: parameter '{name}' requires a type annotation",
                    self.cur_line()
                ));
            } else {
                None
            };
            params.push(ParamSpec { name, ty });
            if !self.eat_tok(&Tok::Comma) {
                break;
            }
        }
        self.expect_tok(&Tok::RParen, "')'")?;
        Ok(params)
    }

    fn parse_fn(&mut self) -> Result<FnSpec, String> {
        let _kw = self.bump(); // function | fn
        let name = ident_to_kebab(&self.expect_ident("function name")?);
        let params = self.parse_params(true)?;
        self.expect_tok(&Tok::Colon, "':' before return type")?;
        let return_type = self.parse_type()?;
        let body = if matches!(self.cur(), Tok::LBrace) {
            self.parse_expr_block()?
        } else if self.eat_tok(&Tok::Arrow) {
            self.parse_expr()?
        } else {
            return Err(format!(
                "line {}: expected '{{' for function body, got {:?}",
                self.cur_line(),
                self.cur()
            ));
        };
        Ok(FnSpec {
            name,
            params,
            return_type,
            body,
        })
    }

    fn parse_action(&mut self) -> Result<ActionSpec, String> {
        self.expect_kw("action")?;
        let name = ident_to_kebab(&self.expect_ident("action name")?);
        let params = self.parse_params(false)?;
        let body = self.parse_stmt_block()?;
        Ok(ActionSpec { name, params, body })
    }

    fn parse_tick(&mut self) -> Result<TickSpec, String> {
        self.expect_kw("tick")?;
        let mode = self.expect_ident("every or once")?;
        self.expect_tok(&Tok::LParen, "'('")?;
        let ms = self.expect_number("tick interval ms")?;
        self.expect_tok(&Tok::RParen, "')'")?;
        let (every_ms, once_ms) = match mode.as_str() {
            "every" => (Some(ms), None),
            "once" => (None, Some(ms)),
            other => {
                return Err(format!(
                    "line {}: expected 'every' or 'once' in tick, got '{other}'",
                    self.cur_line()
                ));
            }
        };
        let mut when = None;
        let mut key = None;
        loop {
            if self.eat_kw("when") {
                self.expect_tok(&Tok::LParen, "'('")?;
                when = Some(self.parse_expr()?);
                self.expect_tok(&Tok::RParen, "')'")?;
            } else if self.eat_kw("key") {
                self.expect_tok(&Tok::LParen, "'('")?;
                key = Some(self.parse_expr()?);
                self.expect_tok(&Tok::RParen, "')'")?;
            } else {
                break;
            }
        }
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let action = ident_to_kebab(&self.expect_ident("tick action name")?);
        let args = if self.eat_tok(&Tok::LParen) {
            self.parse_arg_list(&Tok::RParen)?
        } else {
            Vec::new()
        };
        self.eat_opt_sep();
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(TickSpec {
            every_ms,
            once_ms,
            when,
            key,
            action,
            args,
        })
    }

    fn parse_screen(&mut self) -> Result<ScreenSpec, String> {
        self.expect_kw("screen")?;
        let name = self.expect_ident("screen name")?;
        self.expect_tok(&Tok::LBrace, "'{'")?;

        let mut states = Vec::new();
        let mut derived = Vec::new();
        let mut functions = Vec::new();
        let mut actions = Vec::new();
        let mut ticks = Vec::new();
        let mut view = None;

        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            if self.eat_kw("state") {
                let st_name = ident_to_kebab(&self.expect_ident("state name")?);
                self.expect_tok(&Tok::Colon, "':'")?;
                let ty = self.parse_type()?;
                self.expect_tok(&Tok::Eq, "'='")?;
                let initial = self.parse_expr()?;
                self.eat_opt_sep();
                states.push(StateSpec {
                    name: st_name,
                    ty,
                    initial,
                });
            } else if self.eat_kw("derived") {
                let d_name = ident_to_kebab(&self.expect_ident("derived name")?);
                self.expect_tok(&Tok::Colon, "':'")?;
                let ty = self.parse_type()?;
                self.expect_tok(&Tok::Eq, "'='")?;
                let expr = self.parse_expr()?;
                self.eat_opt_sep();
                derived.push(DerivedSpec {
                    name: d_name,
                    ty,
                    expr,
                });
            } else if self.is_kw("function") || self.is_kw("fn") {
                functions.push(self.parse_fn()?);
                self.eat_opt_sep();
            } else if self.is_kw("action") {
                actions.push(self.parse_action()?);
                self.eat_opt_sep();
            } else if self.is_kw("tick") {
                ticks.push(self.parse_tick()?);
                self.eat_opt_sep();
            } else if self.eat_kw("view") {
                self.expect_tok(&Tok::LBrace, "'{'")?;
                let node = self.parse_jsx_node()?;
                self.eat_opt_sep();
                self.expect_tok(&Tok::RBrace, "'}'")?;
                self.eat_opt_sep();
                view = Some(node);
            } else {
                return Err(format!(
                    "line {}: unexpected token inside screen '{}': {:?}",
                    self.cur_line(),
                    name,
                    self.cur()
                ));
            }
        }
        self.expect_tok(&Tok::RBrace, "'}'")?;
        let view =
            view.ok_or_else(|| format!("screen '{name}' is missing a view {{ ... }} block"))?;
        Ok(ScreenSpec {
            name,
            params: Vec::new(),
            states,
            derived,
            functions,
            actions,
            ticks,
            on_appear: Vec::new(),
            on_disappear: Vec::new(),
            on_change: Vec::new(),
            view,
        })
    }

    // -----------------------------------------------------------------------
    // Pure expressions
    // -----------------------------------------------------------------------

    fn parse_expr(&mut self) -> Result<ExprSpec, String> {
        self.parse_ternary()
    }

    fn parse_ternary(&mut self) -> Result<ExprSpec, String> {
        let cond = self.parse_or()?;
        if self.eat_tok(&Tok::Question) {
            let then_expr = self.parse_expr()?;
            self.expect_tok(&Tok::Colon, "':' in ternary expression")?;
            let else_expr = self.parse_expr()?;
            Ok(ExprSpec::If {
                cond: Box::new(cond),
                then_expr: Box::new(then_expr),
                else_expr: Box::new(else_expr),
            })
        } else {
            Ok(cond)
        }
    }

    fn parse_or(&mut self) -> Result<ExprSpec, String> {
        let mut lhs = self.parse_and()?;
        while self.eat_tok(&Tok::OrOr) {
            let rhs = self.parse_and()?;
            lhs = ExprSpec::Binary {
                op: "or".to_string(),
                left: Box::new(lhs),
                right: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<ExprSpec, String> {
        let mut lhs = self.parse_equality()?;
        while self.eat_tok(&Tok::AndAnd) {
            let rhs = self.parse_equality()?;
            lhs = ExprSpec::Binary {
                op: "and".to_string(),
                left: Box::new(lhs),
                right: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_equality(&mut self) -> Result<ExprSpec, String> {
        let mut lhs = self.parse_relational()?;
        loop {
            let op = match self.cur() {
                Tok::EqEqEq | Tok::EqEq => "=",
                Tok::BangEqEq | Tok::BangEq => "!=",
                _ => break,
            };
            self.bump();
            let rhs = self.parse_relational()?;
            lhs = ExprSpec::Binary {
                op: op.to_string(),
                left: Box::new(lhs),
                right: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_relational(&mut self) -> Result<ExprSpec, String> {
        let mut lhs = self.parse_additive()?;
        loop {
            let op = match self.cur() {
                Tok::Lt => "<",
                Tok::LtEq => "<=",
                Tok::Gt => ">",
                Tok::GtEq => ">=",
                _ => break,
            };
            self.bump();
            let rhs = self.parse_additive()?;
            lhs = ExprSpec::Binary {
                op: op.to_string(),
                left: Box::new(lhs),
                right: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn is_str_like(expr: &ExprSpec) -> bool {
        matches!(expr, ExprSpec::Str(_) | ExprSpec::StrConcat { .. })
    }

    fn concat_exprs(lhs: ExprSpec, rhs: ExprSpec) -> ExprSpec {
        let mut args = Vec::new();
        match lhs {
            ExprSpec::StrConcat { args: a } => args.extend(a),
            other => args.push(other),
        }
        match rhs {
            ExprSpec::StrConcat { args: a } => args.extend(a),
            other => args.push(other),
        }
        ExprSpec::StrConcat { args }
    }

    fn parse_additive(&mut self) -> Result<ExprSpec, String> {
        let mut lhs = self.parse_multiplicative()?;
        loop {
            match self.cur() {
                Tok::Plus => {
                    self.bump();
                    let rhs = self.parse_multiplicative()?;
                    if Self::is_str_like(&lhs) || Self::is_str_like(&rhs) {
                        lhs = Self::concat_exprs(lhs, rhs);
                    } else {
                        lhs = ExprSpec::Binary {
                            op: "+".to_string(),
                            left: Box::new(lhs),
                            right: Box::new(rhs),
                        };
                    }
                }
                Tok::Minus => {
                    self.bump();
                    let rhs = self.parse_multiplicative()?;
                    lhs = ExprSpec::Binary {
                        op: "-".to_string(),
                        left: Box::new(lhs),
                        right: Box::new(rhs),
                    };
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_multiplicative(&mut self) -> Result<ExprSpec, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.cur() {
                Tok::Star => "*",
                Tok::Slash => "/",
                Tok::Percent => "mod",
                _ => break,
            };
            self.bump();
            let rhs = self.parse_unary()?;
            lhs = ExprSpec::Binary {
                op: op.to_string(),
                left: Box::new(lhs),
                right: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<ExprSpec, String> {
        if self.eat_tok(&Tok::Bang) {
            let expr = self.parse_unary()?;
            return Ok(ExprSpec::Unary {
                op: "not".to_string(),
                expr: Box::new(expr),
            });
        }
        if self.eat_tok(&Tok::Minus) {
            let expr = self.parse_unary()?;
            return Ok(match expr {
                ExprSpec::Int(v) => ExprSpec::Int(-v),
                ExprSpec::Float(v) => ExprSpec::Float(-v),
                other => ExprSpec::Unary {
                    op: "neg".to_string(),
                    expr: Box::new(other),
                },
            });
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<ExprSpec, String> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.eat_tok(&Tok::Dot) {
                let member = self.expect_ident("member or method name")?;
                if self.eat_tok(&Tok::LParen) {
                    let args = self.parse_arg_list(&Tok::RParen)?;
                    expr = self.lower_method_call(expr, &member, args)?;
                } else if member == "length" {
                    expr = ExprSpec::Call {
                        name: "len".to_string(),
                        args: vec![expr],
                    };
                } else {
                    expr = ExprSpec::Field {
                        target: Box::new(expr),
                        field: ident_to_kebab(&member),
                    };
                }
            } else if self.is_kw("as") {
                self.bump();
                let ty = self.parse_type()?;
                if let ExprSpec::List {
                    ref items,
                    ref mut elem_type,
                } = expr
                    && items.is_empty()
                    && let TypeSpec::List(inner) = ty
                {
                    *elem_type = Some(*inner);
                }
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn lower_method_call(
        &self,
        target: ExprSpec,
        method: &str,
        mut args: Vec<ExprSpec>,
    ) -> Result<ExprSpec, String> {
        // Capability calls like clipboard.copy(x)
        if let ExprSpec::Var(ref prefix) = target {
            let cap = format!("{prefix}/{}", ident_to_kebab(method));
            if self.capabilities.contains(&cap) {
                return Ok(ExprSpec::CallCapability { name: cap, args });
            }
        }

        match method {
            "reduce" => {
                if args.len() != 2 {
                    return Err(format!(
                        "line {}: .reduce() expects (fn, init), got {} args",
                        self.cur_line(),
                        args.len()
                    ));
                }
                let init = args.pop().unwrap();
                let func = args.pop().unwrap();
                Ok(ExprSpec::Call {
                    name: "fold".to_string(),
                    args: vec![target, init, func],
                })
            }
            "map" | "filter" | "find" | "append" | "concat" | "reverse" | "take" | "drop"
            | "trim" | "replace" | "split" | "join" | "sortBy" | "sortByDesc" => {
                let name = call_name_to_kebab(method);
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(target);
                full.extend(args);
                Ok(ExprSpec::Call { name, args: full })
            }
            "some" => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(target);
                full.extend(args);
                Ok(ExprSpec::Call {
                    name: "any?".to_string(),
                    args: full,
                })
            }
            "every" => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(target);
                full.extend(args);
                Ok(ExprSpec::Call {
                    name: "all?".to_string(),
                    args: full,
                })
            }
            "toLowerCase" => Ok(ExprSpec::Call {
                name: "lower".to_string(),
                args: vec![target],
            }),
            "toUpperCase" => Ok(ExprSpec::Call {
                name: "upper".to_string(),
                args: vec![target],
            }),
            "includes" => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(target);
                full.extend(args);
                Ok(ExprSpec::Call {
                    name: "contains?".to_string(),
                    args: full,
                })
            }
            "startsWith" => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(target);
                full.extend(args);
                Ok(ExprSpec::Call {
                    name: "starts-with?".to_string(),
                    args: full,
                })
            }
            "endsWith" => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(target);
                full.extend(args);
                Ok(ExprSpec::Call {
                    name: "ends-with?".to_string(),
                    args: full,
                })
            }
            other => {
                let mut full = Vec::with_capacity(args.len() + 1);
                full.push(target);
                full.extend(args);
                Ok(ExprSpec::Call {
                    name: call_name_to_kebab(other),
                    args: full,
                })
            }
        }
    }

    fn try_parse_arrow_fn(&mut self) -> Option<Result<ExprSpec, String>> {
        let saved = self.pos;
        // Single bare identifier: x => ...
        if let Tok::Ident(name) = self.cur().clone()
            && matches!(self.peek(1), Tok::Arrow)
        {
            self.bump();
            self.bump();
            let body = match self.parse_arrow_body() {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            return Some(Ok(ExprSpec::Lambda {
                params: vec![ParamSpec {
                    name: ident_to_kebab(&name),
                    ty: None,
                }],
                body: Box::new(body),
            }));
        }
        // Parenthesized params: (a, b: int) => ...
        if !matches!(self.cur(), Tok::LParen) {
            return None;
        }
        self.bump();
        let mut params = Vec::new();
        while !matches!(self.cur(), Tok::RParen | Tok::Eof) {
            let Tok::Ident(name) = self.cur().clone() else {
                self.pos = saved;
                return None;
            };
            self.bump();
            let ty = if self.eat_tok(&Tok::Colon) {
                match self.parse_type() {
                    Ok(t) => Some(t),
                    Err(_) => {
                        self.pos = saved;
                        return None;
                    }
                }
            } else {
                None
            };
            params.push(ParamSpec {
                name: ident_to_kebab(&name),
                ty,
            });
            if !self.eat_tok(&Tok::Comma) {
                break;
            }
        }
        if !self.eat_tok(&Tok::RParen) || !self.eat_tok(&Tok::Arrow) {
            self.pos = saved;
            return None;
        }
        let body = match self.parse_arrow_body() {
            Ok(b) => b,
            Err(e) => return Some(Err(e)),
        };
        Some(Ok(ExprSpec::Lambda {
            params,
            body: Box::new(body),
        }))
    }

    fn parse_arrow_body(&mut self) -> Result<ExprSpec, String> {
        if matches!(self.cur(), Tok::LBrace) {
            self.parse_expr_block()
        } else {
            self.parse_expr()
        }
    }

    fn parse_primary(&mut self) -> Result<ExprSpec, String> {
        if let Some(res) = self.try_parse_arrow_fn() {
            return res;
        }
        match self.cur().clone() {
            Tok::Int(v) => {
                self.bump();
                Ok(ExprSpec::Int(v))
            }
            Tok::Float(v) => {
                self.bump();
                Ok(ExprSpec::Float(v))
            }
            Tok::Str(s) | Tok::TemplateNoSub(s) => {
                self.bump();
                Ok(ExprSpec::Str(s))
            }
            Tok::TemplateHead(head) => {
                self.bump();
                let mut args = Vec::new();
                if !head.is_empty() {
                    args.push(ExprSpec::Str(head));
                }
                loop {
                    args.push(self.parse_expr()?);
                    match self.bump() {
                        Tok::TemplateMiddle(mid) => {
                            if !mid.is_empty() {
                                args.push(ExprSpec::Str(mid));
                            }
                        }
                        Tok::TemplateTail(tail) => {
                            if !tail.is_empty() {
                                args.push(ExprSpec::Str(tail));
                            }
                            break;
                        }
                        other => {
                            return Err(format!(
                                "line {}: expected template continuation, got {other:?}",
                                self.cur_line()
                            ));
                        }
                    }
                }
                if args.is_empty() {
                    Ok(ExprSpec::Str(String::new()))
                } else {
                    Ok(ExprSpec::StrConcat { args })
                }
            }
            Tok::LParen => {
                self.bump();
                let inner = self.parse_expr()?;
                self.expect_tok(&Tok::RParen, "')'")?;
                Ok(inner)
            }
            Tok::LBracket => {
                self.bump();
                let items = self.parse_arg_list(&Tok::RBracket)?;
                Ok(ExprSpec::List {
                    items,
                    elem_type: None,
                })
            }
            Tok::LBrace => {
                if matches!(self.peek(1), Tok::DotDotDot) {
                    self.parse_record_update()
                } else {
                    self.parse_expr_block()
                }
            }
            Tok::Ident(ident) => match ident.as_str() {
                "true" => {
                    self.bump();
                    Ok(ExprSpec::Bool(true))
                }
                "false" => {
                    self.bump();
                    Ok(ExprSpec::Bool(false))
                }
                "match" => self.parse_match_expr(),
                "new" => {
                    self.bump();
                    let type_name = self.expect_ident("record type name")?;
                    self.expect_tok(&Tok::LParen, "'('")?;
                    let fields = self.parse_field_object()?;
                    self.expect_tok(&Tok::RParen, "')'")?;
                    Ok(ExprSpec::Record { type_name, fields })
                }
                "Some" if matches!(self.peek(1), Tok::LParen) => {
                    self.bump();
                    self.bump();
                    let val = self.parse_expr()?;
                    self.expect_tok(&Tok::RParen, "')'")?;
                    Ok(ExprSpec::Some(Box::new(val)))
                }
                "Ok" if matches!(self.peek(1), Tok::LParen) => {
                    self.bump();
                    self.bump();
                    let val = self.parse_expr()?;
                    self.expect_tok(&Tok::RParen, "')'")?;
                    Ok(ExprSpec::Ok(Box::new(val)))
                }
                "Err" if matches!(self.peek(1), Tok::LParen) => {
                    self.bump();
                    self.bump();
                    let val = self.parse_expr()?;
                    self.expect_tok(&Tok::RParen, "')'")?;
                    Ok(ExprSpec::Err(Box::new(val)))
                }
                "None" => {
                    self.bump();
                    let ty = if self.eat_tok(&Tok::Lt) {
                        let t = self.parse_type()?;
                        self.expect_tok(&Tok::Gt, "'>'")?;
                        if self.eat_tok(&Tok::LParen) {
                            self.expect_tok(&Tok::RParen, "')'")?;
                        }
                        Some(t)
                    } else if self.eat_tok(&Tok::LParen) {
                        self.expect_tok(&Tok::RParen, "')'")?;
                        None
                    } else {
                        None
                    };
                    Ok(ExprSpec::None { ty })
                }
                "emptyList" => {
                    self.bump();
                    let elem_type = if self.eat_tok(&Tok::Lt) {
                        let t = self.parse_type()?;
                        self.expect_tok(&Tok::Gt, "'>'")?;
                        Some(t)
                    } else {
                        None
                    };
                    self.expect_tok(&Tok::LParen, "'('")?;
                    self.expect_tok(&Tok::RParen, "')'")?;
                    Ok(ExprSpec::List {
                        items: Vec::new(),
                        elem_type,
                    })
                }
                "str" if matches!(self.peek(1), Tok::LParen) => {
                    self.bump();
                    self.bump();
                    let args = self.parse_arg_list(&Tok::RParen)?;
                    Ok(ExprSpec::StrConcat { args })
                }
                _ => {
                    self.bump();
                    // EnumName.Variant or EnumName.Variant(payload)
                    if self.enum_names.contains(&ident) && self.eat_tok(&Tok::Dot) {
                        let variant = self.expect_ident("enum variant name")?;
                        let payload = if self.eat_tok(&Tok::LParen) {
                            let p = self.parse_expr()?;
                            self.expect_tok(&Tok::RParen, "')'")?;
                            Some(Box::new(p))
                        } else {
                            None
                        };
                        return Ok(ExprSpec::EnumVariant {
                            enum_name: ident,
                            variant,
                            payload,
                        });
                    }
                    // Record construction: LineItem({ id: 1, ... })
                    if is_pascal(&ident) && matches!(self.cur(), Tok::LParen) {
                        self.bump();
                        let fields = self.parse_field_object()?;
                        self.expect_tok(&Tok::RParen, "')'")?;
                        return Ok(ExprSpec::Record {
                            type_name: ident,
                            fields,
                        });
                    }
                    // Function call: fnName(args...)
                    if self.eat_tok(&Tok::LParen) {
                        let args = self.parse_arg_list(&Tok::RParen)?;
                        return Ok(ExprSpec::Call {
                            name: call_name_to_kebab(&ident),
                            args,
                        });
                    }
                    Ok(ExprSpec::Var(ident_to_kebab(&ident)))
                }
            },
            other => Err(format!(
                "line {}: expected expression, got {other:?}",
                self.cur_line()
            )),
        }
    }

    fn parse_arg_list(&mut self, close: &Tok) -> Result<Vec<ExprSpec>, String> {
        let mut args = Vec::new();
        while self.cur() != close && !matches!(self.cur(), Tok::Eof) {
            args.push(self.parse_expr()?);
            if !self.eat_tok(&Tok::Comma) {
                break;
            }
        }
        self.expect_tok(close, "closing delimiter")?;
        Ok(args)
    }

    fn parse_field_object(&mut self) -> Result<BTreeMap<String, ExprSpec>, String> {
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let mut fields = BTreeMap::new();
        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            let key = match self.cur().clone() {
                Tok::Ident(s) => {
                    self.bump();
                    ident_to_kebab(&s)
                }
                Tok::Str(s) => {
                    self.bump();
                    ident_to_kebab(&s)
                }
                other => {
                    return Err(format!(
                        "line {}: expected field name, got {other:?}",
                        self.cur_line()
                    ));
                }
            };
            self.expect_tok(&Tok::Colon, "':'")?;
            let val = self.parse_expr()?;
            fields.insert(key, val);
            if !self.eat_tok(&Tok::Comma) && !self.eat_tok(&Tok::Semi) {
                break;
            }
        }
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(fields)
    }

    fn parse_record_update(&mut self) -> Result<ExprSpec, String> {
        self.expect_tok(&Tok::LBrace, "'{'")?;
        self.expect_tok(&Tok::DotDotDot, "'...'")?;
        let base = self.parse_expr()?;
        self.eat_tok(&Tok::Comma);
        let mut updates = BTreeMap::new();
        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            let key = ident_to_kebab(&self.expect_ident("update field name")?);
            self.expect_tok(&Tok::Colon, "':'")?;
            let val = self.parse_expr()?;
            updates.insert(key, val);
            if !self.eat_tok(&Tok::Comma) && !self.eat_tok(&Tok::Semi) {
                break;
            }
        }
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(ExprSpec::RecordUpdate {
            base: Box::new(base),
            updates,
        })
    }

    fn parse_pattern(&mut self) -> Result<PatternSpec, String> {
        match self.cur().clone() {
            Tok::Int(v) => {
                self.bump();
                Ok(PatternSpec::Int(v))
            }
            Tok::Minus => {
                self.bump();
                match self.bump() {
                    Tok::Int(v) => Ok(PatternSpec::Int(-v)),
                    other => Err(format!(
                        "line {}: expected integer after '-' in pattern, got {other:?}",
                        self.cur_line()
                    )),
                }
            }
            Tok::Str(s) | Tok::TemplateNoSub(s) => {
                self.bump();
                Ok(PatternSpec::Str(s))
            }
            Tok::Ident(ident) => match ident.as_str() {
                "_" => {
                    self.bump();
                    Ok(PatternSpec::Wildcard)
                }
                "true" => {
                    self.bump();
                    Ok(PatternSpec::Bool(true))
                }
                "false" => {
                    self.bump();
                    Ok(PatternSpec::Bool(false))
                }
                "None" => {
                    self.bump();
                    Ok(PatternSpec::None)
                }
                "Some" => {
                    self.bump();
                    let binding = self.parse_payload_pattern()?;
                    Ok(PatternSpec::Some { binding })
                }
                "Ok" => {
                    self.bump();
                    let binding = self.parse_payload_pattern()?;
                    Ok(PatternSpec::Ok { binding })
                }
                "Err" => {
                    self.bump();
                    let binding = self.parse_payload_pattern()?;
                    Ok(PatternSpec::Err { binding })
                }
                _ => {
                    self.bump();
                    if self.eat_tok(&Tok::Dot) {
                        let variant = self.expect_ident("enum variant name")?;
                        let payload = if matches!(self.cur(), Tok::LParen) {
                            Some(self.parse_payload_pattern()?)
                        } else {
                            None
                        };
                        Ok(PatternSpec::EnumVariant {
                            enum_name: ident,
                            variant,
                            payload,
                        })
                    } else {
                        Ok(PatternSpec::Binding(ident_to_kebab(&ident)))
                    }
                }
            },
            other => Err(format!(
                "line {}: expected match pattern, got {other:?}",
                self.cur_line()
            )),
        }
    }

    fn parse_payload_pattern(&mut self) -> Result<PayloadPatternSpec, String> {
        self.expect_tok(&Tok::LParen, "'('")?;
        let name = self.expect_ident("pattern binding or '_'")?;
        self.expect_tok(&Tok::RParen, "')'")?;
        if name == "_" {
            Ok(PayloadPatternSpec::Wildcard)
        } else {
            Ok(PayloadPatternSpec::Binding(ident_to_kebab(&name)))
        }
    }

    fn parse_match_expr(&mut self) -> Result<ExprSpec, String> {
        self.expect_kw("match")?;
        let scrutinee = if self.eat_tok(&Tok::LParen) {
            let s = self.parse_expr()?;
            self.expect_tok(&Tok::RParen, "')'")?;
            s
        } else {
            self.parse_expr()?
        };
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let mut arms = Vec::new();
        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            self.eat_kw("case");
            let pattern = self.parse_pattern()?;
            if !self.eat_tok(&Tok::Arrow) {
                self.expect_tok(&Tok::Colon, "'=>' or ':'")?;
            }
            let body = if matches!(self.cur(), Tok::LBrace) {
                if matches!(self.peek(1), Tok::DotDotDot) {
                    self.parse_record_update()?
                } else {
                    self.parse_expr_block()?
                }
            } else {
                self.parse_expr()?
            };
            arms.push(ExprMatchArmSpec { pattern, body });
            self.eat_opt_sep();
        }
        self.expect_tok(&Tok::RBrace, "'}'")?;
        if arms.is_empty() {
            return Err("match expression requires at least one case arm".to_string());
        }
        Ok(ExprSpec::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        })
    }

    fn parse_expr_block(&mut self) -> Result<ExprSpec, String> {
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let expr = self.parse_expr_block_items()?;
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(expr)
    }

    fn parse_expr_block_items(&mut self) -> Result<ExprSpec, String> {
        if matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            return Err(format!("line {}: empty expression block", self.cur_line()));
        }
        // Group consecutive const/let bindings
        if self.is_kw("const") || self.is_kw("let") {
            let mut bindings = Vec::new();
            while self.eat_kw("const") || self.eat_kw("let") {
                let name = ident_to_kebab(&self.expect_ident("binding name")?);
                if self.eat_tok(&Tok::Colon) {
                    let _ = self.parse_type()?;
                }
                self.expect_tok(&Tok::Eq, "'='")?;
                let value = self.parse_expr()?;
                self.eat_opt_sep();
                bindings.push(BindingSpec { name, value });
            }
            let body = self.parse_expr_block_items()?;
            return Ok(ExprSpec::Let {
                bindings,
                body: Box::new(body),
            });
        }
        if self.eat_kw("return") {
            let expr = self.parse_expr()?;
            self.eat_opt_sep();
            return Ok(expr);
        }
        if self.eat_kw("if") {
            let cond = if self.eat_tok(&Tok::LParen) {
                let c = self.parse_expr()?;
                self.expect_tok(&Tok::RParen, "')'")?;
                c
            } else {
                self.parse_expr()?
            };
            let then_expr = self.parse_expr_block()?;
            let else_expr = if self.eat_kw("else") {
                if self.is_kw("if") {
                    self.parse_expr_if_chain()?
                } else {
                    self.parse_expr_block()?
                }
            } else {
                self.parse_expr_block_items()?
            };
            self.eat_opt_sep();
            return Ok(ExprSpec::If {
                cond: Box::new(cond),
                then_expr: Box::new(then_expr),
                else_expr: Box::new(else_expr),
            });
        }
        let expr = self.parse_expr()?;
        self.eat_opt_sep();
        Ok(expr)
    }

    fn parse_expr_if_chain(&mut self) -> Result<ExprSpec, String> {
        self.expect_kw("if")?;
        let cond = if self.eat_tok(&Tok::LParen) {
            let c = self.parse_expr()?;
            self.expect_tok(&Tok::RParen, "')'")?;
            c
        } else {
            self.parse_expr()?
        };
        let then_expr = self.parse_expr_block()?;
        self.expect_kw("else")?;
        let else_expr = if self.is_kw("if") {
            self.parse_expr_if_chain()?
        } else {
            self.parse_expr_block()?
        };
        Ok(ExprSpec::If {
            cond: Box::new(cond),
            then_expr: Box::new(then_expr),
            else_expr: Box::new(else_expr),
        })
    }

    // -----------------------------------------------------------------------
    // Action statements
    // -----------------------------------------------------------------------

    fn parse_stmt_block(&mut self) -> Result<StmtSpec, String> {
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let stmt = self.parse_stmt_seq()?;
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(stmt)
    }

    fn wrap_stmts(mut stmts: Vec<StmtSpec>) -> StmtSpec {
        match stmts.len() {
            0 => StmtSpec::Do {
                statements: Vec::new(),
            },
            1 => stmts.pop().unwrap(),
            _ => StmtSpec::Do { statements: stmts },
        }
    }

    fn parse_stmt_seq(&mut self) -> Result<StmtSpec, String> {
        let mut stmts = Vec::new();
        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            if self.is_kw("const") || self.is_kw("let") {
                let mut bindings = Vec::new();
                while self.eat_kw("const") || self.eat_kw("let") {
                    let name = ident_to_kebab(&self.expect_ident("binding name")?);
                    if self.eat_tok(&Tok::Colon) {
                        let _ = self.parse_type()?;
                    }
                    self.expect_tok(&Tok::Eq, "'='")?;
                    let value = self.parse_expr()?;
                    self.eat_opt_sep();
                    bindings.push(BindingSpec { name, value });
                }
                let body = self.parse_stmt_seq()?;
                stmts.push(StmtSpec::Let {
                    bindings,
                    body: Box::new(body),
                });
                break;
            }
            stmts.push(self.parse_single_stmt()?);
            self.eat_opt_sep();
        }
        Ok(Self::wrap_stmts(stmts))
    }

    fn parse_single_stmt(&mut self) -> Result<StmtSpec, String> {
        if self.eat_kw("if") {
            let cond = if self.eat_tok(&Tok::LParen) {
                let c = self.parse_expr()?;
                self.expect_tok(&Tok::RParen, "')'")?;
                c
            } else {
                self.parse_expr()?
            };
            let then_branch = if matches!(self.cur(), Tok::LBrace) {
                self.parse_stmt_block()?
            } else {
                self.parse_single_stmt()?
            };
            let else_branch = if self.eat_kw("else") {
                if self.is_kw("if") {
                    Some(Box::new(self.parse_single_stmt()?))
                } else if matches!(self.cur(), Tok::LBrace) {
                    Some(Box::new(self.parse_stmt_block()?))
                } else {
                    Some(Box::new(self.parse_single_stmt()?))
                }
            } else {
                None
            };
            return Ok(StmtSpec::If {
                cond,
                then_branch: Box::new(then_branch),
                else_branch,
            });
        }
        if self.is_kw("match") {
            self.bump();
            let scrutinee = if self.eat_tok(&Tok::LParen) {
                let s = self.parse_expr()?;
                self.expect_tok(&Tok::RParen, "')'")?;
                s
            } else {
                self.parse_expr()?
            };
            self.expect_tok(&Tok::LBrace, "'{'")?;
            let mut arms = Vec::new();
            while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
                self.eat_kw("case");
                let pattern = self.parse_pattern()?;
                if !self.eat_tok(&Tok::Arrow) {
                    self.expect_tok(&Tok::Colon, "'=>' or ':'")?;
                }
                let body = if matches!(self.cur(), Tok::LBrace) {
                    self.parse_stmt_block()?
                } else {
                    self.parse_single_stmt()?
                };
                arms.push(StmtMatchArmSpec { pattern, body });
                self.eat_opt_sep();
            }
            self.expect_tok(&Tok::RBrace, "'}'")?;
            return Ok(StmtSpec::Match { scrutinee, arms });
        }
        if self.eat_kw("await") {
            let expr = self.parse_expr()?;
            self.eat_opt_sep();
            return Ok(StmtSpec::Await { expr });
        }
        if self.is_kw("animate") && matches!(self.peek(1), Tok::LParen) {
            self.bump();
            self.bump();
            let node_id = self.expect_str("node id string")?;
            self.expect_tok(&Tok::RParen, "')'")?;
            self.eat_opt_sep();
            return Ok(StmtSpec::Animate { node_id });
        }
        // State assignment: name = expr; | name += expr; | name -= expr;
        if let Tok::Ident(target_raw) = self.cur().clone() {
            match self.peek(1) {
                Tok::Eq => {
                    self.bump();
                    self.bump();
                    let value = self.parse_expr()?;
                    self.eat_opt_sep();
                    return Ok(StmtSpec::Set {
                        target: ident_to_kebab(&target_raw),
                        value,
                    });
                }
                Tok::PlusEq => {
                    self.bump();
                    self.bump();
                    let target = ident_to_kebab(&target_raw);
                    let rhs = self.parse_expr()?;
                    self.eat_opt_sep();
                    return Ok(StmtSpec::Set {
                        value: ExprSpec::Binary {
                            op: "+".to_string(),
                            left: Box::new(ExprSpec::Var(target.clone())),
                            right: Box::new(rhs),
                        },
                        target,
                    });
                }
                Tok::MinusEq => {
                    self.bump();
                    self.bump();
                    let target = ident_to_kebab(&target_raw);
                    let rhs = self.parse_expr()?;
                    self.eat_opt_sep();
                    return Ok(StmtSpec::Set {
                        value: ExprSpec::Binary {
                            op: "-".to_string(),
                            left: Box::new(ExprSpec::Var(target.clone())),
                            right: Box::new(rhs),
                        },
                        target,
                    });
                }
                _ => {}
            }
        }
        let expr = self.parse_expr()?;
        self.eat_opt_sep();
        Ok(StmtSpec::Expr(expr))
    }

    // -----------------------------------------------------------------------
    // TSX View tree
    // -----------------------------------------------------------------------

    fn parse_token_or_string_ref(raw: &str) -> Option<PropValueSpec> {
        let kw = raw.strip_prefix(':')?;
        if let Some((cat, name)) = kw.split_once('/') {
            let name_kebab = ident_to_kebab(name);
            match cat {
                "color" => {
                    return Some(PropValueSpec::TokenRef {
                        category: TokenCategory::Color,
                        name: name_kebab,
                    });
                }
                "space" => {
                    return Some(PropValueSpec::TokenRef {
                        category: TokenCategory::Space,
                        name: name_kebab,
                    });
                }
                "radius" => {
                    return Some(PropValueSpec::TokenRef {
                        category: TokenCategory::Radius,
                        name: name_kebab,
                    });
                }
                "icon" => return Some(PropValueSpec::IconRef(name_kebab)),
                "style" => return Some(PropValueSpec::StyleRef(name_kebab)),
                _ => {}
            }
        }
        Some(PropValueSpec::Literal(LiteralValue::Keyword(
            kw.to_string(),
        )))
    }

    fn expr_to_prop_value(prop_kebab: &str, expr: ExprSpec) -> PropValueSpec {
        match expr {
            ExprSpec::Field {
                ref target,
                ref field,
            } => {
                if let ExprSpec::Var(cat) = target.as_ref() {
                    match cat.as_str() {
                        "color" => {
                            return PropValueSpec::TokenRef {
                                category: TokenCategory::Color,
                                name: field.clone(),
                            };
                        }
                        "space" => {
                            return PropValueSpec::TokenRef {
                                category: TokenCategory::Space,
                                name: field.clone(),
                            };
                        }
                        "radius" => {
                            return PropValueSpec::TokenRef {
                                category: TokenCategory::Radius,
                                name: field.clone(),
                            };
                        }
                        "icon" => return PropValueSpec::IconRef(field.clone()),
                        "style" => return PropValueSpec::StyleRef(field.clone()),
                        _ => {}
                    }
                }
                PropValueSpec::Expr(expr)
            }
            ExprSpec::Int(i) => PropValueSpec::Literal(LiteralValue::Int(i)),
            ExprSpec::Float(f) => PropValueSpec::Literal(LiteralValue::Float(f)),
            ExprSpec::Bool(b) => PropValueSpec::Literal(LiteralValue::Bool(b)),
            ExprSpec::Str(s) => {
                if let Some(tok) = Self::parse_token_or_string_ref(&s) {
                    tok
                } else if is_keyword_prop(prop_kebab) {
                    PropValueSpec::Literal(LiteralValue::Keyword(s))
                } else if is_layout_percent_prop(prop_kebab)
                    && let Some(num) = s.strip_suffix('%')
                    && let Ok(v) = num.trim().parse::<f64>()
                    && v.is_finite()
                {
                    PropValueSpec::Literal(LiteralValue::Percent(v))
                } else {
                    PropValueSpec::Literal(LiteralValue::Str(s))
                }
            }
            ExprSpec::Call { name, args }
                if matches!(name.as_str(), "linear-gradient" | "radial-gradient") =>
            {
                let parse_stops = |expr: &ExprSpec| -> Option<Vec<GradientStopSpec>> {
                    let ExprSpec::List { items, .. } = expr else {
                        return None;
                    };
                    let mut out = Vec::with_capacity(items.len());
                    for item in items {
                        let (color_expr, pos) = match item {
                            ExprSpec::List { items: pair, .. } if pair.len() == 2 => {
                                let p = match &pair[1] {
                                    ExprSpec::Float(f) => Some(*f),
                                    ExprSpec::Int(i) => Some(*i as f64),
                                    _ => return None,
                                };
                                (&pair[0], p)
                            }
                            other => (other, None),
                        };
                        let color = match color_expr {
                            ExprSpec::Str(s) => {
                                if let Some(rest) = s.strip_prefix(":color/") {
                                    refinel_core::ast::GradientColor::Token {
                                        name: rest.to_string(),
                                        raw: s.clone(),
                                    }
                                } else {
                                    refinel_core::ast::GradientColor::Hex(s.clone())
                                }
                            }
                            ExprSpec::Field { target, field }
                                if matches!(target.as_ref(), ExprSpec::Var(v) if v == "color") =>
                            {
                                refinel_core::ast::GradientColor::Token {
                                    name: field.clone(),
                                    raw: format!(":color/{field}"),
                                }
                            }
                            _ => return None,
                        };
                        out.push(GradientStopSpec {
                            color,
                            position: pos,
                        });
                    }
                    Some(out)
                };
                if name == "radial-gradient"
                    && args.len() == 1
                    && let Some(stops) = parse_stops(&args[0])
                {
                    return PropValueSpec::RadialGradient { stops };
                }
                if name == "linear-gradient"
                    && args.len() == 2
                    && let Some(angle) = match &args[0] {
                        ExprSpec::Float(f) => Some(*f),
                        ExprSpec::Int(i) => Some(*i as f64),
                        _ => None,
                    }
                    && let Some(stops) = parse_stops(&args[1])
                {
                    return PropValueSpec::LinearGradient { angle, stops };
                }
                PropValueSpec::Expr(ExprSpec::Call { name, args })
            }
            other => PropValueSpec::Expr(other),
        }
    }

    fn parse_prop_object(&mut self) -> Result<BTreeMap<String, PropValueSpec>, String> {
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let mut props = BTreeMap::new();
        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            let key_raw = match self.cur().clone() {
                Tok::Ident(s) | Tok::Str(s) => {
                    self.bump();
                    s
                }
                other => {
                    return Err(format!(
                        "line {}: expected prop key, got {other:?}",
                        self.cur_line()
                    ));
                }
            };
            let key = ident_to_kebab(&key_raw);
            self.expect_tok(&Tok::Colon, "':'")?;
            let val = if key == "on-tap" || key == "on-submit" {
                self.parse_action_call_expr()?
            } else if key == "bind" {
                let s = match self.cur().clone() {
                    Tok::Ident(n) | Tok::Str(n) => {
                        self.bump();
                        ident_to_kebab(&n)
                    }
                    other => {
                        return Err(format!(
                            "line {}: expected state name for bind, got {other:?}",
                            self.cur_line()
                        ));
                    }
                };
                PropValueSpec::StateBind(s)
            } else {
                let expr = self.parse_expr()?;
                Self::expr_to_prop_value(&key, expr)
            };
            props.insert(key, val);
            if !self.eat_tok(&Tok::Comma) && !self.eat_tok(&Tok::Semi) {
                break;
            }
        }
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(props)
    }

    fn parse_action_call_expr(&mut self) -> Result<PropValueSpec, String> {
        let expr = self.parse_expr()?;
        match expr {
            ExprSpec::Var(name) => Ok(PropValueSpec::ActionCall {
                name,
                args: Vec::new(),
            }),
            ExprSpec::Call { name, args } => Ok(PropValueSpec::ActionCall { name, args }),
            ExprSpec::Lambda { params, body } if params.is_empty() => match *body {
                ExprSpec::Call { name, args } => Ok(PropValueSpec::ActionCall { name, args }),
                ExprSpec::Var(name) => Ok(PropValueSpec::ActionCall {
                    name,
                    args: Vec::new(),
                }),
                other => Err(format!(
                    "line {}: action handler arrow body must be an action call, got {other:?}",
                    self.cur_line()
                )),
            },
            other => Err(format!(
                "line {}: action handler must be an action name or () => action(...), got {other:?}",
                self.cur_line()
            )),
        }
    }

    fn parse_states_attr(&mut self) -> Result<Vec<NodeStateSpec>, String> {
        self.expect_tok(&Tok::LBrace, "'{'")?;
        let mut states = Vec::new();
        while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
            let st_name = match self.cur().clone() {
                Tok::Ident(s) | Tok::Str(s) => {
                    self.bump();
                    ident_to_kebab(&s)
                }
                other => {
                    return Err(format!(
                        "line {}: expected state override name, got {other:?}",
                        self.cur_line()
                    ));
                }
            };
            self.expect_tok(&Tok::Colon, "':'")?;
            self.expect_tok(&Tok::LBrace, "'{'")?;
            let mut when = None;
            let mut props = BTreeMap::new();
            while !matches!(self.cur(), Tok::RBrace | Tok::Eof) {
                let k_raw = match self.cur().clone() {
                    Tok::Ident(s) | Tok::Str(s) => {
                        self.bump();
                        s
                    }
                    other => {
                        return Err(format!(
                            "line {}: expected state override key, got {other:?}",
                            self.cur_line()
                        ));
                    }
                };
                let k = ident_to_kebab(&k_raw);
                self.expect_tok(&Tok::Colon, "':'")?;
                if k == "when" {
                    when = Some(self.parse_expr()?);
                } else if k == "props" {
                    let inner = self.parse_prop_object()?;
                    props.extend(inner);
                } else {
                    let e = self.parse_expr()?;
                    props.insert(k.clone(), Self::expr_to_prop_value(&k, e));
                }
                if !self.eat_tok(&Tok::Comma) && !self.eat_tok(&Tok::Semi) {
                    break;
                }
            }
            self.expect_tok(&Tok::RBrace, "'}'")?;
            let when = when
                .ok_or_else(|| format!("state override '{st_name}' requires a 'when' condition"))?;
            states.push(NodeStateSpec {
                name: st_name,
                when,
                props,
            });
            if !self.eat_tok(&Tok::Comma) && !self.eat_tok(&Tok::Semi) {
                break;
            }
        }
        self.expect_tok(&Tok::RBrace, "'}'")?;
        Ok(states)
    }

    fn parse_jsx_node(&mut self) -> Result<NodeSpec, String> {
        self.expect_tok(&Tok::Lt, "'<'")?;
        let raw_tag = self.expect_ident("JSX tag name")?;
        let kind = ident_to_kebab(&raw_tag);

        let mut id = None;
        let mut props = BTreeMap::new();
        let mut states = Vec::new();
        let mut condition = None;
        let mut for_items = None;
        let mut for_item = None;
        let mut for_key = None;

        while !matches!(self.cur(), Tok::SelfClose | Tok::Gt | Tok::Eof) {
            let attr_raw = self.expect_ident("attribute name")?;
            let attr = ident_to_kebab(&attr_raw);
            self.expect_tok(&Tok::Eq, "'='")?;

            match attr.as_str() {
                "id" => {
                    if self.eat_tok(&Tok::LBrace) {
                        id = Some(self.expect_str("id string")?);
                        self.expect_tok(&Tok::RBrace, "'}'")?;
                    } else {
                        id = Some(self.expect_str("id string")?);
                    }
                }
                "states" => {
                    self.expect_tok(&Tok::LBrace, "'{'")?;
                    states = self.parse_states_attr()?;
                    self.expect_tok(&Tok::RBrace, "'}'")?;
                }
                "when" | "condition" if kind == "if" => {
                    self.expect_tok(&Tok::LBrace, "'{'")?;
                    condition = Some(self.parse_expr()?);
                    self.expect_tok(&Tok::RBrace, "'}'")?;
                }
                "each" | "items" if kind == "for" => {
                    self.expect_tok(&Tok::LBrace, "'{'")?;
                    for_items = Some(self.parse_expr()?);
                    self.expect_tok(&Tok::RBrace, "'}'")?;
                }
                "as" if kind == "for" => {
                    if self.eat_tok(&Tok::LBrace) {
                        let name = match self.cur().clone() {
                            Tok::Ident(n) | Tok::Str(n) => {
                                self.bump();
                                ident_to_kebab(&n)
                            }
                            other => {
                                return Err(format!(
                                    "line {}: expected loop variable name, got {other:?}",
                                    self.cur_line()
                                ));
                            }
                        };
                        self.expect_tok(&Tok::RBrace, "'}'")?;
                        for_item = Some(name);
                    } else {
                        for_item = Some(ident_to_kebab(&self.expect_str("loop variable name")?));
                    }
                }
                "key" if kind == "for" => {
                    self.expect_tok(&Tok::LBrace, "'{'")?;
                    for_key = Some(self.parse_expr()?);
                    self.expect_tok(&Tok::RBrace, "'}'")?;
                }
                "bind" => {
                    let state_name = if self.eat_tok(&Tok::LBrace) {
                        let s = match self.cur().clone() {
                            Tok::Ident(n) | Tok::Str(n) => {
                                self.bump();
                                ident_to_kebab(&n)
                            }
                            other => {
                                return Err(format!(
                                    "line {}: expected state name for bind, got {other:?}",
                                    self.cur_line()
                                ));
                            }
                        };
                        self.expect_tok(&Tok::RBrace, "'}'")?;
                        s
                    } else {
                        ident_to_kebab(&self.expect_str("state name for bind")?)
                    };
                    props.insert("bind".to_string(), PropValueSpec::StateBind(state_name));
                }
                "on-tap" | "on-submit" => {
                    self.expect_tok(&Tok::LBrace, "'{'")?;
                    let call = self.parse_action_call_expr()?;
                    self.expect_tok(&Tok::RBrace, "'}'")?;
                    props.insert(attr, call);
                }
                _ => {
                    let val = if self.eat_tok(&Tok::LBrace) {
                        let expr = self.parse_expr()?;
                        self.expect_tok(&Tok::RBrace, "'}'")?;
                        Self::expr_to_prop_value(&attr, expr)
                    } else {
                        let s = self.expect_str("attribute string value")?;
                        if let Some(tok) = Self::parse_token_or_string_ref(&s) {
                            tok
                        } else if is_keyword_prop(&attr) {
                            PropValueSpec::Literal(LiteralValue::Keyword(s))
                        } else if is_layout_percent_prop(&attr)
                            && let Some(num) = s.strip_suffix('%')
                            && let Ok(v) = num.trim().parse::<f64>()
                            && v.is_finite()
                        {
                            PropValueSpec::Literal(LiteralValue::Percent(v))
                        } else {
                            PropValueSpec::Literal(LiteralValue::Str(s))
                        }
                    };
                    props.insert(attr, val);
                }
            }
        }

        let mut children = Vec::new();
        if self.eat_tok(&Tok::SelfClose) {
            // Self-closing tag
        } else {
            self.expect_tok(&Tok::Gt, "'>' or '/>'")?;
            while !matches!(self.cur(), Tok::TagClose | Tok::Eof) {
                if self.eat_tok(&Tok::LBrace) {
                    if self.eat_tok(&Tok::RBrace) {
                        // Empty expression / JSX comment {/* ... */}
                        continue;
                    }
                    // Render-prop style inside <for>: {(item) => <Node />} or {item => <Node />}
                    if kind == "for" && self.try_skip_render_prop_header(&mut for_item) {
                        let opt_paren = self.eat_tok(&Tok::LParen);
                        children.push(self.parse_jsx_node()?);
                        if opt_paren {
                            self.expect_tok(&Tok::RParen, "')'")?;
                        }
                        self.expect_tok(&Tok::RBrace, "'}'")?;
                        continue;
                    }
                    let opt_paren = self.eat_tok(&Tok::LParen);
                    children.push(self.parse_jsx_node()?);
                    if opt_paren {
                        self.expect_tok(&Tok::RParen, "')'")?;
                    }
                    self.expect_tok(&Tok::RBrace, "'}'")?;
                } else {
                    children.push(self.parse_jsx_node()?);
                }
            }
            self.expect_tok(&Tok::TagClose, &format!("'</{raw_tag}>'"))?;
            let close_raw = self.expect_ident("closing tag name")?;
            let close_kebab = ident_to_kebab(&close_raw);
            if close_kebab != kind {
                return Err(format!(
                    "line {}: mismatched closing tag '</{close_raw}>', expected '</{raw_tag}>'",
                    self.cur_line()
                ));
            }
            self.expect_tok(&Tok::Gt, "'>'")?;
        }

        let for_loop = if kind == "for" {
            let items = for_items.ok_or_else(|| {
                format!("line {}: <for> requires 'each={{...}}'", self.cur_line())
            })?;
            let item = for_item
                .ok_or_else(|| format!("line {}: <for> requires 'as=\"...\"'", self.cur_line()))?;
            Some(ForSpec {
                item,
                items,
                key: for_key,
            })
        } else {
            None
        };

        Ok(NodeSpec {
            id,
            kind,
            props,
            states,
            condition,
            for_loop,
            children,
        })
    }

    fn try_skip_render_prop_header(&mut self, for_item: &mut Option<String>) -> bool {
        let saved = self.pos;
        if let Tok::Ident(name) = self.cur().clone()
            && matches!(self.peek(1), Tok::Arrow)
        {
            self.bump();
            self.bump();
            if for_item.is_none() {
                *for_item = Some(ident_to_kebab(&name));
            }
            return true;
        }
        if self.eat_tok(&Tok::LParen)
            && let Tok::Ident(name) = self.cur().clone()
        {
            self.bump();
            if self.eat_tok(&Tok::Colon) {
                let _ = self.parse_type();
            }
            if self.eat_tok(&Tok::RParen) && self.eat_tok(&Tok::Arrow) {
                if for_item.is_none() {
                    *for_item = Some(ident_to_kebab(&name));
                }
                return true;
            }
        }
        self.pos = saved;
        false
    }
}

pub fn decode_document(source: &str) -> Result<DocumentSpec, DecodeFailure> {
    let toks = Lexer::new(source)
        .tokenize()
        .map_err(|message| DecodeFailure {
            stage: FailureStage::PayloadSyntax,
            message: format!("TS-DSL syntax error: {message}"),
        })?;
    let mut parser = Parser::new(toks);
    parser.parse_app().map_err(|message| DecodeFailure {
        stage: FailureStage::SchemaOrDslSyntax,
        message: format!("TS-DSL parse error: {message}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use refinel_core::ast::parse_app;
    use refinel_core::printer::render_document;

    #[test]
    fn identifier_bijection_rules() {
        assert_eq!(to_camel_case("unit-price"), "unitPrice");
        assert_eq!(to_camel_case("draft-name"), "draftName");
        assert_eq!(to_camel_case("on-accent"), "onAccent");
        assert_eq!(to_camel_case("empty?"), "isEmpty");
        assert_eq!(to_camel_case("starts-with?"), "startsWith");
        assert_eq!(to_camel_case("LineItem"), "LineItem");

        assert_eq!(ident_to_kebab("unitPrice"), "unit-price");
        assert_eq!(ident_to_kebab("unit_price"), "unit-price");
        assert_eq!(ident_to_kebab("onTap"), "on-tap");
        assert_eq!(ident_to_kebab("textField"), "text-field");
        assert_eq!(ident_to_kebab("InsufficientStock"), "InsufficientStock");

        assert_eq!(call_name_to_kebab("isEmpty"), "empty?");
        assert_eq!(call_name_to_kebab("contains"), "contains?");
        assert_eq!(call_name_to_kebab("sortByDesc"), "sort-by-desc");
        assert_eq!(call_name_to_kebab("parseInt"), "parse-int");
        assert_eq!(call_name_to_kebab("unwrapOr"), "unwrap-or");
    }

    #[test]
    fn parses_idiomatic_ts_sugar_and_template_literals() {
        let src = r##"
        export app SugarApp {
          /* block comment */
          tokens {
            color bg = { light: "#FFFFFF", dark: "#0F172A" };
            color onAccent = { light: "#FFFFFF", dark: "#0F172A" };
            space md = 16;
          }
          interface Item {
            id: int,
            name: string,
            price: int,
          }
          enum Status { Open, Closed(string) }
          function totalMsg(items: List<Item>, prefix: string): string {
            // line comment
            const filtered = items.filter(it => it.price > 0);
            const sum = filtered.reduce((acc, it) => acc + it.price, 0);
            const label = prefix + ": " + `items=${filtered.length}, sum=${sum}`;
            return label;
          }
          screen Home {
            state items: Item[] = ([] as Item[]);
            state note: string = '';
            action addItem(name: string) {
              const cleaned = name.trim();
              if (!isEmpty(cleaned)) {
                items = items.append(Item({ id: 1, name: cleaned, price: 100 }));
                note = `${cleaned} added`;
              }
            }
            view {
              <vstack id="root" gap={space.md} bg={color.bg}>
                {/* JSX comment */}
                <text id="summary" value={totalMsg(items, "Total")} weight="bold" />
                <textField id="note_field" bind={note} placeholder='Enter note' />
                <button id="add_btn" label="Add" onTap={() => addItem("Pen")}
                        states={{ selected: { when: items.length > 0, color: color.onAccent } }} />
                <for id="item_loop" each={items} key={item.id}>
                  {(item) => <text id="row_text" value={item.name} />}
                </for>
              </vstack>
            }
          }
        }
        "##;

        let doc = decode_document(src).expect("decode ts-dsl");
        let rfl = render_document(&doc).expect("render rfl");
        let _app = parse_app(&rfl).expect("parse rendered rfl");
    }

    #[test]
    fn nested_template_literals_and_record_update_inside_interpolation() {
        let src = r#"
        app TplApp {
          type Pair = { a: int; b: string; };
          function fmt(p: Pair): string {
            return `outer=${`inner=${({ ...p, a: p.a + 1 }).a}`}`;
          }
          screen Home {
            view {
              <text id="t" value={fmt(Pair({ a: 1, b: "x" }))} />
            }
          }
        }
        "#;
        let doc = decode_document(src).expect("decode nested template");
        let rfl = render_document(&doc).expect("render rfl");
        let _app = parse_app(&rfl).expect("parse rendered rfl");
    }

    #[test]
    fn phase2_derived_and_radial_gradient_roundtrip_ts_and_hybrid() {
        let rfl_src = r##"
(app Phase2Bench
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA"))
  (screen Home
    (state count :int 2)
    (derived doubled :int (* count 2))
    (view
      (vstack :id "root"
        (box :id "hero" :bg (radial-gradient :color/accent (stop "#112233" 75%))
          (text :id "lbl" :value (str doubled)))))))
"##;
        let app = parse_app(rfl_src).expect("parse rfl");

        // TS-DSL roundtrip
        let ts_encoded = encode_document(&DocumentSpec::from_app(&app)).expect("encode ts-dsl");
        assert!(ts_encoded.contains("derived doubled: int ="));
        assert!(ts_encoded.contains("radialGradient("));
        let ts_doc = decode_document(&ts_encoded).expect("decode ts-dsl");
        let ts_rfl = render_document(&ts_doc).expect("render ts-dsl rfl");
        assert!(refinel_core::verify_source(&ts_rfl).valid);

        // Hybrid JSON roundtrip
        let hybrid = crate::modes::HybridDocumentSpec::from_document(&DocumentSpec::from_app(&app))
            .expect("to hybrid");
        let hybrid_doc = hybrid.to_document().expect("from hybrid");
        let hybrid_rfl = render_document(&hybrid_doc).expect("render hybrid rfl");
        assert!(refinel_core::verify_source(&hybrid_rfl).valid);
    }
}
