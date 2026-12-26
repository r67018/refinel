use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeNode,
    KotlinExpr, KotlinStmt, KotlinTemplatePart,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftStmt, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::ast::{ValueType, ViewKind};
use refinel_core::view_ir::*;
use refinel_core::{CompileError, infer_expr_type};

pub struct IfComponent;

#[derive(Debug, Clone, Copy)]
pub struct IfReceipt {
    pub transition: crate::PropReceipt,
    pub duration: crate::PropReceipt,
}

fn if_swiftui_receipt(ir: &IfIr<'_>) -> IfReceipt {
    IfReceipt {
        transition: crate::emit::swiftui::emit_prop_receipt(&ir.transition),
        duration: crate::emit::swiftui::emit_prop_receipt(&ir.duration),
    }
}

fn if_compose_receipt(ir: &IfIr<'_>) -> IfReceipt {
    IfReceipt {
        transition: crate::emit::compose::emit_prop_receipt(&ir.transition),
        duration: crate::emit::compose::emit_prop_receipt(&ir.duration),
    }
}

impl IfComponent {
    fn lower_swiftui_inner<'a>(
        ir: &IfIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let IfIr {
            condition,
            transition,
            duration,
            then_branch,
            else_branch,
        } = ir;
        let ctx = c.ctx;
        let app = ctx.app;
        let env = c.env;
        let is_root = c.is_root;
        let cond = (*condition)
            .ok_or_else(|| CompileError::Internal("if view node missing condition".to_string()))?;
        let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), ctx)?;
        let group_ctor = if swift_shadows_type(app, "Group") {
            "SwiftUI.Group"
        } else {
            "Group"
        };
        if let Some((tr_kw, dur_ms)) = transition
            .is_present()
            .then(|| c.norm_if_transition_spec(norm))
            .flatten()
        {
            let tr_expr = if transition.has_state_override() {
                emit_prop_keyword_expr(
                    ctx,
                    transition,
                    env,
                    swift_transition_expr,
                    swift_transition_expr(tr_kw),
                )?
            } else {
                swift_transition_expr(tr_kw)
            };
            let dur_sec_expr = if duration.is_present() {
                let d_ms = emit_prop_double(ctx, duration, env, SwiftExpr::LitDouble(dur_ms))?;
                Some(SwiftExpr::ui_binary(
                    "/",
                    as_swift_double(d_ms),
                    SwiftExpr::LitDouble(1000.0),
                ))
            } else {
                None
            };
            let then_child = then_branch.as_deref().ok_or_else(|| {
                CompileError::Internal("if view node missing then branch".to_string())
            })?;
            let child_needs_group =
                matches!(then_child.effective_kind, ViewKind::If | ViewKind::For)
                    || then_child.style.visible.is_present();
            let child_view = c.lower_norm_child(then_child, ctx, env, is_root)?;
            let mut then_mods = vec![SwiftMod::call("transition", vec![(None, tr_expr.clone())])];
            if let Some(d_sec) = &dur_sec_expr {
                then_mods.push(SwiftMod::call(
                    "animation",
                    vec![
                        (
                            None,
                            SwiftExpr::dot_call(
                                "easeInOut",
                                vec![(Some("duration"), d_sec.clone())],
                            ),
                        ),
                        (Some("value"), cond_code.clone()),
                    ],
                ));
            }
            let then_view = if child_needs_group {
                SwiftView::block(group_ctor, vec![SwiftBodyItem::View(child_view)])
            } else {
                child_view
            }
            .with_modifiers(then_mods);
            let else_body = if let Some(else_child) = else_branch.as_deref() {
                let else_needs_group =
                    matches!(else_child.effective_kind, ViewKind::If | ViewKind::For)
                        || else_child.style.visible.is_present();
                let ev = c.lower_norm_child(else_child, ctx, env, is_root)?;
                let mut e_mods = vec![SwiftMod::call("transition", vec![(None, tr_expr)])];
                if let Some(d_sec) = &dur_sec_expr {
                    e_mods.push(SwiftMod::call(
                        "animation",
                        vec![
                            (
                                None,
                                SwiftExpr::dot_call(
                                    "easeInOut",
                                    vec![(Some("duration"), d_sec.clone())],
                                ),
                            ),
                            (Some("value"), cond_code.clone()),
                        ],
                    ));
                }
                let wrapped = if else_needs_group {
                    SwiftView::block(group_ctor, vec![SwiftBodyItem::View(ev)])
                } else {
                    ev
                }
                .with_modifiers(e_mods);
                Some(vec![SwiftBodyItem::View(wrapped)])
            } else {
                None
            };
            Ok(SwiftComponentOut::Structural(SwiftView::IfElse {
                cond: cond_code,
                then_body: vec![SwiftBodyItem::View(then_view)],
                else_body,
            }))
        } else {
            let then_child = then_branch.as_deref().ok_or_else(|| {
                CompileError::Internal("if view node missing then branch".to_string())
            })?;
            let then_view = c.lower_norm_child(then_child, ctx, env, is_root)?;
            let else_body = if let Some(else_child) = else_branch.as_deref() {
                Some(vec![SwiftBodyItem::View(
                    c.lower_norm_child(else_child, ctx, env, is_root)?,
                )])
            } else {
                None
            };
            let view = SwiftView::block(
                group_ctor,
                vec![SwiftBodyItem::View(SwiftView::IfElse {
                    cond: cond_code,
                    then_body: vec![SwiftBodyItem::View(then_view)],
                    else_body,
                })],
            );
            let mut post_id_mods = Vec::new();
            if let Some(m) = c.state_if_transition_animation(norm)? {
                post_id_mods.push(m);
            }
            // Conditional control flow is layout-transparent (like Compose `key {}` and
            // Studio's branch passthrough); its `:id` is not a rendered surface.
            Ok(SwiftComponentOut::Structural(
                view.with_modifiers(post_id_mods),
            ))
        }
    }

    fn lower_compose_inner<'a>(
        ir: &IfIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;

        let IfIr {
            condition,
            transition,
            duration,
            then_branch,
            else_branch,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        let is_root = c.is_root;
        let test_tag = c.test_tag;
        let cond = (*condition)
            .ok_or_else(|| CompileError::Internal("if view node missing condition".to_string()))?;
        let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), &ctx.emit)?;
        let mut deps = vec![ComposeDep::If];
        if let Some(tr) = transition
            .is_present()
            .then(|| c.if_transition_kind_norm(norm))
            .flatten()
        {
            deps.push(ComposeDep::Transition);
            match tr {
                "fade" => deps.push(ComposeDep::TransitionFade),
                "scale" => {
                    deps.push(ComposeDep::TransitionScale);
                    deps.push(ComposeDep::TransitionFade);
                }
                "slide-up" | "slide-down" => {
                    deps.push(ComposeDep::TransitionSlideV);
                    deps.push(ComposeDep::TransitionFade);
                }
                "slide-left" | "slide-right" => {
                    deps.push(ComposeDep::TransitionSlideH);
                    deps.push(ComposeDep::TransitionFade);
                }
                _ => {}
            }
            let static_dur = c.if_transition_duration_ms_norm(norm);
            let dur_expr = if duration.is_present() {
                emit_prop_int(&ctx.emit, duration, env, KotlinExpr::LitInt(static_dur))?
            } else {
                KotlinExpr::LitInt(static_dur)
            };
            let easing_expr = || {
                KotlinExpr::call(
                    "CubicBezierEasing",
                    vec![
                        (None, KotlinExpr::LitFloat(0.4)),
                        (None, KotlinExpr::LitFloat(0.0)),
                        (None, KotlinExpr::LitFloat(0.2)),
                        (None, KotlinExpr::LitFloat(1.0)),
                    ],
                )
            };
            let tween_expr = || {
                KotlinExpr::call(
                    "tween",
                    vec![(None, dur_expr.clone()), (Some("easing"), easing_expr())],
                )
            };
            let rtl_offset = |then_expr: KotlinExpr, else_expr: KotlinExpr| KotlinExpr::Lambda {
                params: None,
                body: vec![KotlinStmt::Expr(KotlinExpr::if_else(
                    KotlinExpr::sym("__isRtl"),
                    then_expr,
                    else_expr,
                ))],
                multiline: false,
            };
            let it_sym = KotlinExpr::sym("it");
            let neg_it = KotlinExpr::ui_unary("-", KotlinExpr::sym("it"));
            let (enter_expr, exit_expr) = match tr {
                "fade" => (
                    KotlinExpr::call("fadeIn", vec![(None, tween_expr())]),
                    KotlinExpr::call("fadeOut", vec![(None, tween_expr())]),
                ),
                "scale" => (
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "scaleIn",
                            vec![
                                (None, tween_expr()),
                                (Some("initialScale"), KotlinExpr::LitFloat(0.85)),
                            ],
                        ),
                        KotlinExpr::call("fadeIn", vec![(None, tween_expr())]),
                    ),
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "scaleOut",
                            vec![
                                (None, tween_expr()),
                                (Some("targetScale"), KotlinExpr::LitFloat(0.85)),
                            ],
                        ),
                        KotlinExpr::call("fadeOut", vec![(None, tween_expr())]),
                    ),
                ),
                "slide-up" => (
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "slideInVertically",
                            vec![
                                (None, tween_expr()),
                                (
                                    Some("initialOffsetY"),
                                    KotlinExpr::Lambda {
                                        params: None,
                                        body: vec![KotlinStmt::Expr(it_sym.clone())],
                                        multiline: false,
                                    },
                                ),
                            ],
                        ),
                        KotlinExpr::call("fadeIn", vec![(None, tween_expr())]),
                    ),
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "slideOutVertically",
                            vec![
                                (None, tween_expr()),
                                (
                                    Some("targetOffsetY"),
                                    KotlinExpr::Lambda {
                                        params: None,
                                        body: vec![KotlinStmt::Expr(it_sym)],
                                        multiline: false,
                                    },
                                ),
                            ],
                        ),
                        KotlinExpr::call("fadeOut", vec![(None, tween_expr())]),
                    ),
                ),
                "slide-down" => (
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "slideInVertically",
                            vec![
                                (None, tween_expr()),
                                (
                                    Some("initialOffsetY"),
                                    KotlinExpr::Lambda {
                                        params: None,
                                        body: vec![KotlinStmt::Expr(neg_it.clone())],
                                        multiline: false,
                                    },
                                ),
                            ],
                        ),
                        KotlinExpr::call("fadeIn", vec![(None, tween_expr())]),
                    ),
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "slideOutVertically",
                            vec![
                                (None, tween_expr()),
                                (
                                    Some("targetOffsetY"),
                                    KotlinExpr::Lambda {
                                        params: None,
                                        body: vec![KotlinStmt::Expr(neg_it)],
                                        multiline: false,
                                    },
                                ),
                            ],
                        ),
                        KotlinExpr::call("fadeOut", vec![(None, tween_expr())]),
                    ),
                ),
                "slide-left" => (
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "slideInHorizontally",
                            vec![
                                (None, tween_expr()),
                                (
                                    Some("initialOffsetX"),
                                    rtl_offset(neg_it.clone(), it_sym.clone()),
                                ),
                            ],
                        ),
                        KotlinExpr::call("fadeIn", vec![(None, tween_expr())]),
                    ),
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "slideOutHorizontally",
                            vec![
                                (None, tween_expr()),
                                (Some("targetOffsetX"), rtl_offset(neg_it, it_sym)),
                            ],
                        ),
                        KotlinExpr::call("fadeOut", vec![(None, tween_expr())]),
                    ),
                ),
                "slide-right" => (
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "slideInHorizontally",
                            vec![
                                (None, tween_expr()),
                                (
                                    Some("initialOffsetX"),
                                    rtl_offset(it_sym.clone(), neg_it.clone()),
                                ),
                            ],
                        ),
                        KotlinExpr::call("fadeIn", vec![(None, tween_expr())]),
                    ),
                    KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call(
                            "slideOutHorizontally",
                            vec![
                                (None, tween_expr()),
                                (Some("targetOffsetX"), rtl_offset(it_sym, neg_it)),
                            ],
                        ),
                        KotlinExpr::call("fadeOut", vec![(None, tween_expr())]),
                    ),
                ),
                _ => (
                    KotlinExpr::call("fadeIn", vec![(None, tween_expr())]),
                    KotlinExpr::call("fadeOut", vec![(None, tween_expr())]),
                ),
            };
            let mut key_body = Vec::new();
            if matches!(tr, "slide-left" | "slide-right") {
                key_body.push(ComposeBodyItem::stmt(KotlinStmt::val(
                    "__isRtl",
                    KotlinExpr::ui_binary(
                        "==",
                        KotlinExpr::sym("LocalLayoutDirection.current"),
                        KotlinExpr::sym("LayoutDirection.Rtl"),
                    ),
                )));
            }
            let then_child = then_branch.as_deref().ok_or_else(|| {
                CompileError::Internal("if view node missing then branch".to_string())
            })?;
            if let Some(else_child) = else_branch.as_deref() {
                deps.push(ComposeDep::AnimatedContent);
                let then_ui = c.lower_norm_child(then_child, env, key_suffix, is_root)?;
                let else_ui = c.lower_norm_child(else_child, env, key_suffix, is_root)?;
                key_body.push(ComposeBodyItem::Node(ComposeNode::Call {
                    callee: "AnimatedContent".to_string(),
                    args: vec![
                        (Some("targetState"), ComposeArgValue::Expr(cond_code)),
                        (
                            Some("transitionSpec"),
                            ComposeArgValue::Lambda(ComposeLambda::inline_stmts(vec![
                                KotlinStmt::Expr(KotlinExpr::infix(
                                    "togetherWith",
                                    enter_expr.grouped(),
                                    exit_expr.grouped(),
                                )),
                            ])),
                        ),
                        (Some("label"), ComposeArgValue::Expr(test_tag.clone())),
                    ],
                    single_line: false,
                    trailing_param: Some("__branch".to_string()),
                    body: Some(vec![ComposeBodyItem::Node(ComposeNode::IfElse {
                        cond: KotlinExpr::sym("__branch"),
                        then_body: vec![ComposeBodyItem::Node(then_ui)],
                        else_body: Some(vec![ComposeBodyItem::Node(else_ui)]),
                        deps: Vec::new(),
                    })]),
                    deps: Vec::new(),
                }));
            } else {
                deps.push(ComposeDep::AnimatedVisibility);
                let av_fn = if matches!(norm.placement, Placement::StackItem { .. }) {
                    "AnimatedVisibility"
                } else {
                    "androidx.compose.animation.AnimatedVisibility"
                };
                let then_ui = c.lower_norm_child(then_child, env, key_suffix, false)?;
                key_body.push(ComposeBodyItem::Node(ComposeNode::call_multi(
                    av_fn,
                    vec![
                        (Some("visible"), ComposeArgValue::Expr(cond_code)),
                        (Some("enter"), ComposeArgValue::Expr(enter_expr)),
                        (Some("exit"), ComposeArgValue::Expr(exit_expr)),
                    ],
                    Some(vec![ComposeBodyItem::Node(then_ui)]),
                    Vec::new(),
                )));
            }
            Ok(ComposeComponentOut::Structural(ComposeNode::Call {
                callee: "key".to_string(),
                args: vec![(None, ComposeArgValue::Expr(test_tag.clone()))],
                single_line: true,
                trailing_param: None,
                body: Some(key_body),
                deps,
            }))
        } else {
            let then_child = then_branch.as_deref().ok_or_else(|| {
                CompileError::Internal("if view node missing then branch".to_string())
            })?;
            let then_ui = c.lower_norm_child(then_child, env, key_suffix, is_root)?;
            let else_body = if let Some(else_child) = else_branch.as_deref() {
                Some(vec![ComposeBodyItem::Node(
                    c.lower_norm_child(else_child, env, key_suffix, is_root)?,
                )])
            } else {
                None
            };
            Ok(ComposeComponentOut::Structural(ComposeNode::Call {
                callee: "key".to_string(),
                args: vec![(None, ComposeArgValue::Expr(test_tag.clone()))],
                single_line: true,
                trailing_param: None,
                body: Some(vec![ComposeBodyItem::Node(ComposeNode::IfElse {
                    cond: cond_code,
                    then_body: vec![ComposeBodyItem::Node(then_ui)],
                    else_body,
                    deps: Vec::new(),
                })]),
                deps,
            }))
        }
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "if_branch_switching_and_transition",
            rfl: r##"(app IfContractApp
  (state shown :bool false)
  (screen Home
    (view
      (vstack :id "root"
        (if :id "cond" :transition :fade shown
          (text :id "yes_text" :value "Visible")
          (text :id "no_text" :value "Hidden"))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("no_text"),
                ContractStep::ExpectNodeAbsent("yes_text"),
                ContractStep::SetBool {
                    state: "shown",
                    value: true,
                },
                ContractStep::ExpectNodeExists("yes_text"),
                ContractStep::ExpectNodeAbsent("no_text"),
            ],
            swift_must_contain: &["if shown", ".transition("],
            compose_must_contain: &["AnimatedContent(", "fadeIn("],
        }]
    }
}

