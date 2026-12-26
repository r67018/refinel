//! Structured random `.rfl` generation and batched breadth-first shrinking.
//!
//! Running native SwiftUI/Compose toolchains for every shrunken candidate is
//! prohibitively expensive. `shrink_failing_app_batched` enumerates one-step
//! shrink candidates, filters them quickly with `verify_app_for_target`, and
//! evaluates a small, diverse frontier per round in one batched call.

use crate::TraceStep;
use crate::layout::LayoutApp;
use refinel_core::{TargetId, parse_app, verify_app_for_target};
use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GenKind {
    VStack,
    HStack,
    ZStack,
    Box,
    Grid,
    Text,
    Button,
    Toggle,
    TextField,
    Spacer,
    If { cond: String },
    For { item: String, items: String },
}

impl GenKind {
    fn tag(&self) -> &'static str {
        match self {
            Self::VStack => "vstack",
            Self::HStack => "hstack",
            Self::ZStack => "zstack",
            Self::Box => "box",
            Self::Grid => "grid",
            Self::Text => "text",
            Self::Button => "button",
            Self::Toggle => "toggle",
            Self::TextField => "text-field",
            Self::Spacer => "spacer",
            Self::If { .. } => "if",
            Self::For { .. } => "for",
        }
    }

    fn is_container(&self) -> bool {
        matches!(
            self,
            Self::VStack | Self::HStack | Self::ZStack | Self::Box | Self::Grid
        )
    }

    fn is_flow_wrapper(&self) -> bool {
        matches!(self, Self::If { .. } | Self::For { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GenNode {
    pub id: String,
    pub kind: GenKind,
    /// Raw `.rfl` property values in source order, e.g. `("width", "80")`.
    pub props: Vec<(String, String)>,
    pub children: Vec<GenNode>,
}

impl GenNode {
    pub fn new(id: impl Into<String>, kind: GenKind) -> Self {
        Self {
            id: id.into(),
            kind,
            props: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn prop(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.props.push((name.into(), value.into()));
        self
    }

    pub fn child(mut self, child: GenNode) -> Self {
        self.children.push(child);
        self
    }

    pub fn get_prop(&self, name: &str) -> Option<&str> {
        self.props
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn node_count(&self) -> usize {
        1 + self.children.iter().map(Self::node_count).sum::<usize>()
    }

    pub fn prop_count(&self) -> usize {
        self.props.len() + self.children.iter().map(Self::prop_count).sum::<usize>()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GenApp {
    pub name: String,
    pub root: GenNode,
    pub steps: Vec<TraceStep>,
}

impl GenApp {
    pub fn new(name: impl Into<String>, root: GenNode, steps: Vec<TraceStep>) -> Self {
        Self {
            name: name.into(),
            root,
            steps,
        }
    }

    pub fn node_count(&self) -> usize {
        self.root.node_count()
    }

    pub fn prop_count(&self) -> usize {
        self.root.prop_count()
    }

    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    fn metric(&self) -> (usize, usize, usize) {
        (self.node_count(), self.step_count(), self.prop_count())
    }

    pub fn to_rfl(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "(app {}", self.name);
        out.push_str("  (state flow_flag :bool true)\n");
        out.push_str("  (state gen_toggle :bool false)\n");
        out.push_str("  (state gen_text :string \"\")\n");
        out.push_str("  (state gen_count :int 0)\n");
        out.push_str("  (state gen_items (list :string) [\"A\" \"B\"])\n");
        out.push_str("  (action gen_toggle_flow [] (set! flow_flag (not flow_flag)))\n");
        out.push_str("  (action gen_bump [] (set! gen_count (+ gen_count 1)))\n");
        let _ = writeln!(out, "  (screen {}Home", self.name);
        out.push_str("    (view\n");
        render_gen_node(&self.root, 3, &mut out);
        out.push_str("\n    )))\n");
        out
    }

    pub fn to_layout_app(&self) -> LayoutApp {
        LayoutApp {
            name: self.name.clone(),
            rfl: self.to_rfl(),
            steps: self.steps.clone(),
        }
    }

    /// Generates a deterministic, valid `.rfl` app and operation sequence from
    /// a seed. This is the seed-driven structured random generator used by the
    /// parity batch tests and the shrinker.
    pub fn from_seed(seed: u64) -> Self {
        for attempt in 0..64u64 {
            let mixed = seed
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(attempt.wrapping_mul(0xBF58_476D_1CE4_E5B9));
            let app = build_random_app(seed, mixed);
            if validate_gen_app(&app).is_ok() && geometry_plausible(&app.root) {
                return app;
            }
        }
        GenApp::new(
            format!("GenFallback{seed}"),
            GenNode::new("root", GenKind::VStack)
                .prop("ignores-safe-area", "true")
                .prop("width", ":fill")
                .prop("height", ":fill")
                .prop("padding", "12")
                .prop("gap", "8")
                .prop("bg", "\"#ffffff\"")
                .child(
                    GenNode::new("fallback_box", GenKind::Box)
                        .prop("width", "80")
                        .prop("height", "24")
                        .prop("bg", "\"#ef4444\""),
                ),
            vec![TraceStep::InspectState],
        )
    }
}

/// Generates one valid random app per seed.
pub fn generate_random_apps(seeds: &[u64]) -> Vec<GenApp> {
    seeds.iter().map(|seed| GenApp::from_seed(*seed)).collect()
}

fn render_gen_node(node: &GenNode, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    let _ = write!(out, "{pad}({}", node.kind.tag());
    if !node.id.is_empty() {
        let _ = write!(out, " :id \"{}\"", node.id);
    }
    for (name, value) in &node.props {
        let _ = write!(out, " :{name} {value}");
    }
    match &node.kind {
        GenKind::If { cond } => {
            let _ = write!(out, " {cond}");
        }
        GenKind::For { item, items } => {
            let _ = write!(out, " [{item} {items}] :key {item}");
        }
        _ => {}
    }
    if node.children.is_empty() {
        out.push(')');
        return;
    }
    for child in &node.children {
        out.push('\n');
        render_gen_node(child, indent + 1, out);
    }
    let _ = write!(out, "\n{pad})");
}

fn prop_numeric(node: &GenNode, name: &str) -> bool {
    node.get_prop(name).is_some_and(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.starts_with(':') || trimmed.ends_with('%') {
            return false;
        }
        trimmed.parse::<f64>().is_ok()
    })
}

fn has_prop(node: &GenNode, name: &str) -> bool {
    node.get_prop(name).is_some()
}

fn has_dimension(node: &GenNode, axis: &str) -> bool {
    has_prop(node, axis)
        || has_prop(node, &format!("min-{axis}"))
        || has_prop(node, &format!("max-{axis}"))
        || prop_numeric(node, axis)
}

/// Rejects candidates that would obviously collapse fixed leaves to zero size.
fn geometry_plausible(node: &GenNode) -> bool {
    let self_ok = match node.kind {
        GenKind::Box if node.children.is_empty() => {
            let has_w = has_dimension(node, "width");
            let has_h = has_dimension(node, "height");
            let has_flex = has_prop(node, "flex");
            (has_w && has_h) || (has_flex && (has_w || has_h))
        }
        GenKind::Spacer => {
            let has_flex = has_prop(node, "flex");
            has_flex || (has_dimension(node, "width") && has_dimension(node, "height"))
        }
        _ => true,
    };
    self_ok && node.children.iter().all(geometry_plausible)
}

fn collect_all_ids(node: &GenNode, out: &mut BTreeSet<String>) {
    if !node.id.is_empty() {
        out.insert(node.id.clone());
    }
    for child in &node.children {
        collect_all_ids(child, out);
    }
}

fn step_target_id(step: &TraceStep) -> Option<&str> {
    match step {
        TraceStep::Tap { node_id }
        | TraceStep::ToggleControl { node_id }
        | TraceStep::InputText { node_id, .. } => Some(node_id.as_str()),
        TraceStep::InspectState | TraceStep::AdvanceTimeMs { .. } => None,
    }
}

fn prune_dangling_steps(app: &mut GenApp) {
    let mut ids = BTreeSet::new();
    collect_all_ids(&app.root, &mut ids);
    app.steps.retain(|step| {
        let Some(target) = step_target_id(step) else {
            return true;
        };
        if ids.contains(target) {
            return true;
        }
        target
            .split_once('#')
            .is_some_and(|(base, _)| ids.contains(base))
    });
    if app.steps.is_empty() {
        app.steps.push(TraceStep::InspectState);
    }
}

/// Validates a generated candidate through the canonical parser/verifier for
/// all compilation targets.
pub fn validate_gen_app(app: &GenApp) -> Result<(), String> {
    if app.steps.is_empty() {
        return Err("steps must not be empty".to_string());
    }
    if !geometry_plausible(&app.root) {
        return Err("layout leaf has no usable size".to_string());
    }
    let layout = app.to_layout_app();
    let parsed = parse_app(&layout.rfl).map_err(|e| format!("parse error: {e:?}"))?;
    for target in [None, Some(TargetId::SwiftUi), Some(TargetId::Compose)] {
        let report = verify_app_for_target(&layout.rfl, &parsed, target);
        if !report.valid {
            return Err(format!(
                "verify failed for {target:?}: {:?}",
                report.diagnostics
            ));
        }
    }
    Ok(())
}

struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0xA5A5_5A5A_1234_5678,
        }
    }

    fn next(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.state >> 16
    }

    fn pick(&mut self, max: usize) -> usize {
        (self.next() as usize) % max
    }
}

const BG_COLORS: [&str; 5] = [
    "\"#ef4444\"",
    "\"#22c55e\"",
    "\"#3b82f6\"",
    "\"#f59e0b\"",
    "\"#8b5cf6\"",
];

struct RandomBuilder {
    rng: Rng,
    next_id: usize,
    has_if: bool,
}

impl RandomBuilder {
    fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            next_id: 0,
            has_if: false,
        }
    }

    fn id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}{}", self.next_id);
        self.next_id += 1;
        id
    }

    fn leaf(&mut self, force_kind: Option<usize>) -> GenNode {
        let kind = force_kind.unwrap_or_else(|| self.rng.pick(5));
        match kind {
            0 => {
                let width = [56, 64, 72, 80][self.rng.pick(4)];
                let height = [20, 24, 28][self.rng.pick(3)];
                let bg = BG_COLORS[self.rng.pick(BG_COLORS.len())];
                GenNode::new(self.id("box"), GenKind::Box)
                    .prop("width", width.to_string())
                    .prop("height", height.to_string())
                    .prop("bg", bg)
            }
            1 => {
                let value = ["A", "AB", "ABCD"][self.rng.pick(3)];
                let size = [12, 14, 16][self.rng.pick(3)];
                GenNode::new(self.id("text"), GenKind::Text)
                    .prop("value", format!("\"{value}\""))
                    .prop("font", "\"RefinelAhem\"")
                    .prop("size", size.to_string())
                    .prop("color", "\"#111111\"")
            }
            2 => {
                let bg = BG_COLORS[self.rng.pick(BG_COLORS.len())];
                let width = [64, 72, 80][self.rng.pick(3)];
                GenNode::new(self.id("btn"), GenKind::Button)
                    .prop("label", "\"Go\"")
                    .prop("font", "\"RefinelAhem\"")
                    .prop("size", "12")
                    .prop("color", "\"#ffffff\"")
                    .prop("bg", bg)
                    .prop("width", width.to_string())
                    .prop("height", "24")
                    .prop("padding", "0")
                    .prop("on-tap", "(call gen_bump)")
            }
            3 => GenNode::new(self.id("toggle"), GenKind::Toggle)
                .prop("label", "\"T\"")
                .prop("bind", "gen_toggle")
                .prop("height", "24"),
            _ => GenNode::new(self.id("field"), GenKind::TextField)
                .prop("bind", "gen_text")
                .prop("placeholder", "\"Type\"")
                .prop("width", "120")
                .prop("height", "24"),
        }
    }

    fn container(&mut self, kind: usize) -> GenNode {
        let id = self.id("col");
        let bg = BG_COLORS[self.rng.pick(BG_COLORS.len())];
        match kind {
            0 => {
                // vstack with 2-3 leaves
                let count = 2 + self.rng.pick(2);
                let mut node = GenNode::new(id, GenKind::VStack)
                    .prop("width", "260")
                    .prop("height", "104")
                    .prop("gap", "4")
                    .prop("padding", "6")
                    .prop("bg", bg);
                for _ in 0..count {
                    let kind = self.rng.pick(5);
                    node = node.child(self.leaf(Some(kind)));
                }
                if self.rng.pick(3) == 0 {
                    node = node
                        .prop("clip", "true")
                        .prop("radius", "8")
                        .prop("border", "1")
                        .prop("border-color", "\"#64748b\"");
                }
                node
            }
            1 => {
                // hstack with 2 leaves
                let mut node = GenNode::new(id, GenKind::HStack)
                    .prop("width", "280")
                    .prop("height", "56")
                    .prop("gap", "6")
                    .prop("padding", "6")
                    .prop("align", ":center")
                    .prop("bg", bg);
                node = node.child(self.leaf(None)).child(self.leaf(None));
                if self.rng.pick(4) == 0 {
                    node = node
                        .prop("clip", "true")
                        .prop("shadow", "40")
                        .prop("shadow-color", "\"#000000\"")
                        .prop("radius", "8");
                }
                node
            }
            2 => {
                // zstack with overlapping leaves
                GenNode::new(id, GenKind::ZStack)
                    .prop("width", "200")
                    .prop("height", "80")
                    .prop("align", ":center")
                    .prop("padding", "6")
                    .prop("bg", bg)
                    .child(self.leaf(Some(0)))
                    .child(self.leaf(Some(1)))
            }
            _ => {
                // grid with 2-3 boxes
                let count = 2 + self.rng.pick(2);
                let mut node = GenNode::new(id, GenKind::Grid)
                    .prop("columns", "2")
                    .prop("column-gap", "4")
                    .prop("row-gap", "4")
                    .prop("padding", "6")
                    .prop("width", "280")
                    .prop("height", "104")
                    .prop("bg", bg);
                for _ in 0..count {
                    node = node.child(
                        GenNode::new(self.id("gitem"), GenKind::Box)
                            .prop("width", "72")
                            .prop("height", "24")
                            .prop("bg", BG_COLORS[self.rng.pick(BG_COLORS.len())]),
                    );
                }
                node
            }
        }
    }

    fn if_node(&mut self) -> GenNode {
        self.has_if = true;
        let id = self.id("if");
        let leaf_kind = self.rng.pick(2);
        let then_leaf = self.leaf(Some(leaf_kind));
        let else_box = GenNode::new(self.id("fallback"), GenKind::Box)
            .prop("width", "64")
            .prop("height", "24")
            .prop("bg", "\"#94a3b8\"");
        GenNode::new(
            id,
            GenKind::If {
                cond: "flow_flag".to_string(),
            },
        )
        .child(then_leaf)
        .child(else_box)
    }

    fn for_node(&mut self) -> GenNode {
        let id = self.id("for");
        let body = GenNode::new(self.id("for_text"), GenKind::Text)
            .prop("value", "item")
            .prop("font", "\"RefinelAhem\"")
            .prop("size", "14")
            .prop("color", "\"#111111\"");
        GenNode::new(
            id,
            GenKind::For {
                item: "item".to_string(),
                items: "gen_items".to_string(),
            },
        )
        .child(body)
    }
}

