//! Shared Jetpack Compose view-node lowering pipeline producing a structured UI AST.

use super::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeMod,
    ComposeModChain, ComposeNode, ComposePipelineStamp, KotlinArg, KotlinExpr, KotlinStmt,
    KotlinTemplatePart,
};
use super::expr::*;
use super::modifiers::*;
use super::screen::{ScreenCtx, build_pull_refresh_modifiers, emit_test_tag_expr};
use refinel_core::ast::{LiteralValue, PropValue, ValueType, ViewKind};
use refinel_core::view_ir::{CommonStyle, NormalizedNode, Placement, StackAxis};
use refinel_core::{CompileError, infer_expr_type};
use std::collections::HashMap;

/// Context passed to `NativeComponent::lower_compose`.
///
/// Intentionally carries no output buffer (`&mut String`), indentation level, or padding string.
/// Common modifier chains can only be constructed through the methods below, which issue a
/// move-only [`ComposePipelineStamp`] required by [`ComposeComponentOut::Decorated`].
pub struct ComposeLowerCtx<'b, 'a> {
    pub(crate) ctx: &'b ScreenCtx<'a>,
    pub env: &'b HashMap<&'a str, ValueType>,
    pub key_suffix: Option<&'b [KotlinTemplatePart]>,
    pub is_root: bool,
    pub node_id: &'a str,
    pub test_tag: &'b KotlinExpr,
}

fn parent_kind_from_placement(placement: Placement) -> Option<ViewKind> {
    match placement {
        Placement::StackItem {
            axis: StackAxis::Vertical,
            ..
        } => Some(ViewKind::VStack),
        Placement::StackItem {
            axis: StackAxis::Horizontal,
            ..
        } => Some(ViewKind::HStack),
        Placement::GridCell => Some(ViewKind::Grid),
        _ => None,
    }
}

fn default_padding_args(style: &CommonStyle<'_>) -> Option<Vec<KotlinArg>> {
    match style.default_padding {
        refinel_core::view_ir::DefaultPadding::None => None,
        refinel_core::view_ir::DefaultPadding::Zero => Some(vec![(None, KotlinExpr::DpInt(0))]),
        refinel_core::view_ir::DefaultPadding::Uniform(v) => {
            Some(vec![(None, KotlinExpr::DpLit(v))])
        }
        refinel_core::view_ir::DefaultPadding::Symmetric {
            horizontal,
            vertical,
        } => Some(vec![
            (Some("horizontal"), KotlinExpr::DpLit(horizontal)),
            (Some("vertical"), KotlinExpr::DpLit(vertical)),
        ]),
    }
}

impl<'b, 'a> ComposeLowerCtx<'b, 'a> {
    pub fn record_dep(&self, dep: ComposeDep) {
        self.ctx.emit.record_dep(dep);
    }

    pub fn container_modifier(
        &self,
        style: &CommonStyle<'a>,
        skip_scroll: bool,
    ) -> Result<(ComposeModChain, ComposePipelineStamp), CompileError> {
        let m = build_container_modifier(
            self.ctx,
            style,
            self.env,
            self.is_root,
            self.test_tag,
            self.node_id,
            skip_scroll,
        )?;
        Ok((m, ComposePipelineStamp(())))
    }

    pub fn leaf_modifier(
        &self,
        style: &CommonStyle<'a>,
        click_override: Option<ComposeMod>,
    ) -> Result<(ComposeModChain, ComposePipelineStamp), CompileError> {
        let default_pad = default_padding_args(style);
        let default_radius = if style.default_radius_pt == 0.0 {
            KotlinExpr::DpInt(0)
        } else {
            KotlinExpr::DpLit(style.default_radius_pt)
        };
        let m = build_leaf_modifier(
            self.ctx,
            style,
            self.env,
            self.is_root,
            self.test_tag,
            self.node_id,
            default_pad,
            style.always_clip,
            default_radius,
            click_override,
        )?;
        Ok((m, ComposePipelineStamp(())))
    }

    pub fn pull_refresh_modifiers(
        &self,
        style: &CommonStyle<'a>,
        skip_scroll: bool,
    ) -> Result<(ComposeModChain, ComposeModChain, ComposePipelineStamp), CompileError> {
        let (outer, inner) = build_pull_refresh_modifiers(
            self.ctx,
            style,
            self.env,
            self.is_root,
            self.test_tag,
            self.node_id,
            skip_scroll,
        )?;
        Ok((outer, inner, ComposePipelineStamp(())))
    }

