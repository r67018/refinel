//! Two-layer headless layout parity verification.
//!
//! Tier A enforces container algebra parity across three renderers within a
//! strict point tolerance. Tier B allows OS control intrinsic differences while
//! checking cross-environment topology/state equality and per-environment
//! geometric invariants.

use refinel_core::ast::{App, LiteralValue, PropValue, ViewKind, ViewNode};
use refinel_core::{ControlInteraction, RenderNode, ResolvedPropValue, Runtime, parse_app};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const TIER_A_TOLERANCE: f64 = 1.5;
pub const TIER_A_ROUNDING_TOLERANCE: f64 = 2.0;
pub const INVARIANT_TOLERANCE: f64 = 1.5;
pub const DEFAULT_VIEWPORT_WIDTH: f64 = 800.0;
pub const DEFAULT_VIEWPORT_HEIGHT: f64 = 600.0;

/// Axis-aligned rectangle in top-left-origin viewport coordinates (points / dp).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NodeRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl NodeRect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn mid_x(&self) -> f64 {
        self.x + self.width * 0.5
    }

    pub fn mid_y(&self) -> f64 {
        self.y + self.height * 0.5
    }

    pub fn max_abs_diff(&self, other: &NodeRect) -> (f64, &'static str) {
        let mut max = (self.x - other.x).abs();
        let mut field = "x";
        for (diff, name) in [
            ((self.y - other.y).abs(), "y"),
            ((self.width - other.width).abs(), "width"),
            ((self.height - other.height).abs(), "height"),
        ] {
            if diff > max {
                max = diff;
                field = name;
            }
        }
        (max, field)
    }

    pub fn contains_with_tolerance(&self, child: &NodeRect, tol: f64) -> bool {
        child.x >= self.x - tol
            && child.y >= self.y - tol
            && child.right() <= self.right() + tol
            && child.bottom() <= self.bottom() + tol
    }
}

/// Layout snapshot emitted by every headless renderer for one step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutSnapshot {
    pub step: usize,
    pub state: BTreeMap<String, String>,
    pub rects: BTreeMap<String, NodeRect>,
}

/// Input case payload shared by the Rust test and native harness drivers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutApp {
    pub name: String,
    pub rfl: String,
    pub steps: Vec<crate::TraceStep>,
}

/// Input payload for the Studio headless GPUI worker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioHeadlessInput {
    pub viewport_width: f64,
    pub viewport_height: f64,
    pub cases: Vec<LayoutApp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackKind {
    VStack,
    HStack,
}

#[derive(Debug, Clone)]
pub struct StackSpec {
    pub parent_id: String,
    pub kind: StackKind,
    /// Children in logical layout order.
    pub child_ids: Vec<String>,
    pub gap: f64,
    /// `leading` / `center` / `trailing` for vstack; `top` / `center` /
    /// `bottom` for hstack.
    pub align: Option<String>,
    /// Content box insets from the parent's surface rectangle (border + padding).
    pub content_insets: (f64, f64, f64, f64),
    /// Whether horizontal layout direction is right-to-left.
    pub rtl: bool,
}

impl StackSpec {
    pub fn vstack(parent_id: &str, children: &[&str], gap: f64) -> Self {
        Self {
            parent_id: parent_id.to_string(),
            kind: StackKind::VStack,
            child_ids: children.iter().map(|s| s.to_string()).collect(),
            gap,
            align: None,
            content_insets: (0.0, 0.0, 0.0, 0.0),
            rtl: false,
        }
    }

    pub fn hstack(parent_id: &str, children: &[&str], gap: f64) -> Self {
        Self {
            parent_id: parent_id.to_string(),
            kind: StackKind::HStack,
            child_ids: children.iter().map(|s| s.to_string()).collect(),
            gap,
            align: None,
            content_insets: (0.0, 0.0, 0.0, 0.0),
            rtl: false,
        }
    }

    pub fn rtl(mut self) -> Self {
        self.rtl = true;
        self
    }

    pub fn align(mut self, align: &str) -> Self {
        self.align = Some(align.to_string());
        self
    }

    pub fn insets(mut self, left: f64, top: f64, right: f64, bottom: f64) -> Self {
        self.content_insets = (left, top, right, bottom);
        self
    }
}

#[derive(Debug, Clone)]
pub struct ParentRelation {
    pub parent_id: String,
    pub children: Vec<String>,
    /// Scroll containers intentionally allow children beyond their visible box.
    pub scroll: bool,
}

