use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeMod,
    ComposeNode, KotlinExpr, KotlinMethodDecl, KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftComponentOut, SwiftExpr, SwiftMod, SwiftSurfaceConfig, SwiftView};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct DatePickerComponent;

#[derive(Debug, Clone, Copy)]
pub struct DatePickerReceipt {
    pub bind: crate::PropReceipt,
    pub min: crate::PropReceipt,
    pub max: crate::PropReceipt,
    pub placeholder: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub font: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub accent: crate::PropReceipt,
}

fn date_picker_swiftui_receipt(ir: &DatePickerIr<'_>) -> DatePickerReceipt {
    DatePickerReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        min: crate::emit::swiftui::emit_prop_receipt(&ir.min),
        max: crate::emit::swiftui::emit_prop_receipt(&ir.max),
        placeholder: crate::emit::swiftui::emit_prop_receipt(&ir.placeholder),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
    }
}

fn date_picker_compose_receipt(ir: &DatePickerIr<'_>) -> DatePickerReceipt {
    DatePickerReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        min: crate::emit::compose::emit_prop_receipt(&ir.min),
        max: crate::emit::compose::emit_prop_receipt(&ir.max),
        placeholder: crate::emit::compose::emit_prop_receipt(&ir.placeholder),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
    }
}