    pub fn has_any_size_prop(&self, style: &CommonStyle<'a>) -> bool {
        style.width.is_present()
            || style.height.is_present()
            || style.min_width.is_present()
            || style.max_width.is_present()
            || style.min_height.is_present()
            || style.max_height.is_present()
    }

    pub fn wrap_animated_prop_for_style(
        &self,
        fn_name: &'static str,
        target_expr: KotlinExpr,
        style: &CommonStyle<'a>,
        prop_name: &str,
    ) -> KotlinExpr {
        super::usage::wrap_animated_prop(
            fn_name,
            target_expr,
            style,
            &self.ctx.emit,
            self.env,
            prop_name,
        )
    }

    pub fn spacer_modifier(
        &self,
        style: &CommonStyle<'a>,
    ) -> Result<ComposeModChain, CompileError> {
        let node = style;
        let mut modifier = ComposeModChain::new();
        if let Some(w) = emit_flex_weight_modifier(&self.ctx.emit, node, self.env)? {
            modifier.push(w);
        }
        let parent_kind = parent_kind_from_placement(style.placement);
        if !style.flex.is_present()
            && parent_kind.is_some_and(|k| matches!(k, ViewKind::HStack | ViewKind::VStack))
        {
            let primary_present = match parent_kind {
                Some(ViewKind::HStack) => node_has_prop_or_state(node, "width"),
                Some(ViewKind::VStack) => node_has_prop_or_state(node, "height"),
                _ => false,
            };
            if !primary_present {
                modifier.push_expr_call("weight", vec![(None, KotlinExpr::LitFloat(1.0))]);
            }
        }
        if self.has_any_size_prop(style) {
            append_size_modifiers(&mut modifier, &self.ctx.emit, node, self.env, false)?;
        }
        Ok(modifier)
    }

    pub fn disclosure_header_modifier(
        &self,
        style: &CommonStyle<'a>,
        hdr_tag: KotlinExpr,
    ) -> Result<ComposeModChain, CompileError> {
        let hdr = style;
        let mut hdr_mod = ComposeModChain::new();
        hdr_mod.push_expr_call("weight", vec![(None, KotlinExpr::LitFloat(1.0))]);
        let hdr_shape =
            emit_corner_shape_compose(&self.ctx.emit, hdr, self.env, KotlinExpr::DpInt(0))?;
        if node_has_any_radius(hdr) {
            hdr_mod.push_expr_call("clip", vec![(None, hdr_shape)]);
        }
        append_background_modifiers(&mut hdr_mod, &self.ctx.emit, hdr, self.env)?;
        append_compose_padding(&mut hdr_mod, &self.ctx.emit, hdr, self.env, None)?;
        hdr_mod.push_expr_call("testTag", vec![(None, hdr_tag)]);
        Ok(hdr_mod)
    }

