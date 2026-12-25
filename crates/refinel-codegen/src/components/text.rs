use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeNode, KotlinArg,
    KotlinExpr, KotlinStmt, KotlinWhenCond,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftStmt, SwiftSurfaceConfig, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use crate::swiftui::screen::EmitCtx as SwiftEmitCtx;
use refinel_core::ast::{ValueType, ViewKind};
use refinel_core::view_ir::*;
use refinel_core::{CompileError, infer_expr_type};
use std::collections::HashMap;

pub struct TextComponent;

impl NativeComponent for TextComponent {
    type Ir<'a> = TextIr<'a>;

    const KINDS: &'static [ViewKind] = &[ViewKind::Text];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let TextIr {
            value,
            icon,
            typography,
            align,
            max_lines,
            wrap,
            spans,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let has_spans = !spans.is_empty();
        if !value.is_present() && !has_spans {
            return Err(CompileError::Internal(
                "text node missing :value or span children".to_string(),
            ));
        }
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::DotCase("primary"),
            env,
        )?;

        let base_view = if has_spans {
            let attr_expr = SpanComponent::emit_swift_rich_text(
                ctx, value, typography, spans, env, &size, &fg,
            )?;
            if let Some(icon_view) =
                emit_swift_icon_prop_view(ctx, icon, size.clone(), fg.clone(), false, env)?
            {
                SwiftView::block_call(
                    "HStack",
                    vec![(Some("spacing"), SwiftExpr::LitInt(6))],
                    vec![
                        SwiftBodyItem::View(icon_view),
                        SwiftBodyItem::View(SwiftView::call("Text", vec![(None, attr_expr)])),
                    ],
                )
            } else {
                SwiftView::call("Text", vec![(None, attr_expr)])
            }
        } else {
            let raw_text_expr =
                emit_prop_string(ctx, value, env, SwiftExpr::LitStr(String::new()))?;
            let text_expr = apply_swift_text_transform_for_prop(
                ctx,
                &typography.text_transform,
                env,
                raw_text_expr,
            )?;
            if let Some(icon_view) =
                emit_swift_icon_prop_view(ctx, icon, size.clone(), fg.clone(), false, env)?
            {
                if value.static_literal_str().is_some_and(str::is_empty) {
                    icon_view
                } else if value.static_literal_str().is_some() {
                    SwiftView::block_call(
                        "HStack",
                        vec![(Some("spacing"), SwiftExpr::LitInt(6))],
                        vec![
                            SwiftBodyItem::View(icon_view),
                            SwiftBodyItem::View(SwiftView::call("Text", vec![(None, text_expr)])),
                        ],
                    )
                } else {
                    SwiftView::block_call(
                        "HStack",
                        vec![(Some("spacing"), SwiftExpr::LitInt(6))],
                        vec![
                            SwiftBodyItem::stmt(SwiftStmt::Let {
                                name: "__refinelText".to_string(),
                                ty: None,
                                value: text_expr,
                            }),
                            SwiftBodyItem::View(icon_view),
                            SwiftBodyItem::View(SwiftView::IfElse {
                                cond: SwiftExpr::unary(
                                    "!",
                                    SwiftExpr::sym("__refinelText.isEmpty"),
                                ),
                                then_body: vec![SwiftBodyItem::View(SwiftView::call(
                                    "Text",
                                    vec![(None, SwiftExpr::sym("__refinelText"))],
                                ))],
                                else_body: None,
                            }),
                        ],
                    )
                }
            } else {
                SwiftView::call("Text", vec![(None, text_expr)])
            }
        };

        let mut pre_mods = vec![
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
        if max_lines.is_present() {
            let max_lines_expr = emit_prop_int(ctx, max_lines, env, SwiftExpr::LitInt(1))?;
            pre_mods.push(SwiftMod::call(
                "lineLimit",
                vec![(
                    None,
                    SwiftExpr::call(
                        "Swift.max",
                        vec![
                            (None, SwiftExpr::LitInt(1)),
                            (None, SwiftExpr::call("Int", vec![(None, max_lines_expr)])),
                        ],
                    ),
                )],
            ));
            pre_mods.push(SwiftMod::call(
                "truncationMode",
                vec![(None, SwiftExpr::DotCase("tail"))],
            ));
        } else if wrap.is_present() {
            if let Some(kw) = wrap.static_keyword() {
                match kw {
                    "nowrap" => {
                        pre_mods.push(SwiftMod::call(
                            "lineLimit",
                            vec![(None, SwiftExpr::LitInt(1))],
                        ));
                        pre_mods.push(SwiftMod::call(
                            "fixedSize",
                            vec![
                                (Some("horizontal"), SwiftExpr::LitBool(true)),
                                (Some("vertical"), SwiftExpr::LitBool(false)),
                            ],
                        ));
                    }
                    "ellipsis" => {
                        pre_mods.push(SwiftMod::call(
                            "lineLimit",
                            vec![(None, SwiftExpr::LitInt(1))],
                        ));
                        pre_mods.push(SwiftMod::call(
                            "truncationMode",
                            vec![(None, SwiftExpr::DotCase("tail"))],
                        ));
                    }
                    _ => {}
                }
            } else if wrap.static_bool() == Some(false) {
                pre_mods.push(SwiftMod::call(
                    "lineLimit",
                    vec![(None, SwiftExpr::LitInt(1))],
                ));
                pre_mods.push(SwiftMod::call(
                    "fixedSize",
                    vec![
                        (Some("horizontal"), SwiftExpr::LitBool(true)),
                        (Some("vertical"), SwiftExpr::LitBool(false)),
                    ],
                ));
            } else if wrap.static_bool() == Some(true) {
                // Default wrapping behavior.
            } else {
                let map_wrap_mode =
                    |v: &refinel_core::ast::PropValue| -> Result<SwiftExpr, CompileError> {
                        Ok(match v {
                            refinel_core::ast::PropValue::Literal(
                                refinel_core::ast::LiteralValue::Keyword(kw),
                            ) => SwiftExpr::LitStr(kw.trim().trim_start_matches(':').to_string()),
                            refinel_core::ast::PropValue::Literal(
                                refinel_core::ast::LiteralValue::Str(s),
                            ) => SwiftExpr::LitStr(s.trim().trim_start_matches(':').to_string()),
                            refinel_core::ast::PropValue::Literal(
                                refinel_core::ast::LiteralValue::Bool(false),
                            ) => SwiftExpr::LitStr("nowrap".to_string()),
                            _ => SwiftExpr::LitStr("wrap".to_string()),
                        })
                    };
                let wrap_mode = emit_stateful_expr_for_prop(
                    ctx,
                    wrap,
                    env,
                    SwiftExpr::LitStr("wrap".to_string()),
                    map_wrap_mode,
                )?;
                let is_wrap = SwiftExpr::binary(
                    "==",
                    wrap_mode.clone(),
                    SwiftExpr::LitStr("wrap".to_string()),
                );
                let is_nowrap =
                    SwiftExpr::binary("==", wrap_mode, SwiftExpr::LitStr("nowrap".to_string()));
                pre_mods.push(SwiftMod::call(
                    "lineLimit",
                    vec![(
                        None,
                        SwiftExpr::ternary(is_wrap, SwiftExpr::Nil, SwiftExpr::LitInt(1)),
                    )],
                ));
                pre_mods.push(SwiftMod::call(
                    "fixedSize",
                    vec![
                        (Some("horizontal"), is_nowrap),
                        (Some("vertical"), SwiftExpr::LitBool(false)),
                    ],
                ));
                pre_mods.push(SwiftMod::call(
                    "truncationMode",
                    vec![(None, SwiftExpr::DotCase("tail"))],
                ));
            }
        }
        Ok(SwiftComponentOut::Leaf {
            view: base_view.with_modifiers(pre_mods),
            surface: SwiftSurfaceConfig::canonical(&norm.style, true),
            post_surface_mods: Vec::new(),
        })
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;

        let TextIr {
            value,
            icon,
            typography,
            align,
            max_lines,
            wrap,
            spans,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let has_spans = !spans.is_empty();
        if !value.is_present() && !has_spans {
            return Err(CompileError::Internal(
                "text node missing :value or span children".to_string(),
            ));
        }
        let size = emit_prop_sp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
        let weight = emit_font_weight_stateful(
            &ctx.emit,
            &typography.weight,
            typography.default_weight,
            env,
        )?;
        let family = emit_font_family_stateful(&ctx.emit, &typography.font, env)?;
        let fg_raw = emit_prop_color_with_inherited_kt(
            &ctx.emit,
            &typography.color,
            KotlinExpr::sym("RefinelTokens.defaultForeground"),
            env,
        )?;
        let fg =
            c.wrap_animated_prop_for_style("animateColorAsState", fg_raw, &norm.style, "color");
        let (modifier, stamp) = c.leaf_modifier(&norm.style, None)?;
        let extra_style_fields =
            emit_compose_extra_text_style_for_typo(&ctx.emit, typography, env, &size)?;
        let mut style_fields: Vec<KotlinArg> = vec![
            (Some("fontSize"), size.clone()),
            (Some("fontWeight"), weight),
            (Some("fontFamily"), family),
            (Some("color"), fg.clone()),
        ];
        style_fields.extend(extra_style_fields);
        let mut deps = vec![ComposeDep::BasicText];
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
        let style_expr = KotlinExpr::call("TextStyle", style_fields);
        let wrap_args =
            emit_compose_text_wrap_or_max_lines_for_prop(&ctx.emit, max_lines, wrap, env)?;
        let make_text =
            |text_expr: KotlinExpr, mod_arg: Option<crate::compose::ast::ComposeModChain>| {
                let mut args = vec![
                    (Some("text"), ComposeArgValue::Expr(text_expr)),
                    (Some("style"), ComposeArgValue::Expr(style_expr.clone())),
                ];
                args.extend(wrap_args.iter().cloned());
                if let Some(m) = mod_arg {
                    args.push((Some("modifier"), ComposeArgValue::Mod(m)));
                }
                ComposeNode::call_multi("BasicText", args, None, Vec::new())
            };

        let out = if has_spans {
            let annotated_expr = SpanComponent::emit_compose_rich_text(
                &ctx.emit, value, typography, spans, env, &size, &fg,
            )?;
            deps.push(ComposeDep::RichText);
            if icon.is_present() {
                let icon_dp = emit_prop_dp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
                deps.push(ComposeDep::Row);
                deps.push(ComposeDep::Box);
                let mut row_body = Vec::new();
                if let Some(ii) =
                    emit_compose_icon_prop_item(&ctx.emit, icon, icon_dp, fg, false, env)?
                {
                    row_body.push(ii);
                }
                row_body.push(ComposeBodyItem::Node(make_text(annotated_expr, None)));
                ComposeNode::call_multi(
                    "Row",
                    vec![
                        (Some("modifier"), ComposeArgValue::Mod(modifier)),
                        (
                            Some("horizontalArrangement"),
                            ComposeArgValue::Expr(KotlinExpr::call(
                                "Arrangement.spacedBy",
                                vec![(None, KotlinExpr::DpInt(6))],
                            )),
                        ),
                        (
                            Some("verticalAlignment"),
                            ComposeArgValue::Expr(KotlinExpr::sym("Alignment.CenterVertically")),
                        ),
                    ],
                    Some(row_body),
                    deps,
                )
            } else {
                make_text(annotated_expr, Some(modifier)).with_extra_deps(deps)
            }
        } else {
            let raw_text_expr =
                emit_prop_string(&ctx.emit, value, env, KotlinExpr::LitStr(String::new()))?;
            let text_expr = emit_compose_text_transform_for_prop(
                &ctx.emit,
                &typography.text_transform,
                env,
                raw_text_expr,
            )?;
            if icon.is_present() {
                let icon_dp = emit_prop_dp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
                deps.push(ComposeDep::Row);
                deps.push(ComposeDep::Box);
                let icon_item =
                    emit_compose_icon_prop_item(&ctx.emit, icon, icon_dp, fg, false, env)?;
                if value.static_literal_str().is_some_and(str::is_empty) {
                    ComposeNode::call_multi(
                        "Box",
                        vec![
                            (Some("modifier"), ComposeArgValue::Mod(modifier)),
                            (
                                Some("contentAlignment"),
                                ComposeArgValue::Expr(KotlinExpr::sym("Alignment.Center")),
                            ),
                        ],
                        Some(icon_item.into_iter().collect()),
                        deps,
                    )
                } else {
                    let is_static_lit = value.static_literal_str().is_some();
                    let mut row_body: Vec<ComposeBodyItem> = icon_item.into_iter().collect();
                    if is_static_lit {
                        row_body.push(ComposeBodyItem::Node(make_text(text_expr, None)));
                    } else {
                        row_body.push(ComposeBodyItem::stmt(KotlinStmt::val(
                            "refinelText",
                            text_expr,
                        )));
                        row_body.push(ComposeBodyItem::Node(ComposeNode::IfElse {
                            cond: KotlinExpr::sym("refinelText").method("isNotEmpty", vec![]),
                            then_body: vec![ComposeBodyItem::Node(make_text(
                                KotlinExpr::sym("refinelText"),
                                None,
                            ))],
                            else_body: None,
                            deps: Vec::new(),
                        }));
                    }
                    ComposeNode::call_multi(
                        "Row",
                        vec![
                            (Some("modifier"), ComposeArgValue::Mod(modifier)),
                            (
                                Some("horizontalArrangement"),
                                ComposeArgValue::Expr(KotlinExpr::call(
                                    "Arrangement.spacedBy",
                                    vec![(None, KotlinExpr::DpInt(6))],
                                )),
                            ),
                            (
                                Some("verticalAlignment"),
                                ComposeArgValue::Expr(KotlinExpr::sym(
                                    "Alignment.CenterVertically",
                                )),
                            ),
                        ],
                        Some(row_body),
                        deps,
                    )
                }
            } else {
                make_text(text_expr, Some(modifier)).with_extra_deps(deps)
            }
        };
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "dynamic_text_and_a11y",
            rfl: r##"(app TextContractApp
  (state msg :string "Hello")
  (state show_msg :bool true)
  (screen Home
    (view
      (vstack :id "root"
        (text :id "greeting" :value msg :size 20 :weight :bold :max-lines 2 :a11y-label "Greeting label" :a11y-hidden false :visible show_msg)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("greeting"),
                ContractStep::ExpectString {
                    state: "msg",
                    expected: "Hello",
                },
                ContractStep::SetString {
                    state: "msg",
                    value: "Updated",
                },
                ContractStep::ExpectString {
                    state: "msg",
                    expected: "Updated",
                },
                ContractStep::SetBool {
                    state: "show_msg",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("greeting"),
            ],
            swift_must_contain: &["Text(msg)", ".lineLimit("],
            compose_must_contain: &["BasicText(", "maxLines ="],
        }]
    }
}

pub struct SpanComponent;

impl SpanComponent {
    pub(crate) fn emit_swift_rich_text<'a>(
        ctx: &SwiftEmitCtx<'a>,
        parent_value: &StatefulProp<'a>,
        parent_typo: &ResolvedTypographySpec<'a>,
        spans: &[NormalizedNode<'a>],
        env: &HashMap<&'a str, ValueType>,
        parent_size: &SwiftExpr,
        parent_fg: &SwiftExpr,
    ) -> Result<SwiftExpr, CompileError> {
        use crate::swiftui::modifiers::*;

        let mut body = vec![SwiftStmt::Var {
            name: "__out".to_string(),
            ty: None,
            value: Some(SwiftExpr::call("AttributedString", vec![])),
        }];
        if parent_value.is_present() {
            let raw_val =
                emit_prop_string(ctx, parent_value, env, SwiftExpr::LitStr(String::new()))?;
            let val_code = apply_swift_text_transform_for_prop(
                ctx,
                &parent_typo.text_transform,
                env,
                raw_val,
            )?;
            body.push(SwiftStmt::Expr(SwiftExpr::sym("__out").method(
                "append",
                vec![(
                    None,
                    SwiftExpr::call("AttributedString", vec![(None, val_code)]),
                )],
            )));
        }
        for child in spans {
            if let Some(s) =
                Self::lower_swift_segment(ctx, parent_typo, child, env, parent_size, parent_fg)?
            {
                body.push(s);
            }
        }
        body.push(SwiftStmt::Return(Some(SwiftExpr::sym("__out"))));
        Ok(SwiftExpr::Iife {
            ret_ty: Some("AttributedString".to_string()),
            body,
        })
    }

    fn lower_swift_segment<'a>(
        ctx: &SwiftEmitCtx<'a>,
        parent_typo: &ResolvedTypographySpec<'a>,
        child: &NormalizedNode<'a>,
        env: &HashMap<&'a str, ValueType>,
        parent_size: &SwiftExpr,
        parent_fg: &SwiftExpr,
    ) -> Result<Option<SwiftStmt>, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        match &child.kind {
            ViewIrKind::Span(SpanIr {
                value,
                typography,
                bg,
                opacity,
                transition_duration,
                transition_easing,
            }) => {
                let raw_text_expr =
                    emit_prop_string(ctx, value, env, SwiftExpr::LitStr(String::new()))?;
                let effective_tt = if typography.text_transform.is_present() {
                    &typography.text_transform
                } else {
                    &parent_typo.text_transform
                };
                let text_expr =
                    apply_swift_text_transform_for_prop(ctx, effective_tt, env, raw_text_expr)?;
                let span_has_italic = typography.italic.is_present();
                let span_has_tabular = typography.tabular_nums.is_present();
                let has_font_change = typography.font.is_present()
                    || typography.weight.is_present()
                    || typography.size.is_present()
                    || span_has_italic
                    || span_has_tabular;
                let has_motion = transition_duration.is_present() || transition_easing.is_present();
                let mutates_seg = has_font_change
                    || typography.color.is_present()
                    || opacity.is_present()
                    || bg.is_present()
                    || typography.letter_spacing.is_present()
                    || typography.underline.is_present()
                    || typography.strikethrough.is_present()
                    || has_motion;
                let mut stmts = Vec::new();
                let init_seg = SwiftExpr::call("AttributedString", vec![(None, text_expr)]);
                if mutates_seg {
                    stmts.push(SwiftStmt::Var {
                        name: "__seg".to_string(),
                        ty: None,
                        value: Some(init_seg),
                    });
                } else {
                    stmts.push(SwiftStmt::Let {
                        name: "__seg".to_string(),
                        ty: None,
                        value: init_seg,
                    });
                }
                let span_size = if typography.size.is_present() {
                    emit_prop_dimension(ctx, &typography.size, env, parent_size.clone())?
                } else {
                    parent_size.clone()
                };
                if has_font_change {
                    let merged_typo = ResolvedTypographySpec {
                        default_size_pt: typography.default_size_pt,
                        default_weight: "regular",
                        size: typography.size,
                        weight: if typography.weight.is_present() {
                            typography.weight
                        } else {
                            parent_typo.weight
                        },
                        font: if typography.font.is_present() {
                            typography.font
                        } else {
                            parent_typo.font
                        },
                        color: typography.color,
                        italic: typography.italic,
                        tabular_nums: typography.tabular_nums,
                        line_height: typography.line_height,
                        letter_spacing: typography.letter_spacing,
                        underline: typography.underline,
                        strikethrough: typography.strikethrough,
                        text_transform: typography.text_transform,
                    };
                    let f_expr = emit_swift_font_expr_stateful(ctx, &merged_typo, env, span_size)?;
                    if span_has_italic || span_has_tabular {
                        stmts.push(SwiftStmt::Var {
                            name: "__segFont".to_string(),
                            ty: Some("Font".to_string()),
                            value: Some(f_expr),
                        });
                        if span_has_italic {
                            let it = emit_prop_bool(ctx, &typography.italic, env, false)?;
                            stmts.push(SwiftStmt::IfElse {
                                cond: it,
                                then_body: vec![SwiftStmt::Assign {
                                    target: SwiftExpr::sym("__segFont"),
                                    op: "=",
                                    value: SwiftExpr::sym("__segFont").method("italic", vec![]),
                                }],
                                else_body: None,
                                inline_single: true,
                            });
                        }
                        if span_has_tabular {
                            let tn = emit_prop_bool(ctx, &typography.tabular_nums, env, false)?;
                            stmts.push(SwiftStmt::IfElse {
                                cond: tn,
                                then_body: vec![SwiftStmt::Assign {
                                    target: SwiftExpr::sym("__segFont"),
                                    op: "=",
                                    value: SwiftExpr::sym("__segFont")
                                        .method("monospacedDigit", vec![]),
                                }],
                                else_body: None,
                                inline_single: true,
                            });
                        }
                        stmts.push(SwiftStmt::Assign {
                            target: SwiftExpr::sym("__seg.font"),
                            op: "=",
                            value: SwiftExpr::sym("__segFont"),
                        });
                    } else {
                        stmts.push(SwiftStmt::Assign {
                            target: SwiftExpr::sym("__seg.font"),
                            op: "=",
                            value: f_expr,
                        });
                    }
                }
                if typography.color.is_present() || opacity.is_present() {
                    let mut col = if typography.color.is_present() {
                        emit_prop_color(ctx, &typography.color, env, parent_fg.clone())?
                    } else {
                        parent_fg.clone()
                    };
                    if opacity.is_present() {
                        let op = emit_stateful_expr_for_prop(
                            ctx,
                            opacity,
                            env,
                            SwiftExpr::LitDouble(1.0),
                            |v| emit_opacity_value_swift(ctx, v, env),
                        )?;
                        col = col.grouped().method("opacity", vec![(None, op)]);
                    }
                    stmts.push(SwiftStmt::Assign {
                        target: SwiftExpr::sym("__seg.foregroundColor"),
                        op: "=",
                        value: col,
                    });
                }
                if bg.is_present() {
                    let bg_expr = emit_prop_color(ctx, bg, env, SwiftExpr::DotCase("clear"))?;
                    stmts.push(SwiftStmt::Assign {
                        target: SwiftExpr::sym("__seg.backgroundColor"),
                        op: "=",
                        value: bg_expr,
                    });
                }
                if typography.letter_spacing.is_present() {
                    let ls = emit_prop_double(
                        ctx,
                        &typography.letter_spacing,
                        env,
                        SwiftExpr::LitDouble(0.0),
                    )?;
                    stmts.push(SwiftStmt::Assign {
                        target: SwiftExpr::sym("__seg.kern"),
                        op: "=",
                        value: SwiftExpr::call("CGFloat", vec![(None, ls)]),
                    });
                }
                if typography.underline.is_present() {
                    let ul = emit_prop_bool(ctx, &typography.underline, env, false)?;
                    stmts.push(SwiftStmt::IfElse {
                        cond: ul,
                        then_body: vec![SwiftStmt::Assign {
                            target: SwiftExpr::sym("__seg.underlineStyle"),
                            op: "=",
                            value: SwiftExpr::DotCase("single"),
                        }],
                        else_body: None,
                        inline_single: true,
                    });
                }
                if typography.strikethrough.is_present() {
                    let st = emit_prop_bool(ctx, &typography.strikethrough, env, false)?;
                    stmts.push(SwiftStmt::IfElse {
                        cond: st,
                        then_body: vec![SwiftStmt::Assign {
                            target: SwiftExpr::sym("__seg.strikethroughStyle"),
                            op: "=",
                            value: SwiftExpr::DotCase("single"),
                        }],
                        else_body: None,
                        inline_single: true,
                    });
                }
                if has_motion {
                    let dur =
                        emit_prop_double(ctx, transition_duration, env, SwiftExpr::LitDouble(0.0))?;
                    let easing = emit_prop_keyword_expr(
                        ctx,
                        transition_easing,
                        env,
                        |kw| SwiftExpr::LitStr(kw.to_string()),
                        SwiftExpr::LitStr("ease-out".to_string()),
                    )?;
                    stmts.push(SwiftStmt::Let {
                        name: "_".to_string(),
                        ty: None,
                        value: SwiftExpr::TupleLit(vec![dur, easing]),
                    });
                }
                stmts.push(SwiftStmt::Expr(
                    SwiftExpr::sym("__out").method("append", vec![(None, SwiftExpr::sym("__seg"))]),
                ));
                Ok(Some(SwiftStmt::DoBlock(stmts)))
            }
            ViewIrKind::If(IfIr {
                condition,
                then_branch,
                else_branch,
                transition,
                duration,
            }) => {
                let _has_inline_motion = transition.is_present() || duration.is_present();
                if let Some(cond) = condition {
                    let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), ctx)?;
                    let then_body = match then_branch.as_deref() {
                        Some(tc) => Self::lower_swift_segment(
                            ctx,
                            parent_typo,
                            tc,
                            env,
                            parent_size,
                            parent_fg,
                        )?
                        .into_iter()
                        .collect(),
                        None => vec![],
                    };
                    let else_body = match else_branch.as_deref() {
                        Some(ec) => Some(
                            Self::lower_swift_segment(
                                ctx,
                                parent_typo,
                                ec,
                                env,
                                parent_size,
                                parent_fg,
                            )?
                            .into_iter()
                            .collect(),
                        ),
                        None => None,
                    };
                    Ok(Some(SwiftStmt::IfElse {
                        cond: cond_code,
                        then_body,
                        else_body,
                        inline_single: true,
                    }))
                } else {
                    Ok(None)
                }
            }
            ViewIrKind::For(ForIr { for_loop, body }) => {
                if let Some(fl) = for_loop
                    && let Some(body_norm) = body.as_deref()
                {
                    let items_code = emit_expr(&fl.items, env, None, ctx)?;
                    let item_ident = swift_ident(&fl.item_name);
                    let mut loop_env = env.clone();
                    if let Some(ValueType::List(elem_ty)) =
                        infer_expr_type(ctx.app, ctx.screen, &fl.items, env, None)
                    {
                        loop_env.insert(fl.item_name.as_str(), *elem_ty);
                    }
                    let inner = Self::lower_swift_segment(
                        ctx,
                        parent_typo,
                        body_norm,
                        &loop_env,
                        parent_size,
                        parent_fg,
                    )?
                    .into_iter()
                    .collect();
                    Ok(Some(SwiftStmt::ForIn {
                        pattern: item_ident,
                        iter: items_code,
                        body: inner,
                    }))
                } else {
                    Ok(None)
                }
            }
            _ => Ok(None),
        }
    }

    pub(crate) fn emit_compose_rich_text<'a>(
        ctx: &crate::compose::usage::EmitCtx<'a>,
        parent_value: &StatefulProp<'a>,
        parent_typo: &ResolvedTypographySpec<'a>,
        spans: &[NormalizedNode<'a>],
        env: &HashMap<&'a str, ValueType>,
        parent_size: &KotlinExpr,
        parent_fg: &KotlinExpr,
    ) -> Result<KotlinExpr, CompileError> {
        use crate::compose::modifiers::*;

        let mut body = Vec::new();
        if parent_value.is_present() {
            let raw_val =
                emit_prop_string(ctx, parent_value, env, KotlinExpr::LitStr(String::new()))?;
            let val_code = emit_compose_text_transform_for_prop(
                ctx,
                &parent_typo.text_transform,
                env,
                raw_val,
            )?;
            body.push(KotlinStmt::Expr(KotlinExpr::call(
                "append",
                vec![(None, val_code)],
            )));
        }
        for child in spans {
            if let Some(s) =
                Self::lower_compose_segment(ctx, parent_typo, child, env, parent_size, parent_fg)?
            {
                body.push(s);
            }
        }
        Ok(KotlinExpr::TrailingLambdaCall {
            callee: Box::new(KotlinExpr::sym("buildAnnotatedString")),
            args: vec![],
            params: None,
            body,
            multiline: false,
        }
        .with_dep(ComposeDep::RichText))
    }

    fn lower_compose_segment<'a>(
        ctx: &crate::compose::usage::EmitCtx<'a>,
        parent_typo: &ResolvedTypographySpec<'a>,
        child: &NormalizedNode<'a>,
        env: &HashMap<&'a str, ValueType>,
        parent_size: &KotlinExpr,
        parent_fg: &KotlinExpr,
    ) -> Result<Option<KotlinStmt>, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;

        match &child.kind {
            ViewIrKind::Span(SpanIr {
                value,
                typography,
                bg,
                opacity,
                transition_duration,
                transition_easing,
            }) => {
                let raw_text_expr =
                    emit_prop_string(ctx, value, env, KotlinExpr::LitStr(String::new()))?;
                let effective_tt = if typography.text_transform.is_present() {
                    &typography.text_transform
                } else {
                    &parent_typo.text_transform
                };
                let text_expr =
                    emit_compose_text_transform_for_prop(ctx, effective_tt, env, raw_text_expr)?;
                let mut style_args: Vec<KotlinArg> = Vec::new();
                if typography.color.is_present() || opacity.is_present() {
                    let mut col = if typography.color.is_present() {
                        emit_prop_color(ctx, &typography.color, env, parent_fg.clone())?
                    } else {
                        parent_fg.clone()
                    };
                    if opacity.is_present() {
                        let op = emit_stateful_expr_kt_for_prop(
                            ctx,
                            opacity,
                            env,
                            KotlinExpr::LitFloat(1.0),
                            |v| emit_opacity_float_kt(ctx, v, env),
                        )?;
                        col = col.grouped().method("copy", vec![(Some("alpha"), op)]);
                    }
                    style_args.push((Some("color"), col));
                }
                if bg.is_present() {
                    let bg_expr =
                        emit_prop_color(ctx, bg, env, KotlinExpr::sym("Color.Transparent"))?;
                    style_args.push((Some("background"), bg_expr));
                }
                if typography.size.is_present() {
                    let sz = emit_prop_sp(ctx, &typography.size, env, parent_size.clone())?;
                    style_args.push((Some("fontSize"), sz));
                }
                if typography.weight.is_present() {
                    let w = emit_font_weight_stateful(ctx, &typography.weight, "regular", env)?;
                    style_args.push((Some("fontWeight"), w));
                }
                if typography.font.is_present() {
                    let f = emit_font_family_stateful(ctx, &typography.font, env)?;
                    style_args.push((Some("fontFamily"), f));
                }
                if typography.italic.is_present() {
                    let expr = match typography.italic.static_bool() {
                        Some(true) => KotlinExpr::sym("FontStyle.Italic"),
                        Some(false) => KotlinExpr::sym("FontStyle.Normal"),
                        None => {
                            let it = emit_prop_bool(ctx, &typography.italic, env, false)?;
                            KotlinExpr::if_else(
                                it,
                                KotlinExpr::sym("FontStyle.Italic"),
                                KotlinExpr::sym("FontStyle.Normal"),
                            )
                        }
                    };
                    style_args.push((Some("fontStyle"), expr.with_dep(ComposeDep::Italic)));
                }
                if typography.tabular_nums.is_present() {
                    match typography.tabular_nums.static_bool() {
                        Some(true) => style_args.push((
                            Some("fontFeatureSettings"),
                            KotlinExpr::LitStr("tnum".to_string()),
                        )),
                        Some(false) => {}
                        None => {
                            let tn = emit_prop_bool(ctx, &typography.tabular_nums, env, false)?;
                            style_args.push((
                                Some("fontFeatureSettings"),
                                KotlinExpr::if_else(
                                    tn,
                                    KotlinExpr::LitStr("tnum".to_string()),
                                    KotlinExpr::Null,
                                ),
                            ));
                        }
                    }
                }
                if typography.letter_spacing.is_present() {
                    let ls = emit_stateful_expr_kt_for_prop(
                        ctx,
                        &typography.letter_spacing,
                        env,
                        KotlinExpr::SpExpr(Box::new(KotlinExpr::LitFloat(0.0))),
                        |v| Ok(KotlinExpr::SpExpr(Box::new(emit_float_kt(ctx, v, env)?))),
                    )?;
                    style_args.push((Some("letterSpacing"), ls));
                }
                if typography.underline.is_present() || typography.strikethrough.is_present() {
                    let ul = emit_prop_bool(ctx, &typography.underline, env, false)?;
                    let st = emit_prop_bool(ctx, &typography.strikethrough, env, false)?;
                    style_args.push((
                        Some("textDecoration"),
                        KotlinExpr::When {
                            subject_var: None,
                            subject: None,
                            branches: vec![
                                (
                                    KotlinWhenCond::Expr(KotlinExpr::binary(
                                        "&&",
                                        ul.clone().grouped(),
                                        st.clone().grouped(),
                                    )),
                                    vec![KotlinStmt::Expr(KotlinExpr::call(
                                        "TextDecoration.combine",
                                        vec![(
                                            None,
                                            KotlinExpr::call(
                                                "listOf",
                                                vec![
                                                    (
                                                        None,
                                                        KotlinExpr::sym("TextDecoration.Underline"),
                                                    ),
                                                    (
                                                        None,
                                                        KotlinExpr::sym(
                                                            "TextDecoration.LineThrough",
                                                        ),
                                                    ),
                                                ],
                                            ),
                                        )],
                                    ))],
                                ),
                                (
                                    KotlinWhenCond::Expr(ul.grouped()),
                                    vec![KotlinStmt::Expr(KotlinExpr::sym(
                                        "TextDecoration.Underline",
                                    ))],
                                ),
                                (
                                    KotlinWhenCond::Expr(st.grouped()),
                                    vec![KotlinStmt::Expr(KotlinExpr::sym(
                                        "TextDecoration.LineThrough",
                                    ))],
                                ),
                                (
                                    KotlinWhenCond::Else,
                                    vec![KotlinStmt::Expr(KotlinExpr::sym("TextDecoration.None"))],
                                ),
                            ],
                            multiline: false,
                        }
                        .with_dep(ComposeDep::TextDecoration),
                    ));
                }
                let mut block_body = Vec::new();
                if transition_duration.is_present() || transition_easing.is_present() {
                    let dur =
                        emit_prop_float(ctx, transition_duration, env, KotlinExpr::LitFloat(0.0))?;
                    let easing = emit_prop_keyword_expr(
                        ctx,
                        transition_easing,
                        env,
                        |kw| KotlinExpr::LitStr(kw.to_string()),
                        KotlinExpr::LitStr("ease-out".to_string()),
                    )?;
                    block_body.push(KotlinStmt::Expr(KotlinExpr::call(
                        "Pair",
                        vec![(None, dur), (None, easing)],
                    )));
                }
                let append_call =
                    KotlinStmt::Expr(KotlinExpr::call("append", vec![(None, text_expr)]));
                if style_args.is_empty() && block_body.is_empty() {
                    Ok(Some(append_call))
                } else if style_args.is_empty() {
                    block_body.push(append_call);
                    Ok(Some(KotlinStmt::Expr(KotlinExpr::TrailingLambdaCall {
                        callee: Box::new(KotlinExpr::sym("run")),
                        args: vec![],
                        params: None,
                        body: block_body,
                        multiline: false,
                    })))
                } else {
                    block_body.push(append_call);
                    Ok(Some(KotlinStmt::Expr(KotlinExpr::TrailingLambdaCall {
                        callee: Box::new(KotlinExpr::sym("withStyle")),
                        args: vec![(None, KotlinExpr::call("SpanStyle", style_args))],
                        params: None,
                        body: block_body,
                        multiline: false,
                    })))
                }
            }
            ViewIrKind::If(IfIr {
                condition,
                then_branch,
                else_branch,
                transition,
                duration,
            }) => {
                let _has_inline_motion = transition.is_present() || duration.is_present();
                if let Some(cond) = condition {
                    let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), ctx)?;
                    let then_body = match then_branch.as_deref() {
                        Some(tc) => Self::lower_compose_segment(
                            ctx,
                            parent_typo,
                            tc,
                            env,
                            parent_size,
                            parent_fg,
                        )?
                        .into_iter()
                        .collect(),
                        None => vec![],
                    };
                    let else_body = match else_branch.as_deref() {
                        Some(ec) => Some(
                            Self::lower_compose_segment(
                                ctx,
                                parent_typo,
                                ec,
                                env,
                                parent_size,
                                parent_fg,
                            )?
                            .into_iter()
                            .collect(),
                        ),
                        None => None,
                    };
                    Ok(Some(KotlinStmt::IfElse {
                        cond: cond_code,
                        then_body,
                        else_body,
                        inline_single: true,
                        brace_single: true,
                    }))
                } else {
                    Ok(None)
                }
            }
            ViewIrKind::For(ForIr { for_loop, body }) => {
                if let Some(fl) = for_loop
                    && let Some(body_norm) = body.as_deref()
                {
                    let items_code = emit_expr(&fl.items, env, None, ctx)?;
                    let item_ident = kotlin_ident(&fl.item_name);
                    let shadow_len = ctx.shadow_len();
                    let mut loop_env = env.clone();
                    if let Some(ValueType::List(elem_ty)) =
                        infer_expr_type(ctx.app, ctx.screen, &fl.items, env, None)
                    {
                        loop_env.insert(fl.item_name.as_str(), *elem_ty);
                    }
                    ctx.push_shadow(&fl.item_name);
                    let res = Self::lower_compose_segment(
                        ctx,
                        parent_typo,
                        body_norm,
                        &loop_env,
                        parent_size,
                        parent_fg,
                    );
                    ctx.pop_shadow_to(shadow_len);
                    let inner = res?.into_iter().collect();
                    Ok(Some(KotlinStmt::ForIn {
                        pattern: item_ident,
                        iter: items_code,
                        body: inner,
                    }))
                } else {
                    Ok(None)
                }
            }
            _ => Ok(None),
        }
    }
}

