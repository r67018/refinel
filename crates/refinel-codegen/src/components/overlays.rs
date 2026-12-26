use crate::component_trait::ChildItemComponent;
use crate::compose::ast::{
    ComposeArg, ComposeArgValue, ComposeBodyItem, ComposeDep, ComposeLambda, ComposeModChain,
    ComposeNode, KotlinExpr, KotlinStmt, KotlinTemplatePart,
};
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftBodyItem, SwiftExpr, SwiftMod, SwiftStmt, SwiftView};
use refinel_core::CompileError;
use refinel_core::ast::{ActionDecl, AlignAnchor, ValueType, ViewKind};
use refinel_core::view_ir::*;
use std::collections::HashMap;

pub struct AlertComponent;

impl AlertComponent {
    fn lower_swift_modifier_inner<'a>(
        ir: &AlertIr<'a>,
        _item: &ChildItemIr<'a, AlertIr<'a>>,
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        actions: &HashMap<&'a str, &ActionDecl>,
    ) -> Result<SwiftMod, CompileError> {
        use crate::swiftui::modifiers::*;

        let AlertIr {
            bind,
            title,
            message,
            confirm_label,
            cancel_label,
            on_confirm,
            on_dismiss,
        } = ir;
        let (_raw, state_ref, binding_expr) = emit_swift_state_bind_prop(ctx, bind, "alert")?;
        if !title.is_present() {
            return Err(CompileError::Internal(
                "alert node missing :title".to_string(),
            ));
        }
        let title_expr = emit_prop_string(ctx, title, env, SwiftExpr::LitStr(String::new()))?;
        let confirm_expr =
            emit_prop_string(ctx, confirm_label, env, SwiftExpr::LitStr("OK".to_string()))?;
        let cancel_expr = if cancel_label.is_present() {
            Some(emit_prop_string(
                ctx,
                cancel_label,
                env,
                SwiftExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let message_expr = if message.is_present() {
            Some(emit_prop_string(
                ctx,
                message,
                env,
                SwiftExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };

        let mut confirm_body = vec![SwiftBodyItem::stmt(SwiftStmt::Assign {
            target: state_ref.clone(),
            op: "=",
            value: SwiftExpr::LitBool(false),
        })];
        confirm_body.extend(
            emit_prop_action_stmts(ctx, on_confirm, actions, env)?
                .into_iter()
                .map(SwiftBodyItem::stmt),
        );
        let mut alert_body = vec![SwiftBodyItem::View(SwiftView::block_call(
            "Button",
            vec![(None, confirm_expr)],
            confirm_body,
        ))];
        if let Some(cancel_lbl) = cancel_expr {
            let mut cancel_body = vec![SwiftBodyItem::stmt(SwiftStmt::Assign {
                target: state_ref,
                op: "=",
                value: SwiftExpr::LitBool(false),
            })];
            cancel_body.extend(
                emit_prop_action_stmts(ctx, on_dismiss, actions, env)?
                    .into_iter()
                    .map(SwiftBodyItem::stmt),
            );
            alert_body.push(SwiftBodyItem::View(SwiftView::block_call(
                "Button",
                vec![
                    (None, cancel_lbl),
                    (Some("role"), SwiftExpr::DotCase("cancel")),
                ],
                cancel_body,
            )));
        }
        let args = vec![(None, title_expr), (Some("isPresented"), binding_expr)];
        if let Some(msg) = message_expr {
            Ok(SwiftMod::MultiClosure {
                name: "alert",
                args,
                params: None,
                body: alert_body,
                trailing: vec![(
                    "message",
                    None,
                    vec![SwiftBodyItem::View(SwiftView::call(
                        "Text",
                        vec![(None, msg)],
                    ))],
                )],
            })
        } else {
            Ok(SwiftMod::closure("alert", args, None, alert_body))
        }
    }

    pub(crate) fn lower_swift_modifier<'a>(
        ir: &AlertIr<'a>,
        item: &ChildItemIr<'a, AlertIr<'a>>,
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        actions: &HashMap<&'a str, &ActionDecl>,
    ) -> Result<(SwiftMod, AlertReceipt), CompileError> {
        let out = Self::lower_swift_modifier_inner(ir, item, ctx, env, actions)?;
        Ok((out, alert_swiftui_receipt(ir)))
    }

    fn lower_hoisted_compose_inner<'a>(
        ir: &AlertIr<'a>,
        norm: &ChildItemIr<'a, AlertIr<'a>>,
        ctx: &crate::compose::screen::ScreenCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        key_suffix: Option<&[KotlinTemplatePart]>,
    ) -> Result<ComposeNode, CompileError> {
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let AlertIr {
            bind,
            title,
            message,
            confirm_label,
            cancel_label,
            on_confirm,
            on_dismiss,
        } = ir;
        let test_tag = emit_test_tag_expr(norm.id, key_suffix);
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "alert")?;
        if !title.is_present() {
            return Err(CompileError::Internal(
                "alert node missing :title".to_string(),
            ));
        }
        let title_expr =
            emit_prop_string(&ctx.emit, title, env, KotlinExpr::LitStr(String::new()))?;
        let message_expr = if message.is_present() {
            Some(emit_prop_string(
                &ctx.emit,
                message,
                env,
                KotlinExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let confirm_expr = emit_prop_string(
            &ctx.emit,
            confirm_label,
            env,
            KotlinExpr::LitStr("OK".to_string()),
        )?;
        let cancel_expr = if cancel_label.is_present() {
            Some(emit_prop_string(
                &ctx.emit,
                cancel_label,
                env,
                KotlinExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let has_cancel = cancel_expr.is_some();
        let mut confirm_stmts = vec![KotlinStmt::assign(
            KotlinExpr::sym(state_ident.clone()),
            KotlinExpr::LitBool(false),
        )];
        confirm_stmts.extend(build_compose_action_stmts_for_prop(ctx, on_confirm, env)?);
        let mut dismiss_stmts = vec![KotlinStmt::assign(
            KotlinExpr::sym(state_ident.clone()),
            KotlinExpr::LitBool(false),
        )];
        dismiss_stmts.extend(build_compose_action_stmts_for_prop(ctx, on_dismiss, env)?);

        let mut tag_mod = ComposeModChain::new();
        tag_mod.push_expr_call("testTag", vec![(None, test_tag)]);
        let basic_text_lambda = |expr: KotlinExpr| {
            ComposeArgValue::Lambda(ComposeLambda::inline(vec![ComposeBodyItem::Node(
                ComposeNode::call_single(
                    "BasicText",
                    vec![(Some("text"), ComposeArgValue::Expr(expr))],
                    vec![],
                ),
            )]))
        };
        let text_button_lambda = |stmts: Vec<KotlinStmt>, label: KotlinExpr| {
            ComposeArgValue::Lambda(ComposeLambda {
                params: None,
                body: vec![ComposeBodyItem::Node(ComposeNode::Call {
                    callee: "TextButton".to_string(),
                    args: vec![(
                        Some("onClick"),
                        ComposeArgValue::Lambda(ComposeLambda::inline_stmts(stmts)),
                    )],
                    single_line: true,
                    trailing_param: None,
                    body: Some(vec![ComposeBodyItem::Node(ComposeNode::call_single(
                        "BasicText",
                        vec![(Some("text"), ComposeArgValue::Expr(label))],
                        vec![],
                    ))]),
                    deps: vec![],
                })],
                multiline: true,
            })
        };

        let mut args: Vec<ComposeArg> = vec![
            (Some("modifier"), ComposeArgValue::Mod(tag_mod)),
            (
                Some("onDismissRequest"),
                ComposeArgValue::Lambda(ComposeLambda::inline_stmts(if has_cancel {
                    dismiss_stmts.clone()
                } else {
                    vec![]
                })),
            ),
            (
                Some("properties"),
                ComposeArgValue::Expr(KotlinExpr::call(
                    "DialogProperties",
                    vec![
                        (Some("dismissOnBackPress"), KotlinExpr::LitBool(has_cancel)),
                        (Some("dismissOnClickOutside"), KotlinExpr::LitBool(false)),
                    ],
                )),
            ),
            (Some("title"), basic_text_lambda(title_expr)),
        ];
        if let Some(msg) = message_expr {
            args.push((Some("text"), basic_text_lambda(msg)));
        }
        args.push((
            Some("confirmButton"),
            text_button_lambda(confirm_stmts, confirm_expr),
        ));
        if let Some(cancel) = cancel_expr {
            args.push((
                Some("dismissButton"),
                text_button_lambda(dismiss_stmts, cancel),
            ));
        }
        Ok(ComposeNode::IfElse {
            cond: KotlinExpr::sym(state_ident),
            then_body: vec![ComposeBodyItem::Node(ComposeNode::call_multi(
                "AlertDialog",
                args,
                None,
                vec![ComposeDep::Alert, ComposeDep::BasicText],
            ))],
            else_body: None,
            deps: vec![],
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AlertReceipt {
    pub bind: crate::PropReceipt,
    pub title: crate::PropReceipt,
    pub message: crate::PropReceipt,
    pub confirm_label: crate::PropReceipt,
    pub cancel_label: crate::PropReceipt,
    pub on_confirm: crate::PropReceipt,
    pub on_dismiss: crate::PropReceipt,
}

fn alert_swiftui_receipt(ir: &AlertIr<'_>) -> AlertReceipt {
    AlertReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        title: crate::emit::swiftui::emit_prop_receipt(&ir.title),
        message: crate::emit::swiftui::emit_prop_receipt(&ir.message),
        confirm_label: crate::emit::swiftui::emit_prop_receipt(&ir.confirm_label),
        cancel_label: crate::emit::swiftui::emit_prop_receipt(&ir.cancel_label),
        on_confirm: crate::emit::swiftui::emit_prop_receipt(&ir.on_confirm),
        on_dismiss: crate::emit::swiftui::emit_prop_receipt(&ir.on_dismiss),
    }
}

fn alert_compose_receipt(ir: &AlertIr<'_>) -> AlertReceipt {
    AlertReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        title: crate::emit::compose::emit_prop_receipt(&ir.title),
        message: crate::emit::compose::emit_prop_receipt(&ir.message),
        confirm_label: crate::emit::compose::emit_prop_receipt(&ir.confirm_label),
        cancel_label: crate::emit::compose::emit_prop_receipt(&ir.cancel_label),
        on_confirm: crate::emit::compose::emit_prop_receipt(&ir.on_confirm),
        on_dismiss: crate::emit::compose::emit_prop_receipt(&ir.on_dismiss),
    }
}

impl AlertComponent {
    pub(crate) fn lower_hoisted_compose<'a>(
        ir: &AlertIr<'a>,
        item: &ChildItemIr<'a, AlertIr<'a>>,
        ctx: &crate::compose::screen::ScreenCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        key_suffix: Option<&[KotlinTemplatePart]>,
    ) -> Result<(ComposeNode, AlertReceipt), CompileError> {
        let out = Self::lower_hoisted_compose_inner(ir, item, ctx, env, key_suffix)?;
        Ok((out, alert_compose_receipt(ir)))
    }
}

impl ChildItemComponent for AlertComponent {
    type Ir<'a> = AlertIr<'a>;
    type Receipt = AlertReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Alert];

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "alert_hoisting_and_bind",
            rfl: r##"(app AlertContractApp
  (state show_alert :bool false)
  (state confirmed :bool false)
  (state dismissed :bool false)
  (action open_alert [] (set! show_alert true))
  (action confirm [] (set! confirmed true))
  (action cancel [] (set! dismissed true))
  (screen Home
    (view
      (vstack :id "root"
        (button :id "open" :label "Delete" :on-tap (call open_alert))
        (alert :id "confirm_alert" :bind show_alert :title "Confirm" :message "Proceed?" :confirm-label "Yes" :cancel-label "No" :on-confirm (call confirm) :on-dismiss (call cancel))))))"##,
            steps: &[
                ContractStep::ExpectNodeAbsent("confirm_alert"),
                ContractStep::Tap("open"),
                ContractStep::ExpectBool {
                    state: "show_alert",
                    expected: true,
                },
                ContractStep::ExpectNodeExists("confirm_alert"),
                ContractStep::DismissOverlay("confirm_alert"),
                ContractStep::ExpectBool {
                    state: "show_alert",
                    expected: false,
                },
                ContractStep::ExpectBool {
                    state: "dismissed",
                    expected: true,
                },
                ContractStep::ExpectNodeAbsent("confirm_alert"),
                ContractStep::Tap("open"),
                ContractStep::ExpectNodeExists("confirm_alert"),
                ContractStep::ConfirmAlert("confirm_alert"),
                ContractStep::ExpectBool {
                    state: "show_alert",
                    expected: false,
                },
                ContractStep::ExpectBool {
                    state: "confirmed",
                    expected: true,
                },
                ContractStep::ExpectNodeAbsent("confirm_alert"),
            ],
            swift_must_contain: &[".alert("],
            compose_must_contain: &["AlertDialog("],
        }]
    }
}

pub struct SheetComponent;

impl SheetComponent {
    #[allow(clippy::too_many_arguments)]
    fn lower_swift_modifier_inner<'a>(
        ir: &SheetIr<'a>,
        norm: &ChildItemIr<'a, SheetIr<'a>>,
        hoisted_dialogs: &[&ChildItemIr<'a, DialogIr<'a>>],
        no_dialog_open_guard: Option<&SwiftExpr>,
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        actions: &HashMap<&'a str, &ActionDecl>,
        loop_counter: &mut usize,
    ) -> Result<SwiftMod, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;
        use crate::swiftui::pipeline::{
            build_swift_sheet_chrome_mods, lower_swift_overlay_children,
        };

        let SheetIr {
            bind,
            on_dismiss,
            gap,
            align,
            children,
        } = ir;
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::VStack, align.base_or_none_keyword());
        let (_raw, state_ref, _binding_expr) = emit_swift_state_bind_prop(ctx, bind, "sheet")?;
        let dismiss_stmts = emit_prop_action_stmts(ctx, on_dismiss, actions, env)?;
        let has_dismiss_action = on_dismiss.is_present();
        let gap_expr = emit_prop_dimension(ctx, gap, env, SwiftExpr::LitInt(0))?;
        let radius = emit_prop_dimension(ctx, &norm.style.radius, env, SwiftExpr::LitInt(16))?;
        let sheet_id = SwiftExpr::LitStr(norm.id.to_string());
        let (vstack_body, tr_mods) =
            lower_swift_overlay_children(ctx, children, env, actions, loop_counter)?;
        let nested_dialog_mod = if !hoisted_dialogs.is_empty() {
            let (out, _receipts) = DialogComponent::lower_swift_overlay(
                ctx,
                hoisted_dialogs,
                None,
                env,
                actions,
                loop_counter,
            )?;
            Some(out)
        } else {
            None
        };
        let dismiss_action = extract_static_action_call(on_dismiss);
        let mut mods = tr_mods;
        mods.extend(build_swift_sheet_chrome_mods(
            ctx,
            &norm.style,
            env,
            &state_ref,
            no_dialog_open_guard,
            dismiss_action,
            actions,
            radius,
            sheet_id,
            nested_dialog_mod,
        )?);

        let set_closure = if has_dismiss_action {
            SwiftExpr::Closure {
                params: Some("__newVal".to_string()),
                ret_ty: None,
                body: vec![
                    SwiftStmt::Let {
                        name: "__wasOpen".to_string(),
                        ty: None,
                        value: state_ref.clone(),
                    },
                    SwiftStmt::Assign {
                        target: state_ref.clone(),
                        op: "=",
                        value: SwiftExpr::sym("__newVal"),
                    },
                    SwiftStmt::IfElse {
                        cond: SwiftExpr::ui_binary(
                            "&&",
                            SwiftExpr::sym("__wasOpen"),
                            SwiftExpr::ui_unary("!", SwiftExpr::sym("__newVal")),
                        ),
                        then_body: dismiss_stmts,
                        else_body: None,
                        inline_single: false,
                    },
                ],
                multiline: true,
            }
        } else {
            SwiftExpr::Closure {
                params: None,
                ret_ty: None,
                body: vec![SwiftStmt::Assign {
                    target: state_ref.clone(),
                    op: "=",
                    value: SwiftExpr::sym("$0"),
                }],
                multiline: false,
            }
        };
        let is_presented = SwiftExpr::call(
            "Binding",
            vec![
                (
                    Some("get"),
                    SwiftExpr::Closure {
                        params: None,
                        ret_ty: None,
                        body: vec![SwiftStmt::Expr(state_ref)],
                        multiline: false,
                    },
                ),
                (Some("set"), set_closure),
            ],
        );
        let align_expr = if align.has_state_override() {
            emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| {
                    swift_horizontal_alignment_expr(
                        AlignAnchor::from_keyword_for_kind(ViewKind::VStack, Some(kw)).horizontal,
                    )
                },
                swift_horizontal_alignment_expr(anchor.horizontal),
            )?
        } else {
            swift_horizontal_alignment_expr(anchor.horizontal)
        };
        let anchor_view = SwiftView::ChainedBlock {
            receiver: SwiftExpr::sym("Color.clear")
                .method("allowsHitTesting", vec![(None, SwiftExpr::LitBool(false))]),
            method: "sheet",
            args: vec![(Some("isPresented"), is_presented)],
            body: vec![SwiftBodyItem::View(
                SwiftView::block_call(
                    "VStack",
                    vec![(Some("alignment"), align_expr), (Some("spacing"), gap_expr)],
                    vstack_body,
                )
                .with_modifiers(mods),
            )],
        };
        Ok(SwiftMod::closure(
            "background",
            vec![],
            None,
            vec![SwiftBodyItem::View(anchor_view)],
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_swift_modifier<'a>(
        ir: &SheetIr<'a>,
        item: &ChildItemIr<'a, SheetIr<'a>>,
        hoisted_dialogs: &[&ChildItemIr<'a, DialogIr<'a>>],
        no_dialog_open_guard: Option<&SwiftExpr>,
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        actions: &HashMap<&'a str, &ActionDecl>,
        loop_counter: &mut usize,
    ) -> Result<(SwiftMod, SheetReceipt), CompileError> {
        let out = Self::lower_swift_modifier_inner(
            ir,
            item,
            hoisted_dialogs,
            no_dialog_open_guard,
            ctx,
            env,
            actions,
            loop_counter,
        )?;
        Ok((out, sheet_swiftui_receipt(ir)))
    }

    fn lower_compose_sheet_inner<'a>(
        ir: &SheetIr<'a>,
        norm: &ChildItemIr<'a, SheetIr<'a>>,
        ctx: &crate::compose::screen::ScreenCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<ComposeNode, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::pipeline::{
            build_compose_sheet_chrome, lower_compose_overlay_children,
        };
        use crate::compose::screen::*;

        let SheetIr {
            bind,
            on_dismiss,
            gap,
            align,
            children,
        } = ir;
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::VStack, align.base_or_none_keyword());
        let prev_deps = ctx.emit.replace_deps(Vec::new());
        let test_tag = emit_test_tag_expr(norm.id, None);
        let (_raw_name, state_ident) = match emit_compose_state_bind_prop(bind, "sheet") {
            Ok(v) => v,
            Err(e) => {
                ctx.emit.replace_deps(prev_deps);
                return Err(e);
            }
        };
        let mut dismiss_stmts = vec![KotlinStmt::assign(
            KotlinExpr::sym(state_ident.clone()),
            KotlinExpr::LitBool(false),
        )];
        dismiss_stmts.extend(build_compose_action_stmts_for_prop(ctx, on_dismiss, env)?);
        let gap_expr = emit_prop_dp(&ctx.emit, gap, env, KotlinExpr::DpInt(0))?;
        let align_expr = if align.has_state_override() {
            emit_prop_keyword_expr(
                &ctx.emit,
                align,
                env,
                |kw| {
                    compose_horizontal_alignment_expr(
                        AlignAnchor::from_keyword_for_kind(ViewKind::VStack, Some(kw)).horizontal,
                    )
                },
                compose_horizontal_alignment_expr(anchor.horizontal),
            )?
        } else {
            compose_horizontal_alignment_expr(anchor.horizontal)
        };
        let chrome = build_compose_sheet_chrome(ctx, &norm.style, env, test_tag)?;
        let state_var = format!("__sheetState_{}", ctx.emit.next_local_id());
        let children_items = lower_compose_overlay_children(ctx, children, env)?;
        let deps = ctx.emit.replace_deps(prev_deps);
        let col_node = ComposeNode::call_multi(
            "Column",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(chrome.col_mod)),
                (
                    Some("verticalArrangement"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "Arrangement.spacedBy",
                        vec![(None, gap_expr)],
                    )),
                ),
                (
                    Some("horizontalAlignment"),
                    ComposeArgValue::Expr(align_expr),
                ),
            ],
            Some(children_items),
            Vec::new(),
        );
        let modal_inner = if let Some(ld) = chrome.layout_dir {
            ComposeNode::Call {
                callee: "CompositionLocalProvider".to_string(),
                args: vec![(
                    None,
                    ComposeArgValue::Expr(KotlinExpr::infix(
                        "provides",
                        KotlinExpr::sym("LocalLayoutDirection"),
                        KotlinExpr::sym(ld),
                    )),
                )],
                single_line: true,
                trailing_param: None,
                body: Some(vec![ComposeBodyItem::Node(col_node)]),
                deps: vec![],
            }
        } else {
            col_node
        };
        let modal = ComposeNode::call_multi(
            "ModalBottomSheet",
            vec![
                (
                    Some("onDismissRequest"),
                    ComposeArgValue::Lambda(ComposeLambda::inline_stmts(dismiss_stmts)),
                ),
                (
                    Some("sheetState"),
                    ComposeArgValue::Expr(KotlinExpr::sym(state_var.clone())),
                ),
                (
                    Some("containerColor"),
                    ComposeArgValue::Expr(chrome.container_color),
                ),
                (Some("dragHandle"), ComposeArgValue::Expr(KotlinExpr::Null)),
                (Some("shape"), ComposeArgValue::Expr(chrome.shape_expr)),
                (Some("modifier"), ComposeArgValue::Mod(chrome.sheet_mod)),
            ],
            Some(vec![ComposeBodyItem::Node(modal_inner)]),
            Vec::new(),
        );
        Ok(ComposeNode::IfElse {
            cond: KotlinExpr::sym(state_ident),
            then_body: vec![
                ComposeBodyItem::stmt(KotlinStmt::val(
                    state_var,
                    KotlinExpr::call(
                        "rememberModalBottomSheetState",
                        vec![(Some("skipPartiallyExpanded"), KotlinExpr::LitBool(true))],
                    ),
                )),
                ComposeBodyItem::Node(modal),
            ],
            else_body: None,
            deps,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SheetReceipt {
    pub bind: crate::PropReceipt,
    pub on_dismiss: crate::PropReceipt,
    pub gap: crate::PropReceipt,
    pub align: crate::PropReceipt,
}

fn sheet_swiftui_receipt(ir: &SheetIr<'_>) -> SheetReceipt {
    SheetReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        on_dismiss: crate::emit::swiftui::emit_prop_receipt(&ir.on_dismiss),
        gap: crate::emit::swiftui::emit_prop_receipt(&ir.gap),
        align: crate::emit::swiftui::emit_prop_receipt(&ir.align),
    }
}

fn sheet_compose_receipt(ir: &SheetIr<'_>) -> SheetReceipt {
    SheetReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        on_dismiss: crate::emit::compose::emit_prop_receipt(&ir.on_dismiss),
        gap: crate::emit::compose::emit_prop_receipt(&ir.gap),
        align: crate::emit::compose::emit_prop_receipt(&ir.align),
    }
}

