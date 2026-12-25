use crate::component::ViewCtx;
use crate::sexpr::{SExpr, SExprKind, SExprParseError, escape_string, format_number, parse_sexpr};
use crate::span::{LineCol, Span, span_to_line_col};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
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

    pub(crate) fn ast(source: &str, message: impl Into<String>, span: Span) -> Self {
        Self::Ast {
            message: message.into(),
            span,
            loc: span_to_line_col(source, span.start),
        }
    }
}

pub const VIEWPORT_WIDTH_VAR: &str = "viewport-width";
pub const VIEWPORT_HEIGHT_VAR: &str = "viewport-height";

pub fn is_viewport_var(name: &str) -> bool {
    matches!(name, VIEWPORT_WIDTH_VAR | VIEWPORT_HEIGHT_VAR)
}

/// Parses an aspect ratio string such as `"16:9"`, `"16/9"`, `"4:3"`, or `"1.5"`
/// into a positive finite `width / height` ratio.
pub fn parse_aspect_ratio_str(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((w_str, h_str)) = trimmed.split_once(':').or_else(|| trimmed.split_once('/')) {
        let w: f64 = w_str.trim().parse().ok()?;
        let h: f64 = h_str.trim().parse().ok()?;
        if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
            let ratio = w / h;
            return (ratio.is_finite() && ratio > 0.0).then_some(ratio);
        }
        return None;
    }
    let val: f64 = trimmed.parse().ok()?;
    (val.is_finite() && val > 0.0).then_some(val)
}