fn build_random_app(seed: u64, mixed: u64) -> GenApp {
    let mut builder = RandomBuilder::new(mixed);
    let child_count = 2 + builder.rng.pick(2);
    let mut root = GenNode::new("root", GenKind::VStack)
        .prop("ignores-safe-area", "true")
        .prop("width", ":fill")
        .prop("height", ":fill")
        .prop("padding", "12")
        .prop("gap", "8")
        .prop("align", ":top-leading")
        .prop("bg", "\"#ffffff\"");
    for _ in 0..child_count {
        let pick = builder.rng.pick(8);
        let child = match pick {
            0..=4 => builder.leaf(Some(pick)),
            5 => {
                let container_kind = builder.rng.pick(4);
                builder.container(container_kind)
            }
            6 => builder.if_node(),
            _ => builder.for_node(),
        };
        root = root.child(child);
    }
    if builder.has_if {
        root = root.child(
            GenNode::new("flow_tap_btn", GenKind::Button)
                .prop("label", "\"Flip\"")
                .prop("font", "\"RefinelAhem\"")
                .prop("size", "12")
                .prop("color", "\"#ffffff\"")
                .prop("bg", "\"#3b82f6\"")
                .prop("width", "72")
                .prop("height", "24")
                .prop("padding", "0")
                .prop("on-tap", "(call gen_toggle_flow)"),
        );
    }

    let mut targets = Vec::new();
    collect_random_targets(&root, false, &mut targets);
    let mut steps = vec![TraceStep::InspectState];
    if !targets.is_empty() {
        let count = 1 + builder.rng.pick(2);
        for idx in 0..count {
            let target = &targets[(idx + builder.rng.pick(targets.len())) % targets.len()];
            steps.push(match target.0 {
                0 => TraceStep::Tap {
                    node_id: target.1.clone(),
                },
                1 => TraceStep::ToggleControl {
                    node_id: target.1.clone(),
                },
                _ => TraceStep::InputText {
                    node_id: target.1.clone(),
                    value: "abc".to_string(),
                },
            });
        }
    }
    steps.push(TraceStep::InspectState);
    if builder.has_if {
        steps.push(TraceStep::Tap {
            node_id: "flow_tap_btn".to_string(),
        });
        steps.push(TraceStep::InspectState);
    }
    GenApp::new(format!("GenS{seed}"), root, steps)
}

