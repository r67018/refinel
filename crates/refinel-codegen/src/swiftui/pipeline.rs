//! Shared SwiftUI view-node lowering pipeline producing a structured UI AST.

use super::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftSurfaceConfig, SwiftView,
};
use super::expr::*;
use super::modifiers::*;
use super::screen::EmitCtx;
use refinel_core::CompileError;
use refinel_core::MainAxisJustify;
use refinel_core::ast::{ActionDecl, LiteralValue, PropValue, ValueType, ViewKind, ViewNode};
use refinel_core::view_ir::{CommonStyle, NormalizedNode};
use std::collections::HashMap;

/// Context passed to `NativeComponent::lower_swiftui`.
///
/// Intentionally carries no output buffer (`&mut String`), indentation level, or padding string.
pub struct SwiftLowerCtx<'b, 'a> {
    pub(crate) ctx: &'b EmitCtx<'a>,
    pub env: &'b HashMap<&'a str, ValueType>,
    pub actions: &'b HashMap<&'a str, &'a ActionDecl>,
    pub is_root: bool,
    pub view_id_expr: SwiftExpr,
    pub node_id: &'a str,
    pub tracks_hover: bool,
    pub tracks_press: bool,
    pub tracks_focus: bool,
    pub anim_mod: Option<SwiftMod>,
    pub loop_counter: &'b mut usize,
    pub loop_entries: &'b [String],
}

impl<'b, 'a> SwiftLowerCtx<'b, 'a> {
    pub(crate) fn lower_child(
        &mut self,
        child: &'a ViewNode,
        child_ctx: &EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        is_root: bool,
    ) -> Result<SwiftView, CompileError> {
        lower_view_node(
            child_ctx,
            child,
            env,
            self.actions,
            is_root,
            self.loop_counter,
            self.loop_entries,
        )
    }