    pub fn style_layout_direction(&self, style: &CommonStyle<'a>) -> Option<&'static str> {
        super::usage::prop_layout_direction(style)
    }

    pub fn divider_modifier(
        &self,
        style: &CommonStyle<'a>,
        thickness: KotlinExpr,
        color: KotlinExpr,
        vertical: bool,
    ) -> Result<(ComposeModChain, ComposePipelineStamp), CompileError> {
        let node = style;
        let mut chain = ComposeModChain::new();
        if let Some(w) = emit_flex_weight_modifier(&self.ctx.emit, node, self.env)? {
            chain.push(w);
        }
        append_compose_margin(&mut chain, &self.ctx.emit, node, self.env)?;
        append_size_modifiers(&mut chain, &self.ctx.emit, node, self.env, self.is_root)?;
        append_offset_modifier(&mut chain, &self.ctx.emit, node, self.env)?;
        if vertical {
            if node.prop("height").is_none() {
                chain.push_expr_call("fillMaxHeight", vec![]);
            }
            if node.prop("width").is_none() {
                chain.push_expr_call("width", vec![(None, thickness)]);
            }
        } else {
            if node.prop("width").is_none() {
                chain.push_expr_call("fillMaxWidth", vec![]);
            }
            if node.prop("height").is_none() {
                chain.push_expr_call("height", vec![(None, thickness)]);
            }
        }
        chain.push_expr_call("background", vec![(None, color)]);
        append_z_index_modifier(&mut chain, &self.ctx.emit, node, self.env)?;
        append_visual_effects_modifiers(&mut chain, &self.ctx.emit, node, self.env)?;
        if let Some(anim) = compose_animation_modifier_stateful(node, &self.ctx.emit, self.env)? {
            chain.push(anim);
        }
        append_a11y_modifiers(&mut chain, &self.ctx.emit, node, self.env)?;
        chain.push_expr_call("testTag", vec![(None, self.test_tag.clone())]);
        Ok((chain, ComposePipelineStamp(())))
    }

    pub fn wrap_pull_refresh(
        &self,
        style: &CommonStyle<'a>,
        outer_modifier: ComposeModChain,
        body: ComposeNode,
    ) -> Result<ComposeNode, CompileError> {
        self.record_dep(ComposeDep::PullRefresh);
        let _ = style;
        let _ = outer_modifier;
        let _ = body;
        Err(CompileError::Internal(
            "wrap_pull_refresh requires :on-refresh prop".to_string(),
        ))
    }

    pub fn wrap_pull_refresh_for_prop(
        &self,
        on_refresh: &refinel_core::view_ir::StatefulProp<'_>,
        outer_modifier: ComposeModChain,
        body: ComposeNode,
    ) -> Result<ComposeNode, CompileError> {
        self.record_dep(ComposeDep::PullRefresh);
        super::screen::wrap_pull_refresh_box_for_prop(
            self.ctx,
            on_refresh,
            self.env,
            outer_modifier,
            body,
        )
    }

    pub fn decorated(&self, node: ComposeNode, stamp: ComposePipelineStamp) -> ComposeComponentOut {
        ComposeComponentOut::Decorated { node, stamp }
    }

    pub fn lower_norm_child(
        &mut self,
        child: &NormalizedNode<'a>,
        child_env: &HashMap<&'a str, ValueType>,
        key_suffix: Option<&[KotlinTemplatePart]>,
        is_root: bool,
    ) -> Result<ComposeNode, CompileError> {
        lower_norm_view_node(self.ctx, child, child_env, key_suffix, is_root)
    }

    pub fn lower_norm_lazy_child(
        &mut self,
        child: &NormalizedNode<'a>,
    ) -> Result<ComposeNode, CompileError> {
        lower_lazy_norm_child(self.ctx, child, self.env, self.key_suffix)
    }

    pub fn lower_norm_hoisted_alerts(
        &mut self,
        norm: &NormalizedNode<'a>,
    ) -> Result<Vec<ComposeNode>, CompileError> {
        let mut alerts = Vec::new();
        for alert in &norm.hoisted_alerts {
            let (node, _receipt) =
                crate::components::overlays::AlertComponent::lower_hoisted_compose(
                    &alert.ir,
                    alert,
                    self.ctx,
                    self.env,
                    self.key_suffix,
                )?;
            alerts.push(node);
        }
        Ok(alerts)
    }

    pub fn if_transition_kind_norm(&self, child: &NormalizedNode<'a>) -> Option<&'a str> {
        if child.effective_kind != ViewKind::If || child.children().is_empty() {
            return None;
        }
        match child.prop("transition").and_then(|p| match &p.value {
            PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
            _ => None,
        }) {
            Some("fade") => Some("fade"),
            Some("scale") => Some("scale"),
            Some("slide-up") => Some("slide-up"),
            Some("slide-down") => Some("slide-down"),
            Some("slide-left") => Some("slide-left"),
            Some("slide-right") => Some("slide-right"),
            _ => None,
        }
    }

    pub fn if_transition_duration_ms_norm(&self, child: &NormalizedNode<'a>) -> i64 {
        match child.prop("duration").map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Int(i))) => (*i).max(1),
            Some(PropValue::Literal(LiteralValue::Float(f))) => (f.round() as i64).max(1),
            _ => 250,
        }
    }

    pub fn emit_test_tag(&self, node_id: &str) -> KotlinExpr {
        emit_test_tag_expr(node_id, self.key_suffix)
    }
}

pub(crate) struct ComposeSheetChrome {
    pub(crate) sheet_mod: ComposeModChain,
    pub(crate) col_mod: ComposeModChain,
    pub(crate) container_color: KotlinExpr,
    pub(crate) shape_expr: KotlinExpr,
    pub(crate) layout_dir: Option<&'static str>,
}

