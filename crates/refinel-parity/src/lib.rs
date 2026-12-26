//! Cross-target UI state trace parity harness.
//!
//! The crate compares step-by-step state traces between the canonical
//! `refinel-core` `Runtime`, generated SwiftUI, and generated Jetpack Compose.
//! It is designed as a reusable base for future coordinate-diff and
//! pairwise-reduction parity work.

pub mod ahem_font;
pub mod layout;
pub mod pairwise;
pub mod shrink;
pub use layout::{LayoutApp, LayoutSnapshot, NodeRect};
pub use pairwise::{
    ContainerFactor, FlowFactor, LeafFactor, PairwiseAssignment, PairwiseCase, SizingFactor,
    SurfaceFactor, generate_pairwise_cases,
};

use refinel_core::ast::{App, ValueType};
use refinel_core::{
    CapabilityHost, ControlInteraction, RenderNode, ResolvedPropValue, Runtime, RuntimeError,
    RuntimeValue, parse_app,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::{Arc, Mutex};

/// A single operation applied by every target's state trace harness.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TraceStep {
    InspectState,
    Tap { node_id: String },
    ToggleControl { node_id: String },
    InputText { node_id: String, value: String },
    AdvanceTimeMs { ms: u64 },
}

/// State trace captured after a single trace step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceSnapshot {
    pub step: usize,
    pub active_screen: String,
    pub can_go_back: bool,
    pub state: BTreeMap<String, String>,
    pub visible_ids: Vec<String>,
    pub texts: BTreeMap<String, String>,
    #[serde(default)]
    pub async_log: Vec<String>,
}

/// One trace scenario: an `.rfl` app plus the ordered sequence of steps.
#[derive(Debug, Clone)]
pub struct TraceApp {
    pub name: String,
    pub rfl: String,
    pub steps: Vec<TraceStep>,
}

impl TraceApp {
    pub fn parse(&self) -> Result<App, String> {
        parse_app(&self.rfl).map_err(|e| format!("{e:?}"))
    }
}

/// Deterministic capability host used for core trace execution.
pub struct ParityCapabilityHost {
    storage: Arc<Mutex<BTreeMap<String, String>>>,
}

impl Default for ParityCapabilityHost {
    fn default() -> Self {
        Self {
            storage: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }
}

impl ParityCapabilityHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_async_capability() -> Self {
        Self::default()
    }
}

impl CapabilityHost for ParityCapabilityHost {
    fn invoke(
        &self,
        capability: &str,
        args: &[RuntimeValue],
    ) -> impl Future<Output = Result<RuntimeValue, RuntimeError>> + Send {
        let storage = Arc::clone(&self.storage);
        let capability = capability.to_string();
        let args = args.to_vec();
        async move {
            match capability.as_str() {
                "storage/set" => {
                    let key = args
                        .first()
                        .and_then(RuntimeValue::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let value = args
                        .get(1)
                        .and_then(RuntimeValue::as_str)
                        .unwrap_or_default()
                        .to_string();
                    storage.lock().unwrap().insert(key, value);
                    Ok(RuntimeValue::Unit)
                }
                "storage/get" => {
                    let key = args
                        .first()
                        .and_then(RuntimeValue::as_str)
                        .unwrap_or_default();
                    let value = storage
                        .lock()
                        .unwrap()
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| "value-from-capability".to_string());
                    Ok(RuntimeValue::some(RuntimeValue::Str(value)))
                }
                "storage/remove" => {
                    if let Some(key) = args.first().and_then(RuntimeValue::as_str) {
                        storage.lock().unwrap().remove(key);
                    }
                    Ok(RuntimeValue::Unit)
                }
                "device/uuid" => Ok(RuntimeValue::Str(
                    "00000000-0000-4000-8000-000000000000".to_string(),
                )),
                "clock/now-ms" => Ok(RuntimeValue::Float(0.0)),
                "clipboard/copy" | "haptics/impact" => Ok(RuntimeValue::Unit),
                "url/open" => Ok(RuntimeValue::Bool(true)),
                "biometrics/authenticate" => Ok(RuntimeValue::Bool(true)),
                other => Err(RuntimeError::CapabilityFailed {
                    capability: other.to_string(),
                    message: "unsupported capability in parity host".to_string(),
                }),
            }
        }
    }
}

