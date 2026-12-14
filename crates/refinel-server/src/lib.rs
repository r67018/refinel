pub mod ai_chat;
pub mod ai_config;
pub mod ai_providers;
pub mod mcp;
pub mod protocol;
pub mod session;
pub mod ws;

pub use ai_chat::{
    AiChatEngine, ChatMessage, ChatRole, ChatSnapshot, ToolExecutionRecord, ToolRunStatus,
};
pub use ai_config::{
    AiBackendKind, AiConfig, ApiEndpointPreset, AvailableModel, CliPreset, STANDARD_EFFORT_LEVELS,
};
pub use ai_providers::fetch_available_models;
pub use mcp::{
    McpBackend, McpServer, ToolRpcRequest, ToolRpcResponse, check_server_health, run_stdio_mcp,
};
pub use protocol::{
    ClientMessage, PreviewOverlay, SelectionState, ServerMessage, VariantProposalInput,
    VariantSnapshot,
};
pub use session::{
    CommitResult, CompileOutput, DEFAULT_DRAG_LOCK_TIMEOUT, DevSession, InitialWsState,
    ProposeVariantsResult, SessionError, SourceResponse, StateResponse, default_compiler_registry,
};
pub use ws::{build_router, build_router_with_ai, serve, serve_listener};
