#[path = "support/compose_typecheck.rs"]
mod compose_typecheck;
#[path = "support/property_sensitivity.rs"]
mod property_sensitivity;
#[path = "support/swiftui_headless.rs"]
mod swiftui_headless;

use refinel_codegen::components::all_registered_components;
use refinel_codegen::{ComponentContract, ContractStep, compile_compose, compile_swiftui};
use refinel_core::ast::{App, ViewKind, ViewNode};
use refinel_core::{
    MockCapabilityHost, ResolvedPropValue, Runtime, RuntimeValue, TargetId, parse_app,
    verify_app_for_target,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

fn collect_view_kinds(node: &ViewNode, out: &mut BTreeSet<&'static str>) {
    out.insert(node.kind.as_str());
    for child in &node.children {
        collect_view_kinds(child, out);
    }
}

fn collect_ast_nodes<'a>(node: &'a ViewNode, out: &mut Vec<&'a ViewNode>) {
    out.push(node);
    for child in &node.children {
        collect_ast_nodes(child, out);
    }
}

fn concat_bundle_files(files: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (name, body) in files {
        out.push_str("// FILE: ");
        out.push_str(name);
        out.push('\n');
        out.push_str(body);
        out.push('\n');
    }
    out
}

#[test]
fn all_view_kinds_registered_and_exercised_by_contracts() {
    let registered = all_registered_components();
    let mut seen_kinds = BTreeSet::new();
    let mut covered_in_contracts = BTreeSet::new();

    for reg in &registered {
        assert!(
            !reg.kinds.is_empty(),
            "component '{}' must declare at least one ViewKind",
            reg.name
        );
        for &kind in reg.kinds {
            assert!(
                seen_kinds.insert(kind.as_str()),
                "ViewKind::{kind:?} registered more than once (duplicate in '{}')",
                reg.name
            );
        }
        assert!(
            !reg.contracts.is_empty(),
            "component '{}' must provide at least one ComponentContract",
            reg.name
        );
        for contract in reg.contracts {
            let app = parse_app(contract.rfl).unwrap_or_else(|err| {
                panic!(
                    "component '{}' contract '{}' failed to parse: {err}",
                    reg.name, contract.name
                )
            });
            for screen in &app.screens {
                collect_view_kinds(&screen.view, &mut covered_in_contracts);
            }
        }
    }

    for kind in ViewKind::ALL {
        assert!(
            seen_kinds.contains(kind.as_str()),
            "ViewKind::{kind:?} is missing from components::all_registered_components()"
        );
        assert!(
            covered_in_contracts.contains(kind.as_str()),
            "ViewKind::{kind:?} is never exercised by any ComponentContract"
        );
    }

    let registered_names: BTreeSet<&str> = registered.iter().map(|r| r.name).collect();
    let mut declared_names = BTreeSet::new();
    for &name in DECLARED_CONTRACT_TESTS {
        assert!(
            declared_names.insert(name),
            "component '{name}' is declared more than once in DECLARED_CONTRACT_TESTS"
        );
    }
    let missing_declared: Vec<&str> = registered_names
        .difference(&declared_names)
        .copied()
        .collect();
    let extra_declared: Vec<&str> = declared_names
        .difference(&registered_names)
        .copied()
        .collect();
    assert!(
        missing_declared.is_empty() && extra_declared.is_empty(),
        "DECLARED_CONTRACT_TESTS out of sync with all_registered_components(); missing={missing_declared:?}, extra={extra_declared:?}"
    );
}