impl ParentRelation {
    pub fn new(parent_id: &str, children: &[&str]) -> Self {
        Self {
            parent_id: parent_id.to_string(),
            children: children.iter().map(|s| s.to_string()).collect(),
            scroll: false,
        }
    }

    pub fn scroll(mut self) -> Self {
        self.scroll = true;
        self
    }
}

#[derive(Debug, Clone)]
pub struct TierBSpec {
    pub viewport_width: f64,
    pub viewport_height: f64,
    pub root_id: String,
    pub parents: Vec<ParentRelation>,
    pub stacks: Vec<StackSpec>,
}

/// Verifies exact displayed id set and state-value equality across environments.
pub fn verify_common_step(
    case_name: &str,
    step: usize,
    snapshots: &BTreeMap<String, LayoutSnapshot>,
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    if snapshots.len() < 2 {
        errors.push(format!(
            "{case_name} step {step}: need at least two environments, got {}",
            snapshots.len()
        ));
        return Err(errors);
    }
    let envs: Vec<&String> = snapshots.keys().collect();
    let base_env = envs[0];
    let base = &snapshots[base_env];
    for env in &envs[1..] {
        let other = &snapshots[*env];
        let base_ids: BTreeSet<&String> = base.rects.keys().collect();
        let other_ids: BTreeSet<&String> = other.rects.keys().collect();
        let missing: Vec<&&String> = base_ids.difference(&other_ids).collect();
        let extra: Vec<&&String> = other_ids.difference(&base_ids).collect();
        if !missing.is_empty() || !extra.is_empty() {
            errors.push(format!(
                "{case_name} step {step}: displayed id set mismatch {base_env} vs {env}: missing in {env}={missing:?}, extra in {env}={extra:?}"
            ));
        }
        if base.state != other.state {
            errors.push(format!(
                "{case_name} step {step}: state mismatch {base_env} vs {env}: {base_env}={:?}, {env}={:?}",
                base.state, other.state
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Tier A: compares every displayed node rectangle across all environments.
///
/// Returns the maximum field delta observed across all nodes on success, or
/// human-readable errors when an id is missing or any delta exceeds `tolerance`.
pub fn verify_tier_a_step(
    case_name: &str,
    step: usize,
    snapshots: &BTreeMap<String, LayoutSnapshot>,
    tolerance: f64,
) -> Result<f64, Vec<String>> {
    let mut errors = verify_common_step(case_name, step, snapshots)
        .err()
        .unwrap_or_default();
    let Some((base_env, base)) = snapshots.iter().next() else {
        errors.push(format!("{case_name} step {step}: no snapshots"));
        return Err(errors);
    };
    let mut max_delta = 0.0_f64;
    for env in snapshots.keys() {
        let Some(snap) = snapshots.get(env) else {
            continue;
        };
        let snap_max = crate::layout::snapshot_pair_max_delta(
            case_name,
            step,
            base_env,
            base,
            env,
            snap,
            tolerance,
            &mut errors,
        );
        max_delta = max_delta.max(snap_max);
    }
    if errors.is_empty() {
        Ok(max_delta)
    } else {
        Err(errors)
    }
}

#[allow(clippy::too_many_arguments)]
fn snapshot_pair_max_delta(
    case_name: &str,
    step: usize,
    base_env: &str,
    base: &LayoutSnapshot,
    env: &str,
    other: &LayoutSnapshot,
    tolerance: f64,
    errors: &mut Vec<String>,
) -> f64 {
    let mut max_delta = 0.0_f64;
    for (id, base_rect) in &base.rects {
        let Some(other_rect) = other.rects.get(id) else {
            continue;
        };
        let (delta, field) = base_rect.max_abs_diff(other_rect);
        max_delta = max_delta.max(delta);
        if delta > tolerance {
            errors.push(format!(
                "{case_name} step {step} node '{id}': {field} differs by {delta:.3}pt between {base_env}={base_rect:?} and {env}={other_rect:?} (tolerance {tolerance:.3})"
            ));
        }
    }
    max_delta
}

fn rect_for<'a>(
    env: &str,
    snapshot: &'a LayoutSnapshot,
    case_name: &str,
    id: &str,
    errors: &mut Vec<String>,
) -> Option<&'a NodeRect> {
    let rect = snapshot.rects.get(id);
    if rect.is_none() {
        errors.push(format!(
            "{case_name} [{env}]: expected node '{id}' missing from layout snapshot"
        ));
    }
    rect
}

/// Tier B per-environment geometric invariants.
pub fn verify_tier_b_env(
    case_name: &str,
    env: &str,
    spec: &TierBSpec,
    snapshot: &LayoutSnapshot,
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();

    // 1) Zero-collapse check for every displayed node.
    for (id, rect) in &snapshot.rects {
        if rect.width < 1.0 || rect.height < 1.0 {
            errors.push(format!(
                "{case_name} [{env}]: collapsed node '{id}' has size {}x{}",
                rect.width, rect.height
            ));
        }
    }

    // Root must stay within the viewport.
    if let Some(root) = snapshot.rects.get(&spec.root_id) {
        let viewport = NodeRect::new(0.0, 0.0, spec.viewport_width, spec.viewport_height);
        if !viewport.contains_with_tolerance(root, INVARIANT_TOLERANCE) {
            errors.push(format!(
                "{case_name} [{env}]: root '{}' {root:?} escapes viewport {}x{}",
                spec.root_id, spec.viewport_width, spec.viewport_height
            ));
        }
    } else {
        errors.push(format!(
            "{case_name} [{env}]: root '{}' missing from snapshot",
            spec.root_id
        ));
    }

    // 2) Parent containment for non-scrolling parents.
    for relation in &spec.parents {
        if relation.scroll {
            continue;
        }
        let Some(parent) = rect_for(env, snapshot, case_name, &relation.parent_id, &mut errors)
        else {
            continue;
        };
        for child_id in &relation.children {
            let Some(child) = rect_for(env, snapshot, case_name, child_id, &mut errors) else {
                continue;
            };
            if !parent.contains_with_tolerance(child, INVARIANT_TOLERANCE) {
                errors.push(format!(
                    "{case_name} [{env}]: child '{child_id}' {child:?} overflows parent '{}' {parent:?} by more than {INVARIANT_TOLERANCE}pt",
                    relation.parent_id
                ));
            }
        }
    }

    // 3) Stack sibling ordering, non-overlap, and alignment invariants.
    for stack in &spec.stacks {
        let Some(parent) = rect_for(env, snapshot, case_name, &stack.parent_id, &mut errors) else {
            continue;
        };
        let (inset_l, inset_t, inset_r, inset_b) = stack.content_insets;
        let content = NodeRect::new(
            parent.x + inset_l,
            parent.y + inset_t,
            (parent.width - inset_l - inset_r).max(0.0),
            (parent.height - inset_t - inset_b).max(0.0),
        );
        let mut prev: Option<(&String, &NodeRect)> = None;
        for child_id in &stack.child_ids {
            let Some(child) = rect_for(env, snapshot, case_name, child_id, &mut errors) else {
                continue;
            };
            if let Some((prev_id, prev_rect)) = prev {
                match stack.kind {
                    StackKind::VStack => {
                        if prev_rect.bottom() + stack.gap > child.y + INVARIANT_TOLERANCE {
                            errors.push(format!(
                                "{case_name} [{env}]: vstack children '{prev_id}' {prev_rect:?} and '{child_id}' {child:?} overlap or lose gap {}",
                                stack.gap
                            ));
                        }
                    }
                    StackKind::HStack => {
                        let overlap = if stack.rtl {
                            child.right() + stack.gap > prev_rect.x + INVARIANT_TOLERANCE
                        } else {
                            prev_rect.right() + stack.gap > child.x + INVARIANT_TOLERANCE
                        };
                        if overlap {
                            errors.push(format!(
                                "{case_name} [{env}]: hstack children '{prev_id}' {prev_rect:?} and '{child_id}' {child:?} overlap or lose gap {}",
                                stack.gap
                            ));
                        }
                    }
                }
            }
            prev = Some((child_id, child));

            if let Some(align) = stack.align.as_deref() {
                match stack.kind {
                    StackKind::VStack => {
                        if matches!(align, "leading" | "start") {
                            if (child.x - content.x).abs() > 2.0 {
                                errors.push(format!(
                                    "{case_name} [{env}]: vstack align leading child '{child_id}' x={} content.x={}",
                                    child.x, content.x
                                ));
                            }
                        } else if matches!(align, "center" | "top" | "bottom") {
                            if (child.mid_x() - content.mid_x()).abs() > 2.0 {
                                errors.push(format!(
                                    "{case_name} [{env}]: vstack align center child '{child_id}' mid_x={} parent content mid_x={}",
                                    child.mid_x(),
                                    content.mid_x()
                                ));
                            }
                        } else if matches!(align, "trailing" | "end")
                            && (child.right() - content.right()).abs() > 2.0
                        {
                            errors.push(format!(
                                "{case_name} [{env}]: vstack align trailing child '{child_id}' right={} content.right={}",
                                child.right(), content.right()
                            ));
                        }
                    }
                    StackKind::HStack => {
                        if align == "top" {
                            if (child.y - content.y).abs() > 2.0 {
                                errors.push(format!(
                                    "{case_name} [{env}]: hstack align top child '{child_id}' y={} content.y={}",
                                    child.y, content.y
                                ));
                            }
                        } else if matches!(
                            align,
                            "center" | "leading" | "trailing" | "start" | "end"
                        ) {
                            if (child.mid_y() - content.mid_y()).abs() > 2.0 {
                                errors.push(format!(
                                    "{case_name} [{env}]: hstack align center child '{child_id}' mid_y={} parent content mid_y={}",
                                    child.mid_y(),
                                    content.mid_y()
                                ));
                            }
                        } else if align == "bottom"
                            && (child.bottom() - content.bottom()).abs() > 2.0
                        {
                            errors.push(format!(
                                "{case_name} [{env}]: hstack align bottom child '{child_id}' bottom={} content.bottom={}",
                                child.bottom(), content.bottom()
                            ));
                        }
                    }
                }
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Tier B cross-environment topology check: sibling spatial ordering along each
/// stack axis must be identical across all three renderers.
pub fn verify_tier_b_topology(
    case_name: &str,
    spec: &TierBSpec,
    snapshots: &BTreeMap<String, LayoutSnapshot>,
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    for stack in &spec.stacks {
        for pair in stack.child_ids.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let mut relations = BTreeMap::new();
            for (env, snap) in snapshots {
                let (Some(ra), Some(rb)) = (snap.rects.get(a), snap.rects.get(b)) else {
                    continue;
                };
                let ordered = match stack.kind {
                    StackKind::VStack => ra.mid_y() < rb.mid_y(),
                    StackKind::HStack if stack.rtl => ra.mid_x() > rb.mid_x(),
                    StackKind::HStack => ra.mid_x() < rb.mid_x(),
                };
                relations.insert(env.clone(), ordered);
            }
            let values: BTreeSet<bool> = relations.values().copied().collect();
            if values.len() > 1 {
                errors.push(format!(
                    "{case_name}: sibling topology mismatch for '{a}' before '{b}' in stack '{}': {relations:?}",
                    stack.parent_id
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Native controls whose intrinsic size is OS-specific and therefore cannot
/// participate in Tier A coordinate parity.
pub fn is_os_specific_native_control(kind: &str) -> bool {
    matches!(
        kind,
        "button"
            | "slider"
            | "toggle"
            | "checkbox"
            | "text-field"
            | "text-area"
            | "password-field"
            | "select"
            | "date-picker"
            | "segmented"
            | "stepper"
            | "tabs"
            | "radio-group"
            | "disclosure"
            | "progress"
            | "spinner"
            | "icon"
            | "image"
            | "link"
            | "alert"
            | "sheet"
            | "dialog"
            | "tab"
            | "disclosure-header"
            | "option"
            | "divider"
    )
}

/// Returns whether the parsed `App` tree is composed exclusively of
/// deterministic containers, fixed-size boxes/spacers, and `RefinelAhem`
/// text. Any OS-specific native control or non-Ahem text makes Tier A
/// inapplicable.
pub fn tier_a_eligible_app(app: &App) -> bool {
    app.screens
        .iter()
        .all(|screen| tier_a_eligible_view_node(&screen.view))
}

fn literal_is_numeric(value: &PropValue) -> bool {
    matches!(
        value,
        PropValue::Literal(LiteralValue::Int(_) | LiteralValue::Float(_))
    )
}

fn view_node_has_fixed_size(node: &ViewNode) -> bool {
    node.prop("width")
        .is_some_and(|p| literal_is_numeric(&p.value))
        && node
            .prop("height")
            .is_some_and(|p| literal_is_numeric(&p.value))
}

fn view_node_uses_ahem_font(node: &ViewNode) -> bool {
    node.prop("font").is_some_and(|prop| match &prop.value {
        PropValue::Literal(LiteralValue::Str(value)) => value == "RefinelAhem",
        PropValue::Literal(LiteralValue::Keyword(value)) => {
            value.trim_start_matches(':') == "RefinelAhem"
        }
        _ => false,
    })
}

fn tier_a_eligible_view_node(node: &ViewNode) -> bool {
    match node.kind {
        ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Grid => {
            node.children.iter().all(tier_a_eligible_view_node)
        }
        ViewKind::If | ViewKind::For => node.children.iter().all(tier_a_eligible_view_node),
        ViewKind::Box => {
            if node.children.is_empty() {
                view_node_has_fixed_size(node)
            } else {
                node.children.iter().all(tier_a_eligible_view_node)
            }
        }
        ViewKind::Spacer => node.children.is_empty() && view_node_has_fixed_size(node),
        ViewKind::Text => node.children.is_empty() && view_node_uses_ahem_font(node),
        _ => false,
    }
}

fn resolved_number(node: &RenderNode, name: &str) -> Option<f64> {
    node.props
        .iter()
        .find(|p| p.name == name)
        .and_then(|p| match &p.value {
            ResolvedPropValue::Number { value } => Some(*value),
            _ => None,
        })
}

fn resolved_keyword(node: &RenderNode, name: &str) -> Option<String> {
    node.props
        .iter()
        .find(|p| p.name == name)
        .and_then(|p| match &p.value {
            ResolvedPropValue::Keyword { value } => Some(value.clone()),
            ResolvedPropValue::String { value } => Some(value.clone()),
            _ => None,
        })
}

/// Returns whether an active `RenderNode` tree can be verified under Tier A.
pub fn tier_a_eligible_tree(tree: &RenderNode) -> bool {
    match tree.kind.as_str() {
        "if" | "for" => tree.children.iter().all(tier_a_eligible_tree),
        "vstack" | "hstack" | "zstack" | "grid" => tree.children.iter().all(tier_a_eligible_tree),
        "box" => {
            if tree.children.is_empty() {
                resolved_number(tree, "width").is_some()
                    && resolved_number(tree, "height").is_some()
            } else {
                tree.children.iter().all(tier_a_eligible_tree)
            }
        }
        "spacer" => {
            tree.children.is_empty()
                && resolved_number(tree, "width").is_some()
                && resolved_number(tree, "height").is_some()
        }
        "text" => {
            tree.children.is_empty()
                && matches!(
                    resolved_keyword(tree, "font").as_deref(),
                    Some("RefinelAhem")
                )
        }
        _ => false,
    }
}

fn node_is_closed_overlay(node: &RenderNode) -> bool {
    if !matches!(node.kind.as_str(), "alert" | "sheet" | "dialog") {
        return false;
    }
    let open = node
        .props
        .iter()
        .find(|p| p.name == "bind")
        .is_some_and(|p| match &p.value {
            ResolvedPropValue::StateBind { value, .. } => value == "true",
            _ => false,
        });
    !open
}

fn node_is_hidden(node: &RenderNode) -> bool {
    let explicitly_hidden = node.props.iter().any(|p| {
        p.name == "visible" && matches!(&p.value, ResolvedPropValue::Bool { value: false })
    });
    explicitly_hidden || node_is_closed_overlay(node)
}

fn is_layout_transparent(node: &RenderNode) -> bool {
    matches!(node.kind.as_str(), "if" | "for")
}

fn is_layout_container_kind(kind: &str) -> bool {
    matches!(
        kind,
        "vstack" | "hstack" | "zstack" | "box" | "grid" | "tabs" | "disclosure"
    )
}

fn flatten_transparent_children<'a>(node: &'a RenderNode, out: &mut Vec<&'a RenderNode>) {
    if node_is_hidden(node) {
        return;
    }
    if is_layout_transparent(node) {
        for child in &node.children {
            flatten_transparent_children(child, out);
        }
    } else {
        out.push(node);
    }
}

fn direct_layout_children(node: &RenderNode) -> Vec<&RenderNode> {
    let mut out = Vec::new();
    if node.kind == "tabs" {
        for child in &node.children {
            if child.kind == "tab" {
                if !child.id.is_empty() {
                    out.push(child);
                }
                for body_child in &child.children {
                    flatten_transparent_children(body_child, &mut out);
                }
            } else {
                flatten_transparent_children(child, &mut out);
            }
        }
    } else {
        for child in &node.children {
            flatten_transparent_children(child, &mut out);
        }
    }
    out
}

fn root_layout_node(tree: &RenderNode) -> Option<&RenderNode> {
    if is_layout_transparent(tree) {
        return tree.children.first().and_then(root_layout_node);
    }
    Some(tree)
}

fn node_is_scroll_container(node: &RenderNode) -> bool {
    match node.props.iter().find(|p| p.name == "scroll") {
        Some(prop) => match &prop.value {
            ResolvedPropValue::Bool { value } => *value,
            ResolvedPropValue::Keyword { value } => {
                let v = value.trim_start_matches(':').to_ascii_lowercase();
                matches!(v.as_str(), "vertical" | "horizontal" | "both" | "true")
            }
            ResolvedPropValue::String { value } => {
                let v = value.trim_start_matches(':').to_ascii_lowercase();
                matches!(v.as_str(), "vertical" | "horizontal" | "both" | "true")
            }
            _ => false,
        },
        None => false,
    }
}

fn padding_edges(node: &RenderNode) -> (f64, f64, f64, f64) {
    let base = resolved_number(node, "padding").unwrap_or(0.0).max(0.0);
    let px = resolved_number(node, "padding-x").unwrap_or(base).max(0.0);
    let py = resolved_number(node, "padding-y").unwrap_or(base).max(0.0);
    let left = resolved_number(node, "padding-left").unwrap_or(px).max(0.0);
    let right = resolved_number(node, "padding-right")
        .unwrap_or(px)
        .max(0.0);
    let top = resolved_number(node, "padding-top").unwrap_or(py).max(0.0);
    let bottom = resolved_number(node, "padding-bottom")
        .unwrap_or(py)
        .max(0.0);
    (left, top, right, bottom)
}

fn border_edges(node: &RenderNode) -> (f64, f64, f64, f64) {
    let base = resolved_number(node, "border").unwrap_or(0.0).max(0.0);
    let left = resolved_number(node, "border-left")
        .unwrap_or(base)
        .max(0.0);
    let right = resolved_number(node, "border-right")
        .unwrap_or(base)
        .max(0.0);
    let top = resolved_number(node, "border-top").unwrap_or(base).max(0.0);
    let bottom = resolved_number(node, "border-bottom")
        .unwrap_or(base)
        .max(0.0);
    (left, top, right, bottom)
}

fn content_insets(node: &RenderNode) -> (f64, f64, f64, f64) {
    let (pl, pt, pr, pb) = padding_edges(node);
    let (bl, bt, br, bb) = border_edges(node);
    (pl + bl, pt + bt, pr + br, pb + bb)
}

fn collect_tier_b_spec(
    node: &RenderNode,
    parents: &mut Vec<ParentRelation>,
    stacks: &mut Vec<StackSpec>,
    inherited_rtl: bool,
) {
    if node_is_hidden(node) {
        return;
    }
    let rtl = resolved_keyword(node, "layout-direction")
        .map(|value| value.trim_start_matches(':').eq_ignore_ascii_case("rtl"))
        .unwrap_or(inherited_rtl);
    if is_layout_transparent(node) {
        for child in &node.children {
            collect_tier_b_spec(child, parents, stacks, rtl);
        }
        return;
    }
    if node.kind == "tab" {
        return;
    }
    let children = direct_layout_children(node);
    if is_layout_container_kind(&node.kind) && !node.id.is_empty() {
        let child_ids: Vec<String> = children
            .iter()
            .filter(|child| !child.id.is_empty())
            .map(|child| child.id.clone())
            .collect();
        if node.kind != "disclosure" {
            parents.push(ParentRelation {
                parent_id: node.id.clone(),
                children: child_ids.clone(),
                scroll: node_is_scroll_container(node),
            });
        }
        if matches!(node.kind.as_str(), "vstack" | "hstack") {
            let kind = if node.kind == "vstack" {
                StackKind::VStack
            } else {
                StackKind::HStack
            };
            let align = resolved_keyword(node, "align");
            let gap = resolved_number(node, "gap").unwrap_or(0.0).max(0.0);
            stacks.push(StackSpec {
                parent_id: node.id.clone(),
                kind,
                child_ids,
                gap,
                align,
                content_insets: content_insets(node),
                rtl,
            });
        }
    }
    for child in children {
        collect_tier_b_spec(child, parents, stacks, rtl);
    }
}

/// Automatically derives the Tier B verification specification from a
/// rendered `RenderNode` tree. Transparent `if`/`for` wrappers are flattened
/// to the parent container so child ordering matches the rendered surface ids.
pub fn derive_tier_b_spec(
    tree: &RenderNode,
    viewport_width: f64,
    viewport_height: f64,
) -> TierBSpec {
    let root_id = root_layout_node(tree)
        .map(|node| node.id.clone())
        .unwrap_or_default();
    let mut parents = Vec::new();
    let mut stacks = Vec::new();
    collect_tier_b_spec(tree, &mut parents, &mut stacks, false);
    TierBSpec {
        viewport_width,
        viewport_height,
        root_id,
        parents,
        stacks,
    }
}

/// Automatically selects Tier A or Tier B for a parsed app and active render
/// tree. Tier A is used only when both the app AST and active render tree are
/// free of OS-specific native controls and non-Ahem text.
#[derive(Debug, Clone)]
pub enum AutoTier {
    TierA,
    TierB(TierBSpec),
}

impl AutoTier {
    pub fn select(app: &App, tree: &RenderNode, viewport_width: f64, viewport_height: f64) -> Self {
        if tier_a_eligible_app(app) && tier_a_eligible_tree(tree) {
            AutoTier::TierA
        } else {
            AutoTier::TierB(derive_tier_b_spec(tree, viewport_width, viewport_height))
        }
    }
}

/// Verifies one layout step using the automatically selected tier.
///
/// Tier A checks coordinate parity within ±2.0pt plus common state/id parity.
/// Tier B checks common displayed ids/state, cross-environment sibling
/// topology, and per-environment geometric invariants.
pub fn verify_auto_step(
    case_name: &str,
    step: usize,
    app: &App,
    tree: &RenderNode,
    viewport_width: f64,
    viewport_height: f64,
    snapshots: &BTreeMap<String, LayoutSnapshot>,
) -> Result<f64, Vec<String>> {
    match AutoTier::select(app, tree, viewport_width, viewport_height) {
        AutoTier::TierA => {
            verify_tier_a_step(case_name, step, snapshots, TIER_A_ROUNDING_TOLERANCE)
        }
        AutoTier::TierB(spec) => {
            let mut errors = verify_common_step(case_name, step, snapshots)
                .err()
                .unwrap_or_default();
            if let Err(topology_errors) = verify_tier_b_topology(case_name, &spec, snapshots) {
                errors.extend(topology_errors);
            }
            for (env, snapshot) in snapshots {
                if let Err(env_errors) = verify_tier_b_env(case_name, env, &spec, snapshot) {
                    errors.extend(env_errors);
                }
            }
            if errors.is_empty() {
                Ok(0.0)
            } else {
                Err(errors)
            }
        }
    }
}

/// State + rendered tree emitted by the canonical core runtime for one step.
#[derive(Debug, Clone)]
pub struct CoreLayoutStep {
    pub step: usize,
    pub state: BTreeMap<String, String>,
    pub tree: RenderNode,
}

/// Runs a layout case on the canonical core `Runtime` and returns the state and
/// rendered tree after every trace step. Used to derive Tier B specs
/// automatically for arbitrary generated apps.
pub async fn run_core_layout_steps(case: &LayoutApp) -> Result<Vec<CoreLayoutStep>, String> {
    let app = parse_app(&case.rfl).map_err(|e| format!("{}: {e:?}", case.name))?;
    let mut runtime = Runtime::new(app.clone()).map_err(|e| e.to_string())?;
    let host = crate::ParityCapabilityHost::new();
    runtime
        .dispatch_initial_appear(&host)
        .await
        .map_err(|e| e.to_string())?;
    let mut steps = Vec::with_capacity(case.steps.len());
    for (step_idx, step) in case.steps.iter().enumerate() {
        match step {
            crate::TraceStep::InspectState => {}
            crate::TraceStep::Tap { node_id } => {
                runtime
                    .perform_interaction(ControlInteraction::Tap { node_id }, &host)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            crate::TraceStep::ToggleControl { node_id } => {
                runtime
                    .perform_interaction(ControlInteraction::ToggleControl { node_id }, &host)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            crate::TraceStep::InputText { node_id, value } => {
                runtime
                    .perform_interaction(ControlInteraction::InputText { node_id, value }, &host)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            crate::TraceStep::AdvanceTimeMs { ms } => {
                runtime
                    .advance_ticks(*ms as f64, &host)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        let mut state = BTreeMap::new();
        for decl in &app.states {
            if let Some(value) = runtime.shared_state().get(&decl.name) {
                state.insert(decl.name.clone(), value.to_display_string());
            }
        }
        for (name, value) in runtime.derived_state() {
            state.insert(name, value.to_display_string());
        }
        steps.push(CoreLayoutStep {
            step: step_idx,
            state,
            tree: runtime.tree().clone(),
        });
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_contains_and_diff_work() {
        let a = NodeRect::new(0.0, 0.0, 100.0, 50.0);
        let b = NodeRect::new(5.0, 5.0, 20.0, 10.0);
        assert!(a.contains_with_tolerance(&b, 0.0));
        let (delta, field) = a.max_abs_diff(&NodeRect::new(10.0, 0.0, 100.0, 50.0));
        assert_eq!(field, "x");
        assert!((delta - 10.0).abs() < 1e-9);
    }

    #[test]
    fn tier_a_eligibility_rejects_native_controls_and_default_fonts() {
        let pure = r##"(app Pure
          (state dummy :int 0)
          (screen Home
            (view
              (vstack :id "root" :width 200 :height 120 :gap 4
                (box :id "leaf" :width 40 :height 20 :bg "#ef4444")
                (text :id "label" :value "ABCD" :font "RefinelAhem" :size 16 :color "#000000")))))"##;
        let app = parse_app(pure).expect("parse pure app");
        assert!(tier_a_eligible_app(&app));
        let runtime = Runtime::new(app).expect("runtime");
        assert!(tier_a_eligible_tree(runtime.tree()));

        let with_button = r##"(app WithButton
          (state dummy :int 0)
          (action missing [] (set! dummy 1))
          (screen Home
            (view
              (vstack :id "root" :width 200 :height 120
                (button :id "b" :label "Go" :font "RefinelAhem" :size 16 :on-tap (call missing))))))"##;
        let app = parse_app(with_button).expect("parse button app");
        assert!(!tier_a_eligible_app(&app));
        let runtime = Runtime::new(app).expect("runtime");
        assert!(!tier_a_eligible_tree(runtime.tree()));

        let default_font = r##"(app DefaultFont
          (state dummy :int 0)
          (screen Home
            (view
              (vstack :id "root" :width 200 :height 120
                (text :id "label" :value "ABCD" :size 16 :color "#000000")))))"##;
        let app = parse_app(default_font).expect("parse default-font app");
        assert!(!tier_a_eligible_app(&app));
    }

    #[test]
    fn derive_tier_b_spec_extracts_stacks_insets_and_scroll() {
        let source = r##"(app AutoSpec
          (state flow_flag :bool true)
          (screen Home
            (view
              (vstack :id "root" :width 320 :height 240 :gap 10 :align :center :border 2 :padding-left 8 :padding-top 6 :padding-right 4 :padding-bottom 2
                (if :id "cond" flow_flag
                  (box :id "branched" :width 40 :height 20 :bg "#ef4444")
                  (box :id "other" :width 30 :height 20 :bg "#22c55e"))
                (hstack :id "scroller" :scroll :horizontal :width 160 :height 80 :gap 6 :padding 4
                  (box :id "scroll_child" :width 50 :height 20 :bg "#3b82f6"))))))"##;
        let app = parse_app(source).expect("parse auto spec app");
        let runtime = Runtime::new(app).expect("runtime");
        let spec = derive_tier_b_spec(runtime.tree(), 800.0, 600.0);
        assert_eq!(spec.root_id, "root");
        let root_relation = spec
            .parents
            .iter()
            .find(|r| r.parent_id == "root")
            .expect("root parent relation");
        assert_eq!(root_relation.children, vec!["branched", "scroller"]);
        assert!(!root_relation.scroll);
        let scroll_relation = spec
            .parents
            .iter()
            .find(|r| r.parent_id == "scroller")
            .expect("scroll parent relation");
        assert!(scroll_relation.scroll);
        let root_stack = spec
            .stacks
            .iter()
            .find(|s| s.parent_id == "root")
            .expect("root stack");
        assert_eq!(root_stack.kind, StackKind::VStack);
        assert_eq!(root_stack.child_ids, vec!["branched", "scroller"]);
        assert_eq!(root_stack.gap, 10.0);
        assert_eq!(root_stack.align.as_deref(), Some("center"));
        assert_eq!(root_stack.content_insets, (10.0, 8.0, 6.0, 4.0));
        let scroll_stack = spec
            .stacks
            .iter()
            .find(|s| s.parent_id == "scroller")
            .expect("scroll stack");
        assert_eq!(scroll_stack.kind, StackKind::HStack);
        assert_eq!(scroll_stack.gap, 6.0);
        assert_eq!(scroll_stack.content_insets, (4.0, 4.0, 4.0, 4.0));
    }
}
