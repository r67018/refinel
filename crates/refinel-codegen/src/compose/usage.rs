//! Shared Compose ScreenUsage analysis walking normalized component IR.

use refinel_core::ast::{App, LiteralValue, PropValue, Screen, ValueType, ViewKind, ViewNode};
use refinel_core::{CompileError, ScrollAxis};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};

use super::ast::{ComposeDep, KotlinExpr, KotlinTemplatePart};
use super::expr::*;
use super::modifiers::*;

#[derive(Clone, Copy, Default)]
pub(crate) struct InheritedTypography<'a> {
    pub(crate) font: Option<refinel_core::view_ir::StatefulProp<'a>>,
    pub(crate) weight: Option<refinel_core::view_ir::StatefulProp<'a>>,
    pub(crate) size: Option<refinel_core::view_ir::StatefulProp<'a>>,
    pub(crate) color: Option<refinel_core::view_ir::StatefulProp<'a>>,
    pub(crate) text_transform: Option<refinel_core::view_ir::StatefulProp<'a>>,
}

pub(crate) struct EmitCtx<'a> {
    pub(crate) app: &'a App,
    pub(crate) screen: Option<&'a Screen>,
    pub(crate) match_counter: Cell<usize>,
    pub(crate) for_key_counter: Cell<usize>,
    pub(crate) local_counter: Cell<usize>,
    pub(crate) in_pure_fn: Cell<bool>,
    pub(crate) shadowed_vars: RefCell<Vec<String>>,
    pub(crate) current_tag_expr: RefCell<Option<KotlinExpr>>,
    pub(crate) current_key_suffix: RefCell<Option<Vec<KotlinTemplatePart>>>,
    pub(crate) node_deps: RefCell<Vec<ComposeDep>>,
    pub(crate) inherited_typography: Cell<Option<InheritedTypography<'a>>>,
}

impl<'a> EmitCtx<'a> {
    pub(crate) fn new(app: &'a App, screen: Option<&'a Screen>) -> Self {
        Self {
            app,
            screen,
            match_counter: Cell::new(0),
            for_key_counter: Cell::new(0),
            local_counter: Cell::new(0),
            in_pure_fn: Cell::new(false),
            shadowed_vars: RefCell::new(Vec::new()),
            current_tag_expr: RefCell::new(None),
            current_key_suffix: RefCell::new(None),
            node_deps: RefCell::new(Vec::new()),
            inherited_typography: Cell::new(None),
        }
    }

    pub(crate) fn record_dep(&self, dep: ComposeDep) {
        self.node_deps.borrow_mut().push(dep);
    }

    pub(crate) fn replace_deps(&self, next: Vec<ComposeDep>) -> Vec<ComposeDep> {
        std::mem::replace(&mut *self.node_deps.borrow_mut(), next)
    }

    pub(crate) fn next_match_var(&self) -> String {
        let idx = self.match_counter.get();
        self.match_counter.set(idx + 1);
        format!("__m{idx}")
    }

    pub(crate) fn next_for_key_var(&self) -> String {
        let idx = self.for_key_counter.get();
        self.for_key_counter.set(idx + 1);
        format!("__key{idx}")
    }

    pub(crate) fn next_local_id(&self) -> usize {
        let idx = self.local_counter.get();
        self.local_counter.set(idx + 1);
        idx
    }

    pub(crate) fn is_shadowed(&self, name: &str) -> bool {
        self.shadowed_vars.borrow().iter().any(|s| s == name)
    }

    pub(crate) fn push_shadow(&self, name: &str) {
        self.shadowed_vars.borrow_mut().push(name.to_string());
    }

    pub(crate) fn pop_shadow_to(&self, len: usize) {
        self.shadowed_vars.borrow_mut().truncate(len);
    }

    pub(crate) fn shadow_len(&self) -> usize {
        self.shadowed_vars.borrow().len()
    }
}

