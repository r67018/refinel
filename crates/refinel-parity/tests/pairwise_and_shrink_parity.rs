mod support;

use refinel_parity::TraceStep;
use refinel_parity::layout::{AutoTier, LayoutApp, run_core_layout_steps, verify_auto_step};
use refinel_parity::pairwise::{generate_pairwise_cases, uncovered_pairs};
use refinel_parity::shrink::{
    GenApp, GenKind, GenNode, format_shrink_report, generate_random_apps,
    shrink_failing_app_batched,
};
use std::collections::BTreeMap;
use std::time::Instant;

const VIEWPORT_WIDTH: f64 = support::VIEWPORT_WIDTH;
const VIEWPORT_HEIGHT: f64 = support::VIEWPORT_HEIGHT;

static HEAVY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_heavy_test() -> std::sync::MutexGuard<'static, ()> {
    HEAVY_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn check_case_three_way(
    case: &LayoutApp,
    parsed: &refinel_core::ast::App,
    snapshots: &BTreeMap<String, BTreeMap<String, Vec<refinel_parity::LayoutSnapshot>>>,
    core_steps: &[refinel_parity::layout::CoreLayoutStep],
    tier_counts: &mut (usize, usize),
) -> Result<(), String> {
    for env in ["studio", "swift", "compose"] {
        let env_cases = snapshots
            .get(env)
            .unwrap_or_else(|| panic!("missing {env} output for {}", case.name));
        let steps = env_cases
            .get(&case.name)
            .unwrap_or_else(|| panic!("missing {env} case {}", case.name));
        assert_eq!(
            steps.len(),
            case.steps.len(),
            "{} {env}: snapshot step count mismatch",
            case.name
        );
    }
    assert_eq!(core_steps.len(), case.steps.len());
    for (step_idx, core_step) in core_steps.iter().enumerate() {
        let mut full = BTreeMap::new();
        for (env_name, env_cases) in snapshots {
            let step = env_cases
                .get(&case.name)
                .unwrap_or_else(|| panic!("missing {env_name} case {}", case.name))[step_idx]
                .clone();
            full.insert(env_name.clone(), step);
        }
        let tier = AutoTier::select(parsed, &core_step.tree, VIEWPORT_WIDTH, VIEWPORT_HEIGHT);
        match tier {
            AutoTier::TierA => tier_counts.0 += 1,
            AutoTier::TierB(_) => tier_counts.1 += 1,
        }
        if let Err(errors) = verify_auto_step(
            &case.name,
            step_idx,
            parsed,
            &core_step.tree,
            VIEWPORT_WIDTH,
            VIEWPORT_HEIGHT,
            &full,
        ) {
            return Err(format!(
                "{} step {step_idx} failed automatic layout parity ({:?}):\n{}\nRFL:\n{}",
                case.name,
                tier,
                errors.join("\n"),
                case.rfl
            ));
        }
    }
    Ok(())
}

fn assert_case_three_way(
    case: &LayoutApp,
    parsed: &refinel_core::ast::App,
    snapshots: &BTreeMap<String, BTreeMap<String, Vec<refinel_parity::LayoutSnapshot>>>,
    core_steps: &[refinel_parity::layout::CoreLayoutStep],
    tier_counts: &mut (usize, usize),
) {
    if let Err(error) = check_case_three_way(case, parsed, snapshots, core_steps, tier_counts) {
        panic!("{error}");
    }
}

fn parse_layout_outputs(
    batch: &support::NativeLayoutBatchOutput,
) -> BTreeMap<String, BTreeMap<String, Vec<refinel_parity::LayoutSnapshot>>> {
    BTreeMap::from([
        (
            "studio".to_string(),
            support::parse_layout_case_output("studio", &batch.studio),
        ),
        (
            "swift".to_string(),
            support::parse_layout_case_output("swift", &batch.swift),
        ),
        (
            "compose".to_string(),
            support::parse_layout_case_output("compose", &batch.compose),
        ),
    ])
}

