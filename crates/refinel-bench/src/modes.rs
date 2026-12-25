use clap::ValueEnum;
use refinel_core::ast::{App, LiteralValue, TokenCategory, parse_app};
use refinel_core::document::{
    ActionSpec, DerivedSpec, DocumentSpec, EnumSpec, ExprSpec, FnSpec, ForSpec, GradientStopSpec,
    NodeSpec, NodeStateSpec, ParamSpec, PropValueSpec, RecordSpec, ScreenSpec, StateSpec, StmtSpec,
    StyleSpec, TickSpec, TokensSpec, TypeSpec,
};
use refinel_core::printer::{render_document, render_expr, render_stmt};
use refinel_core::sexpr::{format_number, parse_sexprs};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ValueEnum,
)]
#[serde(rename_all = "snake_case")]
pub enum BenchMode {
    #[value(name = "json-only")]
    JsonOnly,
    #[value(name = "hybrid")]
    Hybrid,
    #[value(name = "dsl-only")]
    DslOnly,
    #[value(name = "ts-dsl")]
    TsDsl,
}

impl BenchMode {
    pub const ALL: [BenchMode; 4] = [
        BenchMode::JsonOnly,
        BenchMode::Hybrid,
        BenchMode::DslOnly,
        BenchMode::TsDsl,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            BenchMode::JsonOnly => "json-only",
            BenchMode::Hybrid => "hybrid",
            BenchMode::DslOnly => "dsl-only",
            BenchMode::TsDsl => "ts-dsl",
        }
    }

    pub fn label_ja(self) -> &'static str {
        match self {
            BenchMode::JsonOnly => "JSONのみ",
            BenchMode::Hybrid => "UIはJSON・ロジックはDSL",
            BenchMode::DslOnly => "すべてDSL",
            BenchMode::TsDsl => "すべてTS風DSL",
        }
    }
}

impl fmt::Display for BenchMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.slug())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayloadMetrics {
    pub raw_lines: usize,
    pub raw_chars: usize,
    pub canonical_lines: usize,
    pub canonical_chars: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureStage {
    PayloadSyntax,
    SchemaOrDslSyntax,
    StaticVerification,
    AotCompilation,
    RuntimeExecution,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecodeFailure {
    pub stage: FailureStage,
    pub message: String,
}

pub fn strip_code_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = match rest.find('\n') {
            Some(idx) => &rest[idx + 1..],
            None => rest,
        };
        if let Some(end_idx) = after_lang.rfind("```") {
            return after_lang[..end_idx].trim().to_string();
        }
    }
    if let Some(start_idx) = trimmed.find("```") {
        let rest = &trimmed[start_idx + 3..];
        if let Some(nl_idx) = rest.find('\n') {
            let body = &rest[nl_idx + 1..];
            if let Some(end_idx) = body.find("```") {
                return body[..end_idx].trim().to_string();
            }
        }
    }
    trimmed.to_string()
}

pub fn parse_dsl_expr_str(raw: &str) -> Result<ExprSpec, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("DSL expression string cannot be empty".to_string());
    }
    let sexprs = parse_sexprs(trimmed).map_err(|e| format!("DSL expression syntax error: {e}"))?;
    if sexprs.len() != 1 {
        return Err(format!(
            "expected a single DSL expression, found {} expressions in `{trimmed}`",
            sexprs.len()
        ));
    }
    let probe_source = format!(
        "(app __BenchProbe\n  (fn __probe [] :int\n    {trimmed})\n  (screen S (view (box :id \"r\"))))"
    );
    let app =
        parse_app(&probe_source).map_err(|e| format!("invalid DSL expression `{trimmed}`: {e}"))?;
    Ok(ExprSpec::from_ast(&app.functions[0].body))
}

pub fn parse_dsl_stmt_str(raw: &str) -> Result<StmtSpec, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("DSL statement string cannot be empty".to_string());
    }
    let sexprs = parse_sexprs(trimmed).map_err(|e| format!("DSL statement syntax error: {e}"))?;
    if sexprs.len() != 1 {
        return Err(format!(
            "action body must be a single DSL statement (wrap multiple statements in `(do ...)`), found {} forms",
            sexprs.len()
        ));
    }
    let probe_source = format!(
        "(app __BenchProbe\n  (screen S\n    (action __probe []\n      {trimmed})\n    (view (box :id \"r\"))))"
    );
    let app =
        parse_app(&probe_source).map_err(|e| format!("invalid DSL statement `{trimmed}`: {e}"))?;
    Ok(StmtSpec::from_ast(&app.screens[0].actions[0].body))
}