impl NativeComponent for IfComponent {
    type Ir<'a> = IfIr<'a>;
    type Receipt = IfReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::If];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, if_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, if_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}

pub struct ForComponent;

#[derive(Debug, Clone, Copy)]
pub struct ForReceipt {}

fn for_swiftui_receipt(_ir: &ForIr<'_>) -> ForReceipt {
    ForReceipt {}
}

fn for_compose_receipt(_ir: &ForIr<'_>) -> ForReceipt {
    ForReceipt {}
}

impl ForComponent {
    fn lower_swiftui_inner<'a>(
        ir: &ForIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::screen::*;

        let ForIr { for_loop, body } = ir;
        let _norm_id = norm.id;
        let ctx = c.ctx;
        let app = ctx.app;
        let env = c.env;
        let loop_entries = c.loop_entries;
        let for_loop = (*for_loop)
            .ok_or_else(|| CompileError::Internal("for view node missing for_loop".to_string()))?;
        let body_norm = body.as_deref().ok_or_else(|| {
            CompileError::Internal("for view node missing body child".to_string())
        })?;
        let items_ty = infer_expr_type(ctx.app, ctx.screen, &for_loop.items, env, None);
        let elem_ty = match &items_ty {
            Some(ValueType::List(inner)) => Some((**inner).clone()),
            _ => None,
        };
        let items_code = emit_expr(&for_loop.items, env, items_ty.as_ref(), ctx)?;
        let item_ident = swift_ident(&for_loop.item_name);

