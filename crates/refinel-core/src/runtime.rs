use crate::ast::{
    App, BinaryOp, Expr, LiteralValue, PropEntry, PropValue, Screen, Stmt, TokenCategory, Tokens,
    UnaryOp, ValueType, ViewKind, ViewNode,
};
use crate::sexpr::{escape_string, format_number};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    #[error("screen '{0}' not found")]
    ScreenNotFound(String),
    #[error("action '{0}' not found")]
    ActionNotFound(String),
    #[error("action '{action}' expects {expected} argument(s), got {got}")]
    ArityMismatch {
        action: String,
        expected: usize,
        got: usize,
    },
    #[error("unknown variable '{0}'")]
    UnknownVariable(String),
    #[error("unknown state '{0}'")]
    UnknownState(String),
    #[error("type error: {0}")]
    TypeError(String),
    #[error("division by zero")]
    DivisionByZero,
    #[error("capability '{0}' is not declared in app capabilities")]
    UndeclaredCapability(String),
    #[error("capability '{capability}' failed: {message}")]
    CapabilityFailed { capability: String, message: String },
    #[error("unknown token reference '{0}'")]
    UnknownToken(String),
    #[error("unsupported function '{0}'")]
    UnknownFunction(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum RuntimeValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    #[serde(rename = "string")]
    Str(String),
    Unit,
}