impl DatePickerComponent {
    fn lower_swiftui_inner<'a>(
        ir: &DatePickerIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let DatePickerIr {
            bind,
            min,
            max,
            placeholder,
            on_change,
            disabled,
            accent,
            typography,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let (_raw, state_ref, binding_expr) = emit_swift_state_bind_prop(ctx, bind, "date-picker")?;
        let min_date = if min.is_present() {
            Some(emit_prop_string(
                ctx,
                min,
                env,
                SwiftExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let max_date = if max.is_present() {
            Some(emit_prop_string(
                ctx,
                max,
                env,
                SwiftExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::sym("Color.primary"),
            env,
        )?;
        let selection_expr =
            SwiftExpr::call("RefinelDateHelper.isoBinding", vec![(None, binding_expr)]);
        let view = if min_date.is_some() || max_date.is_some() || placeholder.is_present() {
            let min_arg = min_date.unwrap_or(SwiftExpr::Nil);
            let max_arg = max_date.unwrap_or(SwiftExpr::Nil);
            let mut args = vec![
                (Some("selection"), selection_expr),
                (Some("minDate"), min_arg),
                (Some("maxDate"), max_arg),
            ];
            if placeholder.is_present() {
                let raw_ph =
                    emit_prop_string(ctx, placeholder, env, SwiftExpr::LitStr(String::new()))?;
                let ph_expr = apply_swift_text_transform_for_prop(
                    ctx,
                    &typography.text_transform,
                    env,
                    raw_ph,
                )?;
                args.push((Some("placeholder"), ph_expr));
                args.push((Some("isEmpty"), state_ref.clone().member("isEmpty")));
                args.push((Some("placeholderColor"), fg.clone()));
            }
            SwiftView::call("RefinelDatePickerView", args)
        } else {
            SwiftView::call(
                "DatePicker",
                vec![
                    (None, SwiftExpr::LitStr(String::new())),
                    (Some("selection"), selection_expr),
                    (Some("displayedComponents"), SwiftExpr::DotCase("date")),
                ],
            )
        };
        let mut pre_mods = vec![SwiftMod::call("labelsHidden", vec![])];
        if typography.font.is_present()
            || typography.weight.is_present()
            || typography.size.is_present()
        {
            pre_mods.push(SwiftMod::call("font", vec![(None, font_expr)]));
        }
        if typography.color.is_present() {
            pre_mods.push(SwiftMod::call("foregroundStyle", vec![(None, fg)]));
        }
        pre_mods.extend(build_swift_typography_from_spec(
            ctx, typography, env, &size,
        )?);
        if accent.is_present() {
            let accent_val =
                emit_prop_color(ctx, accent, env, SwiftExpr::sym("Color.accentColor"))?;
            pre_mods.push(SwiftMod::call("tint", vec![(None, accent_val)]));
        }
        if let Some(m) = c.disabled_mod(disabled)? {
            pre_mods.push(m);
        }
        let mut post_surface_mods = Vec::new();
        if let Some(m) = build_swift_on_change_modifier_for_prop(
            ctx,
            on_change,
            &StatefulProp::empty("max-length"),
            node_id,
            &state_ref,
            actions,
            env,
        )? {
            post_surface_mods.push(m);
        }
        Ok(SwiftComponentOut::Leaf {
            view: view.with_modifiers(pre_mods),
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            post_surface_mods,
        })
    }

    fn lower_compose_inner<'a>(
        ir: &DatePickerIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let DatePickerIr {
            bind,
            min,
            max,
            placeholder,
            on_change,
            disabled,
            accent,
            typography,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let node_id = c.node_id;
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "date-picker")?;
        let raw_placeholder = emit_prop_string(
            &ctx.emit,
            placeholder,
            env,
            KotlinExpr::LitStr("YYYY-MM-DD".to_string()),
        )?;
        let placeholder_expr = emit_compose_text_transform_for_prop(
            &ctx.emit,
            &typography.text_transform,
            env,
            raw_placeholder,
        )?;
        let min_expr = if min.is_present() {
            Some(emit_prop_string(
                &ctx.emit,
                min,
                env,
                KotlinExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let max_expr = if max.is_present() {
            Some(emit_prop_string(
                &ctx.emit,
                max,
                env,
                KotlinExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let disabled_expr = emit_prop_bool(&ctx.emit, disabled, env, false)?;
        let size = emit_prop_sp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
        let weight = emit_font_weight_stateful(
            &ctx.emit,
            &typography.weight,
            typography.default_weight,
            env,
        )?;
        let family = emit_font_family_stateful(&ctx.emit, &typography.font, env)?;
        let fg = emit_prop_color_with_inherited_kt(
            &ctx.emit,
            &typography.color,
            KotlinExpr::sym("RefinelTokens.defaultForeground"),
            env,
        )?;
        let accent_expr = if accent.is_present() {
            Some(emit_prop_color(
                &ctx.emit,
                accent,
                env,
                KotlinExpr::sym("RefinelTokens.defaultForeground"),
            )?)
        } else {
            None
        };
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
        let open_var = format!("__dpOpen_{}", kotlin_ident(node_id));
        let click_override = ComposeMod::lambda(
            "clickable",
            vec![(
                Some("enabled"),
                ComposeArgValue::Expr(KotlinExpr::not_grouped(disabled_expr.clone())),
            )],
            ComposeLambda::inline_stmts(vec![KotlinStmt::assign(
                KotlinExpr::sym(&open_var),
                KotlinExpr::LitBool(true),
            )]),
        );
        let (modifier, stamp) = c.leaf_modifier(&norm.style, Some(click_override))?;

        let mut deps = vec![
            ComposeDep::DatePicker,
            ComposeDep::Box,
            ComposeDep::BasicText,
            ComposeDep::Clickable,
        ];
        if min_expr.is_some() || max_expr.is_some() {
            deps.push(ComposeDep::DatePickerBounds);
        }
        if accent_expr.is_some() {
            deps.push(ComposeDep::DatePickerAccent);
        }
        let state_sym = KotlinExpr::sym(&state_ident);
        let parse_day_millis = |date_expr: KotlinExpr| {
            KotlinExpr::TrailingLambdaCall {
                callee: Box::new(KotlinExpr::sym("runCatching")),
                args: vec![],
                params: None,
                body: vec![KotlinStmt::Expr(
                    KotlinExpr::call("LocalDate.parse", vec![(None, date_expr)])
                        .method(
                            "atStartOfDay",
                            vec![(None, KotlinExpr::sym("ZoneOffset.UTC"))],
                        )
                        .method("toInstant", vec![])
                        .method("toEpochMilli", vec![]),
                )],
                multiline: false,
            }
            .method("getOrNull", vec![])
        };
        let mut dialog_body = vec![ComposeBodyItem::stmt(KotlinStmt::val(
            "__dpInitMillis",
            KotlinExpr::TrailingLambdaCall {
                callee: Box::new(KotlinExpr::sym("runCatching")),
                args: vec![],
                params: None,
                body: vec![KotlinStmt::Expr(KotlinExpr::if_else(
                    state_sym.clone().method("isNotEmpty", vec![]),
                    KotlinExpr::call("LocalDate.parse", vec![(None, state_sym.clone())])
                        .method(
                            "atStartOfDay",
                            vec![(None, KotlinExpr::sym("ZoneOffset.UTC"))],
                        )
                        .method("toInstant", vec![])
                        .method("toEpochMilli", vec![]),
                    KotlinExpr::Null,
                ))],
                multiline: false,
            }
            .method("getOrNull", vec![]),
        ))];
        if min_expr.is_some() || max_expr.is_some() {
            dialog_body.push(ComposeBodyItem::stmt(KotlinStmt::Val {
                name: "__dpMinMillis".to_string(),
                ty: Some("Long?".to_string()),
                value: match min_expr {
                    Some(e) => parse_day_millis(e),
                    None => KotlinExpr::Null,
                },
                by_delegate: false,
            }));
            dialog_body.push(ComposeBodyItem::stmt(KotlinStmt::Val {
                name: "__dpMaxMillis".to_string(),
                ty: Some("Long?".to_string()),
                value: match max_expr {
                    Some(e) => parse_day_millis(e),
                    None => KotlinExpr::Null,
                },
                by_delegate: false,
            }));
            let year_of = |sym: &'static str| KotlinExpr::MethodTrailingLambda {
                base: Box::new(KotlinExpr::sym(sym)),
                safe: true,
                method: "let".to_string(),
                args: vec![],
                params: None,
                body: vec![KotlinStmt::Expr(
                    KotlinExpr::call("Instant.ofEpochMilli", vec![(None, KotlinExpr::sym("it"))])
                        .method("atZone", vec![(None, KotlinExpr::sym("ZoneOffset.UTC"))])
                        .member("year"),
                )],
                multiline: false,
            };
            let selectable = KotlinExpr::ObjectLiteral {
                supertypes: vec!["SelectableDates"],
                methods: vec![
                    KotlinMethodDecl {
                        is_override: true,
                        name: "isSelectableDate",
                        params: vec![("utcTimeMillis", "Long")],
                        ret_ty: "Boolean",
                        body: vec![
                            KotlinStmt::IfElse {
                                cond: KotlinExpr::ui_binary(
                                    "&&",
                                    KotlinExpr::ui_binary(
                                        "!=",
                                        KotlinExpr::sym("__dpMinMillis"),
                                        KotlinExpr::Null,
                                    ),
                                    KotlinExpr::ui_binary(
                                        "<",
                                        KotlinExpr::sym("utcTimeMillis"),
                                        KotlinExpr::sym("__dpMinMillis"),
                                    ),
                                ),
                                then_body: vec![KotlinStmt::Return {
                                    label: None,
                                    value: Some(KotlinExpr::LitBool(false)),
                                }],
                                else_body: None,
                                inline_single: true,
                                brace_single: false,
                            },
                            KotlinStmt::IfElse {
                                cond: KotlinExpr::ui_binary(
                                    "&&",
                                    KotlinExpr::ui_binary(
                                        "!=",
                                        KotlinExpr::sym("__dpMaxMillis"),
                                        KotlinExpr::Null,
                                    ),
                                    KotlinExpr::ui_binary(
                                        ">",
                                        KotlinExpr::sym("utcTimeMillis"),
                                        KotlinExpr::sym("__dpMaxMillis"),
                                    ),
                                ),
                                then_body: vec![KotlinStmt::Return {
                                    label: None,
                                    value: Some(KotlinExpr::LitBool(false)),
                                }],
                                else_body: None,
                                inline_single: true,
                                brace_single: false,
                            },
                            KotlinStmt::Return {
                                label: None,
                                value: Some(KotlinExpr::LitBool(true)),
                            },
                        ],
                    },
                    KotlinMethodDecl {
                        is_override: true,
                        name: "isSelectableYear",
                        params: vec![("year", "Int")],
                        ret_ty: "Boolean",
                        body: vec![
                            KotlinStmt::val("minY", year_of("__dpMinMillis")),
                            KotlinStmt::val("maxY", year_of("__dpMaxMillis")),
                            KotlinStmt::IfElse {
                                cond: KotlinExpr::ui_binary(
                                    "&&",
                                    KotlinExpr::ui_binary(
                                        "!=",
                                        KotlinExpr::sym("minY"),
                                        KotlinExpr::Null,
                                    ),
                                    KotlinExpr::ui_binary(
                                        "<",
                                        KotlinExpr::sym("year"),
                                        KotlinExpr::sym("minY"),
                                    ),
                                ),
                                then_body: vec![KotlinStmt::Return {
                                    label: None,
                                    value: Some(KotlinExpr::LitBool(false)),
                                }],
                                else_body: None,
                                inline_single: true,
                                brace_single: false,
                            },
                            KotlinStmt::IfElse {
                                cond: KotlinExpr::ui_binary(
                                    "&&",
                                    KotlinExpr::ui_binary(
                                        "!=",
                                        KotlinExpr::sym("maxY"),
                                        KotlinExpr::Null,
                                    ),
                                    KotlinExpr::ui_binary(
                                        ">",
                                        KotlinExpr::sym("year"),
                                        KotlinExpr::sym("maxY"),
                                    ),
                                ),
                                then_body: vec![KotlinStmt::Return {
                                    label: None,
                                    value: Some(KotlinExpr::LitBool(false)),
                                }],
                                else_body: None,
                                inline_single: true,
                                brace_single: false,
                            },
                            KotlinStmt::Return {
                                label: None,
                                value: Some(KotlinExpr::LitBool(true)),
                            },
                        ],
                    },
                ],
            };
            dialog_body.push(ComposeBodyItem::stmt(KotlinStmt::val(
                "__dpState",
                KotlinExpr::call(
                    "rememberDatePickerState",
                    vec![
                        (
                            Some("initialSelectedDateMillis"),
                            KotlinExpr::sym("__dpInitMillis"),
                        ),
                        (Some("selectableDates"), selectable),
                    ],
                ),
            )));
        } else {
            dialog_body.push(ComposeBodyItem::stmt(KotlinStmt::val(
                "__dpState",
                KotlinExpr::call(
                    "rememberDatePickerState",
                    vec![(
                        Some("initialSelectedDateMillis"),
                        KotlinExpr::sym("__dpInitMillis"),
                    )],
                ),
            )));
        }
        let mut confirm_inner = vec![KotlinStmt::assign(
            state_sym.clone(),
            KotlinExpr::call(
                "Instant.ofEpochMilli",
                vec![(None, KotlinExpr::sym("__millis"))],
            )
            .method("atZone", vec![(None, KotlinExpr::sym("ZoneOffset.UTC"))])
            .method("toLocalDate", vec![])
            .method("toString", vec![]),
        )];
        confirm_inner.extend(on_change_stmts);
        let confirm_click = vec![
            KotlinStmt::Expr(KotlinExpr::MethodTrailingLambda {
                base: Box::new(KotlinExpr::sym("__dpState.selectedDateMillis")),
                safe: true,
                method: "let".to_string(),
                args: vec![],
                params: Some("__millis".to_string()),
                body: confirm_inner,
                multiline: false,
            }),
            KotlinStmt::assign(KotlinExpr::sym(&open_var), KotlinExpr::LitBool(false)),
        ];
        let dp_node = if let Some(acc) = accent_expr {
            ComposeNode::call_single(
                "DatePicker",
                vec![
                    (
                        Some("state"),
                        ComposeArgValue::Expr(KotlinExpr::sym("__dpState")),
                    ),
                    (
                        Some("colors"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "DatePickerDefaults.colors",
                            vec![
                                (Some("selectedDayContainerColor"), acc.clone()),
                                (Some("todayDateBorderColor"), acc),
                            ],
                        )),
                    ),
                ],
                Vec::new(),
            )
        } else {
            ComposeNode::call_single(
                "DatePicker",
                vec![(
                    Some("state"),
                    ComposeArgValue::Expr(KotlinExpr::sym("__dpState")),
                )],
                Vec::new(),
            )
        };
        dialog_body.push(ComposeBodyItem::Node(ComposeNode::call_multi(
            "DatePickerDialog",
            vec![
                (
                    Some("onDismissRequest"),
                    ComposeArgValue::Lambda(ComposeLambda::inline_stmts(vec![KotlinStmt::assign(
                        KotlinExpr::sym(&open_var),
                        KotlinExpr::LitBool(false),
                    )])),
                ),
                (
                    Some("confirmButton"),
                    ComposeArgValue::Lambda(ComposeLambda::inline(vec![ComposeBodyItem::Node(
                        ComposeNode::Call {
                            callee: "TextButton".to_string(),
                            args: vec![(
                                Some("onClick"),
                                ComposeArgValue::Lambda(ComposeLambda::inline_stmts(confirm_click)),
                            )],
                            single_line: true,
                            trailing_param: None,
                            body: Some(vec![ComposeBodyItem::Node(ComposeNode::call_single(
                                "BasicText",
                                vec![(
                                    Some("text"),
                                    ComposeArgValue::Expr(KotlinExpr::LitStr("OK".to_string())),
                                )],
                                Vec::new(),
                            ))]),
                            deps: Vec::new(),
                        },
                    )])),
                ),
                (
                    Some("dismissButton"),
                    ComposeArgValue::Lambda(ComposeLambda::inline(vec![ComposeBodyItem::Node(
                        ComposeNode::Call {
                            callee: "TextButton".to_string(),
                            args: vec![(
                                Some("onClick"),
                                ComposeArgValue::Lambda(ComposeLambda::inline_stmts(vec![
                                    KotlinStmt::assign(
                                        KotlinExpr::sym(&open_var),
                                        KotlinExpr::LitBool(false),
                                    ),
                                ])),
                            )],
                            single_line: true,
                            trailing_param: None,
                            body: Some(vec![ComposeBodyItem::Node(ComposeNode::call_single(
                                "BasicText",
                                vec![(
                                    Some("text"),
                                    ComposeArgValue::Expr(KotlinExpr::LitStr("Cancel".to_string())),
                                )],
                                Vec::new(),
                            ))]),
                            deps: Vec::new(),
                        },
                    )])),
                ),
            ],
            Some(vec![ComposeBodyItem::Node(dp_node)]),
            Vec::new(),
        )));
        let mut style_args = vec![
            (Some("fontSize"), size.clone()),
            (Some("fontWeight"), weight),
            (Some("fontFamily"), family),
            (
                Some("color"),
                KotlinExpr::if_else(
                    state_sym.clone().method("isEmpty", vec![]),
                    fg.clone()
                        .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.5))]),
                    fg,
                ),
            ),
        ];
        style_args.extend(emit_compose_extra_text_style_for_typo(
            &ctx.emit, typography, env, &size,
        )?);
        let trigger_box = ComposeNode::call_multi(
            "Box",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(modifier)),
                (
                    Some("contentAlignment"),
                    ComposeArgValue::Expr(KotlinExpr::sym("Alignment.CenterStart")),
                ),
            ],
            Some(vec![ComposeBodyItem::Node(ComposeNode::call_multi(
                "BasicText",
                vec![
                    (
                        Some("text"),
                        ComposeArgValue::Expr(KotlinExpr::if_else(
                            state_sym.clone().method("isEmpty", vec![]),
                            placeholder_expr,
                            state_sym.clone(),
                        )),
                    ),
                    (
                        Some("style"),
                        ComposeArgValue::Expr(KotlinExpr::call("TextStyle", style_args)),
                    ),
                ],
                None,
                Vec::new(),
            ))]),
            Vec::new(),
        );
        let out = ComposeNode::Seq {
            items: vec![
                ComposeBodyItem::stmt(KotlinStmt::var_by(
                    open_var.clone(),
                    KotlinExpr::TrailingLambdaCall {
                        callee: Box::new(KotlinExpr::sym("remember")),
                        args: vec![],
                        params: None,
                        body: vec![KotlinStmt::Expr(KotlinExpr::call(
                            "mutableStateOf",
                            vec![(None, KotlinExpr::LitBool(false))],
                        ))],
                        multiline: false,
                    },
                )),
                ComposeBodyItem::Node(trigger_box),
                ComposeBodyItem::Node(ComposeNode::IfElse {
                    cond: KotlinExpr::ui_binary(
                        "&&",
                        KotlinExpr::sym(&open_var),
                        KotlinExpr::not_grouped(disabled_expr),
                    ),
                    then_body: dialog_body,
                    else_body: None,
                    deps: Vec::new(),
                }),
            ],
            deps,
        };
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "date_picker_bounds_and_disabled",
            rfl: r##"(app DatePickerContractApp
  (state due :string "2026-06-15")
  (state locked :bool false)
  (state changes :int 0)
  (action picked [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (date-picker :id "due_date" :bind due :min "2026-01-01" :max "2026-12-31" :placeholder "Select date" :disabled locked :accent "#2563EB" :on-change (call picked))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("due_date"),
                ContractStep::SelectChoice {
                    node_id: "due_date",
                    value: "2026-07-04",
                },
                ContractStep::ExpectString {
                    state: "due",
                    expected: "2026-07-04",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::SetBool {
                    state: "locked",
                    value: true,
                },
                ContractStep::SelectChoice {
                    node_id: "due_date",
                    value: "2026-08-01",
                },
                ContractStep::ExpectString {
                    state: "due",
                    expected: "2026-07-04",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
            ],
            swift_must_contain: &["RefinelDatePickerView(", ".disabled(locked)"],
            compose_must_contain: &["DatePickerDialog(", "enabled = !(locked)"],
        }]
    }
}

impl NativeComponent for DatePickerComponent {
    type Ir<'a> = DatePickerIr<'a>;
    type Receipt = DatePickerReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::DatePicker];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, date_picker_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, date_picker_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
