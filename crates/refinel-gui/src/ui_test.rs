use crate::client::{GuiClientState, InspectorPresentation, WsTransport};
use crate::inspector::InspectorUiState;
use crate::motion::MotionStore;
use crate::theme::ColorSchemePreference;
use eframe::egui::{self, ViewportCommand, vec2};
use refinel_core::{PropProvenance, RuntimeValue};
use refinel_server::protocol::ClientMessage;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
enum TestStep {
    WaitConnected {
        timeout_ms: u64,
    },
    ResizeWindow {
        width: f32,
        height: f32,
    },
    SetState {
        name: String,
        value: RuntimeValue,
    },
    InvokeAction {
        name: String,
        times: usize,
    },
    SetEditMode {
        enabled: bool,
    },
    SetTheme {
        pref: ColorSchemePreference,
    },
    SetPresentation {
        presentation: InspectorPresentation,
    },
    SelectNode {
        node_id: Option<String>,
    },
    ExpandColorPicker {
        prop: String,
    },
    ScrollInspector {
        offset_y: f32,
    },
    WaitSettled {
        min_frames: u32,
        extra_ms: u64,
    },
    WaitVariants {
        active: bool,
        timeout_ms: u64,
    },
    CaptureSck {
        capture_bin: String,
        out_path: String,
    },
    SignalAndWait {
        ready_file: PathBuf,
        continue_file: PathBuf,
        timeout_ms: u64,
    },
    Exit,
}

enum ActiveStepState {
    Idle,
    Waiting {
        started: Instant,
        frames: u32,
    },
    Capturing {
        rx: mpsc::Receiver<Result<String, String>>,
    },
}

/// Opt-in live UI test driver activated ONLY when `REFINEL_UI_TEST_SCRIPT=<json_path>` is set.
/// Drives real frame-by-frame GUI states, waits for springs to settle, and captures real
/// 2x Retina macOS window screenshots via ScreenCaptureKit.
pub struct UiTestDriver {
    steps: Vec<TestStep>,
    index: usize,
    state: ActiveStepState,
}