#[derive(Default)]
pub(crate) struct ScreenUsage {
    pub(crate) has_column: bool,
    pub(crate) has_row: bool,
    pub(crate) has_box: bool,
    pub(crate) has_lazy_column: bool,
    pub(crate) has_lazy_row: bool,
    pub(crate) has_lazy_items: bool,
    pub(crate) has_lazy_items_indexed: bool,
    pub(crate) has_basic_text: bool,
    pub(crate) has_text_field: bool,
    pub(crate) has_text_field_submit: bool,
    pub(crate) has_ime_action: bool,
    pub(crate) has_keyboard_type: bool,
    pub(crate) has_password_field: bool,
    pub(crate) has_switch: bool,
    pub(crate) has_switch_accent: bool,
    pub(crate) has_checkbox: bool,
    pub(crate) has_checkbox_accent: bool,
    pub(crate) has_slider: bool,
    pub(crate) has_slider_accent: bool,
    pub(crate) has_select: bool,
    pub(crate) has_date_picker: bool,
    pub(crate) has_date_picker_bounds: bool,
    pub(crate) has_date_picker_accent: bool,
    pub(crate) has_spinner: bool,
    pub(crate) has_progress: bool,
    pub(crate) has_segmented: bool,
    pub(crate) has_segmented_accent: bool,
    pub(crate) has_alert: bool,
    pub(crate) has_sheet: bool,
    pub(crate) has_dialog: bool,
    pub(crate) has_tabs_top: bool,
    pub(crate) has_tabs_bottom: bool,
    pub(crate) has_tabs_accent: bool,
    pub(crate) has_radio_group: bool,
    pub(crate) has_radio_group_accent: bool,
    pub(crate) has_disclosure: bool,
    pub(crate) has_circular_edge_border: bool,
    pub(crate) has_pull_refresh: bool,
    pub(crate) has_transition: bool,
    pub(crate) has_animated_visibility: bool,
    pub(crate) has_animated_content: bool,
    pub(crate) has_transition_color: bool,
    pub(crate) has_transition_float: bool,
    pub(crate) has_transition_dp: bool,
    pub(crate) has_transition_easing: bool,
    pub(crate) has_transition_fade: bool,
    pub(crate) has_transition_scale: bool,
    pub(crate) has_transition_slide_v: bool,
    pub(crate) has_transition_slide_h: bool,
    pub(crate) has_offset: bool,
    pub(crate) has_safe_drawing_padding: bool,
    pub(crate) has_window_insets_only: bool,
    pub(crate) has_layout_direction: bool,
    pub(crate) has_radial_gradient: bool,
    pub(crate) has_styled_border: bool,
    pub(crate) has_custom_shadow: bool,
    pub(crate) has_link: bool,
    pub(crate) has_image: bool,
    pub(crate) has_clickable: bool,
    pub(crate) has_combined_clickable: bool,
    pub(crate) has_if: bool,
    pub(crate) has_for: bool,
    pub(crate) has_animation_trigger: bool,
    pub(crate) has_custom_font: bool,
    pub(crate) has_text_align: bool,
    pub(crate) has_async_action: bool,
    pub(crate) has_capabilities: bool,
    pub(crate) has_shadow: bool,
    pub(crate) has_spacer: bool,
    pub(crate) has_flow_row: bool,
    pub(crate) has_flow_column: bool,
    pub(crate) has_v_scroll: bool,
    pub(crate) has_h_scroll: bool,
    pub(crate) has_width_in: bool,
    pub(crate) has_height_in: bool,
    pub(crate) has_aspect_ratio: bool,
    pub(crate) has_size_modifier: bool,
    pub(crate) has_viewport: bool,
    pub(crate) has_graphics_layer: bool,
    pub(crate) has_blur: bool,
    pub(crate) has_gradient: bool,
    pub(crate) has_backdrop_blur: bool,
    pub(crate) has_edge_border: bool,
    pub(crate) has_text_decoration: bool,
    pub(crate) has_rich_text: bool,
    pub(crate) has_text_overflow: bool,
    pub(crate) has_z_index: bool,
    pub(crate) has_italic: bool,
    pub(crate) has_a11y_semantics: bool,
    pub(crate) has_a11y_label: bool,
    pub(crate) has_a11y_hidden: bool,
    pub(crate) has_a11y_heading: bool,
    pub(crate) has_a11y_role: bool,
    pub(crate) has_color_const: bool,
    pub(crate) has_hover_query: bool,
    pub(crate) has_press_query: bool,
    pub(crate) has_focus_query: bool,
    pub(crate) has_on_appear: bool,
    pub(crate) has_on_disappear: bool,
    pub(crate) has_on_change: bool,
    pub(crate) has_async_disappear: bool,
    pub(crate) used_icons: BTreeSet<&'static str>,
    pub(crate) used_vector_icons: BTreeSet<String>,
    pub(crate) tap_trigger_targets: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SafeAreaMode {
    AllInsets,
    IgnoreAll,
    IgnoreTop,
    IgnoreBottom,
    IgnoreHorizontal,
    IgnoreVertical,
}

impl SafeAreaMode {
    pub(crate) fn from_prop_value(value: Option<&PropValue>) -> Self {
        match value {
            Some(PropValue::Literal(LiteralValue::Bool(true))) => Self::IgnoreAll,
            Some(PropValue::Literal(LiteralValue::Bool(false))) => Self::AllInsets,
            Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
                match kw
                    .trim()
                    .trim_start_matches(':')
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "all" => Self::IgnoreAll,
                    "top" => Self::IgnoreTop,
                    "bottom" => Self::IgnoreBottom,
                    "horizontal" => Self::IgnoreHorizontal,
                    "vertical" => Self::IgnoreVertical,
                    _ => Self::AllInsets,
                }
            }
            _ => Self::AllInsets,
        }
    }

    pub(crate) fn from_node(node: &ViewNode) -> Self {
        Self::from_prop_value(node.prop("ignores-safe-area").map(|p| &p.value))
    }
}

