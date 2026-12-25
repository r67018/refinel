use clap::{Parser, Subcommand};
use refinel_core::{Severity, TargetId, resolve_app_from_path};
use refinel_server::{
    AiChatEngine, DevSession, McpBackend, McpServer, check_server_health,
    default_compiler_registry, run_stdio_mcp, serve, serve_listener, serve_listener_with_ai,
};
use std::net::{IpAddr, SocketAddr};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

const DEFAULT_DEV_SERVER_URL: &str = "http://127.0.0.1:4190";

#[derive(Debug, Parser)]
#[command(
    name = "refinel",
    version,
    about = "Direct-editable S-expression app dev server, MCP bridge, verifier, previewer, and multi-target compiler"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Start the live WebSocket + HTTP MCP development server for a .rfl file
    Dev {
        /// Path to the .rfl application file
        file: PathBuf,
        /// Host address to bind
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// TCP port to bind
        #[arg(long, default_value_t = 4190)]
        port: u16,
    },
    /// Open the cross-platform GPUI desktop Dev Studio
    #[command(visible_aliases = ["preview", "gui"])]
    Studio {
        /// Optional path to a .rfl file to open directly in-process while serving WS + MCP
        file: Option<PathBuf>,
        /// Connect directly to an existing Refinel dev server WebSocket URL
        #[arg(long)]
        ws_url: Option<String>,
        /// Host address for the embedded dev server or default WebSocket target
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// TCP port for the embedded dev server or default WebSocket target
        #[arg(long, default_value_t = 4190)]
        port: u16,
    },
    /// Run the MCP JSON-RPC 2.0 server over stdio
    Mcp {
        /// Load a .rfl file directly in-process instead of proxying to a running dev server
        #[arg(long)]
        file: Option<PathBuf>,
        /// URL of a running `refinel dev` server to proxy MCP tool calls to
        #[arg(long)]
        server: Option<String>,
        /// Optional WebSocket/HTTP port to expose when running with --file
        #[arg(long)]
        ws_port: Option<u16>,
    },
    /// Verify syntax, node IDs, tokens, capabilities, and static types of a .rfl file
    Verify {
        /// Path to the .rfl application file
        file: PathBuf,
        /// Optional compilation target (swiftui, compose)
        #[arg(short, long)]
        target: Option<String>,
        /// Output machine-readable JSON diagnostics
        #[arg(long)]
        json: bool,
    },
    /// Compile a .rfl file to zero-dependency native source files
    Compile {
        /// Path to the .rfl application file
        file: PathBuf,
        /// Target platform (swiftui, compose)
        #[arg(short, long, default_value = "swiftui")]
        target: String,
        /// Output directory for generated source files
        #[arg(short, long)]
        out: PathBuf,
    },
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .init();

    let cli = Cli::parse();
    let result = match cli.command {
        Command::Studio {
            file,
            ws_url,
            host,
            port,
        } => run_studio_command(file, ws_url, host, port),
        other => {
            let rt = match tokio::runtime::Runtime::new() {
                Ok(rt) => rt,
                Err(err) => {
                    eprintln!("error: failed to initialize async runtime: {err}");
                    return ExitCode::FAILURE;
                }
            };
            rt.block_on(run_async(other))
        }
    };

    match result {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run_studio_command(
    file: Option<PathBuf>,
    ws_url: Option<String>,
    host: String,
    port: u16,
) -> Result<ExitCode, String> {
    if let Some(url) = ws_url {
        refinel_studio::run_studio(refinel_studio::StudioLaunchMode::RemoteWs { ws_url: url })?;
        return Ok(ExitCode::SUCCESS);
    }

    if let Some(file_path) = file {
        let session = DevSession::load_file(&file_path)
            .map_err(|e| format!("failed to load '{}': {e}", file_path.display()))?;
        let ai_chat = Arc::new(AiChatEngine::with_persisted_config(Arc::clone(&session)));
        let server_session = Arc::clone(&session);
        let server_ai_chat = Arc::clone(&ai_chat);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<SocketAddr, String>>(1);
        let bg_host = host.clone();

        std::thread::Builder::new()
            .name("refinel-studio-server".to_string())
            .spawn(move || {
                let rt = match tokio::runtime::Runtime::new() {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = ready_tx.send(Err(format!("failed to start tokio runtime: {err}")));
                        return;
                    }
                };
                rt.block_on(async move {
                    let addr = match resolve_bind_addr(&bg_host, port).await {
                        Ok(addr) => addr,
                        Err(err) => {
                            let _ = ready_tx.send(Err(err));
                            return;
                        }
                    };
                    let listener = match TcpListener::bind(addr).await {
                        Ok(l) => l,
                        Err(err) => {
                            let _ = ready_tx.send(Err(format!("failed to bind {addr}: {err}")));
                            return;
                        }
                    };
                    let bound_addr = listener.local_addr().unwrap_or(addr);
                    let _ = ready_tx.send(Ok(bound_addr));
                    let _watcher = server_session.spawn_file_watcher();
                    let _tick_loop = server_session.spawn_tick_loop();
                    if let Err(err) =
                        serve_listener_with_ai(listener, server_session, server_ai_chat).await
                    {
                        tracing::error!("embedded studio server failed: {err}");
                    }
                });
            })
            .map_err(|e| format!("failed to spawn studio server thread: {e}"))?;

        let bound_addr = ready_rx
            .recv()
            .map_err(|_| "embedded studio server terminated before startup".to_string())??;
        let ws = format!("ws://{bound_addr}/ws");
        eprintln!(
            "refinel studio serving '{}' on http://{bound_addr}",
            file_path.display()
        );
        eprintln!("  ws:     {ws}");
        eprintln!("  mcp:    http://{bound_addr}/mcp");
        // GPUI MUST run on the OS main thread (macOS Cocoa / Metal requirement).
        refinel_studio::run_studio(refinel_studio::StudioLaunchMode::InProcess {
            session,
            ai_chat,
            ws_url: ws,
        })?;
        return Ok(ExitCode::SUCCESS);
    }

    let ws = format!("ws://{host}:{port}/ws");
    refinel_studio::run_studio(refinel_studio::StudioLaunchMode::RemoteWs { ws_url: ws })?;
    Ok(ExitCode::SUCCESS)
}