// ---------------------------------------------------------------------------
// Hybrid Mode (UI & Declaration Envelopes = JSON, Logic Expressions/Stmts = DSL)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridFnSpec {
    pub name: String,
    #[serde(default)]
    pub params: Vec<ParamSpec>,
    pub return_type: TypeSpec,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridActionSpec {
    pub name: String,
    #[serde(default)]
    pub params: Vec<ParamSpec>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridStateSpec {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeSpec,
    pub initial: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridDerivedSpec {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeSpec,
    pub expr: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridForSpec {
    pub item: String,
    pub items: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridNodeStateSpec {
    pub name: String,
    pub when: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridNodeSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub kind: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<HybridNodeStateSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub for_loop: Option<HybridForSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<HybridNodeSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridTickSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub once_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub action: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridScreenSpec {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<HybridStateSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<HybridDerivedSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<HybridFnSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<HybridActionSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ticks: Vec<HybridTickSpec>,
    pub view: HybridNodeSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridDocumentSpec {
    #[serde(rename = "app")]
    pub app_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "TokensSpec::is_empty")]
    pub tokens: TokensSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<StyleSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<RecordSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enums: Vec<EnumSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<HybridFnSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived: Vec<HybridDerivedSpec>,
    pub screens: Vec<HybridScreenSpec>,
}

fn prop_spec_to_hybrid_json(prop: &PropValueSpec) -> Result<Value, String> {
    match prop {
        PropValueSpec::Literal(lit) => Ok(match lit {
            LiteralValue::Str(s) => {
                if s.starts_with(':') {
                    let mut map = Map::new();
                    map.insert("kind".to_string(), Value::String("string".to_string()));
                    map.insert("value".to_string(), Value::String(s.clone()));
                    Value::Object(map)
                } else {
                    Value::String(s.clone())
                }
            }
            LiteralValue::Int(i) => Value::Number((*i).into()),
            LiteralValue::Float(f) => serde_json::Number::from_f64(*f)
                .map(Value::Number)
                .unwrap_or(Value::Null),
            LiteralValue::Percent(f) => Value::String(format!("{}%", format_number(*f))),
            LiteralValue::Bool(b) => Value::Bool(*b),
            LiteralValue::Keyword(k) => Value::String(format!(":{}", k.trim_start_matches(':'))),
        }),
        PropValueSpec::TokenRef { category, name } => {
            let cat = match category {
                TokenCategory::Color => "color",
                TokenCategory::Space => "space",
                TokenCategory::Radius => "radius",
            };
            Ok(Value::String(format!(":{cat}/{name}")))
        }
        PropValueSpec::StyleRef(name) => {
            let clean = name.trim_start_matches(':').trim_start_matches("style/");
            Ok(Value::String(format!(":style/{clean}")))
        }
        PropValueSpec::IconRef(name) => {
            let clean = name.trim_start_matches(':').trim_start_matches("icon/");
            Ok(Value::String(format!(":icon/{clean}")))
        }
        PropValueSpec::AssetRef(name) => {
            let clean = name.trim_start_matches(':').trim_start_matches("asset/");
            Ok(Value::String(format!(":asset/{clean}")))
        }
        PropValueSpec::ActionCall { name, args } => {
            let mut map = Map::new();
            map.insert("action".to_string(), Value::String(name.clone()));
            if !args.is_empty() {
                let dsl_args = args
                    .iter()
                    .map(|a| render_expr(a).map(Value::String))
                    .collect::<Result<Vec<_>, _>>()?;
                map.insert("args".to_string(), Value::Array(dsl_args));
            }
            Ok(Value::Object(map))
        }
        PropValueSpec::StateBind(name) => {
            let mut map = Map::new();
            map.insert("bind".to_string(), Value::String(name.clone()));
            Ok(Value::Object(map))
        }
        PropValueSpec::Expr(expr) => {
            let mut map = Map::new();
            map.insert("expr".to_string(), Value::String(render_expr(expr)?));
            Ok(Value::Object(map))
        }
        PropValueSpec::LinearGradient { angle, stops } => {
            let mut map = Map::new();
            map.insert("angle".to_string(), Value::from(*angle));
            let stop_vals: Vec<Value> = stops
                .iter()
                .map(|s| {
                    let mut sm = Map::new();
                    let col_str = match &s.color {
                        refinel_core::ast::GradientColor::Hex(hex) => hex.clone(),
                        refinel_core::ast::GradientColor::Token { name, .. } => {
                            format!(":color/{name}")
                        }
                    };
                    sm.insert("color".to_string(), Value::String(col_str));
                    if let Some(pos) = s.position {
                        sm.insert("position".to_string(), Value::from(pos));
                    }
                    Value::Object(sm)
                })
                .collect();
            map.insert("linear_gradient".to_string(), Value::Array(stop_vals));
            Ok(Value::Object(map))
        }
        PropValueSpec::RadialGradient { stops } => {
            let mut map = Map::new();
            let stop_vals: Vec<Value> = stops
                .iter()
                .map(|s| {
                    let mut sm = Map::new();
                    let col_str = match &s.color {
                        refinel_core::ast::GradientColor::Hex(hex) => hex.clone(),
                        refinel_core::ast::GradientColor::Token { name, .. } => {
                            format!(":color/{name}")
                        }
                    };
                    sm.insert("color".to_string(), Value::String(col_str));
                    if let Some(pos) = s.position {
                        sm.insert("position".to_string(), Value::from(pos));
                    }
                    Value::Object(sm)
                })
                .collect();
            map.insert("radial_gradient".to_string(), Value::Array(stop_vals));
            Ok(Value::Object(map))
        }
    }
}

fn parse_hybrid_gradient_stops(items: &[Value]) -> Result<Vec<GradientStopSpec>, String> {
    let mut stops = Vec::with_capacity(items.len());
    for item in items {
        let (color_str, position) = match item {
            Value::String(s) => (s.as_str(), None),
            Value::Object(sm) => {
                let c = sm
                    .get("color")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "gradient stop requires string 'color'".to_string())?;
                let p = sm.get("position").and_then(Value::as_f64);
                (c, p)
            }
            _ => {
                return Err(
                    "gradient stop must be a color string or {color, position} object".to_string(),
                );
            }
        };
        let color = if let Some(rest) = color_str.strip_prefix(":color/") {
            refinel_core::ast::GradientColor::Token {
                name: rest.to_string(),
                raw: color_str.to_string(),
            }
        } else {
            refinel_core::ast::GradientColor::Hex(color_str.to_string())
        };
        stops.push(GradientStopSpec { color, position });
    }
    Ok(stops)
}

fn hybrid_json_to_prop_spec(value: &Value) -> Result<PropValueSpec, String> {
    match value {
        Value::Object(map) => {
            if let Some(bind) = map.get("bind") {
                let name = bind
                    .as_str()
                    .ok_or_else(|| "'bind' must be a state name string".to_string())?;
                return Ok(PropValueSpec::StateBind(name.to_string()));
            }
            if let Some(action) = map.get("action") {
                let name = action
                    .as_str()
                    .ok_or_else(|| "'action' must be a string".to_string())?;
                let args = match map.get("args") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .map(|item| match item {
                            Value::String(s) => parse_dsl_expr_str(s),
                            Value::Number(n) => {
                                if let Some(i) = n.as_i64() {
                                    Ok(ExprSpec::Int(i))
                                } else if let Some(f) = n.as_f64() {
                                    Ok(ExprSpec::Float(f))
                                } else {
                                    Err(format!("invalid numeric action arg '{n}'"))
                                }
                            }
                            Value::Bool(b) => Ok(ExprSpec::Bool(*b)),
                            other => Err(format!(
                                "hybrid action 'args' entries must be DSL expression strings, got {other}"
                            )),
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                    Some(Value::Null) | None => Vec::new(),
                    Some(_) => return Err("'args' must be an array".to_string()),
                };
                return Ok(PropValueSpec::ActionCall {
                    name: name.to_string(),
                    args,
                });
            }
            if let Some(expr_raw) = map.get("expr") {
                let s = expr_raw.as_str().ok_or_else(|| {
                    "'expr' property wrapper must contain a DSL string".to_string()
                })?;
                return Ok(PropValueSpec::Expr(parse_dsl_expr_str(s)?));
            }
            if let Some(stops_val) = map.get("linear_gradient").and_then(Value::as_array) {
                let angle = map.get("angle").and_then(Value::as_f64).unwrap_or(180.0);
                let stops = parse_hybrid_gradient_stops(stops_val)?;
                return Ok(PropValueSpec::LinearGradient { angle, stops });
            }
            if let Some(stops_val) = map.get("radial_gradient").and_then(Value::as_array) {
                let stops = parse_hybrid_gradient_stops(stops_val)?;
                return Ok(PropValueSpec::RadialGradient { stops });
            }
            if matches!(
                map.get("kind").and_then(Value::as_str),
                Some("linear_gradient" | "radial_gradient")
            ) {
                return PropValueSpec::from_json_value(value);
            }
            if map.get("kind").and_then(Value::as_str) == Some("string") {
                let s = map
                    .get("value")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "'string' value requires a string 'value'".to_string())?;
                return Ok(PropValueSpec::Literal(LiteralValue::Str(s.to_string())));
            }
            Err(
                "in hybrid mode, dynamic property expressions must use {\"expr\": \"<dsl-expr>\"} rather than JSON AST kind objects"
                    .to_string(),
            )
        }
        scalar => PropValueSpec::from_json_value(scalar),
    }
}

fn node_to_hybrid(node: &NodeSpec) -> Result<HybridNodeSpec, String> {
    let mut props = BTreeMap::new();
    for (k, v) in &node.props {
        props.insert(k.clone(), prop_spec_to_hybrid_json(v)?);
    }
    let mut states = Vec::with_capacity(node.states.len());
    for st in &node.states {
        let mut st_props = BTreeMap::new();
        for (k, v) in &st.props {
            st_props.insert(k.clone(), prop_spec_to_hybrid_json(v)?);
        }
        states.push(HybridNodeStateSpec {
            name: st.name.clone(),
            when: render_expr(&st.when)?,
            props: st_props,
        });
    }
    let condition = match &node.condition {
        Some(c) => Some(render_expr(c)?),
        None => None,
    };
    let for_loop = match &node.for_loop {
        Some(fl) => Some(HybridForSpec {
            item: fl.item.clone(),
            items: render_expr(&fl.items)?,
            key: match &fl.key {
                Some(k) => Some(render_expr(k)?),
                None => None,
            },
        }),
        None => None,
    };
    let children = node
        .children
        .iter()
        .map(node_to_hybrid)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(HybridNodeSpec {
        id: node.id.clone(),
        kind: node.kind.clone(),
        props,
        states,
        condition,
        for_loop,
        children,
    })
}

fn hybrid_to_node(node: &HybridNodeSpec) -> Result<NodeSpec, String> {
    let mut props = BTreeMap::new();
    for (k, v) in &node.props {
        props.insert(k.clone(), hybrid_json_to_prop_spec(v)?);
    }
    let mut states = Vec::with_capacity(node.states.len());
    for st in &node.states {
        let mut st_props = BTreeMap::new();
        for (k, v) in &st.props {
            st_props.insert(k.clone(), hybrid_json_to_prop_spec(v)?);
        }
        states.push(NodeStateSpec {
            name: st.name.clone(),
            when: parse_dsl_expr_str(&st.when)?,
            props: st_props,
        });
    }
    let condition = match &node.condition {
        Some(c) => Some(parse_dsl_expr_str(c)?),
        None => None,
    };
    let for_loop = match &node.for_loop {
        Some(fl) => Some(ForSpec {
            item: fl.item.clone(),
            items: parse_dsl_expr_str(&fl.items)?,
            key: match &fl.key {
                Some(k) => Some(parse_dsl_expr_str(k)?),
                None => None,
            },
        }),
        None => None,
    };
    let children = node
        .children
        .iter()
        .map(hybrid_to_node)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(NodeSpec {
        id: node.id.clone(),
        kind: node.kind.clone(),
        props,
        states,
        condition,
        for_loop,
        children,
    })
}

fn parse_hybrid_initial(val: &Value) -> Result<ExprSpec, String> {
    match val {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(ExprSpec::Int(i))
            } else if let Some(f) = n.as_f64() {
                Ok(ExprSpec::Float(f))
            } else {
                Err(format!("invalid initial number '{n}'"))
            }
        }
        Value::Bool(b) => Ok(ExprSpec::Bool(*b)),
        Value::String(s) => parse_dsl_expr_str(s),
        other => Err(format!(
            "hybrid state 'initial' must be a DSL expression string (e.g. \"0\", \"\\\"\\\"\", \"[(Item :id 1)]\"), number, or boolean; got {other}"
        )),
    }
}

impl HybridDocumentSpec {
    pub fn from_document(doc: &DocumentSpec) -> Result<Self, String> {
        let functions = doc
            .functions
            .iter()
            .map(|f| {
                Ok(HybridFnSpec {
                    name: f.name.clone(),
                    params: f.params.clone(),
                    return_type: f.return_type.clone(),
                    body: render_expr(&f.body)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;

        let app_derived = doc
            .derived
            .iter()
            .map(|d| {
                Ok(HybridDerivedSpec {
                    name: d.name.clone(),
                    ty: d.ty.clone(),
                    expr: render_expr(&d.expr)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;

        let mut screens = Vec::with_capacity(doc.screens.len());
        for s in &doc.screens {
            let states = s
                .states
                .iter()
                .map(|st| {
                    Ok(HybridStateSpec {
                        name: st.name.clone(),
                        ty: st.ty.clone(),
                        initial: Value::String(render_expr(&st.initial)?),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let derived = s
                .derived
                .iter()
                .map(|d| {
                    Ok(HybridDerivedSpec {
                        name: d.name.clone(),
                        ty: d.ty.clone(),
                        expr: render_expr(&d.expr)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let s_fns = s
                .functions
                .iter()
                .map(|f| {
                    Ok(HybridFnSpec {
                        name: f.name.clone(),
                        params: f.params.clone(),
                        return_type: f.return_type.clone(),
                        body: render_expr(&f.body)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let actions = s
                .actions
                .iter()
                .map(|a| {
                    Ok(HybridActionSpec {
                        name: a.name.clone(),
                        params: a.params.clone(),
                        body: render_stmt(&a.body, 0)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let ticks = s
                .ticks
                .iter()
                .map(|t| {
                    Ok(HybridTickSpec {
                        every_ms: t.every_ms,
                        once_ms: t.once_ms,
                        when: match &t.when {
                            Some(w) => Some(render_expr(w)?),
                            None => None,
                        },
                        key: match &t.key {
                            Some(k) => Some(render_expr(k)?),
                            None => None,
                        },
                        action: t.action.clone(),
                        args: t
                            .args
                            .iter()
                            .map(render_expr)
                            .collect::<Result<Vec<_>, _>>()?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            screens.push(HybridScreenSpec {
                name: s.name.clone(),
                states,
                derived,
                functions: s_fns,
                actions,
                ticks,
                view: node_to_hybrid(&s.view)?,
            });
        }

        Ok(HybridDocumentSpec {
            app_name: doc.app_name.clone(),
            capabilities: doc.capabilities.clone(),
            tokens: doc.tokens.clone(),
            styles: doc.styles.clone(),
            records: doc.records.clone(),
            enums: doc.enums.clone(),
            functions,
            derived: app_derived,
            screens,
        })
    }

    pub fn to_document(&self) -> Result<DocumentSpec, String> {
        let functions = self
            .functions
            .iter()
            .map(|f| {
                Ok(FnSpec {
                    name: f.name.clone(),
                    params: f.params.clone(),
                    return_type: f.return_type.clone(),
                    body: parse_dsl_expr_str(&f.body)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let app_derived = self
            .derived
            .iter()
            .map(|d| {
                Ok(DerivedSpec {
                    name: d.name.clone(),
                    ty: d.ty.clone(),
                    expr: parse_dsl_expr_str(&d.expr)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;

        let mut screens = Vec::with_capacity(self.screens.len());
        for s in &self.screens {
            let states = s
                .states
                .iter()
                .map(|st| {
                    Ok(StateSpec {
                        name: st.name.clone(),
                        ty: st.ty.clone(),
                        initial: parse_hybrid_initial(&st.initial)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let derived = s
                .derived
                .iter()
                .map(|d| {
                    Ok(DerivedSpec {
                        name: d.name.clone(),
                        ty: d.ty.clone(),
                        expr: parse_dsl_expr_str(&d.expr)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let s_fns = s
                .functions
                .iter()
                .map(|f| {
                    Ok(FnSpec {
                        name: f.name.clone(),
                        params: f.params.clone(),
                        return_type: f.return_type.clone(),
                        body: parse_dsl_expr_str(&f.body)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let actions = s
                .actions
                .iter()
                .map(|a| {
                    Ok(ActionSpec {
                        name: a.name.clone(),
                        params: a.params.clone(),
                        body: parse_dsl_stmt_str(&a.body)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let ticks = s
                .ticks
                .iter()
                .map(|t| {
                    Ok(TickSpec {
                        every_ms: t.every_ms,
                        once_ms: t.once_ms,
                        when: match &t.when {
                            Some(w) => Some(parse_dsl_expr_str(w)?),
                            None => None,
                        },
                        key: match &t.key {
                            Some(k) => Some(parse_dsl_expr_str(k)?),
                            None => None,
                        },
                        action: t.action.clone(),
                        args: t
                            .args
                            .iter()
                            .map(|arg| parse_dsl_expr_str(arg))
                            .collect::<Result<Vec<_>, _>>()?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            screens.push(ScreenSpec {
                name: s.name.clone(),
                params: Vec::new(),
                states,
                derived,
                functions: s_fns,
                actions,
                ticks,
                on_appear: Vec::new(),
                on_disappear: Vec::new(),
                on_change: Vec::new(),
                view: hybrid_to_node(&s.view)?,
            });
        }

        Ok(DocumentSpec {
            app_name: self.app_name.clone(),
            imports: Vec::new(),
            components: Vec::new(),
            capabilities: self.capabilities.clone(),
            assets: Vec::new(),
            tokens: self.tokens.clone(),
            styles: self.styles.clone(),
            records: self.records.clone(),
            enums: self.enums.clone(),
            functions,
            states: Vec::new(),
            derived: app_derived,
            actions: Vec::new(),
            screens,
        })
    }
}

pub fn encode_app_for_mode(app: &App, mode: BenchMode) -> Result<String, String> {
    let doc = DocumentSpec::from_app(app);
    match mode {
        BenchMode::JsonOnly => {
            serde_json::to_string_pretty(&doc).map_err(|e| format!("JSON serialize error: {e}"))
        }
        BenchMode::Hybrid => {
            let hybrid = HybridDocumentSpec::from_document(&doc)?;
            serde_json::to_string_pretty(&hybrid)
                .map_err(|e| format!("Hybrid JSON serialize error: {e}"))
        }
        BenchMode::DslOnly => render_document(&doc),
        BenchMode::TsDsl => crate::ts_dsl::encode_document(&doc),
    }
}

/// Decodes a model's response in `mode` into canonical `.rfl` source + payload size metrics.
pub fn decode_mode_payload(
    raw_response: &str,
    mode: BenchMode,
) -> Result<(String, PayloadMetrics), DecodeFailure> {
    let cleaned = strip_code_fences(raw_response);
    let raw_lines = cleaned.lines().count();
    let raw_chars = cleaned.chars().count();

    match mode {
        BenchMode::JsonOnly => {
            let json_val: Value = serde_json::from_str(&cleaned).map_err(|e| DecodeFailure {
                stage: FailureStage::PayloadSyntax,
                message: format!("JSON syntax error: {e}"),
            })?;
            let doc: DocumentSpec =
                serde_json::from_value(json_val).map_err(|e| DecodeFailure {
                    stage: FailureStage::SchemaOrDslSyntax,
                    message: format!("JSON document schema error: {e}"),
                })?;
            let canonical_json = serde_json::to_string_pretty(&doc).unwrap_or_default();
            let rfl = render_document(&doc).map_err(|e| DecodeFailure {
                stage: FailureStage::SchemaOrDslSyntax,
                message: format!("Document render error: {e}"),
            })?;
            Ok((
                rfl,
                PayloadMetrics {
                    raw_lines,
                    raw_chars,
                    canonical_lines: canonical_json.lines().count(),
                    canonical_chars: canonical_json.chars().count(),
                },
            ))
        }
        BenchMode::Hybrid => {
            let json_val: Value = serde_json::from_str(&cleaned).map_err(|e| DecodeFailure {
                stage: FailureStage::PayloadSyntax,
                message: format!("JSON syntax error: {e}"),
            })?;
            let hybrid: HybridDocumentSpec =
                serde_json::from_value(json_val).map_err(|e| DecodeFailure {
                    stage: FailureStage::SchemaOrDslSyntax,
                    message: format!("Hybrid JSON schema error: {e}"),
                })?;
            let doc = hybrid.to_document().map_err(|e| DecodeFailure {
                stage: FailureStage::SchemaOrDslSyntax,
                message: format!("Embedded DSL syntax error: {e}"),
            })?;
            let normalized_hybrid = HybridDocumentSpec::from_document(&doc)
                .and_then(|h| serde_json::to_string_pretty(&h).map_err(|e| e.to_string()))
                .unwrap_or_default();
            let rfl = render_document(&doc).map_err(|e| DecodeFailure {
                stage: FailureStage::SchemaOrDslSyntax,
                message: format!("Document render error: {e}"),
            })?;
            Ok((
                rfl,
                PayloadMetrics {
                    raw_lines,
                    raw_chars,
                    canonical_lines: normalized_hybrid.lines().count(),
                    canonical_chars: normalized_hybrid.chars().count(),
                },
            ))
        }
        BenchMode::DslOnly => {
            let sexprs = parse_sexprs(&cleaned).map_err(|e| DecodeFailure {
                stage: FailureStage::PayloadSyntax,
                message: format!("S-expression syntax error: {e}"),
            })?;
            if sexprs.len() != 1 {
                return Err(DecodeFailure {
                    stage: FailureStage::PayloadSyntax,
                    message: format!(
                        "expected exactly 1 top-level `(app ...)` form, found {}",
                        sexprs.len()
                    ),
                });
            }
            let app = parse_app(&cleaned).map_err(|e| DecodeFailure {
                stage: FailureStage::SchemaOrDslSyntax,
                message: format!("DSL AST error: {e}"),
            })?;
            let canonical_rfl =
                render_document(&DocumentSpec::from_app(&app)).unwrap_or_else(|_| cleaned.clone());
            Ok((
                cleaned,
                PayloadMetrics {
                    raw_lines,
                    raw_chars,
                    canonical_lines: canonical_rfl.lines().count(),
                    canonical_chars: canonical_rfl.chars().count(),
                },
            ))
        }
        BenchMode::TsDsl => {
            let doc = crate::ts_dsl::decode_document(&cleaned)?;
            let canonical_ts =
                crate::ts_dsl::encode_document(&doc).unwrap_or_else(|_| cleaned.clone());
            let rfl = render_document(&doc).map_err(|e| DecodeFailure {
                stage: FailureStage::SchemaOrDslSyntax,
                message: format!("Document render error: {e}"),
            })?;
            Ok((
                rfl,
                PayloadMetrics {
                    raw_lines,
                    raw_chars,
                    canonical_lines: canonical_ts.lines().count(),
                    canonical_chars: canonical_ts.chars().count(),
                },
            ))
        }
    }
}

pub fn build_language_reference(mode: BenchMode) -> &'static str {
    match mode {
        BenchMode::JsonOnly => JSON_ONLY_REFERENCE,
        BenchMode::Hybrid => HYBRID_REFERENCE,
        BenchMode::DslOnly => DSL_ONLY_REFERENCE,
        BenchMode::TsDsl => TS_DSL_REFERENCE,
    }
}

const SHARED_SEMANTICS: &str = r###"## Refinel Semantics & Built-in Library
- **Types**: primitives `int`, `float`, `bool`, `string`, `unit`, user `record` and `enum` types, `list<T>`, `option<T>`, `result<Ok, Err>`.
- **Immutability**: All functions (`fn`) are pure. Screen `state` is mutated ONLY inside `action` via `set` (`set!`).
- **Operators**:
  - Binary: `+`, `-`, `*`, `/`, `mod`, `=`, `!=`, `<`, `<=`, `>`, `>=`, `and`, `or` (Note: integer `/` truncates toward zero; `int` and `float` do NOT mix implicitly—use `to-float` or `to-int`).
  - Unary: `not`, `-`
- **Built-in pure functions**:
  - Math: `abs(x)`, `min(a, b)`, `max(a, b)`, `clamp(x, lo, hi)`, `to-float(n)`, `to-int(f)`
  - String: `trim(s)`, `lower(s)`, `upper(s)`, `contains?(haystack, needle)`, `starts-with?(s, prefix)`, `ends-with?(s, suffix)`, `replace(s, from, to)`, `split(s, sep)`, `join(list_of_str, sep)`, `parse-int(s)` -> `result<int, string>`, `parse-float(s)` -> `result<float, string>`, `str(a, b, ...)` (concatenates any scalar values into a string)
  - Shared String/List: `len(x)` -> `int`, `empty?(x)` -> `bool`
  - List (NOTE: collection is ALWAYS the FIRST argument!):
    - `map(list, fn_1)`
    - `filter(list, pred_fn_1)`
    - `fold(list, init_acc, fn_2_acc_item)`
    - `sort-by(list, key_fn_1)`, `sort-by-desc(list, key_fn_1)`
    - `find(list, pred_fn_1)` -> `option<T>`
    - `any?(list, pred_fn_1)` -> `bool`, `all?(list, pred_fn_1)` -> `bool`
    - `first(list)` -> `option<T>`, `last(list)` -> `option<T>`, `nth(list, idx)` -> `option<T>`
    - `append(list, item)` -> `list<T>`, `concat(list_a, list_b)` -> `list<T>`, `reverse(list)`, `take(list, n)`, `drop(list, n)`
  - Option/Result helpers: `is-ok(r)`, `is-err(r)`, `is-some(o)`, `is-none(o)`, `unwrap-or(opt_or_res, default_val)`
- **UI View Kinds & Allowed Props**:
  - Every rendered view node MUST have a unique string `id` across the screen!
  - `vstack`, `hstack`: `gap`, `padding`, `margin`, `bg`, `radius`, `align` (`:leading`, `:center`, `:trailing`, `:top`, `:bottom`), `width`, `height`
  - `zstack`, `box`: `padding`, `margin`, `bg`, `radius`, `align`, `width`, `height`
  - `text`: `value` (string or dynamic string expr), `size`, `weight` (`:regular`, `:medium`, `:semibold`, `:bold`), `color`, `bg`, `padding`, `radius`, `width`, `height`, `align`, `wrap` (`:wrap`, `:nowrap`, `:ellipsis`)
  - `button`: `label` (string or dynamic string expr), `icon` (e.g. `:icon/plus`, `:icon/check`, `:icon/alert-triangle`), `on-tap` (action call), `size`, `weight`, `color`, `bg`, `padding`, `radius`, `width`, `height`
  - `text-field`: `placeholder`, `bind` (state name), `on-submit` (action call), `size`, `weight`, `color`, `bg`, `padding`, `radius`, `width`, `height`
  - (Note: there is NO `spacer` view kind; use `box` with `width`/`height` or container `gap`/`padding` for spacing.)
  - `if`: conditional view with a boolean condition and **EXACTLY 2 children** `[then_node, else_node]` (use an empty `box` with `height: 0` for an empty else branch).
  - `for`: loop view over a list expression with loop variable, optional `key` expression, and **EXACTLY 1 body child**.
  - Component states (`states` / `when`): visual property overrides (e.g. `bg`, `color`, `label`) on a `button`, `box`, `text`, or stack when a boolean condition holds. State names must be lowercase English identifiers like `selected`, `disabled`, `error`."###;

const JSON_ONLY_REFERENCE: &str = r###"# Format Specification: Mode 1 — JSON-Only (`DocumentSpec`)
Output ONLY a single valid JSON object representing the entire Refinel application. Both UI and all logic expressions/statements MUST use the JSON schema below (NO S-expressions).

## Top-Level JSON Schema
```json
{
  "app": "AppName",
  "tokens": {
    "colors": [{ "name": "bg", "light": "#FFFFFF", "dark": "#0F172A" }],
    "spaces": [{ "name": "sm", "value": 8 }, { "name": "md", "value": 16 }],
    "radii": [{ "name": "md", "value": 12 }]
  },
  "records": [
    { "name": "Item", "fields": [{ "name": "id", "type": "int" }, { "name": "title", "type": "string" }] }
  ],
  "enums": [
    { "name": "Status", "variants": [{ "name": "Open" }, { "name": "Rejected", "payload": "string" }] }
  ],
  "functions": [
    {
      "name": "helper-fn",
      "params": [{ "name": "items", "type": { "list": "Item" } }],
      "return_type": "int",
      "body": { "kind": "call", "name": "len", "args": [{ "kind": "var", "name": "items" }] }
    }
  ],
  "screens": [
    {
      "name": "Home",
      "states": [
        { "name": "items", "type": { "list": "Item" }, "initial": { "kind": "list", "items": [], "elem_type": "Item" } },
        { "name": "query", "type": "string", "initial": "" }
      ],
      "functions": [],
      "actions": [
        {
          "name": "clear-query",
          "params": [],
          "body": { "kind": "do", "statements": [{ "kind": "set", "target": "query", "value": "" }] }
        }
      ],
      "view": { "id": "root", "kind": "vstack", "props": { "gap": ":space/md", "padding": ":space/md", "bg": ":color/bg" }, "children": [] }
    }
  ]
}
```

## Types (`TypeSpec`)
- Primitives: `"int"`, `"float"`, `"bool"`, `"string"`, `"unit"`
- Record or Enum: `"RecordOrEnumName"`
- Compound: `{ "list": <TypeSpec> }`, `{ "option": <TypeSpec> }`, `{ "result": { "ok": <TypeSpec>, "err": <TypeSpec> } }`

## Expressions (`ExprSpec`)
- Literals: JSON number (`42`, `3.5`), boolean (`true`), string (`"hello"`)
- Variable: `{ "kind": "var", "name": "x" }`
- Binary op: `{ "kind": "binary", "op": "+", "left": <Expr>, "right": <Expr> }`
- Unary op: `{ "kind": "unary", "op": "not", "expr": <Expr> }` (ops: `"not"`, `"-"`)
- String concat (`str`): `{ "kind": "str", "args": [<Expr>, ...] }`
- Function call (user or built-in): `{ "kind": "call", "name": "filter", "args": [<Expr>, ...] }`
- Lambda: `{ "kind": "lambda", "params": [{ "name": "x" }], "body": <Expr> }` (optional `"type"` on param)
- Let expression: `{ "kind": "let", "bindings": [{ "name": "a", "value": <Expr> }], "body": <Expr> }`
- If expression: `{ "kind": "if", "cond": <Expr>, "then": <Expr>, "else": <Expr> }`
- List literal: `{ "kind": "list", "items": [<Expr>, ...] }` (ONLY when `"items"` is empty `[]`, include `"elem_type": <TypeSpec>`; NEVER set `"elem_type"` when `"items"` is non-empty!)
- Record construct: `{ "kind": "record", "type": "Item", "fields": { "id": 1, "title": "A" } }`
- Field access: `{ "kind": "field", "target": <Expr>, "field": "id" }`
- Record update: `{ "kind": "record_update", "base": <Expr>, "updates": { "title": "B" } }`
- Enum construct: `{ "kind": "enum", "enum": "Status", "variant": "Open" }` (with `"payload": <Expr>` if variant has payload)
- Option / Result constructors:
  - `{ "kind": "some", "value": <Expr> }`, `{ "kind": "none", "type": <optional TypeSpec> }`
  - `{ "kind": "ok", "value": <Expr> }`, `{ "kind": "err", "value": <Expr> }`
- Match expression: `{ "kind": "match", "scrutinee": <Expr>, "arms": [{ "pattern": <Pattern>, "body": <Expr> }] }`

## Patterns (`PatternSpec` inside `match` arms)
- Wildcard: `{ "kind": "wildcard" }`
- Variable binding: `{ "kind": "binding", "name": "v" }`
- Scalar literal: `0`, `true`, `"abc"`
- Option: `{ "kind": "none" }`, `{ "kind": "some", "binding": "v" }` (use `"_"` to ignore binding)
- Result: `{ "kind": "ok", "binding": "v" }`, `{ "kind": "err", "binding": "e" }`
- Enum: `{ "kind": "enum", "enum": "Status", "variant": "Open" }` (add `"binding": "msg"` if variant carries payload)

## Action Statements (`StmtSpec`)
- Block: `{ "kind": "do", "statements": [<Stmt>, ...] }` (or a JSON array `[<Stmt>, ...]`)
- Mutate state: `{ "kind": "set", "target": "state-name", "value": <Expr> }`
- Conditional statement: `{ "kind": "if", "cond": <Expr>, "then": <Stmt>, "else": <optional Stmt> }`
- Let statement: `{ "kind": "let", "bindings": [{ "name": "x", "value": <Expr> }], "body": <Stmt> }`
- Match statement: `{ "kind": "match", "scrutinee": <Expr>, "arms": [{ "pattern": <Pattern>, "body": <Stmt> }] }`

## View Nodes (`NodeSpec`)
- Standard node: `{ "id": "btn_1", "kind": "button", "props": { "label": "Save", "bg": ":color/primary", "on-tap": { "action": "save", "args": [] } }, "states": [{ "name": "selected", "when": <Expr>, "props": { "bg": ":color/accent" } }], "children": [] }`
- Text-field bind: `"bind": { "bind": "draft-text" }`, submit: `"on-submit": { "action": "submit", "args": [] }`
- Token/keyword/icon strings in `props` start with `:` (e.g. `":color/bg"`, `":space/md"`, `":radius/md"`, `":icon/plus"`, `":bold"`). Dynamic expressions in `props` are `ExprSpec` objects (e.g. `{ "kind": "var", "name": "summary" }`).
- `if` node: `{ "id": "cond_1", "kind": "if", "condition": <Expr>, "children": [<then NodeSpec>, <else NodeSpec>] }`
- `for` node: `{ "id": "loop_1", "kind": "for", "for": { "item": "row", "items": <Expr>, "key": <Expr> }, "children": [<single body NodeSpec>] }`
"###;

const HYBRID_REFERENCE: &str = r###"# Format Specification: Mode 2 — Hybrid (UI & Declarations in JSON, Logic in Refinel DSL)
Output ONLY a single valid JSON object representing the entire Refinel application.
- App structure, tokens, records, enums, screen declarations, and the `view` UI tree are written in **JSON**.
- All logic expressions and action statements (`function.body`, `action.body`, `state.initial`, `node.condition`, `for.items`, `for.key`, `states[].when`, `on-tap.args[]`, and dynamic UI prop `{"expr": "..."}`) are written as **compact Refinel S-expression DSL strings**.

## Top-Level Hybrid JSON Schema
```json
{
  "app": "AppName",
  "tokens": {
    "colors": [{ "name": "bg", "light": "#FFFFFF", "dark": "#0F172A" }],
    "spaces": [{ "name": "sm", "value": 8 }, { "name": "md", "value": 16 }],
    "radii": [{ "name": "md", "value": 12 }]
  },
  "records": [
    { "name": "Item", "fields": [{ "name": "id", "type": "int" }, { "name": "title", "type": "string" }] }
  ],
  "enums": [
    { "name": "Status", "variants": [{ "name": "Open" }, { "name": "Rejected", "payload": "string" }] }
  ],
  "functions": [
    {
      "name": "count-items",
      "params": [{ "name": "items", "type": { "list": "Item" } }],
      "return_type": "int",
      "body": "(len items)"
    }
  ],
  "screens": [
    {
      "name": "Home",
      "states": [
        { "name": "items", "type": { "list": "Item" }, "initial": "[(Item :id 1 :title \"First\")]" },
        { "name": "query", "type": "string", "initial": "\"\"" }
      ],
      "functions": [],
      "actions": [
        {
          "name": "clear-query",
          "params": [],
          "body": "(set! query \"\")"
        }
      ],
      "view": {
        "id": "root",
        "kind": "vstack",
        "props": { "gap": ":space/md", "padding": ":space/md", "bg": ":color/bg" },
        "children": [
          {
            "id": "summary",
            "kind": "text",
            "props": { "value": { "expr": "(str \"Count: \" (count-items items))" }, "size": 14 }
          }
        ]
      }
    }
  ]
}
```

## JSON Types (`TypeSpec` in `records`, `enums`, `states`, `params`, `return_type`)
- Primitives: `"int"`, `"float"`, `"bool"`, `"string"`, `"unit"`
- Record or Enum: `"RecordOrEnumName"`
- Compound: `{ "list": <TypeSpec> }`, `{ "option": <TypeSpec> }`, `{ "result": { "ok": <TypeSpec>, "err": <TypeSpec> } }`
- Note: Inside DSL expression strings (such as `(empty-list Item)` or `(none :int)`), use DSL type syntax (`:int`, `:string`, `Item`, `(list Item)`).

## JSON UI View Nodes (`view`)
- Static prop values: number (`16`), bool (`true`), plain string literal (`"Submit"`), token/keyword/icon (`":color/primary"`, `":space/md"`, `":radius/md"`, `":icon/plus"`, `":bold"`).
- Dynamic expression prop value: `{ "expr": "<DSL expression>" }` — e.g. `"value": { "expr": "(format-total items)" }` or `"label": { "expr": "(if active \"On\" \"Off\")" }`.
- State bind on `text-field`: `"bind": { "bind": "query" }`.
- Action call on `on-tap` / `on-submit`: `"on-tap": { "action": "select-item", "args": ["(. row id)"] }` (`args` is an optional array of DSL expression strings).
- Component state overrides on a node: `"states": [{ "name": "selected", "when": "(= tab Tab/All)", "props": { "bg": ":color/primary" } }]`.
- `if` node: `{ "id": "notice_if", "kind": "if", "condition": "(not (empty? err-msg))", "children": [<then node>, <else node>] }` (MUST have 2 children).
- `for` node: `{ "id": "rows_for", "kind": "for", "for": { "item": "row", "items": "(visible-rows items)", "key": "(. row id)" }, "children": [<single body node>] }` (MUST have 1 child).

## Refinel DSL Syntax for Logic Strings (`body`, `initial`, `condition`, `when`, `items`, `key`, `expr`)
- Literals: `42`, `3.5`, `true`, `false`, `"text"` (note: string literal in `state.initial` must be quoted DSL string like `"\"\""` or `"\"VIP\""`), list `[a b c]` or `(empty-list Item)`.
- Operators: `(+ a b)`, `(- a b)`, `(* a b)`, `(/ a b)`, `(mod a b)`, `(= a b)`, `(!= a b)`, `(< a b)`, `(<= a b)`, `(> a b)`, `(>= a b)`, `(and a b)`, `(or a b)`, `(not a)`, `(- x)`.
- String concat: `(str "Total: " total)`.
- Let & Lambda & If:
  - `(let [x 1 y (+ x 2)] (* x y))`
  - `(fn [item] (. item done))` (optional typed param `(fn [item Item] ...)`)
  - `(if cond then-expr else-expr)`
- Records & Enums:
  - Construct record: `(Item :id 1 :title "Pen")`
  - Field access: `(. item id)`
  - Immutable update: `(with item :title "New" :id 2)`
  - Enum unit variant: `Status/Open`; payload variant: `(Status/Rejected "reason")`
- Option & Result & Pattern Matching:
  - Constructors: `(some v)`, `none` or `(none :int)`, `(ok v)`, `(err e)`
  - Match (every arm MUST be wrapped in `(case <pattern> <body>)`):
    ```lisp
    (match res
      (case (ok val) val)
      (case (err Status/Open) "open")
      (case (err (Status/Rejected msg)) msg)
      (case _ "fallback"))
    ```
    Option patterns: `(some x)` and `none`.
- Action Statements (`action.body` must be a single statement; wrap multiple statements in `(do ...)`):
  - `(set! state-name new-expr)`
  - `(do (set! a 1) (set! b 2))`
  - `(let [x (compute a)] (set! a x))`
  - `(if cond (set! a 1) (set! a 2))` (`else` branch is optional in statement `if`)
  - `(match expr (case Pat (do (set! ...))) ...)`
"###;

const DSL_ONLY_REFERENCE: &str = r###"# Format Specification: Mode 3 — DSL-Only (`.rfl` S-expression)
Output ONLY a single valid `.rfl` S-expression `(app ...)` representing the entire Refinel application.

## Top-Level `.rfl` Structure
```lisp
(app AppName
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F8FAFC" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))

  (record Item (id :int) (title :string))
  (enum Status Open (Rejected :string))

  (fn count-items [items (list Item)] :int
    (len items))

  (screen Home
    (state items (list Item) [(Item :id 1 :title "First")])
    (state query :string "")

    (action clear-query []
      (set! query ""))

    (view
      (vstack :id "root" :gap :space/md :padding :space/md :bg :color/bg
        (text :id "summary" :value (str "Count: " (count-items items)) :size 14 :color :color/text)
        (text-field :id "query_input" :placeholder "Search" :bind query :on-submit (call clear-query))
        (button :id "clear_btn" :label "Clear" :bg :color/primary :color :color/on-accent
                :on-tap (call clear-query)
          (when :selected (empty? query) :bg :color/surface))
        (if :id "empty_check" (empty? items)
          (text :id "empty_msg" :value "Empty")
          (vstack :id "list_box" :gap :space/sm
            (for :id "item_loop" [row items] :key (. row id)
              (text :id "row_title" :value (. row title)))))))))
```

## Types in `.rfl`
- Primitives: `:int`, `:float`, `:bool`, `:string`, `:unit`
- Record or Enum: `Item`, `Status`
- Compound: `(list Item)`, `(option :int)`, `(result :string ErrorEnum)`

## Expressions & Statements in `.rfl`
- Literals: `42`, `3.5`, `true`, `false`, `"text"`, list `[a b c]` or `(empty-list Item)`.
- Operators: `(+ a b)`, `(- a b)`, `(* a b)`, `(/ a b)`, `(mod a b)`, `(= a b)`, `(!= a b)`, `(< a b)`, `(<= a b)`, `(> a b)`, `(>= a b)`, `(and a b)`, `(or a b)`, `(not a)`, `(- x)`.
- String concat: `(str "Total: " total)`.
- Let, Lambda, If:
  - `(let [x 1 y (+ x 2)] (* x y))`
  - `(fn [item] (. item title))`
  - `(if cond then-expr else-expr)`
- Records & Enums:
  - Construct record: `(Item :id 1 :title "Pen")`
  - Field access: `(. item id)`
  - Immutable update: `(with item :title "New")`
  - Enum unit variant: `Status/Open`; payload variant: `(Status/Rejected "reason")`
- Option, Result, Pattern Matching:
  - Constructors: `(some v)`, `none` or `(none :int)`, `(ok v)`, `(err e)`
  - Match (every arm MUST use `(case <pattern> <body>)`):
    ```lisp
    (match res
      (case (ok val) val)
      (case (err Status/Open) "open")
      (case (err (Status/Rejected msg)) msg)
      (case _ "fallback"))
    ```
    Option patterns: `(some x)` and `none`.
- Action Statements (`(action name [param :type ...] <stmt>)`):
  - `(set! state-name new-expr)`
  - `(do (set! a 1) (set! b 2))`
  - `(let [x (compute a)] (set! a x))`
  - `(if cond (set! a 1) (set! a 2))`
  - `(match expr (case Pat (do (set! ...))) ...)`
- View Node Rules:
  - Action handlers use `(call action-name arg1 arg2)` on `:on-tap` or `:on-submit`.
  - Text-field binding uses `:bind state-name` (bare state identifier, not a string).
  - Component state overrides inside a view node use `(when :state-name <bool-expr> :prop val ...)`.
  - `(if :id "..." <cond-expr> <then-node> <else-node>)` MUST have `:id` and 2 child nodes.
  - `(for :id "..." [item <list-expr>] :key <key-expr> <body-node>)` MUST have `:id` and 1 body node.
"###;

pub fn full_language_guide(mode: BenchMode) -> String {
    format!("{}\n\n{}", build_language_reference(mode), SHARED_SEMANTICS)
}

const TS_DSL_REFERENCE: &str = r###"# Format Specification: Mode 4 — TS-DSL (TypeScript / TSX-style DSL)
Output ONLY a single valid `app ... { ... }` definition using idiomatic TypeScript + TSX syntax with Refinel semantics.

## Identifier Mapping (`camelCase` <-> `kebab-case`)
- Use `PascalCase` unchanged for app, screen, record, enum, and enum variant names (`InvoiceApp`, `Home`, `LineItem`, `ClaimStatus`, `Rejected`).
- Use `camelCase` (or `snake_case`) for all lowercase identifiers—fields, states, params, functions, actions, tokens, and props (`unitPrice` <-> `unit-price`, `draftName` <-> `draft-name`, `onTap` <-> `on-tap`, `textField` <-> `text-field`, `onAccent` <-> `on-accent`).
- Refinel `?` built-ins use TS names: `isEmpty(x)`, `contains(s, q)`, `startsWith(s, p)`, `endsWith(s, p)`, `any(xs, fn)`, `all(xs, fn)`.
- Built-in camelCase helpers: `sortBy`, `sortByDesc`, `parseInt`, `parseFloat`, `toInt`, `toFloat`, `unwrapOr`, `isOk`, `isErr`, `isSome`, `isNone`.
- Keep string literals (including node `id="subtotal_text"`) exact.

## Complete Working Example
```tsx
app ExampleApp {
  tokens {
    color bg = { light: "#FFFFFF", dark: "#0F172A" };
    color surface = { light: "#F8FAFC", dark: "#1E293B" };
    color text = { light: "#0F172A", dark: "#F8FAFC" };
    color primary = { light: "#2563EB", dark: "#60A5FA" };
    color onAccent = { light: "#FFFFFF", dark: "#0F172A" };
    space sm = 8;
    space md = 16;
    radius md = 12;
  }

  type Item = {
    id: int;
    name: string;
    price: int;
  };

  enum Status {
    Open,
    Rejected(string),
  }

  function statusLabel(st: Status): string {
    match (st) {
      case Status.Open => "Open",
      case Status.Rejected(reason) => `Rejected: ${reason}`,
    }
  }

  function totalPrice(items: Item[]): int {
    return items.reduce((acc, it) => acc + it.price, 0);
  }

  screen Home {
    state items: Item[] = [Item({ id: 1, name: "Seat", price: 3000 })];
    state draftName: string = "";
    state status: Status = Status.Open;

    action addItem() {
      const cleaned = draftName.trim();
      if (!isEmpty(cleaned)) {
        const nextId = items.length + 1;
        items = items.append(Item({ id: nextId, name: cleaned, price: 1000 }));
        draftName = "";
      }
    }

    action renameFirst(nextName: string) {
      items = items.map((it) => (it.id === 1 ? { ...it, name: nextName } : it));
    }

    view {
      <vstack id="root" gap={space.md} padding={space.md} bg={color.bg} width={440}>
        <text id="summary" value={`Total: ${totalPrice(items)} (${statusLabel(status)})`} size={18} weight="bold" color={color.text} />
        <textField id="name_input" placeholder="New item" bind={draftName} width={260} />
        <button id="add_btn" label="Add" bg={color.primary} color={color.onAccent} radius={radius.md}
                states={{ selected: { when: status === Status.Open, bg: color.primary } }}
                onTap={addItem} />
        <if id="empty_switch" when={isEmpty(items)}>
          <text id="empty_text" value="No items" color={color.text} />
          <for id="items_list" each={items} as="item" key={item.id}>
            <hstack id="item_row" gap={space.sm} padding={space.sm} bg={color.surface} radius={radius.md}>
              <text id="item_label" value={`${item.name}: ${item.price}`} color={color.text} />
              <button id="rename_btn" label="Rename" onTap={() => renameFirst("Updated")} />
            </hstack>
          </for>
        </if>
      </vstack>
    }
  }
}
```

## Key Syntax Rules
- **Types**: `int`, `float`, `bool`, `string`, `unit`, `T[]` / `List<T>` / `Array<T>`, `Option<T>`, `Result<Ok, Err>`, plus declared `type` / `enum` names.
- **Records & Enums**: Construct with `Item({ id: 1, ... })`; immutable update with `{ ...item, qty: item.qty + 1 }`; enum values use `EnumName.Variant` or `EnumName.Variant(payload)`.
- **Option / Result & Pattern Match**: `Some(x)`, `None` (or `None<T>()`), `Ok(x)`, `Err(e)`. Use `match (x) { case Ok(v) => ..., case Err(e) => ..., case _ => ... }`. Arms accept single expressions or `{ const ...; return ...; }` blocks (in pure functions) / `{ ... }` statement blocks (in actions).
- **Strings**: Use template literals `` `Subtotal: ${calcSubtotal(items)}` `` or `str(...)` (and `+` with a string/template literal also lowers to `str`).
- **Collection & String Method Sugar**: `.map(fn)`, `.filter(fn)`, `.reduce(fn, init)`, `.find(fn)`, `.some(fn)`, `.every(fn)`, `.sortBy(fn)`, `.sortByDesc(fn)`, `.append(x)`, `.concat(xs)`, `.reverse()`, `.take(n)`, `.drop(n)`, `.length`, `.trim()`, `.toLowerCase()`, `.toUpperCase()`, `.includes(q)`, `.startsWith(p)`, `.endsWith(p)`, `.replace(a, b)`, `.split(sep)`, `.join(sep)`.
- **Empty Typed List**: `([] as Item[])` or `emptyList<Item>()`.
- **Actions**: Assign state directly (`count = count + 1;`); local bindings with `const x = ...;` (block-scoped to remaining statements). No `set!` needed.
- **TSX View**: Token/icon/style refs use `color.primary`, `space.md`, `radius.md`, `icon.plus`, `style.card`. Keyword props like `weight="bold"` and `align="center"` take plain strings. Handlers use `onTap={actionName}` or `onTap={() => actionName(arg1, arg2)}`. Text-field uses `bind={stateName}`. Node states use `states={{ selected: { when: cond, bg: color.primary } }}`. `<if id="..." when={cond}>` MUST have 2 children; `<for id="..." each={xs} as="item" key={item.id}>` MUST have 1 child.
"###;