pub(crate) struct ComposeDialogChrome {
    pub(crate) card_mod: ComposeModChain,
    pub(crate) layout_dir: Option<&'static str>,
}

pub(crate) fn build_compose_sheet_chrome<'a>(
    ctx: &ScreenCtx<'a>,
    style: &CommonStyle<'a>,
    env: &HashMap<&'a str, ValueType>,
    test_tag: KotlinExpr,
) -> Result<ComposeSheetChrome, CompileError> {
    let node = style;
    ctx.emit.record_dep(ComposeDep::Sheet);
    ctx.emit.record_dep(ComposeDep::Column);
    if style.max_height.is_present() {
        ctx.emit.record_dep(ComposeDep::HeightIn);
    }
    let layout_dir = super::usage::prop_layout_direction(node);
    if layout_dir.is_some() {
        ctx.emit.record_dep(ComposeDep::LayoutDirection);
    }
    let bg_is_gradient = matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
        )
    });
    let has_backdrop_blur = style.backdrop_blur.is_present();
    let container_color = if bg_is_gradient || has_backdrop_blur || !style.bg.is_present() {
        KotlinExpr::sym("RefinelTokens.defaultSurface")
    } else {
        let base_bg = emit_prop_color(
            &ctx.emit,
            &style.bg,
            env,
            KotlinExpr::sym("RefinelTokens.defaultSurface"),
        )?;
        super::usage::wrap_animated_prop("animateColorAsState", base_bg, node, &ctx.emit, env, "bg")
    };
    let (tl, tr, br, bl) = if node_has_uneven_radius(node) {
        emit_corner_radii_dp(&ctx.emit, node, env, KotlinExpr::DpInt(0))?
    } else {
        let top_default = KotlinExpr::DpInt(16);
        let top = if style.radius.is_present() {
            let r = emit_prop_dp(&ctx.emit, &style.radius, env, top_default)?;
            super::usage::wrap_animated_prop("animateDpAsState", r, node, &ctx.emit, env, "radius")
        } else {
            top_default
        };
        let bot = if style.radius.is_present() {
            top.clone()
        } else {
            KotlinExpr::DpInt(0)
        };
        (top.clone(), top, bot.clone(), bot)
    };
    let shape_expr = KotlinExpr::call(
        "RoundedCornerShape",
        vec![
            (Some("topStart"), tl),
            (Some("topEnd"), tr),
            (Some("bottomEnd"), br),
            (Some("bottomStart"), bl),
        ],
    );
    let mut sheet_mod = ComposeModChain::new();
    sheet_mod.push_expr_call("testTag", vec![(None, test_tag)]);
    append_shadow_modifier_with_default_radius(
        &mut sheet_mod,
        &ctx.emit,
        node,
        env,
        KotlinExpr::DpInt(16),
    )?;
    let mut col_mod = ComposeModChain::new();
    col_mod.push_expr_call("fillMaxWidth", vec![]);
    if style.max_height.is_present() {
        let mh = emit_prop_dp(&ctx.emit, &style.max_height, env, KotlinExpr::DpInt(0))?;
        col_mod.push_expr_call("heightIn", vec![(Some("max"), mh)]);
    }
    append_clip_modifier(&mut col_mod, &ctx.emit, node, env, &shape_expr, false)?;
    if bg_is_gradient || has_backdrop_blur {
        append_background_modifiers_with_default(
            &mut col_mod,
            &ctx.emit,
            node,
            env,
            KotlinExpr::sym("RefinelTokens.defaultSurface"),
        )?;
    }
    append_border_modifier_with_default_radius(
        &mut col_mod,
        &ctx.emit,
        node,
        env,
        &shape_expr,
        KotlinExpr::DpInt(16),
    )?;
    append_compose_padding(
        &mut col_mod,
        &ctx.emit,
        node,
        env,
        Some(KotlinExpr::DpInt(20)),
    )?;
    append_visual_effects_modifiers(&mut col_mod, &ctx.emit, node, env)?;
    Ok(ComposeSheetChrome {
        sheet_mod,
        col_mod,
        container_color,
        shape_expr,
        layout_dir,
    })
}

