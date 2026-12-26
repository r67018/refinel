#![allow(dead_code)]

#[path = "../../../refinel-codegen/tests/support/compose_typecheck.rs"]
pub mod compose_typecheck;
pub mod parity_catalyst;
pub mod parity_compose;
pub mod parity_devkit;
pub mod parity_swift;

use refinel_core::ast::App;
use refinel_parity::TraceApp;
use refinel_parity::layout::{LayoutApp, LayoutSnapshot, StudioHeadlessInput};
use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const VIEWPORT_WIDTH: f64 = 800.0;
pub const VIEWPORT_HEIGHT: f64 = 600.0;

static NATIVE_BATCH_LOCK: Mutex<()> = Mutex::new(());

pub fn allow_skip_native_tests() -> bool {
    std::env::var("REFINEL_ALLOW_SKIP_NATIVE_TESTS").as_deref() == Ok("1")
}

pub fn parse_layout_case_output(
    label: &str,
    output: &str,
) -> BTreeMap<String, Vec<LayoutSnapshot>> {
    let mut out = BTreeMap::new();
    for line in output.lines() {
        let line = line.trim_end_matches('\r');
        let Some(rest) = line.strip_prefix("@@CASE:") else {
            continue;
        };
        let Some((name, json)) = rest.split_once(':') else {
            panic!("{label}: malformed case line: {line}");
        };
        let snaps: Vec<LayoutSnapshot> = serde_json::from_str(json)
            .unwrap_or_else(|e| panic!("{label}/{name}: invalid snapshot JSON: {e}\n{json}"));
        out.insert(name.to_string(), snaps);
    }
    out
}

pub fn parse_case_json_output(label: &str, output: &str) -> BTreeMap<String, serde_json::Value> {
    let mut out = BTreeMap::new();
    for line in output.lines() {
        let line = line.trim_end_matches('\r');
        let Some(rest) = line.strip_prefix("@@CASE:") else {
            continue;
        };
        let Some((name, json)) = rest.split_once(':') else {
            panic!("{label}: malformed case line: {line}");
        };
        let value: serde_json::Value = serde_json::from_str(json)
            .unwrap_or_else(|e| panic!("{label}/{name}: invalid JSON: {e}\n{json}"));
        out.insert(name.to_string(), value);
    }
    out
}

pub fn run_studio_layout_batch(cases: &[LayoutApp]) -> String {
    let input = StudioHeadlessInput {
        viewport_width: VIEWPORT_WIDTH,
        viewport_height: VIEWPORT_HEIGHT,
        cases: cases.to_vec(),
    };
    let json = serde_json::to_string(&input).expect("serialize studio headless input");
    let mut child = Command::new(env!("CARGO_BIN_EXE_studio_headless_dump"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn studio_headless_dump");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(json.as_bytes())
        .expect("write headless input");
    let output = child.wait_with_output().expect("wait studio_headless_dump");
    if !output.status.success() {
        panic!(
            "studio_headless_dump failed (status {:?}):\nSTDOUT:\n{}\nSTDERR:\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub struct NativeLayoutBatchOutput {
    pub studio: String,
    pub swift: String,
    pub compose: String,
    pub studio_time: Duration,
    pub swift_time: Duration,
    pub compose_time: Duration,
    pub skipped: bool,
}

/// Runs one Studio + SwiftUI + Compose layout batch, compiling SwiftUI and
/// Compose concurrently. Native tests within one integration binary are
/// serialized to avoid competing on compiler processes and toolchain caches.
pub fn run_layout_native_batch(
    cases: &[LayoutApp],
    apps: &[App],
    viewport_width: f64,
    viewport_height: f64,
) -> NativeLayoutBatchOutput {
    let _guard = NATIVE_BATCH_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let skipped = allow_skip_native_tests();
    std::thread::scope(|scope| {
        let studio_handle = scope.spawn(|| {
            let started = Instant::now();
            let out = run_studio_layout_batch(cases);
            (out, started.elapsed())
        });
        let swift_handle = scope.spawn(|| {
            if skipped {
                return (String::new(), Duration::ZERO);
            }
            let started = Instant::now();
            let out = match parity_swift::run_swift_layout_batch(
                cases,
                apps,
                viewport_width,
                viewport_height,
            ) {
                Some(Ok(out)) => out,
                Some(Err(err)) => panic!("{err}"),
                None => panic!("swiftc unavailable for layout parity batch"),
            };
            (out, started.elapsed())
        });
        let compose_handle = scope.spawn(|| {
            if skipped {
                return (String::new(), Duration::ZERO);
            }
            let started = Instant::now();
            let (sources, test_src) = parity_compose::build_compose_layout_sources(
                cases,
                apps,
                viewport_width,
                viewport_height,
            )
            .unwrap_or_else(|e| panic!("{e}"));
            let out = match compose_typecheck::try_run_compose_parity_batch(
                &sources,
                "refinel.parity.layoutbatch.LayoutParityHarnessTest",
                &test_src,
                "layout_parity",
            ) {
                Some(Ok(out)) => out,
                Some(Err(err)) => panic!("{err}"),
                None => panic!("Compose Robolectric batch unavailable"),
            };
            (out, started.elapsed())
        });
        let (studio, studio_time) = studio_handle.join().expect("studio batch thread");
        let (swift, swift_time) = swift_handle.join().expect("swift batch thread");
        let (compose, compose_time) = compose_handle.join().expect("compose batch thread");
        NativeLayoutBatchOutput {
            studio,
            swift,
            compose,
            studio_time,
            swift_time,
            compose_time,
            skipped,
        }
    })
}

pub struct NativeTraceBatchOutput {
    pub swift: String,
    pub compose: String,
    pub swift_time: Duration,
    pub compose_time: Duration,
    pub skipped: bool,
}

pub fn run_state_trace_native_batch(cases: &[TraceApp], apps: &[App]) -> NativeTraceBatchOutput {
    let _guard = NATIVE_BATCH_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let skipped = allow_skip_native_tests();
    std::thread::scope(|scope| {
        let swift_handle = scope.spawn(|| {
            if skipped {
                return (String::new(), Duration::ZERO);
            }
            let started = Instant::now();
            let out = match parity_swift::run_swift_parity_batch(cases, apps) {
                Some(Ok(out)) => out,
                Some(Err(err)) => panic!("{err}"),
                None => panic!("swiftc unavailable for parity batch"),
            };
            (out, started.elapsed())
        });
        let compose_handle = scope.spawn(|| {
            if skipped {
                return (String::new(), Duration::ZERO);
            }
            let started = Instant::now();
            let (sources, test_src) = parity_compose::build_compose_parity_sources(cases, apps)
                .unwrap_or_else(|e| panic!("{e}"));
            let out = match compose_typecheck::try_run_compose_parity_batch(
                &sources,
                "refinel.parity.batch.ParityHarnessTest",
                &test_src,
                "state_trace_parity",
            ) {
                Some(Ok(out)) => out,
                Some(Err(err)) => panic!("{err}"),
                None => panic!("Compose Robolectric batch unavailable"),
            };
            (out, started.elapsed())
        });
        let (swift, swift_time) = swift_handle.join().expect("swift parity thread");
        let (compose, compose_time) = compose_handle.join().expect("compose parity thread");
        NativeTraceBatchOutput {
            swift,
            compose,
            swift_time,
            compose_time,
            skipped,
        }
    })
}