        let mut loop_env = env.clone();
        if let Some(ty) = &elem_ty {
            loop_env.insert(for_loop.item_name.as_str(), ty.clone());
        }
        let mut loop_locals: Vec<&str> = ctx.local_names.to_vec();
        loop_locals.push(for_loop.item_name.as_str());
        let loop_ctx = EmitCtx {
            local_names: &loop_locals,
            ..*ctx
        };

        let entry_idx = *c.loop_counter;
        *c.loop_counter += 1;
        let entry_var = format!("__entry{entry_idx}");

        let data_expr = if let Some(key_expr) = &for_loop.key {
            let key_code = emit_expr(key_expr, &loop_env, None, &loop_ctx)?;
            let param_sig = match &elem_ty {
                Some(t) => format!("({item_ident}: {})", swift_type(t)),
                None => item_ident.clone(),
            };
            SwiftExpr::call(
                "RefinelRuntime.keyedItems",
                vec![
                    (None, items_code),
                    (
                        None,
                        SwiftExpr::Closure {
                            params: Some(param_sig),
                            ret_ty: None,
                            body: vec![SwiftStmt::Expr(key_code)],
                            multiline: false,
                        },
                    ),
                ],
            )
        } else {
            SwiftExpr::call("RefinelRuntime.indexedItems", vec![(None, items_code)])
        };