pub(crate) fn collect_root_safe_area_usage(node: &ViewNode, usage: &mut ScreenUsage) {
    if node.kind == ViewKind::If {
        for branch in &node.children {
            collect_root_safe_area_usage(branch, usage);
        }
        return;
    }
    let mut record = |mode: SafeAreaMode| match mode {
        SafeAreaMode::AllInsets => usage.has_safe_drawing_padding = true,
        SafeAreaMode::IgnoreAll => {}
        SafeAreaMode::IgnoreTop
        | SafeAreaMode::IgnoreBottom
        | SafeAreaMode::IgnoreHorizontal
        | SafeAreaMode::IgnoreVertical => usage.has_window_insets_only = true,
    };
    record(SafeAreaMode::from_node(node));
    for st in &node.states {
        if let Some(p) = st.prop("ignores-safe-area") {
            record(SafeAreaMode::from_prop_value(Some(&p.value)));
        }
    }
}

pub(crate) fn collect_tap_trigger_targets(node: &ViewNode, out: &mut HashSet<String>) {
    if let Some((event, target)) = node.animate_on()
        && event == "tap"
    {
        out.insert(target.to_string());
    }
    for st in &node.states {
        if let Some(PropValue::Literal(LiteralValue::Keyword(raw))) =
            st.prop("animate-on").map(|p| &p.value)
            && let Some((event, target)) = refinel_core::parse_animation_trigger_keyword(raw)
            && event == "tap"
        {
            out.insert(target.to_string());
        }
    }
    for child in &node.children {
        collect_tap_trigger_targets(child, out);
    }
}

pub(crate) fn if_transition_kind(node: &ViewNode) -> Option<&str> {
    if node.kind != ViewKind::If || node.children.is_empty() {
        return None;
    }
    match prop_keyword(node, "transition") {
        Some("fade") => Some("fade"),
        Some("scale") => Some("scale"),
        Some("slide-up") => Some("slide-up"),
        Some("slide-down") => Some("slide-down"),
        Some("slide-left") => Some("slide-left"),
        Some("slide-right") => Some("slide-right"),
        _ => None,
    }
}

pub(crate) fn if_transition_duration_ms(node: &ViewNode) -> i64 {
    match node.prop("duration").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Int(i))) => (*i).max(1),
        Some(PropValue::Literal(LiteralValue::Float(f))) => (f.round() as i64).max(1),
        _ => 250,
    }
}

pub(crate) fn prop_layout_direction(node: &ViewNode) -> Option<&'static str> {
    match prop_keyword(node, "layout-direction") {
        Some("ltr") => Some("LayoutDirection.Ltr"),
        Some("rtl") => Some("LayoutDirection.Rtl"),
        _ => None,
    }
}

pub(crate) fn node_has_structured_shadow(node: &ViewNode) -> bool {
    [
        "shadow-color",
        "shadow-x",
        "shadow-y",
        "shadow-blur",
        "shadow-spread",
    ]
    .iter()
    .any(|p| node_has_prop_or_state(node, p))
}

