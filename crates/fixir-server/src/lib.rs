pub mod ai_chat;
pub mod mcp;
pub mod protocol;
pub mod session;
pub mod ws;

pub use ai_chat::{AiChatEngine, ChatMessage, ChatRole};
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
pub use ws::{build_router, serve, serve_listener};