        let mut next_entries = loop_entries.to_vec();
        next_entries.push(entry_var.clone());
        let body_view = crate::swiftui::pipeline::lower_norm_for_body(
            &loop_ctx,
            body_norm,
            &loop_env,
            c.actions,
            c.loop_counter,
            &next_entries,
        )?;
        let foreach_ctor = if swift_shadows_type(app, "ForEach") {
            "SwiftUI.ForEach"
        } else {
            "ForEach"
        };
        Ok(SwiftComponentOut::Structural(SwiftView::Block {
            callee: foreach_ctor.to_string(),
            args: vec![(None, data_expr)],
            force_parens: true,
            param: Some(entry_var.clone()),
            body: vec![
                SwiftBodyItem::stmt(SwiftStmt::Let {
                    name: item_ident,
                    ty: None,
                    value: SwiftExpr::sym(&entry_var).member("value"),
                }),
                SwiftBodyItem::View(body_view),
            ],
            trailing: Vec::new(),
            modifiers: Vec::new(),
            hang_modifiers: false,
        }))
    }

    fn lower_compose_inner<'a>(
        ir: &ForIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;

        let ForIr { for_loop, body } = ir;
        let _norm_id = norm.id;
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        let node_id = c.node_id;
        let for_loop = (*for_loop)
            .ok_or_else(|| CompileError::Internal("for view node missing loop info".to_string()))?;
        let body_norm = body.as_deref().ok_or_else(|| {
            CompileError::Internal("for view node missing body child".to_string())
        })?;
        let items_ty = infer_expr_type(ctx.app, ctx.emit.screen, &for_loop.items, env, None);
        let elem_ty = match &items_ty {
            Some(ValueType::List(inner)) => (**inner).clone(),
            _ => {
                return Err(CompileError::Internal(format!(
                    "for view node '{node_id}' items expression did not infer to a list type"
                )));
            }
        };
        let items_code = emit_expr(&for_loop.items, env, items_ty.as_ref(), &ctx.emit)?;
        let item_ident = kotlin_ident(&for_loop.item_name);
        let key_var = ctx.emit.next_for_key_var();

        let shadow_len = ctx.emit.shadow_len();
        let mut loop_env = env.clone();
        loop_env.insert(for_loop.item_name.as_str(), elem_ty);
        ctx.emit.push_shadow(&for_loop.item_name);

        let mut next_suffix = key_suffix.map(|s| s.to_vec()).unwrap_or_default();
        next_suffix.push(KotlinTemplatePart::Lit("#".to_string()));
        next_suffix.push(KotlinTemplatePart::Expr(KotlinExpr::sym(&key_var)));

        let res = if let Some(key_expr) = &for_loop.key {
            let key_code = emit_expr(key_expr, &loop_env, None, &ctx.emit)?;
            let body_ui = c.lower_norm_child(body_norm, &loop_env, Some(&next_suffix), false)?;
            Ok(ComposeNode::ForIn {
                pattern: item_ident,
                iter: items_code,
                body: vec![
                    ComposeBodyItem::stmt(KotlinStmt::val(key_var.clone(), key_code)),
                    ComposeBodyItem::Node(ComposeNode::Call {
                        callee: "key".to_string(),
                        args: vec![(None, ComposeArgValue::Expr(KotlinExpr::sym(&key_var)))],
                        single_line: true,
                        trailing_param: None,
                        body: Some(vec![ComposeBodyItem::Node(body_ui)]),
                        deps: Vec::new(),
                    }),
                ],
                deps: vec![ComposeDep::For],
            })
        } else {
            let body_ui = c.lower_norm_child(body_norm, &loop_env, Some(&next_suffix), false)?;
            Ok(ComposeNode::ForEachIndexed {
                iter: items_code,
                paren_iter: true,
                index_var: key_var.clone(),
                item_var: item_ident,
                pre_stmts: Vec::new(),
                body: vec![ComposeBodyItem::Node(ComposeNode::Call {
                    callee: "key".to_string(),
                    args: vec![(None, ComposeArgValue::Expr(KotlinExpr::sym(&key_var)))],
                    single_line: true,
                    trailing_param: None,
                    body: Some(vec![ComposeBodyItem::Node(body_ui)]),
                    deps: Vec::new(),
                })],
                deps: vec![ComposeDep::For],
            })
        };
        ctx.emit.pop_shadow_to(shadow_len);
        Ok(ComposeComponentOut::Structural(res?))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "for_loop_keyed_rendering",
            rfl: r##"(app ForContractApp
  (state items (list :string) ["Alpha" "Beta"])
  (action clear_items [] (set! items []))
  (screen Home
    (view
      (vstack :id "root"
        (button :id "clear_btn" :label "Clear" :on-tap (call clear_items))
        (for :id "rows" [item items] :key item
          (text :id "row_label" :value item))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("row_label"),
                ContractStep::Tap("clear_btn"),
                ContractStep::ExpectNodeAbsent("row_label"),
            ],
            swift_must_contain: &["ForEach("],
            compose_must_contain: &["for (", "key("],
        }]
    }
}

impl NativeComponent for ForComponent {
    type Ir<'a> = ForIr<'a>;
    type Receipt = ForReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::For];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, for_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, for_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