async fn run_async(command: Command) -> Result<ExitCode, String> {
    match command {
        Command::Studio { .. } => unreachable!("studio command runs synchronously on main thread"),
        Command::Dev { file, host, port } => {
            let session = DevSession::load_file(&file)
                .map_err(|e| format!("failed to load '{}': {e}", file.display()))?;
            let _watcher = session.spawn_file_watcher();
            let _tick_loop = session.spawn_tick_loop();
            let addr = resolve_bind_addr(&host, port).await?;
            eprintln!("refinel dev server listening on http://{addr}");
            eprintln!("  file:   {}", file.display());
            eprintln!("  ws:     ws://{addr}/ws");
            eprintln!("  mcp:    http://{addr}/mcp");
            eprintln!("  health: http://{addr}/health");
            serve(session, addr)
                .await
                .map_err(|e| format!("dev server failed: {e}"))?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Mcp {
            file,
            server,
            ws_port,
        } => {
            let backend = if let Some(server_url) = server {
                McpBackend::Remote {
                    base_url: server_url,
                }
            } else if let Some(path) = file {
                let session = DevSession::load_file(&path)
                    .map_err(|e| format!("failed to load '{}': {e}", path.display()))?;
                if let Some(port) = ws_port {
                    let addr = SocketAddr::from(([127, 0, 0, 1], port));
                    let listener = TcpListener::bind(addr)
                        .await
                        .map_err(|e| format!("failed to bind {addr}: {e}"))?;
                    let ws_session = Arc::clone(&session);
                    tokio::spawn(async move {
                        if let Err(err) = serve_listener(listener, ws_session).await {
                            tracing::error!("embedded ws server failed: {err}");
                        }
                    });
                }
                McpBackend::Local(session)
            } else if check_server_health(DEFAULT_DEV_SERVER_URL).await {
                McpBackend::Remote {
                    base_url: DEFAULT_DEV_SERVER_URL.to_string(),
                }
            } else {
                return Err(format!(
                    "no running refinel dev server found at {DEFAULT_DEV_SERVER_URL}; start 'refinel dev <file>' or pass '--file <file>' or '--server <url>'"
                ));
            };

            let mcp_server = McpServer::new(backend);
            run_stdio_mcp(mcp_server)
                .await
                .map_err(|e| format!("MCP stdio server failed: {e}"))?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Verify { file, target, json } => {
            let target_id = match target {
                Some(ref raw) => Some(TargetId::parse(raw).ok_or_else(|| {
                    format!(
                        "unsupported target '{raw}' (supported: swiftui, compose)"
                    )
                })?),
                None => None,
            };
            let source = std::fs::read_to_string(&file)
                .map_err(|e| format!("failed to read '{}': {e}", file.display()))?;
            let report = match resolve_app_from_path(&source, &file) {
                Ok(resolved) => resolved.verify(target_id),
                Err(report) => report,
            };
            if json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("failed to serialize verification report: {e}"))?;
                println!("{text}");
            } else {
                for diag in &report.diagnostics {
                    let level = match diag.severity {
                        Severity::Error => "error",
                        Severity::Warning => "warning",
                    };
                    let diagnostic_file = diag
                        .file
                        .as_deref()
                        .map(|path| file.parent().unwrap_or(Path::new("")).join(path))
                        .unwrap_or_else(|| file.clone());
                    eprintln!(
                        "{level}[{}] {}:{}:{}: {}",
                        diag.code,
                        diagnostic_file.display(),
                        diag.line,
                        diag.column,
                        diag.message
                    );
                }
                if report.valid {
                    match target_id {
                        Some(t) => println!("OK: {} is valid for target '{t}'", file.display()),
                        None => println!("OK: {} is valid", file.display()),
                    }
                }
            }
            Ok(if report.valid {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Command::Compile { file, target, out } => {
            let target_id = TargetId::parse(&target).ok_or_else(|| {
                format!(
                    "unsupported compile target '{target}' (supported: swiftui, compose)"
                )
            })?;
            let source = std::fs::read_to_string(&file)
                .map_err(|e| format!("failed to read '{}': {e}", file.display()))?;
            let resolved =
                resolve_app_from_path(&source, &file).map_err(|report| {
                    report
                        .diagnostics
                        .iter()
                        .map(|diag| {
                            let diagnostic_file = diag
                                .file
                                .as_deref()
                                .map(|path| file.parent().unwrap_or(Path::new("")).join(path))
                                .unwrap_or_else(|| file.clone());
                            format!(
                                "[{}] {}:{}:{}: {}",
                                diag.code,
                                diagnostic_file.display(),
                                diag.line,
                                diag.column,
                                diag.message
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("; ")
                })?;
            let report = resolved.verify(Some(target_id));
            if !report.valid {
                for diag in &report.diagnostics {
                    let level = match diag.severity {
                        Severity::Error => "error",
                        Severity::Warning => "warning",
                    };
                    let diagnostic_file = diag
                        .file
                        .as_deref()
                        .map(|path| file.parent().unwrap_or(Path::new("")).join(path))
                        .unwrap_or_else(|| file.clone());
                    eprintln!(
                        "{level}[{}] {}:{}:{}: {}",
                        diag.code,
                        diagnostic_file.display(),
                        diag.line,
                        diag.column,
                        diag.message
                    );
                }
                return Ok(ExitCode::FAILURE);
            }

            let registry = default_compiler_registry();
            let bundle = registry
                .compile_by_name(&target, &resolved.app)
                .map_err(|e| format!("compile error: {e}"))?;

            std::fs::create_dir_all(&out)
                .map_err(|e| format!("failed to create '{}': {e}", out.display()))?;

            for (rel_name, contents) in &bundle.files {
                let rel_path = Path::new(rel_name);
                if rel_path.is_absolute()
                    || rel_path
                        .components()
                        .any(|c| matches!(c, Component::ParentDir))
                {
                    return Err(format!("unsafe compiled file path '{rel_name}'"));
                }
                let full_path = out.join(rel_path);
                if let Some(parent) = full_path.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
                }
                std::fs::write(&full_path, contents)
                    .map_err(|e| format!("failed to write '{}': {e}", full_path.display()))?;
                println!("wrote {}", full_path.display());
            }

            let root = file
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let mut asset_rel_paths = std::collections::BTreeSet::new();
            for asset in &resolved.app.assets {
                if !asset.path.starts_with("http://") && !asset.path.starts_with("https://") {
                    asset_rel_paths.insert(asset.path.clone());
                }
            }
            fn collect_direct_image_srcs(
                node: &refinel_core::ast::ViewNode,
                out: &mut std::collections::BTreeSet<String>,
            ) {
                if node.kind == refinel_core::ast::ViewKind::Image
                    && let Some(prop) = node.prop("src")
                    && let refinel_core::ast::PropValue::Literal(
                        refinel_core::ast::LiteralValue::Str(s),
                    ) = &prop.value
                    && !s.starts_with("http://")
                    && !s.starts_with("https://")
                    && !s.starts_with('/')
                {
                    out.insert(s.clone());
                }
                for child in &node.children {
                    collect_direct_image_srcs(child, out);
                }
            }
            for screen in &resolved.app.screens {
                collect_direct_image_srcs(&screen.view, &mut asset_rel_paths);
            }
            for rel in asset_rel_paths {
                let rel_path = Path::new(&rel);
                if rel_path.is_absolute()
                    || rel_path
                        .components()
                        .any(|c| matches!(c, Component::ParentDir))
                {
                    continue;
                }
                let src = root.join(rel_path);
                if src.is_file() {
                    let dst = out.join(rel_path);
                    if let Some(parent) = dst.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| {
                            format!("failed to create '{}': {e}", parent.display())
                        })?;
                    }
                    std::fs::copy(&src, &dst)
                        .map_err(|e| format!("failed to copy asset '{}': {e}", src.display()))?;
                    println!("copied {}", dst.display());
                }
            }

            if !bundle.permissions.is_empty() {
                println!("permissions: {}", bundle.permissions.join(", "));
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

async fn resolve_bind_addr(host: &str, port: u16) -> Result<SocketAddr, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, port));
    }
    let mut addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("failed to resolve host '{host}': {e}"))?;
    addrs
        .next()
        .ok_or_else(|| format!("host '{host}' resolved to no addresses"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_studio_subcommand_and_aliases() {
        let cli = Cli::try_parse_from(["refinel", "studio"]).expect("default studio");
        match cli.command {
            Command::Studio {
                file,
                ws_url,
                host,
                port,
            } => {
                assert!(file.is_none());
                assert!(ws_url.is_none());
                assert_eq!(host, "127.0.0.1");
                assert_eq!(port, 4190);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        for alias in ["preview", "gui"] {
            let cli_alias = Cli::try_parse_from([
                "refinel",
                alias,
                "examples/counter.rfl",
                "--host",
                "127.0.0.1",
                "--port",
                "4195",
            ])
            .expect("alias");
            match cli_alias.command {
                Command::Studio {
                    file,
                    ws_url,
                    host,
                    port,
                } => {
                    assert_eq!(file, Some(PathBuf::from("examples/counter.rfl")));
                    assert!(ws_url.is_none());
                    assert_eq!(host, "127.0.0.1");
                    assert_eq!(port, 4195);
                }
                other => panic!("unexpected command: {other:?}"),
            }
        }

        let cli_ws = Cli::try_parse_from([
            "refinel",
            "studio",
            "--ws-url",
            "ws://127.0.0.1:4190/ws",
        ])
        .expect("ws-url flag");
        match cli_ws.command {
            Command::Studio { ws_url, .. } => {
                assert_eq!(ws_url.as_deref(), Some("ws://127.0.0.1:4190/ws"));
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }
}