#[test]
fn no_rest_patterns_or_wildcards_in_component_conversions() {
    let components_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/components");
    let entries = std::fs::read_dir(&components_dir).expect("read components dir");
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let src = std::fs::read_to_string(&path).expect("read component source");

        if name == "mod.rs" {
            assert!(
                !src.contains("_ =>"),
                "components/mod.rs must not contain wildcard `_ =>` dispatch arms"
            );
        } else {
            assert!(
                !src.contains("unused_variables"),
                "component file '{name}' must not suppress `unused_variables`"
            );
            assert!(
                !src.contains("build_leaf_modifier(") && !src.contains("build_container_modifier("),
                "component file '{name}' must route common modifiers through ComposeLowerCtx instead of raw build_*_modifier"
            );
            assert!(
                !src.contains("collect_compose_usage"),
                "component file '{name}' must not define or call collect_compose_usage; derive deps from the Compose AST"
            );
            assert!(
                !src.contains("c.out") && !src.contains("ctx.out"),
                "component file '{name}' must not write directly to c.out / ctx.out"
            );
            assert!(
                !src.contains("c.pad") && !src.contains("ctx.pad"),
                "component file '{name}' must not reference c.pad / ctx.pad"
            );
            for forbidden in [
                "collect_mods",
                "raw_buf",
                "from_rendered_buf",
                "SwiftView::raw",
                "SwiftView::Raw",
                "SwiftMod::raw",
                "SwiftMod::Raw",
                "SwiftExpr::raw",
                "SwiftExpr::Raw",
                "ComposeNode::Raw",
                "ComposeNode::Block",
                "ComposeMod::Raw",
                "KotlinExpr::raw",
                "KotlinExpr::Raw",
                "ComposeModChain::from_raw",
                "raw_node",
                "raw_parts(",
                ".base_entry(",
                ".base_value(",
                ".base_keyword(",
                ".base_literal_str(",
                "SwiftSurfaceConfig::legacy",
                "leaf_modifier_with",
                "let _ =",
            ] {
                assert!(
                    !src.contains(forbidden),
                    "component file '{name}' must not use forbidden pattern `{forbidden}`"
                );
            }
            for (line_idx, line) in src.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.starts_with("//") || trimmed.starts_with("///") {
                    continue;
                }
                if (trimmed.contains("Ir {") || trimmed.ends_with("Ir {")) && trimmed.contains("..")
                {
                    panic!(
                        "component file '{name}' line {}: must not use `..` rest pattern in IR destructuring",
                        line_idx + 1
                    );
                }
                if trimmed.contains(": _") {
                    let bytes = trimmed.as_bytes();
                    let mut pos = 0;
                    while let Some(found) = trimmed[pos..].find(": _") {
                        let start = pos + found;
                        let prev = trimmed[..start].chars().next_back();
                        if prev.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                            let after = bytes.get(start + 3).copied();
                            if after.is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_')
                                || after.is_some_and(|b| b.is_ascii_lowercase())
                            {
                                panic!(
                                    "component file '{name}' line {}: must not discard IR field with wildcard `{trimmed}`",
                                    line_idx + 1
                                );
                            }
                        }
                        pos = start + 3;
                    }
                }
            }
        }

        // Reject any `NameIr { ... .. }` rest destructuring across all component modules.
        let mut cursor = 0;
        while let Some(pos) = src[cursor..].find("Ir {") {
            let start = cursor + pos;
            let brace_start = start + 3;
            let mut depth = 0usize;
            let mut end = brace_start;
            for (offset, ch) in src[brace_start..].char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = brace_start + offset + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let pattern = &src[start..end];
            assert!(
                !pattern.contains(".."),
                "component file '{name}' uses rest pattern `..` in `{pattern}` — destructure all IR fields exhaustively"
            );
            cursor = end.max(start + 4);
        }
    }

    for ast_rel in ["src/swiftui/ast.rs", "src/compose/ast.rs"] {
        let ast_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(ast_rel);
        let ast_src = std::fs::read_to_string(&ast_path).expect("read ast source");
        for forbidden in [
            "Raw(",
            "Raw {",
            "fn raw(",
            "raw_buf",
            "from_rendered_buf",
            "ComposeModChain::from_raw",
            "ComposeNode::Block",
        ] {
            assert!(
                !ast_src.contains(forbidden),
                "{ast_rel} must not contain raw escape hatch `{forbidden}`"
            );
        }
    }
}

fn read_dir_with_ext(dir: &Path, ext: &str) -> String {
    let mut combined = String::new();
    let entries =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("failed to read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some(ext) {
            let content = std::fs::read_to_string(&path).expect("read renderer file");
            combined.push_str(&content);
            combined.push('\n');
        }
    }
    combined
}

#[test]
fn devkit_renderers_cover_all_view_kinds() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let swift_renderer = read_dir_with_ext(
        &root.join("swift/RefinelDevKit/Sources/RefinelDevKit/Renderer"),
        "swift",
    );
    let kotlin_renderer = read_dir_with_ext(
        &root
            .join("android/RefinelDevKit/refinel-devkit/src/main/java/dev/refinel/devkit/renderer"),
        "kt",
    );

    let mut missing_swift = Vec::new();
    let mut missing_kotlin = Vec::new();
    for kind in ViewKind::ALL {
        let quoted = format!("\"{}\"", kind.as_str());
        if !swift_renderer.contains(&quoted) {
            missing_swift.push(kind.as_str());
        }
        if !kotlin_renderer.contains(&quoted) {
            missing_kotlin.push(kind.as_str());
        }
    }
    assert!(
        missing_swift.is_empty(),
        "Swift RefinelDevKit renderer missing ViewKind tags: {missing_swift:?}"
    );
    assert!(
        missing_kotlin.is_empty(),
        "Android RefinelDevKit renderer missing ViewKind tags: {missing_kotlin:?}"
    );
}

fn is_node_disabled(runtime: &Runtime, node_id: &str) -> bool {
    runtime
        .find_rendered_node(node_id)
        .and_then(|n| n.props.iter().find(|p| p.name == "disabled"))
        .and_then(|p| match &p.value {
            ResolvedPropValue::Bool { value } => Some(*value),
            _ => None,
        })
        .unwrap_or(false)
}

fn node_max_length(runtime: &Runtime, node_id: &str) -> Option<usize> {
    runtime
        .find_rendered_node(node_id)
        .and_then(|n| n.props.iter().find(|p| p.name == "max-length"))
        .and_then(|p| match &p.value {
            ResolvedPropValue::Number { value } if value.is_finite() && *value >= 0.0 => {
                Some(value.floor() as usize)
            }
            _ => None,
        })
}

fn node_bind_state(runtime: &Runtime, node_id: &str) -> Option<String> {
    runtime
        .find_rendered_node(node_id)
        .and_then(|n| n.props.iter().find(|p| p.name == "bind"))
        .and_then(|p| match &p.value {
            ResolvedPropValue::StateBind { state_name, .. } => Some(state_name.clone()),
            _ => None,
        })
}

fn node_action_call(
    runtime: &Runtime,
    node_id: &str,
    prop: &str,
) -> Option<(String, Vec<RuntimeValue>)> {
    runtime
        .find_rendered_node(node_id)
        .and_then(|n| n.props.iter().find(|p| p.name == prop))
        .and_then(|p| match &p.value {
            ResolvedPropValue::Action { name, args } => Some((name.clone(), args.clone())),
            _ => None,
        })
}

