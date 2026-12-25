use refinel_core::ast::{LiteralValue, VIEWPORT_WIDTH_VAR};
use refinel_core::document::{ExprSpec, NodeStateSpec, PropValueSpec};
use refinel_core::{RenderNodeState, RewriteOp, SExpr, SExprKind, parse_sexpr};
use std::collections::BTreeMap;

pub const VIEWPORT_MIN_BP: f64 = 240.0;
pub const VIEWPORT_MAX_BP: f64 = 2400.0;
pub const COMPACT_BP: f64 = 600.0;
pub const WIDE_BP: f64 = 960.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakpointOp {
    AtLeast,
    Above,
    Below,
    AtMost,
}

impl BreakpointOp {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::AtLeast => ">=",
            Self::Above => ">",
            Self::Below => "<",
            Self::AtMost => "<=",
        }
    }

    pub fn is_upper_bound(self) -> bool {
        matches!(self, Self::Below | Self::AtMost)
    }

    pub fn is_lower_bound(self) -> bool {
        matches!(self, Self::AtLeast | Self::Above)
    }

    pub fn flipped_direction(self) -> Self {
        match self {
            Self::AtLeast | Self::Above => Self::Below,
            Self::Below | Self::AtMost => Self::AtLeast,
        }
    }

    pub fn label_ja(self) -> &'static str {
        match self {
            Self::AtLeast => "以上",
            Self::Above => "超",
            Self::Below => "未満",
            Self::AtMost => "以下",
        }
    }

    pub fn matches(self, viewport_width: f64, threshold: f64) -> bool {
        match self {
            Self::AtLeast => viewport_width >= threshold,
            Self::Above => viewport_width > threshold,
            Self::Below => viewport_width < threshold,
            Self::AtMost => viewport_width <= threshold,
        }
    }
}

/// Screen-width condition used by responsive `NodeState` overrides (`(when :name cond ...)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewportCondition {
    Below {
        width: f64,
        inclusive: bool,
    },
    Between {
        min: f64,
        min_exclusive: bool,
        max: f64,
        max_inclusive: bool,
    },
    AtLeast {
        width: f64,
        exclusive: bool,
    },
}

impl ViewportCondition {
    pub const fn below(width: f64) -> Self {
        Self::Below {
            width,
            inclusive: false,
        }
    }

    pub const fn between(min: f64, max: f64) -> Self {
        Self::Between {
            min,
            min_exclusive: false,
            max,
            max_inclusive: false,
        }
    }

