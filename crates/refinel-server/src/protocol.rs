use crate::ai_chat::{ChatSnapshot, NodeAiSnapshot};
use crate::ai_config::{AiConfig, AvailableModel, SecretUpdate};
use refinel_core::{
    ColorPair, InteractionState, RenderDiff, ResolvedProp, ResolvedPropValue, RewriteOp,
    RuntimeSnapshot, RuntimeValue,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EditTarget {
    Screen { name: String },
    Component { name: String },
}

impl EditTarget {
    pub fn name(&self) -> &str {
        match self {
            Self::Screen { name } | Self::Component { name } => name,
        }
    }

    pub fn is_component(&self) -> bool {
        matches!(self, Self::Component { .. })
    }

    pub fn component_name(&self) -> Option<&str> {
        match self {
            Self::Component { name } => Some(name.as_str()),
            Self::Screen { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreviewOverlay {
    #[serde(default)]
    pub node_overrides: BTreeMap<String, BTreeMap<String, ResolvedPropValue>>,
    #[serde(default)]
    pub color_token_overrides: BTreeMap<String, ColorPair>,
    #[serde(default)]
    pub number_token_overrides: BTreeMap<String, f64>,
}

impl PreviewOverlay {
    pub fn is_empty(&self) -> bool {
        self.node_overrides.is_empty()
            && self.color_token_overrides.is_empty()
            && self.number_token_overrides.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariantProposalInput {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    pub sexpr: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VariantSnapshot {
    pub id: String,
    pub title: String,
    pub snapshot: RuntimeSnapshot,
    pub shared_state_keys: Vec<String>,
    pub local_state_keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Snapshot {
        snapshot: RuntimeSnapshot,
        source: String,
        #[serde(default)]
        can_undo: bool,
        #[serde(default)]
        can_redo: bool,
    },
    TargetSnapshot {
        target: EditTarget,
        snapshot: RuntimeSnapshot,
        source: String,
        #[serde(default)]
        can_undo: bool,
        #[serde(default)]
        can_redo: bool,
    },
    TargetPreview {
        target: EditTarget,
        snapshot: RuntimeSnapshot,
    },
    Diff {
        diff: RenderDiff,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
        #[serde(default)]
        can_undo: bool,
        #[serde(default)]
        can_redo: bool,
    },
    Variants {
        active: bool,
        variants: Vec<VariantSnapshot>,
        #[serde(default)]
        can_undo: bool,
        #[serde(default)]
        can_redo: bool,
    },
    PreviewPatch {
        #[serde(flatten)]
        overlay: PreviewOverlay,
    },
    ClearPreview,
    SelectionSync {
        selection: Option<SelectionState>,
    },
    DragLockState {
        active: bool,
    },
    CapabilityRequest {
        request_id: String,
        capability: String,
        args: Vec<RuntimeValue>,
    },
    EditAck {
        ok: bool,
        revision: u64,
        error: Option<String>,
    },
    AiChatState {
        state: ChatSnapshot,
    },
    NodeAiState {
        state: NodeAiSnapshot,
    },
    AiConfigSync {
        config: AiConfig,
    },
    AiModelsResult {
        models: Vec<AvailableModel>,
        error: Option<String>,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    InvokeAction {
        action: String,
        #[serde(default)]
        args: Vec<RuntimeValue>,
    },
    InvokeEvent {
        event: String,
        source_id: String,
    },
    SetState {
        name: String,
        value: RuntimeValue,
    },
    SetViewport {
        width: f64,
        height: f64,
    },
    SetInteractionState {
        #[serde(flatten)]
        interaction: InteractionState,
    },
    SelectScreen {
        screen: String,
    },
    NavigateBack,
    SelectNode {
        #[serde(default)]
        node_id: Option<String>,
        #[serde(default)]
        property: Option<String>,
        #[serde(default)]
        ai_request: Option<String>,
    },
    CommitEdit {
        ops: Vec<RewriteOp>,
    },
    CommitTargetEdit {
        target: EditTarget,
        ops: Vec<RewriteOp>,
    },
    SetEditTarget {
        target: EditTarget,
        #[serde(default)]
        component_params: BTreeMap<String, RuntimeValue>,
    },
    PreviewTarget {
        target: EditTarget,
        #[serde(default)]
        component_params: BTreeMap<String, RuntimeValue>,
    },
    CreateComponent {
        name: String,
    },
    PreviewPatch {
        #[serde(flatten)]
        overlay: PreviewOverlay,
    },
    ClearPreview,
    SetDragLock {
        active: bool,
    },
    Undo,
    Redo,
    InvokeVariantAction {
        variant_id: String,
        action: String,
        #[serde(default)]
        args: Vec<RuntimeValue>,
    },
    SetVariantState {
        variant_id: String,
        name: String,
        value: RuntimeValue,
    },
    AdoptVariant {
        variant_id: String,
    },
    DismissVariants,
    CapabilityResult {
        request_id: String,
        ok: bool,
        #[serde(default)]
        value: Option<RuntimeValue>,
        #[serde(default)]
        error: Option<String>,
    },
    SetMockMode {
        enabled: bool,
    },
    SetTickPaused {
        paused: bool,
    },
    SendAiChat {
        prompt: String,
    },
    CancelAiChat,
    ClearAiChat,
    SendNodeAi {
        node_id: String,
        prompt: String,
    },
    CancelNodeAi,
    ClearNodeAi,
    UpdateAiConfig {
        config: AiConfig,
        #[serde(default)]
        secret_update: SecretUpdate,
        #[serde(default)]
        persist: bool,
    },
    FetchAiModels {
        config: AiConfig,
    },
    RequestAiState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectionState {
    pub node_id: String,
    pub node_kind: String,
    pub screen: String,
    pub property: Option<String>,
    pub ai_request: Option<String>,
    pub props: Vec<ResolvedProp>,
}