fn find_ast_node_by_id<'a>(node: &'a ViewNode, target: &str) -> Option<&'a ViewNode> {
    if node.id.as_deref() == Some(target) {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_ast_node_by_id(child, target) {
            return Some(found);
        }
    }
    None
}

fn node_prop_number(runtime: &Runtime, node_id: &str, prop: &str) -> Option<f64> {
    runtime
        .find_rendered_node(node_id)
        .and_then(|n| n.props.iter().find(|p| p.name == prop))
        .and_then(|p| match &p.value {
            ResolvedPropValue::Number { value } if value.is_finite() => Some(*value),
            _ => None,
        })
}

fn node_prop_string(runtime: &Runtime, node_id: &str, prop: &str) -> Option<String> {
    runtime
        .find_rendered_node(node_id)
        .and_then(|n| n.props.iter().find(|p| p.name == prop))
        .and_then(|p| match &p.value {
            ResolvedPropValue::String { value } | ResolvedPropValue::Keyword { value } => {
                Some(value.clone())
            }
            _ => None,
        })
}

fn node_state_bind_bool(node: &refinel_core::RenderNode) -> bool {
    node.props
        .iter()
        .find(|p| p.name == "bind")
        .is_some_and(|p| match &p.value {
            ResolvedPropValue::StateBind { value, .. } => value == "true",
            _ => false,
        })
}

fn is_node_visible_in_runtime(root: &refinel_core::RenderNode, target: &str) -> bool {
    let matches_target = |n: &refinel_core::RenderNode| {
        n.id == target
            || n.source_id.as_deref() == Some(target)
            || n.id.starts_with(&format!("{target}#"))
    };
    fn walk(
        n: &refinel_core::RenderNode,
        matches_target: &impl Fn(&refinel_core::RenderNode) -> bool,
    ) -> bool {
        let is_hidden = n
            .props
            .iter()
            .find(|p| p.name == "visible")
            .is_some_and(|p| matches!(&p.value, ResolvedPropValue::Bool { value: false }));
        if is_hidden {
            return false;
        }
        if matches!(n.kind.as_str(), "alert" | "sheet" | "dialog") && !node_state_bind_bool(n) {
            return false;
        }
        if matches_target(n) {
            return true;
        }
        if n.kind == "disclosure" {
            let expanded = node_state_bind_bool(n);
            return n.children.iter().any(|ch| {
                if ch.kind == "disclosure-header" || expanded {
                    walk(ch, matches_target)
                } else {
                    false
                }
            });
        }
        n.children.iter().any(|ch| walk(ch, matches_target))
    }
    walk(root, &matches_target)
}

fn is_choice_item_disabled(runtime: &Runtime, node_id: &str, value: &str) -> bool {
    let Some(node) = runtime.find_rendered_node(node_id) else {
        return false;
    };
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
            return ch
                .props
                .iter()
                .find(|p| p.name == "disabled")
                .is_some_and(|p| matches!(&p.value, ResolvedPropValue::Bool { value: true }));
        }
    }
    false
}

fn lookup_state<'a>(runtime: &'a Runtime, name: &str) -> Option<&'a RuntimeValue> {
    runtime
        .state()
        .get(name)
        .or_else(|| runtime.shared_state().get(name))
}

