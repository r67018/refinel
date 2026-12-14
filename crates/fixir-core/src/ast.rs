use crate::sexpr::{SExpr, SExprKind, SExprParseError, escape_string, format_number, parse_sexpr};
use crate::span::{LineCol, Span, span_to_line_col};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ParseError {
    #[error("{0}")]
    SExpr(#[from] SExprParseError),
    #[error("{message} at {loc:?}")]
    Ast {
        message: String,
        span: Span,
        loc: LineCol,
    },
}

impl ParseError {
    pub fn span(&self) -> Span {
        match self {
            ParseError::SExpr(e) => e.span,
            ParseError::Ast { span, .. } => *span,
        }
    }

    pub fn loc(&self) -> LineCol {
        match self {
            ParseError::SExpr(e) => e.loc,
            ParseError::Ast { loc, .. } => *loc,
        }
    }

    fn ast(source: &str, message: impl Into<String>, span: Span) -> Self {
        Self::Ast {
            message: message.into(),
            span,
            loc: span_to_line_col(source, span.start),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    pub name_span: Span,
    pub capabilities: Vec<CapabilityDecl>,
    pub tokens: Tokens,
    pub screens: Vec<Screen>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityDecl {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tokens {
    pub colors: Vec<ColorToken>,
    pub spaces: Vec<NumberToken>,
    pub radii: Vec<NumberToken>,
    pub span: Option<Span>,
}

impl Tokens {
    pub fn find_color(&self, name: &str) -> Option<&ColorToken> {
        self.colors.iter().find(|c| c.name == name)
    }

    pub fn find_space(&self, name: &str) -> Option<&NumberToken> {
        self.spaces.iter().find(|s| s.name == name)
    }

    pub fn find_radius(&self, name: &str) -> Option<&NumberToken> {
        self.radii.iter().find(|r| r.name == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColorToken {
    pub name: String,
    pub light: String,
    pub dark: String,
    pub light_span: Span,
    pub dark_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NumberToken {
    pub name: String,
    pub value: f64,
    pub value_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub name: String,
    pub name_span: Span,
    pub states: Vec<StateDecl>,
    pub actions: Vec<ActionDecl>,
    pub view: ViewNode,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    Int,
    Float,
    Bool,
    String,
    Unit,
}

impl ValueType {
    pub fn as_keyword(&self) -> &'static str {
        match self {
            ValueType::Int => "int",
            ValueType::Float => "float",
            ValueType::Bool => "bool",
            ValueType::String => "string",
            ValueType::Unit => "unit",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StateDecl {
    pub name: String,
    pub name_span: Span,
    pub ty: ValueType,
    pub init: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionDecl {
    pub name: String,
    pub name_span: Span,
    pub params: Vec<ParamDecl>,
    pub body: Stmt,
    pub span: Span,
}

impl ActionDecl {
    pub fn is_async(&self) -> bool {
        self.body.contains_await()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParamDecl {
    pub name: String,
    pub ty: Option<ValueType>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Do {
        stmts: Vec<Stmt>,
        span: Span,
    },
    Set {
        target: String,
        target_span: Span,
        value: Expr,
        span: Span,
    },
    Await {
        expr: Expr,
        span: Span,
    },
    If {
        cond: Expr,
        then_branch: Box<Stmt>,
        else_branch: Option<Box<Stmt>>,
        span: Span,
    },
    Expr(Expr),
}

impl Stmt {
    pub fn span(&self) -> Span {
        match self {
            Stmt::Do { span, .. }
            | Stmt::Set { span, .. }
            | Stmt::Await { span, .. }
            | Stmt::If { span, .. } => *span,
            Stmt::Expr(e) => e.span(),
        }
    }

    pub fn contains_await(&self) -> bool {
        match self {
            Stmt::Await { .. } => true,
            Stmt::Do { stmts, .. } => stmts.iter().any(Stmt::contains_await),
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                then_branch.contains_await()
                    || else_branch.as_deref().is_some_and(Stmt::contains_await)
            }
            Stmt::Set { .. } | Stmt::Expr(_) => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    Neg,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Int(i64, Span),
    Float(f64, Span),
    Bool(bool, Span),
    Str(String, Span),
    Var(String, Span),
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
        span: Span,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
        span: Span,
    },
    StrConcat {
        args: Vec<Expr>,
        span: Span,
    },
    CallCapability {
        capability: String,
        args: Vec<Expr>,
        span: Span,
    },
    CallUnknown {
        name: String,
        args: Vec<Expr>,
        span: Span,
    },
    If {
        cond: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
        span: Span,
    },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int(_, s)
            | Expr::Float(_, s)
            | Expr::Bool(_, s)
            | Expr::Str(_, s)
            | Expr::Var(_, s)
            | Expr::Binary { span: s, .. }
            | Expr::Unary { span: s, .. }
            | Expr::StrConcat { span: s, .. }
            | Expr::CallCapability { span: s, .. }
            | Expr::CallUnknown { span: s, .. }
            | Expr::If { span: s, .. } => *s,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    VStack,
    HStack,
    Box,
    Text,
    Button,
    TextField,
    If,
}

impl ViewKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ViewKind::VStack => "vstack",
            ViewKind::HStack => "hstack",
            ViewKind::Box => "box",
            ViewKind::Text => "text",
            ViewKind::Button => "button",
            ViewKind::TextField => "text-field",
            ViewKind::If => "if",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "vstack" => Some(ViewKind::VStack),
            "hstack" => Some(ViewKind::HStack),
            "box" => Some(ViewKind::Box),
            "text" => Some(ViewKind::Text),
            "button" => Some(ViewKind::Button),
            "text-field" => Some(ViewKind::TextField),
            "if" => Some(ViewKind::If),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenCategory {
    Color,
    Space,
    Radius,
}

impl TokenCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            TokenCategory::Color => "color",
            TokenCategory::Space => "space",
            TokenCategory::Radius => "radius",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum LiteralValue {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Keyword(String),
}

impl LiteralValue {
    pub fn to_sexpr_string(&self) -> String {
        match self {
            LiteralValue::Str(s) => escape_string(s),
            LiteralValue::Int(i) => i.to_string(),
            LiteralValue::Float(f) => format_number(*f),
            LiteralValue::Bool(b) => b.to_string(),
            LiteralValue::Keyword(k) => {
                if k.starts_with(':') {
                    k.clone()
                } else {
                    format!(":{k}")
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PropValue {
    Literal(LiteralValue),
    TokenRef {
        category: TokenCategory,
        name: String,
        raw: String,
    },
    IconRef {
        name: String,
        raw: String,
    },
    ActionCall {
        name: String,
        args: Vec<Expr>,
    },
    StateBind {
        name: String,
    },
    Expr {
        expr: Expr,
        raw_source: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PropEntry {
    pub name: String,
    pub key_span: Span,
    pub value_span: Span,
    pub full_span: Span,
    pub value: PropValue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViewNode {
    pub id: Option<String>,
    pub id_span: Option<Span>,
    pub kind: ViewKind,
    pub tag_span: Span,
    pub props: Vec<PropEntry>,
    pub condition: Option<Expr>,
    pub children: Vec<ViewNode>,
    pub span: Span,
    pub props_insert_offset: usize,
}

impl ViewNode {
    pub fn find_by_id(&self, id: &str) -> Option<&ViewNode> {
        if self.id.as_deref() == Some(id) {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find_by_id(id) {
                return Some(found);
            }
        }
        None
    }

    pub fn prop(&self, name: &str) -> Option<&PropEntry> {
        self.props.iter().find(|p| p.name == name)
    }
}

pub fn parse_app(source: &str) -> Result<App, ParseError> {
    let root = parse_sexpr(source)?;
    parse_app_from_sexpr(source, &root)
}

pub fn parse_screen_standalone(source: &str) -> Result<Screen, ParseError> {
    let root = parse_sexpr(source)?;
    parse_screen(source, &root)
}

fn parse_app_from_sexpr(source: &str, expr: &SExpr) -> Result<App, ParseError> {
    let items = expr
        .as_list()
        .ok_or_else(|| ParseError::ast(source, "top-level form must be a list (app ...)", expr.span))?;
    if items.len() < 2 || items[0].as_symbol() != Some("app") {
        return Err(ParseError::ast(
            source,
            "top-level form must start with (app <Name> ...)",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "app name must be a symbol", items[1].span))?
        .to_string();
    let name_span = items[1].span;

    let mut capabilities = Vec::new();
    let mut tokens = Tokens::default();
    let mut screens = Vec::new();

    for section in &items[2..] {
        let sec_items = section
            .as_list()
            .ok_or_else(|| ParseError::ast(source, "app section must be a list", section.span))?;
        let head = sec_items
            .first()
            .and_then(SExpr::as_symbol)
            .ok_or_else(|| ParseError::ast(source, "expected section tag", section.span))?;
        match head {
            "capabilities" => {
                for cap_expr in &sec_items[1..] {
                    capabilities.push(parse_capability(source, cap_expr)?);
                }
            }
            "tokens" => {
                tokens = parse_tokens(source, section)?;
            }
            "screen" => {
                screens.push(parse_screen(source, section)?);
            }
            other => {
                return Err(ParseError::ast(
                    source,
                    format!("unknown app section '{other}'"),
                    sec_items[0].span,
                ));
            }
        }
    }

    if screens.is_empty() {
        return Err(ParseError::ast(
            source,
            "app must define at least one (screen ...)",
            expr.span,
        ));
    }

    Ok(App {
        name,
        name_span,
        capabilities,
        tokens,
        screens,
        span: expr.span,
    })
}

fn parse_capability(source: &str, expr: &SExpr) -> Result<CapabilityDecl, ParseError> {
    let items = expr
        .as_list()
        .ok_or_else(|| ParseError::ast(source, "capability entry must be (use <name>)", expr.span))?;
    if items.len() != 2 || items[0].as_symbol() != Some("use") {
        return Err(ParseError::ast(
            source,
            "capability entry must have form (use <capability>)",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "capability name must be a symbol", items[1].span))?
        .to_string();
    Ok(CapabilityDecl {
        name,
        span: expr.span,
    })
}

fn parse_tokens(source: &str, expr: &SExpr) -> Result<Tokens, ParseError> {
    let items = expr.as_list().unwrap();
    let mut tokens = Tokens {
        span: Some(expr.span),
        ..Tokens::default()
    };

    for entry in &items[1..] {
        let e_items = entry
            .as_list()
            .ok_or_else(|| ParseError::ast(source, "token definition must be a list", entry.span))?;
        let head = e_items
            .first()
            .and_then(SExpr::as_symbol)
            .ok_or_else(|| ParseError::ast(source, "expected token kind (color/space/radius)", entry.span))?;
        match head {
            "color" => {
                if e_items.len() < 3 {
                    return Err(ParseError::ast(
                        source,
                        "color token must be (color :<name> :light \"#...\" :dark \"#...\")",
                        entry.span,
                    ));
                }
                let name = e_items[1]
                    .as_keyword()
                    .ok_or_else(|| ParseError::ast(source, "color token name must be a keyword like :primary", e_items[1].span))?
                    .to_string();

                if e_items.len() == 3 {
                    let hex = e_items[2]
                        .as_str()
                        .ok_or_else(|| ParseError::ast(source, "color value must be a hex string", e_items[2].span))?
                        .to_string();
                    tokens.colors.push(ColorToken {
                        name,
                        light: hex.clone(),
                        dark: hex,
                        light_span: e_items[2].span,
                        dark_span: e_items[2].span,
                        span: entry.span,
                    });
                } else {
                    let mut light: Option<(String, Span)> = None;
                    let mut dark: Option<(String, Span)> = None;
                    let mut idx = 2;
                    while idx + 1 < e_items.len() {
                        let k = e_items[idx].as_keyword().ok_or_else(|| {
                            ParseError::ast(source, "expected :light or :dark", e_items[idx].span)
                        })?;
                        let v = e_items[idx + 1].as_str().ok_or_else(|| {
                            ParseError::ast(source, "color hex must be a string", e_items[idx + 1].span)
                        })?;
                        match k {
                            "light" => light = Some((v.to_string(), e_items[idx + 1].span)),
                            "dark" => dark = Some((v.to_string(), e_items[idx + 1].span)),
                            other => {
                                return Err(ParseError::ast(
                                    source,
                                    format!("unknown color attribute ':{other}'"),
                                    e_items[idx].span,
                                ));
                            }
                        }
                        idx += 2;
                    }
                    if idx != e_items.len() {
                        return Err(ParseError::ast(
                            source,
                            "dangling attribute in color token",
                            e_items[idx].span,
                        ));
                    }
                    let (light_val, light_span) = light.ok_or_else(|| {
                        ParseError::ast(source, "color token requires :light", entry.span)
                    })?;
                    let (dark_val, dark_span) = dark.unwrap_or((light_val.clone(), light_span));
                    tokens.colors.push(ColorToken {
                        name,
                        light: light_val,
                        dark: dark_val,
                        light_span,
                        dark_span,
                        span: entry.span,
                    });
                }
            }
            "space" | "radius" => {
                if e_items.len() != 3 {
                    return Err(ParseError::ast(
                        source,
                        format!("{head} token must be ({head} :<name> <number>)"),
                        entry.span,
                    ));
                }
                let name = e_items[1]
                    .as_keyword()
                    .ok_or_else(|| ParseError::ast(source, "token name must be a keyword", e_items[1].span))?
                    .to_string();
                let val = e_items[2]
                    .as_f64()
                    .ok_or_else(|| ParseError::ast(source, "token value must be a number", e_items[2].span))?;
                let tok = NumberToken {
                    name,
                    value: val,
                    value_span: e_items[2].span,
                    span: entry.span,
                };
                if head == "space" {
                    tokens.spaces.push(tok);
                } else {
                    tokens.radii.push(tok);
                }
            }
            other => {
                return Err(ParseError::ast(
                    source,
                    format!("unknown token type '{other}'"),
                    e_items[0].span,
                ));
            }
        }
    }

    Ok(tokens)
}

fn parse_screen(source: &str, expr: &SExpr) -> Result<Screen, ParseError> {
    let items = expr
        .as_list()
        .ok_or_else(|| ParseError::ast(source, "screen must be a list", expr.span))?;
    if items.len() < 3 || items[0].as_symbol() != Some("screen") {
        return Err(ParseError::ast(
            source,
            "screen must have form (screen <Name> ... (view ...))",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "screen name must be a symbol", items[1].span))?
        .to_string();
    let name_span = items[1].span;

    let mut states = Vec::new();
    let mut actions = Vec::new();
    let mut view: Option<ViewNode> = None;

    for item in &items[2..] {
        let sub = item
            .as_list()
            .ok_or_else(|| ParseError::ast(source, "screen body entry must be a list", item.span))?;
        let head = sub
            .first()
            .and_then(SExpr::as_symbol)
            .ok_or_else(|| ParseError::ast(source, "expected state/action/view", item.span))?;
        match head {
            "state" => states.push(parse_state(source, item)?),
            "action" => actions.push(parse_action(source, item)?),
            "view" => {
                if sub.len() != 2 {
                    return Err(ParseError::ast(
                        source,
                        "(view ...) must contain exactly one root view node",
                        item.span,
                    ));
                }
                if view.is_some() {
                    return Err(ParseError::ast(
                        source,
                        "screen cannot define more than one (view ...)",
                        item.span,
                    ));
                }
                view = Some(parse_view_node(source, &sub[1])?);
            }
            other => {
                return Err(ParseError::ast(
                    source,
                    format!("unknown screen item '{other}'"),
                    sub[0].span,
                ));
            }
        }
    }

    let view = view.ok_or_else(|| {
        ParseError::ast(source, "screen must contain a (view ...) block", expr.span)
    })?;

    Ok(Screen {
        name,
        name_span,
        states,
        actions,
        view,
        span: expr.span,
    })
}

fn parse_type(source: &str, expr: &SExpr) -> Result<ValueType, ParseError> {
    let kw = expr
        .as_keyword()
        .ok_or_else(|| ParseError::ast(source, "type annotation must be a keyword (:int/:float/:bool/:string)", expr.span))?;
    match kw {
        "int" => Ok(ValueType::Int),
        "float" => Ok(ValueType::Float),
        "bool" => Ok(ValueType::Bool),
        "string" => Ok(ValueType::String),
        "unit" => Ok(ValueType::Unit),
        other => Err(ParseError::ast(
            source,
            format!("unknown type ':{other}'"),
            expr.span,
        )),
    }
}

fn parse_state(source: &str, expr: &SExpr) -> Result<StateDecl, ParseError> {
    let items = expr.as_list().unwrap();
    if items.len() != 4 {
        return Err(ParseError::ast(
            source,
            "state declaration must be (state <name> :<type> <init>)",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "state name must be a symbol", items[1].span))?
        .to_string();
    let ty = parse_type(source, &items[2])?;
    let init = parse_expr(source, &items[3])?;
    Ok(StateDecl {
        name,
        name_span: items[1].span,
        ty,
        init,
        span: expr.span,
    })
}

fn parse_action(source: &str, expr: &SExpr) -> Result<ActionDecl, ParseError> {
    let items = expr.as_list().unwrap();
    if items.len() < 4 {
        return Err(ParseError::ast(
            source,
            "action declaration must be (action <name> [<params>] <body>)",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "action name must be a symbol", items[1].span))?
        .to_string();
    let param_vec = items[2]
        .as_vector()
        .ok_or_else(|| ParseError::ast(source, "action parameters must be a vector [...]", items[2].span))?;
    let mut params = Vec::new();
    let mut i = 0;
    while i < param_vec.len() {
        let p_name = param_vec[i]
            .as_symbol()
            .ok_or_else(|| ParseError::ast(source, "parameter name must be a symbol", param_vec[i].span))?
            .to_string();
        let start = param_vec[i].span.start;
        let mut end = param_vec[i].span.end;
        let mut ty = None;
        if i + 1 < param_vec.len() && param_vec[i + 1].as_keyword().is_some() {
            ty = Some(parse_type(source, &param_vec[i + 1])?);
            end = param_vec[i + 1].span.end;
            i += 2;
        } else {
            i += 1;
        }
        params.push(ParamDecl {
            name: p_name,
            ty,
            span: Span::new(start, end),
        });
    }

    let body = if items.len() == 4 {
        parse_stmt(source, &items[3])?
    } else {
        let mut stmts = Vec::new();
        for s in &items[3..] {
            stmts.push(parse_stmt(source, s)?);
        }
        let span = Span::new(items[3].span.start, items.last().unwrap().span.end);
        Stmt::Do { stmts, span }
    };

    Ok(ActionDecl {
        name,
        name_span: items[1].span,
        params,
        body,
        span: expr.span,
    })
}

fn parse_stmt(source: &str, expr: &SExpr) -> Result<Stmt, ParseError> {
    if let Some(items) = expr.as_list()
        && let Some(head) = items.first().and_then(SExpr::as_symbol)
    {
        match head {
            "do" => {
                let mut stmts = Vec::new();
                for item in &items[1..] {
                    stmts.push(parse_stmt(source, item)?);
                }
                return Ok(Stmt::Do {
                    stmts,
                    span: expr.span,
                });
            }
            "set!" => {
                if items.len() != 3 {
                    return Err(ParseError::ast(
                        source,
                        "set! must have form (set! <state> <expr>)",
                        expr.span,
                    ));
                }
                let target = items[1]
                    .as_symbol()
                    .ok_or_else(|| {
                        ParseError::ast(source, "set! target must be a state symbol", items[1].span)
                    })?
                    .to_string();
                let value = parse_expr(source, &items[2])?;
                return Ok(Stmt::Set {
                    target,
                    target_span: items[1].span,
                    value,
                    span: expr.span,
                });
            }
            "await" => {
                if items.len() != 2 {
                    return Err(ParseError::ast(
                        source,
                        "await must have form (await <expr>)",
                        expr.span,
                    ));
                }
                let inner = parse_expr(source, &items[1])?;
                return Ok(Stmt::Await {
                    expr: inner,
                    span: expr.span,
                });
            }
            "if" => {
                if items.len() != 3 && items.len() != 4 {
                    return Err(ParseError::ast(
                        source,
                        "if statement must have form (if <cond> <then> [<else>])",
                        expr.span,
                    ));
                }
                let cond = parse_expr(source, &items[1])?;
                let then_branch = Box::new(parse_stmt(source, &items[2])?);
                let else_branch = if items.len() == 4 {
                    Some(Box::new(parse_stmt(source, &items[3])?))
                } else {
                    None
                };
                return Ok(Stmt::If {
                    cond,
                    then_branch,
                    else_branch,
                    span: expr.span,
                });
            }
            _ => {}
        }
    }
    Ok(Stmt::Expr(parse_expr(source, expr)?))
}

fn parse_expr(source: &str, expr: &SExpr) -> Result<Expr, ParseError> {
    match &expr.kind {
        SExprKind::Int(i) => Ok(Expr::Int(*i, expr.span)),
        SExprKind::Float(f) => Ok(Expr::Float(*f, expr.span)),
        SExprKind::Bool(b) => Ok(Expr::Bool(*b, expr.span)),
        SExprKind::Str(s) => Ok(Expr::Str(s.clone(), expr.span)),
        SExprKind::Symbol(s) => Ok(Expr::Var(s.clone(), expr.span)),
        SExprKind::Keyword(k) => Err(ParseError::ast(
            source,
            format!("unexpected keyword ':{k}' in expression position"),
            expr.span,
        )),
        SExprKind::Vector(_) => Err(ParseError::ast(
            source,
            "unexpected vector in expression position",
            expr.span,
        )),
        SExprKind::List(items) => {
            if items.is_empty() {
                return Err(ParseError::ast(source, "empty expression ()", expr.span));
            }
            let head = items[0]
                .as_symbol()
                .ok_or_else(|| ParseError::ast(source, "call target must be a symbol", items[0].span))?;
            match head {
                "+" | "-" | "*" | "/" | "=" | "!=" | "<" | "<=" | ">" | ">=" | "and" | "or" => {
                    if head == "-" && items.len() == 2 {
                        let inner = parse_expr(source, &items[1])?;
                        return Ok(Expr::Unary {
                            op: UnaryOp::Neg,
                            expr: Box::new(inner),
                            span: expr.span,
                        });
                    }
                    if items.len() < 3 {
                        return Err(ParseError::ast(
                            source,
                            format!("operator '{head}' requires at least 2 arguments"),
                            expr.span,
                        ));
                    }
                    let op = match head {
                        "+" => BinaryOp::Add,
                        "-" => BinaryOp::Sub,
                        "*" => BinaryOp::Mul,
                        "/" => BinaryOp::Div,
                        "=" => BinaryOp::Eq,
                        "!=" => BinaryOp::Neq,
                        "<" => BinaryOp::Lt,
                        "<=" => BinaryOp::Lte,
                        ">" => BinaryOp::Gt,
                        ">=" => BinaryOp::Gte,
                        "and" => BinaryOp::And,
                        "or" => BinaryOp::Or,
                        _ => unreachable!(),
                    };
                    let mut acc = parse_expr(source, &items[1])?;
                    for arg in &items[2..] {
                        let rhs = parse_expr(source, arg)?;
                        acc = Expr::Binary {
                            op,
                            left: Box::new(acc),
                            right: Box::new(rhs),
                            span: expr.span,
                        };
                    }
                    Ok(acc)
                }
                "not" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "not requires 1 argument",
                            expr.span,
                        ));
                    }
                    Ok(Expr::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(parse_expr(source, &items[1])?),
                        span: expr.span,
                    })
                }
                "str" => {
                    let mut args = Vec::new();
                    for item in &items[1..] {
                        args.push(parse_expr(source, item)?);
                    }
                    Ok(Expr::StrConcat {
                        args,
                        span: expr.span,
                    })
                }
                "if" => {
                    if items.len() != 4 {
                        return Err(ParseError::ast(
                            source,
                            "if expression requires (if <cond> <then> <else>)",
                            expr.span,
                        ));
                    }
                    Ok(Expr::If {
                        cond: Box::new(parse_expr(source, &items[1])?),
                        then_expr: Box::new(parse_expr(source, &items[2])?),
                        else_expr: Box::new(parse_expr(source, &items[3])?),
                        span: expr.span,
                    })
                }
                cap if cap.contains('/') => {
                    let mut args = Vec::new();
                    for item in &items[1..] {
                        args.push(parse_expr(source, item)?);
                    }
                    Ok(Expr::CallCapability {
                        capability: cap.to_string(),
                        args,
                        span: expr.span,
                    })
                }
                other => {
                    let mut args = Vec::new();
                    for item in &items[1..] {
                        args.push(parse_expr(source, item)?);
                    }
                    Ok(Expr::CallUnknown {
                        name: other.to_string(),
                        args,
                        span: expr.span,
                    })
                }
            }
        }
    }
}

fn parse_view_node(source: &str, expr: &SExpr) -> Result<ViewNode, ParseError> {
    let items = expr
        .as_list()
        .ok_or_else(|| ParseError::ast(source, "view node must be a list", expr.span))?;
    let tag = items
        .first()
        .and_then(SExpr::as_symbol)
        .ok_or_else(|| ParseError::ast(source, "view node must start with a component symbol", expr.span))?;
    let kind = ViewKind::from_tag(tag).ok_or_else(|| {
        ParseError::ast(
            source,
            format!("unknown UI component '{tag}' (allowed: vstack, hstack, box, text, button, text-field, if)"),
            items[0].span,
        )
    })?;

    let mut id: Option<String> = None;
    let mut id_span: Option<Span> = None;
    let mut props = Vec::new();
    let mut props_insert_offset = items[0].span.end;
    let mut idx = 1;

    while idx < items.len() {
        let Some(prop_name) = items[idx].as_keyword() else {
            break;
        };
        if idx + 1 >= items.len() {
            return Err(ParseError::ast(
                source,
                format!("property ':{prop_name}' is missing a value"),
                items[idx].span,
            ));
        }
        let key_span = items[idx].span;
        let val_sexpr = &items[idx + 1];
        let val_span = val_sexpr.span;
        let full_span = Span::new(key_span.start, val_span.end);
        props_insert_offset = val_span.end;

        if prop_name == "id" {
            let id_str = val_sexpr
                .as_str()
                .ok_or_else(|| ParseError::ast(source, ":id value must be a string literal", val_span))?;
            id = Some(id_str.to_string());
            id_span = Some(val_span);
        } else {
            let value = parse_prop_value(source, prop_name, val_sexpr)?;
            props.push(PropEntry {
                name: prop_name.to_string(),
                key_span,
                value_span: val_span,
                full_span,
                value,
            });
        }
        idx += 2;
    }

    if kind == ViewKind::If {
        let remaining = &items[idx..];
        if remaining.len() != 3 {
            return Err(ParseError::ast(
                source,
                "view (if ...) must have form (if :id \"...\" <cond> <then-node> <else-node>)",
                expr.span,
            ));
        }
        let cond = parse_expr(source, &remaining[0])?;
        let then_node = parse_view_node(source, &remaining[1])?;
        let else_node = parse_view_node(source, &remaining[2])?;
        return Ok(ViewNode {
            id,
            id_span,
            kind,
            tag_span: items[0].span,
            props,
            condition: Some(cond),
            children: vec![then_node, else_node],
            span: expr.span,
            props_insert_offset,
        });
    }

    let mut children = Vec::new();
    for child in &items[idx..] {
        children.push(parse_view_node(source, child)?);
    }

    Ok(ViewNode {
        id,
        id_span,
        kind,
        tag_span: items[0].span,
        props,
        condition: None,
        children,
        span: expr.span,
        props_insert_offset,
    })
}

fn parse_prop_value(source: &str, prop_name: &str, val: &SExpr) -> Result<PropValue, ParseError> {
    if prop_name == "bind" {
        let state_name = val
            .as_symbol()
            .ok_or_else(|| ParseError::ast(source, ":bind must be a state symbol", val.span))?
            .to_string();
        return Ok(PropValue::StateBind { name: state_name });
    }

    if prop_name == "on-tap" {
        let items = val
            .as_list()
            .ok_or_else(|| ParseError::ast(source, ":on-tap must be (call <action> ...)", val.span))?;
        if items.len() < 2 || items[0].as_symbol() != Some("call") {
            return Err(ParseError::ast(
                source,
                ":on-tap must be (call <action> ...)",
                val.span,
            ));
        }
        let action_name = items[1]
            .as_symbol()
            .ok_or_else(|| ParseError::ast(source, "action name must be a symbol", items[1].span))?
            .to_string();
        let mut args = Vec::new();
        for arg in &items[2..] {
            args.push(parse_expr(source, arg)?);
        }
        return Ok(PropValue::ActionCall {
            name: action_name,
            args,
        });
    }

    match &val.kind {
        SExprKind::Str(s) => Ok(PropValue::Literal(LiteralValue::Str(s.clone()))),
        SExprKind::Int(i) => Ok(PropValue::Literal(LiteralValue::Int(*i))),
        SExprKind::Float(f) => Ok(PropValue::Literal(LiteralValue::Float(*f))),
        SExprKind::Bool(b) => Ok(PropValue::Literal(LiteralValue::Bool(*b))),
        SExprKind::Keyword(kw) => {
            if let Some((cat_str, name)) = kw.split_once('/') {
                if cat_str == "icon" {
                    return Ok(PropValue::IconRef {
                        name: name.to_string(),
                        raw: format!(":{kw}"),
                    });
                }
                let category = match cat_str {
                    "color" => Some(TokenCategory::Color),
                    "space" => Some(TokenCategory::Space),
                    "radius" => Some(TokenCategory::Radius),
                    _ => None,
                };
                if let Some(category) = category {
                    return Ok(PropValue::TokenRef {
                        category,
                        name: name.to_string(),
                        raw: format!(":{kw}"),
                    });
                }
            }
            Ok(PropValue::Literal(LiteralValue::Keyword(kw.clone())))
        }
        SExprKind::Symbol(_) | SExprKind::List(_) => {
            let expr = parse_expr(source, val)?;
            Ok(PropValue::Expr {
                expr,
                raw_source: val.span.slice(source).to_string(),
            })
        }
        SExprKind::Vector(_) => Err(ParseError::ast(
            source,
            "unexpected vector as property value",
            val.span,
        )),
    }
}