pub fn expr_uses_viewport(expr: &Expr) -> bool {
    match expr {
        Expr::Var(name, _) => is_viewport_var(name),
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::None { .. }
        | Expr::InteractionQuery { .. } => false,
        Expr::ListLiteral { items, .. } | Expr::StrConcat { args: items, .. } => {
            items.iter().any(expr_uses_viewport)
        }
        Expr::RecordConstruct { fields, .. } => fields.iter().any(|f| expr_uses_viewport(&f.value)),
        Expr::FieldAccess { target, .. } => expr_uses_viewport(target),
        Expr::RecordUpdate { base, updates, .. } => {
            expr_uses_viewport(base) || updates.iter().any(|u| expr_uses_viewport(&u.value))
        }
        Expr::EnumConstruct { payload, .. } => payload.as_deref().is_some_and(expr_uses_viewport),
        Expr::Some(inner, _)
        | Expr::Ok(inner, _)
        | Expr::Err(inner, _)
        | Expr::Unary { expr: inner, .. } => expr_uses_viewport(inner),
        Expr::Let { bindings, body, .. } => {
            bindings.iter().any(|b| expr_uses_viewport(&b.value)) || expr_uses_viewport(body)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => expr_uses_viewport(scrutinee) || arms.iter().any(|a| expr_uses_viewport(&a.body)),
        Expr::Lambda { body, .. } => expr_uses_viewport(body),
        Expr::Binary { left, right, .. } => expr_uses_viewport(left) || expr_uses_viewport(right),
        Expr::CallCapability { args, .. } | Expr::Call { args, .. } => {
            args.iter().any(expr_uses_viewport)
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            expr_uses_viewport(cond)
                || expr_uses_viewport(then_expr)
                || expr_uses_viewport(else_expr)
        }
    }
}

pub fn stmt_uses_viewport(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Do { stmts, .. } => stmts.iter().any(stmt_uses_viewport),
        Stmt::Set { value, .. } | Stmt::Await { expr: value, .. } | Stmt::Expr(value) => {
            expr_uses_viewport(value)
        }
        Stmt::Animate { .. } | Stmt::Back { .. } => false,
        Stmt::Navigate { args, .. } | Stmt::Replace { args, .. } => {
            args.iter().any(expr_uses_viewport)
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            expr_uses_viewport(cond)
                || stmt_uses_viewport(then_branch)
                || else_branch.as_deref().is_some_and(stmt_uses_viewport)
        }
        Stmt::Let { bindings, body, .. } => {
            bindings.iter().any(|b| expr_uses_viewport(&b.value)) || stmt_uses_viewport(body)
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => expr_uses_viewport(scrutinee) || arms.iter().any(|a| stmt_uses_viewport(&a.body)),
    }
}

fn prop_uses_viewport(prop: &PropEntry) -> bool {
    match &prop.value {
        PropValue::Expr { expr, .. } => expr_uses_viewport(expr),
        PropValue::ActionCall { args, .. } => args.iter().any(expr_uses_viewport),
        _ => false,
    }
}

pub fn view_uses_viewport(node: &ViewNode) -> bool {
    if node.condition.as_ref().is_some_and(expr_uses_viewport) {
        return true;
    }
    if let Some(for_loop) = &node.for_loop
        && (expr_uses_viewport(&for_loop.items)
            || for_loop.key.as_ref().is_some_and(expr_uses_viewport))
    {
        return true;
    }
    if node.props.iter().any(prop_uses_viewport) {
        return true;
    }
    for st in &node.states {
        if expr_uses_viewport(&st.condition) || st.props.iter().any(prop_uses_viewport) {
            return true;
        }
    }
    node.children.iter().any(view_uses_viewport)
}

pub fn screen_actions_or_ticks_use_viewport(screen: &Screen) -> bool {
    screen.actions.iter().any(|a| stmt_uses_viewport(&a.body))
        || screen.ticks.iter().any(|t| {
            t.when.as_ref().is_some_and(expr_uses_viewport)
                || t.key.as_ref().is_some_and(expr_uses_viewport)
                || t.args.iter().any(expr_uses_viewport)
        })
}

pub fn screen_uses_viewport(screen: &Screen) -> bool {
    view_uses_viewport(&screen.view) || screen_actions_or_ticks_use_viewport(screen)
}

pub fn app_uses_viewport(app: &App) -> bool {
    app.actions.iter().any(|a| stmt_uses_viewport(&a.body))
        || app.screens.iter().any(screen_uses_viewport)
}

pub const BUILTIN_PURE_FUNCTIONS: &[&str] = &[
    // Numeric
    "abs",
    "min",
    "max",
    "clamp",
    "floor",
    "ceil",
    "round",
    "sqrt",
    "pow",
    "to-float",
    "to-int",
    // String
    "trim",
    "lower",
    "upper",
    "contains?",
    "starts-with?",
    "ends-with?",
    "replace",
    "substring",
    "index-of",
    "split",
    "join",
    "parse-int",
    "parse-float",
    // Shared string / list
    "len",
    "empty?",
    // List
    "map",
    "filter",
    "fold",
    "sort-by",
    "sort-by-desc",
    "find",
    "any?",
    "all?",
    "first",
    "last",
    "nth",
    "append",
    "concat",
    "reverse",
    "take",
    "drop",
    // Option / Result
    "is-ok",
    "is-err",
    "is-some",
    "is-none",
    "unwrap-or",
    "map-ok",
    "map-err",
    "map-some",
    "and-then",
];

pub fn is_builtin_pure_fn(name: &str) -> bool {
    BUILTIN_PURE_FUNCTIONS.contains(&name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionScope {
    App,
    Screen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionScope {
    App,
    Screen,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportDecl {
    pub path: String,
    pub path_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Image,
}

impl AssetKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AssetKind::Image => "image",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssetDecl {
    pub kind: AssetKind,
    pub name: String,
    pub name_span: Span,
    pub path: String,
    pub path_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    pub name_span: Span,
    pub imports: Vec<ImportDecl>,
    pub capabilities: Vec<CapabilityDecl>,
    pub assets: Vec<AssetDecl>,
    pub assets_span: Option<Span>,
    pub tokens: Tokens,
    pub styles: Vec<StyleDef>,
    pub records: Vec<RecordDecl>,
    pub enums: Vec<EnumDecl>,
    pub functions: Vec<FnDecl>,
    pub states: Vec<StateDecl>,
    pub derived: Vec<DerivedDecl>,
    pub actions: Vec<ActionDecl>,
    /// User-defined components. Every instance in `screens` is already expanded
    /// into plain view nodes, so consumers that only render can ignore this.
    pub components: Vec<ComponentDecl>,
    pub screens: Vec<Screen>,
    pub span: Span,
}

impl App {
    pub fn find_component(&self, name: &str) -> Option<&ComponentDecl> {
        self.components.iter().find(|c| c.name == name)
    }

    pub fn find_state(&self, name: &str) -> Option<&StateDecl> {
        self.states.iter().find(|s| s.name == name)
    }

    pub fn find_derived(&self, name: &str) -> Option<&DerivedDecl> {
        self.derived.iter().find(|d| d.name == name)
    }

    pub fn find_action(&self, name: &str) -> Option<&ActionDecl> {
        self.actions.iter().find(|a| a.name == name)
    }

    pub fn resolve_action<'a>(
        &'a self,
        screen: Option<&'a Screen>,
        name: &str,
    ) -> Option<(ActionScope, &'a ActionDecl)> {
        if let Some(scr) = screen
            && let Some(action) = scr.actions.iter().find(|a| a.name == name)
        {
            return Some((ActionScope::Screen, action));
        }
        self.find_action(name).map(|a| (ActionScope::App, a))
    }

    pub fn find_screen(&self, name: &str) -> Option<&Screen> {
        self.screens.iter().find(|s| s.name == name)
    }

    pub fn find_asset(&self, name: &str) -> Option<&AssetDecl> {
        self.assets.iter().find(|a| a.name == name)
    }

    /// Returns a clone of the app where every node (and each of its component state
    /// overrides) has its referenced named style properties materialized as inherited
    /// property entries.
    pub fn with_resolved_styles(&self) -> Self {
        let mut app = self.clone();
        let styles: HashMap<String, StyleDef> = app
            .styles
            .iter()
            .cloned()
            .map(|style| (style.name.clone(), style))
            .collect();
        for screen in &mut app.screens {
            apply_styles_to_node(&styles, &mut screen.view);
        }
        app
    }

    /// Resolves named styles and lowers component state overrides `(when ...)` into
    /// nested conditional `if` view nodes for AOT compilation targets.
    pub fn prepare_for_compile(&self) -> Self {
        let mut app = self.with_resolved_styles();
        for screen in &mut app.screens {
            let mut animated_expansions: HashMap<String, Vec<String>> = HashMap::new();
            screen.view = lower_view_states(&screen.view, &mut animated_expansions);
            if !animated_expansions.is_empty() {
                for action in &mut screen.actions {
                    action.body = expand_animate_stmt(&action.body, &animated_expansions);
                }
            }
        }
        app
    }

    pub fn find_record(&self, name: &str) -> Option<&RecordDecl> {
        self.records.iter().find(|r| r.name == name)
    }

    pub fn find_enum(&self, name: &str) -> Option<&EnumDecl> {
        self.enums.iter().find(|e| e.name == name)
    }

    pub fn find_function(&self, name: &str) -> Option<&FnDecl> {
        self.functions.iter().find(|f| f.name == name)
    }

    pub fn find_style(&self, name: &str) -> Option<&StyleDef> {
        self.styles.iter().find(|style| style.name == name)
    }

    pub fn resolve_function<'a>(
        &'a self,
        screen: Option<&'a Screen>,
        name: &str,
    ) -> Option<(FunctionScope, &'a FnDecl)> {
        if let Some(scr) = screen
            && let Some(f) = scr.find_function(name)
        {
            return Some((FunctionScope::Screen, f));
        }
        self.find_function(name).map(|f| (FunctionScope::App, f))
    }

    /// Returns true if the app defines any records, enums, pure functions, or uses
    /// compound types / pure expressions beyond the basic PoC primitives.
    pub fn needs_logic_support(&self) -> bool {
        if !self.records.is_empty() || !self.enums.is_empty() || !self.functions.is_empty() {
            return true;
        }
        if self
            .capabilities
            .iter()
            .any(|cap| cap.name == "storage/get" || cap.name.starts_with("http/"))
        {
            return true;
        }
        for st in &self.states {
            if !st.ty.is_primitive() || expr_needs_logic_support(&st.init) {
                return true;
            }
        }
        for d in &self.derived {
            if !d.ty.is_primitive() || expr_needs_logic_support(&d.expr) {
                return true;
            }
        }
        for action in &self.actions {
            if action
                .params
                .iter()
                .any(|p| p.ty.as_ref().is_some_and(|t| !t.is_primitive()))
                || stmt_needs_logic_support(&action.body)
            {
                return true;
            }
        }
        for screen in &self.screens {
            if !screen.functions.is_empty() {
                return true;
            }
            for param in &screen.params {
                if !param.ty.is_primitive() {
                    return true;
                }
            }
            for st in &screen.states {
                if !st.ty.is_primitive() || expr_needs_logic_support(&st.init) {
                    return true;
                }
            }
            for d in &screen.derived {
                if !d.ty.is_primitive() || expr_needs_logic_support(&d.expr) {
                    return true;
                }
            }
            for action in &screen.actions {
                if action
                    .params
                    .iter()
                    .any(|p| p.ty.as_ref().is_some_and(|t| !t.is_primitive()))
                    || stmt_needs_logic_support(&action.body)
                {
                    return true;
                }
            }
            for tick in &screen.ticks {
                if tick.when.as_ref().is_some_and(expr_needs_logic_support)
                    || tick.key.as_ref().is_some_and(expr_needs_logic_support)
                    || tick.args.iter().any(expr_needs_logic_support)
                {
                    return true;
                }
            }
            for hook in screen.on_appear.iter().chain(screen.on_disappear.iter()) {
                if hook.args.iter().any(expr_needs_logic_support) {
                    return true;
                }
            }
            for hook in &screen.on_change {
                if expr_needs_logic_support(&hook.watch)
                    || hook.args.iter().any(expr_needs_logic_support)
                {
                    return true;
                }
            }
            if view_needs_logic_support(&screen.view) {
                return true;
            }
        }
        false
    }
}

fn stmt_needs_logic_support(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Do { stmts, .. } => stmts.iter().any(stmt_needs_logic_support),
        Stmt::Set { value, .. } | Stmt::Await { expr: value, .. } | Stmt::Expr(value) => {
            expr_needs_logic_support(value)
        }
        Stmt::Animate { .. } | Stmt::Back { .. } => false,
        Stmt::Navigate { args, .. } | Stmt::Replace { args, .. } => {
            args.iter().any(expr_needs_logic_support)
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            expr_needs_logic_support(cond)
                || stmt_needs_logic_support(then_branch)
                || else_branch.as_deref().is_some_and(stmt_needs_logic_support)
        }
        Stmt::Let { .. } | Stmt::Match { .. } => true,
    }
}

fn expr_needs_logic_support(expr: &Expr) -> bool {
    match expr {
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _)
        | Expr::InteractionQuery { .. } => false,
        Expr::Unary { expr, .. } => expr_needs_logic_support(expr),
        Expr::Binary {
            op, left, right, ..
        } => {
            *op == BinaryOp::Mod
                || expr_needs_logic_support(left)
                || expr_needs_logic_support(right)
        }
        Expr::StrConcat { args, .. } | Expr::CallCapability { args, .. } => {
            args.iter().any(expr_needs_logic_support)
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            expr_needs_logic_support(cond)
                || expr_needs_logic_support(then_expr)
                || expr_needs_logic_support(else_expr)
        }
        Expr::ListLiteral { .. }
        | Expr::RecordConstruct { .. }
        | Expr::FieldAccess { .. }
        | Expr::RecordUpdate { .. }
        | Expr::EnumConstruct { .. }
        | Expr::Some(_, _)
        | Expr::None { .. }
        | Expr::Ok(_, _)
        | Expr::Err(_, _)
        | Expr::Let { .. }
        | Expr::Match { .. }
        | Expr::Lambda { .. }
        | Expr::Call { .. } => true,
    }
}

fn view_needs_logic_support(node: &ViewNode) -> bool {
    if node.kind == ViewKind::For {
        return true;
    }
    if let Some(cond) = &node.condition
        && expr_needs_logic_support(cond)
    {
        return true;
    }
    for prop in &node.props {
        match &prop.value {
            PropValue::Expr { expr, .. } if expr_needs_logic_support(expr) => return true,
            PropValue::ActionCall { args, .. } if args.iter().any(expr_needs_logic_support) => {
                return true;
            }
            _ => {}
        }
    }
    for state in &node.states {
        if expr_needs_logic_support(&state.condition) {
            return true;
        }
        for prop in &state.props {
            match &prop.value {
                PropValue::Expr { expr, .. } if expr_needs_logic_support(expr) => return true,
                PropValue::ActionCall { args, .. } if args.iter().any(expr_needs_logic_support) => {
                    return true;
                }
                _ => {}
            }
        }
    }
    node.children.iter().any(view_needs_logic_support)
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
    pub name_span: Span,
    pub light: String,
    pub dark: String,
    pub light_span: Span,
    pub dark_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NumberToken {
    pub name: String,
    pub name_span: Span,
    pub value: f64,
    pub value_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StyleDef {
    pub name: String,
    pub name_span: Span,
    pub props: Vec<PropEntry>,
    pub span: Span,
    pub props_insert_offset: usize,
}

impl StyleDef {
    pub fn prop(&self, name: &str) -> Option<&PropEntry> {
        self.props.iter().find(|prop| prop.name == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordDecl {
    pub name: String,
    pub name_span: Span,
    pub fields: Vec<RecordField>,
    pub span: Span,
}

impl RecordDecl {
    pub fn find_field(&self, name: &str) -> Option<&RecordField> {
        self.fields.iter().find(|f| f.name == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordField {
    pub name: String,
    pub name_span: Span,
    pub ty: ValueType,
    pub ty_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    pub name: String,
    pub name_span: Span,
    pub variants: Vec<EnumVariant>,
    pub span: Span,
}

impl EnumDecl {
    pub fn find_variant(&self, name: &str) -> Option<&EnumVariant> {
        self.variants.iter().find(|v| v.name == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumVariant {
    pub name: String,
    pub name_span: Span,
    pub payload: Option<ValueType>,
    pub payload_span: Option<Span>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnParam {
    pub name: String,
    pub name_span: Span,
    pub ty: ValueType,
    pub ty_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDecl {
    pub name: String,
    pub name_span: Span,
    pub params: Vec<FnParam>,
    pub ret_ty: ValueType,
    pub ret_ty_span: Span,
    pub body: Expr,
    pub span: Span,
}

/// What a component parameter accepts.
#[derive(Debug, Clone, PartialEq)]
pub enum ComponentParamKind {
    /// A plain value such as `:string`, `:int`, a record, or a list.
    Value(ValueType),
    /// A callback passed as `(call <action> ...)`.
    Action,
    /// A color token or hex color string.
    Color,
    /// A space token or number.
    Space,
    /// A radius token or number.
    Radius,
}

impl ComponentParamKind {
    pub fn display_name(&self) -> String {
        match self {
            ComponentParamKind::Value(ty) => ty.display_name(),
            ComponentParamKind::Action => ":action".to_string(),
            ComponentParamKind::Color => ":color".to_string(),
            ComponentParamKind::Space => ":space".to_string(),
            ComponentParamKind::Radius => ":radius".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickMode {
    Every,
    Once,
}

impl TickMode {
    pub fn keyword(self) -> &'static str {
        match self {
            TickMode::Every => ":every",
            TickMode::Once => ":once",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ComponentParam {
    pub name: String,
    pub name_span: Span,
    pub kind: ComponentParamKind,
    pub kind_span: Span,
    /// Optional default used when an instance omits this parameter.
    pub default: Option<PropValue>,
    pub default_span: Option<Span>,
    pub span: Span,
}

/// `(component <Name> [<param> <Type> ...] (view <node>))`
///
/// `view` keeps parameter references unsubstituted and may contain a single
/// `(slot)` marker node. Nested component instances are already expanded.
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentDecl {
    pub name: String,
    pub name_span: Span,
    pub params: Vec<ComponentParam>,
    pub view: ViewNode,
    pub span: Span,
}

impl ComponentDecl {
    pub fn find_param(&self, name: &str) -> Option<&ComponentParam> {
        self.params.iter().find(|p| p.name == name)
    }

    pub fn has_slot(&self) -> bool {
        fn visit(node: &ViewNode) -> bool {
            node.is_slot || node.children.iter().any(visit)
        }
        visit(&self.view)
    }
}

/// An argument passed at a component call site.
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentArg {
    pub name: String,
    pub kind: ComponentParamKind,
    pub value: PropValue,
    pub explicit: bool,
    pub key_span: Span,
    pub value_span: Span,
}

/// Attached to the root node of an expanded component instance.
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentInstance {
    pub component: String,
    pub args: Vec<ComponentArg>,
    /// Root built-in property overrides passed at the call site.
    pub overrides: Vec<PropEntry>,
    /// Child nodes passed into the component's `(slot)` at the call site.
    pub slot_children: Vec<ViewNode>,
    /// Span of the `(Name ...)` call site.
    pub call_span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenHookKind {
    Appear,
    Disappear,
}

impl ScreenHookKind {
    pub fn form_name(self) -> &'static str {
        match self {
            ScreenHookKind::Appear => "on-appear",
            ScreenHookKind::Disappear => "on-disappear",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenHookDecl {
    pub action: String,
    pub args: Vec<Expr>,
    pub call_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScreenChangeHookDecl {
    pub watch: Expr,
    pub action: String,
    pub args: Vec<Expr>,
    pub call_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TickDecl {
    pub mode: TickMode,
    pub interval_ms: f64,
    pub interval_span: Span,
    pub when: Option<Expr>,
    pub key: Option<Expr>,
    pub action: String,
    pub args: Vec<Expr>,
    pub call_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub name: String,
    pub name_span: Span,
    pub params: Vec<FnParam>,
    pub states: Vec<StateDecl>,
    pub derived: Vec<DerivedDecl>,
    pub functions: Vec<FnDecl>,
    pub actions: Vec<ActionDecl>,
    pub ticks: Vec<TickDecl>,
    pub on_appear: Vec<ScreenHookDecl>,
    pub on_disappear: Vec<ScreenHookDecl>,
    pub on_change: Vec<ScreenChangeHookDecl>,
    pub view: ViewNode,
    pub span: Span,
}

impl Screen {
    pub fn find_function(&self, name: &str) -> Option<&FnDecl> {
        self.functions.iter().find(|f| f.name == name)
    }

    pub fn find_state(&self, name: &str) -> Option<&StateDecl> {
        self.states.iter().find(|s| s.name == name)
    }

    pub fn find_derived(&self, name: &str) -> Option<&DerivedDecl> {
        self.derived.iter().find(|d| d.name == name)
    }

    pub fn find_action(&self, name: &str) -> Option<&ActionDecl> {
        self.actions.iter().find(|a| a.name == name)
    }

    pub fn resolve_action<'a>(
        &'a self,
        screen: Option<&'a Screen>,
        name: &str,
    ) -> Option<(ActionScope, &'a ActionDecl)> {
        if let Some(scr) = screen
            && let Some(action) = scr.actions.iter().find(|a| a.name == name)
        {
            return Some((ActionScope::Screen, action));
        }
        self.find_action(name).map(|a| (ActionScope::App, a))
    }

    pub fn find_param(&self, name: &str) -> Option<&FnParam> {
        self.params.iter().find(|p| p.name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    Int,
    Float,
    Bool,
    String,
    Unit,
    List(Box<ValueType>),
    Option(Box<ValueType>),
    Result {
        ok: Box<ValueType>,
        err: Box<ValueType>,
    },
    Named(String),
}

impl ValueType {
    pub fn as_keyword(&self) -> &'static str {
        match self {
            ValueType::Int => "int",
            ValueType::Float => "float",
            ValueType::Bool => "bool",
            ValueType::String => "string",
            ValueType::Unit => "unit",
            ValueType::List(_) => "list",
            ValueType::Option(_) => "option",
            ValueType::Result { .. } => "result",
            ValueType::Named(_) => "named",
        }
    }

    pub fn display_name(&self) -> String {
        match self {
            ValueType::Int => ":int".to_string(),
            ValueType::Float => ":float".to_string(),
            ValueType::Bool => ":bool".to_string(),
            ValueType::String => ":string".to_string(),
            ValueType::Unit => ":unit".to_string(),
            ValueType::List(inner) => format!("(list {})", inner.display_name()),
            ValueType::Option(inner) => format!("(option {})", inner.display_name()),
            ValueType::Result { ok, err } => {
                format!("(result {} {})", ok.display_name(), err.display_name())
            }
            ValueType::Named(name) => name.clone(),
        }
    }

    pub fn is_primitive(&self) -> bool {
        matches!(
            self,
            ValueType::Int
                | ValueType::Float
                | ValueType::Bool
                | ValueType::String
                | ValueType::Unit
        )
    }

    pub fn is_comparable(&self) -> bool {
        matches!(
            self,
            ValueType::Int | ValueType::Float | ValueType::Bool | ValueType::String
        )
    }

    pub fn is_displayable(&self) -> bool {
        matches!(
            self,
            ValueType::Int | ValueType::Float | ValueType::Bool | ValueType::String
        )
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
pub struct DerivedDecl {
    pub name: String,
    pub name_span: Span,
    pub ty: ValueType,
    pub expr: Expr,
    pub span: Span,
}

fn collect_free_vars_in_expr<'a>(
    expr: &'a Expr,
    shadowed: &HashSet<&'a str>,
    out: &mut Vec<&'a str>,
) {
    match expr {
        Expr::Var(name, _) => {
            if !shadowed.contains(name.as_str()) {
                out.push(name.as_str());
            }
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::None { .. }
        | Expr::InteractionQuery { .. } => {}
        Expr::ListLiteral { items, .. }
        | Expr::StrConcat { args: items, .. }
        | Expr::CallCapability { args: items, .. }
        | Expr::Call { args: items, .. } => {
            for item in items {
                collect_free_vars_in_expr(item, shadowed, out);
            }
        }
        Expr::RecordConstruct { fields, .. } => {
            for f in fields {
                collect_free_vars_in_expr(&f.value, shadowed, out);
            }
        }
        Expr::FieldAccess { target, .. } => collect_free_vars_in_expr(target, shadowed, out),
        Expr::RecordUpdate { base, updates, .. } => {
            collect_free_vars_in_expr(base, shadowed, out);
            for u in updates {
                collect_free_vars_in_expr(&u.value, shadowed, out);
            }
        }
        Expr::EnumConstruct { payload, .. } => {
            if let Some(p) = payload {
                collect_free_vars_in_expr(p, shadowed, out);
            }
        }
        Expr::Some(inner, _)
        | Expr::Ok(inner, _)
        | Expr::Err(inner, _)
        | Expr::Unary { expr: inner, .. } => collect_free_vars_in_expr(inner, shadowed, out),
        Expr::Let { bindings, body, .. } => {
            let mut inner = shadowed.clone();
            for b in bindings {
                collect_free_vars_in_expr(&b.value, &inner, out);
                inner.insert(b.name.as_str());
            }
            collect_free_vars_in_expr(body, &inner, out);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_free_vars_in_expr(scrutinee, shadowed, out);
            for arm in arms {
                let mut inner = shadowed.clone();
                match &arm.pattern {
                    Pattern::Binding(n, _) => {
                        inner.insert(n.as_str());
                    }
                    Pattern::Some { inner: p, .. }
                    | Pattern::Ok { inner: p, .. }
                    | Pattern::Err { inner: p, .. } => {
                        if let Some(n) = p.binding_name() {
                            inner.insert(n);
                        }
                    }
                    Pattern::EnumVariant {
                        payload: Some(p), ..
                    } => {
                        if let Some(n) = p.binding_name() {
                            inner.insert(n);
                        }
                    }
                    _ => {}
                }
                collect_free_vars_in_expr(&arm.body, &inner, out);
            }
        }
        Expr::Lambda { params, body, .. } => {
            let mut inner = shadowed.clone();
            for p in params {
                inner.insert(p.name.as_str());
            }
            collect_free_vars_in_expr(body, &inner, out);
        }
        Expr::Binary { left, right, .. } => {
            collect_free_vars_in_expr(left, shadowed, out);
            collect_free_vars_in_expr(right, shadowed, out);
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_free_vars_in_expr(cond, shadowed, out);
            collect_free_vars_in_expr(then_expr, shadowed, out);
            collect_free_vars_in_expr(else_expr, shadowed, out);
        }
    }
}

/// Topologically sorts `DerivedDecl` items using 3-color DFS so dependencies appear
/// before dependents. Returns `Err(cycle_names)` when a direct or mutual cycle exists.
pub fn topo_sort_deriveds(decls: &[DerivedDecl]) -> Result<Vec<usize>, Vec<String>> {
    let mut name_to_idx: HashMap<&str, usize> = HashMap::with_capacity(decls.len());
    for (idx, decl) in decls.iter().enumerate() {
        name_to_idx.entry(decl.name.as_str()).or_insert(idx);
    }

    let empty_shadow: HashSet<&str> = HashSet::new();
    let mut deps: Vec<Vec<usize>> = Vec::with_capacity(decls.len());
    for decl in decls {
        let mut vars = Vec::new();
        collect_free_vars_in_expr(&decl.expr, &empty_shadow, &mut vars);
        let mut adj = Vec::new();
        for v in vars {
            if let Some(&dep_idx) = name_to_idx.get(v)
                && !adj.contains(&dep_idx)
            {
                adj.push(dep_idx);
            }
        }
        deps.push(adj);
    }

    fn dfs(
        u: usize,
        decls: &[DerivedDecl],
        deps: &[Vec<usize>],
        color: &mut [u8],
        stack: &mut Vec<usize>,
        order: &mut Vec<usize>,
    ) -> Result<(), Vec<String>> {
        color[u] = 1;
        stack.push(u);
        for &v in &deps[u] {
            match color[v] {
                0 => dfs(v, decls, deps, color, stack, order)?,
                1 => {
                    let pos = stack.iter().position(|&x| x == v).unwrap_or(0);
                    let mut cycle: Vec<String> = stack[pos..]
                        .iter()
                        .map(|&idx| decls[idx].name.clone())
                        .collect();
                    cycle.push(decls[v].name.clone());
                    return Err(cycle);
                }
                _ => {}
            }
        }
        stack.pop();
        color[u] = 2;
        order.push(u);
        Ok(())
    }

    let mut color = vec![0u8; decls.len()];
    let mut stack = Vec::new();
    let mut order = Vec::with_capacity(decls.len());
    for i in 0..decls.len() {
        if color[i] == 0 {
            dfs(i, decls, &deps, &mut color, &mut stack, &mut order)?;
        }
    }
    Ok(order)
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
pub struct LetBinding {
    pub name: String,
    pub name_span: Span,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldInit {
    pub name: String,
    pub name_span: Span,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadPattern {
    Wildcard(Span),
    Binding(String, Span),
}

impl PayloadPattern {
    pub fn span(&self) -> Span {
        match self {
            PayloadPattern::Wildcard(s) | PayloadPattern::Binding(_, s) => *s,
        }
    }

    pub fn binding_name(&self) -> Option<&str> {
        match self {
            PayloadPattern::Wildcard(_) => None,
            PayloadPattern::Binding(name, _) => Some(name.as_str()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pattern {
    Wildcard(Span),
    Binding(String, Span),
    Int(i64, Span),
    Bool(bool, Span),
    Str(String, Span),
    None(Span),
    Some {
        inner: PayloadPattern,
        span: Span,
    },
    Ok {
        inner: PayloadPattern,
        span: Span,
    },
    Err {
        inner: PayloadPattern,
        span: Span,
    },
    EnumVariant {
        enum_name: String,
        variant: String,
        payload: Option<PayloadPattern>,
        span: Span,
    },
}

impl Pattern {
    pub fn span(&self) -> Span {
        match self {
            Pattern::Wildcard(s)
            | Pattern::Binding(_, s)
            | Pattern::Int(_, s)
            | Pattern::Bool(_, s)
            | Pattern::Str(_, s)
            | Pattern::None(s)
            | Pattern::Some { span: s, .. }
            | Pattern::Ok { span: s, .. }
            | Pattern::Err { span: s, .. }
            | Pattern::EnumVariant { span: s, .. } => *s,
        }
    }

    pub fn is_catch_all(&self) -> bool {
        matches!(self, Pattern::Wildcard(_) | Pattern::Binding(_, _))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExprMatchArm {
    pub pattern: Pattern,
    pub body: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StmtMatchArm {
    pub pattern: Pattern,
    pub body: Stmt,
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
    Animate {
        node_id: String,
        node_id_span: Span,
        span: Span,
    },
    Navigate {
        screen: String,
        screen_span: Span,
        args: Vec<Expr>,
        span: Span,
    },
    Replace {
        screen: String,
        screen_span: Span,
        args: Vec<Expr>,
        span: Span,
    },
    Back {
        span: Span,
    },
    If {
        cond: Expr,
        then_branch: Box<Stmt>,
        else_branch: Option<Box<Stmt>>,
        span: Span,
    },
    Let {
        bindings: Vec<LetBinding>,
        body: Box<Stmt>,
        span: Span,
    },
    Match {
        scrutinee: Expr,
        arms: Vec<StmtMatchArm>,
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
            | Stmt::Animate { span, .. }
            | Stmt::Navigate { span, .. }
            | Stmt::Replace { span, .. }
            | Stmt::Back { span }
            | Stmt::If { span, .. }
            | Stmt::Let { span, .. }
            | Stmt::Match { span, .. } => *span,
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
            Stmt::Let { body, .. } => body.contains_await(),
            Stmt::Match { arms, .. } => arms.iter().any(|arm| arm.body.contains_await()),
            Stmt::Set { .. }
            | Stmt::Animate { .. }
            | Stmt::Navigate { .. }
            | Stmt::Replace { .. }
            | Stmt::Back { .. }
            | Stmt::Expr(_) => false,
        }
    }

    pub fn contains_animate(&self) -> bool {
        match self {
            Stmt::Animate { .. } => true,
            Stmt::Do { stmts, .. } => stmts.iter().any(Stmt::contains_animate),
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                then_branch.contains_animate()
                    || else_branch.as_deref().is_some_and(Stmt::contains_animate)
            }
            Stmt::Let { body, .. } => body.contains_animate(),
            Stmt::Match { arms, .. } => arms.iter().any(|arm| arm.body.contains_animate()),
            Stmt::Set { .. }
            | Stmt::Await { .. }
            | Stmt::Navigate { .. }
            | Stmt::Replace { .. }
            | Stmt::Back { .. }
            | Stmt::Expr(_) => false,
        }
    }

    pub fn contains_navigation(&self) -> bool {
        match self {
            Stmt::Navigate { .. } | Stmt::Replace { .. } | Stmt::Back { .. } => true,
            Stmt::Do { stmts, .. } => stmts.iter().any(Stmt::contains_navigation),
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                then_branch.contains_navigation()
                    || else_branch
                        .as_deref()
                        .is_some_and(Stmt::contains_navigation)
            }
            Stmt::Let { body, .. } => body.contains_navigation(),
            Stmt::Match { arms, .. } => arms.iter().any(|arm| arm.body.contains_navigation()),
            Stmt::Set { .. } | Stmt::Await { .. } | Stmt::Animate { .. } | Stmt::Expr(_) => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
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
    ListLiteral {
        items: Vec<Expr>,
        elem_ty: Option<ValueType>,
        span: Span,
    },
    RecordConstruct {
        type_name: String,
        fields: Vec<FieldInit>,
        span: Span,
    },
    FieldAccess {
        target: Box<Expr>,
        field: String,
        field_span: Span,
        span: Span,
    },
    RecordUpdate {
        base: Box<Expr>,
        updates: Vec<FieldInit>,
        span: Span,
    },
    EnumConstruct {
        enum_name: String,
        variant: String,
        payload: Option<Box<Expr>>,
        span: Span,
    },
    Some(Box<Expr>, Span),
    None {
        ty: Option<ValueType>,
        span: Span,
    },
    Ok(Box<Expr>, Span),
    Err(Box<Expr>, Span),
    Let {
        bindings: Vec<LetBinding>,
        body: Box<Expr>,
        span: Span,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<ExprMatchArm>,
        span: Span,
    },
    Lambda {
        params: Vec<ParamDecl>,
        body: Box<Expr>,
        span: Span,
    },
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
    Call {
        name: String,
        args: Vec<Expr>,
        span: Span,
    },
    InteractionQuery {
        kind: InteractionQueryKind,
        target_id: Option<String>,
        target_span: Option<Span>,
        span: Span,
    },
    If {
        cond: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
        span: Span,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionQueryKind {
    Hovered,
    Pressed,
    Focused,
}

impl InteractionQueryKind {
    pub fn as_fn_name(self) -> &'static str {
        match self {
            InteractionQueryKind::Hovered => "hovered?",
            InteractionQueryKind::Pressed => "pressed?",
            InteractionQueryKind::Focused => "focused?",
        }
    }

    pub fn from_fn_name(name: &str) -> Option<Self> {
        match name {
            "hovered?" => Some(InteractionQueryKind::Hovered),
            "pressed?" => Some(InteractionQueryKind::Pressed),
            "focused?" => Some(InteractionQueryKind::Focused),
            _ => None,
        }
    }
}

/// Returns true if `expr` references `(hovered?)`, `(pressed?)`, or `(focused?)`.
pub fn expr_uses_interaction_query(expr: &Expr) -> bool {
    match expr {
        Expr::InteractionQuery { .. } => true,
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _)
        | Expr::None { .. } => false,
        Expr::Unary { expr, .. }
        | Expr::Some(expr, _)
        | Expr::Ok(expr, _)
        | Expr::Err(expr, _)
        | Expr::FieldAccess { target: expr, .. }
        | Expr::Lambda { body: expr, .. } => expr_uses_interaction_query(expr),
        Expr::Binary { left, right, .. } => {
            expr_uses_interaction_query(left) || expr_uses_interaction_query(right)
        }
        Expr::ListLiteral { items, .. }
        | Expr::StrConcat { args: items, .. }
        | Expr::CallCapability { args: items, .. }
        | Expr::Call { args: items, .. } => items.iter().any(expr_uses_interaction_query),
        Expr::RecordConstruct { fields, .. } => {
            fields.iter().any(|f| expr_uses_interaction_query(&f.value))
        }
        Expr::RecordUpdate { base, updates, .. } => {
            expr_uses_interaction_query(base)
                || updates
                    .iter()
                    .any(|f| expr_uses_interaction_query(&f.value))
        }
        Expr::EnumConstruct { payload, .. } => {
            payload.as_deref().is_some_and(expr_uses_interaction_query)
        }
        Expr::Let { bindings, body, .. } => {
            bindings
                .iter()
                .any(|b| expr_uses_interaction_query(&b.value))
                || expr_uses_interaction_query(body)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_uses_interaction_query(scrutinee)
                || arms.iter().any(|a| expr_uses_interaction_query(&a.body))
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            expr_uses_interaction_query(cond)
                || expr_uses_interaction_query(then_expr)
                || expr_uses_interaction_query(else_expr)
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InteractionTargetSet {
    pub hovered: HashSet<String>,
    pub pressed: HashSet<String>,
    pub focused: HashSet<String>,
}

impl InteractionTargetSet {
    pub fn is_empty(&self) -> bool {
        self.hovered.is_empty() && self.pressed.is_empty() && self.focused.is_empty()
    }

    pub fn insert(&mut self, kind: InteractionQueryKind, id: String) {
        match kind {
            InteractionQueryKind::Hovered => {
                self.hovered.insert(id);
            }
            InteractionQueryKind::Pressed => {
                self.pressed.insert(id);
            }
            InteractionQueryKind::Focused => {
                self.focused.insert(id);
            }
        }
    }
}

pub fn collect_expr_interaction_targets(
    expr: &Expr,
    current_node_id: Option<&str>,
    out: &mut InteractionTargetSet,
) {
    match expr {
        Expr::InteractionQuery {
            kind, target_id, ..
        } => {
            if let Some(id) = target_id.as_deref().or(current_node_id) {
                out.insert(*kind, id.to_string());
            }
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _)
        | Expr::None { .. } => {}
        Expr::Unary { expr, .. }
        | Expr::Some(expr, _)
        | Expr::Ok(expr, _)
        | Expr::Err(expr, _)
        | Expr::FieldAccess { target: expr, .. }
        | Expr::Lambda { body: expr, .. } => {
            collect_expr_interaction_targets(expr, current_node_id, out);
        }
        Expr::Binary { left, right, .. } => {
            collect_expr_interaction_targets(left, current_node_id, out);
            collect_expr_interaction_targets(right, current_node_id, out);
        }
        Expr::ListLiteral { items, .. }
        | Expr::StrConcat { args: items, .. }
        | Expr::CallCapability { args: items, .. }
        | Expr::Call { args: items, .. } => {
            for item in items {
                collect_expr_interaction_targets(item, current_node_id, out);
            }
        }
        Expr::RecordConstruct { fields, .. } => {
            for f in fields {
                collect_expr_interaction_targets(&f.value, current_node_id, out);
            }
        }
        Expr::RecordUpdate { base, updates, .. } => {
            collect_expr_interaction_targets(base, current_node_id, out);
            for f in updates {
                collect_expr_interaction_targets(&f.value, current_node_id, out);
            }
        }
        Expr::EnumConstruct { payload, .. } => {
            if let Some(p) = payload.as_deref() {
                collect_expr_interaction_targets(p, current_node_id, out);
            }
        }
        Expr::Let { bindings, body, .. } => {
            for b in bindings {
                collect_expr_interaction_targets(&b.value, current_node_id, out);
            }
            collect_expr_interaction_targets(body, current_node_id, out);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_interaction_targets(scrutinee, current_node_id, out);
            for a in arms {
                collect_expr_interaction_targets(&a.body, current_node_id, out);
            }
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_interaction_targets(cond, current_node_id, out);
            collect_expr_interaction_targets(then_expr, current_node_id, out);
            collect_expr_interaction_targets(else_expr, current_node_id, out);
        }
    }
}

pub fn collect_view_interaction_targets(node: &ViewNode) -> InteractionTargetSet {
    let mut out = InteractionTargetSet::default();
    fn visit(node: &ViewNode, out: &mut InteractionTargetSet) {
        let cur = node.id.as_deref();
        if let Some(cond) = &node.condition {
            collect_expr_interaction_targets(cond, cur, out);
        }
        for prop in &node.props {
            if let PropValue::Expr { expr, .. } = &prop.value {
                collect_expr_interaction_targets(expr, cur, out);
            }
        }
        for st in &node.states {
            collect_expr_interaction_targets(&st.condition, cur, out);
            for prop in &st.props {
                if let PropValue::Expr { expr, .. } = &prop.value {
                    collect_expr_interaction_targets(expr, cur, out);
                }
            }
        }
        for child in &node.children {
            visit(child, out);
        }
    }
    visit(node, &mut out);
    out
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int(_, s)
            | Expr::Float(_, s)
            | Expr::Bool(_, s)
            | Expr::Str(_, s)
            | Expr::Var(_, s)
            | Expr::ListLiteral { span: s, .. }
            | Expr::RecordConstruct { span: s, .. }
            | Expr::FieldAccess { span: s, .. }
            | Expr::RecordUpdate { span: s, .. }
            | Expr::EnumConstruct { span: s, .. }
            | Expr::Some(_, s)
            | Expr::None { span: s, .. }
            | Expr::Ok(_, s)
            | Expr::Err(_, s)
            | Expr::Let { span: s, .. }
            | Expr::Match { span: s, .. }
            | Expr::Lambda { span: s, .. }
            | Expr::Binary { span: s, .. }
            | Expr::Unary { span: s, .. }
            | Expr::StrConcat { span: s, .. }
            | Expr::CallCapability { span: s, .. }
            | Expr::Call { span: s, .. }
            | Expr::InteractionQuery { span: s, .. }
            | Expr::If { span: s, .. } => *s,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    VStack,
    HStack,
    ZStack,
    Box,
    Grid,
    Text,
    Span,
    Button,
    TextField,
    TextArea,
    PasswordField,
    Image,
    Icon,
    Toggle,
    Checkbox,
    Slider,
    Select,
    DatePicker,
    Spinner,
    Divider,
    Spacer,
    Progress,
    Segmented,
    Stepper,
    Alert,
    Sheet,
    Dialog,
    Tabs,
    Tab,
    RadioGroup,
    Disclosure,
    DisclosureHeader,
    Option,
    Link,
    If,
    For,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AxisAlign {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AlignAnchor {
    pub horizontal: AxisAlign,
    pub vertical: AxisAlign,
}

impl AlignAnchor {
    pub const TOP_LEADING: Self = Self {
        horizontal: AxisAlign::Start,
        vertical: AxisAlign::Start,
    };

    pub const CENTER: Self = Self {
        horizontal: AxisAlign::Center,
        vertical: AxisAlign::Center,
    };

    pub const DEFAULT: Self = Self::TOP_LEADING;

    pub const LEADING: Self = Self {
        horizontal: AxisAlign::Start,
        vertical: AxisAlign::Center,
    };

    pub const fn new(horizontal: AxisAlign, vertical: AxisAlign) -> Self {
        Self {
            horizontal,
            vertical,
        }
    }

    pub const fn default_for_kind(kind: ViewKind) -> Self {
        match kind {
            ViewKind::HStack => Self::LEADING,
            _ => Self::DEFAULT,
        }
    }

    pub fn from_keyword(keyword: Option<&str>) -> Self {
        Self::from_keyword_with_default(keyword, Self::DEFAULT)
    }

    pub fn from_keyword_for_kind(kind: ViewKind, keyword: Option<&str>) -> Self {
        Self::from_keyword_with_default(keyword, Self::default_for_kind(kind))
    }

    pub fn from_keyword_with_default(keyword: Option<&str>, default: Self) -> Self {
        let Some(raw) = keyword else {
            return default;
        };
        match raw
            .trim()
            .trim_start_matches(':')
            .to_ascii_lowercase()
            .as_str()
        {
            "center" => Self::CENTER,
            "leading" | "left" => Self::new(AxisAlign::Start, AxisAlign::Center),
            "trailing" | "right" => Self::new(AxisAlign::End, AxisAlign::Center),
            "top" => Self::new(AxisAlign::Center, AxisAlign::Start),
            "bottom" => Self::new(AxisAlign::Center, AxisAlign::End),
            "top-leading" | "left-top" => Self::TOP_LEADING,
            "top-trailing" | "right-top" => Self::new(AxisAlign::End, AxisAlign::Start),
            "bottom-leading" | "left-bottom" => Self::new(AxisAlign::Start, AxisAlign::End),
            "bottom-trailing" | "right-bottom" => Self::new(AxisAlign::End, AxisAlign::End),
            _ => default,
        }
    }

    pub const fn is_center(self) -> bool {
        matches!(self.horizontal, AxisAlign::Center) && matches!(self.vertical, AxisAlign::Center)
    }

    pub const fn swap_axes(self) -> Self {
        Self {
            horizontal: self.vertical,
            vertical: self.horizontal,
        }
    }

    pub const fn keyword(self) -> &'static str {
        match (self.horizontal, self.vertical) {
            (AxisAlign::Start, AxisAlign::Center) => "leading",
            (AxisAlign::End, AxisAlign::Center) => "trailing",
            (AxisAlign::Center, AxisAlign::Start) => "top",
            (AxisAlign::Center, AxisAlign::End) => "bottom",
            (AxisAlign::Start, AxisAlign::Start) => "top-leading",
            (AxisAlign::End, AxisAlign::Start) => "top-trailing",
            (AxisAlign::Start, AxisAlign::End) => "bottom-leading",
            (AxisAlign::End, AxisAlign::End) => "bottom-trailing",
            _ => "center",
        }
    }
}

/// Text wrapping mode for `text` nodes.
///
/// `:wrap` is the default. `:nowrap` keeps the text on one line without
/// truncation, and `:ellipsis` keeps it on one line and truncates with an
/// ellipsis when constrained. Boolean values are accepted as a short form:
/// `true` maps to `Wrap` and `false` maps to `NoWrap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextWrap {
    Wrap,
    NoWrap,
    Ellipsis,
}

impl TextWrap {
    pub const KEYWORDS: [&'static str; 3] = ["wrap", "nowrap", "ellipsis"];

    pub fn from_keyword(raw: &str) -> Option<Self> {
        match raw
            .trim()
            .trim_start_matches(':')
            .to_ascii_lowercase()
            .as_str()
        {
            "wrap" => Some(Self::Wrap),
            "nowrap" => Some(Self::NoWrap),
            "ellipsis" => Some(Self::Ellipsis),
            _ => None,
        }
    }

    pub fn from_prop_value(value: &PropValue) -> Self {
        match value {
            PropValue::Literal(LiteralValue::Keyword(kw)) => {
                Self::from_keyword(kw).unwrap_or(Self::Wrap)
            }
            PropValue::Literal(LiteralValue::Bool(true)) => Self::Wrap,
            PropValue::Literal(LiteralValue::Bool(false)) => Self::NoWrap,
            _ => Self::Wrap,
        }
    }

    pub fn from_node(node: &ViewNode) -> Self {
        node.prop("wrap")
            .map(|prop| Self::from_prop_value(&prop.value))
            .unwrap_or(Self::Wrap)
    }

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Wrap => "wrap",
            Self::NoWrap => "nowrap",
            Self::Ellipsis => "ellipsis",
        }
    }
}

/// Main-axis distribution mode for `vstack` and `hstack` containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MainAxisJustify {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

impl MainAxisJustify {
    pub const KEYWORDS: [&'static str; 6] = [
        "start",
        "center",
        "end",
        "space-between",
        "space-around",
        "space-evenly",
    ];

    pub fn from_keyword(raw: &str) -> Option<Self> {
        match raw
            .trim()
            .trim_start_matches(':')
            .to_ascii_lowercase()
            .as_str()
        {
            "start" | "leading" | "top" | "left" => Some(Self::Start),
            "center" => Some(Self::Center),
            "end" | "trailing" | "bottom" | "right" => Some(Self::End),
            "space-between" | "between" => Some(Self::SpaceBetween),
            "space-around" | "around" => Some(Self::SpaceAround),
            "space-evenly" | "evenly" => Some(Self::SpaceEvenly),
            _ => None,
        }
    }

    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
            Self::SpaceBetween => "space-between",
            Self::SpaceAround => "space-around",
            Self::SpaceEvenly => "space-evenly",
        }
    }
}

/// Scroll axis configuration for container nodes (`vstack`, `hstack`, `box`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollAxis {
    None,
    Vertical,
    Horizontal,
    Both,
}

impl ScrollAxis {
    pub const KEYWORDS: [&'static str; 4] = ["none", "vertical", "horizontal", "both"];

    pub fn from_keyword(raw: &str) -> Option<Self> {
        match raw
            .trim()
            .trim_start_matches(':')
            .to_ascii_lowercase()
            .as_str()
        {
            "none" | "off" => Some(Self::None),
            "vertical" | "y" => Some(Self::Vertical),
            "horizontal" | "x" => Some(Self::Horizontal),
            "both" | "xy" => Some(Self::Both),
            _ => None,
        }
    }

    pub fn from_prop_value(value: &PropValue) -> Self {
        match value {
            PropValue::Literal(LiteralValue::Keyword(kw)) => {
                Self::from_keyword(kw).unwrap_or(Self::None)
            }
            PropValue::Literal(LiteralValue::Bool(true)) => Self::Vertical,
            PropValue::Literal(LiteralValue::Bool(false)) => Self::None,
            _ => Self::None,
        }
    }

    pub fn from_node(node: &ViewNode) -> Self {
        node.prop("scroll")
            .map(|prop| Self::from_prop_value(&prop.value))
            .unwrap_or(Self::None)
    }

    pub const fn keyword(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
            Self::Both => "both",
        }
    }
}

impl ViewKind {
    pub const ALL: [Self; 36] = [
        Self::VStack,
        Self::HStack,
        Self::ZStack,
        Self::Box,
        Self::Grid,
        Self::Text,
        Self::Span,
        Self::Button,
        Self::TextField,
        Self::TextArea,
        Self::PasswordField,
        Self::Image,
        Self::Icon,
        Self::Toggle,
        Self::Checkbox,
        Self::Slider,
        Self::Select,
        Self::DatePicker,
        Self::Spinner,
        Self::Divider,
        Self::Spacer,
        Self::Progress,
        Self::Segmented,
        Self::Stepper,
        Self::Alert,
        Self::Sheet,
        Self::Dialog,
        Self::Tabs,
        Self::Tab,
        Self::RadioGroup,
        Self::Disclosure,
        Self::DisclosureHeader,
        Self::Option,
        Self::Link,
        Self::If,
        Self::For,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            ViewKind::VStack => "vstack",
            ViewKind::HStack => "hstack",
            ViewKind::ZStack => "zstack",
            ViewKind::Box => "box",
            ViewKind::Grid => "grid",
            ViewKind::Text => "text",
            ViewKind::Span => "span",
            ViewKind::Button => "button",
            ViewKind::TextField => "text-field",
            ViewKind::TextArea => "text-area",
            ViewKind::PasswordField => "password-field",
            ViewKind::Image => "image",
            ViewKind::Icon => "icon",
            ViewKind::Toggle => "toggle",
            ViewKind::Checkbox => "checkbox",
            ViewKind::Slider => "slider",
            ViewKind::Select => "select",
            ViewKind::DatePicker => "date-picker",
            ViewKind::Spinner => "spinner",
            ViewKind::Divider => "divider",
            ViewKind::Spacer => "spacer",
            ViewKind::Progress => "progress",
            ViewKind::Segmented => "segmented",
            ViewKind::Stepper => "stepper",
            ViewKind::Alert => "alert",
            ViewKind::Sheet => "sheet",
            ViewKind::Dialog => "dialog",
            ViewKind::Tabs => "tabs",
            ViewKind::Tab => "tab",
            ViewKind::RadioGroup => "radio-group",
            ViewKind::Disclosure => "disclosure",
            ViewKind::DisclosureHeader => "disclosure-header",
            ViewKind::Option => "option",
            ViewKind::Link => "link",
            ViewKind::If => "if",
            ViewKind::For => "for",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "vstack" => Some(ViewKind::VStack),
            "hstack" => Some(ViewKind::HStack),
            "zstack" => Some(ViewKind::ZStack),
            "box" => Some(ViewKind::Box),
            "grid" => Some(ViewKind::Grid),
            "text" => Some(ViewKind::Text),
            "span" => Some(ViewKind::Span),
            "button" => Some(ViewKind::Button),
            "text-field" => Some(ViewKind::TextField),
            "text-area" => Some(ViewKind::TextArea),
            "password-field" => Some(ViewKind::PasswordField),
            "image" => Some(ViewKind::Image),
            "icon" => Some(ViewKind::Icon),
            "toggle" => Some(ViewKind::Toggle),
            "checkbox" => Some(ViewKind::Checkbox),
            "slider" => Some(ViewKind::Slider),
            "select" => Some(ViewKind::Select),
            "date-picker" => Some(ViewKind::DatePicker),
            "spinner" => Some(ViewKind::Spinner),
            "divider" => Some(ViewKind::Divider),
            "spacer" => Some(ViewKind::Spacer),
            "progress" => Some(ViewKind::Progress),
            "segmented" => Some(ViewKind::Segmented),
            "stepper" => Some(ViewKind::Stepper),
            "alert" => Some(ViewKind::Alert),
            "sheet" => Some(ViewKind::Sheet),
            "dialog" => Some(ViewKind::Dialog),
            "tabs" => Some(ViewKind::Tabs),
            "tab" => Some(ViewKind::Tab),
            "radio-group" => Some(ViewKind::RadioGroup),
            "disclosure" => Some(ViewKind::Disclosure),
            "disclosure-header" => Some(ViewKind::DisclosureHeader),
            "option" => Some(ViewKind::Option),
            "link" => Some(ViewKind::Link),
            "if" => Some(ViewKind::If),
            "for" => Some(ViewKind::For),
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
    Percent(f64),
    Bool(bool),
    Keyword(String),
}

impl LiteralValue {
    pub fn to_sexpr_string(&self) -> String {
        match self {
            LiteralValue::Str(s) => escape_string(s),
            LiteralValue::Int(i) => i.to_string(),
            LiteralValue::Float(f) => format_number(*f),
            LiteralValue::Percent(f) => format!("{}%", format_number(*f)),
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GradientColor {
    Hex(String),
    Token { name: String, raw: String },
}

impl GradientColor {
    pub fn to_sexpr_string(&self) -> String {
        match self {
            GradientColor::Hex(hex) => escape_string(hex),
            GradientColor::Token { raw, .. } => raw.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GradientStop {
    pub color: GradientColor,
    pub position: Option<f64>,
    pub color_span: Span,
    pub position_span: Option<Span>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinearGradient {
    pub angle: f64,
    pub angle_span: Span,
    pub stops: Vec<GradientStop>,
    pub span: Span,
}

fn resolve_gradient_stop_positions(stops: &[GradientStop]) -> Vec<f64> {
    let len = stops.len();
    if len == 0 {
        return Vec::new();
    }
    if len == 1 {
        return vec![stops[0].position.unwrap_or(0.0).clamp(0.0, 1.0)];
    }
    let mut out: Vec<Option<f64>> = stops
        .iter()
        .map(|s| s.position.map(|p| p.clamp(0.0, 1.0)))
        .collect();
    if out[0].is_none() {
        out[0] = Some(0.0);
    }
    if out[len - 1].is_none() {
        out[len - 1] = Some(1.0);
    }
    let mut i = 0;
    while i < len {
        if out[i].is_some() {
            i += 1;
            continue;
        }
        let start_idx = i - 1;
        let start_val = out[start_idx].unwrap_or(0.0);
        let mut end_idx = i + 1;
        while end_idx < len && out[end_idx].is_none() {
            end_idx += 1;
        }
        let end_val = out[end_idx].unwrap_or(1.0);
        let span = (end_idx - start_idx) as f64;
        for (k, slot) in out.iter_mut().enumerate().take(end_idx).skip(start_idx + 1) {
            let t = (k - start_idx) as f64 / span;
            *slot = Some(start_val + (end_val - start_val) * t);
        }
        i = end_idx + 1;
    }
    out.into_iter().map(|v| v.unwrap_or(0.0)).collect()
}

impl LinearGradient {
    /// Returns normalized stop positions in `0.0..=1.0`, filling omitted positions evenly.
    pub fn resolved_positions(&self) -> Vec<f64> {
        resolve_gradient_stop_positions(&self.stops)
    }

    pub fn to_sexpr_string(&self) -> String {
        let mut parts = Vec::with_capacity(self.stops.len() + 2);
        parts.push("linear-gradient".to_string());
        parts.push(format_number(self.angle));
        for stop in &self.stops {
            if let Some(pos) = stop.position {
                parts.push(format!(
                    "(stop {} {}%)",
                    stop.color.to_sexpr_string(),
                    format_number(pos * 100.0)
                ));
            } else {
                parts.push(stop.color.to_sexpr_string());
            }
        }
        format!("({})", parts.join(" "))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RadialGradient {
    pub stops: Vec<GradientStop>,
    pub span: Span,
}

impl RadialGradient {
    /// Returns normalized stop positions in `0.0..=1.0`, filling omitted positions evenly.
    pub fn resolved_positions(&self) -> Vec<f64> {
        resolve_gradient_stop_positions(&self.stops)
    }

    pub fn to_sexpr_string(&self) -> String {
        let mut parts = Vec::with_capacity(self.stops.len() + 1);
        parts.push("radial-gradient".to_string());
        for stop in &self.stops {
            if let Some(pos) = stop.position {
                parts.push(format!(
                    "(stop {} {}%)",
                    stop.color.to_sexpr_string(),
                    format_number(pos * 100.0)
                ));
            } else {
                parts.push(stop.color.to_sexpr_string());
            }
        }
        format!("({})", parts.join(" "))
    }
}

/// Converts a CSS/Refinel linear gradient angle in degrees (0=top, 90=right, 180=bottom)
/// into normalized `(start_x, start_y)` and `(end_x, end_y)` unit points in `[0, 1]`.
pub fn gradient_unit_points(angle_deg: f64) -> ((f64, f64), (f64, f64)) {
    let rad = angle_deg.to_radians();
    let dx = rad.sin();
    let dy = -rad.cos();
    let sx = (0.5 - 0.5 * dx).clamp(0.0, 1.0);
    let sy = (0.5 - 0.5 * dy).clamp(0.0, 1.0);
    let ex = (0.5 + 0.5 * dx).clamp(0.0, 1.0);
    let ey = (0.5 + 0.5 * dy).clamp(0.0, 1.0);
    ((sx, sy), (ex, ey))
}

#[derive(Debug, Clone, PartialEq)]
pub enum PropValue {
    Literal(LiteralValue),
    TokenRef {
        category: TokenCategory,
        name: String,
        raw: String,
    },
    StyleRef {
        name: String,
        raw: String,
    },
    IconRef {
        name: String,
        raw: String,
    },
    AssetRef {
        name: String,
        raw: String,
    },
    LinearGradient(LinearGradient),
    RadialGradient(RadialGradient),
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
    /// Set on inherited copies produced by `App::with_resolved_styles`.
    pub style_origin: Option<String>,
}

impl PropEntry {
    /// Returns true when this property uses the `:fill` keyword (fills the parent on that axis).
    pub fn is_fill(&self) -> bool {
        matches!(
            &self.value,
            PropValue::Literal(LiteralValue::Keyword(kw))
                if kw.trim().trim_start_matches(':').eq_ignore_ascii_case("fill")
        )
    }

    /// Returns the percentage value when this property uses a percentage literal such as `50%`.
    pub fn percent(&self) -> Option<f64> {
        self.value.as_percent()
    }
}

impl PropValue {
    /// Returns the percentage value when this value is a percentage literal such as `50%`.
    pub fn as_percent(&self) -> Option<f64> {
        match self {
            PropValue::Literal(LiteralValue::Percent(value)) => Some(*value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForLoop {
    pub item_name: String,
    pub item_span: Span,
    pub items: Expr,
    pub key: Option<Expr>,
    pub key_span: Option<Span>,
}

/// Named conditional property overrides attached directly to a single component `ViewNode`,
/// written in `.rfl` as `(when :<name> <cond-expr> :prop val ...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewStateOverride {
    pub name: String,
    pub name_span: Span,
    pub condition: Expr,
    pub condition_raw: String,
    pub props: Vec<PropEntry>,
    pub span: Span,
    pub props_insert_offset: usize,
}

impl ViewStateOverride {
    pub fn prop(&self, name: &str) -> Option<&PropEntry> {
        self.props.iter().find(|p| p.name == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViewNode {
    pub id: Option<String>,
    pub id_span: Option<Span>,
    pub kind: ViewKind,
    pub tag_span: Span,
    pub props: Vec<PropEntry>,
    pub states: Vec<ViewStateOverride>,
    pub condition: Option<Expr>,
    pub for_loop: Option<ForLoop>,
    pub children: Vec<ViewNode>,
    pub span: Span,
    pub props_insert_offset: usize,
    /// Name of the component definition that contains this node's source.
    /// `None` for nodes written directly in a screen. The root of a component
    /// instance points at its call site, so it carries the component that
    /// contains the call, not the instantiated one.
    pub component: Option<String>,
    /// Set on the root node of an expanded component instance.
    pub instance: Option<Box<ComponentInstance>>,
    /// `(slot)` placeholder inside a component definition.
    pub is_slot: bool,
}

impl ViewNode {
    /// True when the node's source lives inside a component definition, so
    /// structural edits must happen in that definition.
    pub fn is_component_internal(&self) -> bool {
        self.component.is_some()
    }

    /// True when children cannot be inserted or reordered here because they
    /// come from a component definition.
    pub fn children_locked(&self) -> bool {
        self.component.is_some() || self.instance.is_some()
    }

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

    pub fn find_state(&self, name: &str) -> Option<&ViewStateOverride> {
        self.states.iter().find(|s| s.name == name)
    }

    pub fn animate_on(&self) -> Option<(&str, &str)> {
        let prop = self.prop("animate-on")?;
        match &prop.value {
            PropValue::Literal(LiteralValue::Keyword(raw)) => parse_animation_trigger_keyword(raw),
            _ => None,
        }
    }
}

/// Strips synthetic branch suffixes added during state lowering (e.g. `"btn__state_0"` -> `"btn"`).
pub fn strip_state_branch_suffix(id: &str) -> &str {
    let mut current = id;
    loop {
        if let Some((prefix, suffix)) = current.rsplit_once("__state_")
            && !prefix.is_empty()
            && !suffix.is_empty()
            && suffix.bytes().all(|b| b.is_ascii_digit())
        {
            current = prefix;
            continue;
        }
        if let Some((prefix, suffix)) = current.rsplit_once("__s")
            && !prefix.is_empty()
            && !suffix.is_empty()
            && suffix.bytes().all(|b| b.is_ascii_digit())
        {
            current = prefix;
            continue;
        }
        return current;
    }
}

pub fn parse_animation_trigger_keyword(raw: &str) -> Option<(&str, &str)> {
    let trimmed = raw.trim().trim_start_matches(':');
    let (event, source_id) = trimmed.split_once('/')?;
    let event = event.trim();
    let source_id = source_id.trim();
    if event.is_empty() || source_id.is_empty() {
        return None;
    }
    Some((event, source_id))
}

pub fn collect_animation_trigger_targets(
    node: &ViewNode,
    event: &str,
    source_id: &str,
) -> Vec<String> {
    let canonical_source = strip_state_branch_suffix(source_id);
    fn visit(node: &ViewNode, event: &str, canonical_source: &str, out: &mut Vec<String>) {
        if let Some(id) = node.id.as_deref() {
            let matches_base = node
                .animate_on()
                .is_some_and(|(ev, src)| ev == event && src == canonical_source);
            let matches_state = node.states.iter().any(|st| {
                st.prop("animate-on").is_some_and(|prop| match &prop.value {
                    PropValue::Literal(LiteralValue::Keyword(raw)) => {
                        parse_animation_trigger_keyword(raw)
                            .is_some_and(|(ev, src)| ev == event && src == canonical_source)
                    }
                    _ => false,
                })
            });
            if matches_base || matches_state {
                out.push(id.to_string());
            }
        }
        for child in &node.children {
            visit(child, event, canonical_source, out);
        }
    }
    let mut out = Vec::new();
    visit(node, event, canonical_source, &mut out);
    out
}

pub fn view_has_animation_trigger(node: &ViewNode) -> bool {
    node.animate_on().is_some()
        || node.states.iter().any(|s| s.prop("animate-on").is_some())
        || node.children.iter().any(view_has_animation_trigger)
}

pub fn view_has_animation_trigger_event(node: &ViewNode, event: &str) -> bool {
    node.animate_on()
        .is_some_and(|(trigger_event, _)| trigger_event == event)
        || node.states.iter().any(|s| {
            s.prop("animate-on").is_some_and(|prop| match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(raw)) => {
                    parse_animation_trigger_keyword(raw)
                        .is_some_and(|(trigger_event, _)| trigger_event == event)
                }
                _ => false,
            })
        })
        || node
            .children
            .iter()
            .any(|child| view_has_animation_trigger_event(child, event))
}

pub fn screen_has_animation_trigger(screen: &Screen) -> bool {
    view_has_animation_trigger(&screen.view)
}

pub fn parse_app(source: &str) -> Result<App, ParseError> {
    let root = parse_sexpr(source)?;
    parse_app_from_sexpr(source, &root)
}

/// Parses only the `(styles ...)` declarations of an app source without
/// resolving component imports or parsing screens. Useful for tools that need
/// style metadata while a project has imported component files.
pub fn parse_styles_from_source(source: &str) -> Result<Vec<StyleDef>, ParseError> {
    let root = parse_sexpr(source)?;
    let items = root.as_list().ok_or_else(|| {
        ParseError::ast(source, "top-level form must be a list (app ...)", root.span)
    })?;
    if items.len() < 2 || items[0].as_symbol() != Some("app") {
        return Err(ParseError::ast(
            source,
            "top-level form must start with (app <Name> ...)",
            root.span,
        ));
    }
    let mut styles = Vec::new();
    for section in &items[2..] {
        if let Some(items) = section.as_list()
            && items.first().and_then(SExpr::as_symbol) == Some("styles")
        {
            styles.extend(parse_styles(source, section)?);
        }
    }
    Ok(styles)
}

pub fn parse_screen_standalone(source: &str) -> Result<Screen, ParseError> {
    let root = parse_sexpr(source)?;
    let components = HashMap::new();
    parse_screen(source, &root, &ViewCtx::new(&components))
}

fn parse_app_from_sexpr(source: &str, expr: &SExpr) -> Result<App, ParseError> {
    parse_app_from_sexpr_with_components(source, expr, &[])
}

pub(crate) fn parse_app_from_sexpr_with_components(
    source: &str,
    expr: &SExpr,
    external_components: &[SExpr],
) -> Result<App, ParseError> {
    let items = expr.as_list().ok_or_else(|| {
        ParseError::ast(source, "top-level form must be a list (app ...)", expr.span)
    })?;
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
    let mut assets = Vec::new();
    let mut assets_span = None;
    let mut tokens = Tokens::default();
    let mut styles = Vec::new();
    let mut records = Vec::new();
    let mut enums = Vec::new();
    let mut functions = Vec::new();
    let mut states = Vec::new();
    let mut derived = Vec::new();
    let mut actions = Vec::new();
    let mut screen_exprs: Vec<&SExpr> = Vec::new();
    let mut component_exprs: Vec<&SExpr> = Vec::new();
    let mut imports = Vec::new();

    for section in &items[2..] {
        let sec_items = section
            .as_list()
            .ok_or_else(|| ParseError::ast(source, "app section must be a list", section.span))?;
        let head = sec_items
            .first()
            .and_then(SExpr::as_symbol)
            .ok_or_else(|| ParseError::ast(source, "expected section tag", section.span))?;
        match head {
            "import" => {
                imports.push(parse_import(source, section)?);
            }
            "capabilities" => {
                for cap_expr in &sec_items[1..] {
                    capabilities.push(parse_capability(source, cap_expr)?);
                }
            }
            "assets" => {
                assets_span = Some(section.span);
                assets.extend(parse_assets(source, section)?);
            }
            "tokens" => {
                tokens = parse_tokens(source, section)?;
            }
            "styles" => {
                styles.extend(parse_styles(source, section)?);
            }
            "record" => {
                records.push(parse_record_decl(source, section)?);
            }
            "enum" => {
                enums.push(parse_enum_decl(source, section)?);
            }
            "fn" => {
                functions.push(parse_fn_decl(source, section)?);
            }
            "state" => {
                states.push(parse_state(source, section)?);
            }
            "derived" => {
                derived.push(parse_derived(source, section)?);
            }
            "action" => {
                actions.push(parse_action(source, section)?);
            }
            "screen" => {
                screen_exprs.push(section);
            }
            "component" => {
                component_exprs.push(section);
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

    component_exprs.extend(external_components.iter());
    let components = crate::component::parse_components(source, &component_exprs)?;
    let component_map: HashMap<String, ComponentDecl> = components
        .iter()
        .map(|c| (c.name.clone(), c.clone()))
        .collect();
    let ctx = ViewCtx::new(&component_map);
    let mut screens = Vec::with_capacity(screen_exprs.len());
    for section in screen_exprs {
        screens.push(parse_screen(source, section, &ctx)?);
    }

    if screens.is_empty() {
        return Err(ParseError::ast(
            source,
            "app must define at least one (screen ...)",
            expr.span,
        ));
    }

    if capabilities.iter().any(|cap| cap.name.starts_with("http/")) {
        records.extend(builtin_http_records(expr.span));
        enums.extend(builtin_http_enums(expr.span));
    }

    Ok(App {
        name,
        name_span,
        imports,
        capabilities,
        assets,
        assets_span,
        tokens,
        styles,
        records,
        enums,
        functions,
        states,
        derived,
        actions,
        components,
        screens,
        span: expr.span,
    })
}

pub(crate) fn parse_import(source: &str, expr: &SExpr) -> Result<ImportDecl, ParseError> {
    let items = expr.as_list().ok_or_else(|| {
        ParseError::ast(
            source,
            "import entry must be (import \"<path>\")",
            expr.span,
        )
    })?;
    if items.len() != 2 || items[0].as_symbol() != Some("import") {
        return Err(ParseError::ast(
            source,
            "import entry must have form (import \"<path>\")",
            expr.span,
        ));
    }
    let path = items[1]
        .as_str()
        .ok_or_else(|| {
            ParseError::ast(
                source,
                "import path must be a string literal",
                items[1].span,
            )
        })?
        .to_string();
    Ok(ImportDecl {
        path,
        path_span: items[1].span,
        span: expr.span,
    })
}

fn builtin_field(name: &str, ty: ValueType, span: Span) -> RecordField {
    RecordField {
        name: name.to_string(),
        name_span: span,
        ty,
        ty_span: span,
        span,
    }
}

fn builtin_http_records(span: Span) -> Vec<RecordDecl> {
    let header = RecordDecl {
        name: "HttpHeader".to_string(),
        name_span: span,
        fields: vec![
            builtin_field("name", ValueType::String, span),
            builtin_field("value", ValueType::String, span),
        ],
        span,
    };
    let response = RecordDecl {
        name: "HttpResponse".to_string(),
        name_span: span,
        fields: vec![
            builtin_field("status", ValueType::Int, span),
            builtin_field(
                "headers",
                ValueType::List(Box::new(ValueType::Named(header.name.clone()))),
                span,
            ),
            builtin_field("body", ValueType::String, span),
        ],
        span,
    };
    vec![header, response]
}

fn builtin_http_enums(span: Span) -> Vec<EnumDecl> {
    vec![EnumDecl {
        name: "HttpError".to_string(),
        name_span: span,
        variants: vec![
            EnumVariant {
                name: "InvalidUrl".to_string(),
                name_span: span,
                payload: None,
                payload_span: None,
                span,
            },
            EnumVariant {
                name: "RequestFailed".to_string(),
                name_span: span,
                payload: Some(ValueType::String),
                payload_span: Some(span),
                span,
            },
        ],
        span,
    }]
}

fn parse_capability(source: &str, expr: &SExpr) -> Result<CapabilityDecl, ParseError> {
    let items = expr.as_list().ok_or_else(|| {
        ParseError::ast(source, "capability entry must be (use <name>)", expr.span)
    })?;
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
        let e_items = entry.as_list().ok_or_else(|| {
            ParseError::ast(source, "token definition must be a list", entry.span)
        })?;
        let head = e_items.first().and_then(SExpr::as_symbol).ok_or_else(|| {
            ParseError::ast(
                source,
                "expected token kind (color/space/radius)",
                entry.span,
            )
        })?;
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
                    .ok_or_else(|| {
                        ParseError::ast(
                            source,
                            "color token name must be a keyword like :primary",
                            e_items[1].span,
                        )
                    })?
                    .to_string();

                if e_items.len() == 3 {
                    let hex = e_items[2]
                        .as_str()
                        .ok_or_else(|| {
                            ParseError::ast(
                                source,
                                "color value must be a hex string",
                                e_items[2].span,
                            )
                        })?
                        .to_string();
                    tokens.colors.push(ColorToken {
                        name,
                        name_span: e_items[1].span,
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
                            ParseError::ast(
                                source,
                                "color hex must be a string",
                                e_items[idx + 1].span,
                            )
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
                        name_span: e_items[1].span,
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
                    .ok_or_else(|| {
                        ParseError::ast(source, "token name must be a keyword", e_items[1].span)
                    })?
                    .to_string();
                let val = e_items[2].as_f64().ok_or_else(|| {
                    ParseError::ast(source, "token value must be a number", e_items[2].span)
                })?;
                let tok = NumberToken {
                    name,
                    name_span: e_items[1].span,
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

fn parse_assets(source: &str, expr: &SExpr) -> Result<Vec<AssetDecl>, ParseError> {
    let items = expr.as_list().unwrap();
    let mut assets = Vec::new();
    for entry in &items[1..] {
        let e_items = entry.as_list().ok_or_else(|| {
            ParseError::ast(
                source,
                "asset definition must be (image :<name> \"<path>\")",
                entry.span,
            )
        })?;
        let head = e_items
            .first()
            .and_then(SExpr::as_symbol)
            .ok_or_else(|| ParseError::ast(source, "expected asset kind (image)", entry.span))?;
        let kind = match head {
            "image" => AssetKind::Image,
            other => {
                return Err(ParseError::ast(
                    source,
                    format!("unknown asset kind '{other}' (expected 'image')"),
                    e_items[0].span,
                ));
            }
        };
        if e_items.len() != 3 {
            return Err(ParseError::ast(
                source,
                "image asset definition must be (image :<name> \"<path>\")",
                entry.span,
            ));
        }
        let name = e_items[1]
            .as_keyword()
            .ok_or_else(|| {
                ParseError::ast(
                    source,
                    "asset name must be a keyword like :hero",
                    e_items[1].span,
                )
            })?
            .trim_start_matches("asset/")
            .to_string();
        let path = e_items[2]
            .as_str()
            .ok_or_else(|| {
                ParseError::ast(
                    source,
                    "asset path must be a string literal",
                    e_items[2].span,
                )
            })?
            .to_string();
        assets.push(AssetDecl {
            kind,
            name,
            name_span: e_items[1].span,
            path,
            path_span: e_items[2].span,
            span: entry.span,
        });
    }
    Ok(assets)
}

fn parse_styles(source: &str, expr: &SExpr) -> Result<Vec<StyleDef>, ParseError> {
    let items = expr.as_list().unwrap();
    let mut styles = Vec::new();
    for entry in &items[1..] {
        let e_items = entry.as_list().ok_or_else(|| {
            ParseError::ast(source, "style definition must be a list", entry.span)
        })?;
        if e_items.len() < 2 || e_items[0].as_symbol() != Some("style") {
            return Err(ParseError::ast(
                source,
                "style definition must have form (style :<name> :prop value ...)",
                entry.span,
            ));
        }
        let name = e_items[1]
            .as_keyword()
            .ok_or_else(|| {
                ParseError::ast(
                    source,
                    "style name must be a keyword like :subtitle",
                    e_items[1].span,
                )
            })?
            .trim_start_matches("style/")
            .to_string();
        let name_span = e_items[1].span;
        let mut props = Vec::new();
        let mut props_insert_offset = name_span.end;
        let mut idx = 2;
        while idx < e_items.len() {
            let prop_name = e_items[idx].as_keyword().ok_or_else(|| {
                ParseError::ast(
                    source,
                    "style property must start with a keyword like :font",
                    e_items[idx].span,
                )
            })?;
            if idx + 1 >= e_items.len() {
                return Err(ParseError::ast(
                    source,
                    format!("style property ':{prop_name}' is missing a value"),
                    e_items[idx].span,
                ));
            }
            let key_span = e_items[idx].span;
            let val_sexpr = &e_items[idx + 1];
            let value_span = val_sexpr.span;
            props_insert_offset = value_span.end;
            let value = parse_prop_value(source, prop_name, val_sexpr)?;
            props.push(PropEntry {
                name: prop_name.to_string(),
                key_span,
                value_span,
                full_span: Span::new(key_span.start, value_span.end),
                value,
                style_origin: None,
            });
            idx += 2;
        }
        styles.push(StyleDef {
            name,
            name_span,
            props,
            span: entry.span,
            props_insert_offset,
        });
    }
    Ok(styles)
}

fn apply_styles_to_props(styles: &HashMap<String, StyleDef>, props: &mut Vec<PropEntry>) {
    let style_name = props.iter().find_map(|prop| {
        if prop.name == "style" {
            match &prop.value {
                PropValue::StyleRef { name, .. } => Some(name.clone()),
                _ => None,
            }
        } else {
            None
        }
    });
    if let Some(style_name) = style_name
        && let Some(style) = styles.get(&style_name)
    {
        let existing: HashSet<String> = props.iter().map(|prop| prop.name.clone()).collect();
        for style_prop in &style.props {
            if !existing.contains(&style_prop.name) {
                let mut inherited = style_prop.clone();
                inherited.style_origin = Some(style_name.clone());
                props.push(inherited);
            }
        }
    }
}

fn apply_styles_to_node(styles: &HashMap<String, StyleDef>, node: &mut ViewNode) {
    apply_styles_to_props(styles, &mut node.props);
    for state in &mut node.states {
        apply_styles_to_props(styles, &mut state.props);
    }
    for child in &mut node.children {
        apply_styles_to_node(styles, child);
    }
}

fn lower_view_states(
    node: &ViewNode,
    animated_expansions: &mut HashMap<String, Vec<String>>,
) -> ViewNode {
    let lowered_children: Vec<ViewNode> = node
        .children
        .iter()
        .map(|child| lower_view_states(child, animated_expansions))
        .collect();

    if node.states.is_empty()
        || node
            .states
            .iter()
            .any(|s| expr_uses_interaction_query(&s.condition))
    {
        let mut out = node.clone();
        out.children = lowered_children;
        return out;
    }

    let base_id = node
        .id
        .clone()
        .unwrap_or_else(|| node.kind.as_str().to_string());
    let mut base_template = node.clone();
    base_template.children = lowered_children;

    let mut branch_counter = 0usize;
    let mut if_counter = 0usize;
    let mut known_true: Vec<Expr> = Vec::new();
    let mut known_false: Vec<Expr> = Vec::new();
    let mut active_indices: Vec<usize> = Vec::new();
    let mut leaf_ids: Vec<String> = Vec::new();
    let mut any_leaf_animated = false;

    #[allow(clippy::too_many_arguments)]
    fn build_branch(
        template: &ViewNode,
        base_id: &str,
        idx: usize,
        known_true: &mut Vec<Expr>,
        known_false: &mut Vec<Expr>,
        active_indices: &mut Vec<usize>,
        branch_counter: &mut usize,
        if_counter: &mut usize,
        leaf_ids: &mut Vec<String>,
        any_leaf_animated: &mut bool,
        animated_expansions: &mut HashMap<String, Vec<String>>,
    ) -> ViewNode {
        if idx >= template.states.len() {
            let branch_idx = *branch_counter;
            *branch_counter += 1;
            let mut merged_props = template.props.clone();
            for &state_idx in active_indices.iter() {
                for override_prop in &template.states[state_idx].props {
                    if let Some(existing) = merged_props
                        .iter_mut()
                        .find(|p| p.name == override_prop.name)
                    {
                        *existing = override_prop.clone();
                    } else {
                        merged_props.push(override_prop.clone());
                    }
                }
            }
            let branch_id = format!("{base_id}__state_{branch_idx}");
            if merged_props.iter().any(|p| p.name == "animate") {
                *any_leaf_animated = true;
            }
            leaf_ids.push(branch_id.clone());
            let mut children = template.children.clone();
            if !children.is_empty() {
                let suffix = format!("__s{branch_idx}");
                for child in &mut children {
                    suffix_node_ids(child, &suffix, animated_expansions);
                }
            }
            return ViewNode {
                id: Some(branch_id),
                id_span: template.id_span,
                kind: template.kind,
                tag_span: template.tag_span,
                props: merged_props,
                states: Vec::new(),
                condition: template.condition.clone(),
                for_loop: template.for_loop.clone(),
                children,
                span: template.span,
                props_insert_offset: template.props_insert_offset,
                component: template.component.clone(),
                instance: template.instance.clone(),
                is_slot: template.is_slot,
            };
        }

        let cond = &template.states[idx].condition;
        match static_cond_truth(cond, known_true, known_false) {
            Some(true) => {
                active_indices.push(idx);
                let res = build_branch(
                    template,
                    base_id,
                    idx + 1,
                    known_true,
                    known_false,
                    active_indices,
                    branch_counter,
                    if_counter,
                    leaf_ids,
                    any_leaf_animated,
                    animated_expansions,
                );
                active_indices.pop();
                res
            }
            Some(false) => build_branch(
                template,
                base_id,
                idx + 1,
                known_true,
                known_false,
                active_indices,
                branch_counter,
                if_counter,
                leaf_ids,
                any_leaf_animated,
                animated_expansions,
            ),
            None => {
                let if_idx = *if_counter;
                *if_counter += 1;

                known_true.push(cond.clone());
                active_indices.push(idx);
                let then_node = build_branch(
                    template,
                    base_id,
                    idx + 1,
                    known_true,
                    known_false,
                    active_indices,
                    branch_counter,
                    if_counter,
                    leaf_ids,
                    any_leaf_animated,
                    animated_expansions,
                );
                active_indices.pop();
                known_true.pop();

                known_false.push(cond.clone());
                let else_node = build_branch(
                    template,
                    base_id,
                    idx + 1,
                    known_true,
                    known_false,
                    active_indices,
                    branch_counter,
                    if_counter,
                    leaf_ids,
                    any_leaf_animated,
                    animated_expansions,
                );
                known_false.pop();

                ViewNode {
                    id: Some(format!("{base_id}__state_if_{if_idx}")),
                    id_span: template.id_span,
                    kind: ViewKind::If,
                    tag_span: template.tag_span,
                    props: Vec::new(),
                    states: Vec::new(),
                    condition: Some(cond.clone()),
                    for_loop: None,
                    children: vec![then_node, else_node],
                    span: template.span,
                    props_insert_offset: template.props_insert_offset,
                    component: template.component.clone(),
                    instance: None,
                    is_slot: false,
                }
            }
        }
    }

    let lowered = build_branch(
        &base_template,
        &base_id,
        0,
        &mut known_true,
        &mut known_false,
        &mut active_indices,
        &mut branch_counter,
        &mut if_counter,
        &mut leaf_ids,
        &mut any_leaf_animated,
        animated_expansions,
    );

    if any_leaf_animated && !leaf_ids.is_empty() {
        animated_expansions
            .entry(base_id)
            .or_default()
            .extend(leaf_ids);
    }

    lowered
}

fn suffix_node_ids(
    node: &mut ViewNode,
    suffix: &str,
    animated_expansions: &mut HashMap<String, Vec<String>>,
) {
    if let Some(old_id) = node.id.clone() {
        let new_id = format!("{old_id}{suffix}");
        if node.prop("animate").is_some() {
            let canonical = strip_state_branch_suffix(&old_id).to_string();
            let entry = animated_expansions.entry(canonical).or_default();
            if !entry.contains(&new_id) {
                entry.push(new_id.clone());
            }
        }
        node.id = Some(new_id);
    }
    for child in &mut node.children {
        suffix_node_ids(child, suffix, animated_expansions);
    }
}

fn expand_animate_stmt(stmt: &Stmt, expansions: &HashMap<String, Vec<String>>) -> Stmt {
    match stmt {
        Stmt::Animate {
            node_id,
            node_id_span,
            span,
        } => {
            if let Some(targets) = expansions.get(node_id)
                && !targets.is_empty()
            {
                if targets.len() == 1 {
                    return Stmt::Animate {
                        node_id: targets[0].clone(),
                        node_id_span: *node_id_span,
                        span: *span,
                    };
                }
                return Stmt::Do {
                    stmts: targets
                        .iter()
                        .map(|target| Stmt::Animate {
                            node_id: target.clone(),
                            node_id_span: *node_id_span,
                            span: *span,
                        })
                        .collect(),
                    span: *span,
                };
            }
            stmt.clone()
        }
        Stmt::Do { stmts, span } => Stmt::Do {
            stmts: stmts
                .iter()
                .map(|s| expand_animate_stmt(s, expansions))
                .collect(),
            span: *span,
        },
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            span,
        } => Stmt::If {
            cond: cond.clone(),
            then_branch: Box::new(expand_animate_stmt(then_branch, expansions)),
            else_branch: else_branch
                .as_deref()
                .map(|b| Box::new(expand_animate_stmt(b, expansions))),
            span: *span,
        },
        Stmt::Let {
            bindings,
            body,
            span,
        } => Stmt::Let {
            bindings: bindings.clone(),
            body: Box::new(expand_animate_stmt(body, expansions)),
            span: *span,
        },
        Stmt::Match {
            scrutinee,
            arms,
            span,
        } => Stmt::Match {
            scrutinee: scrutinee.clone(),
            arms: arms
                .iter()
                .map(|arm| StmtMatchArm {
                    pattern: arm.pattern.clone(),
                    body: expand_animate_stmt(&arm.body, expansions),
                    span: arm.span,
                })
                .collect(),
            span: *span,
        },
        Stmt::Set { .. }
        | Stmt::Await { .. }
        | Stmt::Navigate { .. }
        | Stmt::Replace { .. }
        | Stmt::Back { .. }
        | Stmt::Expr(_) => stmt.clone(),
    }
}

fn static_cond_truth(cond: &Expr, known_true: &[Expr], known_false: &[Expr]) -> Option<bool> {
    if let Expr::Bool(b, _) = cond {
        return Some(*b);
    }
    if known_true.iter().any(|e| expr_structurally_eq(e, cond)) {
        return Some(true);
    }
    if known_false.iter().any(|e| expr_structurally_eq(e, cond)) {
        return Some(false);
    }
    if let Expr::Unary {
        op: UnaryOp::Not,
        expr: inner,
        ..
    } = cond
    {
        if known_true.iter().any(|e| expr_structurally_eq(e, inner)) {
            return Some(false);
        }
        if known_false.iter().any(|e| expr_structurally_eq(e, inner)) {
            return Some(true);
        }
    }
    for kt in known_true {
        if let Expr::Unary {
            op: UnaryOp::Not,
            expr: inner,
            ..
        } = kt
            && expr_structurally_eq(inner, cond)
        {
            return Some(false);
        }
        if eq_contradicts(kt, cond) {
            return Some(false);
        }
    }
    None
}

fn eq_contradicts(a: &Expr, b: &Expr) -> bool {
    let (Some((a_target, a_const)), Some((b_target, b_const))) =
        (extract_eq_const(a), extract_eq_const(b))
    else {
        return false;
    };
    expr_structurally_eq(a_target, b_target) && !expr_structurally_eq(a_const, b_const)
}

fn extract_eq_const(expr: &Expr) -> Option<(&Expr, &Expr)> {
    let Expr::Binary {
        op: BinaryOp::Eq,
        left,
        right,
        ..
    } = expr
    else {
        return None;
    };
    if is_constant_tag_expr(right) && !is_constant_tag_expr(left) {
        Some((left, right))
    } else if is_constant_tag_expr(left) && !is_constant_tag_expr(right) {
        Some((right, left))
    } else {
        None
    }
}

fn is_constant_tag_expr(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Int(_, _)
            | Expr::Bool(_, _)
            | Expr::Str(_, _)
            | Expr::EnumConstruct { payload: None, .. }
    )
}

fn expr_structurally_eq(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::Int(x, _), Expr::Int(y, _)) => x == y,
        (Expr::Float(x, _), Expr::Float(y, _)) => x.to_bits() == y.to_bits(),
        (Expr::Bool(x, _), Expr::Bool(y, _)) => x == y,
        (Expr::Str(x, _), Expr::Str(y, _)) => x == y,
        (Expr::Var(x, _), Expr::Var(y, _)) => x == y,
        (
            Expr::FieldAccess {
                target: t1,
                field: f1,
                ..
            },
            Expr::FieldAccess {
                target: t2,
                field: f2,
                ..
            },
        ) => f1 == f2 && expr_structurally_eq(t1, t2),
        (
            Expr::EnumConstruct {
                enum_name: e1,
                variant: v1,
                payload: p1,
                ..
            },
            Expr::EnumConstruct {
                enum_name: e2,
                variant: v2,
                payload: p2,
                ..
            },
        ) => {
            e1 == e2
                && v1 == v2
                && match (p1, p2) {
                    (None, None) => true,
                    (Some(a), Some(b)) => expr_structurally_eq(a, b),
                    _ => false,
                }
        }
        (
            Expr::Unary {
                op: o1, expr: e1, ..
            },
            Expr::Unary {
                op: o2, expr: e2, ..
            },
        ) => o1 == o2 && expr_structurally_eq(e1, e2),
        (
            Expr::Binary {
                op: o1,
                left: l1,
                right: r1,
                ..
            },
            Expr::Binary {
                op: o2,
                left: l2,
                right: r2,
                ..
            },
        ) => o1 == o2 && expr_structurally_eq(l1, l2) && expr_structurally_eq(r1, r2),
        _ => false,
    }
}

fn parse_record_decl(source: &str, expr: &SExpr) -> Result<RecordDecl, ParseError> {
    let items = expr.as_list().unwrap();
    if items.len() < 3 {
        return Err(ParseError::ast(
            source,
            "record declaration must be (record <Name> (<field> <Type>) ...)",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "record name must be a symbol", items[1].span))?
        .to_string();
    let name_span = items[1].span;

    let mut fields = Vec::new();
    for field_expr in &items[2..] {
        let f_items = field_expr.as_list().ok_or_else(|| {
            ParseError::ast(
                source,
                "record field must be (<name> <Type>)",
                field_expr.span,
            )
        })?;
        if f_items.len() != 2 {
            return Err(ParseError::ast(
                source,
                "record field must be (<name> <Type>)",
                field_expr.span,
            ));
        }
        let field_name = f_items[0]
            .as_symbol()
            .or_else(|| f_items[0].as_keyword())
            .ok_or_else(|| {
                ParseError::ast(
                    source,
                    "record field name must be a symbol",
                    f_items[0].span,
                )
            })?
            .to_string();
        let ty = parse_type(source, &f_items[1])?;
        fields.push(RecordField {
            name: field_name,
            name_span: f_items[0].span,
            ty,
            ty_span: f_items[1].span,
            span: field_expr.span,
        });
    }

    Ok(RecordDecl {
        name,
        name_span,
        fields,
        span: expr.span,
    })
}

fn parse_enum_decl(source: &str, expr: &SExpr) -> Result<EnumDecl, ParseError> {
    let items = expr.as_list().unwrap();
    if items.len() < 3 {
        return Err(ParseError::ast(
            source,
            "enum declaration must be (enum <Name> <Variant> ...)",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "enum name must be a symbol", items[1].span))?
        .to_string();
    let name_span = items[1].span;

    let mut variants = Vec::new();
    for var_expr in &items[2..] {
        match &var_expr.kind {
            SExprKind::Symbol(vname) => {
                variants.push(EnumVariant {
                    name: vname.clone(),
                    name_span: var_expr.span,
                    payload: None,
                    payload_span: None,
                    span: var_expr.span,
                });
            }
            SExprKind::List(v_items) => {
                if v_items.len() != 1 && v_items.len() != 2 {
                    return Err(ParseError::ast(
                        source,
                        "enum variant must be <Variant> or (<Variant> <PayloadType>)",
                        var_expr.span,
                    ));
                }
                let vname = v_items[0]
                    .as_symbol()
                    .ok_or_else(|| {
                        ParseError::ast(
                            source,
                            "enum variant name must be a symbol",
                            v_items[0].span,
                        )
                    })?
                    .to_string();
                let (payload, payload_span) = if v_items.len() == 2 {
                    (
                        Some(parse_type(source, &v_items[1])?),
                        Some(v_items[1].span),
                    )
                } else {
                    (None, None)
                };
                variants.push(EnumVariant {
                    name: vname,
                    name_span: v_items[0].span,
                    payload,
                    payload_span,
                    span: var_expr.span,
                });
            }
            _ => {
                return Err(ParseError::ast(
                    source,
                    "enum variant must be <Variant> or (<Variant> <PayloadType>)",
                    var_expr.span,
                ));
            }
        }
    }

    Ok(EnumDecl {
        name,
        name_span,
        variants,
        span: expr.span,
    })
}

fn parse_fn_decl(source: &str, expr: &SExpr) -> Result<FnDecl, ParseError> {
    let items = expr.as_list().unwrap();
    if items.len() != 5 {
        return Err(ParseError::ast(
            source,
            "pure function declaration must be (fn <name> [<param> <Type> ...] <ReturnType> <expr>)",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "function name must be a symbol", items[1].span))?
        .to_string();
    let name_span = items[1].span;

    let param_vec = items[2].as_vector().ok_or_else(|| {
        ParseError::ast(
            source,
            "pure function parameters must be a vector [<name> <Type> ...]",
            items[2].span,
        )
    })?;
    if !param_vec.len().is_multiple_of(2) {
        return Err(ParseError::ast(
            source,
            "every pure function parameter must have an explicit type annotation: [<name> <Type> ...]",
            items[2].span,
        ));
    }

    let mut params = Vec::with_capacity(param_vec.len() / 2);
    let mut i = 0;
    while i < param_vec.len() {
        let p_name = param_vec[i]
            .as_symbol()
            .ok_or_else(|| {
                ParseError::ast(source, "parameter name must be a symbol", param_vec[i].span)
            })?
            .to_string();
        let p_ty = parse_type(source, &param_vec[i + 1])?;
        params.push(FnParam {
            name: p_name,
            name_span: param_vec[i].span,
            ty: p_ty,
            ty_span: param_vec[i + 1].span,
            span: Span::new(param_vec[i].span.start, param_vec[i + 1].span.end),
        });
        i += 2;
    }

    let ret_ty = parse_type(source, &items[3])?;
    let ret_ty_span = items[3].span;
    let body = parse_expr(source, &items[4])?;

    Ok(FnDecl {
        name,
        name_span,
        params,
        ret_ty,
        ret_ty_span,
        body,
        span: expr.span,
    })
}

fn parse_typed_params(
    source: &str,
    expr: &SExpr,
    context: &str,
) -> Result<Vec<FnParam>, ParseError> {
    let param_vec = expr.as_vector().ok_or_else(|| {
        ParseError::ast(
            source,
            format!("{context} parameters must be a vector [<name> <Type> ...]"),
            expr.span,
        )
    })?;
    if !param_vec.len().is_multiple_of(2) {
        return Err(ParseError::ast(
            source,
            format!(
                "every {context} parameter must have an explicit type annotation: [<name> <Type> ...]"
            ),
            expr.span,
        ));
    }

    let mut params = Vec::with_capacity(param_vec.len() / 2);
    let mut i = 0;
    while i < param_vec.len() {
        let p_name = param_vec[i]
            .as_symbol()
            .ok_or_else(|| {
                ParseError::ast(source, "parameter name must be a symbol", param_vec[i].span)
            })?
            .to_string();
        let p_ty = parse_type(source, &param_vec[i + 1])?;
        params.push(FnParam {
            name: p_name,
            name_span: param_vec[i].span,
            ty: p_ty,
            ty_span: param_vec[i + 1].span,
            span: Span::new(param_vec[i].span.start, param_vec[i + 1].span.end),
        });
        i += 2;
    }
    Ok(params)
}

fn parse_screen(source: &str, expr: &SExpr, ctx: &ViewCtx) -> Result<Screen, ParseError> {
    let items = expr
        .as_list()
        .ok_or_else(|| ParseError::ast(source, "screen must be a list", expr.span))?;
    if items.len() < 3 || items[0].as_symbol() != Some("screen") {
        return Err(ParseError::ast(
            source,
            "screen must have form (screen <Name> [<param> <Type> ...] ... (view ...))",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "screen name must be a symbol", items[1].span))?
        .to_string();
    let name_span = items[1].span;

    let (params, body_items) = if items[2].as_vector().is_some() {
        (
            parse_typed_params(source, &items[2], "screen")?,
            &items[3..],
        )
    } else {
        (Vec::new(), &items[2..])
    };

    let mut states = Vec::new();
    let mut derived = Vec::new();
    let mut functions = Vec::new();
    let mut actions = Vec::new();
    let mut ticks = Vec::new();
    let mut on_appear = Vec::new();
    let mut on_disappear = Vec::new();
    let mut on_change = Vec::new();
    let mut view: Option<ViewNode> = None;

    for item in body_items {
        let sub = item.as_list().ok_or_else(|| {
            ParseError::ast(source, "screen body entry must be a list", item.span)
        })?;
        let head = sub.first().and_then(SExpr::as_symbol).ok_or_else(|| {
            ParseError::ast(
                source,
                "expected state/fn/action/on-tick/on-appear/on-disappear/on-change/view",
                item.span,
            )
        })?;
        match head {
            "state" => states.push(parse_state(source, item)?),
            "derived" => derived.push(parse_derived(source, item)?),
            "fn" => functions.push(parse_fn_decl(source, item)?),
            "action" => actions.push(parse_action(source, item)?),
            "on-tick" => ticks.push(parse_tick(source, item)?),
            "on-appear" => on_appear.push(parse_screen_hook(source, item, ScreenHookKind::Appear)?),
            "on-disappear" => {
                on_disappear.push(parse_screen_hook(source, item, ScreenHookKind::Disappear)?)
            }
            "on-change" => on_change.push(parse_screen_change_hook(source, item)?),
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
                view = Some(parse_view_node(source, &sub[1], ctx)?);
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
        params,
        states,
        derived,
        functions,
        actions,
        ticks,
        on_appear,
        on_disappear,
        on_change,
        view,
        span: expr.span,
    })
}

fn parse_screen_change_hook(
    source: &str,
    expr: &SExpr,
) -> Result<ScreenChangeHookDecl, ParseError> {
    let items = expr.as_list().unwrap();
    if items.len() != 3 {
        return Err(ParseError::ast(
            source,
            "on-change must have form (on-change <expr> (call <action> ...))",
            expr.span,
        ));
    }
    let watch = parse_expr(source, &items[1])?;
    let call_sexpr = &items[2];
    let call_items = call_sexpr.as_list().ok_or_else(|| {
        ParseError::ast(
            source,
            "on-change action must be (call <action> ...)",
            call_sexpr.span,
        )
    })?;
    if call_items.len() < 2 || call_items[0].as_symbol() != Some("call") {
        return Err(ParseError::ast(
            source,
            "on-change action must be (call <action> ...)",
            call_sexpr.span,
        ));
    }
    let action = call_items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "action name must be a symbol", call_items[1].span))?
        .to_string();
    let mut args = Vec::with_capacity(call_items.len().saturating_sub(2));
    for arg in &call_items[2..] {
        args.push(parse_expr(source, arg)?);
    }
    Ok(ScreenChangeHookDecl {
        watch,
        action,
        args,
        call_span: call_sexpr.span,
        span: expr.span,
    })
}

fn parse_screen_hook(
    source: &str,
    expr: &SExpr,
    kind: ScreenHookKind,
) -> Result<ScreenHookDecl, ParseError> {
    let form = kind.form_name();
    let items = expr.as_list().unwrap();
    if items.len() != 2 {
        return Err(ParseError::ast(
            source,
            format!("{form} must have form ({form} (call <action> ...))"),
            expr.span,
        ));
    }
    let call_sexpr = &items[1];
    let call_items = call_sexpr.as_list().ok_or_else(|| {
        ParseError::ast(
            source,
            format!("{form} action must be (call <action> ...)"),
            call_sexpr.span,
        )
    })?;
    if call_items.len() < 2 || call_items[0].as_symbol() != Some("call") {
        return Err(ParseError::ast(
            source,
            format!("{form} action must be (call <action> ...)"),
            call_sexpr.span,
        ));
    }
    let action = call_items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "action name must be a symbol", call_items[1].span))?
        .to_string();
    let mut args = Vec::with_capacity(call_items.len().saturating_sub(2));
    for arg in &call_items[2..] {
        args.push(parse_expr(source, arg)?);
    }
    Ok(ScreenHookDecl {
        action,
        args,
        call_span: call_sexpr.span,
        span: expr.span,
    })
}

fn parse_tick(source: &str, expr: &SExpr) -> Result<TickDecl, ParseError> {
    let items = expr.as_list().unwrap();
    if items.len() < 4 {
        return Err(ParseError::ast(
            source,
            "on-tick must have form (on-tick (:every|:once) <ms> [:when <bool-expr>] [:key <expr>] (call <action> ...))",
            expr.span,
        ));
    }

    let mut schedule: Option<(TickMode, f64, Span)> = None;
    let mut when: Option<Expr> = None;
    let mut key: Option<Expr> = None;
    let mut idx = 1;
    while idx < items.len() {
        let Some(kw) = items[idx].as_keyword() else {
            break;
        };
        if idx + 1 >= items.len() {
            return Err(ParseError::ast(
                source,
                format!("on-tick option ':{kw}' is missing a value"),
                items[idx].span,
            ));
        }
        let val = &items[idx + 1];
        match kw {
            "every" | "once" => {
                let mode = if kw == "every" {
                    TickMode::Every
                } else {
                    TickMode::Once
                };
                if let Some((prev_mode, _, _)) = schedule {
                    let msg = if prev_mode == mode {
                        format!("duplicate ':{kw}' in on-tick")
                    } else {
                        "on-tick cannot specify both ':every' and ':once'".to_string()
                    };
                    return Err(ParseError::ast(source, msg, items[idx].span));
                }
                let ms = val.as_f64().ok_or_else(|| {
                    ParseError::ast(
                        source,
                        format!("on-tick ':{kw}' must be a number in milliseconds"),
                        val.span,
                    )
                })?;
                schedule = Some((mode, ms, val.span));
            }
            "when" => {
                if when.is_some() {
                    return Err(ParseError::ast(
                        source,
                        "duplicate ':when' in on-tick",
                        items[idx].span,
                    ));
                }
                when = Some(parse_expr(source, val)?);
            }
            "key" => {
                if key.is_some() {
                    return Err(ParseError::ast(
                        source,
                        "duplicate ':key' in on-tick",
                        items[idx].span,
                    ));
                }
                key = Some(parse_expr(source, val)?);
            }
            other => {
                return Err(ParseError::ast(
                    source,
                    format!(
                        "unknown on-tick option ':{other}' (expected :every, :once, :when, or :key)"
                    ),
                    items[idx].span,
                ));
            }
        }
        idx += 2;
    }

    let (mode, interval_ms, interval_span) = schedule.ok_or_else(|| {
        ParseError::ast(
            source,
            "on-tick requires ':every <ms>' or ':once <ms>'",
            expr.span,
        )
    })?;

    let remaining = &items[idx..];
    if remaining.len() != 1 {
        return Err(ParseError::ast(
            source,
            "on-tick must end with exactly one (call <action> ...) expression",
            expr.span,
        ));
    }

    let call_sexpr = &remaining[0];
    let call_items = call_sexpr.as_list().ok_or_else(|| {
        ParseError::ast(
            source,
            "on-tick action must be (call <action> ...)",
            call_sexpr.span,
        )
    })?;
    if call_items.len() < 2 || call_items[0].as_symbol() != Some("call") {
        return Err(ParseError::ast(
            source,
            "on-tick action must be (call <action> ...)",
            call_sexpr.span,
        ));
    }
    let action = call_items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "action name must be a symbol", call_items[1].span))?
        .to_string();
    let mut args = Vec::with_capacity(call_items.len().saturating_sub(2));
    for arg in &call_items[2..] {
        args.push(parse_expr(source, arg)?);
    }

    Ok(TickDecl {
        mode,
        interval_ms,
        interval_span,
        when,
        key,
        action,
        args,
        call_span: call_sexpr.span,
        span: expr.span,
    })
}

pub(crate) fn parse_type(source: &str, expr: &SExpr) -> Result<ValueType, ParseError> {
    match &expr.kind {
        SExprKind::Keyword(kw) => match kw.as_str() {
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
        },
        SExprKind::Symbol(sym) => {
            if sym.contains('/') || matches!(sym.as_str(), "list" | "option" | "result") {
                return Err(ParseError::ast(
                    source,
                    format!("invalid type name '{sym}'"),
                    expr.span,
                ));
            }
            Ok(ValueType::Named(sym.clone()))
        }
        SExprKind::List(items) => {
            let head = items.first().and_then(SExpr::as_symbol).ok_or_else(|| {
                ParseError::ast(
                    source,
                    "compound type must be (list T), (option T), or (result T E)",
                    expr.span,
                )
            })?;
            match head {
                "list" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "list type must have form (list <Type>)",
                            expr.span,
                        ));
                    }
                    Ok(ValueType::List(Box::new(parse_type(source, &items[1])?)))
                }
                "option" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "option type must have form (option <Type>)",
                            expr.span,
                        ));
                    }
                    Ok(ValueType::Option(Box::new(parse_type(source, &items[1])?)))
                }
                "result" => {
                    if items.len() != 3 {
                        return Err(ParseError::ast(
                            source,
                            "result type must have form (result <OkType> <ErrType>)",
                            expr.span,
                        ));
                    }
                    let ok = parse_type(source, &items[1])?;
                    let err = parse_type(source, &items[2])?;
                    Ok(ValueType::Result {
                        ok: Box::new(ok),
                        err: Box::new(err),
                    })
                }
                other => Err(ParseError::ast(
                    source,
                    format!("unknown compound type '{other}' (expected list, option, or result)"),
                    items[0].span,
                )),
            }
        }
        _ => Err(ParseError::ast(
            source,
            "type annotation must be a keyword (:int/:float/:bool/:string), named type, or (list/option/result ...)",
            expr.span,
        )),
    }
}

fn looks_like_type_expr(expr: &SExpr) -> bool {
    match &expr.kind {
        SExprKind::Keyword(_) | SExprKind::List(_) => true,
        SExprKind::Symbol(s) => s.chars().next().is_some_and(|c| c.is_ascii_uppercase()),
        _ => false,
    }
}

fn parse_optional_typed_params(
    source: &str,
    param_vec: &[SExpr],
) -> Result<Vec<ParamDecl>, ParseError> {
    let mut params = Vec::new();
    let mut i = 0;
    while i < param_vec.len() {
        let p_name = param_vec[i]
            .as_symbol()
            .ok_or_else(|| {
                ParseError::ast(source, "parameter name must be a symbol", param_vec[i].span)
            })?
            .to_string();
        let start = param_vec[i].span.start;
        let mut end = param_vec[i].span.end;
        let mut ty = None;
        if i + 1 < param_vec.len() && looks_like_type_expr(&param_vec[i + 1]) {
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
    Ok(params)
}

fn parse_state(source: &str, expr: &SExpr) -> Result<StateDecl, ParseError> {
    let items = expr.as_list().unwrap();
    if items.len() != 4 {
        return Err(ParseError::ast(
            source,
            "state declaration must be (state <name> <Type> <init>); <Type> can be :int, :float, :bool, :string, :unit, a declared record/enum name, (list T), (option T), or (result T E). Example: (state cells (list :string) [])",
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

fn parse_derived(source: &str, expr: &SExpr) -> Result<DerivedDecl, ParseError> {
    let items = expr.as_list().unwrap();
    if items.len() != 4 {
        return Err(ParseError::ast(
            source,
            "derived declaration must be (derived <name> <Type> <expr>)",
            expr.span,
        ));
    }
    let name = items[1]
        .as_symbol()
        .ok_or_else(|| ParseError::ast(source, "derived name must be a symbol", items[1].span))?
        .to_string();
    let ty = parse_type(source, &items[2])?;
    let body = parse_expr(source, &items[3])?;
    Ok(DerivedDecl {
        name,
        name_span: items[1].span,
        ty,
        expr: body,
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
    let param_vec = items[2].as_vector().ok_or_else(|| {
        ParseError::ast(
            source,
            "action parameters must be a vector [...]",
            items[2].span,
        )
    })?;
    let params = parse_optional_typed_params(source, param_vec)?;

    let body = parse_stmt_sequence(source, &items[3..])?;

    Ok(ActionDecl {
        name,
        name_span: items[1].span,
        params,
        body,
        span: expr.span,
    })
}

fn parse_stmt_sequence(source: &str, items: &[SExpr]) -> Result<Stmt, ParseError> {
    if items.len() == 1 {
        parse_stmt(source, &items[0])
    } else {
        let mut stmts = Vec::with_capacity(items.len());
        for s in items {
            stmts.push(parse_stmt(source, s)?);
        }
        let span = Span::new(items[0].span.start, items.last().unwrap().span.end);
        Ok(Stmt::Do { stmts, span })
    }
}

fn parse_let_bindings(source: &str, expr: &SExpr) -> Result<Vec<LetBinding>, ParseError> {
    let vec = expr.as_vector().ok_or_else(|| {
        ParseError::ast(
            source,
            "let bindings must be a vector [<name> <expr> ...]",
            expr.span,
        )
    })?;
    if vec.is_empty() || !vec.len().is_multiple_of(2) {
        return Err(ParseError::ast(
            source,
            "let bindings must contain one or more <name> <expr> pairs",
            expr.span,
        ));
    }
    let mut bindings = Vec::with_capacity(vec.len() / 2);
    let mut i = 0;
    while i < vec.len() {
        let name = vec[i]
            .as_symbol()
            .ok_or_else(|| {
                ParseError::ast(source, "let binding name must be a symbol", vec[i].span)
            })?
            .to_string();
        if name.contains('/') || matches!(name.as_str(), "none" | "true" | "false") {
            return Err(ParseError::ast(
                source,
                format!("invalid let binding name '{name}'"),
                vec[i].span,
            ));
        }
        let value = parse_expr(source, &vec[i + 1])?;
        bindings.push(LetBinding {
            name,
            name_span: vec[i].span,
            value,
            span: Span::new(vec[i].span.start, vec[i + 1].span.end),
        });
        i += 2;
    }
    Ok(bindings)
}

fn parse_payload_pattern(source: &str, expr: &SExpr) -> Result<PayloadPattern, ParseError> {
    let sym = expr.as_symbol().ok_or_else(|| {
        ParseError::ast(
            source,
            "pattern payload must be a variable symbol or '_'",
            expr.span,
        )
    })?;
    if sym == "_" {
        Ok(PayloadPattern::Wildcard(expr.span))
    } else if sym.contains('/') || matches!(sym, "none" | "true" | "false") {
        Err(ParseError::ast(
            source,
            format!("invalid pattern binding name '{sym}'"),
            expr.span,
        ))
    } else {
        Ok(PayloadPattern::Binding(sym.to_string(), expr.span))
    }
}

fn split_enum_variant(raw: &str) -> Option<(&str, &str)> {
    let (enum_name, variant) = raw.split_once('/')?;
    if enum_name.is_empty()
        || variant.is_empty()
        || variant.contains('/')
        || !enum_name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
    {
        return None;
    }
    Some((enum_name, variant))
}

fn parse_pattern(source: &str, expr: &SExpr) -> Result<Pattern, ParseError> {
    match &expr.kind {
        SExprKind::Int(i) => Ok(Pattern::Int(*i, expr.span)),
        SExprKind::Bool(b) => Ok(Pattern::Bool(*b, expr.span)),
        SExprKind::Str(s) => Ok(Pattern::Str(s.clone(), expr.span)),
        SExprKind::Symbol(sym) => {
            if sym == "_" {
                Ok(Pattern::Wildcard(expr.span))
            } else if sym == "none" {
                Ok(Pattern::None(expr.span))
            } else if let Some((enum_name, variant)) = split_enum_variant(sym) {
                Ok(Pattern::EnumVariant {
                    enum_name: enum_name.to_string(),
                    variant: variant.to_string(),
                    payload: None,
                    span: expr.span,
                })
            } else if sym.contains('/') {
                Err(ParseError::ast(
                    source,
                    format!("invalid enum pattern '{sym}' (expected EnumName/Variant)"),
                    expr.span,
                ))
            } else {
                Ok(Pattern::Binding(sym.clone(), expr.span))
            }
        }
        SExprKind::List(items) => {
            let head = items.first().and_then(SExpr::as_symbol).ok_or_else(|| {
                ParseError::ast(
                    source,
                    "compound pattern must start with a tag symbol",
                    expr.span,
                )
            })?;
            match head {
                "none" => {
                    if items.len() != 1 {
                        return Err(ParseError::ast(
                            source,
                            "none pattern takes no arguments",
                            expr.span,
                        ));
                    }
                    Ok(Pattern::None(expr.span))
                }
                "some" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "some pattern must be (some <var-or-_>)",
                            expr.span,
                        ));
                    }
                    Ok(Pattern::Some {
                        inner: parse_payload_pattern(source, &items[1])?,
                        span: expr.span,
                    })
                }
                "ok" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "ok pattern must be (ok <var-or-_>)",
                            expr.span,
                        ));
                    }
                    Ok(Pattern::Ok {
                        inner: parse_payload_pattern(source, &items[1])?,
                        span: expr.span,
                    })
                }
                "err" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "err pattern must be (err <var-or-_>)",
                            expr.span,
                        ));
                    }
                    Ok(Pattern::Err {
                        inner: parse_payload_pattern(source, &items[1])?,
                        span: expr.span,
                    })
                }
                other => {
                    let Some((enum_name, variant)) = split_enum_variant(other) else {
                        return Err(ParseError::ast(
                            source,
                            format!(
                                "unknown pattern '{other}' (expected ok, err, some, none, or EnumName/Variant)"
                            ),
                            items[0].span,
                        ));
                    };
                    if items.len() == 1 {
                        Ok(Pattern::EnumVariant {
                            enum_name: enum_name.to_string(),
                            variant: variant.to_string(),
                            payload: None,
                            span: expr.span,
                        })
                    } else if items.len() == 2 {
                        Ok(Pattern::EnumVariant {
                            enum_name: enum_name.to_string(),
                            variant: variant.to_string(),
                            payload: Some(parse_payload_pattern(source, &items[1])?),
                            span: expr.span,
                        })
                    } else {
                        Err(ParseError::ast(
                            source,
                            format!(
                                "enum variant pattern '({other} ...)' accepts at most 1 payload binding"
                            ),
                            expr.span,
                        ))
                    }
                }
            }
        }
        _ => Err(ParseError::ast(source, "invalid match pattern", expr.span)),
    }
}

fn parse_field_inits(
    source: &str,
    items: &[SExpr],
    context: &str,
) -> Result<Vec<FieldInit>, ParseError> {
    if items.is_empty() || !items.len().is_multiple_of(2) {
        return Err(ParseError::ast(
            source,
            format!("{context} requires one or more :<field> <expr> pairs"),
            items
                .first()
                .map(|e| e.span)
                .unwrap_or_else(|| Span::new(0, 0)),
        ));
    }
    let mut fields = Vec::with_capacity(items.len() / 2);
    let mut i = 0;
    while i < items.len() {
        let field_name = items[i]
            .as_keyword()
            .ok_or_else(|| {
                ParseError::ast(
                    source,
                    format!("expected :<field> keyword in {context}"),
                    items[i].span,
                )
            })?
            .to_string();
        let value = parse_expr(source, &items[i + 1])?;
        fields.push(FieldInit {
            name: field_name,
            name_span: items[i].span,
            value,
            span: Span::new(items[i].span.start, items[i + 1].span.end),
        });
        i += 2;
    }
    Ok(fields)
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
            "animate" => {
                if items.len() != 2 {
                    return Err(ParseError::ast(
                        source,
                        "animate must have form (animate \"<node-id>\")",
                        expr.span,
                    ));
                }
                let node_id = items[1].as_str().ok_or_else(|| {
                    ParseError::ast(
                        source,
                        "animate node id must be a string literal",
                        items[1].span,
                    )
                })?;
                if node_id.trim().is_empty() {
                    return Err(ParseError::ast(
                        source,
                        "animate node id cannot be empty",
                        items[1].span,
                    ));
                }
                return Ok(Stmt::Animate {
                    node_id: node_id.to_string(),
                    node_id_span: items[1].span,
                    span: expr.span,
                });
            }
            "navigate" | "replace" => {
                if items.len() < 2 {
                    return Err(ParseError::ast(
                        source,
                        format!("{head} must have form ({head} <ScreenName> <arg> ...)"),
                        expr.span,
                    ));
                }
                let screen = items[1]
                    .as_symbol()
                    .ok_or_else(|| {
                        ParseError::ast(
                            source,
                            format!("{head} target screen must be a symbol"),
                            items[1].span,
                        )
                    })?
                    .to_string();
                let mut args = Vec::with_capacity(items.len() - 2);
                for arg_expr in &items[2..] {
                    args.push(parse_expr(source, arg_expr)?);
                }
                return Ok(if head == "navigate" {
                    Stmt::Navigate {
                        screen,
                        screen_span: items[1].span,
                        args,
                        span: expr.span,
                    }
                } else {
                    Stmt::Replace {
                        screen,
                        screen_span: items[1].span,
                        args,
                        span: expr.span,
                    }
                });
            }
            "back" => {
                if items.len() != 1 {
                    return Err(ParseError::ast(
                        source,
                        "back takes no arguments: (back)",
                        expr.span,
                    ));
                }
                return Ok(Stmt::Back { span: expr.span });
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
            "let" => {
                if items.len() < 3 {
                    return Err(ParseError::ast(
                        source,
                        "let statement must have form (let [<name> <expr> ...] <body>)",
                        expr.span,
                    ));
                }
                let bindings = parse_let_bindings(source, &items[1])?;
                let body = Box::new(parse_stmt_sequence(source, &items[2..])?);
                return Ok(Stmt::Let {
                    bindings,
                    body,
                    span: expr.span,
                });
            }
            "match" => {
                if items.len() < 3 {
                    return Err(ParseError::ast(
                        source,
                        "match statement must have form (match <expr> (case <pattern> <stmt>) ...)",
                        expr.span,
                    ));
                }
                let scrutinee = parse_expr(source, &items[1])?;
                let mut arms = Vec::with_capacity(items.len() - 2);
                for arm_expr in &items[2..] {
                    let arm_items = arm_expr.as_list().ok_or_else(|| {
                        ParseError::ast(
                            source,
                            "match arm must have form (case <pattern> <stmt>)",
                            arm_expr.span,
                        )
                    })?;
                    if arm_items.len() < 3 || arm_items[0].as_symbol() != Some("case") {
                        return Err(ParseError::ast(
                            source,
                            "match arm must have form (case <pattern> <stmt>)",
                            arm_expr.span,
                        ));
                    }
                    let pattern = parse_pattern(source, &arm_items[1])?;
                    let body = parse_stmt_sequence(source, &arm_items[2..])?;
                    arms.push(StmtMatchArm {
                        pattern,
                        body,
                        span: arm_expr.span,
                    });
                }
                return Ok(Stmt::Match {
                    scrutinee,
                    arms,
                    span: expr.span,
                });
            }
            _ => {}
        }
    }
    Ok(Stmt::Expr(parse_expr(source, expr)?))
}

pub(crate) fn parse_expr(source: &str, expr: &SExpr) -> Result<Expr, ParseError> {
    match &expr.kind {
        SExprKind::Int(i) => Ok(Expr::Int(*i, expr.span)),
        SExprKind::Float(f) => Ok(Expr::Float(*f, expr.span)),
        SExprKind::Bool(b) => Ok(Expr::Bool(*b, expr.span)),
        SExprKind::Str(s) => Ok(Expr::Str(s.clone(), expr.span)),
        SExprKind::Symbol(s) => {
            if s == "none" {
                Ok(Expr::None {
                    ty: None,
                    span: expr.span,
                })
            } else if let Some((enum_name, variant)) = split_enum_variant(s) {
                Ok(Expr::EnumConstruct {
                    enum_name: enum_name.to_string(),
                    variant: variant.to_string(),
                    payload: None,
                    span: expr.span,
                })
            } else {
                Ok(Expr::Var(s.clone(), expr.span))
            }
        }
        SExprKind::Keyword(k) => Err(ParseError::ast(
            source,
            format!("unexpected keyword ':{k}' in expression position"),
            expr.span,
        )),
        SExprKind::Vector(items) => {
            let mut parsed = Vec::with_capacity(items.len());
            for item in items {
                parsed.push(parse_expr(source, item)?);
            }
            Ok(Expr::ListLiteral {
                items: parsed,
                elem_ty: None,
                span: expr.span,
            })
        }
        SExprKind::List(items) => {
            if items.is_empty() {
                return Err(ParseError::ast(source, "empty expression ()", expr.span));
            }
            let head = items[0].as_symbol().ok_or_else(|| {
                ParseError::ast(source, "call target must be a symbol", items[0].span)
            })?;
            match head {
                "+" | "-" | "*" | "/" | "mod" | "=" | "!=" | "<" | "<=" | ">" | ">=" | "and"
                | "or" => {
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
                    if head == "mod" && items.len() != 3 {
                        return Err(ParseError::ast(
                            source,
                            "operator 'mod' requires exactly 2 arguments",
                            expr.span,
                        ));
                    }
                    let op = match head {
                        "+" => BinaryOp::Add,
                        "-" => BinaryOp::Sub,
                        "*" => BinaryOp::Mul,
                        "/" => BinaryOp::Div,
                        "mod" => BinaryOp::Mod,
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
                "hovered?" | "pressed?" | "focused?" => {
                    let kind = InteractionQueryKind::from_fn_name(head).unwrap();
                    match items.len() {
                        1 => Ok(Expr::InteractionQuery {
                            kind,
                            target_id: None,
                            target_span: None,
                            span: expr.span,
                        }),
                        2 => {
                            let target = items[1].as_str().ok_or_else(|| {
                                ParseError::ast(
                                    source,
                                    format!(
                                        "{head} target argument must be a node id string literal"
                                    ),
                                    items[1].span,
                                )
                            })?;
                            Ok(Expr::InteractionQuery {
                                kind,
                                target_id: Some(target.to_string()),
                                target_span: Some(items[1].span),
                                span: expr.span,
                            })
                        }
                        _ => Err(ParseError::ast(
                            source,
                            format!(
                                "{head} takes 0 arguments (current node) or 1 target node id string"
                            ),
                            expr.span,
                        )),
                    }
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
                "empty-list" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "empty-list requires (empty-list <ElemType>)",
                            expr.span,
                        ));
                    }
                    let elem_ty = parse_type(source, &items[1])?;
                    Ok(Expr::ListLiteral {
                        items: Vec::new(),
                        elem_ty: Some(elem_ty),
                        span: expr.span,
                    })
                }
                "some" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "some requires 1 argument: (some <expr>)",
                            expr.span,
                        ));
                    }
                    Ok(Expr::Some(
                        Box::new(parse_expr(source, &items[1])?),
                        expr.span,
                    ))
                }
                "none" => {
                    if items.len() == 1 {
                        Ok(Expr::None {
                            ty: None,
                            span: expr.span,
                        })
                    } else if items.len() == 2 {
                        let ty = parse_type(source, &items[1])?;
                        Ok(Expr::None {
                            ty: Some(ty),
                            span: expr.span,
                        })
                    } else {
                        Err(ParseError::ast(
                            source,
                            "none must be none, (none), or (none <Type>)",
                            expr.span,
                        ))
                    }
                }
                "ok" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "ok requires 1 argument: (ok <expr>)",
                            expr.span,
                        ));
                    }
                    Ok(Expr::Ok(
                        Box::new(parse_expr(source, &items[1])?),
                        expr.span,
                    ))
                }
                "err" => {
                    if items.len() != 2 {
                        return Err(ParseError::ast(
                            source,
                            "err requires 1 argument: (err <expr>)",
                            expr.span,
                        ));
                    }
                    Ok(Expr::Err(
                        Box::new(parse_expr(source, &items[1])?),
                        expr.span,
                    ))
                }
                "." => {
                    if items.len() != 3 {
                        return Err(ParseError::ast(
                            source,
                            "field access must have form (. <record-expr> <field>)",
                            expr.span,
                        ));
                    }
                    let target = Box::new(parse_expr(source, &items[1])?);
                    let field = items[2]
                        .as_symbol()
                        .or_else(|| items[2].as_keyword())
                        .ok_or_else(|| {
                            ParseError::ast(
                                source,
                                "field name must be a symbol or keyword",
                                items[2].span,
                            )
                        })?
                        .to_string();
                    Ok(Expr::FieldAccess {
                        target,
                        field,
                        field_span: items[2].span,
                        span: expr.span,
                    })
                }
                "with" => {
                    if items.len() < 4 {
                        return Err(ParseError::ast(
                            source,
                            "record update must have form (with <record-expr> :<field> <expr> ...)",
                            expr.span,
                        ));
                    }
                    let base = Box::new(parse_expr(source, &items[1])?);
                    let updates = parse_field_inits(source, &items[2..], "with")?;
                    Ok(Expr::RecordUpdate {
                        base,
                        updates,
                        span: expr.span,
                    })
                }
                "let" => {
                    if items.len() != 3 {
                        return Err(ParseError::ast(
                            source,
                            "let expression must have form (let [<name> <expr> ...] <body-expr>)",
                            expr.span,
                        ));
                    }
                    let bindings = parse_let_bindings(source, &items[1])?;
                    let body = Box::new(parse_expr(source, &items[2])?);
                    Ok(Expr::Let {
                        bindings,
                        body,
                        span: expr.span,
                    })
                }
                "match" => {
                    if items.len() < 3 {
                        return Err(ParseError::ast(
                            source,
                            "match expression must have form (match <expr> (case <pattern> <expr>) ...)",
                            expr.span,
                        ));
                    }
                    let scrutinee = Box::new(parse_expr(source, &items[1])?);
                    let mut arms = Vec::with_capacity(items.len() - 2);
                    for arm_expr in &items[2..] {
                        let arm_items = arm_expr.as_list().ok_or_else(|| {
                            ParseError::ast(
                                source,
                                "match arm must have form (case <pattern> <expr>)",
                                arm_expr.span,
                            )
                        })?;
                        if arm_items.len() != 3 || arm_items[0].as_symbol() != Some("case") {
                            return Err(ParseError::ast(
                                source,
                                "match arm must have form (case <pattern> <expr>)",
                                arm_expr.span,
                            ));
                        }
                        let pattern = parse_pattern(source, &arm_items[1])?;
                        let body = parse_expr(source, &arm_items[2])?;
                        arms.push(ExprMatchArm {
                            pattern,
                            body,
                            span: arm_expr.span,
                        });
                    }
                    Ok(Expr::Match {
                        scrutinee,
                        arms,
                        span: expr.span,
                    })
                }
                "fn" => {
                    if items.len() != 3 {
                        return Err(ParseError::ast(
                            source,
                            "inline pure lambda must have form (fn [<param> ...] <expr>)",
                            expr.span,
                        ));
                    }
                    let param_vec = items[1].as_vector().ok_or_else(|| {
                        ParseError::ast(
                            source,
                            "inline lambda parameters must be a vector [...]",
                            items[1].span,
                        )
                    })?;
                    let params = parse_optional_typed_params(source, param_vec)?;
                    let body = Box::new(parse_expr(source, &items[2])?);
                    Ok(Expr::Lambda {
                        params,
                        body,
                        span: expr.span,
                    })
                }
                head_with_slash if head_with_slash.contains('/') => {
                    if let Some((enum_name, variant)) = split_enum_variant(head_with_slash) {
                        if items.len() == 1 {
                            return Ok(Expr::EnumConstruct {
                                enum_name: enum_name.to_string(),
                                variant: variant.to_string(),
                                payload: None,
                                span: expr.span,
                            });
                        } else if items.len() == 2 {
                            return Ok(Expr::EnumConstruct {
                                enum_name: enum_name.to_string(),
                                variant: variant.to_string(),
                                payload: Some(Box::new(parse_expr(source, &items[1])?)),
                                span: expr.span,
                            });
                        } else {
                            return Err(ParseError::ast(
                                source,
                                format!(
                                    "enum variant '{head_with_slash}' accepts at most 1 payload argument"
                                ),
                                expr.span,
                            ));
                        }
                    }
                    let mut args = Vec::new();
                    for item in &items[1..] {
                        args.push(parse_expr(source, item)?);
                    }
                    Ok(Expr::CallCapability {
                        capability: head_with_slash.to_string(),
                        args,
                        span: expr.span,
                    })
                }
                other => {
                    if items.len() >= 3 && items[1].as_keyword().is_some() {
                        let fields =
                            parse_field_inits(source, &items[1..], &format!("record '{other}'"))?;
                        return Ok(Expr::RecordConstruct {
                            type_name: other.to_string(),
                            fields,
                            span: expr.span,
                        });
                    }
                    let mut args = Vec::new();
                    for item in &items[1..] {
                        args.push(parse_expr(source, item)?);
                    }
                    Ok(Expr::Call {
                        name: other.to_string(),
                        args,
                        span: expr.span,
                    })
                }
            }
        }
    }
}

pub(crate) fn parse_view_node(
    source: &str,
    expr: &SExpr,
    ctx: &ViewCtx,
) -> Result<ViewNode, ParseError> {
    let items = expr
        .as_list()
        .ok_or_else(|| ParseError::ast(source, "view node must be a list", expr.span))?;
    let tag = items.first().and_then(SExpr::as_symbol).ok_or_else(|| {
        ParseError::ast(
            source,
            "view node must start with a component symbol",
            expr.span,
        )
    })?;
    if tag == "slot" {
        return crate::component::slot_marker(source, items, expr.span, ctx);
    }
    let Some(kind) = ViewKind::from_tag(tag) else {
        if let Some(decl) = ctx.components.get(tag) {
            return crate::component::parse_instance(source, expr, items, decl, ctx);
        }
        return Err(ParseError::ast(
            source,
            format!(
                "unknown UI component '{tag}' (allowed: {}, or a component defined with (component ...))",
                crate::schema::all_view_kind_tags().join(", ")
            ),
            items[0].span,
        ));
    };

    let mut id: Option<String> = None;
    let mut id_span: Option<Span> = None;
    let mut for_key: Option<(Expr, Span)> = None;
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
            let id_str = val_sexpr.as_str().ok_or_else(|| {
                ParseError::ast(source, ":id value must be a string literal", val_span)
            })?;
            id = Some(id_str.to_string());
            id_span = Some(val_span);
        } else if kind == ViewKind::For && prop_name == "key" {
            if for_key.is_some() {
                return Err(ParseError::ast(
                    source,
                    "duplicate :key in (for ...) view node",
                    key_span,
                ));
            }
            let key_expr = parse_expr(source, val_sexpr)?;
            for_key = Some((key_expr, val_span));
        } else {
            let value = parse_prop_value(source, prop_name, val_sexpr)?;
            props.push(PropEntry {
                name: prop_name.to_string(),
                key_span,
                value_span: val_span,
                full_span,
                value,
                style_origin: None,
            });
        }
        idx += 2;
    }

    if kind == ViewKind::If {
        let remaining = &items[idx..];
        if remaining.len() != 2 && remaining.len() != 3 {
            return Err(ParseError::ast(
                source,
                "view (if ...) must have form (if :id \"...\" <cond> <then-node> [<else-node>])",
                expr.span,
            ));
        }
        let cond = parse_expr(source, &remaining[0])?;
        let then_node = parse_view_node(source, &remaining[1], ctx)?;
        let mut children = vec![then_node];
        if remaining.len() == 3 {
            children.push(parse_view_node(source, &remaining[2], ctx)?);
        }
        for branch in &children {
            if branch.is_slot {
                return Err(ParseError::ast(
                    source,
                    "(slot) must be placed inside a stack or box, not directly in (if ...)",
                    branch.span,
                ));
            }
        }
        return Ok(ViewNode {
            id,
            id_span,
            kind,
            tag_span: items[0].span,
            props,
            states: Vec::new(),
            condition: Some(cond),
            for_loop: None,
            children,
            span: expr.span,
            props_insert_offset,
            component: None,
            instance: None,
            is_slot: false,
        });
    }

    if kind == ViewKind::For {
        let remaining = &items[idx..];
        if remaining.is_empty() {
            return Err(ParseError::ast(
                source,
                "view (for ...) must have form (for :id \"...\" [<item> <items-expr>] [:key <expr>] <body>)",
                expr.span,
            ));
        }
        let binding_vec = remaining[0].as_vector().ok_or_else(|| {
            ParseError::ast(
                source,
                "view (for ...) binding must be a vector [<item> <items-expr>]",
                remaining[0].span,
            )
        })?;
        if binding_vec.len() != 2 {
            return Err(ParseError::ast(
                source,
                "view (for ...) binding vector must have exactly 2 elements: [<item> <items-expr>]",
                remaining[0].span,
            ));
        }
        let item_name = binding_vec[0]
            .as_symbol()
            .ok_or_else(|| {
                ParseError::ast(
                    source,
                    "for loop item binding name must be a symbol",
                    binding_vec[0].span,
                )
            })?
            .to_string();
        let item_span = binding_vec[0].span;
        if item_name.contains('/') || matches!(item_name.as_str(), "none" | "true" | "false") {
            return Err(ParseError::ast(
                source,
                format!("invalid for loop binding name '{item_name}'"),
                item_span,
            ));
        }
        let items_expr = parse_expr(source, &binding_vec[1])?;

        let mut rem_idx = 1;
        while rem_idx < remaining.len() {
            let Some(kw) = remaining[rem_idx].as_keyword() else {
                break;
            };
            if rem_idx + 1 >= remaining.len() {
                return Err(ParseError::ast(
                    source,
                    format!("property ':{kw}' is missing a value"),
                    remaining[rem_idx].span,
                ));
            }
            let kw_span = remaining[rem_idx].span;
            let val_sexpr = &remaining[rem_idx + 1];
            let val_span = val_sexpr.span;
            if kw == "key" {
                if for_key.is_some() {
                    return Err(ParseError::ast(
                        source,
                        "duplicate :key in (for ...) view node",
                        kw_span,
                    ));
                }
                let key_expr = parse_expr(source, val_sexpr)?;
                for_key = Some((key_expr, val_span));
            } else if kw == "id" {
                if id.is_some() {
                    return Err(ParseError::ast(
                        source,
                        "duplicate :id in (for ...) view node",
                        kw_span,
                    ));
                }
                let id_str = val_sexpr.as_str().ok_or_else(|| {
                    ParseError::ast(source, ":id value must be a string literal", val_span)
                })?;
                id = Some(id_str.to_string());
                id_span = Some(val_span);
            } else {
                let full_span = Span::new(kw_span.start, val_span.end);
                let value = parse_prop_value(source, kw, val_sexpr)?;
                props.push(PropEntry {
                    name: kw.to_string(),
                    key_span: kw_span,
                    value_span: val_span,
                    full_span,
                    value,
                    style_origin: None,
                });
            }
            rem_idx += 2;
        }

        let body_nodes = &remaining[rem_idx..];
        if body_nodes.len() != 1 {
            return Err(ParseError::ast(
                source,
                "view (for ...) must contain exactly 1 body view node",
                expr.span,
            ));
        }
        let body = parse_view_node(source, &body_nodes[0], ctx)?;
        if body.is_slot {
            return Err(ParseError::ast(
                source,
                "(slot) must be placed inside a stack or box, not directly in (for ...)",
                body.span,
            ));
        }
        let (key, key_span) = match for_key {
            Some((k, s)) => (Some(k), Some(s)),
            None => (None, None),
        };
        return Ok(ViewNode {
            id,
            id_span,
            kind,
            tag_span: items[0].span,
            props,
            states: Vec::new(),
            condition: None,
            for_loop: Some(ForLoop {
                item_name,
                item_span,
                items: items_expr,
                key,
                key_span,
            }),
            children: vec![body],
            span: expr.span,
            props_insert_offset,
            component: None,
            instance: None,
            is_slot: false,
        });
    }

    let mut states = Vec::new();
    let mut children = Vec::new();
    for child in &items[idx..] {
        if is_view_state_form(child) {
            states.push(parse_view_state_override(source, child)?);
        } else {
            children.push(parse_view_node(source, child, ctx)?);
        }
    }

    Ok(ViewNode {
        id,
        id_span,
        kind,
        tag_span: items[0].span,
        props,
        states,
        condition: None,
        for_loop: None,
        children,
        span: expr.span,
        props_insert_offset,
        component: None,
        instance: None,
        is_slot: false,
    })
}

fn is_view_state_form(expr: &SExpr) -> bool {
    expr.as_list()
        .and_then(|items| items.first())
        .and_then(SExpr::as_symbol)
        == Some("when")
}

fn parse_view_state_override(source: &str, expr: &SExpr) -> Result<ViewStateOverride, ParseError> {
    let items = expr.as_list().ok_or_else(|| {
        ParseError::ast(
            source,
            "state override must be a list (when :<name> <cond> :prop value ...)",
            expr.span,
        )
    })?;
    if items.len() < 3 || items[0].as_symbol() != Some("when") {
        return Err(ParseError::ast(
            source,
            "state override must have form (when :<name> <cond> :prop value ...)",
            expr.span,
        ));
    }
    let name_raw = items[1]
        .as_keyword()
        .ok_or_else(|| {
            ParseError::ast(
                source,
                "state override name must be a keyword like :on or :active",
                items[1].span,
            )
        })?
        .trim();
    let name = name_raw
        .strip_prefix("state/")
        .unwrap_or(name_raw)
        .to_string();
    let name_span = items[1].span;
    let condition = parse_expr(source, &items[2])?;
    let condition_raw = items[2].span.slice(source).to_string();
    let mut props = Vec::new();
    let mut props_insert_offset = items[2].span.end;
    let mut idx = 3;
    while idx < items.len() {
        let prop_name = items[idx].as_keyword().ok_or_else(|| {
            ParseError::ast(
                source,
                "state override property must start with a keyword like :bg",
                items[idx].span,
            )
        })?;
        if idx + 1 >= items.len() {
            return Err(ParseError::ast(
                source,
                format!("state override property ':{prop_name}' is missing a value"),
                items[idx].span,
            ));
        }
        if prop_name == "id" {
            return Err(ParseError::ast(
                source,
                "state override cannot redefine ':id'",
                items[idx].span,
            ));
        }
        let key_span = items[idx].span;
        let val_sexpr = &items[idx + 1];
        let val_span = val_sexpr.span;
        let full_span = Span::new(key_span.start, val_span.end);
        props_insert_offset = val_span.end;
        let value = parse_prop_value(source, prop_name, val_sexpr)?;
        props.push(PropEntry {
            name: prop_name.to_string(),
            key_span,
            value_span: val_span,
            full_span,
            value,
            style_origin: None,
        });
        idx += 2;
    }

    Ok(ViewStateOverride {
        name,
        name_span,
        condition,
        condition_raw,
        props,
        span: expr.span,
        props_insert_offset,
    })
}

pub(crate) fn parse_prop_value(
    source: &str,
    prop_name: &str,
    val: &SExpr,
) -> Result<PropValue, ParseError> {
    if prop_name == "bind" {
        let state_name = val
            .as_symbol()
            .ok_or_else(|| ParseError::ast(source, ":bind must be a state symbol", val.span))?
            .to_string();
        return Ok(PropValue::StateBind { name: state_name });
    }

    if prop_name == "style" {
        let raw_kw = val
            .as_keyword()
            .ok_or_else(|| {
                ParseError::ast(
                    source,
                    ":style must reference a named style like :style/subtitle",
                    val.span,
                )
            })?
            .trim();
        let name = raw_kw.strip_prefix("style/").unwrap_or(raw_kw);
        if name.trim().is_empty() {
            return Err(ParseError::ast(
                source,
                ":style reference cannot be empty",
                val.span,
            ));
        }
        return Ok(PropValue::StyleRef {
            name: name.to_string(),
            raw: format!(":style/{name}"),
        });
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
        let items = val.as_list().ok_or_else(|| {
            ParseError::ast(
                source,
                format!(":{prop_name} must be (call <action> ...)"),
                val.span,
            )
        })?;
        if items.len() < 2 || items[0].as_symbol() != Some("call") {
            return Err(ParseError::ast(
                source,
                format!(":{prop_name} must be (call <action> ...)"),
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

    if let Some(items) = val.as_list() {
        if items.first().and_then(SExpr::as_symbol) == Some("linear-gradient") {
            return parse_linear_gradient(source, val, items).map(PropValue::LinearGradient);
        }
        if items.first().and_then(SExpr::as_symbol) == Some("radial-gradient") {
            return parse_radial_gradient(source, val, items).map(PropValue::RadialGradient);
        }
    }

    match &val.kind {
        SExprKind::Str(s) => Ok(PropValue::Literal(LiteralValue::Str(s.clone()))),
        SExprKind::Int(i) => Ok(PropValue::Literal(LiteralValue::Int(*i))),
        SExprKind::Float(f) => Ok(PropValue::Literal(LiteralValue::Float(*f))),
        SExprKind::Symbol(sym) if sym.ends_with('%') => {
            let number = sym[..sym.len() - 1].trim();
            let value = number.parse::<f64>().map_err(|_| {
                ParseError::ast(
                    source,
                    format!("percentage value '{sym}' must be a number like 50%"),
                    val.span,
                )
            })?;
            if !value.is_finite() {
                return Err(ParseError::ast(
                    source,
                    format!("percentage value '{sym}' must be a finite number"),
                    val.span,
                ));
            }
            Ok(PropValue::Literal(LiteralValue::Percent(value)))
        }
        SExprKind::Bool(b) => Ok(PropValue::Literal(LiteralValue::Bool(*b))),
        SExprKind::Keyword(kw) => {
            if let Some((cat_str, name)) = kw.split_once('/') {
                if cat_str == "icon" {
                    return Ok(PropValue::IconRef {
                        name: name.to_string(),
                        raw: format!(":{kw}"),
                    });
                }
                if cat_str == "asset" {
                    return Ok(PropValue::AssetRef {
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
        SExprKind::Symbol(_) | SExprKind::List(_) | SExprKind::Vector(_) => {
            let expr = parse_expr(source, val)?;
            Ok(PropValue::Expr {
                expr,
                raw_source: val.span.slice(source).to_string(),
            })
        }
    }
}

fn parse_gradient_direction_keyword(kw: &str) -> Option<f64> {
    match kw
        .trim()
        .trim_start_matches(':')
        .to_ascii_lowercase()
        .as_str()
    {
        "to-top" | "top" => Some(0.0),
        "to-top-right" | "top-right" => Some(45.0),
        "to-right" | "right" => Some(90.0),
        "to-bottom-right" | "bottom-right" => Some(135.0),
        "to-bottom" | "bottom" => Some(180.0),
        "to-bottom-left" | "bottom-left" => Some(225.0),
        "to-left" | "left" => Some(270.0),
        "to-top-left" | "top-left" => Some(315.0),
        _ => None,
    }
}

fn parse_gradient_color(source: &str, expr: &SExpr) -> Result<GradientColor, ParseError> {
    match &expr.kind {
        SExprKind::Str(hex) => Ok(GradientColor::Hex(hex.clone())),
        SExprKind::Keyword(kw) => {
            if let Some((cat, name)) = kw.split_once('/')
                && cat == "color"
                && !name.is_empty()
            {
                return Ok(GradientColor::Token {
                    name: name.to_string(),
                    raw: format!(":{kw}"),
                });
            }
            Err(ParseError::ast(
                source,
                format!("gradient stop color must be a hex string or :color/* token, got ':{kw}'"),
                expr.span,
            ))
        }
        _ => Err(ParseError::ast(
            source,
            "gradient stop color must be a hex string or :color/* token",
            expr.span,
        )),
    }
}

fn parse_gradient_stop(source: &str, expr: &SExpr) -> Result<GradientStop, ParseError> {
    if let Some(items) = expr.as_list() {
        if items.len() != 3 || items[0].as_symbol() != Some("stop") {
            return Err(ParseError::ast(
                source,
                "gradient stop list must have form (stop <color> <position>)",
                expr.span,
            ));
        }
        let color = parse_gradient_color(source, &items[1])?;
        let position = match &items[2].kind {
            SExprKind::Int(i) => *i as f64,
            SExprKind::Float(f) => *f,
            SExprKind::Symbol(sym) if sym.ends_with('%') => {
                let num = sym[..sym.len() - 1].trim().parse::<f64>().map_err(|_| {
                    ParseError::ast(
                        source,
                        format!("gradient stop position '{sym}' must be a valid percentage"),
                        items[2].span,
                    )
                })?;
                num / 100.0
            }
            _ => {
                return Err(ParseError::ast(
                    source,
                    "gradient stop position must be a percentage (0%..100%) or number (0..1)",
                    items[2].span,
                ));
            }
        };
        if !position.is_finite() || !(0.0..=1.0).contains(&position) {
            return Err(ParseError::ast(
                source,
                "gradient stop position must be between 0% and 100% (or 0 and 1)",
                items[2].span,
            ));
        }
        return Ok(GradientStop {
            color,
            position: Some(position),
            color_span: items[1].span,
            position_span: Some(items[2].span),
            span: expr.span,
        });
    }
    let color = parse_gradient_color(source, expr)?;
    Ok(GradientStop {
        color,
        position: None,
        color_span: expr.span,
        position_span: None,
        span: expr.span,
    })
}

fn parse_linear_gradient(
    source: &str,
    expr: &SExpr,
    items: &[SExpr],
) -> Result<LinearGradient, ParseError> {
    if items.len() < 3 {
        return Err(ParseError::ast(
            source,
            "linear-gradient requires at least 2 color stops: (linear-gradient [angle] <color1> <color2> ...)",
            expr.span,
        ));
    }
    let mut idx = 1usize;
    let mut angle = 180.0_f64;
    let mut angle_span = items[0].span;

    if items[idx].as_keyword() == Some("angle") {
        if idx + 1 >= items.len() {
            return Err(ParseError::ast(
                source,
                "linear-gradient :angle is missing a value",
                items[idx].span,
            ));
        }
        let angle_expr = &items[idx + 1];
        angle = match &angle_expr.kind {
            SExprKind::Int(i) => *i as f64,
            SExprKind::Float(f) if f.is_finite() => *f,
            SExprKind::Keyword(kw) => parse_gradient_direction_keyword(kw).ok_or_else(|| {
                ParseError::ast(
                    source,
                    format!("unknown linear-gradient direction ':{kw}'"),
                    angle_expr.span,
                )
            })?,
            _ => {
                return Err(ParseError::ast(
                    source,
                    "linear-gradient :angle must be degrees or a direction keyword like :to-bottom-right",
                    angle_expr.span,
                ));
            }
        };
        angle_span = angle_expr.span;
        idx += 2;
    } else {
        match &items[idx].kind {
            SExprKind::Int(i) => {
                angle = *i as f64;
                angle_span = items[idx].span;
                idx += 1;
            }
            SExprKind::Float(f) if f.is_finite() => {
                angle = *f;
                angle_span = items[idx].span;
                idx += 1;
            }
            SExprKind::Keyword(kw) => {
                if let Some(dir_angle) = parse_gradient_direction_keyword(kw) {
                    angle = dir_angle;
                    angle_span = items[idx].span;
                    idx += 1;
                }
            }
            _ => {}
        }
    }

    let mut stops = Vec::new();
    while idx < items.len() {
        if items[idx].as_keyword() == Some("stops") {
            if idx + 1 >= items.len() {
                return Err(ParseError::ast(
                    source,
                    "linear-gradient :stops is missing a vector of color stops",
                    items[idx].span,
                ));
            }
            let stop_vec = items[idx + 1].as_vector().ok_or_else(|| {
                ParseError::ast(
                    source,
                    "linear-gradient :stops must be a vector of color stops",
                    items[idx + 1].span,
                )
            })?;
            for s in stop_vec {
                stops.push(parse_gradient_stop(source, s)?);
            }
            idx += 2;
            continue;
        }
        stops.push(parse_gradient_stop(source, &items[idx])?);
        idx += 1;
    }

    if stops.len() < 2 {
        return Err(ParseError::ast(
            source,
            "linear-gradient requires at least 2 color stops",
            expr.span,
        ));
    }

    Ok(LinearGradient {
        angle,
        angle_span,
        stops,
        span: expr.span,
    })
}

fn parse_radial_gradient(
    source: &str,
    expr: &SExpr,
    items: &[SExpr],
) -> Result<RadialGradient, ParseError> {
    if items.len() < 3 {
        return Err(ParseError::ast(
            source,
            "radial-gradient requires at least 2 color stops: (radial-gradient <color1> <color2> ...)",
            expr.span,
        ));
    }
    let mut idx = 1usize;
    let mut stops = Vec::new();
    while idx < items.len() {
        if items[idx].as_keyword() == Some("stops") {
            if idx + 1 >= items.len() {
                return Err(ParseError::ast(
                    source,
                    "radial-gradient :stops is missing a vector of color stops",
                    items[idx].span,
                ));
            }
            let stop_vec = items[idx + 1].as_vector().ok_or_else(|| {
                ParseError::ast(
                    source,
                    "radial-gradient :stops must be a vector of color stops",
                    items[idx + 1].span,
                )
            })?;
            for s in stop_vec {
                stops.push(parse_gradient_stop(source, s)?);
            }
            idx += 2;
            continue;
        }
        stops.push(parse_gradient_stop(source, &items[idx])?);
        idx += 1;
    }

    if stops.len() < 2 {
        return Err(ParseError::ast(
            source,
            "radial-gradient requires at least 2 color stops",
            expr.span,
        ));
    }

    Ok(RadialGradient {
        stops,
        span: expr.span,
    })
}