fn run_contract_on_runtime(label: &str, app: &App, steps: &[ContractStep]) {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    rt.block_on(async {
        let mut runtime = Runtime::new(app.clone())
            .unwrap_or_else(|e| panic!("{label}: Runtime::new failed: {e}"));
        let host = MockCapabilityHost::new();

        for (idx, step) in steps.iter().enumerate() {
            match *step {
                ContractStep::Tap(node_id) => {
                    if is_node_disabled(&runtime, node_id) {
                        continue;
                    }
                    if let Some((action, args)) = node_action_call(&runtime, node_id, "on-tap") {
                        runtime
                            .dispatch_action(&action, &args, &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} Tap({node_id}): {e}")
                            });
                    }
                }
                ContractStep::ToggleControl(node_id) => {
                    if is_node_disabled(&runtime, node_id) {
                        continue;
                    }
                    if let Some(state_name) = node_bind_state(&runtime, node_id) {
                        let cur = lookup_state(&runtime, &state_name)
                            .and_then(RuntimeValue::as_bool)
                            .unwrap_or(false);
                        runtime
                            .set_state_with_hooks(
                                &state_name,
                                RuntimeValue::Bool(!cur),
                                &host,
                            )
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} ToggleControl({node_id}): {e}")
                            });
                    }
                    if let Some((action, args)) = node_action_call(&runtime, node_id, "on-change") {
                        runtime
                            .dispatch_action(&action, &args, &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} ToggleControl on-change({node_id}): {e}")
                            });
                    }
                }
                ContractStep::AdjustSlider { node_id, value } => {
                    if is_node_disabled(&runtime, node_id) {
                        continue;
                    }
                    let lo = node_prop_number(&runtime, node_id, "min").unwrap_or(0.0);
                    let hi = node_prop_number(&runtime, node_id, "max").unwrap_or(100.0);
                    let clamped = value.clamp(lo, hi.max(lo));
                    let snapped = match node_prop_number(&runtime, node_id, "step") {
                        Some(step_val) if step_val > 0.0 => {
                            (lo + ((clamped - lo) / step_val).round() * step_val).clamp(lo, hi.max(lo))
                        }
                        _ => clamped,
                    };
                    if let Some(state_name) = node_bind_state(&runtime, node_id) {
                        let next_val = match lookup_state(&runtime, &state_name) {
                            Some(RuntimeValue::Int(_)) => RuntimeValue::Int(snapped.round() as i64),
                            _ => RuntimeValue::Float(snapped),
                        };
                        runtime
                            .set_state_with_hooks(&state_name, next_val, &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} AdjustSlider({node_id}): {e}")
                            });
                    }
                    if let Some((action, args)) = node_action_call(&runtime, node_id, "on-change") {
                        runtime
                            .dispatch_action(&action, &args, &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} AdjustSlider on-change({node_id}): {e}")
                            });
                    }
                }
                ContractStep::StepBy { node_id, delta } => {
                    if is_node_disabled(&runtime, node_id) {
                        continue;
                    }
                    let lo = node_prop_number(&runtime, node_id, "min").unwrap_or(0.0);
                    let hi = node_prop_number(&runtime, node_id, "max").unwrap_or(100.0);
                    let step_val = node_prop_number(&runtime, node_id, "step")
                        .unwrap_or(1.0)
                        .max(0.0001);
                    let dir = if delta >= 0 { 1.0 } else { -1.0 };
                    for _ in 0..delta.unsigned_abs() {
                        let mut changed = false;
                        if let Some(state_name) = node_bind_state(&runtime, node_id) {
                            match lookup_state(&runtime, &state_name).cloned() {
                                Some(RuntimeValue::Int(cur)) => {
                                    let next = ((cur as f64 + dir * step_val.max(1.0)).round() as i64)
                                        .clamp(lo.round() as i64, hi.round() as i64);
                                    if next != cur {
                                        changed = true;
                                        runtime
                                            .set_state_with_hooks(
                                                &state_name,
                                                RuntimeValue::Int(next),
                                                &host,
                                            )
                                            .await
                                            .unwrap_or_else(|e| {
                                                panic!("{label} step {idx} StepBy({node_id}): {e}")
                                            });
                                    }
                                }
                                Some(RuntimeValue::Float(cur)) => {
                                    let next = (cur + dir * step_val).clamp(lo, hi.max(lo));
                                    if (next - cur).abs() > f64::EPSILON {
                                        changed = true;
                                        runtime
                                            .set_state_with_hooks(
                                                &state_name,
                                                RuntimeValue::Float(next),
                                                &host,
                                            )
                                            .await
                                            .unwrap_or_else(|e| {
                                                panic!("{label} step {idx} StepBy({node_id}): {e}")
                                            });
                                    }
                                }
                                _ => {}
                            }
                        }
                        if changed
                            && let Some((action, args)) =
                                node_action_call(&runtime, node_id, "on-change")
                        {
                            runtime
                                .dispatch_action(&action, &args, &host)
                                .await
                                .unwrap_or_else(|e| {
                                    panic!("{label} step {idx} StepBy on-change({node_id}): {e}")
                                });
                        }
                    }
                }
                ContractStep::SelectChoice { node_id, value } => {
                    let kind = runtime
                        .find_rendered_node(node_id)
                        .map(|n| n.kind.clone())
                        .unwrap_or_default();
                    if kind != "tabs" && is_node_disabled(&runtime, node_id) {
                        continue;
                    }
                    if is_choice_item_disabled(&runtime, node_id, value) {
                        continue;
                    }
                    let mut final_val = value.to_string();
                    if kind == "date-picker" {
                        if let Some(lo) = node_prop_string(&runtime, node_id, "min")
                            && final_val < lo
                        {
                            final_val = lo;
                        }
                        if let Some(hi) = node_prop_string(&runtime, node_id, "max")
                            && final_val > hi
                        {
                            final_val = hi;
                        }
                    }
                    let mut changed = false;
                    if let Some(state_name) = node_bind_state(&runtime, node_id) {
                        let prev = lookup_state(&runtime, &state_name)
                            .and_then(RuntimeValue::as_str)
                            .unwrap_or("");
                        if prev != final_val {
                            changed = true;
                            runtime
                                .set_state_with_hooks(
                                    &state_name,
                                    RuntimeValue::Str(final_val),
                                    &host,
                                )
                                .await
                                .unwrap_or_else(|e| {
                                    panic!("{label} step {idx} SelectChoice({node_id}): {e}")
                                });
                        }
                    }
                    if changed
                        && let Some((action, args)) =
                            node_action_call(&runtime, node_id, "on-change")
                    {
                        runtime
                            .dispatch_action(&action, &args, &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} SelectChoice on-change({node_id}): {e}")
                            });
                    }
                }
                ContractStep::ConfirmAlert(node_id) => {
                    let is_open = runtime
                        .find_rendered_node(node_id)
                        .is_some_and(node_state_bind_bool);
                    if !is_open {
                        continue;
                    }
                    let on_confirm = node_action_call(&runtime, node_id, "on-confirm");
                    if let Some(state_name) = node_bind_state(&runtime, node_id) {
                        runtime
                            .set_state_with_hooks(&state_name, RuntimeValue::Bool(false), &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} ConfirmAlert({node_id}): {e}")
                            });
                    }
                    if let Some((action, args)) = on_confirm {
                        runtime
                            .dispatch_action(&action, &args, &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} ConfirmAlert on-confirm({node_id}): {e}")
                            });
                    }
                }
                ContractStep::DismissOverlay(node_id) => {
                    let Some(node) = runtime.find_rendered_node(node_id) else {
                        continue;
                    };
                    if !node_state_bind_bool(node) {
                        continue;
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
                        continue;
                    }
                    let on_dismiss = node_action_call(&runtime, node_id, "on-dismiss");
                    if let Some(state_name) = node_bind_state(&runtime, node_id) {
                        runtime
                            .set_state_with_hooks(&state_name, RuntimeValue::Bool(false), &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} DismissOverlay({node_id}): {e}")
                            });
                    }
                    if let Some((action, args)) = on_dismiss {
                        runtime
                            .dispatch_action(&action, &args, &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} DismissOverlay on-dismiss({node_id}): {e}")
                            });
                    }
                }
                ContractStep::InputText { node_id, value } => {
                    if is_node_disabled(&runtime, node_id) {
                        continue;
                    }
                    let truncated: String = match node_max_length(&runtime, node_id) {
                        Some(max_len) => value.chars().take(max_len).collect(),
                        None => value.to_string(),
                    };
                    if let Some(state_name) = node_bind_state(&runtime, node_id) {
                        runtime
                            .set_state_with_hooks(
                                &state_name,
                                RuntimeValue::Str(truncated),
                                &host,
                            )
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} InputText({node_id}): {e}")
                            });
                    }
                    if let Some((action, args)) = node_action_call(&runtime, node_id, "on-change") {
                        runtime
                            .dispatch_action(&action, &args, &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} InputText on-change({node_id}): {e}")
                            });
                    }
                }
                ContractStep::Submit(node_id) => {
                    if is_node_disabled(&runtime, node_id) {
                        continue;
                    }
                    if let Some((action, args)) = node_action_call(&runtime, node_id, "on-submit") {
                        runtime
                            .dispatch_action(&action, &args, &host)
                            .await
                            .unwrap_or_else(|e| {
                                panic!("{label} step {idx} Submit({node_id}): {e}")
                            });
                    }
                }
                ContractStep::SetBool { state, value } => {
                    runtime
                        .set_state_with_hooks(state, RuntimeValue::Bool(value), &host)
                        .await
                        .unwrap_or_else(|e| panic!("{label} step {idx} SetBool({state}): {e}"));
                }
                ContractStep::SetInt { state, value } => {
                    runtime
                        .set_state_with_hooks(state, RuntimeValue::Int(value), &host)
                        .await
                        .unwrap_or_else(|e| panic!("{label} step {idx} SetInt({state}): {e}"));
                }
                ContractStep::SetFloat { state, value } => {
                    runtime
                        .set_state_with_hooks(state, RuntimeValue::Float(value), &host)
                        .await
                        .unwrap_or_else(|e| panic!("{label} step {idx} SetFloat({state}): {e}"));
                }
                ContractStep::SetString { state, value } => {
                    runtime
                        .set_state_with_hooks(
                            state,
                            RuntimeValue::Str(value.to_string()),
                            &host,
                        )
                        .await
                        .unwrap_or_else(|e| panic!("{label} step {idx} SetString({state}): {e}"));
                }
                ContractStep::ExpectInt { state, expected } => {
                    let actual = lookup_state(&runtime, state)
                        .and_then(RuntimeValue::as_i64)
                        .unwrap_or_else(|| {
                            panic!("{label} step {idx}: missing int state '{state}'")
                        });
                    assert_eq!(actual, expected, "{label} step {idx}: state '{state}'");
                }
                ContractStep::ExpectFloat {
                    state,
                    expected,
                    tolerance,
                } => {
                    let actual = lookup_state(&runtime, state)
                        .and_then(RuntimeValue::as_f64)
                        .unwrap_or_else(|| {
                            panic!("{label} step {idx}: missing float state '{state}'")
                        });
                    assert!(
                        (actual - expected).abs() <= tolerance,
                        "{label} step {idx}: state '{state}' expected {expected} +/- {tolerance}, got {actual}"
                    );
                }
                ContractStep::ExpectBool { state, expected } => {
                    let actual = lookup_state(&runtime, state)
                        .and_then(RuntimeValue::as_bool)
                        .unwrap_or_else(|| {
                            panic!("{label} step {idx}: missing bool state '{state}'")
                        });
                    assert_eq!(actual, expected, "{label} step {idx}: state '{state}'");
                }
                ContractStep::ExpectString { state, expected } => {
                    let actual = lookup_state(&runtime, state)
                        .and_then(RuntimeValue::as_str)
                        .unwrap_or_else(|| {
                            panic!("{label} step {idx}: missing string state '{state}'")
                        });
                    assert_eq!(actual, expected, "{label} step {idx}: state '{state}'");
                }
                ContractStep::ExpectNodeExists(node_id) => {
                    assert!(
                        is_node_visible_in_runtime(runtime.tree(), node_id),
                        "{label} step {idx}: expected visible rendered node '{node_id}'"
                    );
                }
                ContractStep::ExpectNodeAbsent(node_id) => {
                    assert!(
                        !is_node_visible_in_runtime(runtime.tree(), node_id),
                        "{label} step {idx}: expected rendered node '{node_id}' to be absent"
                    );
                }
                ContractStep::ExpectNodePropString {
                    node_id,
                    prop,
                    expected,
                } => {
                    let node = runtime
                        .find_rendered_node(node_id)
                        .unwrap_or_else(|| panic!("{label} step {idx}: missing node '{node_id}'"));
                    let actual = node
                        .props
                        .iter()
                        .find(|p| p.name == prop)
                        .and_then(|p| match &p.value {
                            ResolvedPropValue::String { value }
                            | ResolvedPropValue::Keyword { value } => Some(value.as_str()),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            panic!("{label} step {idx}: node '{node_id}' missing string prop '{prop}'")
                        });
                    assert_eq!(
                        actual, expected,
                        "{label} step {idx}: node '{node_id}' prop '{prop}'"
                    );
                }
                ContractStep::ExpectNodePropBool {
                    node_id,
                    prop,
                    expected,
                } => {
                    let node = runtime
                        .find_rendered_node(node_id)
                        .unwrap_or_else(|| panic!("{label} step {idx}: missing node '{node_id}'"));
                    let actual = node
                        .props
                        .iter()
                        .find(|p| p.name == prop)
                        .and_then(|p| match &p.value {
                            ResolvedPropValue::Bool { value } => Some(*value),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            panic!("{label} step {idx}: node '{node_id}' missing bool prop '{prop}'")
                        });
                    assert_eq!(
                        actual, expected,
                        "{label} step {idx}: node '{node_id}' prop '{prop}'"
                    );
                }
            }
        }
    });
}

