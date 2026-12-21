mod modes;
mod tasks;
mod ts_dsl;

use crate::modes::{
    BenchMode, DecodeFailure, FailureStage, PayloadMetrics, decode_mode_payload,
    encode_app_for_mode,
};
use crate::tasks::{ALL_TASKS, BenchTask, build_task_prompt, find_task, run_task_assertions};
use clap::{Parser, Subcommand};
use refinel_core::ast::parse_app;
use refinel_core::{CompilerRegistry, Runtime, Severity, TargetId, verify_source};
use refinel_target_compose::ComposeCompiler;
use refinel_target_gtk4::Gtk4Compiler;
use refinel_target_swiftui::SwiftUiCompiler;
use refinel_target_web::WebCompiler;
use refinel_target_winui3::WinUi3Compiler;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "refinel-bench",
    about = "Benchmark suite evaluating JSON-Only vs Hybrid (UI=JSON, Logic=DSL) vs DSL-Only vs TS-DSL representations"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// List benchmark tasks and golden reference line/character counts across all 4 modes
    Baseline,
    /// Generate the evaluation prompt for a task and representation mode
    Prompt {
        #[arg(long)]
        task: String,
        #[arg(long, value_enum)]
        mode: BenchMode,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Export all 24 prompts (6 tasks x 4 modes) into a directory
    ExportPrompts {
        #[arg(long)]
        out_dir: PathBuf,
    },
    /// Grade a model response file for a task and representation mode
    Grade {
        #[arg(long)]
        task: String,
        #[arg(long, value_enum)]
        mode: BenchMode,
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Aggregate completed run records and subagent transcripts into JSON and Markdown reports
    Summarize {
        #[arg(long)]
        runs_dir: PathBuf,
        #[arg(long)]
        json_out: Option<PathBuf>,
        #[arg(long)]
        md_out: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GradeReport {
    pub task_id: String,
    pub mode: BenchMode,
    pub passed: bool,
    pub decode_ok: bool,
    pub static_verified: bool,
    pub aot_compiled_all_targets: bool,
    pub runtime_checks_passed: usize,
    pub failure_stage: Option<FailureStage>,
    pub error_message: Option<String>,
    pub repair_prompt: Option<String>,
    pub payload_metrics: Option<PayloadMetrics>,
    pub compiled_rfl_lines: Option<usize>,
}

fn compiler_registry() -> CompilerRegistry {
    let mut registry = CompilerRegistry::new();
    registry.register(SwiftUiCompiler);
    registry.register(WebCompiler);
    registry.register(ComposeCompiler);
    registry.register(WinUi3Compiler);
    registry.register(Gtk4Compiler);
    registry
}

pub async fn grade_candidate(task: &BenchTask, mode: BenchMode, raw_response: &str) -> GradeReport {
    let (rfl_source, payload_metrics) = match decode_mode_payload(raw_response, mode) {
        Ok(pair) => pair,
        Err(DecodeFailure { stage, message }) => {
            let repair = build_repair_prompt(mode, stage, &message);
            return GradeReport {
                task_id: task.id.to_string(),
                mode,
                passed: false,
                decode_ok: false,
                static_verified: false,
                aot_compiled_all_targets: false,
                runtime_checks_passed: 0,
                failure_stage: Some(stage),
                error_message: Some(message),
                repair_prompt: Some(repair),
                payload_metrics: None,
                compiled_rfl_lines: None,
            };
        }
    };

    let compiled_rfl_lines = Some(rfl_source.lines().count());

    let verify_report = verify_source(&rfl_source);
    let errors: Vec<String> = verify_report
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| format!("[{}] line {}: {}", d.code, d.line, d.message))
        .collect();

    if !errors.is_empty() {
        let message = errors.join("\n");
        let repair = build_repair_prompt(mode, FailureStage::StaticVerification, &message);
        return GradeReport {
            task_id: task.id.to_string(),
            mode,
            passed: false,
            decode_ok: true,
            static_verified: false,
            aot_compiled_all_targets: false,
            runtime_checks_passed: 0,
            failure_stage: Some(FailureStage::StaticVerification),
            error_message: Some(message),
            repair_prompt: Some(repair),
            payload_metrics: Some(payload_metrics),
            compiled_rfl_lines,
        };
    }

    let app = match parse_app(&rfl_source) {
        Ok(app) => app,
        Err(e) => {
            let message = format!("AST parse error: {e}");
            let repair = build_repair_prompt(mode, FailureStage::SchemaOrDslSyntax, &message);
            return GradeReport {
                task_id: task.id.to_string(),
                mode,
                passed: false,
                decode_ok: false,
                static_verified: false,
                aot_compiled_all_targets: false,
                runtime_checks_passed: 0,
                failure_stage: Some(FailureStage::SchemaOrDslSyntax),
                error_message: Some(message),
                repair_prompt: Some(repair),
                payload_metrics: Some(payload_metrics),
                compiled_rfl_lines,
            };
        }
    };

    let registry = compiler_registry();
    let targets = [
        TargetId::SwiftUi,
        TargetId::Web,
        TargetId::Compose,
        TargetId::WinUi3,
        TargetId::Gtk4,
    ];
    for target in targets {
        if let Err(err) = registry.compile(target, &app) {
            let message = format!("AOT compile error on target '{}': {err}", target.as_str());
            let repair = build_repair_prompt(mode, FailureStage::AotCompilation, &message);
            return GradeReport {
                task_id: task.id.to_string(),
                mode,
                passed: false,
                decode_ok: true,
                static_verified: true,
                aot_compiled_all_targets: false,
                runtime_checks_passed: 0,
                failure_stage: Some(FailureStage::AotCompilation),
                error_message: Some(message),
                repair_prompt: Some(repair),
                payload_metrics: Some(payload_metrics),
                compiled_rfl_lines,
            };
        }
    }

    let mut runtime = match Runtime::new(app) {
        Ok(rt) => rt,
        Err(err) => {
            let message = format!("Runtime initialization failed: {err}");
            let repair = build_repair_prompt(mode, FailureStage::RuntimeExecution, &message);
            return GradeReport {
                task_id: task.id.to_string(),
                mode,
                passed: false,
                decode_ok: true,
                static_verified: true,
                aot_compiled_all_targets: true,
                runtime_checks_passed: 0,
                failure_stage: Some(FailureStage::RuntimeExecution),
                error_message: Some(message),
                repair_prompt: Some(repair),
                payload_metrics: Some(payload_metrics),
                compiled_rfl_lines,
            };
        }
    };

    match run_task_assertions(task, &mut runtime).await {
        Ok(passed_count) => GradeReport {
            task_id: task.id.to_string(),
            mode,
            passed: true,
            decode_ok: true,
            static_verified: true,
            aot_compiled_all_targets: true,
            runtime_checks_passed: passed_count,
            failure_stage: None,
            error_message: None,
            repair_prompt: None,
            payload_metrics: Some(payload_metrics),
            compiled_rfl_lines,
        },
        Err(err) => {
            let message = format!("Runtime behavior test failed: {err}");
            let repair = build_repair_prompt(mode, FailureStage::RuntimeExecution, &message);
            GradeReport {
                task_id: task.id.to_string(),
                mode,
                passed: false,
                decode_ok: true,
                static_verified: true,
                aot_compiled_all_targets: true,
                runtime_checks_passed: 0,
                failure_stage: Some(FailureStage::RuntimeExecution),
                error_message: Some(message),
                repair_prompt: Some(repair),
                payload_metrics: Some(payload_metrics),
                compiled_rfl_lines,
            }
        }
    }
}

fn build_repair_prompt(mode: BenchMode, stage: FailureStage, error: &str) -> String {
    let fmt_name = match mode {
        BenchMode::JsonOnly => "JSON-Only DocumentSpec object",
        BenchMode::Hybrid => "Hybrid JSON object (JSON UI/declarations + DSL strings for logic)",
        BenchMode::DslOnly => "`.rfl` S-expression `(app ...)`",
        BenchMode::TsDsl => "TS-DSL `app ... { ... }` definition",
    };
    format!(
        "Verification failed at stage `{stage:?}` with the following error(s):\n\n\
         {error}\n\n\
         Fix all reported issues while preserving all task requirements. Output ONLY the complete corrected {fmt_name} with no extra commentary."
    )
}

// ---------------------------------------------------------------------------
// Transcript & Run Aggregation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunManifest {
    pub model_label: String,
    pub task_id: String,
    pub mode: BenchMode,
    #[serde(default)]
    pub transcript_path: String,
    #[serde(default)]
    pub stats: Option<TranscriptStats>,
    pub attempts: Vec<GradeReport>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TranscriptStats {
    pub model_id: String,
    pub planner_steps: usize,
    pub total_input_tokens: u64,
    pub total_cache_read_tokens: u64,
    pub total_output_tokens: u64,
    pub first_turn_output_tokens: u64,
    pub first_turn_latency_sec: f64,
    pub pure_generation_sec: f64,
    pub total_wall_sec: f64,
    pub unauthorized_tool_calls: Vec<String>,
}

fn parse_iso_utc_epoch_sec(ts: &str) -> Option<f64> {
    // Handles ISO-8601 UTC strings like "2026-12-21T08:32:55Z" or fractional seconds
    let trimmed = ts.trim().strip_suffix('Z')?;
    let (date_part, time_part) = trimmed.split_once('T')?;
    let mut d = date_part.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    let mut t = time_part.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let min: i64 = t.next()?.parse().ok()?;
    let sec: f64 = t.next()?.parse().ok()?;
    // Relative day calculation within benchmark session
    let days_approx = year * 365 + month * 31 + day;
    Some(((days_approx * 86400 + hour * 3600 + min * 60) as f64) + sec)
}

fn analyze_transcript(path: &Path) -> Result<TranscriptStats, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read transcript '{}': {e}", path.display()))?;
    let mut stats = TranscriptStats::default();
    let mut first_system_ts: Option<f64> = None;
    let mut current_turn_start_ts: Option<f64> = None;
    let mut first_reply_ts: Option<f64> = None;
    let mut last_ts: Option<f64> = None;
    let mut recorded_first_output = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let step_type = val.get("type").and_then(Value::as_str).unwrap_or("");
        if let Some(ts_str) = val.get("created_at").and_then(Value::as_str)
            && let Some(epoch) = parse_iso_utc_epoch_sec(ts_str)
        {
            if first_system_ts.is_none() {
                first_system_ts = Some(epoch);
            }
            last_ts = Some(epoch);
            if step_type == "SYSTEM_MESSAGE" || step_type == "USER_INPUT" {
                current_turn_start_ts = Some(epoch);
            } else if step_type == "GENERIC" {
                if first_reply_ts.is_none() {
                    first_reply_ts = Some(epoch);
                }
                if let Some(turn_start) = current_turn_start_ts.take() {
                    stats.pure_generation_sec += (epoch - turn_start).max(0.0);
                }
            }
        }

        if val.get("type").and_then(Value::as_str) == Some("PLANNER_RESPONSE") {
            stats.planner_steps += 1;
            if stats.model_id.is_empty()
                && let Some(m) = val.get("model").and_then(Value::as_str)
            {
                stats.model_id = m.to_string();
            }
            let in_tok = val.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            let cache_tok = val
                .get("cache_read_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let out_tok = val
                .get("output_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            stats.total_input_tokens += in_tok;
            stats.total_cache_read_tokens += cache_tok;
            stats.total_output_tokens += out_tok;
            if !recorded_first_output {
                stats.first_turn_output_tokens = out_tok;
                recorded_first_output = true;
            }
            if let Some(calls) = val.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    if let Some(name) = call.get("name").and_then(Value::as_str)
                        && name != "send_message"
                    {
                        stats.unauthorized_tool_calls.push(name.to_string());
                    }
                }
            }
        }
    }

    if let (Some(start), Some(end)) = (first_system_ts, last_ts) {
        stats.total_wall_sec = (end - start).max(0.0);
    }
    if let (Some(start), Some(first_end)) = (first_system_ts, first_reply_ts.or(last_ts)) {
        stats.first_turn_latency_sec = (first_end - start).max(0.0);
    }
    if stats.pure_generation_sec == 0.0 {
        stats.pure_generation_sec = stats.total_wall_sec;
    }
    Ok(stats)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrichedRunRecord {
    pub model_label: String,
    pub task_id: String,
    pub task_title: String,
    pub mode: BenchMode,
    pub first_pass_static_ok: bool,
    pub first_pass_full_ok: bool,
    pub final_pass_ok: bool,
    pub attempts_used: usize,
    pub first_failure_stage: Option<FailureStage>,
    pub final_failure_stage: Option<FailureStage>,
    pub canonical_lines: Option<usize>,
    pub canonical_chars: Option<usize>,
    pub raw_lines: Option<usize>,
    pub raw_chars: Option<usize>,
    pub transcript: TranscriptStats,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CellAggregate {
    pub model_label: String,
    pub mode: String,
    pub mode_label_ja: String,
    pub tasks_total: usize,
    pub first_pass_static_ok: usize,
    pub first_pass_full_ok: usize,
    pub final_pass_ok: usize,
    pub avg_attempts: f64,
    pub median_attempts: f64,
    pub avg_canonical_lines: f64,
    pub median_canonical_lines: f64,
    pub avg_canonical_chars: f64,
    pub median_canonical_chars: f64,
    pub avg_raw_lines: f64,
    pub median_raw_lines: f64,
    pub avg_raw_chars: f64,
    pub median_raw_chars: f64,
    pub avg_first_turn_output_tokens: f64,
    pub median_first_turn_output_tokens: f64,
    pub avg_total_output_tokens: f64,
    pub median_total_output_tokens: f64,
    pub avg_total_input_tokens: f64,
    pub median_total_input_tokens: f64,
    pub avg_first_turn_latency_sec: f64,
    pub median_first_turn_latency_sec: f64,
    pub avg_total_wall_sec: f64,
    pub median_total_wall_sec: f64,
    pub first_turn_failures_by_stage: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModeAggregate {
    pub mode: String,
    pub mode_label_ja: String,
    pub tasks_total: usize,
    pub first_pass_static_ok: usize,
    pub first_pass_full_ok: usize,
    pub final_pass_ok: usize,
    pub avg_attempts: f64,
    pub median_attempts: f64,
    pub avg_canonical_lines: f64,
    pub median_canonical_lines: f64,
    pub avg_canonical_chars: f64,
    pub median_canonical_chars: f64,
    pub avg_raw_lines: f64,
    pub median_raw_lines: f64,
    pub avg_raw_chars: f64,
    pub median_raw_chars: f64,
    pub avg_first_turn_output_tokens: f64,
    pub median_first_turn_output_tokens: f64,
    pub avg_total_output_tokens: f64,
    pub median_total_output_tokens: f64,
    pub avg_total_input_tokens: f64,
    pub median_total_input_tokens: f64,
    pub avg_first_turn_latency_sec: f64,
    pub median_first_turn_latency_sec: f64,
    pub avg_total_wall_sec: f64,
    pub median_total_wall_sec: f64,
    pub first_turn_failures_by_stage: BTreeMap<String, usize>,
}

fn mean_f64(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / (values.len() as f64)
    }
}

fn median_f64(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

fn model_sort_key(label: &str) -> (usize, &str) {
    let rank = match label {
        "Gemini Helium Low" => 0,
        "Gemini Helium High" => 1,
        "DeepSeek V4.1 Flash 1214 Low" => 2,
        "DeepSeek V4.1 Flash 1214 High" => 3,
        _ => 100,
    };
    (rank, label)
}

fn mode_sort_rank(mode: BenchMode) -> usize {
    match mode {
        BenchMode::JsonOnly => 0,
        BenchMode::Hybrid => 1,
        BenchMode::DslOnly => 2,
        BenchMode::TsDsl => 3,
    }
}

fn format_pair_tokens(avg: f64, median: f64) -> String {
    if avg == 0.0 && median == 0.0 {
        "-".to_string()
    } else {
        format!("{avg:.0} / {median:.0}")
    }
}

struct GroupStats {
    first_static: usize,
    first_full: usize,
    final_ok: usize,
    attempts: (f64, f64),
    canon_lines: (f64, f64),
    canon_chars: (f64, f64),
    raw_lines: (f64, f64),
    raw_chars: (f64, f64),
    first_out_toks: (f64, f64),
    total_out_toks: (f64, f64),
    total_in_toks: (f64, f64),
    first_lat: (f64, f64),
    total_wall: (f64, f64),
    stage_counts: BTreeMap<String, usize>,
}

fn compute_group_stats(group: &[&EnrichedRunRecord]) -> GroupStats {
    let first_static = group.iter().filter(|r| r.first_pass_static_ok).count();
    let first_full = group.iter().filter(|r| r.first_pass_full_ok).count();
    let final_ok = group.iter().filter(|r| r.final_pass_ok).count();

    let attempts: Vec<f64> = group.iter().map(|r| r.attempts_used as f64).collect();
    let canon_lines: Vec<f64> = group
        .iter()
        .filter_map(|r| r.canonical_lines.map(|v| v as f64))
        .collect();
    let canon_chars: Vec<f64> = group
        .iter()
        .filter_map(|r| r.canonical_chars.map(|v| v as f64))
        .collect();
    let raw_lines: Vec<f64> = group
        .iter()
        .filter_map(|r| r.raw_lines.map(|v| v as f64))
        .collect();
    let raw_chars: Vec<f64> = group
        .iter()
        .filter_map(|r| r.raw_chars.map(|v| v as f64))
        .collect();
    let first_out_toks: Vec<f64> = group
        .iter()
        .map(|r| r.transcript.first_turn_output_tokens as f64)
        .collect();
    let total_out_toks: Vec<f64> = group
        .iter()
        .map(|r| r.transcript.total_output_tokens as f64)
        .collect();
    let total_in_toks: Vec<f64> = group
        .iter()
        .map(|r| (r.transcript.total_input_tokens + r.transcript.total_cache_read_tokens) as f64)
        .collect();
    let first_lat: Vec<f64> = group
        .iter()
        .map(|r| r.transcript.first_turn_latency_sec)
        .collect();
    let total_wall: Vec<f64> = group
        .iter()
        .map(|r| r.transcript.pure_generation_sec)
        .collect();

    let mut stage_counts = BTreeMap::new();
    for r in group {
        if let Some(st) = r.first_failure_stage {
            *stage_counts.entry(format!("{st:?}")).or_insert(0) += 1;
        }
    }

    GroupStats {
        first_static,
        first_full,
        final_ok,
        attempts: (mean_f64(&attempts), median_f64(&attempts)),
        canon_lines: (mean_f64(&canon_lines), median_f64(&canon_lines)),
        canon_chars: (mean_f64(&canon_chars), median_f64(&canon_chars)),
        raw_lines: (mean_f64(&raw_lines), median_f64(&raw_lines)),
        raw_chars: (mean_f64(&raw_chars), median_f64(&raw_chars)),
        first_out_toks: (mean_f64(&first_out_toks), median_f64(&first_out_toks)),
        total_out_toks: (mean_f64(&total_out_toks), median_f64(&total_out_toks)),
        total_in_toks: (mean_f64(&total_in_toks), median_f64(&total_in_toks)),
        first_lat: (mean_f64(&first_lat), median_f64(&first_lat)),
        total_wall: (mean_f64(&total_wall), median_f64(&total_wall)),
        stage_counts,
    }
}

fn summarize_runs(runs_dir: &Path) -> Result<(Value, String), String> {
    let mut manifests: Vec<RunManifest> = Vec::new();
    let entries = fs::read_dir(runs_dir)
        .map_err(|e| format!("failed to read runs dir '{}': {e}", runs_dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("json")
            && path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with("run_"))
        {
            let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let manifest: RunManifest = serde_json::from_str(&raw)
                .map_err(|e| format!("invalid manifest '{}': {e}", path.display()))?;
            manifests.push(manifest);
        }
    }

    manifests.sort_by(|a, b| {
        model_sort_key(&a.model_label)
            .cmp(&model_sort_key(&b.model_label))
            .then_with(|| mode_sort_rank(a.mode).cmp(&mode_sort_rank(b.mode)))
            .then_with(|| a.task_id.cmp(&b.task_id))
    });

    let mut records = Vec::with_capacity(manifests.len());
    for m in &manifests {
        let task_title = find_task(&m.task_id)
            .map(|t| t.title_ja.to_string())
            .unwrap_or_else(|| m.task_id.clone());
        let first = m.attempts.first().ok_or("manifest has 0 attempts")?;
        let last = m.attempts.last().ok_or("manifest has 0 attempts")?;
        let transcript = match &m.stats {
            Some(st) => st.clone(),
            None => analyze_transcript(Path::new(&m.transcript_path))?,
        };
        let metrics = last
            .payload_metrics
            .as_ref()
            .or(first.payload_metrics.as_ref());
        records.push(EnrichedRunRecord {
            model_label: m.model_label.clone(),
            task_id: m.task_id.clone(),
            task_title,
            mode: m.mode,
            first_pass_static_ok: first.static_verified,
            first_pass_full_ok: first.passed,
            final_pass_ok: last.passed,
            attempts_used: m.attempts.len(),
            first_failure_stage: first.failure_stage,
            final_failure_stage: last.failure_stage,
            canonical_lines: metrics.map(|p| p.canonical_lines),
            canonical_chars: metrics.map(|p| p.canonical_chars),
            raw_lines: metrics.map(|p| p.raw_lines),
            raw_chars: metrics.map(|p| p.raw_chars),
            transcript,
        });
    }

    let mut grouped: BTreeMap<(String, BenchMode), Vec<&EnrichedRunRecord>> = BTreeMap::new();
    let mut by_mode: BTreeMap<BenchMode, Vec<&EnrichedRunRecord>> = BTreeMap::new();
    for rec in &records {
        grouped
            .entry((rec.model_label.clone(), rec.mode))
            .or_default()
            .push(rec);
        by_mode.entry(rec.mode).or_default().push(rec);
    }

    let mut ordered_models: Vec<String> = records.iter().map(|r| r.model_label.clone()).collect();
    ordered_models.sort_by(|a, b| model_sort_key(a).cmp(&model_sort_key(b)));
    ordered_models.dedup();

    let mut aggregates = Vec::new();
    for model_label in &ordered_models {
        for mode in BenchMode::ALL {
            if let Some(group) = grouped.get(&(model_label.clone(), mode)) {
                let s = compute_group_stats(group);

                aggregates.push(CellAggregate {
                    model_label: model_label.clone(),
                    mode: mode.slug().to_string(),
                    mode_label_ja: mode.label_ja().to_string(),
                    tasks_total: group.len(),
                    first_pass_static_ok: s.first_static,
                    first_pass_full_ok: s.first_full,
                    final_pass_ok: s.final_ok,
                    avg_attempts: s.attempts.0,
                    median_attempts: s.attempts.1,
                    avg_canonical_lines: s.canon_lines.0,
                    median_canonical_lines: s.canon_lines.1,
                    avg_canonical_chars: s.canon_chars.0,
                    median_canonical_chars: s.canon_chars.1,
                    avg_raw_lines: s.raw_lines.0,
                    median_raw_lines: s.raw_lines.1,
                    avg_raw_chars: s.raw_chars.0,
                    median_raw_chars: s.raw_chars.1,
                    avg_first_turn_output_tokens: s.first_out_toks.0,
                    median_first_turn_output_tokens: s.first_out_toks.1,
                    avg_total_output_tokens: s.total_out_toks.0,
                    median_total_output_tokens: s.total_out_toks.1,
                    avg_total_input_tokens: s.total_in_toks.0,
                    median_total_input_tokens: s.total_in_toks.1,
                    avg_first_turn_latency_sec: s.first_lat.0,
                    median_first_turn_latency_sec: s.first_lat.1,
                    avg_total_wall_sec: s.total_wall.0,
                    median_total_wall_sec: s.total_wall.1,
                    first_turn_failures_by_stage: s.stage_counts,
                });
            }
        }
    }

    let mut mode_aggregates = Vec::new();
    for mode in BenchMode::ALL {
        if let Some(group) = by_mode.get(&mode) {
            let s = compute_group_stats(group);

            mode_aggregates.push(ModeAggregate {
                mode: mode.slug().to_string(),
                mode_label_ja: mode.label_ja().to_string(),
                tasks_total: group.len(),
                first_pass_static_ok: s.first_static,
                first_pass_full_ok: s.first_full,
                final_pass_ok: s.final_ok,
                avg_attempts: s.attempts.0,
                median_attempts: s.attempts.1,
                avg_canonical_lines: s.canon_lines.0,
                median_canonical_lines: s.canon_lines.1,
                avg_canonical_chars: s.canon_chars.0,
                median_canonical_chars: s.canon_chars.1,
                avg_raw_lines: s.raw_lines.0,
                median_raw_lines: s.raw_lines.1,
                avg_raw_chars: s.raw_chars.0,
                median_raw_chars: s.raw_chars.1,
                avg_first_turn_output_tokens: s.first_out_toks.0,
                median_first_turn_output_tokens: s.first_out_toks.1,
                avg_total_output_tokens: s.total_out_toks.0,
                median_total_output_tokens: s.total_out_toks.1,
                avg_total_input_tokens: s.total_in_toks.0,
                median_total_input_tokens: s.total_in_toks.1,
                avg_first_turn_latency_sec: s.first_lat.0,
                median_first_turn_latency_sec: s.first_lat.1,
                avg_total_wall_sec: s.total_wall.0,
                median_total_wall_sec: s.total_wall.1,
                first_turn_failures_by_stage: s.stage_counts,
            });
        }
    }

    let mut md = String::new();
    md.push_str("# Refinel 中間表現ベンチマーク集計結果\n\n");
    md.push_str("## 全モデル横断 方式別サマリー\n\n");
    md.push_str("| 方式 | 初回静的通過 | 初回完全合格 | 最終合格 | 試行回数 平均/中央値 | 初回秒数 平均/中央値 | 総秒数 平均/中央値 | 整形行数 平均/中央値 | 整形文字数 平均/中央値 |\n");
    md.push_str("| --- | --- | --- | --- | --- | --- | --- | --- | --- |\n");
    for agg in &mode_aggregates {
        md.push_str(&format!(
            "| {} | {}/{} | {}/{} | {}/{} | {:.2} / {:.2} | {:.1}s / {:.1}s | {:.1}s / {:.1}s | {:.0} / {:.0} | {:.0} / {:.0} |\n",
            agg.mode_label_ja,
            agg.first_pass_static_ok,
            agg.tasks_total,
            agg.first_pass_full_ok,
            agg.tasks_total,
            agg.final_pass_ok,
            agg.tasks_total,
            agg.avg_attempts,
            agg.median_attempts,
            agg.avg_first_turn_latency_sec,
            agg.median_first_turn_latency_sec,
            agg.avg_total_wall_sec,
            agg.median_total_wall_sec,
            agg.avg_canonical_lines,
            agg.median_canonical_lines,
            agg.avg_canonical_chars,
            agg.median_canonical_chars,
        ));
    }

    md.push_str("\n## モデル別集計\n");
    for model_label in &ordered_models {
        md.push_str(&format!("\n### {model_label}\n\n"));
        md.push_str("| 方式 | 初回静的通過 | 初回完全合格 | 最終合格 | 試行回数 平均/中央値 | 初回秒数 平均/中央値 | 総秒数 平均/中央値 | 整形行数 平均/中央値 | 整形文字数 平均/中央値 | 出力トークン 平均/中央値 |\n");
        md.push_str("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n");
        for agg in aggregates.iter().filter(|a| &a.model_label == model_label) {
            let out_tok_display =
                format_pair_tokens(agg.avg_total_output_tokens, agg.median_total_output_tokens);
            md.push_str(&format!(
                "| {} | {}/{} | {}/{} | {}/{} | {:.2} / {:.2} | {:.1}s / {:.1}s | {:.1}s / {:.1}s | {:.0} / {:.0} | {:.0} / {:.0} | {} |\n",
                agg.mode_label_ja,
                agg.first_pass_static_ok,
                agg.tasks_total,
                agg.first_pass_full_ok,
                agg.tasks_total,
                agg.final_pass_ok,
                agg.tasks_total,
                agg.avg_attempts,
                agg.median_attempts,
                agg.avg_first_turn_latency_sec,
                agg.median_first_turn_latency_sec,
                agg.avg_total_wall_sec,
                agg.median_total_wall_sec,
                agg.avg_canonical_lines,
                agg.median_canonical_lines,
                agg.avg_canonical_chars,
                agg.median_canonical_chars,
                out_tok_display,
            ));
        }
    }

    md.push_str("\n## モデル別補足指標\n");
    for model_label in &ordered_models {
        md.push_str(&format!("\n### {model_label}\n\n"));
        md.push_str("| 方式 | 生行数 平均/中央値 | 生文字数 平均/中央値 | 初回出力トークン 平均/中央値 | 入力トークン 平均/中央値 |\n");
        md.push_str("| --- | --- | --- | --- | --- |\n");
        for agg in aggregates.iter().filter(|a| &a.model_label == model_label) {
            let first_out_display = format_pair_tokens(
                agg.avg_first_turn_output_tokens,
                agg.median_first_turn_output_tokens,
            );
            let in_tok_display =
                format_pair_tokens(agg.avg_total_input_tokens, agg.median_total_input_tokens);
            md.push_str(&format!(
                "| {} | {:.0} / {:.0} | {:.0} / {:.0} | {} | {} |\n",
                agg.mode_label_ja,
                agg.avg_raw_lines,
                agg.median_raw_lines,
                agg.avg_raw_chars,
                agg.median_raw_chars,
                first_out_display,
                in_tok_display,
            ));
        }
    }

    md.push_str("\n## タスク別詳細\n");
    for model_label in &ordered_models {
        md.push_str(&format!("\n### {model_label}\n\n"));
        md.push_str("| 方式 | タスク | 初回合格 | 最終合格 | 試行数 | 整形行数 | 整形文字数 | 出力トークン | 総秒数 | 初回失敗段階 |\n");
        md.push_str("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n");
        for rec in records.iter().filter(|r| &r.model_label == model_label) {
            let out_tok_display = if rec.transcript.total_output_tokens == 0 {
                "-".to_string()
            } else {
                rec.transcript.total_output_tokens.to_string()
            };
            md.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {:.1}s | {} |\n",
                rec.mode.label_ja(),
                rec.task_id,
                if rec.first_pass_full_ok {
                    "PASS"
                } else {
                    "FAIL"
                },
                if rec.final_pass_ok { "PASS" } else { "FAIL" },
                rec.attempts_used,
                rec.canonical_lines
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".to_string()),
                rec.canonical_chars
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".to_string()),
                out_tok_display,
                rec.transcript.pure_generation_sec,
                rec.first_failure_stage
                    .map(|s| format!("{s:?}"))
                    .unwrap_or_else(|| "-".to_string()),
            ));
        }
    }

    let json_summary = serde_json::json!({
        "mode_aggregates": mode_aggregates,
        "aggregates": aggregates,
        "runs": records,
    });
    Ok((json_summary, md))
}

fn print_baseline_sizes() -> Result<(), String> {
    println!(
        "Task | DSL Lines (Chars) | TS-DSL Lines (Chars) [Ratio] | Hybrid Lines (Chars) [Ratio] | JSON-Only Lines (Chars) [Ratio]"
    );
    println!("--- | --- | --- | --- | ---");
    let mut sum_dsl_lines = 0usize;
    let mut sum_ts_lines = 0usize;
    let mut sum_hyb_lines = 0usize;
    let mut sum_json_lines = 0usize;
    let mut sum_dsl_chars = 0usize;
    let mut sum_ts_chars = 0usize;
    let mut sum_hyb_chars = 0usize;
    let mut sum_json_chars = 0usize;

    for task in ALL_TASKS {
        let app = parse_app(task.golden_rfl).map_err(|e| format!("{}: {e}", task.id))?;
        let dsl = encode_app_for_mode(&app, BenchMode::DslOnly)?;
        let ts = encode_app_for_mode(&app, BenchMode::TsDsl)?;
        let hyb = encode_app_for_mode(&app, BenchMode::Hybrid)?;
        let jsn = encode_app_for_mode(&app, BenchMode::JsonOnly)?;

        let dl = dsl.lines().count();
        let tl = ts.lines().count();
        let hl = hyb.lines().count();
        let jl = jsn.lines().count();
        let dc = dsl.chars().count();
        let tc = ts.chars().count();
        let hc = hyb.chars().count();
        let jc = jsn.chars().count();

        sum_dsl_lines += dl;
        sum_ts_lines += tl;
        sum_hyb_lines += hl;
        sum_json_lines += jl;
        sum_dsl_chars += dc;
        sum_ts_chars += tc;
        sum_hyb_chars += hc;
        sum_json_chars += jc;

        println!(
            "{} | {} ({}) | {} ({}) [{:.2}x lines, {:.2}x chars] | {} ({}) [{:.2}x lines, {:.2}x chars] | {} ({}) [{:.2}x lines, {:.2}x chars]",
            task.id,
            dl,
            dc,
            tl,
            tc,
            (tl as f64) / (dl as f64),
            (tc as f64) / (dc as f64),
            hl,
            hc,
            (hl as f64) / (dl as f64),
            (hc as f64) / (dc as f64),
            jl,
            jc,
            (jl as f64) / (dl as f64),
            (jc as f64) / (dc as f64),
        );
    }

    println!(
        "TOTAL | {} ({}) | {} ({}) [{:.2}x lines, {:.2}x chars] | {} ({}) [{:.2}x lines, {:.2}x chars] | {} ({}) [{:.2}x lines, {:.2}x chars]",
        sum_dsl_lines,
        sum_dsl_chars,
        sum_ts_lines,
        sum_ts_chars,
        (sum_ts_lines as f64) / (sum_dsl_lines as f64),
        (sum_ts_chars as f64) / (sum_dsl_chars as f64),
        sum_hyb_lines,
        sum_hyb_chars,
        (sum_hyb_lines as f64) / (sum_dsl_lines as f64),
        (sum_hyb_chars as f64) / (sum_dsl_chars as f64),
        sum_json_lines,
        sum_json_chars,
        (sum_json_lines as f64) / (sum_dsl_lines as f64),
        (sum_json_chars as f64) / (sum_dsl_chars as f64),
    );
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let res: Result<(), String> = async {
        match cli.command {
            Commands::Baseline => print_baseline_sizes(),
            Commands::Prompt { task, mode, out } => {
                let bench_task =
                    find_task(&task).ok_or_else(|| format!("unknown task '{task}'"))?;
                let prompt = build_task_prompt(bench_task, mode)?;
                if let Some(path) = out {
                    if let Some(parent) = path.parent() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    fs::write(&path, &prompt).map_err(|e| e.to_string())?;
                } else {
                    println!("{prompt}");
                }
                Ok(())
            }
            Commands::ExportPrompts { out_dir } => {
                fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
                for task in ALL_TASKS {
                    for mode in BenchMode::ALL {
                        let prompt = build_task_prompt(task, mode)?;
                        let file = out_dir.join(format!("{}__{}.prompt.txt", task.id, mode.slug()));
                        fs::write(file, prompt).map_err(|e| e.to_string())?;
                    }
                }
                Ok(())
            }
            Commands::Grade {
                task,
                mode,
                input,
                out,
            } => {
                let bench_task =
                    find_task(&task).ok_or_else(|| format!("unknown task '{task}'"))?;
                let raw = fs::read_to_string(&input)
                    .map_err(|e| format!("failed to read '{}': {e}", input.display()))?;
                let report = grade_candidate(bench_task, mode, &raw).await;
                let encoded = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
                if let Some(path) = out {
                    if let Some(parent) = path.parent() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    fs::write(&path, &encoded).map_err(|e| e.to_string())?;
                }
                println!("{encoded}");
                Ok(())
            }
            Commands::Summarize {
                runs_dir,
                json_out,
                md_out,
            } => {
                let (json_val, md) = summarize_runs(&runs_dir)?;
                let json_str =
                    serde_json::to_string_pretty(&json_val).map_err(|e| e.to_string())?;
                if let Some(p) = json_out {
                    fs::write(p, &json_str).map_err(|e| e.to_string())?;
                }
                if let Some(p) = md_out {
                    fs::write(p, &md).map_err(|e| e.to_string())?;
                }
                println!("{md}");
                Ok(())
            }
        }
    }
    .await;

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn all_golden_solutions_pass_across_all_three_modes() {
        for task in ALL_TASKS {
            let app = parse_app(task.golden_rfl)
                .unwrap_or_else(|e| panic!("golden parse failed for {}: {e}", task.id));
            for mode in BenchMode::ALL {
                let payload = encode_app_for_mode(&app, mode)
                    .unwrap_or_else(|e| panic!("encode failed for {} in {}: {e}", task.id, mode));
                let report = grade_candidate(task, mode, &payload).await;
                assert!(
                    report.passed,
                    "golden roundtrip failed for task '{}' in mode '{}': {:?}",
                    task.id, mode, report.error_message
                );
                assert!(report.runtime_checks_passed > 0);
            }
        }
    }

    #[test]
    fn all_prompts_generate_cleanly() {
        for task in ALL_TASKS {
            for mode in BenchMode::ALL {
                let prompt = build_task_prompt(task, mode).expect("prompt generation");
                assert!(prompt.contains(task.title_ja));
            }
        }
    }

    #[test]
    fn median_f64_handles_empty_odd_even_and_unsorted() {
        assert_eq!(median_f64(&[]), 0.0);
        assert_eq!(median_f64(&[42.0]), 42.0);
        assert_eq!(median_f64(&[10.0, 2.0, 8.0]), 8.0);
        assert_eq!(median_f64(&[10.0, 2.0, 8.0, 4.0]), 6.0);
    }

    #[test]
    fn summarize_supports_inline_stats_and_grouped_tables() {
        let dir =
            std::env::temp_dir().join(format!("refinel_bench_inline_stats_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");

        let manifest1 = serde_json::json!({
            "model_label": "Gemini Helium Low",
            "task_id": "approval_workflow",
            "mode": "dsl_only",
            "stats": {
                "model_id": "helium-low",
                "planner_steps": 1,
                "total_input_tokens": 0,
                "total_cache_read_tokens": 0,
                "total_output_tokens": 0,
                "first_turn_output_tokens": 0,
                "first_turn_latency_sec": 4.0,
                "pure_generation_sec": 4.0,
                "total_wall_sec": 4.0,
                "unauthorized_tool_calls": []
            },
            "attempts": [
                {
                    "task_id": "approval_workflow",
                    "mode": "dsl_only",
                    "passed": true,
                    "decode_ok": true,
                    "static_verified": true,
                    "aot_compiled_all_targets": true,
                    "runtime_checks_passed": 10,
                    "failure_stage": null,
                    "error_message": null,
                    "repair_prompt": null,
                    "payload_metrics": {
                        "raw_lines": 100,
                        "raw_chars": 4000,
                        "canonical_lines": 80,
                        "canonical_chars": 3500
                    },
                    "compiled_rfl_lines": 100
                }
            ]
        });
        let manifest2 = serde_json::json!({
            "model_label": "Gemini Helium Low",
            "task_id": "invoice_billing",
            "mode": "dsl_only",
            "stats": {
                "model_id": "helium-low",
                "planner_steps": 2,
                "total_input_tokens": 0,
                "total_cache_read_tokens": 0,
                "total_output_tokens": 0,
                "first_turn_output_tokens": 0,
                "first_turn_latency_sec": 6.0,
                "pure_generation_sec": 10.0,
                "total_wall_sec": 10.0,
                "unauthorized_tool_calls": []
            },
            "attempts": [
                {
                    "task_id": "invoice_billing",
                    "mode": "dsl_only",
                    "passed": false,
                    "decode_ok": true,
                    "static_verified": false,
                    "aot_compiled_all_targets": false,
                    "runtime_checks_passed": 0,
                    "failure_stage": "static_verification",
                    "error_message": "err",
                    "repair_prompt": "fix",
                    "payload_metrics": {
                        "raw_lines": 120,
                        "raw_chars": 5000,
                        "canonical_lines": 100,
                        "canonical_chars": 4500
                    },
                    "compiled_rfl_lines": 120
                },
                {
                    "task_id": "invoice_billing",
                    "mode": "dsl_only",
                    "passed": true,
                    "decode_ok": true,
                    "static_verified": true,
                    "aot_compiled_all_targets": true,
                    "runtime_checks_passed": 10,
                    "failure_stage": null,
                    "error_message": null,
                    "repair_prompt": null,
                    "payload_metrics": {
                        "raw_lines": 120,
                        "raw_chars": 5000,
                        "canonical_lines": 100,
                        "canonical_chars": 4500
                    },
                    "compiled_rfl_lines": 120
                }
            ]
        });
        fs::write(
            dir.join("run_helium_low__approval_workflow__dsl-only.json"),
            serde_json::to_string_pretty(&manifest1).expect("serialize 1"),
        )
        .expect("write manifest 1");
        fs::write(
            dir.join("run_helium_low__invoice_billing__dsl-only.json"),
            serde_json::to_string_pretty(&manifest2).expect("serialize 2"),
        )
        .expect("write manifest 2");

        let (summary_json, md) = summarize_runs(&dir).expect("summarize inline stats");
        assert_eq!(summary_json["aggregates"].as_array().map(Vec::len), Some(1));
        assert_eq!(
            summary_json["mode_aggregates"].as_array().map(Vec::len),
            Some(1)
        );
        let agg = &summary_json["aggregates"][0];
        assert_eq!(agg["avg_total_wall_sec"].as_f64(), Some(7.0));
        assert_eq!(agg["median_total_wall_sec"].as_f64(), Some(7.0));
        assert_eq!(agg["avg_canonical_chars"].as_f64(), Some(4000.0));
        assert_eq!(agg["median_canonical_chars"].as_f64(), Some(4000.0));
        assert_eq!(agg["avg_raw_chars"].as_f64(), Some(4500.0));
        assert_eq!(agg["median_raw_chars"].as_f64(), Some(4500.0));
        assert!(md.contains("### Gemini Helium Low"));
        assert!(!md.contains("| モデル |"));
        assert!(md.contains("| すべてDSL | 1/2 | 1/2 | 2/2 | 1.50 / 1.50 | 5.0s / 5.0s | 7.0s / 7.0s | 90 / 90 | 4000 / 4000 | - |"));
        assert!(md.contains(
            "| すべてDSL | approval_workflow | PASS | PASS | 1 | 80 | 3500 | - | 4.0s | - |"
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