pub(crate) fn build_compose_dialog_chrome<'a>(
    ctx: &ScreenCtx<'a>,
    style: &CommonStyle<'a>,
    env: &HashMap<&'a str, ValueType>,
    test_tag: KotlinExpr,
) -> Result<ComposeDialogChrome, CompileError> {
    let node = style;
    ctx.emit.record_dep(ComposeDep::Dialog);
    ctx.emit.record_dep(ComposeDep::Column);
    if !style.width.is_present()
        || node
            .prop("width")
            .is_some_and(|p| p.is_fill() || p.percent().is_some())
    {
        ctx.emit.record_dep(ComposeDep::WidthIn);
    }
    if style.max_height.is_present() {
        ctx.emit.record_dep(ComposeDep::HeightIn);
    }
    let layout_dir = super::usage::prop_layout_direction(node);
    if layout_dir.is_some() {
        ctx.emit.record_dep(ComposeDep::LayoutDirection);
    }
    let max_w = emit_prop_dp(&ctx.emit, &style.max_width, env, KotlinExpr::DpInt(420))?;
    let mut card_mod = ComposeModChain::new();
    card_mod.push_expr_call("padding", vec![(Some("horizontal"), KotlinExpr::DpInt(24))]);
    if let Some(w_prop) = node.prop("width") {
        if w_prop.is_fill() {
            card_mod.push_expr_call("fillMaxWidth", vec![]);
            card_mod.push_expr_call("widthIn", vec![(Some("max"), max_w)]);
        } else if let Some(pct) = w_prop.percent() {
            card_mod.push_expr_call(
                "fillMaxWidth",
                vec![(None, KotlinExpr::LitFloat((pct / 100.0).clamp(0.0, 1.0)))],
            );
            card_mod.push_expr_call("widthIn", vec![(Some("max"), max_w)]);
        } else {
            let w_dp = emit_prop_dp(&ctx.emit, &style.width, env, KotlinExpr::DpInt(0))?;
            card_mod.push_expr_call(
                "width",
                vec![(
                    None,
                    KotlinExpr::call("minOf", vec![(None, w_dp), (None, max_w)]),
                )],
            );
        }
    } else {
        card_mod.push_expr_call("fillMaxWidth", vec![]);
        card_mod.push_expr_call("widthIn", vec![(Some("max"), max_w)]);
    }
    if style.max_height.is_present() {
        let mh = emit_prop_dp(&ctx.emit, &style.max_height, env, KotlinExpr::DpInt(0))?;
        card_mod.push_expr_call("heightIn", vec![(Some("max"), mh)]);
    }
    append_shadow_modifier_with_default_radius(
        &mut card_mod,
        &ctx.emit,
        node,
        env,
        KotlinExpr::DpInt(16),
    )?;
    let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, KotlinExpr::DpInt(16))?;
    append_clip_modifier(&mut card_mod, &ctx.emit, node, env, &shape_expr, true)?;
    let dialog_bg_shape = if node_will_statically_clip(node, true) {
        None
    } else {
        Some(&shape_expr)
    };
    if style.bg.is_present() || style.backdrop_blur.is_present() {
        append_background_modifiers_with_default_and_shape(
            &mut card_mod,
            &ctx.emit,
            node,
            env,
            KotlinExpr::sym("RefinelTokens.defaultSurface"),
            dialog_bg_shape,
        )?;
    } else if let Some(shape) = dialog_bg_shape {
        card_mod.push_expr_call(
            "background",
            vec![
                (None, KotlinExpr::sym("RefinelTokens.defaultSurface")),
                (None, shape.clone()),
            ],
        );
    } else {
        card_mod.push_expr_call(
            "background",
            vec![(None, KotlinExpr::sym("RefinelTokens.defaultSurface"))],
        );
    }
    append_border_modifier_with_default_radius(
        &mut card_mod,
        &ctx.emit,
        node,
        env,
        &shape_expr,
        KotlinExpr::DpInt(16),
    )?;
    append_compose_padding(
        &mut card_mod,
        &ctx.emit,
        node,
        env,
        Some(KotlinExpr::DpInt(20)),
    )?;
    append_visual_effects_modifiers(&mut card_mod, &ctx.emit, node, env)?;
    card_mod.push_expr_call("testTag", vec![(None, test_tag)]);
    Ok(ComposeDialogChrome {
        card_mod,
        layout_dir,
    })
}