impl SheetComponent {
    pub(crate) fn lower_compose_sheet<'a>(
        ir: &SheetIr<'a>,
        item: &ChildItemIr<'a, SheetIr<'a>>,
        ctx: &crate::compose::screen::ScreenCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<(ComposeNode, SheetReceipt), CompileError> {
        let out = Self::lower_compose_sheet_inner(ir, item, ctx, env)?;
        Ok((out, sheet_compose_receipt(ir)))
    }
}

impl ChildItemComponent for SheetComponent {
    type Ir<'a> = SheetIr<'a>;
    type Receipt = SheetReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Sheet];

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "sheet_presentation_and_content",
            rfl: r##"(app SheetContractApp
  (state open :bool false)
  (state dismissed :int 0)
  (action show [] (set! open true))
  (action closed [] (set! dismissed (+ dismissed 1)))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "main_label" :value "Main")
        (button :id "open_sheet" :label "Open" :on-tap (call show))
        (sheet :id "details_sheet" :bind open :gap 12 :on-dismiss (call closed)
          (text :id "sheet_title" :value "Details"))))))"##,
            steps: &[
                ContractStep::ExpectNodeAbsent("sheet_title"),
                ContractStep::Tap("open_sheet"),
                ContractStep::ExpectBool {
                    state: "open",
                    expected: true,
                },
                ContractStep::ExpectNodeExists("sheet_title"),
                ContractStep::DismissOverlay("details_sheet"),
                ContractStep::ExpectBool {
                    state: "open",
                    expected: false,
                },
                ContractStep::ExpectInt {
                    state: "dismissed",
                    expected: 1,
                },
                ContractStep::ExpectNodeAbsent("sheet_title"),
            ],
            swift_must_contain: &[".sheet("],
            compose_must_contain: &["ModalBottomSheet("],
        }]
    }
}