impl RuntimeValue {
    pub fn value_type(&self) -> ValueType {
        match self {
            RuntimeValue::Int(_) => ValueType::Int,
            RuntimeValue::Float(_) => ValueType::Float,
            RuntimeValue::Bool(_) => ValueType::Bool,
            RuntimeValue::Str(_) => ValueType::String,
            RuntimeValue::Unit => ValueType::Unit,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            RuntimeValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            RuntimeValue::Int(i) => Some(*i as f64),
            RuntimeValue::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            RuntimeValue::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn to_display_string(&self) -> String {
        match self {
            RuntimeValue::Int(i) => i.to_string(),
            RuntimeValue::Float(f) => format_number(*f),
            RuntimeValue::Bool(b) => b.to_string(),
            RuntimeValue::Str(s) => s.clone(),
            RuntimeValue::Unit => String::new(),
        }
    }

    fn coerce_to(self, expected: ValueType) -> Result<Self, RuntimeError> {
        match (self, expected) {
            (v @ RuntimeValue::Int(_), ValueType::Int) => Ok(v),
            (v @ RuntimeValue::Float(_), ValueType::Float) => Ok(v),
            (RuntimeValue::Int(i), ValueType::Float) => Ok(RuntimeValue::Float(i as f64)),
            (v @ RuntimeValue::Bool(_), ValueType::Bool) => Ok(v),
            (v @ RuntimeValue::Str(_), ValueType::String) => Ok(v),
            (v @ RuntimeValue::Unit, ValueType::Unit) => Ok(v),
            (other, ty) => Err(RuntimeError::TypeError(format!(
                "expected :{}, got :{}",
                ty.as_keyword(),
                other.value_type().as_keyword()
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorPair {
    pub light: String,
    pub dark: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorTokenSnapshot {
    pub name: String,
    pub light: String,
    pub dark: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NumberTokenSnapshot {
    pub name: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokensSnapshot {
    pub colors: Vec<ColorTokenSnapshot>,
    pub spaces: Vec<NumberTokenSnapshot>,
    pub radii: Vec<NumberTokenSnapshot>,
    #[serde(default)]
    pub usage_counts: BTreeMap<String, usize>,
}

impl TokensSnapshot {
    pub fn from_tokens(tokens: &Tokens) -> Self {
        Self {
            colors: tokens
                .colors
                .iter()
                .map(|c| ColorTokenSnapshot {
                    name: c.name.clone(),
                    light: c.light.clone(),
                    dark: c.dark.clone(),
                })
                .collect(),
            spaces: tokens
                .spaces
                .iter()
                .map(|s| NumberTokenSnapshot {
                    name: s.name.clone(),
                    value: s.value,
                })
                .collect(),
            radii: tokens
                .radii
                .iter()
                .map(|r| NumberTokenSnapshot {
                    name: r.name.clone(),
                    value: r.value,
                })
                .collect(),
            usage_counts: BTreeMap::new(),
        }
    }

    pub fn from_tokens_for_view(tokens: &Tokens, root: &ViewNode) -> Self {
        let mut snap = Self::from_tokens(tokens);
        snap.usage_counts = compute_token_usage_counts(root);
        snap
    }
}

pub fn compute_token_usage_counts(root: &ViewNode) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    collect_token_usage_counts(root, &mut counts);
    counts
}

fn collect_token_usage_counts(node: &ViewNode, counts: &mut BTreeMap<String, usize>) {
    for prop in &node.props {
        if let PropValue::TokenRef {
            category, name, ..
        } = &prop.value
        {
            let key = format!(":{}/{}", category.as_str(), name);
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    for child in &node.children {
        collect_token_usage_counts(child, counts);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResolvedPropValue {
    String { value: String },
    Number { value: f64 },
    Bool { value: bool },
    Color { light: String, dark: String },
    Keyword { value: String },
    Icon { name: String },
    Action { name: String },
    StateBind { state_name: String, value: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PropProvenance {
    Literal {
        source: String,
    },
    Token {
        token_ref: String,
        category: String,
        token_name: String,
    },
    Expression {
        source: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedProp {
    pub name: String,
    pub value: ResolvedPropValue,
    pub provenance: PropProvenance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderNode {
    pub id: String,
    pub kind: String,
    pub props: Vec<ResolvedProp>,
    pub active_branch: Option<bool>,
    pub children: Vec<RenderNode>,
}

impl RenderNode {
    pub fn find_by_id(&self, id: &str) -> Option<&RenderNode> {
        if self.id == id {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find_by_id(id) {
                return Some(found);
            }
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeSnapshot {
    pub app_name: String,
    pub screen: String,
    pub tokens: TokensSnapshot,
    pub capabilities: Vec<String>,
    pub state: BTreeMap<String, RuntimeValue>,
    pub tree: RenderNode,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodePatch {
    pub id: String,
    pub props: Vec<ResolvedProp>,
    pub active_branch: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderDiff {
    pub revision: u64,
    pub state_changes: BTreeMap<String, RuntimeValue>,
    pub tokens_changed: bool,
    pub tokens: Option<TokensSnapshot>,
    pub node_patches: Vec<NodePatch>,
    pub full_tree: Option<RenderNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapabilityCallRecord {
    pub capability: String,
    pub args: Vec<RuntimeValue>,
}

pub trait CapabilityHost: Send + Sync {
    fn invoke(
        &self,
        capability: &str,
        args: &[RuntimeValue],
    ) -> impl Future<Output = Result<RuntimeValue, RuntimeError>> + Send;
}

#[derive(Debug, Default)]
pub struct MockCapabilityHost {
    calls: Mutex<Vec<CapabilityCallRecord>>,
}

impl MockCapabilityHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> Vec<CapabilityCallRecord> {
        self.calls.lock().unwrap().clone()
    }

    pub fn last_copied_text(&self) -> Option<String> {
        let calls = self.calls.lock().unwrap();
        calls
            .iter()
            .rev()
            .find(|c| c.capability == "clipboard/copy")
            .and_then(|c| c.args.first())
            .and_then(RuntimeValue::as_str)
            .map(ToOwned::to_owned)
    }
}

impl CapabilityHost for MockCapabilityHost {
    async fn invoke(
        &self,
        capability: &str,
        args: &[RuntimeValue],
    ) -> Result<RuntimeValue, RuntimeError> {
        self.calls.lock().unwrap().push(CapabilityCallRecord {
            capability: capability.to_string(),
            args: args.to_vec(),
        });
        match capability {
            "clipboard/copy" | "haptics/impact" => Ok(RuntimeValue::Unit),
            "biometrics/authenticate" => Ok(RuntimeValue::Bool(true)),
            other => Err(RuntimeError::CapabilityFailed {
                capability: other.to_string(),
                message: "unsupported capability in MockCapabilityHost".to_string(),
            }),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Runtime {
    app: App,
    active_screen: String,
    state: BTreeMap<String, RuntimeValue>,
    tokens: TokensSnapshot,
    tree: RenderNode,
    revision: u64,
}

impl Runtime {
    pub fn new(app: App) -> Result<Self, RuntimeError> {
        let screen = app
            .screens
            .first()
            .ok_or_else(|| RuntimeError::ScreenNotFound("<default>".to_string()))?;
        let active_screen = screen.name.clone();
        let state = init_screen_state(screen)?;
        let tokens = TokensSnapshot::from_tokens_for_view(&app.tokens, &screen.view);
        let tree = render_view(&app, screen, &state)?;

        Ok(Self {
            app,
            active_screen,
            state,
            tokens,
            tree,
            revision: 0,
        })
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn active_screen(&self) -> &str {
        &self.active_screen
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn state(&self) -> &BTreeMap<String, RuntimeValue> {
        &self.state
    }

    pub fn tokens(&self) -> &TokensSnapshot {
        &self.tokens
    }

    pub fn tree(&self) -> &RenderNode {
        &self.tree
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        RuntimeSnapshot {
            app_name: self.app.name.clone(),
            screen: self.active_screen.clone(),
            tokens: self.tokens.clone(),
            capabilities: self
                .app
                .capabilities
                .iter()
                .map(|c| c.name.clone())
                .collect(),
            state: self.state.clone(),
            tree: self.tree.clone(),
            revision: self.revision,
        }
    }

    pub fn find_rendered_node(&self, node_id: &str) -> Option<&RenderNode> {
        self.tree.find_by_id(node_id)
    }

    /// Hot-reloads a new verified `App` AST while preserving all type-compatible live state values.
    pub fn reload(&mut self, new_app: App) -> Result<RenderDiff, RuntimeError> {
        let screen = new_app
            .screens
            .iter()
            .find(|s| s.name == self.active_screen)
            .or_else(|| new_app.screens.first())
            .ok_or_else(|| RuntimeError::ScreenNotFound(self.active_screen.clone()))?;
        let next_screen_name = screen.name.clone();

        let mut new_state = BTreeMap::new();
        for decl in &screen.states {
            let preserved = self
                .state
                .get(&decl.name)
                .cloned()
                .and_then(|val| val.coerce_to(decl.ty).ok());
            let val = match preserved {
                Some(v) => v,
                None => eval_expr_pure(&decl.init, &BTreeMap::new())?.coerce_to(decl.ty)?,
            };
            new_state.insert(decl.name.clone(), val);
        }

        let new_tokens = TokensSnapshot::from_tokens_for_view(&new_app.tokens, &screen.view);
        let new_tree = render_view(&new_app, screen, &new_state)?;

        let state_changes = diff_state(&self.state, &new_state);
        let tokens_changed = new_tokens != self.tokens;

        let mut node_patches = Vec::new();
        let structure_changed =
            next_screen_name != self.active_screen || diff_trees(&self.tree, &new_tree, &mut node_patches);
        let full_tree = if structure_changed {
            node_patches.clear();
            Some(new_tree.clone())
        } else {
            None
        };

        self.revision += 1;
        self.app = new_app;
        self.active_screen = next_screen_name;
        self.state = new_state;
        self.tokens = new_tokens;
        self.tree = new_tree;

        Ok(RenderDiff {
            revision: self.revision,
            state_changes,
            tokens_changed,
            tokens: tokens_changed.then(|| self.tokens.clone()),
            node_patches,
            full_tree,
        })
    }

    pub async fn dispatch_action<H: CapabilityHost>(
        &mut self,
        action_name: &str,
        args: &[RuntimeValue],
        host: &H,
    ) -> Result<RenderDiff, RuntimeError> {
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == self.active_screen)
            .ok_or_else(|| RuntimeError::ScreenNotFound(self.active_screen.clone()))?;

        let action = screen
            .actions
            .iter()
            .find(|a| a.name == action_name)
            .ok_or_else(|| RuntimeError::ActionNotFound(action_name.to_string()))?;

        if args.len() != action.params.len() {
            return Err(RuntimeError::ArityMismatch {
                action: action_name.to_string(),
                expected: action.params.len(),
                got: args.len(),
            });
        }

        let mut locals = BTreeMap::new();
        for (param, arg) in action.params.iter().zip(args.iter()) {
            let val = match param.ty {
                Some(ty) => arg.clone().coerce_to(ty)?,
                None => arg.clone(),
            };
            locals.insert(param.name.clone(), val);
        }

        let mut working_state = self.state.clone();
        eval_stmt_async(&action.body, &self.app, screen, &mut working_state, &locals, host).await?;

        let new_tree = render_view(&self.app, screen, &working_state)?;
        let state_changes = diff_state(&self.state, &working_state);

        let mut node_patches = Vec::new();
        let structure_changed = diff_trees(&self.tree, &new_tree, &mut node_patches);
        let full_tree = if structure_changed {
            node_patches.clear();
            Some(new_tree.clone())
        } else {
            None
        };

        self.revision += 1;
        self.state = working_state;
        self.tree = new_tree;

        Ok(RenderDiff {
            revision: self.revision,
            state_changes,
            tokens_changed: false,
            tokens: None,
            node_patches,
            full_tree,
        })
    }

    /// Sets a single state variable on the active screen, validates its existence and type,
    /// re-renders the view tree, bumps revision, and returns the resulting `RenderDiff`.
    pub fn set_state(
        &mut self,
        name: &str,
        value: RuntimeValue,
    ) -> Result<RenderDiff, RuntimeError> {
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == self.active_screen)
            .ok_or_else(|| RuntimeError::ScreenNotFound(self.active_screen.clone()))?;

        let decl = screen
            .states
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| RuntimeError::UnknownState(name.to_string()))?;

        let coerced = value.coerce_to(decl.ty)?;
        let mut working_state = self.state.clone();
        working_state.insert(name.to_string(), coerced);

        let new_tree = render_view(&self.app, screen, &working_state)?;
        let state_changes = diff_state(&self.state, &working_state);

        let mut node_patches = Vec::new();
        let structure_changed = diff_trees(&self.tree, &new_tree, &mut node_patches);
        let full_tree = if structure_changed {
            node_patches.clear();
            Some(new_tree.clone())
        } else {
            None
        };

        self.revision += 1;
        self.state = working_state;
        self.tree = new_tree;

        Ok(RenderDiff {
            revision: self.revision,
            state_changes,
            tokens_changed: false,
            tokens: None,
            node_patches,
            full_tree,
        })
    }

    /// Syncs any key in `shared` that exists with a matching `ValueType` in this runtime's
    /// active screen, ignoring absent or type-incompatible keys.
    pub fn sync_shared_state(
        &mut self,
        shared: &BTreeMap<String, RuntimeValue>,
    ) -> Result<RenderDiff, RuntimeError> {
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == self.active_screen)
            .ok_or_else(|| RuntimeError::ScreenNotFound(self.active_screen.clone()))?;

        let mut working_state = self.state.clone();
        for decl in &screen.states {
            if let Some(shared_val) = shared.get(&decl.name)
                && shared_val.value_type() == decl.ty
            {
                working_state.insert(decl.name.clone(), shared_val.clone());
            }
        }

        let state_changes = diff_state(&self.state, &working_state);
        if state_changes.is_empty() {
            return Ok(RenderDiff {
                revision: self.revision,
                state_changes,
                tokens_changed: false,
                tokens: None,
                node_patches: Vec::new(),
                full_tree: None,
            });
        }

        let new_tree = render_view(&self.app, screen, &working_state)?;
        let mut node_patches = Vec::new();
        let structure_changed = diff_trees(&self.tree, &new_tree, &mut node_patches);
        let full_tree = if structure_changed {
            node_patches.clear();
            Some(new_tree.clone())
        } else {
            None
        };

        self.revision += 1;
        self.state = working_state;
        self.tree = new_tree;

        Ok(RenderDiff {
            revision: self.revision,
            state_changes,
            tokens_changed: false,
            tokens: None,
            node_patches,
            full_tree,
        })
    }
}

fn init_screen_state(screen: &Screen) -> Result<BTreeMap<String, RuntimeValue>, RuntimeError> {
    let empty = BTreeMap::new();
    let mut state = BTreeMap::new();
    for decl in &screen.states {
        let val = eval_expr_pure(&decl.init, &empty)?.coerce_to(decl.ty)?;
        state.insert(decl.name.clone(), val);
    }
    Ok(state)
}

fn diff_state(
    old: &BTreeMap<String, RuntimeValue>,
    new: &BTreeMap<String, RuntimeValue>,
) -> BTreeMap<String, RuntimeValue> {
    let mut changes = BTreeMap::new();
    for (k, v) in new {
        if old.get(k) != Some(v) {
            changes.insert(k.clone(), v.clone());
        }
    }
    changes
}

fn diff_trees(old: &RenderNode, new: &RenderNode, patches: &mut Vec<NodePatch>) -> bool {
    if old.id != new.id
        || old.kind != new.kind
        || old.active_branch != new.active_branch
        || old.children.len() != new.children.len()
    {
        return true;
    }
    if old.props != new.props {
        patches.push(NodePatch {
            id: new.id.clone(),
            props: new.props.clone(),
            active_branch: new.active_branch,
        });
    }
    for (oc, nc) in old.children.iter().zip(new.children.iter()) {
        if diff_trees(oc, nc, patches) {
            return true;
        }
    }
    false
}

fn render_view(
    app: &App,
    screen: &Screen,
    state: &BTreeMap<String, RuntimeValue>,
) -> Result<RenderNode, RuntimeError> {
    render_node(app, &screen.view, state)
}

fn render_node(
    app: &App,
    node: &ViewNode,
    state: &BTreeMap<String, RuntimeValue>,
) -> Result<RenderNode, RuntimeError> {
    let mut resolved_props = Vec::with_capacity(node.props.len());
    for prop in &node.props {
        resolved_props.push(resolve_prop(app, prop, state)?);
    }

    if node.kind == ViewKind::If {
        let cond_expr = node.condition.as_ref().ok_or_else(|| {
            RuntimeError::TypeError("if view node is missing a condition".to_string())
        })?;
        let cond_val = eval_expr_pure(cond_expr, state)?
            .as_bool()
            .ok_or_else(|| RuntimeError::TypeError("if condition must evaluate to :bool".to_string()))?;
        let branch = if cond_val {
            node.children.first()
        } else {
            node.children.get(1)
        }
        .ok_or_else(|| RuntimeError::TypeError("if view node must have 2 branches".to_string()))?;
        let rendered_branch = render_node(app, branch, state)?;
        return Ok(RenderNode {
            id: node.id.clone().unwrap_or_default(),
            kind: node.kind.as_str().to_string(),
            props: resolved_props,
            active_branch: Some(cond_val),
            children: vec![rendered_branch],
        });
    }

    let mut children = Vec::with_capacity(node.children.len());
    for child in &node.children {
        children.push(render_node(app, child, state)?);
    }

    Ok(RenderNode {
        id: node.id.clone().unwrap_or_default(),
        kind: node.kind.as_str().to_string(),
        props: resolved_props,
        active_branch: None,
        children,
    })
}

fn resolve_prop(
    app: &App,
    prop: &PropEntry,
    state: &BTreeMap<String, RuntimeValue>,
) -> Result<ResolvedProp, RuntimeError> {
    let is_color_prop = matches!(prop.name.as_str(), "bg" | "color");

    let (value, provenance) = match &prop.value {
        PropValue::Literal(lit) => {
            let provenance = PropProvenance::Literal {
                source: lit.to_sexpr_string(),
            };
            let value = match lit {
                LiteralValue::Str(s) if is_color_prop => ResolvedPropValue::Color {
                    light: s.clone(),
                    dark: s.clone(),
                },
                LiteralValue::Str(s) => ResolvedPropValue::String { value: s.clone() },
                LiteralValue::Int(i) => ResolvedPropValue::Number { value: *i as f64 },
                LiteralValue::Float(f) => ResolvedPropValue::Number { value: *f },
                LiteralValue::Bool(b) => ResolvedPropValue::Bool { value: *b },
                LiteralValue::Keyword(kw) => ResolvedPropValue::Keyword { value: kw.clone() },
            };
            (value, provenance)
        }
        PropValue::TokenRef {
            category,
            name,
            raw,
        } => {
            let provenance = PropProvenance::Token {
                token_ref: raw.clone(),
                category: category.as_str().to_string(),
                token_name: name.clone(),
            };
            let value = match category {
                TokenCategory::Color => {
                    let c = app
                        .tokens
                        .find_color(name)
                        .ok_or_else(|| RuntimeError::UnknownToken(raw.clone()))?;
                    ResolvedPropValue::Color {
                        light: c.light.clone(),
                        dark: c.dark.clone(),
                    }
                }
                TokenCategory::Space => {
                    let s = app
                        .tokens
                        .find_space(name)
                        .ok_or_else(|| RuntimeError::UnknownToken(raw.clone()))?;
                    ResolvedPropValue::Number { value: s.value }
                }
                TokenCategory::Radius => {
                    let r = app
                        .tokens
                        .find_radius(name)
                        .ok_or_else(|| RuntimeError::UnknownToken(raw.clone()))?;
                    ResolvedPropValue::Number { value: r.value }
                }
            };
            (value, provenance)
        }
        PropValue::IconRef { name, raw } => (
            ResolvedPropValue::Icon { name: name.clone() },
            PropProvenance::Literal {
                source: raw.clone(),
            },
        ),
        PropValue::ActionCall { name, args } => {
            let source = if args.is_empty() {
                format!("(call {name})")
            } else {
                let formatted_args: Vec<String> = args.iter().map(format_expr_brief).collect();
                format!("(call {name} {})", formatted_args.join(" "))
            };
            (
                ResolvedPropValue::Action { name: name.clone() },
                PropProvenance::Expression { source },
            )
        }
        PropValue::StateBind { name } => {
            let current = state
                .get(name)
                .ok_or_else(|| RuntimeError::UnknownState(name.clone()))?;
            let value = current
                .as_str()
                .ok_or_else(|| {
                    RuntimeError::TypeError(format!(
                        "state '{name}' bound to :bind must be :string, got :{}",
                        current.value_type().as_keyword()
                    ))
                })?
                .to_string();
            (
                ResolvedPropValue::StateBind {
                    state_name: name.clone(),
                    value,
                },
                PropProvenance::Expression {
                    source: name.clone(),
                },
            )
        }
        PropValue::Expr { expr, raw_source } => {
            let evaluated = eval_expr_pure(expr, state)?;
            let value = match evaluated {
                RuntimeValue::Str(s) if is_color_prop => ResolvedPropValue::Color {
                    light: s.clone(),
                    dark: s,
                },
                RuntimeValue::Str(s) => ResolvedPropValue::String { value: s },
                RuntimeValue::Int(i) => ResolvedPropValue::Number { value: i as f64 },
                RuntimeValue::Float(f) => ResolvedPropValue::Number { value: f },
                RuntimeValue::Bool(b) => ResolvedPropValue::Bool { value: b },
                RuntimeValue::Unit => ResolvedPropValue::String {
                    value: String::new(),
                },
            };
            (
                value,
                PropProvenance::Expression {
                    source: raw_source.clone(),
                },
            )
        }
    };

    Ok(ResolvedProp {
        name: prop.name.clone(),
        value,
        provenance,
    })
}

fn format_expr_brief(expr: &Expr) -> String {
    match expr {
        Expr::Int(i, _) => i.to_string(),
        Expr::Float(f, _) => format_number(*f),
        Expr::Bool(b, _) => b.to_string(),
        Expr::Str(s, _) => escape_string(s),
        Expr::Var(v, _) => v.clone(),
        _ => "<expr>".to_string(),
    }
}

fn eval_stmt_async<'a, H: CapabilityHost>(
    stmt: &'a Stmt,
    app: &'a App,
    screen: &'a Screen,
    state: &'a mut BTreeMap<String, RuntimeValue>,
    locals: &'a BTreeMap<String, RuntimeValue>,
    host: &'a H,
) -> Pin<Box<dyn Future<Output = Result<(), RuntimeError>> + Send + 'a>> {
    Box::pin(async move {
        match stmt {
            Stmt::Do { stmts, .. } => {
                for s in stmts {
                    eval_stmt_async(s, app, screen, state, locals, host).await?;
                }
                Ok(())
            }
            Stmt::Set { target, value, .. } => {
                let decl = screen
                    .states
                    .iter()
                    .find(|s| s.name == *target)
                    .ok_or_else(|| RuntimeError::UnknownState(target.clone()))?;
                let val = eval_expr_async(value, app, state, locals, host).await?;
                let coerced = val.coerce_to(decl.ty)?;
                state.insert(target.clone(), coerced);
                Ok(())
            }
            Stmt::Await { expr, .. } => {
                let _ = eval_expr_async(expr, app, state, locals, host).await?;
                Ok(())
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let c = eval_expr_async(cond, app, state, locals, host)
                    .await?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("if condition must evaluate to :bool".to_string())
                    })?;
                if c {
                    eval_stmt_async(then_branch, app, screen, state, locals, host).await
                } else if let Some(eb) = else_branch {
                    eval_stmt_async(eb, app, screen, state, locals, host).await
                } else {
                    Ok(())
                }
            }
            Stmt::Expr(expr) => {
                let _ = eval_expr_async(expr, app, state, locals, host).await?;
                Ok(())
            }
        }
    })
}

fn eval_expr_async<'a, H: CapabilityHost>(
    expr: &'a Expr,
    app: &'a App,
    state: &'a BTreeMap<String, RuntimeValue>,
    locals: &'a BTreeMap<String, RuntimeValue>,
    host: &'a H,
) -> Pin<Box<dyn Future<Output = Result<RuntimeValue, RuntimeError>> + Send + 'a>> {
    Box::pin(async move {
        match expr {
            Expr::Int(i, _) => Ok(RuntimeValue::Int(*i)),
            Expr::Float(f, _) => Ok(RuntimeValue::Float(*f)),
            Expr::Bool(b, _) => Ok(RuntimeValue::Bool(*b)),
            Expr::Str(s, _) => Ok(RuntimeValue::Str(s.clone())),
            Expr::Var(name, _) => locals
                .get(name)
                .or_else(|| state.get(name))
                .cloned()
                .ok_or_else(|| RuntimeError::UnknownVariable(name.clone())),
            Expr::Unary { op, expr, .. } => {
                let val = eval_expr_async(expr, app, state, locals, host).await?;
                eval_unary(*op, val)
            }
            Expr::Binary {
                op, left, right, ..
            } => match op {
                BinaryOp::And => {
                    let l = eval_expr_async(left, app, state, locals, host)
                        .await?
                        .as_bool()
                        .ok_or_else(|| {
                            RuntimeError::TypeError("and requires :bool operands".to_string())
                        })?;
                    if !l {
                        return Ok(RuntimeValue::Bool(false));
                    }
                    let r = eval_expr_async(right, app, state, locals, host)
                        .await?
                        .as_bool()
                        .ok_or_else(|| {
                            RuntimeError::TypeError("and requires :bool operands".to_string())
                        })?;
                    Ok(RuntimeValue::Bool(r))
                }
                BinaryOp::Or => {
                    let l = eval_expr_async(left, app, state, locals, host)
                        .await?
                        .as_bool()
                        .ok_or_else(|| {
                            RuntimeError::TypeError("or requires :bool operands".to_string())
                        })?;
                    if l {
                        return Ok(RuntimeValue::Bool(true));
                    }
                    let r = eval_expr_async(right, app, state, locals, host)
                        .await?
                        .as_bool()
                        .ok_or_else(|| {
                            RuntimeError::TypeError("or requires :bool operands".to_string())
                        })?;
                    Ok(RuntimeValue::Bool(r))
                }
                _ => {
                    let lv = eval_expr_async(left, app, state, locals, host).await?;
                    let rv = eval_expr_async(right, app, state, locals, host).await?;
                    eval_binary(*op, lv, rv)
                }
            },
            Expr::StrConcat { args, .. } => {
                let mut out = String::new();
                for arg in args {
                    let v = eval_expr_async(arg, app, state, locals, host).await?;
                    out.push_str(&v.to_display_string());
                }
                Ok(RuntimeValue::Str(out))
            }
            Expr::If {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                let c = eval_expr_async(cond, app, state, locals, host)
                    .await?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("if condition must evaluate to :bool".to_string())
                    })?;
                if c {
                    eval_expr_async(then_expr, app, state, locals, host).await
                } else {
                    eval_expr_async(else_expr, app, state, locals, host).await
                }
            }
            Expr::CallCapability {
                capability, args, ..
            } => {
                if !app.capabilities.iter().any(|c| c.name == *capability) {
                    return Err(RuntimeError::UndeclaredCapability(capability.clone()));
                }
                let mut eval_args = Vec::with_capacity(args.len());
                for arg in args {
                    eval_args.push(eval_expr_async(arg, app, state, locals, host).await?);
                }
                host.invoke(capability, &eval_args).await
            }
            Expr::CallUnknown { name, .. } => Err(RuntimeError::UnknownFunction(name.clone())),
        }
    })
}

fn eval_expr_pure(
    expr: &Expr,
    state: &BTreeMap<String, RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    match expr {
        Expr::Int(i, _) => Ok(RuntimeValue::Int(*i)),
        Expr::Float(f, _) => Ok(RuntimeValue::Float(*f)),
        Expr::Bool(b, _) => Ok(RuntimeValue::Bool(*b)),
        Expr::Str(s, _) => Ok(RuntimeValue::Str(s.clone())),
        Expr::Var(name, _) => state
            .get(name)
            .cloned()
            .ok_or_else(|| RuntimeError::UnknownVariable(name.clone())),
        Expr::Unary { op, expr, .. } => eval_unary(*op, eval_expr_pure(expr, state)?),
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinaryOp::And => {
                let l = eval_expr_pure(left, state)?.as_bool().ok_or_else(|| {
                    RuntimeError::TypeError("and requires :bool operands".to_string())
                })?;
                if !l {
                    return Ok(RuntimeValue::Bool(false));
                }
                let r = eval_expr_pure(right, state)?.as_bool().ok_or_else(|| {
                    RuntimeError::TypeError("and requires :bool operands".to_string())
                })?;
                Ok(RuntimeValue::Bool(r))
            }
            BinaryOp::Or => {
                let l = eval_expr_pure(left, state)?.as_bool().ok_or_else(|| {
                    RuntimeError::TypeError("or requires :bool operands".to_string())
                })?;
                if l {
                    return Ok(RuntimeValue::Bool(true));
                }
                let r = eval_expr_pure(right, state)?.as_bool().ok_or_else(|| {
                    RuntimeError::TypeError("or requires :bool operands".to_string())
                })?;
                Ok(RuntimeValue::Bool(r))
            }
            _ => {
                let lv = eval_expr_pure(left, state)?;
                let rv = eval_expr_pure(right, state)?;
                eval_binary(*op, lv, rv)
            }
        },
        Expr::StrConcat { args, .. } => {
            let mut out = String::new();
            for arg in args {
                out.push_str(&eval_expr_pure(arg, state)?.to_display_string());
            }
            Ok(RuntimeValue::Str(out))
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let c = eval_expr_pure(cond, state)?.as_bool().ok_or_else(|| {
                RuntimeError::TypeError("if condition must evaluate to :bool".to_string())
            })?;
            if c {
                eval_expr_pure(then_expr, state)
            } else {
                eval_expr_pure(else_expr, state)
            }
        }
        Expr::CallCapability { capability, .. } => Err(RuntimeError::CapabilityFailed {
            capability: capability.clone(),
            message: "capabilities cannot be invoked in pure view expressions".to_string(),
        }),
        Expr::CallUnknown { name, .. } => Err(RuntimeError::UnknownFunction(name.clone())),
    }
}

fn eval_unary(op: UnaryOp, val: RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    match (op, val) {
        (UnaryOp::Not, RuntimeValue::Bool(b)) => Ok(RuntimeValue::Bool(!b)),
        (UnaryOp::Neg, RuntimeValue::Int(i)) => Ok(RuntimeValue::Int(-i)),
        (UnaryOp::Neg, RuntimeValue::Float(f)) => Ok(RuntimeValue::Float(-f)),
        (UnaryOp::Not, other) => Err(RuntimeError::TypeError(format!(
            "not expects :bool, got :{}",
            other.value_type().as_keyword()
        ))),
        (UnaryOp::Neg, other) => Err(RuntimeError::TypeError(format!(
            "unary '-' expects :int or :float, got :{}",
            other.value_type().as_keyword()
        ))),
    }
}

fn eval_binary(
    op: BinaryOp,
    left: RuntimeValue,
    right: RuntimeValue,
) -> Result<RuntimeValue, RuntimeError> {
    match op {
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => match (left, right) {
            (RuntimeValue::Int(a), RuntimeValue::Int(b)) => match op {
                BinaryOp::Add => Ok(RuntimeValue::Int(a.wrapping_add(b))),
                BinaryOp::Sub => Ok(RuntimeValue::Int(a.wrapping_sub(b))),
                BinaryOp::Mul => Ok(RuntimeValue::Int(a.wrapping_mul(b))),
                BinaryOp::Div => {
                    if b == 0 {
                        Err(RuntimeError::DivisionByZero)
                    } else {
                        Ok(RuntimeValue::Int(a / b))
                    }
                }
                _ => unreachable!(),
            },
            (l, r) => match (l.as_f64(), r.as_f64()) {
                (Some(a), Some(b)) => match op {
                    BinaryOp::Add => Ok(RuntimeValue::Float(a + b)),
                    BinaryOp::Sub => Ok(RuntimeValue::Float(a - b)),
                    BinaryOp::Mul => Ok(RuntimeValue::Float(a * b)),
                    BinaryOp::Div => {
                        if b == 0.0 {
                            Err(RuntimeError::DivisionByZero)
                        } else {
                            Ok(RuntimeValue::Float(a / b))
                        }
                    }
                    _ => unreachable!(),
                },
                _ => Err(RuntimeError::TypeError(
                    "arithmetic operator requires numeric operands".to_string(),
                )),
            },
        },
        BinaryOp::Lt | BinaryOp::Lte | BinaryOp::Gt | BinaryOp::Gte => {
            let (Some(a), Some(b)) = (left.as_f64(), right.as_f64()) else {
                return Err(RuntimeError::TypeError(
                    "comparison operator requires numeric operands".to_string(),
                ));
            };
            let res = match op {
                BinaryOp::Lt => a < b,
                BinaryOp::Lte => a <= b,
                BinaryOp::Gt => a > b,
                BinaryOp::Gte => a >= b,
                _ => unreachable!(),
            };
            Ok(RuntimeValue::Bool(res))
        }
        BinaryOp::Eq | BinaryOp::Neq => {
            let eq = match (&left, &right) {
                (RuntimeValue::Int(a), RuntimeValue::Int(b)) => a == b,
                (RuntimeValue::Float(a), RuntimeValue::Float(b)) => a == b,
                (RuntimeValue::Int(a), RuntimeValue::Float(b)) => (*a as f64) == *b,
                (RuntimeValue::Float(a), RuntimeValue::Int(b)) => *a == (*b as f64),
                (RuntimeValue::Bool(a), RuntimeValue::Bool(b)) => a == b,
                (RuntimeValue::Str(a), RuntimeValue::Str(b)) => a == b,
                _ => {
                    return Err(RuntimeError::TypeError(format!(
                        "cannot compare :{} and :{}",
                        left.value_type().as_keyword(),
                        right.value_type().as_keyword()
                    )));
                }
            };
            Ok(RuntimeValue::Bool(if op == BinaryOp::Eq { eq } else { !eq }))
        }
        BinaryOp::And | BinaryOp::Or => unreachable!("handled with short-circuiting"),
    }
}
