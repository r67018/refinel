use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeNode,
    KotlinArg, KotlinExpr, KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftComponentOut, SwiftExpr, SwiftMod, SwiftSurfaceConfig, SwiftView};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct PasswordFieldComponent;

#[derive(Debug, Clone, Copy)]
pub struct PasswordFieldReceipt {
    pub placeholder: crate::PropReceipt,
    pub bind: crate::PropReceipt,
    pub on_submit: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
    pub ime_action: crate::PropReceipt,
    pub max_length: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub font: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub italic: crate::PropReceipt,
    pub tabular_nums: crate::PropReceipt,
    pub line_height: crate::PropReceipt,
    pub letter_spacing: crate::PropReceipt,
    pub text_transform: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub align: crate::PropReceipt,
}

fn password_field_swiftui_receipt(ir: &PasswordFieldIr<'_>) -> PasswordFieldReceipt {
    PasswordFieldReceipt {
        placeholder: crate::emit::swiftui::emit_prop_receipt(&ir.placeholder),
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        on_submit: crate::emit::swiftui::emit_prop_receipt(&ir.on_submit),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
        ime_action: crate::emit::swiftui::emit_prop_receipt(&ir.ime_action),
        max_length: crate::emit::swiftui::emit_prop_receipt(&ir.max_length),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        italic: crate::emit::swiftui::emit_prop_receipt(&ir.typography.italic),
        tabular_nums: crate::emit::swiftui::emit_prop_receipt(&ir.typography.tabular_nums),
        line_height: crate::emit::swiftui::emit_prop_receipt(&ir.typography.line_height),
        letter_spacing: crate::emit::swiftui::emit_prop_receipt(&ir.typography.letter_spacing),
        text_transform: crate::emit::swiftui::emit_prop_receipt(&ir.typography.text_transform),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
        align: crate::emit::swiftui::emit_prop_receipt(&ir.align),
    }
}

fn password_field_compose_receipt(ir: &PasswordFieldIr<'_>) -> PasswordFieldReceipt {
    PasswordFieldReceipt {
        placeholder: crate::emit::compose::emit_prop_receipt(&ir.placeholder),
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        on_submit: crate::emit::compose::emit_prop_receipt(&ir.on_submit),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
        ime_action: crate::emit::compose::emit_prop_receipt(&ir.ime_action),
        max_length: crate::emit::compose::emit_prop_receipt(&ir.max_length),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        italic: crate::emit::compose::emit_prop_receipt(&ir.typography.italic),
        tabular_nums: crate::emit::compose::emit_prop_receipt(&ir.typography.tabular_nums),
        line_height: crate::emit::compose::emit_prop_receipt(&ir.typography.line_height),
        letter_spacing: crate::emit::compose::emit_prop_receipt(&ir.typography.letter_spacing),
        text_transform: crate::emit::compose::emit_prop_receipt(&ir.typography.text_transform),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
        align: crate::emit::compose::emit_prop_receipt(&ir.align),
    }
}