    pub(crate) fn lower_stack_children(
        &mut self,
        child_ctx: &EmitCtx<'a>,
        children: &[&'a ViewNode],
        justify: Option<MainAxisJustify>,
    ) -> Result<Vec<SwiftBodyItem>, CompileError> {
        if children.is_empty() {
            return Ok(vec![SwiftBodyItem::View(SwiftView::EmptyView)]);
        }
        let outer_spacers = matches!(
            justify,
            Some(MainAxisJustify::SpaceAround | MainAxisJustify::SpaceEvenly)
        );
        let inner_spacers = matches!(
            justify,
            Some(
                MainAxisJustify::SpaceBetween
                    | MainAxisJustify::SpaceAround
                    | MainAxisJustify::SpaceEvenly
            )
        );
        let spacer = || {
            SwiftBodyItem::View(SwiftView::call(
                "Spacer",
                vec![(Some("minLength"), SwiftExpr::LitInt(0))],
            ))
        };
        let mut items = Vec::new();
        if outer_spacers {
            items.push(spacer());
        }
        for (idx, child) in children.iter().enumerate() {
            if inner_spacers && idx > 0 {
                items.push(spacer());
            }
            let view = self.lower_child(child, child_ctx, self.env, false)?;
            items.push(SwiftBodyItem::View(view));
        }
        if outer_spacers {
            items.push(spacer());
        }
        Ok(items)
    }

    pub(crate) fn lower_norm_child(
        &mut self,
        child: &NormalizedNode<'a>,
        child_ctx: &EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        is_root: bool,
    ) -> Result<SwiftView, CompileError> {
        self.lower_child(child.style.raw_node, child_ctx, env, is_root)
    }

    pub(crate) fn lower_norm_stack_children(
        &mut self,
        child_ctx: &EmitCtx<'a>,
        children: &[&NormalizedNode<'a>],
        justify: Option<MainAxisJustify>,
    ) -> Result<Vec<SwiftBodyItem>, CompileError> {
        let raw: Vec<&'a ViewNode> = children.iter().map(|ch| ch.style.raw_node).collect();
        self.lower_stack_children(child_ctx, &raw, justify)
    }

    pub(crate) fn lower_norm_stack_children_stateful(
        &mut self,
        child_ctx: &EmitCtx<'a>,
        children: &[&NormalizedNode<'a>],
        justify: Option<&refinel_core::view_ir::StatefulProp<'a>>,
    ) -> Result<Vec<SwiftBodyItem>, CompileError> {
        let Some(j) = justify else {
            return self.lower_norm_stack_children(child_ctx, children, None);
        };
        if !j.has_state_override() {
            let static_j = j
                .base_or_none_keyword()
                .and_then(MainAxisJustify::from_keyword);
            return self.lower_norm_stack_children(child_ctx, children, static_j);
        }
        if children.is_empty() {
            return Ok(vec![SwiftBodyItem::View(SwiftView::EmptyView)]);
        }
        let default_j = j
            .base_or_none_keyword()
            .and_then(MainAxisJustify::from_keyword);
        let mk_cond =
            |pred: fn(Option<MainAxisJustify>) -> bool| -> Result<SwiftExpr, CompileError> {
                emit_prop_keyword_expr(
                    self.ctx,
                    j,
                    self.env,
                    |kw| SwiftExpr::LitBool(pred(MainAxisJustify::from_keyword(kw))),
                    SwiftExpr::LitBool(pred(default_j)),
                )
            };
        let lead_cond = mk_cond(|val| {
            matches!(
                val,
                Some(
                    MainAxisJustify::End
                        | MainAxisJustify::Center
                        | MainAxisJustify::SpaceAround
                        | MainAxisJustify::SpaceEvenly
                )
            )
        })?;
        let mid_cond = mk_cond(|val| {
            matches!(
                val,
                Some(
                    MainAxisJustify::SpaceBetween
                        | MainAxisJustify::SpaceAround
                        | MainAxisJustify::SpaceEvenly
                )
            )
        })?;
        let trail_cond = mk_cond(|val| {
            matches!(
                val,
                Some(
                    MainAxisJustify::Start
                        | MainAxisJustify::Center
                        | MainAxisJustify::SpaceAround
                        | MainAxisJustify::SpaceEvenly
                )
            )
        })?;
        let push_cond_spacer = |items: &mut Vec<SwiftBodyItem>, cond: &SwiftExpr| match cond {
            SwiftExpr::LitBool(false) => {}
            SwiftExpr::LitBool(true) => {
                items.push(SwiftBodyItem::View(SwiftView::call(
                    "Spacer",
                    vec![(Some("minLength"), SwiftExpr::LitInt(0))],
                )));
            }
            other => {
                items.push(SwiftBodyItem::View(SwiftView::IfElse {
                    cond: other.clone(),
                    then_body: vec![SwiftBodyItem::View(SwiftView::call(
                        "Spacer",
                        vec![(Some("minLength"), SwiftExpr::LitInt(0))],
                    ))],
                    else_body: None,
                }));
            }
        };
        let mut items = Vec::new();
        push_cond_spacer(&mut items, &lead_cond);
        for (idx, child) in children.iter().enumerate() {
            if idx > 0 {
                push_cond_spacer(&mut items, &mid_cond);
            }
            items.push(SwiftBodyItem::View(
                self.lower_norm_child(child, child_ctx, self.env, false)?,
            ));
        }
        push_cond_spacer(&mut items, &trail_cond);
        Ok(items)
    }

    pub(crate) fn lower_norm_inline_children(
        &mut self,
        child_ctx: &EmitCtx<'a>,
        children: &[NormalizedNode<'a>],
    ) -> Result<SwiftView, CompileError> {
        if children.len() == 1 {
            self.lower_norm_child(&children[0], child_ctx, self.env, false)
        } else {
            let mut body = Vec::with_capacity(children.len());
            for child in children {
                let view = self.lower_norm_child(child, child_ctx, self.env, false)?;
                body.push(SwiftBodyItem::View(view));
            }
            Ok(SwiftView::block_call(
                "HStack",
                vec![(Some("spacing"), SwiftExpr::LitInt(0))],
                body,
            ))
        }
    }

    pub(crate) fn child_ctx_no_flex(&self) -> EmitCtx<'a> {
        EmitCtx {
            parent_flex_axis: None,
            ..*self.ctx
        }
    }

    pub(crate) fn aspect_ratio_expr(
        &self,
        style: &CommonStyle<'a>,
    ) -> Result<Option<SwiftExpr>, CompileError> {
        emit_aspect_ratio_expr(self.ctx, style.raw_node, self.env)
    }

    pub(crate) fn disabled_mod(
        &self,
        disabled: &refinel_core::view_ir::StatefulProp<'_>,
    ) -> Result<Option<SwiftMod>, CompileError> {
        build_swift_disabled_for_prop(self.ctx, disabled, self.env)
    }

    pub(crate) fn spacer_mods(
        &self,
        style: &CommonStyle<'a>,
    ) -> Result<Vec<SwiftMod>, CompileError> {
        let node = style.raw_node;
        let mut mods = build_frame_modifiers(self.ctx, node, self.env, false)?;
        mods.push(SwiftMod::call(
            "id",
            vec![(None, self.view_id_expr.clone())],
        ));
        if let Some(w) = emit_prop_flex_weight_swift(self.ctx, &style.flex, self.env)? {
            mods.push(SwiftMod::call(
                "layoutValue",
                vec![
                    (
                        Some("key"),
                        SwiftExpr::SelfType(Box::new(SwiftExpr::sym("RefinelFlexKey"))),
                    ),
                    (Some("value"), w),
                ],
            ));
        } else if (self.ctx.parent_flex_axis == Some(super::screen::FlexAxis::Horizontal)
            && !style.width.is_present())
            || (self.ctx.parent_flex_axis == Some(super::screen::FlexAxis::Vertical)
                && !style.height.is_present())
        {
            mods.push(SwiftMod::call(
                "layoutValue",
                vec![
                    (
                        Some("key"),
                        SwiftExpr::SelfType(Box::new(SwiftExpr::sym("RefinelFlexKey"))),
                    ),
                    (Some("value"), SwiftExpr::LitInt(1)),
                ],
            ));
        }
        mods.extend(build_swift_state_transition_animations(
            self.ctx, node, self.env,
        )?);
        Ok(mods)
    }

    pub(crate) fn divider_pre_id_mods(
        &self,
        style: &CommonStyle<'a>,
        thickness: SwiftExpr,
        color: SwiftExpr,
        vertical: bool,
    ) -> Result<Vec<SwiftMod>, CompileError> {
        let node = style.raw_node;
        let mut mods = vec![SwiftMod::call("fill", vec![(None, color)])];
        mods.push(SwiftMod::call(
            "frame",
            vec![(Some(if vertical { "width" } else { "height" }), thickness)],
        ));
        mods.extend(build_frame_modifiers(
            self.ctx,
            node,
            self.env,
            self.is_root,
        )?);
        mods.extend(build_swift_margin_modifiers(self.ctx, node, self.env)?);
        Ok(mods)
    }

    pub(crate) fn image_pre_id_mods(
        &self,
        style: &CommonStyle<'a>,
        skip_aspect_ratio: bool,
        alt_label: Option<SwiftExpr>,
    ) -> Result<Vec<SwiftMod>, CompileError> {
        let node = style.raw_node;
        let mut mods = build_swift_padding_modifiers(self.ctx, node, self.env, None)?;
        mods.extend(build_frame_modifiers_inner(
            self.ctx,
            node,
            self.env,
            self.is_root,
            skip_aspect_ratio,
        )?);
        mods.push(SwiftMod::call("clipped", vec![]));
        mods.extend(build_background_modifiers(self.ctx, node, self.env)?);
        if let Some(m) = build_clip_shape_modifier(self.ctx, node, self.env, true, "0")? {
            mods.push(m);
        }
        if let Some(m) = build_shadow_modifier(self.ctx, node, self.env, "0")? {
            mods.push(m);
        }
        mods.extend(build_border_overlay(self.ctx, node, self.env, "0")?);
        mods.extend(build_swift_gesture_modifiers(
            self.ctx,
            node,
            self.env,
            self.actions,
            self.node_id,
            true,
        )?);
        mods.extend(build_swift_margin_modifiers(self.ctx, node, self.env)?);
        if let Some(alt_expr) = alt_label
            && !style.a11y_label.is_present()
        {
            mods.push(SwiftMod::call("accessibilityLabel", vec![(None, alt_expr)]));
        }
        Ok(mods)
    }

    pub(crate) fn container_chrome_pre_id_mods(
        &self,
        style: &CommonStyle<'a>,
        mut pre_id_mods: Vec<SwiftMod>,
    ) -> Result<Vec<SwiftMod>, CompileError> {
        let node = style.raw_node;
        pre_id_mods.extend(build_swift_padding_modifiers(
            self.ctx, node, self.env, None,
        )?);
        pre_id_mods.extend(build_frame_modifiers(
            self.ctx,
            node,
            self.env,
            self.is_root,
        )?);
        pre_id_mods.extend(build_background_modifiers(self.ctx, node, self.env)?);
        if let Some(m) = build_clip_shape_modifier(self.ctx, node, self.env, false, "0")? {
            pre_id_mods.push(m);
        }
        if let Some(m) = build_shadow_modifier(self.ctx, node, self.env, "0")? {
            pre_id_mods.push(m);
        }
        pre_id_mods.extend(build_border_overlay(self.ctx, node, self.env, "0")?);
        if let Some(m) = build_swift_layout_direction_modifier(self.ctx, node, self.env)? {
            pre_id_mods.push(m);
        }
        pre_id_mods.extend(build_swift_margin_modifiers(self.ctx, node, self.env)?);
        Ok(pre_id_mods)
    }

    pub(crate) fn disclosure_header_mods(
        &self,
        style: &CommonStyle<'a>,
    ) -> Result<Vec<SwiftMod>, CompileError> {
        let hdr = style.raw_node;
        let mut hdr_mods = Vec::new();
        hdr_mods.extend(build_swift_padding_modifiers(
            self.ctx, hdr, self.env, None,
        )?);
        hdr_mods.extend(build_background_modifiers(self.ctx, hdr, self.env)?);
        let has_radius = node_has_prop_or_state(hdr, "radius") || node_has_uneven_radius(hdr);
        if let Some(m) = build_clip_shape_modifier(self.ctx, hdr, self.env, has_radius, "0")? {
            hdr_mods.push(m);
        }
        if let Some(m) = build_swift_layout_direction_modifier(self.ctx, hdr, self.env)? {
            hdr_mods.push(m);
        }
        Ok(hdr_mods)
    }

    pub(crate) fn norm_has_flex(&self, child: &NormalizedNode<'a>) -> bool {
        node_or_control_flow_has_flex(child.style.raw_node)
    }

    pub(crate) fn norm_if_transition_spec(
        &self,
        child: &NormalizedNode<'a>,
    ) -> Option<(&'a str, f64)> {
        if_transition_spec(child.style.raw_node)
    }

    pub(crate) fn child_transition_animations(
        &self,
        child_ctx: &EmitCtx<'a>,
        children: &[&NormalizedNode<'a>],
    ) -> Result<Vec<SwiftMod>, CompileError> {
        let raw: Vec<&ViewNode> = children.iter().map(|ch| ch.style.raw_node).collect();
        build_swift_child_transition_animations(child_ctx, &raw, self.env)
    }

    pub(crate) fn state_if_transition_animation(
        &self,
        style: &CommonStyle<'a>,
    ) -> Result<Option<SwiftMod>, CompileError> {
        build_swift_state_if_transition_animation(self.ctx, style.raw_node, self.env)
    }

    pub(crate) fn collect_surface_mods(
        &self,
        style: &CommonStyle<'a>,
        cfg: &SwiftSurfaceConfig,
    ) -> Result<Vec<SwiftMod>, CompileError> {
        let node = style.raw_node;
        let mut mods = Vec::new();
        mods.extend(build_swift_padding_modifiers(
            self.ctx,
            node,
            self.env,
            cfg.default_padding.as_deref(),
        )?);
        if let Some(size) = &cfg.fallback_square_size {
            if style.width.is_present()
                || style.height.is_present()
                || style.min_width.is_present()
                || style.max_width.is_present()
                || style.min_height.is_present()
                || style.max_height.is_present()
                || style.aspect_ratio.is_present()
                || style.flex.is_present()
            {
                mods.extend(build_frame_modifiers(
                    self.ctx,
                    node,
                    self.env,
                    self.is_root,
                )?);
            } else {
                mods.push(SwiftMod::call(
                    "frame",
                    vec![
                        (Some("width"), size.clone()),
                        (Some("height"), size.clone()),
                    ],
                ));
            }
        } else {
            mods.extend(build_frame_modifiers(
                self.ctx,
                node,
                self.env,
                self.is_root,
            )?);
        }
        if !cfg.skip_background {
            mods.extend(build_background_modifiers(self.ctx, node, self.env)?);
        }
        if let Some(m) = build_clip_shape_modifier(
            self.ctx,
            node,
            self.env,
            cfg.always_clip,
            &cfg.default_radius,
        )? {
            mods.push(m);
        }
        if let Some(m) = build_shadow_modifier(self.ctx, node, self.env, &cfg.default_radius)? {
            mods.push(m);
        }
        mods.extend(build_border_overlay(
            self.ctx,
            node,
            self.env,
            &cfg.default_radius,
        )?);
        if cfg.include_gestures {
            mods.extend(build_swift_gesture_modifiers(
                self.ctx,
                node,
                self.env,
                self.actions,
                self.node_id,
                true,
            )?);
        }
        if cfg.include_margin {
            mods.extend(build_swift_margin_modifiers(self.ctx, node, self.env)?);
        }
        Ok(mods)
    }

    pub(crate) fn collect_container_mods(
        &self,
        style: &CommonStyle<'a>,
    ) -> Result<Vec<SwiftMod>, CompileError> {
        build_container_modifiers(
            self.ctx,
            style.raw_node,
            self.env,
            self.actions,
            self.node_id,
            self.is_root,
        )
    }

    pub(crate) fn collect_tail_mods(
        &self,
        style: &CommonStyle<'a>,
    ) -> Result<Vec<SwiftMod>, CompileError> {
        use super::ast::SwiftStmt;
        let node = style.raw_node;
        let mut mods = Vec::new();
        mods.extend(build_visual_effects_modifiers(self.ctx, node, self.env)?);
        mods.extend(build_swift_state_transition_animations(
            self.ctx, node, self.env,
        )?);
        if self.tracks_focus {
            if !matches!(
                node.kind,
                ViewKind::TextField | ViewKind::TextArea | ViewKind::PasswordField
            ) {
                mods.push(SwiftMod::call("focusable", vec![]));
            }
            mods.push(SwiftMod::call(
                "focused",
                vec![
                    (None, SwiftExpr::state_projected("__refinelFocused")),
                    (Some("equals"), self.view_id_expr.clone()),
                ],
            ));
        }
        if self.tracks_hover {
            mods.push(SwiftMod::closure_inline(
                "onHover",
                vec![],
                Some("hovering".to_string()),
                vec![SwiftBodyItem::stmt(SwiftStmt::IfElse {
                    cond: SwiftExpr::sym("hovering"),
                    then_body: vec![SwiftStmt::Expr(
                        SwiftExpr::sym("__refinelHovered")
                            .method("insert", vec![(None, self.view_id_expr.clone())]),
                    )],
                    else_body: Some(vec![SwiftStmt::Expr(
                        SwiftExpr::sym("__refinelHovered")
                            .method("remove", vec![(None, self.view_id_expr.clone())]),
                    )]),
                    inline_single: true,
                })],
            ));
        }
        if self.tracks_press {
            let drag = SwiftExpr::call(
                "DragGesture",
                vec![(Some("minimumDistance"), SwiftExpr::LitInt(0))],
            );
            let on_changed = SwiftExpr::TrailingClosureCall {
                callee: Box::new(drag.member("onChanged")),
                args: vec![],
                params: Some("_".to_string()),
                ret_ty: None,
                body: vec![SwiftStmt::Expr(
                    SwiftExpr::sym("__refinelPressed")
                        .method("insert", vec![(None, self.view_id_expr.clone())]),
                )],
                multiline: false,
            };
            let on_ended = SwiftExpr::TrailingClosureCall {
                callee: Box::new(on_changed.member("onEnded")),
                args: vec![],
                params: Some("_".to_string()),
                ret_ty: None,
                body: vec![SwiftStmt::Expr(
                    SwiftExpr::sym("__refinelPressed")
                        .method("remove", vec![(None, self.view_id_expr.clone())]),
                )],
                multiline: false,
            };
            mods.push(SwiftMod::call(
                "simultaneousGesture",
                vec![(None, on_ended)],
            ));
        }
        if let Some(anim) = &self.anim_mod {
            mods.push(anim.clone());
        }
        if let Some(flex) = build_flex_layout_value(self.ctx, node, self.env)? {
            mods.push(flex);
        }
        Ok(mods)
    }

    fn id_mod(&self) -> SwiftMod {
        SwiftMod::call("id", vec![(None, self.view_id_expr.clone())])
    }
}

fn finalize_swift_component<'a>(
    out: SwiftComponentOut,
    norm: &NormalizedNode<'a>,
    ctx: &SwiftLowerCtx<'_, 'a>,
) -> Result<SwiftView, CompileError> {
    match out {
        SwiftComponentOut::Leaf {
            view,
            surface,
            post_surface_mods,
        } => {
            let mut mods = ctx.collect_surface_mods(&norm.style, &surface)?;
            mods.extend(post_surface_mods);
            mods.push(ctx.id_mod());
            mods.extend(ctx.collect_tail_mods(&norm.style)?);
            Ok(view.with_modifiers(mods))
        }
        SwiftComponentOut::TwoSlotControl {
            outer_callee,
            outer_args,
            force_parens,
            inner_pre_stmts,
            inner_label,
            surface,
            outer_mods,
        } => {
            let surface_mods = ctx.collect_surface_mods(&norm.style, &surface)?;
            let decorated_label = inner_label.with_modifiers(surface_mods);
            let mut body: Vec<SwiftBodyItem> = inner_pre_stmts
                .into_iter()
                .map(SwiftBodyItem::Stmt)
                .collect();
            body.push(SwiftBodyItem::View(decorated_label));
            let mut mods = outer_mods;
            mods.push(ctx.id_mod());
            mods.extend(ctx.collect_tail_mods(&norm.style)?);
            Ok(SwiftView::Block {
                callee: outer_callee.to_string(),
                args: outer_args,
                force_parens,
                param: None,
                body,
                trailing: vec![],
                modifiers: mods,
                hang_modifiers: false,
            })
        }
        SwiftComponentOut::Container {
            view,
            pre_container_mods,
            post_tail_mods,
        } => {
            let mut mods = pre_container_mods;
            mods.extend(ctx.collect_container_mods(&norm.style)?);
            mods.push(ctx.id_mod());
            mods.extend(ctx.collect_tail_mods(&norm.style)?);
            mods.extend(post_tail_mods);
            Ok(view.with_modifiers(mods))
        }
        SwiftComponentOut::WithIdAndTail {
            view,
            pre_id_mods,
            post_id_mods,
        } => {
            let mut mods = pre_id_mods;
            mods.push(ctx.id_mod());
            mods.extend(post_id_mods);
            mods.extend(ctx.collect_tail_mods(&norm.style)?);
            Ok(view.with_modifiers(mods))
        }
        SwiftComponentOut::Structural(view) => Ok(view),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn wrap_swift_scroll_view<'a>(
    ctx: &EmitCtx<'a>,
    scroll: &refinel_core::view_ir::StatefulProp<'a>,
    on_refresh: &refinel_core::view_ir::StatefulProp<'a>,
    default_axis: refinel_core::ScrollAxis,
    supports_refresh: bool,
    inner: SwiftView,
    env: &HashMap<&'a str, ValueType>,
    actions: &HashMap<&'a str, &ActionDecl>,
) -> Result<SwiftView, CompileError> {
    use refinel_core::ScrollAxis;
    let make_sv = |axes: ScrollAxis| -> Result<SwiftView, CompileError> {
        let mut sv = SwiftView::block_call(
            "ScrollView",
            vec![(None, swift_scroll_axes_expr(axes))],
            vec![SwiftBodyItem::View(inner.clone())],
        );
        if (supports_refresh || matches!(axes, ScrollAxis::Vertical | ScrollAxis::Both))
            && let Some(m) =
                build_swift_on_refresh_modifier_for_prop(ctx, on_refresh, env, actions)?
        {
            sv = sv.with_modifiers([m]);
        }
        Ok(sv)
    };
    if scroll.has_state_override() {
        let mut branches = Vec::new();
        for (axis, kws) in [
            (ScrollAxis::Both, &["both"][..]),
            (ScrollAxis::Horizontal, &["horizontal"][..]),
            (ScrollAxis::Vertical, &["vertical", "true"][..]),
        ] {
            let cond = emit_prop_keyword_expr(
                ctx,
                scroll,
                env,
                |kw| SwiftExpr::LitBool(kws.iter().any(|k| kw.eq_ignore_ascii_case(k))),
                SwiftExpr::LitBool(default_axis == axis),
            )?;
            branches.push((cond, vec![SwiftBodyItem::View(make_sv(axis)?)]));
        }
        return Ok(SwiftView::IfChain {
            branches,
            else_body: Some(vec![SwiftBodyItem::View(inner)]),
        });
    }
    if default_axis != ScrollAxis::None {
        make_sv(default_axis)
    } else {
        Ok(inner)
    }
}

pub(crate) fn lower_norm_for_body<'b>(
    ctx: &EmitCtx<'b>,
    child: &NormalizedNode<'b>,
    env: &HashMap<&'b str, ValueType>,
    actions: &HashMap<&'b str, &'b ActionDecl>,
    loop_counter: &mut usize,
    loop_entries: &[String],
) -> Result<SwiftView, CompileError> {
    lower_view_node(
        ctx,
        child.style.raw_node,
        env,
        actions,
        false,
        loop_counter,
        loop_entries,
    )
}

pub(crate) fn lower_swift_overlay_children<'a>(
    ctx: &EmitCtx<'a>,
    children: &[NormalizedNode<'a>],
    env: &HashMap<&'a str, ValueType>,
    actions: &HashMap<&'a str, &ActionDecl>,
    loop_counter: &mut usize,
) -> Result<(Vec<SwiftBodyItem>, Vec<SwiftMod>), CompileError> {
    let child_ctx = EmitCtx {
        parent_flex_axis: None,
        ..*ctx
    };
    let raw_children: Vec<&ViewNode> = children.iter().map(|ch| ch.style.raw_node).collect();
    let mut body = Vec::with_capacity(raw_children.len());
    for child in &raw_children {
        body.push(SwiftBodyItem::View(lower_view_node(
            &child_ctx,
            child,
            env,
            actions,
            false,
            loop_counter,
            &[],
        )?));
    }
    let tr_mods = build_swift_child_transition_animations(&child_ctx, &raw_children, env)?;
    Ok((body, tr_mods))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_swift_sheet_chrome_mods<'a>(
    ctx: &EmitCtx<'a>,
    style: &CommonStyle<'a>,
    env: &HashMap<&'a str, ValueType>,
    state_ref: &SwiftExpr,
    no_dialog_open_guard: Option<&SwiftExpr>,
    dismiss_action: Option<(&str, &[refinel_core::ast::Expr])>,
    actions: &HashMap<&'a str, &ActionDecl>,
    radius: SwiftExpr,
    sheet_id: SwiftExpr,
    nested_dialog_mod: Option<SwiftMod>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let node = style.raw_node;
    let mut mods = Vec::new();
    let default_pad = [(None, SwiftExpr::LitInt(20))];
    mods.extend(build_swift_padding_modifiers(
        ctx,
        node,
        env,
        Some(&default_pad),
    )?);
    if style.max_height.is_present() {
        let max_h = emit_prop_dimension(ctx, &style.max_height, env, SwiftExpr::LitInt(0))?;
        mods.push(SwiftMod::call(
            "frame",
            vec![(
                Some("maxHeight"),
                SwiftExpr::call("CGFloat", vec![(None, max_h)]),
            )],
        ));
    }
    if let Some(m) = build_swift_layout_direction_modifier(ctx, node, env)? {
        mods.push(m);
    }
    if style.backdrop_blur.is_present()
        && let Some(m) = build_backdrop_blur_only_modifier_with_shape(ctx, node, env, None)?
    {
        mods.push(m);
    }
    if style.clip.is_present()
        && let Some(m) = build_clip_shape_modifier(ctx, node, env, false, "16")?
    {
        mods.push(m);
    }
    if (style.shadow.is_present()
        || style.shadow_color.is_present()
        || style.shadow_x.is_present()
        || style.shadow_y.is_present()
        || style.shadow_blur.is_present()
        || style.shadow_spread.is_present())
        && let Some(m) = build_shadow_modifier(ctx, node, env, "16")?
    {
        mods.push(m);
    }
    mods.extend(build_border_overlay(ctx, node, env, "16")?);
    if style.opacity.is_present() {
        let op = emit_stateful_expr_for_prop(
            ctx,
            &style.opacity,
            env,
            SwiftExpr::LitDouble(1.0),
            |v| emit_opacity_value_swift(ctx, v, env),
        )?;
        mods.push(SwiftMod::call("opacity", vec![(None, op)]));
    }
    mods.push(macos_cancel_button_mod(
        state_ref,
        no_dialog_open_guard,
        dismiss_action,
        actions,
        env,
        ctx,
    )?);
    if let Some(dm) = nested_dialog_mod {
        mods.push(dm);
    }
    if node_has_uneven_radius(node) {
        let shape = emit_corner_shape_swift(ctx, node, env, "16")?;
        mods.push(SwiftMod::call("clipShape", vec![(None, shape)]));
        mods.push(SwiftMod::call(
            "presentationCornerRadius",
            vec![(None, SwiftExpr::LitInt(0))],
        ));
    } else {
        mods.push(SwiftMod::call(
            "presentationCornerRadius",
            vec![(None, radius)],
        ));
    }
    if style.bg.is_present() {
        if bg_has_radial_gradient(node) {
            mods.push(build_background_view_builder_modifier_with_shape(
                ctx,
                node,
                env,
                "presentationBackground",
                None,
            )?);
        } else {
            let bg_expr = emit_bg_shape_style_expr(ctx, node, env)?;
            mods.push(SwiftMod::call(
                "presentationBackground",
                vec![(None, bg_expr)],
            ));
        }
    } else {
        mods.push(SwiftMod::call(
            "presentationBackground",
            vec![(
                None,
                SwiftExpr::call(
                    "RefinelTokens.dynamicColor",
                    vec![
                        (Some("light"), SwiftExpr::LitStr("#FFFFFF".to_string())),
                        (Some("dark"), SwiftExpr::LitStr("#1C1C1E".to_string())),
                    ],
                ),
            )],
        ));
    }
    mods.push(SwiftMod::PlatformIf {
        cond: "os(iOS)",
        then_mods: vec![
            SwiftMod::call(
                "presentationDetents",
                vec![(
                    None,
                    SwiftExpr::ListLit(vec![
                        SwiftExpr::DotCase("medium"),
                        SwiftExpr::DotCase("large"),
                    ]),
                )],
            ),
            SwiftMod::call(
                "presentationDragIndicator",
                vec![(None, SwiftExpr::DotCase("hidden"))],
            ),
        ],
        else_mods: vec![],
    });
    mods.push(SwiftMod::call("id", vec![(None, sheet_id)]));
    Ok(mods)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_swift_dialog_card_mods<'a>(
    ctx: &EmitCtx<'a>,
    style: &CommonStyle<'a>,
    env: &HashMap<&'a str, ValueType>,
    state_ref: &SwiftExpr,
    static_dismissible: Option<bool>,
    dynamic_dismissible: Option<&SwiftExpr>,
    dismiss_action: Option<(&str, &[refinel_core::ast::Expr])>,
    actions: &HashMap<&'a str, &ActionDecl>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let node = style.raw_node;
    let mut card_mods = Vec::new();
    let default_pad = [(None, SwiftExpr::LitInt(20))];
    card_mods.extend(build_swift_padding_modifiers(
        ctx,
        node,
        env,
        Some(&default_pad),
    )?);
    let max_w = emit_prop_dimension(ctx, &style.max_width, env, SwiftExpr::LitInt(420))?;
    let fixed_w = node
        .prop("width")
        .filter(|p| !p.is_fill() && p.percent().is_none())
        .map(|p| emit_dimension_prop(ctx, &p.value, env))
        .transpose()?;
    if let Some(w) = fixed_w {
        card_mods.push(SwiftMod::call(
            "frame",
            vec![(
                Some("width"),
                SwiftExpr::call(
                    "Swift.min",
                    vec![
                        (None, SwiftExpr::call("CGFloat", vec![(None, w)])),
                        (None, SwiftExpr::call("CGFloat", vec![(None, max_w)])),
                    ],
                ),
            )],
        ));
    } else {
        card_mods.push(SwiftMod::call(
            "frame",
            vec![(
                Some("maxWidth"),
                SwiftExpr::call("CGFloat", vec![(None, max_w)]),
            )],
        ));
    }
    if style.max_height.is_present() {
        let max_h = emit_prop_dimension(ctx, &style.max_height, env, SwiftExpr::LitInt(0))?;
        card_mods.push(SwiftMod::call(
            "frame",
            vec![(
                Some("maxHeight"),
                SwiftExpr::call("CGFloat", vec![(None, max_h)]),
            )],
        ));
    }
    if style.bg.is_present() {
        let dialog_shape = if swift_node_will_statically_clip(node, true) {
            None
        } else {
            Some(emit_corner_shape_swift(ctx, node, env, "16")?)
        };
        card_mods.extend(build_background_modifiers_with_shape(
            ctx,
            node,
            env,
            dialog_shape.as_ref(),
        )?);
    } else if style.backdrop_blur.is_present() {
        let dialog_shape = if swift_node_will_statically_clip(node, true) {
            None
        } else {
            Some(emit_corner_shape_swift(ctx, node, env, "16")?)
        };
        if let Some(m) =
            build_backdrop_blur_only_modifier_with_shape(ctx, node, env, dialog_shape.as_ref())?
        {
            card_mods.push(m);
        }
    } else {
        let default_bg = SwiftExpr::call(
            "RefinelTokens.dynamicColor",
            vec![
                (Some("light"), SwiftExpr::LitStr("#FFFFFF".to_string())),
                (Some("dark"), SwiftExpr::LitStr("#1C1C1E".to_string())),
            ],
        );
        if swift_node_will_statically_clip(node, true) {
            card_mods.push(SwiftMod::call("background", vec![(None, default_bg)]));
        } else {
            let shape = emit_corner_shape_swift(ctx, node, env, "16")?;
            card_mods.push(SwiftMod::call(
                "background",
                vec![(None, default_bg), (Some("in"), shape)],
            ));
        }
    }
    if static_dismissible != Some(false) {
        card_mods.push(macos_cancel_button_mod(
            state_ref,
            dynamic_dismissible,
            dismiss_action,
            actions,
            env,
            ctx,
        )?);
    }
    if let Some(m) = build_clip_shape_modifier(ctx, node, env, true, "16")? {
        card_mods.push(m);
    }
    if let Some(m) = build_shadow_modifier(ctx, node, env, "16")? {
        card_mods.push(m);
    }
    card_mods.extend(build_border_overlay(ctx, node, env, "16")?);
    if style.opacity.is_present() {
        let op = emit_stateful_expr_for_prop(
            ctx,
            &style.opacity,
            env,
            SwiftExpr::LitDouble(1.0),
            |v| emit_opacity_value_swift(ctx, v, env),
        )?;
        card_mods.push(SwiftMod::call("opacity", vec![(None, op)]));
    }
    if let Some(m) = build_swift_layout_direction_modifier(ctx, node, env)? {
        card_mods.push(m);
    }
    card_mods.push(SwiftMod::call(
        "padding",
        vec![
            (None, SwiftExpr::DotCase("horizontal")),
            (None, SwiftExpr::LitInt(24)),
        ],
    ));
    card_mods.push(SwiftMod::call(
        "accessibilityAddTraits",
        vec![(None, SwiftExpr::DotCase("isModal"))],
    ));
    Ok(card_mods)
}

pub(crate) fn lower_view_node<'a>(
    ctx: &EmitCtx<'a>,
    node: &'a ViewNode,
    env: &HashMap<&'a str, ValueType>,
    actions: &HashMap<&'a str, &'a ActionDecl>,
    is_root: bool,
    loop_counter: &mut usize,
    loop_entries: &[String],
) -> Result<SwiftView, CompileError> {
    let has_state_vis = node.states.iter().any(|s| s.prop("visible").is_some());
    if has_state_vis {
        let vis_expr = emit_stateful_bool_prop(ctx, node, "visible", env, true)?;
        let inner =
            lower_view_node_inner(ctx, node, env, actions, is_root, loop_counter, loop_entries)?;
        return Ok(SwiftView::IfElse {
            cond: vis_expr,
            then_body: vec![SwiftBodyItem::View(inner)],
            else_body: None,
        });
    }
    if let Some(vis_prop) = node.prop("visible") {
        match &vis_prop.value {
            PropValue::Literal(LiteralValue::Bool(false)) => {
                return Ok(SwiftView::EmptyView);
            }
            PropValue::Expr { expr, .. } => {
                let cond_code = emit_expr(expr, env, Some(&ValueType::Bool), ctx)?;
                let inner = lower_view_node_inner(
                    ctx,
                    node,
                    env,
                    actions,
                    is_root,
                    loop_counter,
                    loop_entries,
                )?;
                return Ok(SwiftView::IfElse {
                    cond: cond_code,
                    then_body: vec![SwiftBodyItem::View(inner)],
                    else_body: None,
                });
            }
            _ => {}
        }
    }
    lower_view_node_inner(ctx, node, env, actions, is_root, loop_counter, loop_entries)
}

fn lower_view_node_inner<'a>(
    ctx: &EmitCtx<'a>,
    node: &'a ViewNode,
    env: &HashMap<&'a str, ValueType>,
    actions: &HashMap<&'a str, &'a ActionDecl>,
    is_root: bool,
    loop_counter: &mut usize,
    loop_entries: &[String],
) -> Result<SwiftView, CompileError> {
    let node_id = node.id.as_deref().unwrap_or("");
    let view_id_expr = emit_swift_view_id_expr(node_id, loop_entries);
    let node_ctx = EmitCtx {
        current_view_id_expr: Some(&view_id_expr),
        loop_entries,
        ..*ctx
    };
    let interaction_targets = node_ctx
        .screen
        .map(|screen| refinel_core::collect_view_interaction_targets(&screen.view))
        .unwrap_or_default();
    let tracks_hover = interaction_targets.hovered.contains(node_id);
    let tracks_press = interaction_targets.pressed.contains(node_id);
    let tracks_focus = interaction_targets.focused.contains(node_id);
    let replay_animations = node_ctx.screen.is_some_and(|screen| {
        screen.actions.iter().any(|a| a.body.contains_animate())
            || refinel_core::view_has_animation_trigger(&screen.view)
    });
    let anim_mod = swift_animation_modifier_stateful(&node_ctx, node, env, replay_animations)?;

    let normalized = NormalizedNode::from_view_node(node, is_root);
    let mut lower = SwiftLowerCtx {
        ctx: &node_ctx,
        env,
        actions,
        is_root,
        view_id_expr: view_id_expr.clone(),
        node_id,
        tracks_hover,
        tracks_press,
        tracks_focus,
        anim_mod,
        loop_counter,
        loop_entries,
    };
    let comp_out = crate::components::dispatch_swiftui(&normalized, &mut lower)?;
    finalize_swift_component(comp_out, &normalized, &lower)
}
