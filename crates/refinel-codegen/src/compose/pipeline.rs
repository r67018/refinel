//! Shared Jetpack Compose view-node lowering pipeline producing a structured UI AST.

use super::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeMod, ComposeModChain,
    ComposeNode, ComposePipelineStamp, KotlinArg, KotlinExpr, KotlinTemplatePart,
};
use super::expr::*;
use super::modifiers::*;
use super::screen::{
    ScreenCtx, build_pull_refresh_modifiers, emit_test_tag_expr, lower_hoisted_alerts,
    lower_lazy_child, wrap_pull_refresh_box,
};
use refinel_core::CompileError;
use refinel_core::ast::{LiteralValue, PropValue, ValueType, ViewKind, ViewNode};
use refinel_core::view_ir::{CommonStyle, NormalizedNode};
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
    pub parent_stack: Option<ViewKind>,
    pub ancestor_scroll_v: bool,
    pub ancestor_scroll_h: bool,
    pub child_scroll_v: bool,
    pub child_scroll_h: bool,
    pub lazy_kind: Option<ViewKind>,
    pub node_id: &'a str,
    pub test_tag: &'b KotlinExpr,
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
            style.raw_node,
            self.env,
            self.is_root,
            self.test_tag,
            self.node_id,
            self.parent_stack,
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
            style.raw_node,
            self.env,
            self.is_root,
            self.test_tag,
            self.node_id,
            default_pad,
            style.always_clip,
            default_radius,
            self.parent_stack,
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
            style.raw_node,
            self.env,
            self.is_root,
            self.test_tag,
            self.node_id,
            self.parent_stack,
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
            style.raw_node,
            &self.ctx.emit,
            self.env,
            prop_name,
        )
    }

    pub fn spacer_modifier(
        &self,
        style: &CommonStyle<'a>,
    ) -> Result<ComposeModChain, CompileError> {
        let node = style.raw_node;
        let mut modifier = ComposeModChain::new();
        if let Some(w) =
            emit_flex_weight_modifier(&self.ctx.emit, node, self.env, self.parent_stack)?
        {
            modifier.push(w);
        }
        if self.has_any_size_prop(style) {
            append_size_modifiers(
                &mut modifier,
                &self.ctx.emit,
                node,
                self.env,
                false,
                self.parent_stack,
            )?;
        } else if !style.flex.is_present()
            && matches!(self.parent_stack, Some(ViewKind::HStack | ViewKind::VStack))
        {
            modifier.push_expr_call("weight", vec![(None, KotlinExpr::LitFloat(1.0))]);
        }
        Ok(modifier)
    }

    pub fn disclosure_header_modifier(
        &self,
        style: &CommonStyle<'a>,
        hdr_tag: KotlinExpr,
    ) -> Result<ComposeModChain, CompileError> {
        let hdr = style.raw_node;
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
        super::usage::prop_layout_direction(style.raw_node)
    }

    pub fn divider_modifier(
        &self,
        style: &CommonStyle<'a>,
        thickness: KotlinExpr,
        color: KotlinExpr,
        vertical: bool,
    ) -> Result<(ComposeModChain, ComposePipelineStamp), CompileError> {
        let node = style.raw_node;
        let mut chain = ComposeModChain::new();
        if let Some(w) =
            emit_flex_weight_modifier(&self.ctx.emit, node, self.env, self.parent_stack)?
        {
            chain.push(w);
        }
        append_compose_margin(&mut chain, &self.ctx.emit, node, self.env)?;
        append_size_modifiers(
            &mut chain,
            &self.ctx.emit,
            node,
            self.env,
            self.is_root,
            self.parent_stack,
        )?;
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
        wrap_pull_refresh_box(self.ctx, style.raw_node, self.env, outer_modifier, body)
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

    #[allow(clippy::too_many_arguments)]
    pub fn lower_child(
        &mut self,
        child: &'a ViewNode,
        child_env: &HashMap<&'a str, ValueType>,
        key_suffix: Option<&[KotlinTemplatePart]>,
        is_root: bool,
        parent_stack: Option<ViewKind>,
        scroll_v: bool,
        scroll_h: bool,
    ) -> Result<ComposeNode, CompileError> {
        lower_view_node(
            self.ctx,
            child,
            child_env,
            key_suffix,
            is_root,
            parent_stack,
            scroll_v,
            scroll_h,
        )
    }

    pub fn lower_lazy_child(
        &mut self,
        child: &'a ViewNode,
        scroll_v: bool,
        scroll_h: bool,
    ) -> Result<ComposeNode, CompileError> {
        lower_lazy_child(
            self.ctx,
            child,
            self.env,
            self.key_suffix,
            scroll_v,
            scroll_h,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn lower_norm_child(
        &mut self,
        child: &NormalizedNode<'a>,
        child_env: &HashMap<&'a str, ValueType>,
        key_suffix: Option<&[KotlinTemplatePart]>,
        is_root: bool,
        parent_stack: Option<ViewKind>,
        scroll_v: bool,
        scroll_h: bool,
    ) -> Result<ComposeNode, CompileError> {
        self.lower_child(
            child.style.raw_node,
            child_env,
            key_suffix,
            is_root,
            parent_stack,
            scroll_v,
            scroll_h,
        )
    }

    pub fn lower_norm_lazy_child(
        &mut self,
        child: &NormalizedNode<'a>,
        scroll_v: bool,
        scroll_h: bool,
    ) -> Result<ComposeNode, CompileError> {
        self.lower_lazy_child(child.style.raw_node, scroll_v, scroll_h)
    }

    pub fn lower_norm_hoisted_alerts(
        &mut self,
        children: &[NormalizedNode<'a>],
    ) -> Result<Vec<ComposeNode>, CompileError> {
        let mut alerts = Vec::new();
        for child in children {
            if let refinel_core::view_ir::ViewIrKind::Alert(ir) = &child.kind {
                alerts.push(
                    crate::components::overlays::AlertComponent::lower_hoisted_compose(
                        ir,
                        child,
                        self.ctx,
                        self.env,
                        self.key_suffix,
                    )?,
                );
            }
        }
        Ok(alerts)
    }

    pub fn if_transition_kind_norm(&self, child: &NormalizedNode<'a>) -> Option<&'a str> {
        super::usage::if_transition_kind(child.style.raw_node)
    }

    pub fn if_transition_duration_ms_norm(&self, child: &NormalizedNode<'a>) -> i64 {
        super::usage::if_transition_duration_ms(child.style.raw_node)
    }

    pub fn emit_test_tag(&self, node_id: &str) -> KotlinExpr {
        emit_test_tag_expr(node_id, self.key_suffix)
    }

    pub fn lower_hoisted_alerts(
        &mut self,
        children: &'a [ViewNode],
    ) -> Result<Vec<ComposeNode>, CompileError> {
        lower_hoisted_alerts(self.ctx, children, self.env, self.key_suffix)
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
    let node = style.raw_node;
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
    let node = style.raw_node;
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
        let child_node = lower_view_node(
            ctx,
            child.style.raw_node,
            env,
            None,
            false,
            Some(ViewKind::VStack),
            false,
            false,
        )?;
        items.push(ComposeBodyItem::Node(child_node));
    }
    Ok(items)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_view_node<'a>(
    ctx: &ScreenCtx<'a>,
    node: &'a ViewNode,
    env: &HashMap<&'a str, ValueType>,
    key_suffix: Option<&[KotlinTemplatePart]>,
    is_root: bool,
    parent_stack: Option<ViewKind>,
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
) -> Result<ComposeNode, CompileError> {
    let has_state_vis = node.states.iter().any(|s| s.prop("visible").is_some());
    if has_state_vis {
        let vis_expr = emit_stateful_bool_prop(&ctx.emit, node, "visible", env, true)?;
        let inner = lower_view_node_inner(
            ctx,
            node,
            env,
            key_suffix,
            is_root,
            parent_stack,
            ancestor_scroll_v,
            ancestor_scroll_h,
        )?;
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
                let inner = lower_view_node_inner(
                    ctx,
                    node,
                    env,
                    key_suffix,
                    is_root,
                    parent_stack,
                    ancestor_scroll_v,
                    ancestor_scroll_h,
                )?;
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
    lower_view_node_inner(
        ctx,
        node,
        env,
        key_suffix,
        is_root,
        parent_stack,
        ancestor_scroll_v,
        ancestor_scroll_h,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_view_node_inner<'a>(
    ctx: &ScreenCtx<'a>,
    node: &'a ViewNode,
    env: &HashMap<&'a str, ValueType>,
    key_suffix: Option<&[KotlinTemplatePart]>,
    is_root: bool,
    parent_stack: Option<ViewKind>,
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
) -> Result<ComposeNode, CompileError> {
    let node_id = node.id.as_deref().unwrap_or("");
    let test_tag = emit_test_tag_expr(node_id, key_suffix);
    let prev_tag = ctx.emit.current_tag_expr.replace(Some(test_tag.clone()));
    let prev_suffix = ctx
        .emit
        .current_key_suffix
        .replace(key_suffix.map(|parts| parts.to_vec()));
    let layout_dir_expr = if matches!(node.kind, ViewKind::Sheet | ViewKind::Dialog) {
        None
    } else if node
        .states
        .iter()
        .any(|s| s.prop("layout-direction").is_some())
    {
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
            node,
            "layout-direction",
            env,
            base,
            |v| Ok(map_ld(v)),
        )?)
    } else {
        super::usage::prop_layout_direction(node).map(KotlinExpr::sym)
    };
    let result = if let Some(ld) = layout_dir_expr {
        let inner = lower_view_node_body(
            ctx,
            node,
            env,
            key_suffix,
            is_root,
            parent_stack,
            ancestor_scroll_v,
            ancestor_scroll_h,
            node_id,
            &test_tag,
        )?;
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
        lower_view_node_body(
            ctx,
            node,
            env,
            key_suffix,
            is_root,
            parent_stack,
            ancestor_scroll_v,
            ancestor_scroll_h,
            node_id,
            &test_tag,
        )
    };
    ctx.emit.current_tag_expr.replace(prev_tag);
    ctx.emit.current_key_suffix.replace(prev_suffix);
    result
}

#[allow(clippy::too_many_arguments)]
fn lower_view_node_body<'a>(
    ctx: &ScreenCtx<'a>,
    node: &'a ViewNode,
    env: &HashMap<&'a str, ValueType>,
    key_suffix: Option<&[KotlinTemplatePart]>,
    is_root: bool,
    parent_stack: Option<ViewKind>,
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
    node_id: &'a str,
    test_tag: &KotlinExpr,
) -> Result<ComposeNode, CompileError> {
    let scroll_axis = refinel_core::ScrollAxis::from_node(node);
    let child_scroll_v = ancestor_scroll_v
        || matches!(
            scroll_axis,
            refinel_core::ScrollAxis::Vertical | refinel_core::ScrollAxis::Both
        );
    let child_scroll_h = ancestor_scroll_h
        || matches!(
            scroll_axis,
            refinel_core::ScrollAxis::Horizontal | refinel_core::ScrollAxis::Both
        );
    let lazy_kind = super::usage::should_use_lazy_list(node, ancestor_scroll_v, ancestor_scroll_h);
    let normalized = NormalizedNode::from_view_node(node, is_root);
    let prev_deps = ctx.emit.replace_deps(Vec::new());
    let mut lower = ComposeLowerCtx {
        ctx,
        env,
        key_suffix,
        is_root,
        parent_stack,
        ancestor_scroll_v,
        ancestor_scroll_h,
        child_scroll_v,
        child_scroll_h,
        lazy_kind,
        node_id,
        test_tag,
    };
    let comp_out = crate::components::dispatch_compose(&normalized, &mut lower);
    let node_deps = ctx.emit.replace_deps(prev_deps);
    let comp_out = comp_out?;
    let ast_node = match comp_out {
        ComposeComponentOut::Decorated { node, stamp: _ } => node,
        ComposeComponentOut::Structural(node) => node,
    };
    Ok(ast_node.with_extra_deps(node_deps))
}