pub(crate) fn lower_compose_overlay_children<'a>(
    ctx: &ScreenCtx<'a>,
    children: &[NormalizedNode<'a>],
    env: &HashMap<&'a str, ValueType>,
) -> Result<Vec<ComposeBodyItem>, CompileError> {
    let mut items = Vec::with_capacity(children.len());
    for child in children {
        let child_node = lower_norm_view_node(ctx, child, env, None, false)?;
        items.push(ComposeBodyItem::Node(child_node));
    }
    Ok(items)
}

pub(crate) fn lower_norm_view_node<'a>(
    ctx: &ScreenCtx<'a>,
    node: &NormalizedNode<'a>,
    env: &HashMap<&'a str, ValueType>,
    key_suffix: Option<&[KotlinTemplatePart]>,
    is_root: bool,
) -> Result<ComposeNode, CompileError> {
    let has_state_vis = node.states.iter().any(|s| s.prop("visible").is_some());
    if has_state_vis {
        let vis_expr = emit_stateful_bool_prop(&ctx.emit, &node.style, "visible", env, true)?;
        let inner = lower_norm_view_node_inner(ctx, node, env, key_suffix, is_root)?;
        return Ok(ComposeNode::IfElse {
            cond: vis_expr,
            then_body: vec![ComposeBodyItem::Node(inner)],
            else_body: None,
            deps: Vec::new(),
        });
    }
    if let Some(vis_prop) = node.prop("visible") {
        match &vis_prop.value {
            PropValue::Literal(LiteralValue::Bool(false)) => {
                return Ok(ComposeNode::Empty);
            }
            PropValue::Expr { expr, .. } => {
                let cond_code = emit_expr(expr, env, Some(&ValueType::Bool), &ctx.emit)?;
                let inner = lower_norm_view_node_inner(ctx, node, env, key_suffix, is_root)?;
                return Ok(ComposeNode::IfElse {
                    cond: cond_code,
                    then_body: vec![ComposeBodyItem::Node(inner)],
                    else_body: None,
                    deps: Vec::new(),
                });
            }
            _ => {}
        }
    }
    lower_norm_view_node_inner(ctx, node, env, key_suffix, is_root)
}

pub(crate) fn lower_norm_view_node_inner<'a>(
    ctx: &ScreenCtx<'a>,
    node: &NormalizedNode<'a>,
    env: &HashMap<&'a str, ValueType>,
    key_suffix: Option<&[KotlinTemplatePart]>,
    is_root: bool,
) -> Result<ComposeNode, CompileError> {
    let node_id = node.id;
    let test_tag = emit_test_tag_expr(node_id, key_suffix);
    let prev_tag = ctx.emit.current_tag_expr.replace(Some(test_tag.clone()));
    let prev_suffix = ctx
        .emit
        .current_key_suffix
        .replace(key_suffix.map(|parts| parts.to_vec()));
    let layout_dir_expr = if matches!(node.effective_kind, ViewKind::Sheet | ViewKind::Dialog) {
        None
    } else if node.style.layout_direction.has_state_override() {
        let map_ld = |v: &PropValue| match v {
            PropValue::Literal(LiteralValue::Keyword(kw))
                if kw.trim().trim_start_matches(':') == "rtl" =>
            {
                KotlinExpr::sym("LayoutDirection.Rtl")
            }
            _ => KotlinExpr::sym("LayoutDirection.Ltr"),
        };
        let base = node
            .prop("layout-direction")
            .map(|p| map_ld(&p.value))
            .unwrap_or_else(|| KotlinExpr::sym("LayoutDirection.Ltr"));
        Some(emit_stateful_expr_kt(
            &ctx.emit,
            &node.style,
            "layout-direction",
            env,
            base,
            |v| Ok(map_ld(v)),
        )?)
    } else {
        super::usage::prop_layout_direction(&node.style).map(KotlinExpr::sym)
    };
    let result = if let Some(ld) = layout_dir_expr {
        let inner =
            lower_norm_view_node_body(ctx, node, env, key_suffix, is_root, node_id, &test_tag)?;
        Ok(ComposeNode::Call {
            callee: "CompositionLocalProvider".to_string(),
            args: vec![(
                None,
                ComposeArgValue::Expr(KotlinExpr::infix(
                    "provides",
                    KotlinExpr::sym("LocalLayoutDirection"),
                    ld,
                )),
            )],
            single_line: true,
            trailing_param: None,
            body: Some(vec![ComposeBodyItem::Node(inner)]),
            deps: vec![ComposeDep::LayoutDirection],
        })
    } else {
        lower_norm_view_node_body(ctx, node, env, key_suffix, is_root, node_id, &test_tag)
    };
    ctx.emit.current_tag_expr.replace(prev_tag);
    ctx.emit.current_key_suffix.replace(prev_suffix);
    result
}