fn check_kotlin_delimiters(label: &str, files: &BTreeMap<String, String>) {
    for (name, src) in files {
        if !name.ends_with(".kt") {
            continue;
        }
        let mut stack = Vec::new();
        let bytes = src.as_bytes();
        let mut i = 0;
        let mut in_line_comment = false;
        let mut in_block_comment = false;
        let mut in_string = false;
        while i < bytes.len() {
            let b = bytes[i];
            let next = bytes.get(i + 1).copied();
            if in_line_comment {
                if b == b'\n' {
                    in_line_comment = false;
                }
                i += 1;
                continue;
            }
            if in_block_comment {
                if b == b'*' && next == Some(b'/') {
                    in_block_comment = false;
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }
            if in_string {
                if b == b'\\' {
                    i += 2;
                    continue;
                }
                if b == b'"' {
                    in_string = false;
                }
                i += 1;
                continue;
            }
            if b == b'/' && next == Some(b'/') {
                in_line_comment = true;
                i += 2;
                continue;
            }
            if b == b'/' && next == Some(b'*') {
                in_block_comment = true;
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = true;
                i += 1;
                continue;
            }
            match b {
                b'(' | b'{' | b'[' => stack.push(b),
                b')' => assert_eq!(stack.pop(), Some(b'('), "{label}/{name}: unmatched `)`"),
                b'}' => assert_eq!(stack.pop(), Some(b'{'), "{label}/{name}: unmatched `}}`"),
                b']' => assert_eq!(stack.pop(), Some(b'['), "{label}/{name}: unmatched `]`"),
                _ => {}
            }
            i += 1;
        }
        assert!(
            !in_string && stack.is_empty(),
            "{label}/{name}: unbalanced delimiters (in_string={in_string}, unclosed={stack:?})"
        );
    }
}

fn check_cross_platform_parity(
    label: &str,
    app: &App,
    steps: &[ContractStep],
    swift_all: &str,
    compose_all: &str,
) {
    for step in steps {
        let id = match *step {
            ContractStep::Tap(id)
            | ContractStep::ToggleControl(id)
            | ContractStep::Submit(id)
            | ContractStep::ConfirmAlert(id)
            | ContractStep::DismissOverlay(id)
            | ContractStep::ExpectNodeExists(id)
            | ContractStep::ExpectNodeAbsent(id) => Some(id),
            ContractStep::InputText { node_id, .. }
            | ContractStep::AdjustSlider { node_id, .. }
            | ContractStep::StepBy { node_id, .. }
            | ContractStep::SelectChoice { node_id, .. }
            | ContractStep::ExpectNodePropString { node_id, .. }
            | ContractStep::ExpectNodePropBool { node_id, .. } => Some(node_id),
            _ => None,
        };
        if let Some(id) = id {
            let quoted = format!("\"{id}\"");
            let loop_prefix = format!("\"{id}#");
            let is_swift_alert = app.screens.iter().any(|s| {
                find_ast_node_by_id(&s.view, id).is_some_and(|n| n.kind == ViewKind::Alert)
            });
            if !is_swift_alert {
                assert!(
                    swift_all.contains(&quoted) || swift_all.contains(&loop_prefix),
                    "{label}: SwiftUI output missing targeted node id {quoted}"
                );
            }
            assert!(
                compose_all.contains(&quoted) || compose_all.contains(&loop_prefix),
                "{label}: Compose output missing targeted node id {quoted}"
            );
        }
    }

    let mut nodes = Vec::new();
    for screen in &app.screens {
        collect_ast_nodes(&screen.view, &mut nodes);
    }
    let has_disabled = nodes.iter().any(|n| n.prop("disabled").is_some());
    if has_disabled {
        assert!(
            swift_all.contains(".disabled("),
            "{label}: AST has :disabled but SwiftUI output lacks `.disabled(`"
        );
        assert!(
            compose_all.contains("enabled = !") || compose_all.contains("enabled = false"),
            "{label}: AST has :disabled but Compose output lacks disabled guard"
        );
    }
    let has_max_length = nodes.iter().any(|n| n.prop("max-length").is_some());
    if has_max_length {
        assert!(
            swift_all.contains(".prefix("),
            "{label}: AST has :max-length but SwiftUI output lacks `.prefix(`"
        );
        assert!(
            compose_all.contains("refinelTruncateScalars("),
            "{label}: AST has :max-length but Compose output lacks `refinelTruncateScalars(`"
        );
    }
    if nodes.iter().any(|n| n.prop("opacity").is_some()) {
        assert!(
            swift_all.contains(".opacity("),
            "{label}: SwiftUI missing `.opacity(`"
        );
        assert!(
            compose_all.contains("alpha ="),
            "{label}: Compose missing `alpha =`"
        );
    }
    if nodes.iter().any(|n| n.prop("a11y-label").is_some()) {
        assert!(
            swift_all.contains(".accessibilityLabel("),
            "{label}: SwiftUI missing `.accessibilityLabel(`"
        );
        assert!(
            compose_all.contains("contentDescription ="),
            "{label}: Compose missing `contentDescription =`"
        );
    }
    if nodes.iter().any(|n| n.prop("a11y-hidden").is_some()) {
        assert!(
            swift_all.contains(".accessibilityHidden("),
            "{label}: SwiftUI missing `.accessibilityHidden(`"
        );
        assert!(
            compose_all.contains("invisibleToUser(")
                || compose_all.contains("clearAndSetSemantics"),
            "{label}: Compose missing accessibility hidden modifier"
        );
    }
    if nodes.iter().any(|n| n.prop("border").is_some()) {
        assert!(
            swift_all.contains(".stroke") || swift_all.contains(".overlay("),
            "{label}: SwiftUI missing border modifier"
        );
        assert!(
            compose_all.contains(".border("),
            "{label}: Compose missing `.border(`"
        );
    }
    if nodes.iter().any(|n| n.prop("shadow").is_some()) {
        assert!(
            swift_all.contains(".shadow("),
            "{label}: SwiftUI missing `.shadow(`"
        );
        assert!(
            compose_all.contains("refinelDropShadow(") || compose_all.contains(".shadow("),
            "{label}: Compose missing shadow modifier"
        );
    }
    if nodes.iter().any(|n| n.prop("bg").is_some()) {
        assert!(
            swift_all.contains(".background("),
            "{label}: SwiftUI missing `.background(`"
        );
        assert!(
            compose_all.contains(".background(") || compose_all.contains("drawBehind"),
            "{label}: Compose missing background modifier"
        );
    }
}

struct SwiftcConfig {
    sdk_path: String,
    plugin_path: Option<PathBuf>,
    module_cache: PathBuf,
    semaphore: (Mutex<usize>, Condvar),
}

struct PermitGuard<'a>(&'a (Mutex<usize>, Condvar));