#[test]
fn pairwise_and_random_batch_parity() {
    let _guard = lock_heavy_test();
    let started = Instant::now();
    let pairwise = generate_pairwise_cases();
    assert!(uncovered_pairs(&pairwise).is_empty());
    assert!((20..=32).contains(&pairwise.len()));
    let random_seeds: Vec<u64> = (101..=112).collect();
    let random_apps = generate_random_apps(&random_seeds);

    let pairwise_layouts: Vec<LayoutApp> = pairwise.iter().map(|c| c.to_layout_app()).collect();
    let random_layouts: Vec<LayoutApp> = random_apps.iter().map(|a| a.to_layout_app()).collect();
    let mut all_cases = pairwise_layouts.clone();
    all_cases.extend(random_layouts.clone());

    let apps: Vec<refinel_core::ast::App> = all_cases
        .iter()
        .map(|case| {
            let app = refinel_core::parse_app(&case.rfl)
                .unwrap_or_else(|e| panic!("{} parse failed: {e:?}\n{}", case.name, case.rfl));
            for target in [
                None,
                Some(refinel_core::TargetId::SwiftUi),
                Some(refinel_core::TargetId::Compose),
            ] {
                let report = refinel_core::verify_app_for_target(&case.rfl, &app, target);
                assert!(
                    report.valid,
                    "{} must verify for {target:?}: {:?}\n{}",
                    case.name, report.diagnostics, case.rfl
                );
            }
            app
        })
        .collect();

    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let mut tier_counts = (0usize, 0usize);
    let batch =
        support::run_layout_native_batch(&all_cases, &apps, VIEWPORT_WIDTH, VIEWPORT_HEIGHT);
    if batch.skipped {
        eprintln!("pairwise_and_random_batch_parity skipped native tests");
        return;
    }
    let snapshots = parse_layout_outputs(&batch);

    let mut failures = Vec::new();
    for (case, app) in pairwise_layouts.iter().zip(apps.iter()) {
        let core_steps = rt
            .block_on(run_core_layout_steps(case))
            .unwrap_or_else(|e| panic!("{} core steps failed: {e}", case.name));
        if let Err(error) =
            check_case_three_way(case, app, &snapshots, &core_steps, &mut tier_counts)
        {
            failures.push(error);
        }
    }
    let mut random_tier_counts = (0usize, 0usize);
    for (case, app) in random_layouts
        .iter()
        .zip(apps.iter().skip(pairwise_layouts.len()))
    {
        let core_steps = rt
            .block_on(run_core_layout_steps(case))
            .unwrap_or_else(|e| panic!("{} core steps failed: {e}", case.name));
        if let Err(error) =
            check_case_three_way(case, app, &snapshots, &core_steps, &mut random_tier_counts)
        {
            failures.push(error);
        }
    }
    if !failures.is_empty() {
        panic!(
            "{} cases failed:\n{}",
            failures.len(),
            failures.join("\n---\n")
        );
    }

    eprintln!(
        "pairwise_and_random_batch_parity: pairwise={} cases ({} steps: TierA={}, TierB={}), random={} cases ({} steps: TierA={}, TierB={}), studio={:?}, swift={:?}, compose={:?}, total={:.2}s",
        pairwise_layouts.len(),
        pairwise.iter().map(|c| c.steps.len()).sum::<usize>(),
        tier_counts.0,
        tier_counts.1,
        random_layouts.len(),
        random_layouts.iter().map(|c| c.steps.len()).sum::<usize>(),
        random_tier_counts.0,
        random_tier_counts.1,
        batch.studio_time,
        batch.swift_time,
        batch.compose_time,
        started.elapsed().as_secs_f64(),
    );
}

fn injected_two_factor_fault(app: &GenApp) -> Option<String> {
    fn find(node: &GenNode) -> Option<String> {
        if node.kind == GenKind::HStack {
            let has_flex_box = node
                .children
                .iter()
                .any(|child| child.kind == GenKind::Box && child.get_prop("flex").is_some());
            let button = node
                .children
                .iter()
                .find(|child| child.kind == GenKind::Button);
            if has_flex_box && let Some(button) = button {
                return Some(format!(
                    "injected layout fault: hstack '{}' flex+button ('{}') x differs by 7.250pt between studio and swift",
                    node.id, button.id
                ));
            }
        }
        node.children.iter().find_map(find)
    }
    find(&app.root)
}

fn real_harness_complex_fault_app() -> GenApp {
    let noise_subtree = GenNode::new("noise_col", GenKind::VStack)
        .prop("width", "240")
        .prop("height", "220")
        .prop("padding", "8")
        .prop("gap", "4")
        .prop("clip", "true")
        .prop("shadow", "40")
        .prop("border", "1")
        .prop("radius", "10")
        .prop("bg", "\"#e2e8f0\"")
        .child(
            GenNode::new("noise_title", GenKind::Text)
                .prop("value", "\"NOISE\"")
                .prop("font", "\"RefinelAhem\"")
                .prop("size", "12")
                .prop("color", "\"#111111\""),
        )
        .child(
            GenNode::new("noise_row", GenKind::HStack)
                .prop("gap", "4")
                .child(
                    GenNode::new("noise_box_a", GenKind::Box)
                        .prop("width", "40")
                        .prop("height", "20")
                        .prop("bg", "\"#f59e0b\""),
                )
                .child(
                    GenNode::new("noise_box_b", GenKind::Box)
                        .prop("width", "40")
                        .prop("height", "20")
                        .prop("bg", "\"#22c55e\""),
                ),
        )
        .child(
            GenNode::new("noise_toggle", GenKind::Toggle)
                .prop("label", "\"T\"")
                .prop("bind", "gen_toggle"),
        )
        .child(
            GenNode::new("noise_field", GenKind::TextField)
                .prop("bind", "gen_text")
                .prop("placeholder", "\"Type\"")
                .prop("width", "120")
                .prop("height", "24"),
        )
        .child(
            GenNode::new("noise_inner", GenKind::ZStack)
                .prop("width", "120")
                .prop("height", "44")
                .prop("align", ":center")
                .prop("bg", "\"#f8fafc\"")
                .child(
                    GenNode::new("noise_inner_a", GenKind::Box)
                        .prop("width", "48")
                        .prop("height", "18")
                        .prop("bg", "\"#8b5cf6\""),
                )
                .child(
                    GenNode::new("noise_inner_b", GenKind::Box)
                        .prop("width", "28")
                        .prop("height", "14")
                        .prop("bg", "\"#ef4444\""),
                ),
        )
        .child(
            GenNode::new("noise_extra", GenKind::Box)
                .prop("width", "52")
                .prop("height", "16")
                .prop("bg", "\"#64748b\""),
        )
        .child(
            GenNode::new("noise_badge", GenKind::Box)
                .prop("width", "36")
                .prop("height", "14")
                .prop("bg", "\"#0ea5e9\""),
        );

    let root = GenNode::new("root", GenKind::HStack)
        .child(
            GenNode::new("flex_item", GenKind::Box)
                .prop("flex", "1")
                .prop("height", "24"),
        )
        .child(GenNode::new("action_btn", GenKind::Button).prop("label", "\"Go\""))
        .child(noise_subtree);

    GenApp::new(
        "ShrinkReal",
        root,
        vec![
            TraceStep::InspectState,
            TraceStep::Tap {
                node_id: "action_btn".to_string(),
            },
            TraceStep::ToggleControl {
                node_id: "noise_toggle".to_string(),
            },
            TraceStep::InputText {
                node_id: "noise_field".to_string(),
                value: "abc".to_string(),
            },
            TraceStep::InspectState,
        ],
    )
}