fn lower_norm_view_node_body<'a>(
    ctx: &ScreenCtx<'a>,
    node: &NormalizedNode<'a>,
    env: &HashMap<&'a str, ValueType>,
    key_suffix: Option<&[KotlinTemplatePart]>,
    is_root: bool,
    node_id: &'a str,
    test_tag: &KotlinExpr,
) -> Result<ComposeNode, CompileError> {
    let prev_deps = ctx.emit.replace_deps(Vec::new());
    let mut lower = ComposeLowerCtx {
        ctx,
        env,
        key_suffix,
        is_root,
        node_id,
        test_tag,
    };
    let comp_out = crate::components::dispatch_compose(node, &mut lower);
    let node_deps = ctx.emit.replace_deps(prev_deps);
    let comp_out = comp_out?;
    let ast_node = match comp_out {
        ComposeComponentOut::Decorated { node, stamp: _ } => node,
        ComposeComponentOut::Structural(node) => node,
    };
    Ok(ast_node.with_extra_deps(node_deps))
}

fn lower_lazy_norm_child<'a>(
    ctx: &ScreenCtx<'a>,
    node: &NormalizedNode<'a>,
    env: &HashMap<&'a str, ValueType>,
    key_suffix: Option<&[KotlinTemplatePart]>,
) -> Result<ComposeNode, CompileError> {
    match node.effective_kind {
        ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog => Ok(ComposeNode::Empty),
        ViewKind::For => {
            ctx.emit.record_dep(ComposeDep::For);
            let for_loop = match &node.kind {
                refinel_core::view_ir::ViewIrKind::For(ir) => ir.for_loop,
                _ => None,
            }
            .ok_or_else(|| CompileError::Internal("for view node missing loop info".to_string()))?;
            let body = node.children().into_iter().next().ok_or_else(|| {
                CompileError::Internal("for view node missing body child".to_string())
            })?;
            let for_id = node.id;
            let items_ty = infer_expr_type(ctx.app, ctx.emit.screen, &for_loop.items, env, None);
            let elem_ty = match &items_ty {
                Some(ValueType::List(inner)) => (**inner).clone(),
                _ => {
                    return Err(CompileError::Internal(format!(
                        "for view node '{for_id}' items expression did not infer to a list type"
                    )));
                }
            };
            let items_code = emit_expr(&for_loop.items, env, items_ty.as_ref(), &ctx.emit)?;
            let item_ident = kotlin_ident(&for_loop.item_name);
            let shadow_len = ctx.emit.shadow_len();
            let mut loop_env = env.clone();
            loop_env.insert(for_loop.item_name.as_str(), elem_ty);
            ctx.emit.push_shadow(&for_loop.item_name);
            let res = if let Some(key_expr) = &for_loop.key {
                ctx.emit.record_dep(ComposeDep::LazyItems);
                let key_var = ctx.emit.next_for_key_var();
                let key_code = emit_expr(key_expr, &loop_env, None, &ctx.emit)?;
                let mut next_suffix = key_suffix.map(|s| s.to_vec()).unwrap_or_default();
                next_suffix.push(KotlinTemplatePart::Lit("#".to_string()));
                next_suffix.push(KotlinTemplatePart::Expr(KotlinExpr::sym(key_var.clone())));
                let body_node =
                    lower_norm_view_node(ctx, body, &loop_env, Some(&next_suffix), false)?;
                Ok(ComposeNode::Call {
                    callee: "items".to_string(),
                    args: vec![
                        (Some("items"), ComposeArgValue::Expr(items_code)),
                        (
                            Some("key"),
                            ComposeArgValue::Lambda(ComposeLambda::inline_with_params(
                                item_ident.clone(),
                                vec![KotlinStmt::Expr(KotlinExpr::StrTemplate(vec![
                                    KotlinTemplatePart::Lit(format!("f:{for_id}:")),
                                    KotlinTemplatePart::Expr(key_code.clone()),
                                ]))],
                            )),
                        ),
                    ],
                    single_line: false,
                    trailing_param: Some(item_ident),
                    body: Some(vec![
                        ComposeBodyItem::stmt(KotlinStmt::val(key_var, key_code)),
                        ComposeBodyItem::Node(body_node),
                    ]),
                    deps: vec![ComposeDep::LazyItems],
                })
            } else {
                ctx.emit.record_dep(ComposeDep::LazyItemsIndexed);
                let mut next_suffix = key_suffix.map(|s| s.to_vec()).unwrap_or_default();
                next_suffix.push(KotlinTemplatePart::Lit("#".to_string()));
                next_suffix.push(KotlinTemplatePart::Expr(KotlinExpr::sym("__idx")));
                let body_node =
                    lower_norm_view_node(ctx, body, &loop_env, Some(&next_suffix), false)?;
                Ok(ComposeNode::Call {
                    callee: "itemsIndexed".to_string(),
                    args: vec![
                        (Some("items"), ComposeArgValue::Expr(items_code)),
                        (
                            Some("key"),
                            ComposeArgValue::Lambda(ComposeLambda::inline_with_params(
                                "__idx, _",
                                vec![KotlinStmt::Expr(KotlinExpr::StrTemplate(vec![
                                    KotlinTemplatePart::Lit(format!("f:{for_id}:")),
                                    KotlinTemplatePart::Var("__idx"),
                                ]))],
                            )),
                        ),
                    ],
                    single_line: false,
                    trailing_param: Some(format!("__idx, {item_ident}")),
                    body: Some(vec![ComposeBodyItem::Node(body_node)]),
                    deps: vec![ComposeDep::LazyItemsIndexed],
                })
            };
            ctx.emit.pop_shadow_to(shadow_len);
            res
        }
        ViewKind::If => {
            ctx.emit.record_dep(ComposeDep::If);
            let cond = node.condition().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), &ctx.emit)?;
            let children = node.children();
            let then_node = lower_lazy_norm_child(ctx, children[0], env, key_suffix)?;
            let else_body = if let Some(else_node) = children.get(1) {
                Some(vec![ComposeBodyItem::Node(lower_lazy_norm_child(
                    ctx, else_node, env, key_suffix,
                )?)])
            } else {
                None
            };
            Ok(ComposeNode::IfElse {
                cond: cond_code,
                then_body: vec![ComposeBodyItem::Node(then_node)],
                else_body,
                deps: vec![ComposeDep::If],
            })
        }
        _ => {
            let static_id = node.id;
            if let Some(vis_prop) = node.prop("visible") {
                match &vis_prop.value {
                    PropValue::Literal(LiteralValue::Bool(false)) => return Ok(ComposeNode::Empty),
                    PropValue::Expr { expr, .. } => {
                        let cond_code = emit_expr(expr, env, Some(&ValueType::Bool), &ctx.emit)?;
                        let inner = lower_norm_view_node_inner(ctx, node, env, key_suffix, false)?;
                        let item_node = ComposeNode::Call {
                            callee: "item".to_string(),
                            args: vec![(
                                Some("key"),
                                ComposeArgValue::Expr(KotlinExpr::LitStr(format!("s:{static_id}"))),
                            )],
                            single_line: true,
                            trailing_param: None,
                            body: Some(vec![ComposeBodyItem::Node(inner)]),
                            deps: Vec::new(),
                        };
                        return Ok(ComposeNode::IfElse {
                            cond: cond_code,
                            then_body: vec![ComposeBodyItem::Node(item_node)],
                            else_body: None,
                            deps: Vec::new(),
                        });
                    }
                    _ => {}
                }
            }
            let inner = lower_norm_view_node_inner(ctx, node, env, key_suffix, false)?;
            Ok(ComposeNode::Call {
                callee: "item".to_string(),
                args: vec![(
                    Some("key"),
                    ComposeArgValue::Expr(KotlinExpr::LitStr(format!("s:{static_id}"))),
                )],
                single_line: true,
                trailing_param: None,
                body: Some(vec![ComposeBodyItem::Node(inner)]),
                deps: Vec::new(),
            })
        }
    }
}