    pub const fn at_least(width: f64) -> Self {
        Self::AtLeast {
            width,
            exclusive: false,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let form = parse_sexpr(raw).ok()?;
        Self::from_sexpr(&form)
    }

    fn from_sexpr(sexpr: &SExpr) -> Option<Self> {
        if let Some((op, width)) = parse_viewport_width_cmp(sexpr) {
            return Some(match op {
                BreakpointOp::Below => Self::Below {
                    width,
                    inclusive: false,
                },
                BreakpointOp::AtMost => Self::Below {
                    width,
                    inclusive: true,
                },
                BreakpointOp::AtLeast => Self::AtLeast {
                    width,
                    exclusive: false,
                },
                BreakpointOp::Above => Self::AtLeast {
                    width,
                    exclusive: true,
                },
            });
        }
        let SExprKind::List(items) = &sexpr.kind else {
            return None;
        };
        if items.len() != 3 {
            return None;
        }
        if !matches!(&items[0].kind, SExprKind::Symbol(s) if s == "and") {
            return None;
        }
        let a = parse_viewport_width_cmp(&items[1])?;
        let b = parse_viewport_width_cmp(&items[2])?;
        let (low_op, min, high_op, max) = if a.0.is_lower_bound() && b.0.is_upper_bound() {
            (a.0, a.1, b.0, b.1)
        } else if b.0.is_lower_bound() && a.0.is_upper_bound() {
            (b.0, b.1, a.0, a.1)
        } else {
            return None;
        };
        if min >= max {
            return None;
        }
        Some(Self::Between {
            min,
            min_exclusive: low_op == BreakpointOp::Above,
            max,
            max_inclusive: high_op == BreakpointOp::AtMost,
        })
    }

    pub fn mode_index(self) -> usize {
        match self {
            Self::Below { .. } => 0,
            Self::Between { .. } => 1,
            Self::AtLeast { .. } => 2,
        }
    }

    pub fn with_mode(self, mode_idx: usize) -> Self {
        let anchor = match self {
            Self::Below { width, .. } | Self::AtLeast { width, .. } => width,
            Self::Between { min, .. } => min,
        };
        match mode_idx {
            0 => Self::below(clamp_breakpoint(anchor)),
            1 => {
                let lo = clamp_breakpoint(anchor.min(VIEWPORT_MAX_BP - 120.0));
                let hi = match self {
                    Self::Between { max, .. } => clamp_breakpoint(max.max(lo + 40.0)),
                    _ => clamp_breakpoint((lo + 360.0).max(WIDE_BP)),
                };
                Self::between(lo, hi)
            }
            _ => Self::at_least(clamp_breakpoint(anchor)),
        }
    }

    pub fn to_expr_spec(self) -> ExprSpec {
        match self {
            Self::Below { width, inclusive } => viewport_cmp_expr(
                if inclusive {
                    BreakpointOp::AtMost
                } else {
                    BreakpointOp::Below
                },
                width,
            ),
            Self::AtLeast { width, exclusive } => viewport_cmp_expr(
                if exclusive {
                    BreakpointOp::Above
                } else {
                    BreakpointOp::AtLeast
                },
                width,
            ),
            Self::Between {
                min,
                min_exclusive,
                max,
                max_inclusive,
            } => {
                let lo = clamp_breakpoint(min);
                let hi = clamp_breakpoint(max.max(lo + 1.0));
                let low_op = if min_exclusive {
                    BreakpointOp::Above
                } else {
                    BreakpointOp::AtLeast
                };
                let high_op = if max_inclusive {
                    BreakpointOp::AtMost
                } else {
                    BreakpointOp::Below
                };
                ExprSpec::Binary {
                    op: "and".to_string(),
                    left: Box::new(viewport_cmp_expr(low_op, lo)),
                    right: Box::new(viewport_cmp_expr(high_op, hi)),
                }
            }
        }
    }

    /// Representative viewport width guaranteed to satisfy this condition, used to keep
    /// the Studio canvas synchronized with the selected responsive state tab.
    pub fn representative_viewport_width(self) -> f64 {
        match self {
            Self::Below { width, inclusive } => {
                let ceiling = if inclusive { width } else { width - 1.0 };
                if (width - COMPACT_BP).abs() < 1.0 {
                    390.0
                } else {
                    (width - 80.0).clamp(320.0, ceiling.max(240.0)).round()
                }
            }
            Self::Between { min, max, .. } => ((min + max) * 0.5).round().clamp(320.0, 1440.0),
            Self::AtLeast { width, exclusive } => {
                let floor = if exclusive { width + 1.0 } else { width };
                (width + 80.0).max(floor).clamp(320.0, 1440.0).round()
            }
        }
    }

    pub fn summary_ja(self) -> String {
        match self {
            Self::Below { width, inclusive } => format!(
                "{}pt {}",
                width.round() as i64,
                if inclusive { "以下" } else { "未満" }
            ),
            Self::Between { min, max, .. } => {
                format!("{}〜{}pt", min.round() as i64, max.round() as i64)
            }
            Self::AtLeast { width, exclusive } => format!(
                "{}pt {}",
                width.round() as i64,
                if exclusive { "超" } else { "以上" }
            ),
        }
    }

    /// Returns a human-readable Japanese label that reflects the actual condition rather
    /// than displaying a misleading preset name if the user changed the direction/bounds.
    pub fn display_label_ja(self, state_name: &str) -> String {
        let clean = state_name
            .trim()
            .trim_start_matches(':')
            .trim_start_matches("state/")
            .to_ascii_lowercase();
        match (clean.as_str(), self) {
            ("compact" | "mobile" | "narrow" | "screen-compact", Self::Below { .. }) => {
                "狭い画面".to_string()
            }
            ("medium" | "tablet" | "screen-medium", Self::Between { .. }) => "中画面".to_string(),
            ("wide" | "desktop" | "large" | "screen-wide", Self::AtLeast { .. }) => {
                "広い画面".to_string()
            }
            _ => self.summary_ja(),
        }
    }
}

pub struct ResponsiveStatePreset {
    pub id: &'static str,
    pub fallback_id: &'static str,
    pub label_ja: &'static str,
    pub condition: ViewportCondition,
}

pub const RESPONSIVE_STATE_PRESETS: &[ResponsiveStatePreset] = &[
    ResponsiveStatePreset {
        id: "compact",
        fallback_id: "screen-compact",
        label_ja: "狭い画面",
        condition: ViewportCondition::below(COMPACT_BP),
    },
    ResponsiveStatePreset {
        id: "medium",
        fallback_id: "screen-medium",
        label_ja: "中画面",
        condition: ViewportCondition::between(COMPACT_BP, WIDE_BP),
    },
    ResponsiveStatePreset {
        id: "wide",
        fallback_id: "screen-wide",
        label_ja: "広い画面",
        condition: ViewportCondition::at_least(WIDE_BP),
    },
];

/// Finds an existing viewport-responsive state matching a preset, ignoring non-viewport
/// states that happen to share the same name (e.g. a density `:compact` state).
pub fn find_matching_responsive_state<'a>(
    states: &'a [RenderNodeState],
    preset: &ResponsiveStatePreset,
) -> Option<&'a RenderNodeState> {
    states.iter().find(|st| {
        (st.name == preset.id || st.name == preset.fallback_id)
            && ViewportCondition::parse(&st.condition_source).is_some()
    })
}