pub struct DialogComponent;

impl DialogComponent {
    fn lower_swift_overlay_inner<'a>(
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        dialogs: &[&ChildItemIr<'a, DialogIr<'a>>],
        outer_guard: Option<&SwiftExpr>,
        env: &HashMap<&'a str, ValueType>,
        actions: &HashMap<&'a str, &ActionDecl>,
        loop_counter: &mut usize,
    ) -> Result<SwiftMod, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;
        use crate::swiftui::pipeline::{
            build_swift_dialog_card_mods, lower_swift_overlay_children,
        };

        let mut dialog_items = Vec::with_capacity(dialogs.len());
        for dialog_item in dialogs {
            let dir = &dialog_item.ir;
            let dnorm = *dialog_item;
            let DialogIr {
                bind,
                on_dismiss,
                dismissible,
                gap,
                align,
                children,
            } = dir;
            let anchor =
                AlignAnchor::from_keyword_for_kind(ViewKind::VStack, align.base_or_none_keyword());
            let (_raw, state_ref, _binding_expr) = emit_swift_state_bind_prop(ctx, bind, "dialog")?;
            let dismiss_stmts = emit_prop_action_stmts(ctx, on_dismiss, actions, env)?;
            let static_dismissible = if !dismissible.is_present() {
                Some(true)
            } else {
                dismissible.static_bool()
            };
            let dynamic_dismissible = if static_dismissible.is_none() {
                Some(emit_prop_bool(ctx, dismissible, env, true)?)
            } else {
                None
            };
            let align_expr = if align.has_state_override() {
                emit_prop_keyword_expr(
                    ctx,
                    align,
                    env,
                    |kw| {
                        swift_horizontal_alignment_expr(
                            AlignAnchor::from_keyword_for_kind(ViewKind::VStack, Some(kw))
                                .horizontal,
                        )
                    },
                    swift_horizontal_alignment_expr(anchor.horizontal),
                )?
            } else {
                swift_horizontal_alignment_expr(anchor.horizontal)
            };
            let gap_expr = emit_prop_dimension(ctx, gap, env, SwiftExpr::LitInt(0))?;
            let dialog_id = SwiftExpr::LitStr(dnorm.id.to_string());

            let mut backdrop_mods = vec![SwiftMod::call("ignoresSafeArea", vec![])];
            if static_dismissible != Some(false) {
                let mut close_stmts = vec![SwiftStmt::Assign {
                    target: state_ref.clone(),
                    op: "=",
                    value: SwiftExpr::LitBool(false),
                }];
                close_stmts.extend(dismiss_stmts);
                let body_stmts = if let Some(d_expr) = &dynamic_dismissible {
                    vec![SwiftStmt::IfElse {
                        cond: d_expr.clone(),
                        then_body: close_stmts,
                        else_body: None,
                        inline_single: false,
                    }]
                } else {
                    close_stmts
                };
                backdrop_mods.push(SwiftMod::closure(
                    "onTapGesture",
                    vec![],
                    None,
                    body_stmts.into_iter().map(SwiftBodyItem::stmt).collect(),
                ));
            }
            let backdrop = SwiftView::Expr {
                expr: SwiftExpr::sym("Color.black")
                    .method("opacity", vec![(None, SwiftExpr::LitDouble(0.4))]),
                modifiers: backdrop_mods,
            };

            let (card_body, tr_mods) =
                lower_swift_overlay_children(ctx, children, env, actions, loop_counter)?;
            let dismiss_action = extract_static_action_call(on_dismiss);
            let mut card_mods = tr_mods;
            card_mods.extend(build_swift_dialog_card_mods(
                ctx,
                &dnorm.style,
                env,
                &state_ref,
                static_dismissible,
                dynamic_dismissible.as_ref(),
                dismiss_action,
                actions,
            )?);
            let card = SwiftView::block_call(
                "VStack",
                vec![(Some("alignment"), align_expr), (Some("spacing"), gap_expr)],
                card_body,
            )
            .with_modifiers(card_mods);

            let zstack = SwiftView::block(
                "ZStack",
                vec![SwiftBodyItem::View(backdrop), SwiftBodyItem::View(card)],
            )
            .with_modifiers([SwiftMod::call("id", vec![(None, dialog_id)])]);

            dialog_items.push(SwiftBodyItem::View(SwiftView::IfElse {
                cond: state_ref,
                then_body: vec![SwiftBodyItem::View(zstack)],
                else_body: None,
            }));
        }
        let body = if let Some(guard_expr) = outer_guard {
            vec![SwiftBodyItem::View(SwiftView::IfElse {
                cond: guard_expr.clone(),
                then_body: dialog_items,
                else_body: None,
            })]
        } else {
            dialog_items
        };
        Ok(SwiftMod::closure("overlay", vec![], None, body))
    }

    pub(crate) fn lower_swift_overlay<'a>(
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        dialogs: &[&ChildItemIr<'a, DialogIr<'a>>],
        outer_guard: Option<&SwiftExpr>,
        env: &HashMap<&'a str, ValueType>,
        actions: &HashMap<&'a str, &ActionDecl>,
        loop_counter: &mut usize,
    ) -> Result<(SwiftMod, Vec<DialogReceipt>), CompileError> {
        let receipts = dialogs
            .iter()
            .map(|item| dialog_swiftui_receipt(&item.ir))
            .collect();
        let out =
            Self::lower_swift_overlay_inner(ctx, dialogs, outer_guard, env, actions, loop_counter)?;
        Ok((out, receipts))
    }

    fn lower_compose_dialog_inner<'a>(
        ir: &DialogIr<'a>,
        norm: &ChildItemIr<'a, DialogIr<'a>>,
        ctx: &crate::compose::screen::ScreenCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<ComposeNode, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::pipeline::{
            build_compose_dialog_chrome, lower_compose_overlay_children,
        };
        use crate::compose::screen::*;

        let DialogIr {
            bind,
            on_dismiss,
            dismissible,
            gap,
            align,
            children,
        } = ir;
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::VStack, align.base_or_none_keyword());
        let prev_deps = ctx.emit.replace_deps(Vec::new());
        let test_tag = emit_test_tag_expr(norm.id, None);
        let (_raw_name, state_ident) = match emit_compose_state_bind_prop(bind, "dialog") {
            Ok(v) => v,
            Err(e) => {
                ctx.emit.replace_deps(prev_deps);
                return Err(e);
            }
        };
        let mut dismiss_stmts = vec![KotlinStmt::assign(
            KotlinExpr::sym(state_ident.clone()),
            KotlinExpr::LitBool(false),
        )];
        dismiss_stmts.extend(build_compose_action_stmts_for_prop(ctx, on_dismiss, env)?);
        let static_dismiss = if !dismissible.is_present() {
            Some(true)
        } else {
            dismissible.static_bool()
        };
        let dismiss_expr = emit_prop_bool(&ctx.emit, dismissible, env, true)?;
        let gap_expr = emit_prop_dp(&ctx.emit, gap, env, KotlinExpr::DpInt(0))?;
        let align_expr = if align.has_state_override() {
            emit_prop_keyword_expr(
                &ctx.emit,
                align,
                env,
                |kw| {
                    compose_horizontal_alignment_expr(
                        AlignAnchor::from_keyword_for_kind(ViewKind::VStack, Some(kw)).horizontal,
                    )
                },
                compose_horizontal_alignment_expr(anchor.horizontal),
            )?
        } else {
            compose_horizontal_alignment_expr(anchor.horizontal)
        };
        let chrome = build_compose_dialog_chrome(ctx, &norm.style, env, test_tag)?;
        let mut then_body = Vec::new();
        let dismiss_var = if static_dismiss.is_none() {
            let v = format!("__dlgDismissible_{}", ctx.emit.next_local_id());
            then_body.push(ComposeBodyItem::stmt(KotlinStmt::val(
                v.clone(),
                dismiss_expr,
            )));
            KotlinExpr::sym(v)
        } else {
            dismiss_expr
        };
        let on_dismiss_req = match static_dismiss {
            Some(true) => dismiss_stmts,
            Some(false) => vec![],
            None => vec![KotlinStmt::IfElse {
                cond: dismiss_var.clone(),
                then_body: dismiss_stmts,
                else_body: None,
                inline_single: true,
                brace_single: true,
            }],
        };
        let children_items = lower_compose_overlay_children(ctx, children, env)?;
        let deps = ctx.emit.replace_deps(prev_deps);
        let col_node = ComposeNode::call_multi(
            "Column",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(chrome.card_mod)),
                (
                    Some("verticalArrangement"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "Arrangement.spacedBy",
                        vec![(None, gap_expr)],
                    )),
                ),
                (
                    Some("horizontalAlignment"),
                    ComposeArgValue::Expr(align_expr),
                ),
            ],
            Some(children_items),
            Vec::new(),
        );
        let dlg_inner = if let Some(ld) = chrome.layout_dir {
            ComposeNode::Call {
                callee: "CompositionLocalProvider".to_string(),
                args: vec![(
                    None,
                    ComposeArgValue::Expr(KotlinExpr::infix(
                        "provides",
                        KotlinExpr::sym("LocalLayoutDirection"),
                        KotlinExpr::sym(ld),
                    )),
                )],
                single_line: true,
                trailing_param: None,
                body: Some(vec![ComposeBodyItem::Node(col_node)]),
                deps: vec![],
            }
        } else {
            col_node
        };
        let dlg = ComposeNode::call_multi(
            "Dialog",
            vec![
                (
                    Some("onDismissRequest"),
                    ComposeArgValue::Lambda(ComposeLambda::inline_stmts(on_dismiss_req)),
                ),
                (
                    Some("properties"),
                    ComposeArgValue::Expr(KotlinExpr::CallMultiline {
                        callee: "DialogProperties",
                        args: vec![
                            (Some("dismissOnBackPress"), dismiss_var.clone()),
                            (Some("dismissOnClickOutside"), dismiss_var),
                            (Some("usePlatformDefaultWidth"), KotlinExpr::LitBool(false)),
                        ],
                    }),
                ),
            ],
            Some(vec![ComposeBodyItem::Node(dlg_inner)]),
            Vec::new(),
        );
        then_body.push(ComposeBodyItem::Node(dlg));
        Ok(ComposeNode::IfElse {
            cond: KotlinExpr::sym(state_ident),
            then_body,
            else_body: None,
            deps,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DialogReceipt {
    pub bind: crate::PropReceipt,
    pub on_dismiss: crate::PropReceipt,
    pub dismissible: crate::PropReceipt,
    pub gap: crate::PropReceipt,
    pub align: crate::PropReceipt,
}

fn dialog_swiftui_receipt(ir: &DialogIr<'_>) -> DialogReceipt {
    DialogReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        on_dismiss: crate::emit::swiftui::emit_prop_receipt(&ir.on_dismiss),
        dismissible: crate::emit::swiftui::emit_prop_receipt(&ir.dismissible),
        gap: crate::emit::swiftui::emit_prop_receipt(&ir.gap),
        align: crate::emit::swiftui::emit_prop_receipt(&ir.align),
    }
}

fn dialog_compose_receipt(ir: &DialogIr<'_>) -> DialogReceipt {
    DialogReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        on_dismiss: crate::emit::compose::emit_prop_receipt(&ir.on_dismiss),
        dismissible: crate::emit::compose::emit_prop_receipt(&ir.dismissible),
        gap: crate::emit::compose::emit_prop_receipt(&ir.gap),
        align: crate::emit::compose::emit_prop_receipt(&ir.align),
    }
}