fn collect_random_targets(node: &GenNode, in_for: bool, out: &mut Vec<(u8, String)>) {
    let suffix = if in_for { "#A" } else { "" };
    match node.kind {
        GenKind::Button => out.push((0, format!("{}{}", node.id, suffix))),
        GenKind::Toggle => out.push((1, format!("{}{}", node.id, suffix))),
        GenKind::TextField => out.push((2, format!("{}{}", node.id, suffix))),
        GenKind::If { .. } => {
            if let Some(then_branch) = node.children.first() {
                collect_random_targets(then_branch, in_for, out);
            }
            return;
        }
        GenKind::For { .. } => {
            if let Some(body) = node.children.first() {
                collect_random_targets(body, true, out);
            }
            return;
        }
        _ => {}
    }
    for child in &node.children {
        collect_random_targets(child, in_for, out);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShrinkAxis {
    DeleteSubtree,
    DeleteSibling,
    FlattenWrapper,
    SimplifyFlow,
    RemoveStep,
    RemoveProp,
}

impl ShrinkAxis {
    pub fn label(self) -> &'static str {
        match self {
            Self::DeleteSubtree => "delete_subtree",
            Self::DeleteSibling => "delete_sibling",
            Self::FlattenWrapper => "flatten_wrapper",
            Self::SimplifyFlow => "simplify_flow",
            Self::RemoveStep => "remove_step",
            Self::RemoveProp => "remove_prop",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShrinkRound {
    pub round: usize,
    pub batch_size: usize,
    pub failures: usize,
    pub accepted_axis: ShrinkAxis,
    pub accepted_nodes: usize,
    pub accepted_steps: usize,
    pub accepted_props: usize,
    pub error: String,
}

#[derive(Debug, Clone)]
pub struct ShrinkReport {
    pub initial_nodes: usize,
    pub initial_steps: usize,
    pub initial_props: usize,
    pub minimal: GenApp,
    pub final_error: Option<String>,
    pub rounds: Vec<ShrinkRound>,
    pub total_candidates_evaluated: usize,
    pub total_batches: usize,
    pub elapsed: Duration,
}

impl ShrinkReport {
    pub fn minimal_nodes(&self) -> usize {
        self.minimal.node_count()
    }

    pub fn minimal_steps(&self) -> usize {
        self.minimal.step_count()
    }

    pub fn minimal_props(&self) -> usize {
        self.minimal.prop_count()
    }
}

/// Formats a compact report suitable for a test log or issue comment.
pub fn format_shrink_report(report: &ShrinkReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "shrink report: {} nodes/{} steps/{} props -> {} nodes/{} steps/{} props in {} rounds ({} batches, {} candidates, {:.3}s)",
        report.initial_nodes,
        report.initial_steps,
        report.initial_props,
        report.minimal_nodes(),
        report.minimal_steps(),
        report.minimal_props(),
        report.rounds.len(),
        report.total_batches,
        report.total_candidates_evaluated,
        report.elapsed.as_secs_f64(),
    );
    for round in &report.rounds {
        let _ = writeln!(
            out,
            "  round {}: batch={} failures={} accepted={} (nodes={}, steps={}, props={})",
            round.round,
            round.batch_size,
            round.failures,
            round.accepted_axis.label(),
            round.accepted_nodes,
            round.accepted_steps,
            round.accepted_props,
        );
    }
    if let Some(error) = &report.final_error {
        let _ = writeln!(out, "  error: {error}");
    }
    let _ = writeln!(out, "  minimal app:\n{}", report.minimal.to_rfl());
    let _ = writeln!(out, "  minimal steps: {:?}", report.minimal.steps);
    out
}

fn collect_paths(node: &GenNode, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    out.push(path.clone());
    for (idx, child) in node.children.iter().enumerate() {
        path.push(idx);
        collect_paths(child, path, out);
        path.pop();
    }
}

fn get_node<'a>(node: &'a GenNode, path: &[usize]) -> &'a GenNode {
    let mut cur = node;
    for &idx in path {
        cur = &cur.children[idx];
    }
    cur
}

fn get_node_mut<'a>(node: &'a mut GenNode, path: &[usize]) -> &'a mut GenNode {
    let mut cur = node;
    for &idx in path {
        cur = &mut cur.children[idx];
    }
    cur
}