impl NativeComponent for SpanComponent {
    type Ir<'a> = SpanIr<'a>;

    const KINDS: &'static [ViewKind] = &[ViewKind::Span];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        _norm: &NormalizedNode<'a>,
        _c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        let SpanIr {
            value,
            typography,
            bg,
            opacity,
            transition_duration,
            transition_easing,
        } = ir;
        let _all_present = value.is_present()
            || typography.size.is_present()
            || bg.is_present()
            || opacity.is_present()
            || transition_duration.is_present()
            || transition_easing.is_present();
        Ok(SwiftComponentOut::Structural(SwiftView::EmptyView))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        _norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        let SpanIr {
            value,
            typography,
            bg,
            opacity,
            transition_duration,
            transition_easing,
        } = ir;
        let _all_present = value.is_present()
            || typography.size.is_present()
            || bg.is_present()
            || opacity.is_present()
            || transition_duration.is_present()
            || transition_easing.is_present();
        c.record_dep(ComposeDep::RichText);
        Ok(ComposeComponentOut::Structural(ComposeNode::Empty))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "rich_text_inline_spans",
            rfl: r##"(app SpanContractApp
  (state show_rich :bool true)
  (screen Home
    (view
      (vstack :id "root"
        (text :id "rich" :visible show_rich
          (span :id "part_a" :value "Hello ")
          (span :id "part_b" :value "Refinel" :weight :bold :color "#2563EB"))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("rich"),
                ContractStep::SetBool {
                    state: "show_rich",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("rich"),
            ],
            swift_must_contain: &[".id(\"rich\")", "Refinel"],
            compose_must_contain: &[".testTag(\"rich\")", "Refinel"],
        }]
    }
}