impl PasswordFieldComponent {
    fn lower_swiftui_inner<'a>(
        ir: &PasswordFieldIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let PasswordFieldIr {
            placeholder,
            bind,
            on_submit,
            on_change,
            ime_action,
            max_length,
            disabled,
            align,
            typography,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let raw_placeholder =
            emit_prop_string(ctx, placeholder, env, SwiftExpr::LitStr(String::new()))?;
        let placeholder_expr = apply_swift_text_transform_for_prop(
            ctx,
            &typography.text_transform,
            env,
            raw_placeholder,
        )?;
        let (_raw, state_ref, binding_expr) =
            emit_swift_state_bind_prop(ctx, bind, "password-field")?;
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::DotCase("primary"),
            env,
        )?;
        let mut pre_mods = vec![
            SwiftMod::call("textFieldStyle", vec![(None, SwiftExpr::DotCase("plain"))]),
            SwiftMod::call("font", vec![(None, font_expr)]),
            SwiftMod::call("foregroundStyle", vec![(None, fg)]),
        ];
        pre_mods.extend(build_swift_typography_from_spec(
            ctx, typography, env, &size,
        )?);
        if align.is_present() {
            let text_align = emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| match kw {
                    "leading" | "left" => SwiftExpr::DotCase("leading"),
                    "trailing" | "right" => SwiftExpr::DotCase("trailing"),
                    _ => SwiftExpr::DotCase("center"),
                },
                SwiftExpr::DotCase("center"),
            )?;
            pre_mods.push(SwiftMod::call(
                "multilineTextAlignment",
                vec![(None, text_align)],
            ));
        }
        if let Some(m) = build_swift_ime_action_modifier_for_prop(ctx, ime_action, env)? {
            pre_mods.push(m);
        }
        if let Some(m) = c.disabled_mod(disabled)? {
            pre_mods.push(m);
        }
        let mut post_surface_mods = Vec::new();
        if let Some(m) = build_swift_submit_modifier(ctx, on_submit, node_id, actions, env)? {
            post_surface_mods.push(m);
        }
        if let Some(m) = build_swift_on_change_modifier_for_prop(
            ctx, on_change, max_length, node_id, &state_ref, actions, env,
        )? {
            post_surface_mods.push(m);
        }
        let view = SwiftView::call(
            "SecureField",
            vec![(None, placeholder_expr), (Some("text"), binding_expr)],
        )
        .with_modifiers(pre_mods);
        Ok(SwiftComponentOut::Leaf {
            view,
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            post_surface_mods,
        })
    }

    fn lower_compose_inner<'a>(
        ir: &PasswordFieldIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let PasswordFieldIr {
            placeholder,
            bind,
            on_submit,
            on_change,
            ime_action,
            max_length,
            disabled,
            align,
            typography,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let node_id = c.node_id;
        let raw_placeholder = emit_prop_string(
            &ctx.emit,
            placeholder,
            env,
            KotlinExpr::LitStr(String::new()),
        )?;
        let placeholder_expr = emit_compose_text_transform_for_prop(
            &ctx.emit,
            &typography.text_transform,
            env,
            raw_placeholder,
        )?;
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "password-field")?;
        let state_sym = KotlinExpr::sym(&state_ident);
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
        let extra_style_fields =
            emit_compose_extra_text_style_for_typo(&ctx.emit, typography, env, &size)?;
        let disabled_expr = if disabled.is_present() {
            Some(emit_prop_bool(&ctx.emit, disabled, env, false)?)
        } else {
            None
        };
        let (modifier, stamp) = c.leaf_modifier(&norm.style, None)?;
        let mut submit_stmts = build_compose_action_stmts_for_prop(ctx, on_submit, env)?;
        let submit_targets = ctx
            .emit
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "submit", node_id)
            })
            .unwrap_or_default();
        for target in submit_targets {
            submit_stmts.push(compose_animation_trigger_tick_stmt(&target));
        }
        let ime_expr = if ime_action.is_present() {
            Some(emit_prop_keyword_expr(
                &ctx.emit,
                ime_action,
                env,
                |kw| KotlinExpr::sym(compose_ime_action(Some(kw)).0),
                KotlinExpr::sym("ImeAction.Done"),
            )?)
        } else {
            None
        };
        let (_, ime_action_param) = compose_ime_action(ime_action.static_keyword());
        let max_len = emit_prop_max_length_kt(&ctx.emit, max_length, env)?;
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
        let mut deps = vec![
            ComposeDep::TextField,
            ComposeDep::PasswordField,
            ComposeDep::Box,
            ComposeDep::BasicText,
        ];
        if on_submit.is_present() {
            deps.push(ComposeDep::TextFieldSubmit);
        }
        if ime_expr.is_some() {
            deps.push(ComposeDep::ImeAction);
        }
        let on_value_change = if let Some(ml) = max_len {
            let mut then_body = vec![KotlinStmt::assign(
                state_sym.clone(),
                KotlinExpr::sym("__trunc"),
            )];
            then_body.extend(on_change_stmts);
            ComposeLambda::inline_with_params(
                "__next",
                vec![
                    KotlinStmt::val(
                        "__trunc",
                        KotlinExpr::call(
                            "refinelTruncateScalars",
                            vec![(None, KotlinExpr::sym("__next")), (None, ml)],
                        ),
                    ),
                    KotlinStmt::IfElse {
                        cond: KotlinExpr::ui_binary(
                            "!=",
                            KotlinExpr::sym("__trunc"),
                            state_sym.clone(),
                        ),
                        then_body,
                        else_body: None,
                        inline_single: true,
                        brace_single: true,
                    },
                ],
            )
        } else {
            let mut stmts = vec![KotlinStmt::assign(state_sym.clone(), KotlinExpr::sym("it"))];
            stmts.extend(on_change_stmts);
            ComposeLambda::inline_stmts(stmts)
        };
        let mut args = vec![
            (Some("value"), ComposeArgValue::Expr(state_sym.clone())),
            (
                Some("onValueChange"),
                ComposeArgValue::Lambda(on_value_change),
            ),
        ];
        if let Some(dis) = disabled_expr {
            args.push((
                Some("enabled"),
                ComposeArgValue::Expr(KotlinExpr::not_grouped(dis)),
            ));
        }
        args.push((
            Some("singleLine"),
            ComposeArgValue::Expr(KotlinExpr::LitBool(true)),
        ));
        args.push((
            Some("visualTransformation"),
            ComposeArgValue::Expr(KotlinExpr::call("PasswordVisualTransformation", vec![])),
        ));
        if !submit_stmts.is_empty() || ime_expr.is_some() {
            deps.push(ComposeDep::ImeAction);
            args.push((
                Some("keyboardOptions"),
                ComposeArgValue::Expr(KotlinExpr::call(
                    "KeyboardOptions",
                    vec![(
                        Some("imeAction"),
                        ime_expr.unwrap_or_else(|| KotlinExpr::sym("ImeAction.Done")),
                    )],
                )),
            ));
        }
        if !submit_stmts.is_empty() {
            deps.push(ComposeDep::TextFieldSubmit);
            let ka_args = if ime_action.has_state_override() {
                ["onDone", "onGo", "onNext", "onSearch", "onSend"]
                    .into_iter()
                    .map(|p| {
                        (
                            Some(p),
                            KotlinExpr::Lambda {
                                params: None,
                                body: submit_stmts.clone(),
                                multiline: false,
                            },
                        )
                    })
                    .collect()
            } else {
                vec![(
                    Some(ime_action_param),
                    KotlinExpr::Lambda {
                        params: None,
                        body: submit_stmts,
                        multiline: false,
                    },
                )]
            };
            args.push((
                Some("keyboardActions"),
                ComposeArgValue::Expr(KotlinExpr::call("KeyboardActions", ka_args)),
            ));
        }
        let mut style_fields: Vec<KotlinArg> = vec![
            (Some("fontSize"), size.clone()),
            (Some("fontWeight"), weight.clone()),
            (Some("fontFamily"), family.clone()),
            (Some("color"), fg.clone()),
        ];
        style_fields.extend(extra_style_fields);
        if align.is_present() {
            deps.push(ComposeDep::TextAlign);
            let text_align = emit_prop_keyword_expr(
                &ctx.emit,
                align,
                env,
                kotlin_text_align_expr,
                KotlinExpr::sym("TextAlign.Center"),
            )?;
            style_fields.push((Some("textAlign"), text_align));
        }
        args.push((
            Some("textStyle"),
            ComposeArgValue::Expr(KotlinExpr::call("TextStyle", style_fields)),
        ));
        args.push((Some("modifier"), ComposeArgValue::Mod(modifier)));
        let placeholder_node = ComposeNode::call_single(
            "BasicText",
            vec![
                (Some("text"), ComposeArgValue::Expr(placeholder_expr)),
                (
                    Some("style"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "TextStyle",
                        vec![
                            (Some("fontSize"), size),
                            (Some("fontWeight"), weight),
                            (Some("fontFamily"), family),
                            (
                                Some("color"),
                                fg.method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.5))]),
                            ),
                        ],
                    )),
                ),
            ],
            Vec::new(),
        );
        args.push((
            Some("decorationBox"),
            ComposeArgValue::Lambda(ComposeLambda {
                params: Some("inner".to_string()),
                body: vec![ComposeBodyItem::Node(ComposeNode::Call {
                    callee: "Box".to_string(),
                    args: vec![(
                        Some("contentAlignment"),
                        ComposeArgValue::Expr(KotlinExpr::sym("Alignment.CenterStart")),
                    )],
                    single_line: true,
                    trailing_param: None,
                    body: Some(vec![
                        ComposeBodyItem::Node(ComposeNode::IfElse {
                            cond: state_sym.method("isEmpty", vec![]),
                            then_body: vec![ComposeBodyItem::Node(placeholder_node)],
                            else_body: None,
                            deps: Vec::new(),
                        }),
                        ComposeBodyItem::stmt(KotlinStmt::Expr(KotlinExpr::call("inner", vec![]))),
                    ]),
                    deps: Vec::new(),
                })],
                multiline: false,
            }),
        ));
        let out = ComposeNode::call_multi("BasicTextField", args, None, deps);
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "masked_password_max_length_and_submit",
            rfl: r##"(app PasswordFieldContractApp
  (state secret :string "")
  (state changes :int 0)
  (state done :bool false)
  (state locked :bool false)
  (action on-edit [] (set! changes (+ changes 1)))
  (action commit [] (set! done true))
  (screen Home
    (view
      (vstack :id "root"
        (password-field :id "pw" :bind secret :placeholder "PIN" :max-length 4 :disabled locked :on-change (call on-edit) :on-submit (call commit))))))"##,
            steps: &[
                ContractStep::InputText {
                    node_id: "pw",
                    value: "987654",
                },
                ContractStep::ExpectString {
                    state: "secret",
                    expected: "9876",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::Submit("pw"),
                ContractStep::ExpectBool {
                    state: "done",
                    expected: true,
                },
                ContractStep::SetBool {
                    state: "locked",
                    value: true,
                },
                ContractStep::InputText {
                    node_id: "pw",
                    value: "0000",
                },
                ContractStep::ExpectString {
                    state: "secret",
                    expected: "9876",
                },
            ],
            swift_must_contain: &["SecureField(", ".prefix(", ".disabled(locked)"],
            compose_must_contain: &[
                "PasswordVisualTransformation",
                "refinelTruncateScalars(",
                "enabled = !(locked)",
            ],
        }]
    }
}

impl NativeComponent for PasswordFieldComponent {
    type Ir<'a> = PasswordFieldIr<'a>;
    type Receipt = PasswordFieldReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::PasswordField];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, password_field_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, password_field_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