impl UiTestDriver {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var("REFINEL_UI_TEST_SCRIPT").ok()?;
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return None;
        }
        let raw = match std::fs::read_to_string(trimmed) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("[ui-test] failed to read script '{trimmed}': {err}");
                return None;
            }
        };
        match parse_script(&raw) {
            Ok(steps) => Some(Self {
                steps,
                index: 0,
                state: ActiveStepState::Idle,
            }),
            Err(err) => {
                eprintln!("[ui-test] invalid script '{trimmed}': {err}");
                None
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.index < self.steps.len()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        ctx: &egui::Context,
        client: &mut GuiClientState,
        transport: &WsTransport,
        inspector_ui: &mut InspectorUiState,
        motion: &mut MotionStore,
        reset_popover: &mut bool,
    ) {
        if self.index >= self.steps.len() {
            return;
        }

        // Keep rendering frames continuously while automated UI test steps run.
        ctx.request_repaint_after(Duration::from_millis(16));

        let step = self.steps[self.index].clone();
        match step {
            TestStep::WaitConnected { timeout_ms } => match &mut self.state {
                ActiveStepState::Idle => {
                    if client.snapshot.is_some() {
                        self.advance();
                    } else {
                        self.state = ActiveStepState::Waiting {
                            started: Instant::now(),
                            frames: 0,
                        };
                    }
                }
                ActiveStepState::Waiting { started, .. } => {
                    if client.snapshot.is_some() {
                        self.advance();
                    } else if started.elapsed() >= Duration::from_millis(timeout_ms) {
                        eprintln!("[ui-test] timed out waiting for server snapshot");
                        self.advance();
                    }
                }
                ActiveStepState::Capturing { .. } => {}
            },
            TestStep::ResizeWindow { width, height } => {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(width, height)));
                self.advance();
            }
            TestStep::SetState { name, value } => {
                transport.send(ClientMessage::SetState { name, value });
                self.advance();
            }
            TestStep::InvokeAction { name, times } => {
                for _ in 0..times {
                    transport.send(ClientMessage::InvokeAction {
                        action: name.clone(),
                        args: Vec::new(),
                    });
                }
                self.advance();
            }
            TestStep::SetEditMode { enabled } => {
                client.is_pinned_edit_mode = enabled;
                self.advance();
            }
            TestStep::SetTheme { pref } => {
                client.color_scheme_pref = pref;
                self.advance();
            }
            TestStep::SetPresentation { presentation } => {
                if client.presentation != presentation {
                    client.presentation = presentation;
                    *reset_popover = true;
                    inspector_ui.on_presentation_changed();
                    motion.reset("popover_open");
                    motion.reset("popover_x");
                    motion.reset("popover_y");
                }
                self.advance();
            }
            TestStep::SelectNode { node_id } => {
                let msg = client.select_node(node_id, None, None);
                transport.send(msg);
                inspector_ui.on_selection_changed();
                self.advance();
            }
            TestStep::ExpandColorPicker { prop } => {
                if let Some(node) = client.selected_node()
                    && let Some(resolved_prop) = node.props.iter().find(|p| p.name == prop)
                {
                    let picker_key = match &resolved_prop.provenance {
                        PropProvenance::Token { token_name, .. } => {
                            format!("tok_color:{}:{}:{}", node.id, resolved_prop.name, token_name)
                        }
                        _ => format!("lit_color:{}:{}", node.id, resolved_prop.name),
                    };
                    inspector_ui.expand_color_picker(picker_key);
                }
                self.advance();
            }
            TestStep::ScrollInspector { offset_y } => {
                inspector_ui.set_scroll_offset(offset_y);
                self.advance();
            }
            TestStep::WaitSettled {
                min_frames,
                extra_ms,
            } => match &mut self.state {
                ActiveStepState::Idle => {
                    self.state = ActiveStepState::Waiting {
                        started: Instant::now(),
                        frames: 1,
                    };
                }
                ActiveStepState::Waiting { started, frames } => {
                    *frames += 1;
                    let settled = !motion.should_repaint()
                        && *frames >= min_frames
                        && started.elapsed() >= Duration::from_millis(extra_ms);
                    let timed_out = started.elapsed() >= Duration::from_millis(extra_ms + 3000);
                    if settled || timed_out {
                        self.advance();
                    }
                }
                ActiveStepState::Capturing { .. } => {}
            },
            TestStep::WaitVariants { active, timeout_ms } => match &mut self.state {
                ActiveStepState::Idle => {
                    if client.is_comparing_variants() == active {
                        self.advance();
                    } else {
                        self.state = ActiveStepState::Waiting {
                            started: Instant::now(),
                            frames: 0,
                        };
                    }
                }
                ActiveStepState::Waiting { started, .. } => {
                    if client.is_comparing_variants() == active {
                        self.advance();
                    } else if started.elapsed() >= Duration::from_millis(timeout_ms) {
                        eprintln!("[ui-test] timed out waiting for variants active={active}");
                        self.advance();
                    }
                }
                ActiveStepState::Capturing { .. } => {}
            },
            TestStep::CaptureSck {
                capture_bin,
                out_path,
            } => match &self.state {
                ActiveStepState::Idle => {
                    let pid = std::process::id().to_string();
                    let (tx, rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        let res = if capture_bin.ends_with(".swift") {
                            Command::new("swift")
                                .arg(&capture_bin)
                                .arg("--pid")
                                .arg(&pid)
                                .arg("--out")
                                .arg(&out_path)
                                .output()
                        } else {
                            Command::new(&capture_bin)
                                .arg("--pid")
                                .arg(&pid)
                                .arg("--out")
                                .arg(&out_path)
                                .output()
                        };
                        match res {
                            Ok(output) if output.status.success() => {
                                let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                                let _ = tx.send(Ok(stdout));
                            }
                            Ok(output) => {
                                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                                let _ = tx.send(Err(format!("capture failed: {stderr}")));
                            }
                            Err(err) => {
                                let _ = tx.send(Err(format!("spawn failed: {err}")));
                            }
                        }
                    });
                    self.state = ActiveStepState::Capturing { rx };
                }
                ActiveStepState::Capturing { rx } => {
                    if let Ok(result) = rx.try_recv() {
                        match result {
                            Ok(info) => eprintln!("[ui-test] {info}"),
                            Err(err) => eprintln!("[ui-test] {err}"),
                        }
                        self.advance();
                    }
                }
                ActiveStepState::Waiting { .. } => {}
            },
            TestStep::SignalAndWait {
                ready_file,
                continue_file,
                timeout_ms,
            } => match &mut self.state {
                ActiveStepState::Idle => {
                    let _ = std::fs::write(&ready_file, "ready\n");
                    self.state = ActiveStepState::Waiting {
                        started: Instant::now(),
                        frames: 0,
                    };
                }
                ActiveStepState::Waiting { started, .. } => {
                    if continue_file.exists() {
                        let _ = std::fs::remove_file(&continue_file);
                        self.advance();
                    } else if started.elapsed() >= Duration::from_millis(timeout_ms) {
                        eprintln!(
                            "[ui-test] timed out waiting for continue file '{}'",
                            continue_file.display()
                        );
                        self.advance();
                    }
                }
                ActiveStepState::Capturing { .. } => {}
            },
            TestStep::Exit => {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                self.advance();
            }
        }
    }

    fn advance(&mut self) {
        self.index += 1;
        self.state = ActiveStepState::Idle;
    }
}