/// Picks a non-colliding state ID when creating a new responsive state from a preset.
pub fn target_id_for_responsive_preset(
    states: &[RenderNodeState],
    preset: &ResponsiveStatePreset,
) -> String {
    let collides_non_viewport = states
        .iter()
        .any(|st| st.name == preset.id && ViewportCondition::parse(&st.condition_source).is_none());
    if collides_non_viewport {
        preset.fallback_id.to_string()
    } else {
        preset.id.to_string()
    }
}

pub fn build_upsert_responsive_state_op(
    node_id: &str,
    state_name: &str,
    condition: ViewportCondition,
) -> RewriteOp {
    RewriteOp::UpsertNodeState {
        node_id: node_id.to_string(),
        state: NodeStateSpec {
            name: state_name.to_string(),
            when: condition.to_expr_spec(),
            props: BTreeMap::new(),
        },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResponsiveNumericTier {
    pub op: BreakpointOp,
    pub width: f64,
    pub value: f64,
}

/// Editable model for a viewport-width conditional property expression such as
/// `(if (>= viewport-width 960) 3 (if (>= viewport-width 640) 2 1))`.
#[derive(Debug, Clone, PartialEq)]
pub struct ResponsiveNumericRule {
    pub tiers: Vec<ResponsiveNumericTier>,
    pub fallback: f64,
}

impl ResponsiveNumericRule {
    pub fn parse(raw: &str) -> Option<Self> {
        let form = parse_sexpr(raw).ok()?;
        let mut tiers = Vec::new();
        let fallback = parse_if_chain(&form, &mut tiers)?;
        if tiers.is_empty() {
            return None;
        }
        Some(Self { tiers, fallback })
    }

    pub fn active_tier_index(&self, viewport_width: f64) -> Option<usize> {
        self.tiers
            .iter()
            .position(|tier| tier.op.matches(viewport_width, tier.width))
    }

    /// Normalizes tier order so higher thresholds come first for `>=`/`>` chains and lower
    /// thresholds come first for `<`/`<=` chains, preventing shadowed/unreachable tiers.
    pub fn normalized(&self) -> Self {
        let mut next = self.clone();
        if next.tiers.len() <= 1 {
            return next;
        }
        let all_lower = next.tiers.iter().all(|t| t.op.is_lower_bound());
        let all_upper = next.tiers.iter().all(|t| t.op.is_upper_bound());
        if all_lower {
            next.tiers.sort_by(|a, b| {
                b.width
                    .partial_cmp(&a.width)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        } else if all_upper {
            next.tiers.sort_by(|a, b| {
                a.width
                    .partial_cmp(&b.width)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        next
    }

    /// Flips all tiers together between `>=` and `<` and re-sorts so the chain stays valid.
    pub fn with_toggled_direction(&self) -> Self {
        let target_op = self
            .tiers
            .first()
            .map(|t| t.op.flipped_direction())
            .unwrap_or(BreakpointOp::AtLeast);
        let mut next = self.clone();
        for tier in &mut next.tiers {
            tier.op = target_op;
        }
        next.normalized()
    }

    pub fn to_rewrite_op(&self, node_id: &str, prop: &str) -> RewriteOp {
        let norm = self.normalized();
        if norm.tiers.is_empty() {
            return RewriteOp::SetNodePropLiteral {
                node_id: node_id.to_string(),
                prop: prop.to_string(),
                value: number_to_literal(prop, norm.fallback),
            };
        }
        let mut expr = number_to_expr(prop, norm.fallback);
        for tier in norm.tiers.iter().rev() {
            expr = ExprSpec::If {
                cond: Box::new(viewport_cmp_expr(tier.op, tier.width)),
                then_expr: Box::new(number_to_expr(prop, tier.value)),
                else_expr: Box::new(expr),
            };
        }
        RewriteOp::SetNodePropValue {
            node_id: node_id.to_string(),
            prop: prop.to_string(),
            value: PropValueSpec::Expr(expr),
        }
    }

    pub fn with_added_tier(&self, prop: &str) -> Self {
        let mut next = self.normalized();
        let op = next
            .tiers
            .first()
            .map(|t| t.op)
            .unwrap_or(BreakpointOp::AtLeast);
        let candidates = [WIDE_BP, COMPACT_BP, 1280.0, 480.0, 768.0, 360.0];
        let new_width = candidates
            .into_iter()
            .find(|&cand| next.tiers.iter().all(|t| (t.width - cand).abs() >= 16.0))
            .unwrap_or_else(|| {
                let last = next.tiers.last().map(|t| t.width).unwrap_or(COMPACT_BP);
                if op.is_lower_bound() {
                    clamp_breakpoint(last - 120.0)
                } else {
                    clamp_breakpoint(last + 120.0)
                }
            });
        let new_val = if prop == "columns" {
            let base = next
                .tiers
                .last()
                .map(|t| t.value)
                .unwrap_or(self.fallback + 1.0);
            ((base + self.fallback) * 0.5).round().clamp(1.0, 12.0)
        } else {
            next.fallback
        };
        next.tiers.push(ResponsiveNumericTier {
            op,
            width: new_width,
            value: new_val,
        });
        next.normalized()
    }

    pub fn with_removed_tier(&self, index: usize) -> Self {
        let mut next = self.clone();
        if index < next.tiers.len() {
            next.tiers.remove(index);
        }
        next
    }

    /// Converts a responsive numeric expression into unified node states (`(when :... )`)
    /// plus a base literal value so designers can manage all responsive overrides in one place.
    pub fn to_responsive_state_ops(
        &self,
        node_id: &str,
        prop: &str,
        existing_states: &[RenderNodeState],
    ) -> Vec<RewriteOp> {
        let norm = self.normalized();
        let mut ops = Vec::new();
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node_id.to_string(),
            prop: prop.to_string(),
            value: number_to_literal(prop, norm.fallback),
        });
        // Emit states from lowest precedence to highest precedence because later matching
        // `(when ...)` blocks override earlier ones at runtime.
        let mut used_names: Vec<String> = existing_states.iter().map(|s| s.name.clone()).collect();
        for tier in norm.tiers.iter().rev() {
            let cond = match tier.op {
                BreakpointOp::AtLeast => ViewportCondition::AtLeast {
                    width: tier.width,
                    exclusive: false,
                },
                BreakpointOp::Above => ViewportCondition::AtLeast {
                    width: tier.width,
                    exclusive: true,
                },
                BreakpointOp::Below => ViewportCondition::Below {
                    width: tier.width,
                    inclusive: false,
                },
                BreakpointOp::AtMost => ViewportCondition::Below {
                    width: tier.width,
                    inclusive: true,
                },
            };
            let existing_match = existing_states
                .iter()
                .find(|s| ViewportCondition::parse(&s.condition_source) == Some(cond));
            let state_name = if let Some(st) = existing_match {
                st.name.clone()
            } else {
                let candidate = if tier.op.is_lower_bound() && (tier.width - WIDE_BP).abs() < 40.0 {
                    "wide".to_string()
                } else if tier.op.is_upper_bound() && (tier.width - COMPACT_BP).abs() < 40.0 {
                    "compact".to_string()
                } else {
                    format!("w-{}", tier.width.round() as i64)
                };
                let mut unique = candidate.clone();
                let mut suffix = 2usize;
                while used_names.contains(&unique) {
                    unique = format!("{candidate}-{suffix}");
                    suffix += 1;
                }
                used_names.push(unique.clone());
                ops.push(build_upsert_responsive_state_op(node_id, &unique, cond));
                unique
            };
            ops.push(RewriteOp::SetNodeStatePropLiteral {
                node_id: node_id.to_string(),
                state_name,
                prop: prop.to_string(),
                value: number_to_literal(prop, tier.value),
            });
        }
        ops
    }
}

pub fn clamp_breakpoint(raw: f64) -> f64 {
    raw.round().clamp(VIEWPORT_MIN_BP, VIEWPORT_MAX_BP)
}

pub fn clamp_prop_numeric_value(prop: &str, raw: f64) -> f64 {
    match prop {
        "columns" => raw.round().clamp(1.0, 12.0),
        "aspect-ratio" => ((raw * 100.0).round() / 100.0).clamp(0.05, 20.0),
        "flex" => ((raw * 100.0).round() / 100.0).clamp(0.1, 100.0),
        "size" => raw.clamp(1.0, 240.0),
        "thickness" => raw.clamp(0.5, 32.0),
        "rows" => raw.round().clamp(1.0, 24.0),
        "duration" => raw.round().clamp(50.0, 5000.0),
        "transition-duration" => raw.round().clamp(0.0, 5000.0),
        "delay" => raw.round().clamp(0.0, 3000.0),
        "shadow" => raw.round().clamp(0.0, 100.0),
        "shadow-x" | "shadow-y" | "shadow-spread" => raw.round().clamp(-200.0, 200.0),
        "shadow-blur" => raw.round().clamp(0.0, 200.0),
        "z-index" => raw.round().clamp(-1000.0, 1000.0),
        _ => raw.clamp(0.0, 2400.0),
    }
}

pub fn number_to_literal(prop: &str, value: f64) -> LiteralValue {
    let clamped = clamp_prop_numeric_value(prop, value);
    if prop == "columns"
        || prop == "rows"
        || prop == "z-index"
        || (clamped - clamped.round()).abs() < 1e-6
    {
        LiteralValue::Int(clamped.round() as i64)
    } else {
        LiteralValue::Float(clamped)
    }
}

fn number_to_expr(prop: &str, value: f64) -> ExprSpec {
    match number_to_literal(prop, value) {
        LiteralValue::Int(i) => ExprSpec::Int(i),
        LiteralValue::Float(f) => ExprSpec::Float(f),
        _ => ExprSpec::Float(value),
    }
}

fn viewport_cmp_expr(op: BreakpointOp, width: f64) -> ExprSpec {
    ExprSpec::Binary {
        op: op.symbol().to_string(),
        left: Box::new(ExprSpec::Var(VIEWPORT_WIDTH_VAR.to_string())),
        right: Box::new(ExprSpec::Int(clamp_breakpoint(width).round() as i64)),
    }
}

fn parse_number_sexpr(sexpr: &SExpr) -> Option<f64> {
    match &sexpr.kind {
        SExprKind::Int(i) => Some(*i as f64),
        SExprKind::Float(f) => Some(*f),
        _ => None,
    }
}

fn parse_viewport_width_cmp(sexpr: &SExpr) -> Option<(BreakpointOp, f64)> {
    let SExprKind::List(items) = &sexpr.kind else {
        return None;
    };
    if items.len() != 3 {
        return None;
    }
    let SExprKind::Symbol(op) = &items[0].kind else {
        return None;
    };
    let left_is_vw = matches!(&items[1].kind, SExprKind::Symbol(s) if s == VIEWPORT_WIDTH_VAR);
    let right_is_vw = matches!(&items[2].kind, SExprKind::Symbol(s) if s == VIEWPORT_WIDTH_VAR);
    if left_is_vw {
        let width = parse_number_sexpr(&items[2])?;
        let bp_op = match op.as_str() {
            ">=" => BreakpointOp::AtLeast,
            ">" => BreakpointOp::Above,
            "<" => BreakpointOp::Below,
            "<=" => BreakpointOp::AtMost,
            _ => return None,
        };
        Some((bp_op, width))
    } else if right_is_vw {
        let width = parse_number_sexpr(&items[1])?;
        let bp_op = match op.as_str() {
            "<=" => BreakpointOp::AtLeast,
            "<" => BreakpointOp::Above,
            ">" => BreakpointOp::Below,
            ">=" => BreakpointOp::AtMost,
            _ => return None,
        };
        Some((bp_op, width))
    } else {
        None
    }
}

fn parse_if_chain(sexpr: &SExpr, tiers: &mut Vec<ResponsiveNumericTier>) -> Option<f64> {
    if let Some(num) = parse_number_sexpr(sexpr) {
        return Some(num);
    }
    let SExprKind::List(items) = &sexpr.kind else {
        return None;
    };
    if items.len() != 4 {
        return None;
    }
    if !matches!(&items[0].kind, SExprKind::Symbol(s) if s == "if") {
        return None;
    }
    let (op, width) = parse_viewport_width_cmp(&items[1])?;
    let then_val = parse_number_sexpr(&items[2])?;
    tiers.push(ResponsiveNumericTier {
        op,
        width,
        value: then_val,
    });
    parse_if_chain(&items[3], tiers)
}

#[derive(Debug, Clone, Copy)]
pub struct AspectRatioPreset {
    pub label: &'static str,
    pub value: f64,
}

pub const ASPECT_RATIO_PRESETS: &[AspectRatioPreset] = &[
    AspectRatioPreset {
        label: "16:9",
        value: 16.0 / 9.0,
    },
    AspectRatioPreset {
        label: "4:3",
        value: 4.0 / 3.0,
    },
    AspectRatioPreset {
        label: "1:1",
        value: 1.0,
    },
    AspectRatioPreset {
        label: "3:2",
        value: 1.5,
    },
    AspectRatioPreset {
        label: "9:16",
        value: 9.0 / 16.0,
    },
];

pub const ASPECT_RATIO_SLIDER_MIN: f64 = 0.5;
pub const ASPECT_RATIO_SLIDER_MAX: f64 = 3.0;

pub fn aspect_ratio_to_slider_t(ratio: f64) -> f64 {
    let clamped = ratio.clamp(ASPECT_RATIO_SLIDER_MIN, ASPECT_RATIO_SLIDER_MAX);
    let lo = ASPECT_RATIO_SLIDER_MIN.ln();
    let hi = ASPECT_RATIO_SLIDER_MAX.ln();
    ((clamped.ln() - lo) / (hi - lo)).clamp(0.0, 1.0)
}

pub fn slider_t_to_aspect_ratio(t: f64) -> f64 {
    let lo = ASPECT_RATIO_SLIDER_MIN.ln();
    let hi = ASPECT_RATIO_SLIDER_MAX.ln();
    let raw = (lo + t.clamp(0.0, 1.0) * (hi - lo)).exp();
    ((raw * 100.0).round() / 100.0).clamp(ASPECT_RATIO_SLIDER_MIN, ASPECT_RATIO_SLIDER_MAX)
}

pub fn matching_aspect_ratio_preset(value: f64) -> Option<&'static str> {
    ASPECT_RATIO_PRESETS
        .iter()
        .find(|preset| (preset.value - value).abs() < 0.02)
        .map(|preset| preset.label)
}

pub fn snap_aspect_ratio_slider_literal(ratio: f64) -> (f64, LiteralValue) {
    if let Some(preset) = ASPECT_RATIO_PRESETS
        .iter()
        .find(|p| (p.value - ratio).abs() < 0.025)
    {
        return (preset.value, LiteralValue::Str(preset.label.to_string()));
    }
    let rounded = ((ratio * 100.0).round() / 100.0).max(0.05);
    (rounded, LiteralValue::Float(rounded))
}

/// Formats an aspect-ratio value for the Inspector input box: uses crisp ratio text like `"16:9"`
/// when it matches a common preset, otherwise 2-decimal number formatting.
pub fn format_aspect_ratio_display(value: f64) -> String {
    if let Some(preset) = matching_aspect_ratio_preset(value) {
        return preset.to_string();
    }
    let rounded = (value * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 1e-6 {
        format!("{}", rounded.round() as i64)
    } else if ((rounded * 10.0) - (rounded * 10.0).round()).abs() < 1e-6 {
        format!("{rounded:.1}")
    } else {
        format!("{rounded:.2}")
    }
}

/// Parses an aspect-ratio text input supporting both ratio syntax (`"16:9"`, `"4/3"`)
/// and positive decimals (`"1.78"`).
pub fn parse_aspect_ratio_input(raw: &str) -> Option<(f64, LiteralValue)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains(':') || trimmed.contains('/') {
        let ratio = refinel_core::parse_aspect_ratio_str(trimmed)?;
        let clamped = ratio.clamp(0.05, 20.0);
        return Some((clamped, LiteralValue::Str(trimmed.to_string())));
    }
    if trimmed == "-" || trimmed == "." || trimmed == "-." || trimmed.ends_with('.') {
        return None;
    }
    let parsed = trimmed.parse::<f64>().ok()?;
    if !parsed.is_finite() || parsed <= 0.0 {
        return None;
    }
    let clamped = ((parsed * 100.0).round() / 100.0).clamp(0.05, 20.0);
    let lit = if (clamped - clamped.round()).abs() < 1e-6 {
        LiteralValue::Int(clamped.round() as i64)
    } else {
        LiteralValue::Float(clamped)
    };
    Some((clamped, lit))
}
