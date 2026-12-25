use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda,
    ComposeModChain, ComposeNode, KotlinArg, KotlinExpr, KotlinStmt, KotlinWhenCond,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftStmt, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;
use std::collections::HashMap;

pub struct TabsComponent;

impl NativeComponent for TabsComponent {
    type Ir<'a> = TabsIr<'a>;

    const KINDS: &'static [ViewKind] = &[ViewKind::Tabs];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let TabsIr {
            bind,
            position,
            on_change,
            accent,
            typography,
            tabs,
        } = ir;
        let ctx = c.ctx;
        let app = ctx.app;
        let env = c.env;
        let actions = c.actions;
        let is_root = c.is_root;
        let node_id = c.node_id;
        let (_raw, state_ref, _binding_expr) = emit_swift_state_bind_prop(ctx, bind, "tabs")?;
        let is_bottom_default = position.static_keyword() == Some("bottom");
        let has_accent = accent.is_present();
        let accent_val = emit_prop_color(ctx, accent, env, SwiftExpr::sym("Color.accentColor"))?;
        let tab_pairs: Vec<(&TabIr<'a>, &NormalizedNode<'a>)> = tabs
            .iter()
            .filter_map(|t| match &t.kind {
                ViewIrKind::Tab(tir) => Some((tir, t)),
                _ => None,
            })
            .collect();
        let any_tab_has_accent =
            has_accent || tab_pairs.iter().any(|(tir, _)| tir.accent.is_present());
        let tab_label_size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 14, env)?;
        let tab_label_font =
            emit_swift_font_expr_stateful(ctx, typography, env, tab_label_size.clone())?;
        let tab_label_fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::sym("Color.primary"),
            env,
        )?;
        let tab_has_font = typography.font.is_present()
            || typography.weight.is_present()
            || typography.size.is_present();
        let tab_has_color = typography.color.is_present();
        let tab_typo_mods =
            build_swift_typography_from_spec(ctx, typography, env, &tab_label_size)?;

        let change_targets = ctx
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
            })
            .unwrap_or_default();
        let change_stmts_base = emit_prop_action_stmts(ctx, on_change, actions, env)?;
        let tab_child_ctx = c.child_ctx_no_flex();

        let mut tab_vals: Vec<SwiftExpr> = Vec::with_capacity(tab_pairs.len());
        let mut tab_disabled: Vec<Option<SwiftExpr>> = Vec::with_capacity(tab_pairs.len());
        let mut tab_static_disabled: Vec<Option<bool>> = Vec::with_capacity(tab_pairs.len());
        let mut tab_accents: Vec<Option<SwiftExpr>> = Vec::with_capacity(tab_pairs.len());
        for (tir, _) in &tab_pairs {
            let val_expr =
                emit_prop_string(ctx, &tir.value, env, SwiftExpr::LitStr(String::new()))?;
            tab_vals.push(val_expr);
            tab_static_disabled.push(if !tir.disabled.is_present() {
                Some(false)
            } else {
                tir.disabled.static_bool()
            });
            if tir.disabled.is_present() {
                tab_disabled.push(Some(emit_prop_bool(ctx, &tir.disabled, env, false)?));
            } else {
                tab_disabled.push(None);
            }
            if tir.accent.is_present() {
                tab_accents.push(Some(emit_prop_color(
                    ctx,
                    &tir.accent,
                    env,
                    accent_val.clone(),
                )?));
            } else {
                tab_accents.push(None);
            }
        }

        let active_tab_var = format!("__refinelActiveTab_{}", *c.loop_counter);
        let tab_binding_var = format!("__refinelTabBinding_{}", *c.loop_counter);
        *c.loop_counter += 1;
        let group_ctor = if swift_shadows_type(app, "Group") {
            "SwiftUI.Group"
        } else {
            "Group"
        };

        let active_accent_expr = if any_tab_has_accent {
            if tab_accents.iter().all(Option::is_none) {
                Some(accent_val.clone())
            } else {
                let mut stmts = Vec::new();
                for (idx, acc_opt) in tab_accents.iter().enumerate() {
                    if let Some(acc) = acc_opt {
                        stmts.push(SwiftStmt::IfElse {
                            cond: SwiftExpr::binary(
                                "==",
                                SwiftExpr::sym(&active_tab_var),
                                tab_vals[idx].clone(),
                            ),
                            then_body: vec![SwiftStmt::Return(Some(acc.clone()))],
                            else_body: None,
                            inline_single: true,
                        });
                    }
                }
                stmts.push(SwiftStmt::Return(Some(accent_val)));
                Some(SwiftExpr::Iife {
                    ret_ty: Some("Color".to_string()),
                    body: stmts,
                })
            }
        } else {
            None
        };

        let mut group_body = Vec::new();
        if !tab_vals.is_empty() {
            let mut active_stmts = vec![SwiftStmt::Let {
                name: "__cur".to_string(),
                ty: None,
                value: state_ref.clone(),
            }];
            let mut match_cond =
                SwiftExpr::binary("==", SwiftExpr::sym("__cur"), tab_vals[0].clone());
            for v in &tab_vals[1..] {
                match_cond = SwiftExpr::binary(
                    "||",
                    match_cond,
                    SwiftExpr::binary("==", SwiftExpr::sym("__cur"), v.clone()),
                );
            }
            active_stmts.push(SwiftStmt::IfElse {
                cond: match_cond,
                then_body: vec![SwiftStmt::Return(Some(SwiftExpr::sym("__cur")))],
                else_body: None,
                inline_single: true,
            });
            let mut emitted_unconditional = false;
            for (idx, val_lit) in tab_vals.iter().enumerate() {
                match tab_static_disabled[idx] {
                    Some(false) => {
                        active_stmts.push(SwiftStmt::Return(Some(val_lit.clone())));
                        emitted_unconditional = true;
                        break;
                    }
                    Some(true) => {}
                    None => {
                        if let Some(dis_expr) = &tab_disabled[idx] {
                            active_stmts.push(SwiftStmt::IfElse {
                                cond: SwiftExpr::unary("!", dis_expr.clone().grouped()),
                                then_body: vec![SwiftStmt::Return(Some(val_lit.clone()))],
                                else_body: None,
                                inline_single: true,
                            });
                        }
                    }
                }
            }
            if !emitted_unconditional {
                active_stmts.push(SwiftStmt::Return(Some(tab_vals[0].clone())));
            }
            group_body.push(SwiftBodyItem::stmt(SwiftStmt::Let {
                name: active_tab_var.clone(),
                ty: Some("String".to_string()),
                value: SwiftExpr::Iife {
                    ret_ty: None,
                    body: active_stmts,
                },
            }));

            let disabled_guard_terms: Vec<SwiftExpr> = tab_vals
                .iter()
                .enumerate()
                .filter_map(
                    |(idx, val_lit)| match (tab_static_disabled[idx], &tab_disabled[idx]) {
                        (Some(true), _) => Some(SwiftExpr::binary(
                            "==",
                            SwiftExpr::sym("__next"),
                            val_lit.clone(),
                        )),
                        (Some(false), _) => None,
                        (None, Some(dis_expr)) => Some(
                            SwiftExpr::binary(
                                "&&",
                                SwiftExpr::binary("==", SwiftExpr::sym("__next"), val_lit.clone()),
                                dis_expr.clone().grouped(),
                            )
                            .grouped(),
                        ),
                        (None, None) => None,
                    },
                )
                .collect();
            let mut set_stmts = Vec::new();
            if let Some(first_term) = disabled_guard_terms.first() {
                let mut guard_cond = first_term.clone();
                for t in &disabled_guard_terms[1..] {
                    guard_cond = SwiftExpr::binary("||", guard_cond, t.clone());
                }
                set_stmts.push(SwiftStmt::IfElse {
                    cond: guard_cond,
                    then_body: vec![SwiftStmt::Return(None)],
                    else_body: None,
                    inline_single: true,
                });
            }
            let mut assign_body = vec![SwiftStmt::Assign {
                target: state_ref.clone(),
                op: "=",
                value: SwiftExpr::sym("__next"),
            }];
            assign_body.extend(change_stmts_base);
            for target in &change_targets {
                assign_body.push(replay_bump_stmt(target));
            }
            set_stmts.push(SwiftStmt::IfElse {
                cond: SwiftExpr::binary("!=", state_ref.clone(), SwiftExpr::sym("__next")),
                then_body: assign_body,
                else_body: None,
                inline_single: false,
            });
            group_body.push(SwiftBodyItem::stmt(SwiftStmt::Let {
                name: tab_binding_var.clone(),
                ty: None,
                value: SwiftExpr::GenericCall {
                    callee: "Binding",
                    type_args: vec!["String".to_string()],
                    args: vec![
                        (
                            Some("get"),
                            SwiftExpr::Closure {
                                params: None,
                                ret_ty: None,
                                body: vec![SwiftStmt::Expr(SwiftExpr::sym(&active_tab_var))],
                                multiline: false,
                            },
                        ),
                        (
                            Some("set"),
                            SwiftExpr::Closure {
                                params: Some("__next".to_string()),
                                ret_ty: None,
                                body: set_stmts,
                                multiline: true,
                            },
                        ),
                    ],
                },
            }));

            let build_native_tab_view =
                |lower: &mut SwiftLowerCtx<'_, 'a>| -> Result<SwiftView, CompileError> {
                    let mut tv_items = Vec::with_capacity(tab_pairs.len());
                    for (idx, (tir, _)) in tab_pairs.iter().enumerate() {
                        let val_lit = &tab_vals[idx];
                        let tab_has_tr = tir
                            .children
                            .iter()
                            .any(|ch| lower.norm_if_transition_spec(ch).is_some());
                        let wrap_body = tir.children.len() != 1
                            || tab_has_tr
                            || matches!(
                                tir.children[0].effective_kind,
                                ViewKind::If | ViewKind::For
                            );
                        let mut tab_view = if wrap_body {
                            let mut v_items = Vec::with_capacity(tir.children.len());
                            for child in &tir.children {
                                v_items.push(SwiftBodyItem::View(lower.lower_norm_child(
                                    child,
                                    &tab_child_ctx,
                                    env,
                                    false,
                                )?));
                            }
                            let child_refs: Vec<&NormalizedNode<'a>> =
                                tir.children.iter().collect();
                            let tr_mods =
                                lower.child_transition_animations(&tab_child_ctx, &child_refs)?;
                            SwiftView::block_call(
                                "VStack",
                                vec![
                                    (Some("alignment"), SwiftExpr::DotCase("leading")),
                                    (Some("spacing"), SwiftExpr::LitInt(0)),
                                ],
                                v_items,
                            )
                            .with_modifiers(tr_mods)
                        } else {
                            lower.lower_norm_child(&tir.children[0], &tab_child_ctx, env, false)?
                        };
                        let label_view = TabComponent::emit_swift_tab_item_label(
                            tir,
                            val_lit,
                            typography,
                            &tab_label_font,
                            &tab_label_fg,
                            tab_has_font,
                            tab_has_color,
                            &tab_typo_mods,
                            ctx,
                            env,
                        )?;
                        tab_view = tab_view.with_modifiers([
                            SwiftMod::closure(
                                "tabItem",
                                vec![],
                                None,
                                vec![SwiftBodyItem::View(label_view)],
                            ),
                            SwiftMod::call("tag", vec![(None, val_lit.clone())]),
                        ]);
                        tv_items.push(SwiftBodyItem::View(tab_view));
                    }
                    let mut tv_mods = Vec::new();
                    if !is_root && !norm.style.height.is_present() {
                        // Prevent nested TabView inside VStack/ScrollView from collapsing to 0 height.
                        tv_mods.push(SwiftMod::call(
                            "frame",
                            vec![(Some("minHeight"), SwiftExpr::LitInt(160))],
                        ));
                    }
                    if let Some(acc) = &active_accent_expr {
                        tv_mods.push(SwiftMod::call("tint", vec![(None, acc.clone())]));
                    }
                    Ok(SwiftView::block_call(
                        "TabView",
                        vec![(Some("selection"), SwiftExpr::sym(&tab_binding_var))],
                        tv_items,
                    )
                    .with_modifiers(tv_mods))
                };

            let build_segmented_tab_picker = || -> Result<SwiftView, CompileError> {
                let mut picker_items = Vec::with_capacity(tab_pairs.len());
                for (idx, (tir, _)) in tab_pairs.iter().enumerate() {
                    let val_lit = &tab_vals[idx];
                    let label_expr = TabComponent::emit_summary_label_swift(
                        tir,
                        val_lit,
                        &typography.text_transform,
                        ctx,
                        env,
                    )?;
                    let mut mods = vec![SwiftMod::call("tag", vec![(None, val_lit.clone())])];
                    if tab_has_font {
                        mods.push(SwiftMod::call("font", vec![(None, tab_label_font.clone())]));
                    }
                    if tab_has_color {
                        mods.push(SwiftMod::call(
                            "foregroundStyle",
                            vec![(None, tab_label_fg.clone())],
                        ));
                    }
                    mods.extend(tab_typo_mods.clone());
                    if let Some(dis_expr) = &tab_disabled[idx] {
                        mods.push(SwiftMod::call("disabled", vec![(None, dis_expr.clone())]));
                    }
                    picker_items.push(SwiftBodyItem::View(SwiftView::call_inline_mods(
                        "Text",
                        vec![(None, label_expr)],
                        mods,
                    )));
                }
                let mut p_mods = vec![
                    SwiftMod::call("pickerStyle", vec![(None, SwiftExpr::DotCase("segmented"))]),
                    SwiftMod::call("labelsHidden", vec![]),
                ];
                if let Some(acc) = &active_accent_expr {
                    p_mods.push(SwiftMod::call("tint", vec![(None, acc.clone())]));
                }
                Ok(SwiftView::block_call(
                    "Picker",
                    vec![
                        (None, SwiftExpr::LitStr(String::new())),
                        (Some("selection"), SwiftExpr::sym(&tab_binding_var)),
                    ],
                    picker_items,
                )
                .with_modifiers(p_mods))
            };

            let build_tab_body = |lower: &mut SwiftLowerCtx<'_, 'a>,
                                  is_bottom: bool|
             -> Result<SwiftView, CompileError> {
                let mut branches = Vec::with_capacity(tab_pairs.len());
                for (idx, (tir, _)) in tab_pairs.iter().enumerate() {
                    let val_lit = &tab_vals[idx];
                    let tab_has_tr = tir
                        .children
                        .iter()
                        .any(|ch| lower.norm_if_transition_spec(ch).is_some());
                    let branch_view = if tir.children.len() == 1 && !tab_has_tr {
                        lower.lower_norm_child(&tir.children[0], &tab_child_ctx, env, false)?
                    } else {
                        let mut v_items = Vec::with_capacity(tir.children.len());
                        for child in &tir.children {
                            v_items.push(SwiftBodyItem::View(lower.lower_norm_child(
                                child,
                                &tab_child_ctx,
                                env,
                                false,
                            )?));
                        }
                        let child_refs: Vec<&NormalizedNode<'a>> = tir.children.iter().collect();
                        let tr_mods =
                            lower.child_transition_animations(&tab_child_ctx, &child_refs)?;
                        SwiftView::block_call(
                            "VStack",
                            vec![
                                (Some("alignment"), SwiftExpr::DotCase("leading")),
                                (Some("spacing"), SwiftExpr::LitInt(0)),
                            ],
                            v_items,
                        )
                        .with_modifiers(tr_mods)
                    };
                    branches.push((
                        SwiftExpr::binary("==", SwiftExpr::sym(&active_tab_var), val_lit.clone()),
                        vec![SwiftBodyItem::View(branch_view)],
                    ));
                }
                let chain = SwiftBodyItem::View(SwiftView::IfChain {
                    branches,
                    else_body: None,
                });
                if is_bottom {
                    Ok(SwiftView::block_call(
                        "ZStack",
                        vec![(Some("alignment"), SwiftExpr::DotCase("topLeading"))],
                        vec![chain],
                    )
                    .with_modifiers([SwiftMod::call(
                        "frame",
                        vec![
                            (Some("maxWidth"), SwiftExpr::DotCase("infinity")),
                            (Some("maxHeight"), SwiftExpr::DotCase("infinity")),
                            (Some("alignment"), SwiftExpr::DotCase("topLeading")),
                        ],
                    )]))
                } else {
                    Ok(SwiftView::block(group_ctor, vec![chain]))
                }
            };

            let build_for_edge = |lower: &mut SwiftLowerCtx<'_, 'a>,
                                  is_bottom: bool|
             -> Result<SwiftView, CompileError> {
                let native = build_native_tab_view(lower)?;
                let picker = build_segmented_tab_picker()?;
                let body = build_tab_body(lower, is_bottom)?;
                if is_bottom {
                    let fallback = SwiftView::block_call(
                        "VStack",
                        vec![
                            (Some("alignment"), SwiftExpr::DotCase("leading")),
                            (Some("spacing"), SwiftExpr::LitInt(0)),
                        ],
                        vec![
                            SwiftBodyItem::View(body),
                            SwiftBodyItem::View(SwiftView::call("Divider", vec![])),
                            SwiftBodyItem::View(picker),
                        ],
                    );
                    Ok(SwiftView::PlatformIf {
                        cond: "os(iOS)",
                        then_body: vec![SwiftBodyItem::View(native)],
                        else_body: Some(vec![SwiftBodyItem::View(fallback)]),
                        modifiers: Vec::new(),
                        hang_modifiers: false,
                    })
                } else {
                    let fallback = SwiftView::block_call(
                        "VStack",
                        vec![
                            (Some("alignment"), SwiftExpr::DotCase("leading")),
                            (Some("spacing"), SwiftExpr::LitInt(0)),
                        ],
                        vec![SwiftBodyItem::View(picker), SwiftBodyItem::View(body)],
                    );
                    Ok(SwiftView::PlatformIf {
                        cond: "os(macOS)",
                        then_body: vec![SwiftBodyItem::View(native)],
                        else_body: Some(vec![SwiftBodyItem::View(fallback)]),
                        modifiers: Vec::new(),
                        hang_modifiers: false,
                    })
                }
            };

            let platform = if position.has_state_override() {
                let is_bot_expr = emit_prop_keyword_expr(
                    ctx,
                    position,
                    env,
                    |kw| SwiftExpr::LitBool(kw.eq_ignore_ascii_case("bottom")),
                    SwiftExpr::LitBool(is_bottom_default),
                )?;
                let bottom_view = build_for_edge(c, true)?;
                let top_view = build_for_edge(c, false)?;
                SwiftView::IfElse {
                    cond: is_bot_expr,
                    then_body: vec![SwiftBodyItem::View(bottom_view)],
                    else_body: Some(vec![SwiftBodyItem::View(top_view)]),
                }
            } else {
                build_for_edge(c, is_bottom_default)?
            };
            group_body.push(SwiftBodyItem::View(platform));
        } else {
            group_body.push(SwiftBodyItem::View(SwiftView::EmptyView));
        }

        let pre_id_mods = c.container_chrome_pre_id_mods(&norm.style, Vec::new())?;
        Ok(SwiftComponentOut::WithIdAndTail {
            view: SwiftView::block(group_ctor, group_body),
            pre_id_mods,
            post_id_mods: Vec::new(),
        })
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let TabsIr {
            bind,
            position,
            on_change,
            accent,
            typography,
            tabs,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        let child_scroll_v = c.child_scroll_v;
        let child_scroll_h = c.child_scroll_h;
        let node_id = c.node_id;
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "tabs")?;
        let state_sym = KotlinExpr::sym(&state_ident);
        let is_bottom_default = position.static_keyword() == Some("bottom");
        let fg = emit_prop_color_with_inherited_kt(
            &ctx.emit,
            &typography.color,
            KotlinExpr::sym("RefinelTokens.defaultForeground"),
            env,
        )?;
        let tab_pairs: Vec<(&TabIr<'a>, &NormalizedNode<'a>)> = tabs
            .iter()
            .filter_map(|t| match &t.kind {
                ViewIrKind::Tab(tir) => Some((tir, t)),
                _ => None,
            })
            .collect();
        let parent_has_accent = accent.is_present();
        let any_tab_has_accent =
            parent_has_accent || tab_pairs.iter().any(|(tir, _)| tir.accent.is_present());
        let accent_val = if parent_has_accent {
            emit_prop_color(
                &ctx.emit,
                accent,
                env,
                KotlinExpr::sym("RefinelTokens.defaultAccent"),
            )?
        } else {
            KotlinExpr::sym("RefinelTokens.defaultAccent")
        };
        let default_tab_sp = if is_bottom_default { 11 } else { 14 };
        let size =
            emit_prop_sp_with_inherited_kt(&ctx.emit, &typography.size, default_tab_sp, env)?;
        let weight = emit_font_weight_stateful(
            &ctx.emit,
            &typography.weight,
            typography.default_weight,
            env,
        )?;
        let family = emit_font_family_stateful(&ctx.emit, &typography.font, env)?;
        let mut on_change_stmts = build_compose_action_stmts_for_prop(ctx, on_change, env)?;
        let change_targets = ctx
            .emit
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
            })
            .unwrap_or_default();
        for target in change_targets {
            on_change_stmts.push(compose_animation_trigger_tick_stmt(&target));
        }
        let (modifier, stamp) = c.container_modifier(&norm.style, true)?;

        let lid = ctx.emit.next_local_id();
        let vals_var = format!("__tabValues_{lid}");
        let dis_var = format!("__tabDisabled_{lid}");
        let matched_var = format!("__tabMatched_{lid}");
        let active_var = format!("__tabActiveIdx_{lid}");
        let vals_sym = KotlinExpr::sym(&vals_var);
        let dis_sym = KotlinExpr::sym(&dis_var);
        let matched_sym = KotlinExpr::sym(&matched_var);
        let active_sym = KotlinExpr::sym(&active_var);

        let mut tab_value_lits = Vec::with_capacity(tab_pairs.len());
        let mut tab_dis_exprs = Vec::with_capacity(tab_pairs.len());
        let mut tab_accent_exprs = Vec::with_capacity(tab_pairs.len());
        for (tir, _) in &tab_pairs {
            let val_lit = emit_prop_string(
                &ctx.emit,
                &tir.value,
                env,
                KotlinExpr::LitStr(String::new()),
            )?;
            let dis_e = emit_prop_bool(&ctx.emit, &tir.disabled, env, false)?;
            let tab_acc = if tir.accent.is_present() {
                emit_prop_color(&ctx.emit, &tir.accent, env, accent_val.clone())?
            } else {
                accent_val.clone()
            };
            tab_value_lits.push(val_lit);
            tab_dis_exprs.push(dis_e);
            tab_accent_exprs.push(tab_acc);
        }

        let mut deps = vec![ComposeDep::Column, ComposeDep::Box, ComposeDep::BasicText];
        if position.has_state_override() {
            deps.push(ComposeDep::TabsTop);
            deps.push(ComposeDep::TabsBottom);
        } else if is_bottom_default {
            deps.push(ComposeDep::TabsBottom);
        } else {
            deps.push(ComposeDep::TabsTop);
        }
        if any_tab_has_accent {
            deps.push(ComposeDep::TabsAccent);
        }

        let first_enabled_idx = KotlinExpr::MethodTrailingLambda {
            base: Box::new(KotlinExpr::MethodTrailingLambda {
                base: Box::new(dis_sym.clone()),
                safe: false,
                method: "indexOfFirst".to_string(),
                args: vec![],
                params: None,
                body: vec![KotlinStmt::Expr(KotlinExpr::unary(
                    "!",
                    KotlinExpr::sym("it"),
                ))],
                multiline: false,
            }),
            safe: false,
            method: "let".to_string(),
            args: vec![],
            params: None,
            body: vec![KotlinStmt::Expr(KotlinExpr::if_else(
                KotlinExpr::binary(">=", KotlinExpr::sym("it"), KotlinExpr::LitInt(0)),
                KotlinExpr::sym("it"),
                KotlinExpr::LitInt(0),
            ))],
            multiline: false,
        };
        let active_idx_expr = KotlinExpr::if_else(
            KotlinExpr::binary(">=", matched_sym, KotlinExpr::LitInt(0)),
            KotlinExpr::sym(matched_var.clone()),
            first_enabled_idx,
        )
        .grouped()
        .method(
            "coerceIn",
            vec![
                (None, KotlinExpr::LitInt(0)),
                (
                    None,
                    vals_sym
                        .clone()
                        .member("lastIndex")
                        .method("coerceAtLeast", vec![(None, KotlinExpr::LitInt(0))]),
                ),
            ],
        );

        let mut col_body = vec![
            ComposeBodyItem::stmt(KotlinStmt::val(
                vals_var,
                KotlinExpr::call(
                    "listOf",
                    tab_value_lits.iter().cloned().map(|v| (None, v)).collect(),
                ),
            )),
            ComposeBodyItem::stmt(KotlinStmt::val(
                dis_var,
                KotlinExpr::call(
                    "listOf",
                    tab_dis_exprs.into_iter().map(|v| (None, v)).collect(),
                ),
            )),
            ComposeBodyItem::stmt(KotlinStmt::val(
                matched_var,
                vals_sym
                    .clone()
                    .method("indexOf", vec![(None, state_sym.clone())]),
            )),
            ComposeBodyItem::stmt(KotlinStmt::val(active_var, active_idx_expr)),
        ];

        let build_tab_body = |lower: &mut ComposeLowerCtx<'_, 'a>,
                              fill_size: bool|
         -> Result<ComposeNode, CompileError> {
            let mut col_mod = ComposeModChain::new();
            col_mod.push_expr_call(
                if fill_size {
                    "fillMaxSize"
                } else {
                    "fillMaxWidth"
                },
                vec![],
            );
            let mut branches = Vec::with_capacity(tab_pairs.len());
            for (i, (tir, _)) in tab_pairs.iter().enumerate() {
                let mut children = Vec::new();
                for child in &tir.children {
                    if matches!(
                        child.effective_kind,
                        ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog
                    ) {
                        continue;
                    }
                    children.push(ComposeBodyItem::Node(lower.lower_norm_child(
                        child,
                        env,
                        key_suffix,
                        false,
                        Some(ViewKind::VStack),
                        child_scroll_v,
                        child_scroll_h,
                    )?));
                }
                let tab_col = ComposeNode::Call {
                    callee: "Column".to_string(),
                    args: vec![(Some("modifier"), ComposeArgValue::Mod(col_mod.clone()))],
                    single_line: true,
                    trailing_param: None,
                    body: Some(children),
                    deps: Vec::new(),
                };
                branches.push((
                    KotlinWhenCond::Expr(KotlinExpr::LitInt(i as i64)),
                    vec![ComposeBodyItem::Node(tab_col)],
                ));
            }
            Ok(ComposeNode::When {
                subject: active_sym.clone(),
                branches,
                deps: Vec::new(),
            })
        };

        let bg_expr_opt = if norm.style.bg.is_present() {
            Some(emit_prop_color(
                &ctx.emit,
                &norm.style.bg,
                env,
                KotlinExpr::sym("RefinelTokens.defaultSurface"),
            )?)
        } else {
            None
        };

        let build_top_items =
            |lower: &mut ComposeLowerCtx<'_, 'a>| -> Result<Vec<ComposeBodyItem>, CompileError> {
                let mut row_args = vec![(
                    Some("selectedTabIndex"),
                    ComposeArgValue::Expr(active_sym.clone()),
                )];
                if let Some(bg_e) = &bg_expr_opt {
                    row_args.push((Some("containerColor"), ComposeArgValue::Expr(bg_e.clone())));
                }
                if any_tab_has_accent {
                    let active_acc_expr = if tab_accent_exprs.len() == 1 {
                        tab_accent_exprs[0].clone()
                    } else {
                        let mut branches: Vec<(KotlinWhenCond, Vec<KotlinStmt>)> =
                            Vec::with_capacity(tab_accent_exprs.len() + 1);
                        for (i, a) in tab_accent_exprs.iter().enumerate() {
                            branches.push((
                                KotlinWhenCond::Expr(KotlinExpr::LitInt(i as i64)),
                                vec![KotlinStmt::Expr(a.clone())],
                            ));
                        }
                        branches.push((
                            KotlinWhenCond::Else,
                            vec![KotlinStmt::Expr(accent_val.clone())],
                        ));
                        KotlinExpr::When {
                            subject_var: None,
                            subject: Some(Box::new(active_sym.clone())),
                            branches,
                            multiline: false,
                        }
                    };
                    let mut ind_mod = ComposeModChain::new();
                    ind_mod.push_expr_call(
                        "tabIndicatorOffset",
                        vec![(
                            None,
                            KotlinExpr::sym("__tabPositions").index(active_sym.clone()),
                        )],
                    );
                    row_args.push((
                        Some("indicator"),
                        ComposeArgValue::Lambda(ComposeLambda {
                            params: Some("__tabPositions".to_string()),
                            body: vec![ComposeBodyItem::Node(ComposeNode::IfElse {
                                cond: KotlinExpr::binary(
                                    "<",
                                    active_sym.clone(),
                                    KotlinExpr::sym("__tabPositions.size"),
                                ),
                                then_body: vec![ComposeBodyItem::Node(ComposeNode::call_single(
                                    "TabRowDefaults.SecondaryIndicator",
                                    vec![
                                        (Some("modifier"), ComposeArgValue::Mod(ind_mod)),
                                        (Some("color"), ComposeArgValue::Expr(active_acc_expr)),
                                    ],
                                    Vec::new(),
                                ))],
                                else_body: None,
                                deps: Vec::new(),
                            })],
                            multiline: false,
                        }),
                    ));
                }
                let mut tab_items = Vec::with_capacity(tab_pairs.len());
                for (i, (tir, tnorm)) in tab_pairs.iter().enumerate() {
                    let tp = TabComponent::resolve_compose_props(
                        tir, tnorm, &ctx.emit, env, lower, &size, &weight, &family, &fg, typography,
                    )?;
                    let tab_acc = &tab_accent_exprs[i];
                    let val_lit = &tab_value_lits[i];
                    let mut click_stmts =
                        vec![KotlinStmt::assign(state_sym.clone(), val_lit.clone())];
                    click_stmts.extend(on_change_stmts.iter().cloned());
                    let idx_expr = KotlinExpr::LitInt(i as i64);
                    let dis_idx = dis_sym.clone().index(idx_expr.clone());
                    let tint_expr = KotlinExpr::if_else(
                        dis_idx.clone(),
                        tp.tab_fg
                            .clone()
                            .grouped()
                            .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.35))]),
                        KotlinExpr::if_else(
                            KotlinExpr::binary("==", active_sym.clone(), idx_expr.clone()),
                            tab_acc.clone(),
                            tp.tab_fg
                                .clone()
                                .grouped()
                                .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.65))]),
                        ),
                    );
                    let mut tab_mod = ComposeModChain::new();
                    tab_mod.push_expr_call("testTag", vec![(None, tp.tab_tag)]);
                    let mut t_args =
                        vec![
                            (
                                Some("selected"),
                                ComposeArgValue::Expr(KotlinExpr::binary(
                                    "==",
                                    active_sym.clone(),
                                    idx_expr,
                                )),
                            ),
                            (
                                Some("onClick"),
                                ComposeArgValue::Lambda(ComposeLambda::inline_stmts(click_stmts)),
                            ),
                            (
                                Some("enabled"),
                                ComposeArgValue::Expr(KotlinExpr::not_grouped(dis_idx)),
                            ),
                            (
                                Some("selectedContentColor"),
                                ComposeArgValue::Expr(tab_acc.clone()),
                            ),
                            (
                                Some("unselectedContentColor"),
                                ComposeArgValue::Expr(tp.tab_fg.grouped().method(
                                    "copy",
                                    vec![(Some("alpha"), KotlinExpr::LitFloat(0.65))],
                                )),
                            ),
                            (Some("modifier"), ComposeArgValue::Mod(tab_mod)),
                        ];
                    if let Some(label) = tp.tab_label {
                        let mut style_args = vec![
                            (Some("fontSize"), tp.tab_size),
                            (Some("fontWeight"), tp.tab_weight),
                            (Some("fontFamily"), tp.tab_family),
                            (Some("color"), tint_expr.clone()),
                        ];
                        style_args.extend(tp.extra_style);
                        t_args.push((
                            Some("text"),
                            ComposeArgValue::Lambda(ComposeLambda::inline(vec![
                                ComposeBodyItem::Node(ComposeNode::call_single(
                                    "BasicText",
                                    vec![
                                        (Some("text"), ComposeArgValue::Expr(label)),
                                        (
                                            Some("style"),
                                            ComposeArgValue::Expr(KotlinExpr::call(
                                                "TextStyle",
                                                style_args,
                                            )),
                                        ),
                                    ],
                                    Vec::new(),
                                )),
                            ])),
                        ));
                    }
                    if let Some(icon_item) = emit_compose_icon_prop_item(
                        &ctx.emit,
                        &tir.icon,
                        KotlinExpr::DpInt(18),
                        tint_expr,
                        true,
                        env,
                    )? {
                        t_args.push((
                            Some("icon"),
                            ComposeArgValue::Lambda(ComposeLambda::inline(vec![icon_item])),
                        ));
                    }
                    tab_items.push(ComposeBodyItem::Node(ComposeNode::call_multi(
                        "Tab",
                        t_args,
                        None,
                        Vec::new(),
                    )));
                }
                let tab_row =
                    ComposeNode::call_multi("TabRow", row_args, Some(tab_items), Vec::new());
                Ok(vec![
                    ComposeBodyItem::Node(ComposeNode::IfElse {
                        cond: vals_sym.clone().method("isNotEmpty", vec![]),
                        then_body: vec![ComposeBodyItem::Node(tab_row)],
                        else_body: None,
                        deps: Vec::new(),
                    }),
                    ComposeBodyItem::Node(build_tab_body(lower, false)?),
                ])
            };

        let build_bottom_items =
            |lower: &mut ComposeLowerCtx<'_, 'a>| -> Result<Vec<ComposeBodyItem>, CompileError> {
                let body_when = build_tab_body(lower, true)?;
                let mut box_mod = ComposeModChain::new();
                box_mod.push_expr_call("weight", vec![(None, KotlinExpr::LitFloat(1.0))]);
                box_mod.push_expr_call("fillMaxWidth", vec![]);
                let mut nav_items = Vec::with_capacity(tab_pairs.len());
                for (i, (tir, tnorm)) in tab_pairs.iter().enumerate() {
                    let tp = TabComponent::resolve_compose_props(
                        tir, tnorm, &ctx.emit, env, lower, &size, &weight, &family, &fg, typography,
                    )?;
                    let tab_acc = &tab_accent_exprs[i];
                    let val_lit = &tab_value_lits[i];
                    let mut click_stmts =
                        vec![KotlinStmt::assign(state_sym.clone(), val_lit.clone())];
                    click_stmts.extend(on_change_stmts.iter().cloned());
                    let idx_expr = KotlinExpr::LitInt(i as i64);
                    let dis_idx = dis_sym.clone().index(idx_expr.clone());
                    let tint_expr = KotlinExpr::if_else(
                        dis_idx.clone(),
                        tp.tab_fg
                            .clone()
                            .grouped()
                            .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.35))]),
                        KotlinExpr::if_else(
                            KotlinExpr::binary("==", active_sym.clone(), idx_expr.clone()),
                            tab_acc.clone(),
                            tp.tab_fg
                                .clone()
                                .grouped()
                                .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.65))]),
                        ),
                    );
                    let mut n_args = vec![
                        (
                            Some("selected"),
                            ComposeArgValue::Expr(KotlinExpr::binary(
                                "==",
                                active_sym.clone(),
                                idx_expr,
                            )),
                        ),
                        (
                            Some("onClick"),
                            ComposeArgValue::Lambda(ComposeLambda::inline_stmts(click_stmts)),
                        ),
                        (
                            Some("enabled"),
                            ComposeArgValue::Expr(KotlinExpr::not_grouped(dis_idx)),
                        ),
                    ];
                    if let Some(icon_item) = emit_compose_icon_prop_item(
                        &ctx.emit,
                        &tir.icon,
                        KotlinExpr::DpInt(20),
                        tint_expr.clone(),
                        true,
                        env,
                    )? {
                        n_args.push((
                            Some("icon"),
                            ComposeArgValue::Lambda(ComposeLambda::inline(vec![icon_item])),
                        ));
                    } else {
                        n_args.push((
                            Some("icon"),
                            ComposeArgValue::Lambda(ComposeLambda::inline(vec![])),
                        ));
                    }
                    if let Some(label) = tp.tab_label {
                        let mut style_args = vec![
                            (Some("fontSize"), tp.tab_size),
                            (Some("fontWeight"), tp.tab_weight),
                            (Some("fontFamily"), tp.tab_family),
                            (Some("color"), tint_expr),
                        ];
                        style_args.extend(tp.extra_style);
                        n_args.push((
                            Some("label"),
                            ComposeArgValue::Lambda(ComposeLambda::inline(vec![
                                ComposeBodyItem::Node(ComposeNode::call_single(
                                    "BasicText",
                                    vec![
                                        (Some("text"), ComposeArgValue::Expr(label)),
                                        (
                                            Some("style"),
                                            ComposeArgValue::Expr(KotlinExpr::call(
                                                "TextStyle",
                                                style_args,
                                            )),
                                        ),
                                    ],
                                    Vec::new(),
                                )),
                            ])),
                        ));
                    }
                    if any_tab_has_accent {
                        let unselected = tp
                            .tab_fg
                            .clone()
                            .grouped()
                            .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.65))]);
                        let disabled_col = tp
                            .tab_fg
                            .grouped()
                            .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.35))]);
                        n_args.push((
                            Some("colors"),
                            ComposeArgValue::Expr(KotlinExpr::call(
                                "NavigationBarItemDefaults.colors",
                                vec![
                                    (Some("selectedIconColor"), tab_acc.clone()),
                                    (Some("selectedTextColor"), tab_acc.clone()),
                                    (
                                        Some("indicatorColor"),
                                        tab_acc.clone().grouped().method(
                                            "copy",
                                            vec![(Some("alpha"), KotlinExpr::LitFloat(0.14))],
                                        ),
                                    ),
                                    (Some("unselectedIconColor"), unselected.clone()),
                                    (Some("unselectedTextColor"), unselected),
                                    (Some("disabledIconColor"), disabled_col.clone()),
                                    (Some("disabledTextColor"), disabled_col),
                                ],
                            )),
                        ));
                    }
                    let mut nav_mod = ComposeModChain::new();
                    nav_mod.push_expr_call("testTag", vec![(None, tp.tab_tag)]);
                    n_args.push((Some("modifier"), ComposeArgValue::Mod(nav_mod)));
                    nav_items.push(ComposeBodyItem::Node(ComposeNode::call_multi(
                        "NavigationBarItem",
                        n_args,
                        None,
                        Vec::new(),
                    )));
                }
                let nav_bar = if let Some(bg_e) = &bg_expr_opt {
                    ComposeNode::Call {
                        callee: "NavigationBar".to_string(),
                        args: vec![(Some("containerColor"), ComposeArgValue::Expr(bg_e.clone()))],
                        single_line: true,
                        trailing_param: None,
                        body: Some(nav_items),
                        deps: Vec::new(),
                    }
                } else {
                    ComposeNode::Call {
                        callee: "NavigationBar".to_string(),
                        args: vec![],
                        single_line: true,
                        trailing_param: None,
                        body: Some(nav_items),
                        deps: Vec::new(),
                    }
                };
                Ok(vec![
                    ComposeBodyItem::Node(ComposeNode::Call {
                        callee: "Box".to_string(),
                        args: vec![
                            (Some("modifier"), ComposeArgValue::Mod(box_mod)),
                            (
                                Some("contentAlignment"),
                                ComposeArgValue::Expr(KotlinExpr::sym("Alignment.TopStart")),
                            ),
                        ],
                        single_line: true,
                        trailing_param: None,
                        body: Some(vec![ComposeBodyItem::Node(body_when)]),
                        deps: Vec::new(),
                    }),
                    ComposeBodyItem::Node(ComposeNode::IfElse {
                        cond: vals_sym.clone().method("isNotEmpty", vec![]),
                        then_body: vec![ComposeBodyItem::Node(nav_bar)],
                        else_body: None,
                        deps: Vec::new(),
                    }),
                ])
            };

        if position.has_state_override() {
            let is_bot = emit_prop_keyword_expr(
                &ctx.emit,
                position,
                env,
                |kw| KotlinExpr::LitBool(kw.eq_ignore_ascii_case("bottom")),
                KotlinExpr::LitBool(is_bottom_default),
            )?;
            let bot_items = build_bottom_items(c)?;
            let top_items = build_top_items(c)?;
            col_body.push(ComposeBodyItem::Node(ComposeNode::IfElse {
                cond: is_bot,
                then_body: bot_items,
                else_body: Some(top_items),
                deps: Vec::new(),
            }));
        } else if is_bottom_default {
            col_body.extend(build_bottom_items(c)?);
        } else {
            col_body.extend(build_top_items(c)?);
        }

        let out = ComposeNode::Call {
            callee: "Column".to_string(),
            args: vec![(Some("modifier"), ComposeArgValue::Mod(modifier))],
            single_line: true,
            trailing_param: None,
            body: Some(col_body),
            deps,
        };
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "tabs_switching_binding",
            rfl: r##"(app TabsContractApp
  (state tab :string "overview")
  (state changes :int 0)
  (action switched [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (tabs :id "nav_tabs" :bind tab :position :top :accent "#2563EB" :on-change (call switched)
          (tab :id "t1" :value "overview" :label "Overview"
            (text :id "overview_body" :value "Summary"))
          (tab :id "t2" :value "details" :label "Details"
            (text :id "details_body" :value "Specs")))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("nav_tabs"),
                ContractStep::ExpectNodeExists("overview_body"),
                ContractStep::ExpectNodeAbsent("details_body"),
                ContractStep::SelectChoice {
                    node_id: "nav_tabs",
                    value: "details",
                },
                ContractStep::ExpectString {
                    state: "tab",
                    expected: "details",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::ExpectNodeExists("details_body"),
                ContractStep::ExpectNodeAbsent("overview_body"),
            ],
            swift_must_contain: &[".id(\"nav_tabs\")", "Overview"],
            compose_must_contain: &["TabRow(", ".testTag(\"nav_tabs\")"],
        }]
    }
}