fn replace_node(node: &mut GenNode, path: &[usize], replacement: GenNode) {
    if path.is_empty() {
        *node = replacement;
        return;
    }
    let parent = get_node_mut(node, &path[..path.len() - 1]);
    parent.children[path[path.len() - 1]] = replacement;
}

fn delete_node(node: &mut GenNode, path: &[usize]) -> bool {
    if path.is_empty() {
        return false;
    }
    let parent = get_node_mut(node, &path[..path.len() - 1]);
    let idx = path[path.len() - 1];
    if idx >= parent.children.len() {
        return false;
    }
    parent.children.remove(idx);
    true
}

fn flatten_node(node: &mut GenNode, path: &[usize]) -> bool {
    if path.is_empty() {
        if node.children.len() == 1 {
            let only = node.children.remove(0);
            *node = only;
            return true;
        }
        return false;
    }
    let parent_path = &path[..path.len() - 1];
    if get_node(node, parent_path).kind.is_flow_wrapper() {
        return false;
    }
    let node_path = path;
    let children = get_node(node, node_path).children.clone();
    if children.is_empty() {
        return false;
    }
    let parent = get_node_mut(node, parent_path);
    let idx = node_path[node_path.len() - 1];
    parent.children.splice(idx..=idx, children);
    true
}