pub(crate) fn node_has_state_override_or_expr(node: &ViewNode, prop_name: &str) -> bool {
    node.states.iter().any(|s| s.prop(prop_name).is_some())
        || matches!(
            node.prop(prop_name).map(|p| &p.value),
            Some(PropValue::Expr { .. })
        )
}

pub(crate) fn resolve_transition_easing_compose(
    node: &ViewNode,
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
) -> KotlinExpr {
    let default_curve = refinel_core::AnimationEasing::EaseOut.to_bezier();
    let easing_from_val = |v: &PropValue| -> KotlinExpr {
        let curve = match v {
            PropValue::Literal(LiteralValue::Keyword(kw)) => {
                refinel_core::AnimationEasing::from_keyword(kw)
                    .map(|e| e.to_bezier())
                    .unwrap_or(default_curve)
            }
            PropValue::Literal(LiteralValue::Str(s)) => {
                refinel_core::AnimationEasing::from_keyword(s)
                    .map(|e| e.to_bezier())
                    .or_else(|| refinel_core::CubicBezier::parse(s).ok())
                    .unwrap_or(default_curve)
            }
            _ => default_curve,
        };
        KotlinExpr::call(
            "CubicBezierEasing",
            vec![
                (None, KotlinExpr::LitDecimalFloat(curve.x1 as f64, 4)),
                (None, KotlinExpr::LitDecimalFloat(curve.y1 as f64, 4)),
                (None, KotlinExpr::LitDecimalFloat(curve.x2 as f64, 4)),
                (None, KotlinExpr::LitDecimalFloat(curve.y2 as f64, 4)),
            ],
        )
    };
    let base = match node.prop("transition-easing").map(|p| &p.value) {
        Some(v) => easing_from_val(v),
        None => KotlinExpr::call(
            "CubicBezierEasing",
            vec![
                (
                    None,
                    KotlinExpr::LitDecimalFloat(default_curve.x1 as f64, 4),
                ),
                (
                    None,
                    KotlinExpr::LitDecimalFloat(default_curve.y1 as f64, 4),
                ),
                (
                    None,
                    KotlinExpr::LitDecimalFloat(default_curve.x2 as f64, 4),
                ),
                (
                    None,
                    KotlinExpr::LitDecimalFloat(default_curve.y2 as f64, 4),
                ),
            ],
        ),
    };
    emit_stateful_expr_kt(ctx, node, "transition-easing", env, base, |v| {
        Ok(easing_from_val(v))
    })
    .unwrap_or_else(|_| {
        KotlinExpr::call(
            "CubicBezierEasing",
            vec![
                (
                    None,
                    KotlinExpr::LitDecimalFloat(default_curve.x1 as f64, 4),
                ),
                (
                    None,
                    KotlinExpr::LitDecimalFloat(default_curve.y1 as f64, 4),
                ),
                (
                    None,
                    KotlinExpr::LitDecimalFloat(default_curve.x2 as f64, 4),
                ),
                (
                    None,
                    KotlinExpr::LitDecimalFloat(default_curve.y2 as f64, 4),
                ),
            ],
        )
    })
}

pub(crate) fn node_transition_duration_expr(
    node: &ViewNode,
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
) -> Option<KotlinExpr> {
    if !node_has_prop_or_state(node, "transition-duration") {
        return None;
    }
    let has_override = node
        .states
        .iter()
        .any(|s| s.prop("transition-duration").is_some());
    if !has_override {
        let prop = node.prop("transition-duration")?;
        return match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => Some(KotlinExpr::LitInt(*i)),
            PropValue::Literal(LiteralValue::Float(f)) if *f > 0.0 => {
                Some(KotlinExpr::LitInt((f.round() as i64).max(1)))
            }
            PropValue::Expr { expr, .. } => emit_expr(expr, env, None, ctx).ok().map(|code| {
                code.grouped()
                    .method("toInt", vec![])
                    .method("coerceAtLeast", vec![(None, KotlinExpr::LitInt(0))])
            }),
            _ => None,
        };
    }
    let map_dur = |v: &PropValue| -> Result<KotlinExpr, CompileError> {
        Ok(match v {
            PropValue::Literal(LiteralValue::Int(i)) => KotlinExpr::LitInt((*i).max(0)),
            PropValue::Literal(LiteralValue::Float(f)) => {
                KotlinExpr::LitInt((f.round() as i64).max(0))
            }
            PropValue::Expr { expr, .. } => emit_expr(expr, env, None, ctx)?
                .grouped()
                .method("toInt", vec![])
                .method("coerceAtLeast", vec![(None, KotlinExpr::LitInt(0))]),
            _ => KotlinExpr::LitInt(0),
        })
    };
    let base = match node.prop("transition-duration").map(|p| &p.value) {
        Some(v) => map_dur(v).ok()?,
        None => KotlinExpr::LitInt(0),
    };
    emit_stateful_expr_kt(ctx, node, "transition-duration", env, base, map_dur).ok()
}

