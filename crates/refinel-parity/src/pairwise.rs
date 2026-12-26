//! Deterministic 2-factor covering-array generator for `.rfl` layout/state
//! parity testing.
//!
//! It covers all valid pairs across five factors without a Cartesian product
//! explosion. The minimum size is bounded by the largest 2-factor product
//! (`ContainerFactor` 6 × `SizingFactor` 5 = 30); a deterministic local search
//! finds a covering array close to that lower bound.

use crate::TraceStep;
use crate::layout::{DEFAULT_VIEWPORT_HEIGHT, DEFAULT_VIEWPORT_WIDTH, LayoutApp};
use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContainerFactor {
    VStack,
    HStack,
    ZStack,
    Grid2Col,
    ScrollVerticalBounded,
    ScrollHorizontalBounded,
}

impl ContainerFactor {
    pub const ALL: [Self; 6] = [
        Self::VStack,
        Self::HStack,
        Self::ZStack,
        Self::Grid2Col,
        Self::ScrollVerticalBounded,
        Self::ScrollHorizontalBounded,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::VStack => "vstack",
            Self::HStack => "hstack",
            Self::ZStack => "zstack",
            Self::Grid2Col => "grid2col",
            Self::ScrollVerticalBounded => "scroll_v",
            Self::ScrollHorizontalBounded => "scroll_h",
        }
    }

    fn is_horizontal(self) -> bool {
        matches!(self, Self::HStack | Self::ScrollHorizontalBounded)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SizingFactor {
    FixedPx,
    Fill,
    FlexWeight,
    Percent50,
    MinMaxClamped,
}

impl SizingFactor {
    pub const ALL: [Self; 5] = [
        Self::FixedPx,
        Self::Fill,
        Self::FlexWeight,
        Self::Percent50,
        Self::MinMaxClamped,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FixedPx => "fixed",
            Self::Fill => "fill",
            Self::FlexWeight => "flex",
            Self::Percent50 => "pct50",
            Self::MinMaxClamped => "minmax",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FlowFactor {
    Direct,
    IfBranchToggle,
    ForKeyedLoop,
}

impl FlowFactor {
    pub const ALL: [Self; 3] = [Self::Direct, Self::IfBranchToggle, Self::ForKeyedLoop];

    pub fn name(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::IfBranchToggle => "if",
            Self::ForKeyedLoop => "for",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SurfaceFactor {
    Plain,
    PaddingAndMargin,
    ClipBorderRadius,
    ClipAndShadow,
}

impl SurfaceFactor {
    pub const ALL: [Self; 4] = [
        Self::Plain,
        Self::PaddingAndMargin,
        Self::ClipBorderRadius,
        Self::ClipAndShadow,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::PaddingAndMargin => "padmargin",
            Self::ClipBorderRadius => "clipradius",
            Self::ClipAndShadow => "clipshadow",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LeafFactor {
    FixedBox,
    AhemText,
    ButtonAndToggle,
    ForOrDirectTextField,
}

impl LeafFactor {
    pub const ALL: [Self; 4] = [
        Self::FixedBox,
        Self::AhemText,
        Self::ButtonAndToggle,
        Self::ForOrDirectTextField,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FixedBox => "box",
            Self::AhemText => "ahem",
            Self::ButtonAndToggle => "btn_toggle",
            Self::ForOrDirectTextField => "textfield",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairwiseAssignment {
    pub container: ContainerFactor,
    pub sizing: SizingFactor,
    pub flow: FlowFactor,
    pub surface: SurfaceFactor,
    pub leaf: LeafFactor,
}

#[derive(Debug, Clone)]
pub struct PairwiseCase {
    pub name: String,
    pub assignment: PairwiseAssignment,
    pub rfl: String,
    pub steps: Vec<TraceStep>,
}

impl PairwiseCase {
    pub fn to_layout_app(&self) -> LayoutApp {
        LayoutApp {
            name: self.name.clone(),
            rfl: self.rfl.clone(),
            steps: self.steps.clone(),
        }
    }
}

/// One valid two-factor pair `(f1, v1, f2, v2)` with `f1 < f2`.
pub type FactorPair = (usize, usize, usize, usize);

fn pair_counts() -> [usize; 5] {
    [
        ContainerFactor::ALL.len(),
        SizingFactor::ALL.len(),
        FlowFactor::ALL.len(),
        SurfaceFactor::ALL.len(),
        LeafFactor::ALL.len(),
    ]
}

/// Returns whether a two-factor value combination is admissible.
///
/// The template generator gives every bounded-scroll and flex combination a
/// valid finite size (`:height 220` / `:width 360 :height 140` and bounded
/// inner stacks), so nested unbounded scroll and invalid flex parents never
/// enter the covering array. Interactive leaves are always siblings, never
/// nested inside a button.
pub fn pair_is_valid(factor_a: usize, value_a: usize, factor_b: usize, value_b: usize) -> bool {
    let counts = pair_counts();
    if factor_a >= counts.len()
        || factor_b >= counts.len()
        || value_a >= counts[factor_a]
        || value_b >= counts[factor_b]
        || factor_a == factor_b
    {
        return false;
    }
    true
}

pub fn valid_factor_pairs() -> Vec<FactorPair> {
    let counts = pair_counts();
    let mut out = Vec::new();
    for a in 0..counts.len() {
        for b in (a + 1)..counts.len() {
            for va in 0..counts[a] {
                for vb in 0..counts[b] {
                    if pair_is_valid(a, va, b, vb) {
                        out.push((a, va, b, vb));
                    }
                }
            }
        }
    }
    out
}

fn lcg_next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 16
}

fn all_pairs_covered(rows: &[[usize; 5]], valid_pairs: &[FactorPair]) -> bool {
    valid_pairs
        .iter()
        .all(|&(fa, va, fb, vb)| rows.iter().any(|row| row[fa] == va && row[fb] == vb))
}

fn uncovered_count(rows: &[[usize; 5]], valid_pairs: &[FactorPair]) -> usize {
    valid_pairs
        .iter()
        .filter(|&&(fa, va, fb, vb)| !rows.iter().any(|row| row[fa] == va && row[fb] == vb))
        .count()
}

fn try_build_rows(seed: u64) -> Vec<[usize; 5]> {
    let counts = pair_counts();
    let valid_pairs = valid_factor_pairs();
    let mut rows = Vec::with_capacity(30);
    // The 6 x 5 Container x Sizing grid is a hard lower bound, so anchor rows
    // on every combination and optimize the remaining three factors.
    for c in 0..counts[0] {
        for s in 0..counts[1] {
            let mut state = seed
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add((c * 31 + s) as u64 + 1);
            let mut row = [0usize; 5];
            row[0] = c;
            row[1] = s;
            row[2] = (lcg_next(&mut state) as usize) % counts[2];
            row[3] = (lcg_next(&mut state) as usize) % counts[3];
            row[4] = (lcg_next(&mut state) as usize) % counts[4];
            rows.push(row);
        }
    }

    let mut best_uncovered = uncovered_count(&rows, &valid_pairs);
    for _ in 0..600 {
        let mut improved = false;
        for row_idx in 0..rows.len() {
            for factor in 2..5 {
                let original = rows[row_idx][factor];
                let mut best_value = original;
                let mut best_local = best_uncovered;
                for alt in 0..counts[factor] {
                    if alt == original {
                        continue;
                    }
                    rows[row_idx][factor] = alt;
                    let uncovered = uncovered_count(&rows, &valid_pairs);
                    if uncovered < best_local {
                        best_local = uncovered;
                        best_value = alt;
                    }
                }
                rows[row_idx][factor] = best_value;
                if best_local < best_uncovered {
                    best_uncovered = best_local;
                    improved = true;
                }
                if best_uncovered == 0 {
                    return rows;
                }
            }
        }
        if !improved {
            // Deterministic perturbation to escape a local minimum.
            let mut state = seed
                .wrapping_mul(0xD1B5_4A32_D192_ED03)
                .wrapping_add(rows.len() as u64 + best_uncovered as u64 + 1);
            let row_idx = (lcg_next(&mut state) as usize) % rows.len();
            let factor = 2 + (lcg_next(&mut state) as usize) % 3;
            rows[row_idx][factor] = (lcg_next(&mut state) as usize) % counts[factor];
            best_uncovered = uncovered_count(&rows, &valid_pairs);
        }
    }

    // If the 30-row local search still has holes, append greedy rows.
    while best_uncovered > 0 {
        let mut best_row = [0usize; 5];
        let mut best_score = usize::MAX;
        for c in 0..counts[0] {
            for s in 0..counts[1] {
                for f in 0..counts[2] {
                    for su in 0..counts[3] {
                        for l in 0..counts[4] {
                            let row = [c, s, f, su, l];
                            let mut candidate_rows = rows.clone();
                            candidate_rows.push(row);
                            let score = uncovered_count(&candidate_rows, &valid_pairs);
                            if score < best_score {
                                best_score = score;
                                best_row = row;
                            }
                        }
                    }
                }
            }
        }
        if best_score >= best_uncovered {
            break;
        }
        rows.push(best_row);
        best_uncovered = best_score;
    }
    rows
}

fn generate_covering_rows() -> Vec<[usize; 5]> {
    let valid_pairs = valid_factor_pairs();
    let mut best: Option<Vec<[usize; 5]>> = None;
    for seed in 0..12u64 {
        let rows = try_build_rows(seed);
        let covered = all_pairs_covered(&rows, &valid_pairs);
        let better = match &best {
            None => true,
            Some(current) => {
                if covered && !all_pairs_covered(current, &valid_pairs) {
                    true
                } else if covered == all_pairs_covered(current, &valid_pairs) {
                    rows.len() < current.len()
                } else {
                    false
                }
            }
        };
        if better {
            best = Some(rows);
        }
        if covered && best.as_ref().is_some_and(|b| b.len() <= 30) {
            break;
        }
    }
    let mut rows = best.unwrap_or_default();
    // Keep deterministic output order.
    rows.sort();
    rows
}

fn assignment_from_row(row: [usize; 5]) -> PairwiseAssignment {
    PairwiseAssignment {
        container: ContainerFactor::ALL[row[0]],
        sizing: SizingFactor::ALL[row[1]],
        flow: FlowFactor::ALL[row[2]],
        surface: SurfaceFactor::ALL[row[3]],
        leaf: LeafFactor::ALL[row[4]],
    }
}

fn container_header(container: ContainerFactor) -> (&'static str, &'static str) {
    match container {
        ContainerFactor::VStack => (
            "vstack",
            ":width 360 :height 260 :gap 6 :align :top-leading",
        ),
        ContainerFactor::HStack => ("hstack", ":width 360 :height 220 :gap 6 :align :center"),
        ContainerFactor::ZStack => ("zstack", ":width 360 :height 260 :align :center"),
        ContainerFactor::Grid2Col => (
            "grid",
            ":width 680 :height 260 :columns 2 :column-gap 8 :row-gap 8",
        ),
        ContainerFactor::ScrollVerticalBounded => {
            ("vstack", ":scroll :vertical :width 340 :height 220 :gap 6")
        }
        ContainerFactor::ScrollHorizontalBounded => (
            "hstack",
            ":scroll :horizontal :width 360 :height 140 :gap 6",
        ),
    }
}

fn surface_props(surface: SurfaceFactor) -> &'static str {
    match surface {
        SurfaceFactor::Plain => "",
        SurfaceFactor::PaddingAndMargin => ":padding 12 :margin 8 :bg \"#f8fafc\"",
        SurfaceFactor::ClipBorderRadius => {
            ":clip true :radius 12 :border 2 :border-color \"#94a3b8\" :padding 10 :bg \"#f1f5f9\""
        }
        SurfaceFactor::ClipAndShadow => {
            ":clip true :shadow 60 :shadow-color \"#000000\" :shadow-blur 10 :shadow-y 4 :radius 12 :bg \"#fef3c7\""
        }
    }
}

fn render_leaf(leaf: LeafFactor, loop_item: bool) -> String {
    let extra = if loop_item { " :a11y-label item" } else { "" };
    match leaf {
        LeafFactor::FixedBox => {
            format!("(box :id \"leaf_box\" :width 80 :height 24 :bg \"#ef4444\"{extra})")
        }
        LeafFactor::AhemText => {
            format!(
                "(text :id \"leaf_text\" :value \"ABCD\" :font \"RefinelAhem\" :size 14 :color \"#111111\"{extra})"
            )
        }
        LeafFactor::ButtonAndToggle => {
            format!(
                "(hstack :id \"leaf_row\" :gap 6 :align :center :width 156 :height 28{extra}\n\
             (button :id \"leaf_btn\" :label \"Go\" :font \"RefinelAhem\" :size 12 :color \"#ffffff\" :bg \"#3b82f6\" :width 64 :height 24 :padding 0 :on-tap (call pair_bump))\n\
             (toggle :id \"leaf_toggle\" :label \"T\" :bind pair_toggle :height 24))"
            )
        }
        LeafFactor::ForOrDirectTextField => {
            format!(
                "(text-field :id \"leaf_field\" :bind pair_text :placeholder \"Type\" :width 132 :height 24{extra})"
            )
        }
    }
}

fn render_flow(flow: FlowFactor, leaf: LeafFactor) -> String {
    let leaf_src = render_leaf(leaf, flow == FlowFactor::ForKeyedLoop);
    match flow {
        FlowFactor::Direct => leaf_src,
        FlowFactor::IfBranchToggle => format!(
            "(if :id \"flow_if\" flow_flag\n{leaf_src}\n(box :id \"flow_fallback\" :width 60 :height 24 :bg \"#94a3b8\"))"
        ),
        FlowFactor::ForKeyedLoop => {
            format!("(for :id \"flow_for\" [item pair_items] :key item\n{leaf_src})")
        }
    }
}

fn render_sized_node(
    sizing: SizingFactor,
    container: ContainerFactor,
    flow: FlowFactor,
    leaf: LeafFactor,
) -> String {
    let flow_src = render_flow(flow, leaf);
    match sizing {
        SizingFactor::FixedPx => {
            format!("(vstack :id \"sized\" :width 156 :height 96 :gap 2\n{flow_src})")
        }
        SizingFactor::Fill => {
            if container.is_horizontal() {
                format!("(vstack :id \"sized\" :width 150 :height :fill :gap 2\n{flow_src})")
            } else {
                format!("(vstack :id \"sized\" :width :fill :height 96 :gap 2\n{flow_src})")
            }
        }
        SizingFactor::FlexWeight => format!(
            "(vstack :id \"sized\" :flex 1 {}\n{flow_src})",
            if container.is_horizontal() {
                ":height :fill"
            } else {
                ":width :fill"
            }
        ),
        SizingFactor::Percent50 => {
            format!("(vstack :id \"sized\" :width 50% :height 50% :gap 2\n{flow_src})")
        }
        SizingFactor::MinMaxClamped => format!(
            "(vstack :id \"sized\" :width 80 :min-width 170 :max-width 220 :height 20 :min-height 96 :max-height 140 :gap 2\n{flow_src})"
        ),
    }
}

fn render_host(assignment: PairwiseAssignment) -> String {
    let (tag, base) = container_header(assignment.container);
    let surface = surface_props(assignment.surface);
    let sized = render_sized_node(
        assignment.sizing,
        assignment.container,
        assignment.flow,
        assignment.leaf,
    );
    let needs_percent_bounds = assignment.sizing == SizingFactor::Percent50
        && assignment.container == ContainerFactor::Grid2Col;
    let needs_bounded_flex_parent = assignment.sizing == SizingFactor::FlexWeight
        && !matches!(
            assignment.container,
            ContainerFactor::VStack | ContainerFactor::HStack
        );
    let inner = if needs_percent_bounds {
        // Grid cells have an auto-height row, so give percentage children a
        // bounded nested parent inside the cell (valid size assignment).
        format!("(vstack :id \"percent_bounds\" :width 320 :height 120 :gap 4\n{sized})")
    } else if needs_bounded_flex_parent {
        match assignment.container {
            ContainerFactor::ScrollVerticalBounded => {
                format!("(vstack :id \"flex_bounds\" :width 280 :height 160 :gap 4\n{sized})")
            }
            ContainerFactor::ScrollHorizontalBounded => {
                format!("(hstack :id \"flex_bounds\" :width 280 :height 100 :gap 4\n{sized})")
            }
            _ => {
                format!("(vstack :id \"flex_bounds\" :width 280 :height 180 :gap 4\n{sized})")
            }
        }
    } else {
        sized
    };
    let attrs = if surface.is_empty() {
        base.to_string()
    } else {
        format!("{base} {surface}")
    };
    format!("({tag} :id \"host\" {attrs}\n{inner})")
}

fn render_case_rfl(idx: usize, assignment: PairwiseAssignment) -> String {
    let app_name = format!("Pair{idx:02}");
    let screen_name = format!("{app_name}Home");
    let host = render_host(assignment);
    let flow_tap = if assignment.flow == FlowFactor::IfBranchToggle {
        "(button :id \"flow_tap_btn\" :label \"Flip\" :font \"RefinelAhem\" :size 12 :color \"#ffffff\" :bg \"#3b82f6\" :width 120 :height 28 :padding 0 :on-tap (call pair_toggle_flow))\n"
    } else {
        ""
    };
    format!(
        "(app {app_name}\n\
         \x20 (state flow_flag :bool true)\n\
         \x20 (state pair_toggle :bool false)\n\
         \x20 (state pair_text :string \"init\")\n\
         \x20 (state pair_count :int 0)\n\
         \x20 (state pair_items (list :string) [\"A\" \"B\"])\n\
         \x20 (action pair_toggle_flow [] (set! flow_flag (not flow_flag)))\n\
         \x20 (action pair_bump [] (set! pair_count (+ pair_count 1)))\n\
         \x20 (screen {screen_name}\n\
         \x20   (view\n\
         \x20     (vstack :id \"root\" :ignores-safe-area true :width :fill :height :fill :padding 12 :gap 8 :align :center :bg \"#ffffff\"\n\
         \x20       {flow_tap}{host}\n\
         \x20       (text :id \"pair_text_display\" :value pair_text :font \"RefinelAhem\" :size 12 :color \"#111111\")))))"
    )
}

fn case_steps(flow: FlowFactor, leaf: LeafFactor) -> Vec<TraceStep> {
    let suffix = if flow == FlowFactor::ForKeyedLoop {
        "#A"
    } else {
        ""
    };
    let leaf_interactions = |steps: &mut Vec<TraceStep>| match leaf {
        LeafFactor::ButtonAndToggle => {
            steps.push(TraceStep::Tap {
                node_id: format!("leaf_btn{suffix}"),
            });
            steps.push(TraceStep::ToggleControl {
                node_id: format!("leaf_toggle{suffix}"),
            });
        }
        LeafFactor::ForOrDirectTextField => {
            steps.push(TraceStep::InputText {
                node_id: format!("leaf_field{suffix}"),
                value: "hello".to_string(),
            });
        }
        LeafFactor::FixedBox | LeafFactor::AhemText => {}
    };
    let mut steps = vec![TraceStep::InspectState];
    match flow {
        FlowFactor::IfBranchToggle => {
            leaf_interactions(&mut steps);
            steps.push(TraceStep::InspectState);
            steps.push(TraceStep::Tap {
                node_id: "flow_tap_btn".to_string(),
            });
            steps.push(TraceStep::InspectState);
            steps.push(TraceStep::Tap {
                node_id: "flow_tap_btn".to_string(),
            });
            steps.push(TraceStep::InspectState);
        }
        FlowFactor::Direct | FlowFactor::ForKeyedLoop => {
            leaf_interactions(&mut steps);
            steps.push(TraceStep::InspectState);
        }
    }
    steps
}

/// Deterministically generates the complete pairwise covering suite.
pub fn generate_pairwise_cases() -> Vec<PairwiseCase> {
    let rows = generate_covering_rows();
    rows.into_iter()
        .enumerate()
        .map(|(idx, row)| {
            let assignment = assignment_from_row(row);
            let name = format!(
                "pw_{idx:02}_c{}_s{}_f{}_su{}_l{}",
                assignment.container.name(),
                assignment.sizing.name(),
                assignment.flow.name(),
                assignment.surface.name(),
                assignment.leaf.name()
            );
            let rfl = render_case_rfl(idx, assignment);
            let steps = case_steps(assignment.flow, assignment.leaf);
            PairwiseCase {
                name,
                assignment,
                rfl,
                steps,
            }
        })
        .collect()
}

/// Lists every valid two-factor pair not covered by the given cases.
pub fn uncovered_pairs(cases: &[PairwiseCase]) -> Vec<FactorPair> {
    let assignments: Vec<PairwiseAssignment> = cases.iter().map(|c| c.assignment).collect();
    let mut rows = Vec::with_capacity(assignments.len());
    for a in &assignments {
        let c = ContainerFactor::ALL
            .iter()
            .position(|v| v == &a.container)
            .unwrap();
        let s = SizingFactor::ALL
            .iter()
            .position(|v| v == &a.sizing)
            .unwrap();
        let f = FlowFactor::ALL.iter().position(|v| v == &a.flow).unwrap();
        let su = SurfaceFactor::ALL
            .iter()
            .position(|v| v == &a.surface)
            .unwrap();
        let l = LeafFactor::ALL.iter().position(|v| v == &a.leaf).unwrap();
        rows.push([c, s, f, su, l]);
    }
    valid_factor_pairs()
        .into_iter()
        .filter(|&(fa, va, fb, vb)| !rows.iter().any(|row| row[fa] == va && row[fb] == vb))
        .collect()
}

/// Convenience viewport constants for generated pairwise cases.
pub const PAIRWISE_VIEWPORT_WIDTH: f64 = DEFAULT_VIEWPORT_WIDTH;
pub const PAIRWISE_VIEWPORT_HEIGHT: f64 = DEFAULT_VIEWPORT_HEIGHT;

/// Formats a compact human-readable summary of the generated covering array.
pub fn pairwise_summary(cases: &[PairwiseCase]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "pairwise covering array: {} cases, {} valid 2-factor pairs",
        cases.len(),
        valid_factor_pairs().len()
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use refinel_core::{TargetId, parse_app, verify_app_for_target};

    #[test]
    fn pairwise_cases_cover_every_valid_two_factor_pair() {
        let cases = generate_pairwise_cases();
        assert!(
            (20..=32).contains(&cases.len()),
            "covering array should stay between 20 and 32 cases, got {}",
            cases.len()
        );
        let uncovered = uncovered_pairs(&cases);
        assert!(
            uncovered.is_empty(),
            "uncovered valid 2-factor pairs: {uncovered:?}"
        );
        assert!(
            cases
                .iter()
                .any(|c| { c.assignment.surface == SurfaceFactor::ClipAndShadow })
        );
        assert!(cases.iter().any(|c| {
            c.assignment.flow == FlowFactor::ForKeyedLoop
                && c.assignment.leaf == LeafFactor::ForOrDirectTextField
        }));
        assert!(
            cases
                .iter()
                .any(|c| { c.assignment.sizing == SizingFactor::Percent50 })
        );
        assert!(cases.iter().any(|c| {
            matches!(
                c.assignment.container,
                ContainerFactor::ScrollVerticalBounded | ContainerFactor::ScrollHorizontalBounded
            ) && c.assignment.sizing == SizingFactor::FlexWeight
        }));
        eprintln!("{}", pairwise_summary(&cases));
    }

    #[test]
    fn pairwise_cases_all_verify_for_all_targets() {
        let cases = generate_pairwise_cases();
        for case in &cases {
            let app = parse_app(&case.rfl)
                .unwrap_or_else(|e| panic!("{} parse failed: {e:?}\n{}", case.name, case.rfl));
            for target in [None, Some(TargetId::SwiftUi), Some(TargetId::Compose)] {
                let report = verify_app_for_target(&case.rfl, &app, target);
                assert!(
                    report.valid,
                    "{} failed verification for {target:?}: {:?}\n{}",
                    case.name, report.diagnostics, case.rfl
                );
            }
            assert!(!case.steps.is_empty());
        }
    }
}