fn simplify_flow_node(node: &mut GenNode, path: &[usize], branch: usize) -> bool {
    let target = get_node(node, path);
    match target.kind {
        GenKind::If { .. } => {
            if branch >= target.children.len() {
                return false;
            }
            let child = target.children[branch].clone();
            replace_node(node, path, child);
            true
        }
        GenKind::For { .. } => {
            if branch != 0 || target.children.is_empty() {
                return false;
            }
            let child = target.children[0].clone();
            replace_node(node, path, child);
            true
        }
        _ => false,
    }
}

fn is_decoration_prop(name: &str) -> bool {
    name.starts_with("shadow")
        || name.starts_with("padding")
        || name.starts_with("margin")
        || matches!(
            name,
            "bg" | "border"
                | "border-top"
                | "border-right"
                | "border-bottom"
                | "border-left"
                | "border-color"
                | "border-style"
                | "radius"
                | "clip"
                | "color"
                | "font"
                | "size"
                | "gap"
                | "align"
                | "justify"
                | "a11y-label"
                | "shadow"
        )
}

#[derive(Debug, Clone)]
struct Candidate {
    app: GenApp,
    axis: ShrinkAxis,
}

fn add_candidate(
    candidates: &mut Vec<Candidate>,
    seen: &mut HashSet<GenApp>,
    app: GenApp,
    axis: ShrinkAxis,
) {
    let mut app = app;
    prune_dangling_steps(&mut app);
    if app.steps.is_empty() || !geometry_plausible(&app.root) {
        return;
    }
    if validate_gen_app(&app).is_err() {
        return;
    }
    if seen.insert(app.clone()) {
        candidates.push(Candidate { app, axis });
    }
}

fn essential_prop_names(node: &GenNode) -> Vec<&'static str> {
    match node.kind {
        GenKind::Box if node.children.is_empty() => {
            let has_flex = has_prop(node, "flex");
            let mut out = Vec::new();
            if has_flex {
                out.push("flex");
                if has_prop(node, "height") {
                    out.push("height");
                } else if has_prop(node, "width") {
                    out.push("width");
                }
            } else {
                out.push("width");
                out.push("height");
            }
            out
        }
        GenKind::Button => vec!["label"],
        GenKind::Toggle | GenKind::TextField => vec!["bind"],
        GenKind::Text => vec!["value", "font"],
        GenKind::Spacer => vec!["width", "height"],
        _ => Vec::new(),
    }
}