pub(crate) fn is_lowered_state_if_for(resolved: &ViewNode, styled: &ViewNode) -> bool {
    if resolved.kind != ViewKind::If {
        return false;
    }
    let Some(res_id) = resolved.id.as_deref() else {
        return false;
    };
    let Some((lhs, _)) = res_id.split_once("__state_if_") else {
        return false;
    };
    let styled_base = styled.id.as_deref().unwrap_or_else(|| styled.kind.as_str());
    refinel_core::strip_state_branch_suffix(lhs) == styled_base
}

pub(crate) fn find_first_state_leaf<'a>(
    node: &'a ViewNode,
    styled_base: &str,
) -> Option<&'a ViewNode> {
    if node.kind != ViewKind::If {
        let id = node.id.as_deref().unwrap_or_else(|| node.kind.as_str());
        if refinel_core::strip_state_branch_suffix(id) == styled_base {
            return Some(node);
        }
        return None;
    }
    for child in &node.children {
        if let Some(found) = find_first_state_leaf(child, styled_base) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn is_compose_transition_interpolated_prop(name: &str) -> bool {
    matches!(
        name,
        "bg" | "color"
            | "opacity"
            | "scale"
            | "rotate"
            | "offset-x"
            | "offset-y"
            | "width"
            | "height"
            | "border-color"
            | "shadow-color"
            | "shadow-x"
            | "shadow-y"
            | "shadow-blur"
            | "shadow-spread"
            | "radius"
            | "radius-top"
            | "radius-bottom"
            | "radius-top-left"
            | "radius-top-right"
            | "radius-bottom-right"
            | "radius-bottom-left"
    )
}

pub(crate) fn state_props_are_all_interpolated(
    styled: &ViewNode,
    states: &[refinel_core::ViewStateOverride],
) -> bool {
    states.iter().all(|s| {
        s.props.iter().all(|p| {
            is_compose_transition_interpolated_prop(&p.name)
                && !(p.name == "bg"
                    && matches!(
                        p.value,
                        PropValue::LinearGradient(_) | PropValue::RadialGradient(_)
                    ))
                && !(matches!(p.name.as_str(), "width" | "height")
                    && (p.is_fill()
                        || p.percent().is_some()
                        || styled
                            .prop(&p.name)
                            .is_some_and(|bp| bp.is_fill() || bp.percent().is_some())))
        })
    })
}

pub(crate) fn restore_transitioned_state_nodes(styled: &ViewNode, resolved: &ViewNode) -> ViewNode {
    let styled_base = styled.id.as_deref().unwrap_or_else(|| styled.kind.as_str());
    if !styled.states.is_empty()
        && node_has_active_transition(styled)
        && state_props_are_all_interpolated(styled, &styled.states)
    {
        let lowered = is_lowered_state_if_for(resolved, styled);
        let direct_match = resolved
            .id
            .as_deref()
            .is_some_and(|id| refinel_core::strip_state_branch_suffix(id) == styled_base)
            && resolved.kind == styled.kind;
        let sample_leaf = if lowered {
            find_first_state_leaf(resolved, styled_base)
        } else if direct_match {
            Some(resolved)
        } else {
            None
        };
        if let Some(leaf) = sample_leaf {
            let mut out = styled.clone();
            if leaf.id.is_some() && !lowered {
                out.id = leaf.id.clone();
            }
            out.children = if leaf.children.len() == styled.children.len() {
                styled
                    .children
                    .iter()
                    .zip(&leaf.children)
                    .map(|(sc, rc)| restore_transitioned_state_nodes(sc, rc))
                    .collect()
            } else {
                leaf.children.clone()
            };
            return out;
        }
    }
    if !styled.states.is_empty() && is_lowered_state_if_for(resolved, styled) {
        let mut out = resolved.clone();
        out.children = resolved
            .children
            .iter()
            .map(|branch| restore_transitioned_state_nodes(styled, branch))
            .collect();
        return out;
    }
    let mut out = resolved.clone();
    if styled.children.len() == resolved.children.len() {
        out.children = styled
            .children
            .iter()
            .zip(&resolved.children)
            .map(|(sc, rc)| restore_transitioned_state_nodes(sc, rc))
            .collect();
    }
    out
}

pub(crate) fn node_has_active_transition(node: &ViewNode) -> bool {
    match node.prop("transition-duration").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Int(i))) => *i > 0,
        Some(PropValue::Literal(LiteralValue::Float(f))) => *f > 0.0,
        Some(PropValue::Expr { .. }) => true,
        _ => false,
    }
}