impl DialogComponent {
    pub(crate) fn lower_compose_dialog<'a>(
        ir: &DialogIr<'a>,
        item: &ChildItemIr<'a, DialogIr<'a>>,
        ctx: &crate::compose::screen::ScreenCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<(ComposeNode, DialogReceipt), CompileError> {
        let out = Self::lower_compose_dialog_inner(ir, item, ctx, env)?;
        Ok((out, dialog_compose_receipt(ir)))
    }
}

impl ChildItemComponent for DialogComponent {
    type Ir<'a> = DialogIr<'a>;
    type Receipt = DialogReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Dialog];

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "dialog_overlay_and_dismissible",
            rfl: r##"(app DialogContractApp
  (state open :bool false)
  (state can_close :bool false)
  (state dismissed :int 0)
  (action show [] (set! open true))
  (action closed [] (set! dismissed (+ dismissed 1)))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "home_label" :value "Home")
        (button :id "open_dlg" :label "Open" :on-tap (call show))
        (dialog :id "confirm_dialog" :bind open :dismissible can_close :gap 12 :on-dismiss (call closed)
          (text :id "dialog_title" :value "Modal"))))))"##,
            steps: &[
                ContractStep::ExpectNodeAbsent("dialog_title"),
                ContractStep::Tap("open_dlg"),
                ContractStep::ExpectNodeExists("dialog_title"),
                ContractStep::DismissOverlay("confirm_dialog"),
                ContractStep::ExpectBool {
                    state: "open",
                    expected: true,
                },
                ContractStep::ExpectNodeExists("dialog_title"),
                ContractStep::SetBool {
                    state: "can_close",
                    value: true,
                },
                ContractStep::DismissOverlay("confirm_dialog"),
                ContractStep::ExpectBool {
                    state: "open",
                    expected: false,
                },
                ContractStep::ExpectInt {
                    state: "dismissed",
                    expected: 1,
                },
                ContractStep::ExpectNodeAbsent("dialog_title"),
            ],
            swift_must_contain: &["\"Modal\""],
            compose_must_contain: &["Dialog("],
        }]
    }
}