fn generate_candidates(current: &GenApp) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    collect_paths(&current.root, &mut Vec::new(), &mut paths);

    // 1) Delete subtree.
    for path in paths.iter().filter(|p| !p.is_empty()) {
        let mut app = current.clone();
        if delete_node(&mut app.root, path) {
            add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::DeleteSubtree);
        }
    }

    // 2) Delete siblings (keep one child) under non-flow containers.
    for path in &paths {
        let node = get_node(&current.root, path);
        if node.kind.is_flow_wrapper() || node.children.len() <= 1 {
            continue;
        }
        for keep in 0..node.children.len() {
            let mut app = current.clone();
            let target = get_node_mut(&mut app.root, path);
            let kept = target.children.remove(keep);
            target.children = vec![kept];
            add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::DeleteSibling);
        }
        // Truncate trailing siblings in one step (common in noisy wrappers).
        for keep_count in 2..node.children.len() {
            let mut app = current.clone();
            get_node_mut(&mut app.root, path)
                .children
                .truncate(keep_count);
            add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::DeleteSibling);
        }
    }

    // 3) Flatten intermediate wrapper containers and promote children.
    for path in &paths {
        let node = get_node(&current.root, path);
        if !node.kind.is_container() {
            continue;
        }
        let mut app = current.clone();
        if flatten_node(&mut app.root, path) {
            add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::FlattenWrapper);
        }
    }

    // 4) Simplify control flow wrappers.
    for path in &paths {
        let node = get_node(&current.root, path);
        match node.kind {
            GenKind::If { .. } => {
                for branch in 0..node.children.len().min(2) {
                    let mut app = current.clone();
                    if simplify_flow_node(&mut app.root, path, branch) {
                        add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::SimplifyFlow);
                    }
                }
            }
            GenKind::For { .. } => {
                let mut app = current.clone();
                if simplify_flow_node(&mut app.root, path, 0) {
                    add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::SimplifyFlow);
                }
            }
            _ => {}
        }
    }

    // 5) Delete operation steps (one at a time and keep-only-one).
    if current.steps.len() > 1 {
        for idx in 0..current.steps.len() {
            let mut app = current.clone();
            app.steps.remove(idx);
            add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::RemoveStep);
        }
        if current.steps.len() > 2 {
            for idx in 0..current.steps.len() {
                let mut app = current.clone();
                app.steps = vec![current.steps[idx].clone()];
                add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::RemoveStep);
            }
        }
    }

    // 6) Remove decoration properties (single prop and whole decoration set).
    for path in &paths {
        let node = get_node(&current.root, path);
        if node.props.is_empty() {
            continue;
        }
        for idx in 0..node.props.len() {
            let mut app = current.clone();
            get_node_mut(&mut app.root, path).props.remove(idx);
            add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::RemoveProp);
        }
        if node.props.iter().any(|(name, _)| is_decoration_prop(name)) {
            let mut app = current.clone();
            get_node_mut(&mut app.root, path)
                .props
                .retain(|(name, _)| !is_decoration_prop(name));
            add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::RemoveProp);
        }
        let essential = essential_prop_names(node);
        if node
            .props
            .iter()
            .any(|(name, _)| !essential.contains(&name.as_str()))
        {
            let mut app = current.clone();
            get_node_mut(&mut app.root, path)
                .props
                .retain(|(name, _)| essential.contains(&name.as_str()));
            add_candidate(&mut candidates, &mut seen, app, ShrinkAxis::RemoveProp);
        }
    }

    candidates
}

fn select_frontier(
    mut candidates: Vec<Candidate>,
    batch_size: usize,
    current_metric: (usize, usize, usize),
) -> Vec<Candidate> {
    candidates.retain(|candidate| candidate.app.metric() < current_metric);
    candidates.sort_by(|a, b| {
        a.app
            .metric()
            .cmp(&b.app.metric())
            .then_with(|| a.axis.cmp(&b.axis))
    });
    let mut selected: Vec<Candidate> = Vec::with_capacity(batch_size);
    let mut selected_keys: HashSet<GenApp> = HashSet::new();
    let axes = [
        ShrinkAxis::DeleteSubtree,
        ShrinkAxis::DeleteSibling,
        ShrinkAxis::FlattenWrapper,
        ShrinkAxis::SimplifyFlow,
        ShrinkAxis::RemoveStep,
        ShrinkAxis::RemoveProp,
    ];
    for axis in axes {
        if selected.len() >= batch_size {
            break;
        }
        if let Some(candidate) = candidates.iter().find(|c| c.axis == axis)
            && selected_keys.insert(candidate.app.clone())
        {
            selected.push(candidate.clone());
        }
    }
    for candidate in candidates {
        if selected.len() >= batch_size {
            break;
        }
        if selected_keys.insert(candidate.app.clone()) {
            selected.push(candidate);
        }
    }
    selected.sort_by(|a, b| {
        a.app
            .metric()
            .cmp(&b.app.metric())
            .then_with(|| a.axis.cmp(&b.axis))
    });
    selected
}

