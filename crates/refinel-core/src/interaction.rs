use crate::runtime::{
    CapabilityHost, RenderDiff, RenderNode, ResolvedPropValue, Runtime, RuntimeError, RuntimeValue,
};
use std::collections::BTreeMap;

/// The result of applying a control interaction to a rendered node.
#[derive(Debug, Clone, PartialEq)]
pub enum ControlInteraction<'a> {
    Tap { node_id: &'a str },
    ToggleControl { node_id: &'a str },
    AdjustSlider { node_id: &'a str, value: f64 },
    StepBy { node_id: &'a str, delta: i64 },
    InputText { node_id: &'a str, value: &'a str },
    Submit { node_id: &'a str },
    SelectChoice { node_id: &'a str, value: &'a str },
    ConfirmAlert { node_id: &'a str },
    DismissOverlay { node_id: &'a str },
}

fn is_int_state(runtime: &Runtime, name: &str) -> bool {
    lookup_state(runtime, name).is_some_and(|v| matches!(v, RuntimeValue::Int(_)))
}

fn lookup_state<'a>(runtime: &'a Runtime, name: &str) -> Option<&'a RuntimeValue> {
    runtime
        .state()
        .get(name)
        .or_else(|| runtime.shared_state().get(name))
}

fn finite_floor_usize(value: f64) -> Option<usize> {
    if value.is_finite() && value >= 0.0 {
        Some(value.floor() as usize)
    } else {
        None
    }
}

fn node_prop_number(node: &RenderNode, prop: &str) -> Option<f64> {
    node.props
        .iter()
        .find(|p| p.name == prop)
        .and_then(|p| match &p.value {
            ResolvedPropValue::Number { value } if value.is_finite() => Some(*value),
            _ => None,
        })
}

fn node_prop_string(node: &RenderNode, prop: &str) -> Option<String> {
    node.props
        .iter()
        .find(|p| p.name == prop)
        .and_then(|p| match &p.value {
            ResolvedPropValue::String { value } | ResolvedPropValue::Keyword { value } => {
                Some(value.clone())
            }
            _ => None,
        })
}

fn node_prop_bool(node: &RenderNode, prop: &str, default: bool) -> bool {
    node.props
        .iter()
        .find(|p| p.name == prop)
        .and_then(|p| match &p.value {
            ResolvedPropValue::Bool { value } => Some(*value),
            _ => None,
        })
        .unwrap_or(default)
}

fn node_max_length(node: &RenderNode) -> Option<usize> {
    node.props
        .iter()
        .find(|p| p.name == "max-length")
        .and_then(|p| match &p.value {
            ResolvedPropValue::Number { value } => finite_floor_usize(*value),
            _ => None,
        })
}

fn node_bind_state(node: &RenderNode) -> Option<String> {
    node.props
        .iter()
        .find(|p| p.name == "bind")
        .and_then(|p| match &p.value {
            ResolvedPropValue::StateBind { state_name, .. } => Some(state_name.clone()),
            _ => None,
        })
}

fn node_state_bind_bool(node: &RenderNode) -> bool {
    node.props
        .iter()
        .find(|p| p.name == "bind")
        .is_some_and(|p| match &p.value {
            ResolvedPropValue::StateBind { value, .. } => value == "true",
            _ => false,
        })
}

fn node_action_call(node: &RenderNode, prop: &str) -> Option<(String, Vec<RuntimeValue>)> {
    node.props
        .iter()
        .find(|p| p.name == prop)
        .and_then(|p| match &p.value {
            ResolvedPropValue::Action { name, args } => Some((name.clone(), args.clone())),
            _ => None,
        })
}

fn choice_item_disabled(node: &RenderNode, value: &str) -> bool {
    for ch in &node.children {
        if !matches!(ch.kind.as_str(), "option" | "tab") {
            continue;
        }
        let ch_val = ch
            .props
            .iter()
            .find(|p| p.name == "value")
            .and_then(|p| match &p.value {
                ResolvedPropValue::String { value } => Some(value.as_str()),
                _ => None,
            });
        if ch_val == Some(value) {
            return ch.props.iter().any(|p| {
                p.name == "disabled" && matches!(&p.value, ResolvedPropValue::Bool { value: true })
            });
        }
    }
    false
}

/// Computes the value stored by a slider bound to a state variable.
///
/// `raw` is clamped into `[min, max]`, then snapped to `min + step * round(...)`
/// when a positive `step` is supplied. Integer-bound states round to the nearest
/// integer; float-bound states retain the snapped fractional value.
pub fn compute_slider_value(
    raw: f64,
    min: f64,
    max: f64,
    step: Option<f64>,
    is_int: bool,
) -> RuntimeValue {
    let hi = max.max(min);
    let clamped = raw.clamp(min, hi);
    let snapped = match step {
        Some(step_val) if step_val.is_finite() && step_val > 0.0 => {
            (min + ((clamped - min) / step_val).round() * step_val).clamp(min, hi)
        }
        _ => clamped,
    };
    if is_int {
        RuntimeValue::Int(snapped.round() as i64)
    } else {
        RuntimeValue::Float(snapped)
    }
}

/// Computes the next stepper value after adding `delta`, clamped to `[min, max]`.
///
/// Returns `None` when the clamped value is unchanged from `current`.
pub fn compute_stepper_next_value(
    current: f64,
    delta: f64,
    min: f64,
    max: f64,
    is_int: bool,
) -> Option<RuntimeValue> {
    let clamped = (current + delta).clamp(min, max);
    if is_int {
        let cur_i = current.round() as i64;
        let next_i = clamped.round() as i64;
        (next_i != cur_i).then_some(RuntimeValue::Int(next_i))
    } else {
        let next_f = (clamped * 1_000_000.0).round() / 1_000_000.0;
        let cur_f = (current * 1_000_000.0).round() / 1_000_000.0;
        ((next_f - cur_f).abs() > 1e-9).then_some(RuntimeValue::Float(next_f))
    }
}

/// Truncates `value` to at most `max_length` Unicode scalar values (not bytes).
pub fn truncate_text_scalars(value: &str, max_length: Option<usize>) -> String {
    match max_length {
        Some(max_len) => value.chars().take(max_len).collect(),
        None => value.to_string(),
    }
}

/// Clamps an ISO date string (`YYYY-MM-DD`) into the inclusive `[min, max]` range.
pub fn clamp_iso_date(value: &str, min: Option<&str>, max: Option<&str>) -> String {
    let mut out = value.to_string();
    if let Some(lo) = min
        && out.as_str() < lo
    {
        out = lo.to_string();
    }
    if let Some(hi) = max
        && out.as_str() > hi
    {
        out = hi.to_string();
    }
    out
}

fn merge_diff(accum: Option<RenderDiff>, next: RenderDiff) -> RenderDiff {
    let Some(mut prev) = accum else {
        return next;
    };
    if next.screen.is_some() {
        prev.screen = next.screen;
    }
    if next.screens.is_some() {
        prev.screens = next.screens;
    }
    if next.can_go_back.is_some() {
        prev.can_go_back = next.can_go_back;
    }
    prev.replace_state = prev.replace_state || next.replace_state;
    if prev.replace_state {
        let mut merged = BTreeMap::new();
        merged.extend(next.state_changes);
        prev.state_changes = merged;
    } else {
        prev.state_changes.extend(next.state_changes);
    }
    if next.shared_state.is_some() {
        prev.shared_state = next.shared_state;
    }
    prev.tokens_changed = prev.tokens_changed || next.tokens_changed;
    if next.tokens.is_some() {
        prev.tokens = next.tokens;
    }
    if next.full_tree.is_some() {
        prev.node_patches.clear();
        prev.full_tree = next.full_tree;
    } else if prev.full_tree.is_none() {
        prev.node_patches.extend(next.node_patches);
    }
    prev.animations.extend(next.animations);
    prev.app_name = next.app_name.or(prev.app_name);
    prev.component_prop_links = next.component_prop_links;
    prev.revision = next.revision;
    prev
}

impl Runtime {
    /// Returns whether `target_id` is present in the rendered tree and reachable
    /// through visible, expanded, and open-overlay branches.
    pub fn is_node_effectively_visible(&self, target_id: &str) -> bool {
        fn matches_target(n: &RenderNode, target: &str) -> bool {
            n.id == target
                || n.source_id.as_deref() == Some(target)
                || n.id.starts_with(&format!("{target}#"))
        }
        fn walk(n: &RenderNode, target: &str) -> bool {
            let is_hidden = n.props.iter().any(|p| {
                p.name == "visible" && matches!(&p.value, ResolvedPropValue::Bool { value: false })
            });
            if is_hidden {
                return false;
            }
            if matches!(n.kind.as_str(), "alert" | "sheet" | "dialog") && !node_state_bind_bool(n) {
                return false;
            }
            if matches_target(n, target) {
                return true;
            }
            if n.kind == "disclosure" {
                let expanded = node_state_bind_bool(n);
                return n.children.iter().any(|ch| {
                    if ch.kind == "disclosure-header" || expanded {
                        walk(ch, target)
                    } else {
                        false
                    }
                });
            }
            n.children.iter().any(|ch| walk(ch, target))
        }
        walk(self.tree(), target_id)
    }

    /// Performs a control interaction on the active screen's rendered tree,
    /// updating bound state, invoking change hooks, and returning the resulting diff.
    pub async fn perform_interaction<H: CapabilityHost>(
        &mut self,
        op: ControlInteraction<'_>,
        host: &H,
    ) -> Result<Option<RenderDiff>, RuntimeError> {
        let mut result: Option<RenderDiff> = None;
        match op {
            ControlInteraction::Tap { node_id } => {
                let Some(node) = self.find_rendered_node(node_id).cloned() else {
                    return Ok(None);
                };
                if node_prop_bool(&node, "disabled", false) {
                    return Ok(None);
                }
                if let Some((action, args)) = node_action_call(&node, "on-tap") {
                    let diff = self.dispatch_action(&action, &args, host).await?;
                    result = Some(merge_diff(result, diff));
                }
            }
            ControlInteraction::ToggleControl { node_id } => {
                let Some(node) = self.find_rendered_node(node_id).cloned() else {
                    return Ok(None);
                };
                if node_prop_bool(&node, "disabled", false) {
                    return Ok(None);
                }
                if let Some(state_name) = node_bind_state(&node) {
                    let cur = lookup_state(self, &state_name)
                        .and_then(RuntimeValue::as_bool)
                        .unwrap_or(false);
                    let diff = self
                        .set_state_with_hooks(&state_name, RuntimeValue::Bool(!cur), host)
                        .await?;
                    result = Some(merge_diff(result, diff));
                }
                if let Some((action, args)) = node_action_call(&node, "on-change") {
                    let diff = self.dispatch_action(&action, &args, host).await?;
                    result = Some(merge_diff(result, diff));
                }
            }
            ControlInteraction::AdjustSlider { node_id, value } => {
                let Some(node) = self.find_rendered_node(node_id).cloned() else {
                    return Ok(None);
                };
                if node_prop_bool(&node, "disabled", false) {
                    return Ok(None);
                }
                if let Some(state_name) = node_bind_state(&node) {
                    let lo = node_prop_number(&node, "min").unwrap_or(0.0);
                    let hi = node_prop_number(&node, "max").unwrap_or(100.0);
                    let step = node_prop_number(&node, "step");
                    let is_int = is_int_state(self, &state_name);
                    let next_val = compute_slider_value(value, lo, hi, step, is_int);
                    let diff = self
                        .set_state_with_hooks(&state_name, next_val, host)
                        .await?;
                    result = Some(merge_diff(result, diff));
                }
                if let Some((action, args)) = node_action_call(&node, "on-change") {
                    let diff = self.dispatch_action(&action, &args, host).await?;
                    result = Some(merge_diff(result, diff));
                }
            }
            ControlInteraction::StepBy { node_id, delta } => {
                let Some(node) = self.find_rendered_node(node_id).cloned() else {
                    return Ok(None);
                };
                if node_prop_bool(&node, "disabled", false) {
                    return Ok(None);
                }
                let lo = node_prop_number(&node, "min").unwrap_or(0.0);
                let hi = node_prop_number(&node, "max").unwrap_or(100.0);
                let step_val = node_prop_number(&node, "step").unwrap_or(1.0).max(0.0001);
                let dir = if delta >= 0 { 1.0 } else { -1.0 };
                for _ in 0..delta.unsigned_abs() {
                    let Some(state_name) = node_bind_state(&node) else {
                        break;
                    };
                    let current = lookup_state(self, &state_name).cloned();
                    let is_int = matches!(current, Some(RuntimeValue::Int(_)));
                    let cur_f = match current {
                        Some(RuntimeValue::Int(i)) => i as f64,
                        Some(RuntimeValue::Float(f)) => f,
                        _ => continue,
                    };
                    let step_delta = if is_int {
                        dir * step_val.max(1.0)
                    } else {
                        dir * step_val
                    };
                    if let Some(next_val) =
                        compute_stepper_next_value(cur_f, step_delta, lo, hi, is_int)
                    {
                        let diff = self
                            .set_state_with_hooks(&state_name, next_val, host)
                            .await?;
                        result = Some(merge_diff(result, diff));
                        if let Some((action, args)) = node_action_call(&node, "on-change") {
                            let diff = self.dispatch_action(&action, &args, host).await?;
                            result = Some(merge_diff(result, diff));
                        }
                    }
                }
            }
            ControlInteraction::InputText { node_id, value } => {
                let Some(node) = self.find_rendered_node(node_id).cloned() else {
                    return Ok(None);
                };
                if node_prop_bool(&node, "disabled", false) {
                    return Ok(None);
                }
                let truncated = truncate_text_scalars(value, node_max_length(&node));
                if let Some(state_name) = node_bind_state(&node) {
                    let diff = self
                        .set_state_with_hooks(&state_name, RuntimeValue::Str(truncated), host)
                        .await?;
                    result = Some(merge_diff(result, diff));
                }
                if let Some((action, args)) = node_action_call(&node, "on-change") {
                    let diff = self.dispatch_action(&action, &args, host).await?;
                    result = Some(merge_diff(result, diff));
                }
            }
            ControlInteraction::Submit { node_id } => {
                let Some(node) = self.find_rendered_node(node_id).cloned() else {
                    return Ok(None);
                };
                if node_prop_bool(&node, "disabled", false) {
                    return Ok(None);
                }
                if let Some((action, args)) = node_action_call(&node, "on-submit") {
                    let diff = self.dispatch_action(&action, &args, host).await?;
                    result = Some(merge_diff(result, diff));
                }
            }
            ControlInteraction::SelectChoice { node_id, value } => {
                let Some(node) = self.find_rendered_node(node_id).cloned() else {
                    return Ok(None);
                };
                let kind = node.kind.clone();
                if kind != "tabs" && node_prop_bool(&node, "disabled", false) {
                    return Ok(None);
                }
                if choice_item_disabled(&node, value) {
                    return Ok(None);
                }
                let final_val = if kind == "date-picker" {
                    let lo = node_prop_string(&node, "min");
                    let hi = node_prop_string(&node, "max");
                    clamp_iso_date(value, lo.as_deref(), hi.as_deref())
                } else {
                    value.to_string()
                };
                let mut changed = false;
                if let Some(state_name) = node_bind_state(&node) {
                    let prev = lookup_state(self, &state_name)
                        .and_then(RuntimeValue::as_str)
                        .unwrap_or("");
                    if prev != final_val {
                        changed = true;
                        let diff = self
                            .set_state_with_hooks(&state_name, RuntimeValue::Str(final_val), host)
                            .await?;
                        result = Some(merge_diff(result, diff));
                    }
                }
                if changed && let Some((action, args)) = node_action_call(&node, "on-change") {
                    let diff = self.dispatch_action(&action, &args, host).await?;
                    result = Some(merge_diff(result, diff));
                }
            }
            ControlInteraction::ConfirmAlert { node_id } => {
                let Some(node) = self.find_rendered_node(node_id).cloned() else {
                    return Ok(None);
                };
                if !node_state_bind_bool(&node) {
                    return Ok(None);
                }
                let on_confirm = node_action_call(&node, "on-confirm");
                if let Some(state_name) = node_bind_state(&node) {
                    let diff = self
                        .set_state_with_hooks(&state_name, RuntimeValue::Bool(false), host)
                        .await?;
                    result = Some(merge_diff(result, diff));
                }
                if let Some((action, args)) = on_confirm {
                    let diff = self.dispatch_action(&action, &args, host).await?;
                    result = Some(merge_diff(result, diff));
                }
            }
            ControlInteraction::DismissOverlay { node_id } => {
                let Some(node) = self.find_rendered_node(node_id).cloned() else {
                    return Ok(None);
                };
                if !node_state_bind_bool(&node) {
                    return Ok(None);
                }
                let can_dismiss = match node.kind.as_str() {
                    "alert" => node.props.iter().any(|p| p.name == "cancel-label"),
                    "dialog" => !node.props.iter().any(|p| {
                        p.name == "dismissible"
                            && matches!(p.value, ResolvedPropValue::Bool { value: false })
                    }),
                    "sheet" => true,
                    _ => false,
                };
                if !can_dismiss {
                    return Ok(None);
                }
                let on_dismiss = node_action_call(&node, "on-dismiss");
                if let Some(state_name) = node_bind_state(&node) {
                    let diff = self
                        .set_state_with_hooks(&state_name, RuntimeValue::Bool(false), host)
                        .await?;
                    result = Some(merge_diff(result, diff));
                }
                if let Some((action, args)) = on_dismiss {
                    let diff = self.dispatch_action(&action, &args, host).await?;
                    result = Some(merge_diff(result, diff));
                }
            }
        }
        Ok(result)
    }
}