impl Drop for PermitGuard<'_> {
    fn drop(&mut self) {
        let (lock, cvar) = self.0;
        let mut available = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *available += 1;
        cvar.notify_one();
    }
}

fn acquire_permit(semaphore: &(Mutex<usize>, Condvar)) -> PermitGuard<'_> {
    let (lock, cvar) = semaphore;
    let mut available = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    while *available == 0 {
        available = cvar
            .wait(available)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    *available -= 1;
    PermitGuard(semaphore)
}

fn swiftc_config() -> Option<&'static SwiftcConfig> {
    static CONFIG: OnceLock<Option<SwiftcConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            if !Path::new("/usr/bin/swiftc").exists() {
                return None;
            }
            let sdk_out = Command::new("/usr/bin/xcrun")
                .args(["--sdk", "macosx", "--show-sdk-path"])
                .env_remove("DEVELOPER_DIR")
                .env_remove("SDKROOT")
                .env_remove("MACOSX_DEPLOYMENT_TARGET")
                .output()
                .ok()?;
            if !sdk_out.status.success() {
                return None;
            }
            let sdk_path = String::from_utf8_lossy(&sdk_out.stdout).trim().to_string();
            if sdk_path.is_empty() {
                return None;
            }
            let plugin_path = Command::new("/usr/bin/xcrun")
                .args(["--find", "swiftc"])
                .env_remove("DEVELOPER_DIR")
                .env_remove("SDKROOT")
                .env_remove("MACOSX_DEPLOYMENT_TARGET")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .and_then(|swiftc| {
                    Path::new(&swiftc).ancestors().nth(5).map(|dev| {
                        dev.join("Platforms/MacOSX.platform/Developer/usr/lib/swift/host/plugins")
                    })
                })
                .filter(|p| p.is_dir());

            let target_dir = match std::env::var_os("CARGO_TARGET_DIR") {
                Some(dir) if !dir.is_empty() => PathBuf::from(dir),
                _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"),
            };
            let module_cache = target_dir.join("swiftc-module-cache/contract_tests");
            std::fs::create_dir_all(&module_cache).expect("create shared swift module cache");
            let max_jobs = std::thread::available_parallelism()
                .map(|n| n.get().clamp(1, 6))
                .unwrap_or(2);
            Some(SwiftcConfig {
                sdk_path,
                plugin_path,
                module_cache,
                semaphore: (Mutex::new(max_jobs), Condvar::new()),
            })
        })
        .as_ref()
}