fn parse_script(raw: &str) -> Result<Vec<TestStep>, String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let arr = val
        .as_array()
        .ok_or_else(|| "script root must be a JSON array".to_string())?;
    let mut steps = Vec::with_capacity(arr.len());
    for item in arr {
        let action = item
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| "step missing 'action'".to_string())?;
        let step = match action {
            "wait_connected" => TestStep::WaitConnected {
                timeout_ms: item.get("timeout_ms").and_then(Value::as_u64).unwrap_or(8000),
            },
            "resize_window" => TestStep::ResizeWindow {
                width: item.get("width").and_then(Value::as_f64).unwrap_or(920.0) as f32,
                height: item.get("height").and_then(Value::as_f64).unwrap_or(620.0) as f32,
            },
            "set_state" => {
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "set_state missing 'name'".to_string())?
                    .to_string();
                let v = item
                    .get("value")
                    .ok_or_else(|| "set_state missing 'value'".to_string())?;
                let value = if let Some(s) = v.as_str() {
                    RuntimeValue::Str(s.to_string())
                } else if let Some(b) = v.as_bool() {
                    RuntimeValue::Bool(b)
                } else if let Some(n) = v.as_i64() {
                    RuntimeValue::Int(n)
                } else if let Some(f) = v.as_f64() {
                    RuntimeValue::Float(f)
                } else {
                    RuntimeValue::Str(v.to_string())
                };
                TestStep::SetState { name, value }
            }
            "invoke_action" => TestStep::InvokeAction {
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "invoke_action missing 'name'".to_string())?
                    .to_string(),
                times: item.get("times").and_then(Value::as_u64).unwrap_or(1) as usize,
            },
            "set_edit_mode" => TestStep::SetEditMode {
                enabled: item.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            },
            "set_theme" => {
                let mode = item.get("mode").and_then(Value::as_str).unwrap_or("dark");
                let pref = match mode {
                    "light" => ColorSchemePreference::Light,
                    "dark" => ColorSchemePreference::Dark,
                    _ => ColorSchemePreference::System,
                };
                TestStep::SetTheme { pref }
            }
            "set_presentation" => {
                let mode = item
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("popover");
                let presentation = match mode {
                    "side_panel" | "sidepanel" => InspectorPresentation::SidePanel,
                    _ => InspectorPresentation::Popover,
                };
                TestStep::SetPresentation { presentation }
            }
            "select_node" => TestStep::SelectNode {
                node_id: item.get("node_id").and_then(Value::as_str).map(ToOwned::to_owned),
            },
            "expand_color_picker" => TestStep::ExpandColorPicker {
                prop: item
                    .get("prop")
                    .and_then(Value::as_str)
                    .unwrap_or("color")
                    .to_string(),
            },
            "scroll_inspector" => TestStep::ScrollInspector {
                offset_y: item.get("offset_y").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            },
            "wait_settled" => TestStep::WaitSettled {
                min_frames: item.get("min_frames").and_then(Value::as_u64).unwrap_or(20) as u32,
                extra_ms: item.get("extra_ms").and_then(Value::as_u64).unwrap_or(220),
            },
            "wait_variants" => TestStep::WaitVariants {
                active: item.get("active").and_then(Value::as_bool).unwrap_or(true),
                timeout_ms: item.get("timeout_ms").and_then(Value::as_u64).unwrap_or(8000),
            },
            "capture_sck" => TestStep::CaptureSck {
                capture_bin: item
                    .get("capture_bin")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "capture_sck missing 'capture_bin'".to_string())?
                    .to_string(),
                out_path: item
                    .get("out")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "capture_sck missing 'out'".to_string())?
                    .to_string(),
            },
            "signal_and_wait" => TestStep::SignalAndWait {
                ready_file: PathBuf::from(
                    item.get("ready_file")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "signal_and_wait missing 'ready_file'".to_string())?,
                ),
                continue_file: PathBuf::from(
                    item.get("continue_file")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "signal_and_wait missing 'continue_file'".to_string())?,
                ),
                timeout_ms: item.get("timeout_ms").and_then(Value::as_u64).unwrap_or(15000),
            },
            "exit" => TestStep::Exit,
            other => return Err(format!("unknown action '{other}'")),
        };
        steps.push(step);
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_live_ui_test_script() {
        let json = r#"[
            {"action": "wait_connected", "timeout_ms": 5000},
            {"action": "resize_window", "width": 920, "height": 620},
            {"action": "set_theme", "mode": "dark"},
            {"action": "set_edit_mode", "enabled": true},
            {"action": "select_node", "node_id": "memo_input"},
            {"action": "expand_color_picker", "prop": "color"},
            {"action": "scroll_inspector", "offset_y": 240},
            {"action": "wait_settled", "min_frames": 20, "extra_ms": 200},
            {"action": "set_presentation", "mode": "side_panel"},
            {"action": "exit"}
        ]"#;
        let steps = parse_script(json).expect("valid script");
        assert_eq!(steps.len(), 10);
    }
}