/// Breadth-first batched shrinking.
///
/// Each round enumerates one-step smaller candidates, filters them with
/// `verify_app_for_target`, and evaluates a diverse frontier of at most
/// `batch_size` candidates in a single `eval_batch` call. The smallest failing
/// candidate (node count, then step count, then prop count) becomes the next
/// current solution.
pub fn shrink_failing_app_batched<F>(
    initial: &GenApp,
    batch_size: usize,
    mut eval_batch: F,
) -> ShrinkReport
where
    F: FnMut(&[GenApp]) -> Vec<Option<String>>,
{
    assert!(batch_size > 0, "batch_size must be greater than zero");
    let started = Instant::now();
    let initial_metric = initial.metric();
    let mut current = initial.clone();
    let mut final_error = None;
    let mut rounds = Vec::new();
    let mut total_candidates_evaluated = 0usize;
    let mut total_batches = 0usize;

    for round_idx in 1..=256 {
        let candidates = generate_candidates(&current);
        let frontier = select_frontier(candidates, batch_size, current.metric());
        if frontier.is_empty() {
            break;
        }
        let batch: Vec<GenApp> = frontier.iter().map(|c| c.app.clone()).collect();
        let results = eval_batch(&batch);
        assert_eq!(
            results.len(),
            batch.len(),
            "eval_batch must return exactly one result per candidate"
        );
        total_batches += 1;
        total_candidates_evaluated += batch.len();
        let mut failures = Vec::new();
        for (candidate, error) in frontier.iter().zip(results) {
            if let Some(error) = error {
                failures.push((candidate, error));
            }
        }
        if failures.is_empty() {
            break;
        }
        failures.sort_by(|(a, _), (b, _)| {
            a.app
                .metric()
                .cmp(&b.app.metric())
                .then_with(|| a.axis.cmp(&b.axis))
        });
        let (best, best_error) = failures[0].clone();
        let accepted_metric = best.app.metric();
        if accepted_metric >= current.metric() {
            break;
        }
        final_error = Some(best_error.clone());
        rounds.push(ShrinkRound {
            round: round_idx,
            batch_size: batch.len(),
            failures: failures.len(),
            accepted_axis: best.axis,
            accepted_nodes: accepted_metric.0,
            accepted_steps: accepted_metric.1,
            accepted_props: accepted_metric.2,
            error: best_error,
        });
        current = best.app.clone();
    }

    ShrinkReport {
        initial_nodes: initial_metric.0,
        initial_steps: initial_metric.1,
        initial_props: initial_metric.2,
        minimal: current,
        final_error,
        rounds,
        total_candidates_evaluated,
        total_batches,
        elapsed: started.elapsed(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complex_sample_app() -> GenApp {
        let noise_tree = GenNode::new("noise_col", GenKind::VStack)
            .prop("width", "220")
            .prop("height", "110")
            .prop("padding", "8")
            .prop("gap", "4")
            .prop("bg", "\"#e2e8f0\"")
            .prop("clip", "true")
            .prop("shadow", "35")
            .prop("border", "1")
            .prop("border-color", "\"#94a3b8\"")
            .child(
                GenNode::new("noise_text", GenKind::Text)
                    .prop("value", "\"NOISE\"")
                    .prop("font", "\"RefinelAhem\"")
                    .prop("size", "12")
                    .prop("color", "\"#111111\""),
            )
            .child(
                GenNode::new("noise_row", GenKind::HStack)
                    .prop("gap", "4")
                    .child(
                        GenNode::new("noise_box_a", GenKind::Box)
                            .prop("width", "40")
                            .prop("height", "20")
                            .prop("bg", "\"#f59e0b\""),
                    )
                    .child(
                        GenNode::new("noise_box_b", GenKind::Box)
                            .prop("width", "40")
                            .prop("height", "20")
                            .prop("bg", "\"#22c55e\""),
                    ),
            )
            .child(
                GenNode::new("noise_toggle", GenKind::Toggle)
                    .prop("label", "\"T\"")
                    .prop("bind", "gen_toggle"),
            );

        let bug_row = GenNode::new("target_row", GenKind::HStack)
            .prop("width", "280")
            .prop("height", "80")
            .prop("gap", "6")
            .prop("padding", "6")
            .prop("align", ":center")
            .prop("bg", "\"#f1f5f9\"")
            .prop("clip", "true")
            .prop("shadow", "50")
            .prop("radius", "10")
            .prop("border", "1")
            .child(
                GenNode::new("flex_item", GenKind::Box)
                    .prop("flex", "1")
                    .prop("height", "24")
                    .prop("bg", "\"#ef4444\""),
            )
            .child(
                GenNode::new("action_btn", GenKind::Button)
                    .prop("label", "\"Go\"")
                    .prop("font", "\"RefinelAhem\"")
                    .prop("size", "12")
                    .prop("color", "\"#ffffff\"")
                    .prop("bg", "\"#3b82f6\"")
                    .prop("width", "72")
                    .prop("height", "24")
                    .prop("padding", "0")
                    .prop("on-tap", "(call gen_bump)"),
            )
            .child(
                GenNode::new("extra_child", GenKind::Box)
                    .prop("width", "44")
                    .prop("height", "20")
                    .prop("bg", "\"#8b5cf6\""),
            );

        let outer = GenNode::new("outer_layer", GenKind::ZStack)
            .prop("width", "320")
            .prop("height", "150")
            .prop("align", ":center")
            .prop("padding", "10")
            .prop("bg", "\"#f8fafc\"")
            .prop("clip", "true")
            .prop("radius", "14")
            .prop("border", "2")
            .prop("border-color", "\"#64748b\"")
            .prop("shadow", "60")
            .child(bug_row)
            .child(
                GenNode::new("outer_noise", GenKind::Box)
                    .prop("width", "60")
                    .prop("height", "20")
                    .prop("bg", "\"#64748b\""),
            );

        let root = GenNode::new("root", GenKind::VStack)
            .prop("ignores-safe-area", "true")
            .prop("width", ":fill")
            .prop("height", ":fill")
            .prop("padding", "16")
            .prop("gap", "8")
            .prop("align", ":center")
            .prop("bg", "\"#ffffff\"")
            .child(
                GenNode::new("header_text", GenKind::Text)
                    .prop("value", "\"HEADER\"")
                    .prop("font", "\"RefinelAhem\"")
                    .prop("size", "16")
                    .prop("color", "\"#111111\""),
            )
            .child(
                GenNode::new("spacer_box", GenKind::Box)
                    .prop("width", "100")
                    .prop("height", "24")
                    .prop("bg", "\"#f59e0b\""),
            )
            .child(outer)
            .child(noise_tree)
            .child(
                GenNode::new("field_noise", GenKind::TextField)
                    .prop("bind", "gen_text")
                    .prop("placeholder", "\"Type\"")
                    .prop("width", "140")
                    .prop("height", "24"),
            );

        GenApp::new(
            "ShrinkComplex",
            root,
            vec![
                TraceStep::InspectState,
                TraceStep::Tap {
                    node_id: "action_btn".to_string(),
                },
                TraceStep::InspectState,
                TraceStep::ToggleControl {
                    node_id: "noise_toggle".to_string(),
                },
                TraceStep::InputText {
                    node_id: "field_noise".to_string(),
                    value: "abc".to_string(),
                },
                TraceStep::Tap {
                    node_id: "action_btn".to_string(),
                },
                TraceStep::InspectState,
            ],
        )
    }

    /// Simulated two-factor bug oracle: a horizontal stack with a `:flex`
    /// child and a `button` sibling renders with a 7.25pt horizontal drift in
    /// one target.
    pub fn injected_two_factor_fault(app: &GenApp) -> Option<String> {
        fn find(node: &GenNode) -> Option<String> {
            if node.kind == GenKind::HStack {
                let has_flex_box = node
                    .children
                    .iter()
                    .any(|child| child.kind == GenKind::Box && has_prop(child, "flex"));
                let button = node
                    .children
                    .iter()
                    .find(|child| child.kind == GenKind::Button);
                if has_flex_box && let Some(button) = button {
                    return Some(format!(
                        "injected layout fault: hstack '{}' flex+button ('{}') x differs by 7.250pt between studio and swift",
                        node.id, button.id
                    ));
                }
            }
            node.children.iter().find_map(find)
        }
        find(&app.root)
    }

    #[test]
    fn shrink_reduces_complex_fault_to_three_nodes_or_less() {
        let initial = complex_sample_app();
        assert!(validate_gen_app(&initial).is_ok());
        assert!(initial.node_count() >= 15 && initial.node_count() <= 25);
        assert!(injected_two_factor_fault(&initial).is_some());

        let report = shrink_failing_app_batched(&initial, 24, |batch| {
            batch.iter().map(injected_two_factor_fault).collect()
        });
        let formatted = format_shrink_report(&report);
        eprintln!("{formatted}");
        assert!(
            report.minimal_nodes() <= 3,
            "expected <=3 nodes, got {}:\n{formatted}",
            report.minimal_nodes()
        );
        assert!(
            report.rounds.len() <= 10,
            "expected converged shrinking in <=10 rounds, got {}:\n{formatted}",
            report.rounds.len()
        );
        assert!(
            report.elapsed < Duration::from_secs(30),
            "oracle shrink should finish well within 30s"
        );
        assert!(injected_two_factor_fault(&report.minimal).is_some());
        assert!(report.total_batches >= report.rounds.len());
        assert!(report.total_batches <= report.rounds.len() + 1);
    }

    #[test]
    fn seeded_random_apps_are_valid() {
        let apps = generate_random_apps(&[1, 2, 3, 7, 11, 19, 23, 29]);
        for app in &apps {
            validate_gen_app(app).unwrap_or_else(|e| {
                panic!("random seed {} invalid: {e}\n{}", app.name, app.to_rfl())
            });
            assert!(!app.steps.is_empty());
            assert!(app.node_count() >= 3);
        }
    }
}