pub(crate) struct ComposeTabProps {
    pub(crate) tab_tag: KotlinExpr,
    pub(crate) tab_label: Option<KotlinExpr>,
    pub(crate) tab_size: KotlinExpr,
    pub(crate) tab_weight: KotlinExpr,
    pub(crate) tab_family: KotlinExpr,
    pub(crate) tab_fg: KotlinExpr,
    pub(crate) extra_style: Vec<KotlinArg>,
}

pub struct TabComponent;

impl TabComponent {
    pub(crate) fn emit_summary_label_swift<'a>(
        tir: &TabIr<'a>,
        val_lit: &SwiftExpr,
        parent_text_transform: &StatefulProp<'a>,
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<SwiftExpr, CompileError> {
        use crate::swiftui::modifiers::{apply_swift_text_transform_for_prop, emit_prop_string};
        let raw = if tir.label.is_present() {
            emit_prop_string(ctx, &tir.label, env, val_lit.clone())?
        } else {
            val_lit.clone()
        };
        let effective_tt = if tir.typography.text_transform.is_present() {
            &tir.typography.text_transform
        } else {
            parent_text_transform
        };
        apply_swift_text_transform_for_prop(ctx, effective_tt, env, raw)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_swift_tab_item_label<'a>(
        tir: &TabIr<'a>,
        val_lit: &SwiftExpr,
        parent_typo: &ResolvedTypographySpec<'a>,
        parent_font: &SwiftExpr,
        parent_fg: &SwiftExpr,
        parent_has_font: bool,
        parent_has_color: bool,
        parent_typo_mods: &[SwiftMod],
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<SwiftView, CompileError> {
        use crate::swiftui::expr::{emit_swift_font_expr_stateful, swift_known_sf_symbol};
        use crate::swiftui::modifiers::*;

        let has_tab_font = tir.typography.font.is_present()
            || tir.typography.weight.is_present()
            || tir.typography.size.is_present();
        let has_tab_color = tir.typography.color.is_present();
        let tab_size = if tir.typography.size.is_present() {
            emit_prop_dimension(ctx, &tir.typography.size, env, SwiftExpr::LitInt(16))?
        } else {
            SwiftExpr::LitInt(16)
        };
        let fg = if has_tab_color {
            emit_prop_color(ctx, &tir.typography.color, env, parent_fg.clone())?
        } else {
            parent_fg.clone()
        };
        let mut mods = Vec::new();
        if has_tab_font {
            let f = emit_swift_font_expr_stateful(ctx, &tir.typography, env, tab_size.clone())?;
            mods.push(SwiftMod::call("font", vec![(None, f)]));
        } else if parent_has_font {
            mods.push(SwiftMod::call("font", vec![(None, parent_font.clone())]));
        }
        if has_tab_color || parent_has_color {
            mods.push(SwiftMod::call("foregroundStyle", vec![(None, fg.clone())]));
        }
        mods.extend(build_swift_typography_from_spec(
            ctx,
            &tir.typography,
            env,
            &tab_size,
        )?);
        if tir.typography.italic.is_present()
            || tir.typography.tabular_nums.is_present()
            || tir.typography.line_height.is_present()
            || tir.typography.letter_spacing.is_present()
            || tir.typography.underline.is_present()
            || tir.typography.strikethrough.is_present()
        {
            // tab-level typography overrides parent typography modifiers above
        } else {
            mods.extend(parent_typo_mods.iter().cloned());
        }

        let view = if tir.icon.is_present() {
            if tir.label.is_present() {
                let label_expr = Self::emit_summary_label_swift(
                    tir,
                    val_lit,
                    &parent_typo.text_transform,
                    ctx,
                    env,
                )?;
                if let Some(icon_name) = tir.icon.static_icon_name()
                    && let Some(sf) = swift_known_sf_symbol(icon_name)
                {
                    SwiftView::call(
                        "Label",
                        vec![
                            (None, label_expr),
                            (Some("systemImage"), SwiftExpr::LitStr(sf.to_string())),
                        ],
                    )
                } else {
                    let icon_view = emit_swift_icon_prop_view(
                        ctx,
                        &tir.icon,
                        SwiftExpr::LitInt(16),
                        fg,
                        false,
                        env,
                    )?
                    .unwrap_or(SwiftView::EmptyView);
                    SwiftView::Block {
                        callee: "Label".to_string(),
                        args: vec![],
                        force_parens: false,
                        param: None,
                        body: vec![SwiftBodyItem::View(SwiftView::call(
                            "Text",
                            vec![(None, label_expr)],
                        ))],
                        trailing: vec![("icon", None, vec![SwiftBodyItem::View(icon_view)])],
                        modifiers: vec![],
                        hang_modifiers: false,
                    }
                }
            } else {
                emit_swift_icon_prop_view(ctx, &tir.icon, SwiftExpr::LitInt(16), fg, false, env)?
                    .unwrap_or(SwiftView::EmptyView)
            }
        } else {
            let label_expr = Self::emit_summary_label_swift(
                tir,
                val_lit,
                &parent_typo.text_transform,
                ctx,
                env,
            )?;
            SwiftView::call("Text", vec![(None, label_expr)])
        };
        if mods.is_empty() {
            Ok(view)
        } else {
            Ok(view.with_modifiers(mods))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve_compose_props<'a>(
        tir: &TabIr<'a>,
        tnorm: &NormalizedNode<'a>,
        emit: &crate::compose::usage::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        c: &ComposeLowerCtx<'_, 'a>,
        parent_size: &KotlinExpr,
        parent_weight: &KotlinExpr,
        parent_family: &KotlinExpr,
        parent_fg: &KotlinExpr,
        parent_typo: &ResolvedTypographySpec<'a>,
    ) -> Result<ComposeTabProps, CompileError> {
        use crate::compose::expr::{emit_font_family_stateful, emit_font_weight_stateful};
        use crate::compose::modifiers::*;
        let tab_tag = c.emit_test_tag(tnorm.id);
        let tab_size = if tir.typography.size.is_present() {
            emit_prop_sp(emit, &tir.typography.size, env, parent_size.clone())?
        } else {
            parent_size.clone()
        };
        let tab_weight = if tir.typography.weight.is_present() {
            emit_font_weight_stateful(emit, &tir.typography.weight, "regular", env)?
        } else {
            parent_weight.clone()
        };
        let tab_family = if tir.typography.font.is_present() {
            emit_font_family_stateful(emit, &tir.typography.font, env)?
        } else {
            parent_family.clone()
        };
        let tab_fg = if tir.typography.color.is_present() {
            emit_prop_color(emit, &tir.typography.color, env, parent_fg.clone())?
        } else {
            parent_fg.clone()
        };
        let tab_label = if tir.label.is_present() {
            let raw = emit_prop_string(emit, &tir.label, env, KotlinExpr::LitStr(String::new()))?;
            let effective_tt = if tir.typography.text_transform.is_present() {
                &tir.typography.text_transform
            } else {
                &parent_typo.text_transform
            };
            Some(emit_compose_text_transform_for_prop(
                emit,
                effective_tt,
                env,
                raw,
            )?)
        } else {
            None
        };
        let mut extra_style =
            emit_compose_extra_text_style_for_typo(emit, parent_typo, env, &tab_size)?;
        extra_style.extend(emit_compose_extra_text_style_for_typo(
            emit,
            &tir.typography,
            env,
            &tab_size,
        )?);
        Ok(ComposeTabProps {
            tab_tag,
            tab_label,
            tab_size,
            tab_weight,
            tab_family,
            tab_fg,
            extra_style,
        })
    }
}

use refinel_core::ast::ValueType;

impl NativeComponent for TabComponent {
    type Ir<'a> = TabIr<'a>;

    const KINDS: &'static [ViewKind] = &[ViewKind::Tab];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        _norm: &NormalizedNode<'a>,
        _c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        let TabIr {
            value,
            label,
            icon,
            disabled,
            accent,
            typography,
            children,
        } = ir;
        let _has_content = value.is_present()
            || label.is_present()
            || icon.is_present()
            || disabled.is_present()
            || accent.is_present()
            || typography.size.is_present()
            || !children.is_empty();
        Ok(SwiftComponentOut::Structural(SwiftView::None))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        _norm: &NormalizedNode<'a>,
        _c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        let TabIr {
            value,
            label,
            icon,
            disabled,
            accent,
            typography,
            children,
        } = ir;
        let _has_content = value.is_present()
            || label.is_present()
            || icon.is_present()
            || disabled.is_present()
            || accent.is_present()
            || typography.size.is_present()
            || !children.is_empty();
        Ok(ComposeComponentOut::Structural(ComposeNode::Empty))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "tab_with_icon_and_disabled",
            rfl: r##"(app TabItemContractApp
  (state tab :string "home")
  (screen Home
    (view
      (vstack :id "root"
        (tabs :id "main_tabs" :bind tab
          (tab :id "tab_home" :value "home" :label "Home" :icon :icon/home
            (text :id "home_view" :value "Welcome"))
          (tab :id "tab_feed" :value "feed" :label "Feed"
            (text :id "feed_view" :value "Feed"))
          (tab :id "tab_locked" :value "admin" :label "Admin" :disabled true
            (text :id "admin_view" :value "Restricted")))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("home_view"),
                ContractStep::ExpectNodeAbsent("feed_view"),
                ContractStep::SelectChoice {
                    node_id: "main_tabs",
                    value: "admin",
                },
                ContractStep::ExpectString {
                    state: "tab",
                    expected: "home",
                },
                ContractStep::SelectChoice {
                    node_id: "main_tabs",
                    value: "feed",
                },
                ContractStep::ExpectString {
                    state: "tab",
                    expected: "feed",
                },
                ContractStep::ExpectNodeExists("feed_view"),
                ContractStep::ExpectNodeAbsent("home_view"),
            ],
            swift_must_contain: &[".disabled(", "Home"],
            compose_must_contain: &["enabled = !(__tabDisabled_", "Tab("],
        }]
    }
}
