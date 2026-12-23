pub mod ai_chat;
pub mod ai_config;
pub(crate) mod ai_offline;
pub mod ai_providers;
pub mod mcp;
pub mod protocol;
pub mod session;
pub mod storage;
pub mod ws;

pub use ai_chat::{
    AiChatEngine, ChatMessage, ChatRole, ChatSnapshot, NodeAiSnapshot, ToolExecutionRecord,
    ToolRunStatus,
};
pub use ai_config::{
    AI_SETTINGS_SCHEMA_VERSION, AiBackendKind, AiConfig, AiConfigLoadResult, ApiKeySource,
    ApiProfileConfig, AvailableModel, CliPreset, CliProfileConfig, DEFAULT_API_PROFILE_ID,
    PersistedAiSettings, STANDARD_EFFORT_LEVELS, SecretUpdate, secret_ref_for_api_profile,
};
pub use ai_providers::{
    AiEditScope, ConversationItem, ProviderToolCall, ToolResultItem, fetch_available_models,
    fetch_available_models_with_secrets,
};
pub use mcp::{
    McpBackend, McpServer, ToolRpcRequest, ToolRpcResponse, check_server_health, run_stdio_mcp,
};
pub use protocol::{
    ClientMessage, EditTarget, PreviewOverlay, SelectionState, ServerMessage, VariantProposalInput,
    VariantSnapshot,
};
pub use session::{
    CommitResult, CompileOutput, DEFAULT_DRAG_LOCK_TIMEOUT, DevSession, DocumentResponse,
    InitialWsState, ProposeVariantsResult, SessionError, SourceResponse, StateResponse,
    default_compiler_registry,
};
pub use storage::{
    CHAT_HISTORY_SCHEMA_VERSION, CachedModelList, ChatHistoryBackend, ChatHistoryStore,
    DEFAULT_MODEL_CACHE_TTL_MS, JsonFileStore, JsonLoadOutcome, KEYRING_SERVICE_NAME,
    KeyringSecretStore, MODEL_CACHE_SCHEMA_VERSION, MemorySecretStore, ModelCacheFile,
    ModelCacheStore, PersistedChatHistory, PersistedUndoHistory, SecretStore, StoragePaths,
    UNDO_HISTORY_SCHEMA_VERSION, UndoHistoryStore, canonical_project_path, current_unix_ms,
    default_secret_store, project_path_hash,
};
pub use ws::{build_router, build_router_with_ai, serve, serve_listener, serve_listener_with_ai};