#[test]
fn real_harness_shrink_reduces_fault_to_three_nodes() {
    let _guard = lock_heavy_test();
    if support::allow_skip_native_tests() {
        eprintln!("real_harness_shrink skipped native tests");
        return;
    }
    let initial = real_harness_complex_fault_app();
    assert!(
        initial.node_count() >= 15 && initial.node_count() <= 25,
        "initial complex tree should have 15-25 nodes, got {}",
        initial.node_count()
    );
    assert!(initial.step_count() >= 4);
    assert!(injected_two_factor_fault(&initial).is_some());
    assert!(refinel_parity::shrink::validate_gen_app(&initial).is_ok());

    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let mut batch_index = 0usize;
    let mut compile_batches = 0usize;
    let mut candidates_compiled = 0usize;
    let shrink_started = Instant::now();

    let report = shrink_failing_app_batched(&initial, 6, |batch| {
        batch_index += 1;
        compile_batches += 1;
        candidates_compiled += batch.len();
        let cases: Vec<LayoutApp> = batch
            .iter()
            .enumerate()
            .map(|(idx, app)| {
                let mut renamed = app.clone();
                renamed.name = format!("ShrinkB{batch_index}C{idx}");
                renamed.to_layout_app()
            })
            .collect();
        let parsed: Vec<refinel_core::ast::App> = cases
            .iter()
            .map(|case| {
                refinel_core::parse_app(&case.rfl)
                    .unwrap_or_else(|e| panic!("{} parse failed: {e:?}\n{}", case.name, case.rfl))
            })
            .collect();
        let native =
            support::run_layout_native_batch(&cases, &parsed, VIEWPORT_WIDTH, VIEWPORT_HEIGHT);
        let snapshots = parse_layout_outputs(&native);
        let mut results = Vec::with_capacity(batch.len());
        for ((candidate, case), app) in batch.iter().zip(cases.iter()).zip(parsed.iter()) {
            let core_steps = rt
                .block_on(run_core_layout_steps(case))
                .unwrap_or_else(|e| panic!("{} core steps failed: {e}", case.name));
            let mut unused_tiers = (0usize, 0usize);
            assert_case_three_way(case, app, &snapshots, &core_steps, &mut unused_tiers);
            results.push(injected_two_factor_fault(candidate));
        }
        results
    });

    let elapsed = shrink_started.elapsed();
    let formatted = format_shrink_report(&report);
    eprintln!("{formatted}");
    eprintln!(
        "real_harness_shrink timing: rounds={}, native_compile_batches={}, candidates_evaluated={}, serial_candidate_compiles_if_unbatched={}, elapsed={:.2}s",
        report.rounds.len(),
        compile_batches,
        candidates_compiled,
        candidates_compiled,
        elapsed.as_secs_f64()
    );
    assert!(
        report.minimal_nodes() <= 3,
        "expected <=3 nodes, got {}:\n{formatted}",
        report.minimal_nodes()
    );
    assert!(
        report.rounds.len() <= 8,
        "expected few shrink rounds, got {}:\n{formatted}",
        report.rounds.len()
    );
    assert!(compile_batches <= report.rounds.len() + 1);
    assert!(
        compile_batches * 4 < candidates_compiled || candidates_compiled < 8,
        "batching should avoid one compile per candidate"
    );
    assert!(injected_two_factor_fault(&report.minimal).is_some());
}