fn swiftc_typecheck_single_bundle(label: &str, files: &BTreeMap<String, String>) {
    static BUNDLE_SEQ: AtomicUsize = AtomicUsize::new(0);
    let Some(cfg) = swiftc_config() else {
        return;
    };
    let _permit = acquire_permit(&cfg.semaphore);
    let seq = BUNDLE_SEQ.fetch_add(1, Ordering::Relaxed);
    let safe_label = label.replace(['/', ':'], "_");
    let dir = std::env::temp_dir().join(format!(
        "refinel_contract_swiftc_{}_{}_{}",
        std::process::id(),
        seq,
        safe_label
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create contract swift dir");
    let mut paths = Vec::new();
    for (name, body) in files {
        if name.ends_with(".swift") {
            let p = dir.join(name);
            std::fs::write(&p, body).expect("write swift file");
            paths.push(p);
        }
    }
    let mut cmd = Command::new("/usr/bin/swiftc");
    cmd.arg("-typecheck")
        .arg("-parse-as-library")
        .arg("-swift-version")
        .arg("6")
        .arg("-warnings-as-errors")
        .arg("-module-cache-path")
        .arg(&cfg.module_cache)
        .arg("-sdk")
        .arg(&cfg.sdk_path);
    if let Some(pp) = &cfg.plugin_path {
        cmd.arg("-plugin-path").arg(pp);
    }
    for p in &paths {
        cmd.arg(p);
    }
    let out = cmd
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output()
        .expect("invoke swiftc");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "swiftc failed for contract '{label}':\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn verify_component_contracts(component_name: &str) {
    let reg = all_registered_components()
        .into_iter()
        .find(|r| r.name == component_name)
        .unwrap_or_else(|| panic!("unknown registered component '{component_name}'"));
    for contract in reg.contracts {
        let ComponentContract {
            name,
            rfl,
            steps,
            swift_must_contain,
            compose_must_contain,
        } = *contract;
        let label = format!("{}/{}", reg.name, name);
        let app = parse_app(rfl).unwrap_or_else(|e| panic!("{label}: failed to parse .rfl: {e}"));

        for target in [None, Some(TargetId::SwiftUi), Some(TargetId::Compose)] {
            let report = verify_app_for_target(rfl, &app, target);
            assert!(
                report.valid,
                "{label}: verify failed for target {target:?}: {:?}",
                report.diagnostics
            );
        }

        run_contract_on_runtime(&label, &app, steps);

        let swift = compile_swiftui(&app)
            .unwrap_or_else(|e| panic!("{label}: compile_swiftui failed: {e}"));
        let compose = compile_compose(&app)
            .unwrap_or_else(|e| panic!("{label}: compile_compose failed: {e}"));

        let swift_all = concat_bundle_files(&swift.files);
        let compose_all = concat_bundle_files(&compose.files);

        for needle in swift_must_contain {
            assert!(
                swift_all.contains(needle),
                "{label}: SwiftUI output missing expected snippet `{needle}`"
            );
        }
        for needle in compose_must_contain {
            assert!(
                compose_all.contains(needle),
                "{label}: Compose output missing expected snippet `{needle}`"
            );
        }

        check_cross_platform_parity(&label, &app, steps, &swift_all, &compose_all);
        check_kotlin_delimiters(&label, &compose.files);
        swiftc_typecheck_single_bundle(&label, &swift.files);
        compose_typecheck::compose_typecheck_bundle(&compose.files, &label);
        swiftui_headless::run_swiftui_contract(&label, &app, &swift.files, steps);
        compose_typecheck::run_compose_contract(&label, &app, &compose.files, steps);
    }
    for &kind in reg.kinds {
        property_sensitivity::verify_kind_property_sensitivity(kind);
    }
}

macro_rules! declare_component_contract_tests {
    ( $( $fn_ident:ident => $name:literal ),* $(,)? ) => {
        const DECLARED_CONTRACT_TESTS: &[&str] = &[ $( $name ),* ];

        mod contract {
            $(
                #[test]
                fn $fn_ident() {
                    super::verify_component_contracts($name);
                }
            )*
        }
    };
}

declare_component_contract_tests! {
    vstack => "vstack",
    hstack => "hstack",
    box_zstack => "box_zstack",
    grid => "grid",
    text => "text",
    span => "span",
    button => "button",
    text_field => "text_field",
    text_area => "text_area",
    password_field => "password_field",
    image => "image",
    icon => "icon",
    toggle => "toggle",
    checkbox => "checkbox",
    slider => "slider",
    select => "select",
    option => "option",
    date_picker => "date_picker",
    spinner => "spinner",
    divider => "divider",
    spacer => "spacer",
    progress => "progress",
    segmented => "segmented",
    stepper => "stepper",
    alert => "alert",
    sheet => "sheet",
    dialog => "dialog",
    tabs => "tabs",
    tab => "tab",
    radio_group => "radio_group",
    disclosure => "disclosure",
    disclosure_header => "disclosure_header",
    link => "link",
    r#if => "if",
    r#for => "for",
}

#[test]
fn compose_typechecker_rejects_invalid_kotlin_when_available() {
    let mut broken = BTreeMap::new();
    broken.insert(
        "Broken.kt".to_string(),
        "import androidx.compose.runtime.Composable\n@Composable\nfun Broken() {\n    NonExistentWidget()\n}\n".to_string(),
    );
    if let Some(res) = compose_typecheck::try_compose_typecheck_bundle(&broken) {
        let err = res.expect_err("expected kotlinc to reject unresolved NonExistentWidget()");
        assert!(
            err.contains("NonExistentWidget"),
            "unexpected kotlinc error message:\n{err}"
        );
    }
}