pub(crate) fn wrap_animated_prop(
    fn_name: &'static str,
    target_expr: KotlinExpr,
    node: &ViewNode,
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
    prop_name: &str,
) -> KotlinExpr {
    if !node_has_state_override_or_expr(node, prop_name) {
        return target_expr;
    }
    let Some(dur) = node_transition_duration_expr(node, ctx, env) else {
        return target_expr;
    };
    let easing = resolve_transition_easing_compose(node, ctx, env);
    let mut deps = vec![ComposeDep::TransitionEasing];
    match fn_name {
        "animateColorAsState" => deps.push(ComposeDep::TransitionColor),
        "animateFloatAsState" => deps.push(ComposeDep::TransitionFloat),
        "animateDpAsState" => deps.push(ComposeDep::TransitionDp),
        _ => {}
    }
    KotlinExpr::call(
        fn_name,
        vec![
            (Some("targetValue"), target_expr),
            (
                Some("animationSpec"),
                KotlinExpr::call(
                    "tween",
                    vec![(Some("durationMillis"), dur), (Some("easing"), easing)],
                ),
            ),
            (Some("label"), KotlinExpr::LitStr(prop_name.to_string())),
        ],
    )
    .member("value")
    .with_deps(deps)
}

pub(crate) fn collect_screen_overlays<'a>(
    node: &'a ViewNode,
    sheets: &mut Vec<&'a ViewNode>,
    dialogs: &mut Vec<&'a ViewNode>,
) {
    match node.kind {
        ViewKind::Sheet => {
            sheets.push(node);
            return;
        }
        ViewKind::Dialog => {
            dialogs.push(node);
            return;
        }
        _ => {}
    }
    for child in &node.children {
        collect_screen_overlays(child, sheets, dialogs);
    }
}

pub(crate) fn effective_stack_kind(node: &ViewNode) -> ViewKind {
    match (node.kind, prop_keyword(node, "direction")) {
        (ViewKind::VStack | ViewKind::HStack, Some(dir))
            if dir.eq_ignore_ascii_case("horizontal") =>
        {
            ViewKind::HStack
        }
        (ViewKind::VStack | ViewKind::HStack, Some(dir))
            if dir.eq_ignore_ascii_case("vertical") =>
        {
            ViewKind::VStack
        }
        _ => node.kind,
    }
}

pub(crate) fn should_use_lazy_list(
    node: &ViewNode,
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
) -> Option<ViewKind> {
    if compose_container_wrap(node) {
        return None;
    }
    if node
        .children
        .iter()
        .any(|c| if_transition_kind(c).is_some())
    {
        return None;
    }
    let has_direct_for = node.children.iter().any(|c| c.kind == ViewKind::For);
    if !has_direct_for {
        return None;
    }
    match (effective_stack_kind(node), ScrollAxis::from_node(node)) {
        (ViewKind::VStack, ScrollAxis::Vertical) if !ancestor_scroll_v => Some(ViewKind::VStack),
        (ViewKind::HStack, ScrollAxis::Horizontal) if !ancestor_scroll_h => Some(ViewKind::HStack),
        _ => None,
    }
}
