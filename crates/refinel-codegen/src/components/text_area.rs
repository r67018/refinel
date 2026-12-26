use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeNode,
    KotlinArg, KotlinExpr, KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftSurfaceConfig, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct TextAreaComponent;

#[derive(Debug, Clone, Copy)]
pub struct TextAreaReceipt {
    pub placeholder: crate::PropReceipt,
    pub bind: crate::PropReceipt,
    pub rows: crate::PropReceipt,
    pub keyboard_type: crate::PropReceipt,
    pub max_length: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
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

fn text_area_swiftui_receipt(ir: &TextAreaIr<'_>) -> TextAreaReceipt {
    TextAreaReceipt {
        placeholder: crate::emit::swiftui::emit_prop_receipt(&ir.placeholder),
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        rows: crate::emit::swiftui::emit_prop_receipt(&ir.rows),
        keyboard_type: crate::emit::swiftui::emit_prop_receipt(&ir.keyboard_type),
        max_length: crate::emit::swiftui::emit_prop_receipt(&ir.max_length),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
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

fn text_area_compose_receipt(ir: &TextAreaIr<'_>) -> TextAreaReceipt {
    TextAreaReceipt {
        placeholder: crate::emit::compose::emit_prop_receipt(&ir.placeholder),
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        rows: crate::emit::compose::emit_prop_receipt(&ir.rows),
        keyboard_type: crate::emit::compose::emit_prop_receipt(&ir.keyboard_type),
        max_length: crate::emit::compose::emit_prop_receipt(&ir.max_length),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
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

impl TextAreaComponent {
    fn lower_swiftui_inner<'a>(
        ir: &TextAreaIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let TextAreaIr {
            placeholder,
            bind,
            rows,
            keyboard_type,
            max_length,
            on_change,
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
        let (_raw, state_ref, binding_expr) = emit_swift_state_bind_prop(ctx, bind, "text-area")?;
        let rows_expr = emit_prop_int(ctx, rows, env, SwiftExpr::LitInt(4))?;
        let min_h = match rows_expr {
            SwiftExpr::LitInt(i) => SwiftExpr::LitInt(i.max(1) * 22 + 16),
            other => SwiftExpr::ui_binary(
                "+",
                SwiftExpr::ui_binary(
                    "*",
                    SwiftExpr::call(
                        "Swift.max",
                        vec![(None, SwiftExpr::LitInt(1)), (None, other)],
                    ),
                    SwiftExpr::LitInt(22),
                ),
                SwiftExpr::LitInt(16),
            ),
        };
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 15, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::DotCase("primary"),
            env,
        )?;
        let mut editor_mods = vec![
            SwiftMod::call(
                "scrollContentBackground",
                vec![(None, SwiftExpr::DotCase("hidden"))],
            ),
            SwiftMod::call("font", vec![(None, font_expr.clone())]),
            SwiftMod::call("foregroundStyle", vec![(None, fg.clone())]),
        ];
        editor_mods.extend(build_swift_typography_from_spec(
            ctx, typography, env, &size,
        )?);
        let text_align_opt = if align.is_present() {
            Some(emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| match kw {
                    "leading" | "left" => SwiftExpr::DotCase("leading"),
                    "trailing" | "right" => SwiftExpr::DotCase("trailing"),
                    _ => SwiftExpr::DotCase("center"),
                },
                SwiftExpr::DotCase("leading"),
            )?)
        } else {
            None
        };
        if let Some(ta) = &text_align_opt {
            editor_mods.push(SwiftMod::call(
                "multilineTextAlignment",
                vec![(None, ta.clone())],
            ));
        }
        if let Some(m) = build_swift_keyboard_type_modifier_for_prop(ctx, keyboard_type, env)? {
            editor_mods.push(m);
        }
        editor_mods.push(SwiftMod::call("frame", vec![(Some("minHeight"), min_h)]));
        let editor = SwiftView::call("TextEditor", vec![(Some("text"), binding_expr)])
            .with_modifiers(editor_mods);
        let mut placeholder_mods = vec![
            SwiftMod::call("font", vec![(None, font_expr)]),
            SwiftMod::call(
                "foregroundStyle",
                vec![(
                    None,
                    fg.method("opacity", vec![(None, SwiftExpr::LitFloat(0.45))]),
                )],
            ),
        ];
        if let Some(ta) = text_align_opt {
            placeholder_mods.push(SwiftMod::call("multilineTextAlignment", vec![(None, ta)]));
        }
        placeholder_mods.extend([
            SwiftMod::call(
                "padding",
                vec![
                    (None, SwiftExpr::DotCase("top")),
                    (None, SwiftExpr::LitInt(8)),
                ],
            ),
            SwiftMod::call(
                "padding",
                vec![
                    (None, SwiftExpr::DotCase("leading")),
                    (None, SwiftExpr::LitInt(5)),
                ],
            ),
            SwiftMod::call("allowsHitTesting", vec![(None, SwiftExpr::LitBool(false))]),
        ]);
        let placeholder_view = SwiftView::call("Text", vec![(None, placeholder_expr)])
            .with_modifiers(placeholder_mods);
        let z_align = if align.is_present() {
            emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| match kw {
                    "center" => SwiftExpr::DotCase("top"),
                    "trailing" | "right" => SwiftExpr::DotCase("topTrailing"),
                    _ => SwiftExpr::DotCase("topLeading"),
                },
                SwiftExpr::DotCase("topLeading"),
            )?
        } else {
            SwiftExpr::DotCase("topLeading")
        };
        let mut view = SwiftView::block_call(
            "ZStack",
            vec![(Some("alignment"), z_align)],
            vec![
                SwiftBodyItem::View(editor),
                SwiftBodyItem::View(SwiftView::IfElse {
                    cond: state_ref.clone().member("isEmpty"),
                    then_body: vec![SwiftBodyItem::View(placeholder_view)],
                    else_body: None,
                }),
            ],
        );
        if let Some(m) = c.disabled_mod(disabled)? {
            view = view.with_modifiers([m]);
        }
        let mut post_surface_mods = Vec::new();
        if let Some(m) = build_swift_on_change_modifier_for_prop(
            ctx, on_change, max_length, node_id, &state_ref, actions, env,
        )? {
            post_surface_mods.push(m);
        }
        Ok(SwiftComponentOut::Leaf {
            view,
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            post_surface_mods,
        })
    }

    fn lower_compose_inner<'a>(
        ir: &TextAreaIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let TextAreaIr {
            placeholder,
            bind,
            rows,
            keyboard_type,
            max_length,
            on_change,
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
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "text-area")?;
        let state_sym = KotlinExpr::sym(&state_ident);
        let rows_expr = emit_prop_int(&ctx.emit, rows, env, KotlinExpr::LitInt(4))?;
        let min_lines_expr = match rows_expr {
            KotlinExpr::LitInt(i) => KotlinExpr::LitInt(i.max(1)),
            other => other
                .grouped()
                .method("toInt", vec![])
                .method("coerceAtLeast", vec![(None, KotlinExpr::LitInt(1))]),
        };
        let size = emit_prop_sp_with_inherited_kt(&ctx.emit, &typography.size, 15, env)?;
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
        let kb_expr = if keyboard_type.is_present() {
            Some(emit_prop_keyword_expr(
                &ctx.emit,
                keyboard_type,
                env,
                |kw| {
                    KotlinExpr::sym(compose_keyboard_type(Some(kw)).unwrap_or("KeyboardType.Text"))
                },
                KotlinExpr::sym("KeyboardType.Text"),
            )?)
        } else {
            None
        };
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
            ComposeDep::Box,
            ComposeDep::BasicText,
        ];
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
            ComposeArgValue::Expr(KotlinExpr::LitBool(false)),
        ));
        args.push((Some("minLines"), ComposeArgValue::Expr(min_lines_expr)));
        if let Some(kt) = kb_expr {
            deps.push(ComposeDep::KeyboardType);
            args.push((
                Some("keyboardOptions"),
                ComposeArgValue::Expr(KotlinExpr::call(
                    "KeyboardOptions",
                    vec![(Some("keyboardType"), kt)],
                )),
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
                    args: vec![],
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
            name: "multiline_max_length_and_disabled",
            rfl: r##"(app TextAreaContractApp
  (state bio :string "")
  (state changes :int 0)
  (state locked :bool false)
  (action edited [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (text-area :id "bio_input" :bind bio :placeholder "Bio" :rows 4 :max-length 5 :disabled locked :on-change (call edited))))))"##,
            steps: &[
                ContractStep::InputText {
                    node_id: "bio_input",
                    value: "1234567",
                },
                ContractStep::ExpectString {
                    state: "bio",
                    expected: "12345",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::SetBool {
                    state: "locked",
                    value: true,
                },
                ContractStep::InputText {
                    node_id: "bio_input",
                    value: "x",
                },
                ContractStep::ExpectString {
                    state: "bio",
                    expected: "12345",
                },
            ],
            swift_must_contain: &["TextEditor(", ".prefix(", ".disabled(locked)"],
            compose_must_contain: &[
                "BasicTextField(",
                "refinelTruncateScalars(",
                "enabled = !(locked)",
            ],
        }]
    }
}

impl NativeComponent for TextAreaComponent {
    type Ir<'a> = TextAreaIr<'a>;
    type Receipt = TextAreaReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::TextArea];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, text_area_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, text_area_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