fn collect_visible_ids(node: &RenderNode, out: &mut BTreeSet<String>) {
    let hidden = node.props.iter().any(|p| {
        p.name == "visible" && matches!(&p.value, ResolvedPropValue::Bool { value: false })
    });
    if hidden {
        return;
    }
    let overlay_open = |n: &RenderNode| {
        n.props
            .iter()
            .find(|p| p.name == "bind")
            .is_some_and(|p| match &p.value {
                ResolvedPropValue::StateBind { value, .. } => value == "true",
                _ => false,
            })
    };
    if matches!(node.kind.as_str(), "alert" | "sheet" | "dialog") && !overlay_open(node) {
        return;
    }
    if !node.id.is_empty() {
        out.insert(node.id.clone());
    }
    if node.kind == "disclosure" {
        let expanded = overlay_open(node);
        for child in &node.children {
            if child.kind == "disclosure-header" || expanded {
                collect_visible_ids(child, out);
            }
        }
        return;
    }
    for child in &node.children {
        collect_visible_ids(child, out);
    }
}

fn collect_core_texts(
    node: &RenderNode,
    visible: &BTreeSet<String>,
    out: &mut BTreeMap<String, String>,
) {
    if !visible.contains(&node.id) {
        return;
    }
    if node.kind == "text" {
        let value = node
            .props
            .iter()
            .find(|p| p.name == "value" || p.name == "text")
            .and_then(|p| match &p.value {
                ResolvedPropValue::String { value } => Some(value.clone()),
                _ => None,
            });
        if let Some(value) = value {
            out.insert(node.id.clone(), value);
        }
    }
    for child in &node.children {
        collect_core_texts(child, visible, out);
    }
}

fn log_from_state(app: &App, shared: &BTreeMap<String, RuntimeValue>) -> Vec<String> {
    let Some(decl) = app.states.iter().find(|s| s.name == "async_log") else {
        return Vec::new();
    };
    if !matches!(decl.ty, ValueType::String) {
        return Vec::new();
    }
    shared
        .get("async_log")
        .and_then(RuntimeValue::as_str)
        .map(|s| {
            s.split(';')
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Runs a trace case against `refinel-core`'s canonical `Runtime`.
pub async fn run_core_trace(case: &TraceApp) -> Result<Vec<TraceSnapshot>, String> {
    let app = case.parse()?;
    let mut runtime = Runtime::new(app.clone()).map_err(|e| e.to_string())?;
    let host = ParityCapabilityHost::with_async_capability();
    runtime
        .dispatch_initial_appear(&host)
        .await
        .map_err(|e| e.to_string())?;

    let mut snapshots = Vec::with_capacity(case.steps.len());
    for (step_idx, step) in case.steps.iter().enumerate() {
        match step {
            TraceStep::InspectState => {}
            TraceStep::Tap { node_id } => {
                runtime
                    .perform_interaction(ControlInteraction::Tap { node_id }, &host)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            TraceStep::ToggleControl { node_id } => {
                runtime
                    .perform_interaction(ControlInteraction::ToggleControl { node_id }, &host)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            TraceStep::InputText { node_id, value } => {
                runtime
                    .perform_interaction(ControlInteraction::InputText { node_id, value }, &host)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            TraceStep::AdvanceTimeMs { ms } => {
                runtime
                    .advance_ticks(*ms as f64, &host)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }

        let mut visible_set = BTreeSet::new();
        collect_visible_ids(runtime.tree(), &mut visible_set);
        let mut texts = BTreeMap::new();
        collect_core_texts(runtime.tree(), &visible_set, &mut texts);
        let visible_ids: Vec<String> = visible_set.into_iter().collect();

        let mut state = BTreeMap::new();
        for decl in &app.states {
            if let Some(value) = runtime.shared_state().get(&decl.name) {
                state.insert(decl.name.clone(), value.to_display_string());
            }
        }
        for (name, value) in runtime.derived_state() {
            state.insert(name, value.to_display_string());
        }
        let async_log = log_from_state(&app, runtime.shared_state());

        snapshots.push(TraceSnapshot {
            step: step_idx,
            active_screen: runtime.active_screen().to_string(),
            can_go_back: runtime.can_go_back(),
            state,
            visible_ids,
            texts,
            async_log,
        });
    }
    Ok(snapshots)
}

/// Serializes one trace snapshot list into the canonical JSON trace string.
pub fn trace_to_json(snapshots: &[TraceSnapshot]) -> Result<String, String> {
    serde_json::to_string(snapshots).map_err(|e| e.to_string())
}
