use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeMod,
    ComposeNode, KotlinArg, KotlinExpr, KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftStmt, SwiftSurfaceConfig, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct LinkComponent;

#[derive(Debug, Clone, Copy)]
pub struct LinkReceipt {
    pub url: crate::PropReceipt,
    pub label: crate::PropReceipt,
    pub icon: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub font: crate::PropReceipt,
    pub italic: crate::PropReceipt,
    pub tabular_nums: crate::PropReceipt,
    pub text_transform: crate::PropReceipt,
    pub underline: crate::PropReceipt,
    pub strikethrough: crate::PropReceipt,
}

fn link_swiftui_receipt(ir: &LinkIr<'_>) -> LinkReceipt {
    LinkReceipt {
        url: crate::emit::swiftui::emit_prop_receipt(&ir.url),
        label: crate::emit::swiftui::emit_prop_receipt(&ir.label),
        icon: crate::emit::swiftui::emit_prop_receipt(&ir.icon),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
        italic: crate::emit::swiftui::emit_prop_receipt(&ir.typography.italic),
        tabular_nums: crate::emit::swiftui::emit_prop_receipt(&ir.typography.tabular_nums),
        text_transform: crate::emit::swiftui::emit_prop_receipt(&ir.typography.text_transform),
        underline: crate::emit::swiftui::emit_prop_receipt(&ir.typography.underline),
        strikethrough: crate::emit::swiftui::emit_prop_receipt(&ir.typography.strikethrough),
    }
}

fn link_compose_receipt(ir: &LinkIr<'_>) -> LinkReceipt {
    LinkReceipt {
        url: crate::emit::compose::emit_prop_receipt(&ir.url),
        label: crate::emit::compose::emit_prop_receipt(&ir.label),
        icon: crate::emit::compose::emit_prop_receipt(&ir.icon),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
        italic: crate::emit::compose::emit_prop_receipt(&ir.typography.italic),
        tabular_nums: crate::emit::compose::emit_prop_receipt(&ir.typography.tabular_nums),
        text_transform: crate::emit::compose::emit_prop_receipt(&ir.typography.text_transform),
        underline: crate::emit::compose::emit_prop_receipt(&ir.typography.underline),
        strikethrough: crate::emit::compose::emit_prop_receipt(&ir.typography.strikethrough),
    }
}

impl LinkComponent {
    fn lower_swiftui_inner<'a>(
        ir: &LinkIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let LinkIr {
            url,
            label,
            icon,
            typography,
            children,
        } = ir;
        let ctx = c.ctx;
        let app = ctx.app;
        let env = c.env;
        let has_children = !children.is_empty();
        if !url.is_present() {
            return Err(CompileError::Internal("link node missing :url".to_string()));
        }
        let url_expr = emit_prop_string(ctx, url, env, SwiftExpr::LitStr(String::new()))?;
        let label_expr = if label.is_present() {
            let raw = emit_prop_string(ctx, label, env, SwiftExpr::LitStr(String::new()))?;
            Some(apply_swift_text_transform_for_prop(
                ctx,
                &typography.text_transform,
                env,
                raw,
            )?)
        } else {
            None
        };
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::sym("Color.accentColor"),
            env,
        )?;
        let group_ctor = if swift_shadows_type(app, "Group") {
            "SwiftUI.Group"
        } else {
            "Group"
        };
        let child_ctx = c.child_ctx_no_flex();
        let mut typo_mods = vec![
            SwiftMod::call("font", vec![(None, font_expr)]),
            SwiftMod::call("foregroundStyle", vec![(None, fg.clone())]),
        ];
        typo_mods.extend(build_swift_typography_from_spec(
            ctx, typography, env, &size,
        )?);
        let static_empty_label = label.static_literal_str().is_some_and(str::is_empty);
        let static_lit_label = label.static_literal_str().is_some();
        let build_link_content =
            |c: &mut SwiftLowerCtx<'_, 'a>| -> Result<SwiftView, CompileError> {
                if has_children {
                    return c.lower_norm_inline_children(&child_ctx, children);
                }
                let base = if let Some(icon_view) =
                    emit_swift_icon_prop_view(ctx, icon, size.clone(), fg.clone(), false, env)?
                {
                    match &label_expr {
                        None => icon_view,
                        Some(_) if static_empty_label => icon_view,
                        Some(lbl) if static_lit_label => SwiftView::block_call(
                            "HStack",
                            vec![(Some("spacing"), SwiftExpr::LitInt(6))],
                            vec![
                                SwiftBodyItem::View(icon_view),
                                SwiftBodyItem::View(SwiftView::call(
                                    "Text",
                                    vec![(None, lbl.clone())],
                                )),
                            ],
                        ),
                        Some(lbl) => SwiftView::block_call(
                            "HStack",
                            vec![(Some("spacing"), SwiftExpr::LitInt(6))],
                            vec![
                                SwiftBodyItem::stmt(SwiftStmt::Let {
                                    name: "__refinelLinkLabel".to_string(),
                                    ty: None,
                                    value: lbl.clone(),
                                }),
                                SwiftBodyItem::View(icon_view),
                                SwiftBodyItem::View(SwiftView::IfElse {
                                    cond: SwiftExpr::ui_unary(
                                        "!",
                                        SwiftExpr::sym("__refinelLinkLabel.isEmpty"),
                                    ),
                                    then_body: vec![SwiftBodyItem::View(SwiftView::call(
                                        "Text",
                                        vec![(None, SwiftExpr::sym("__refinelLinkLabel"))],
                                    ))],
                                    else_body: None,
                                }),
                            ],
                        ),
                    }
                } else if let Some(lbl) = &label_expr {
                    SwiftView::call("Text", vec![(None, lbl.clone())])
                } else {
                    SwiftView::call("Text", vec![(None, url_expr.clone())])
                };
                Ok(base.with_modifiers(typo_mods.clone()))
            };
        let then_content = build_link_content(c)?;
        let else_content = build_link_content(c)?;
        let view = SwiftView::block(
            group_ctor,
            vec![SwiftBodyItem::View(SwiftView::IfLet {
                binding: "__url".to_string(),
                value: SwiftExpr::call("RefinelExternalURL.validated", vec![(None, url_expr)]),
                then_body: vec![SwiftBodyItem::View(SwiftView::block_call(
                    "Link",
                    vec![(Some("destination"), SwiftExpr::sym("__url"))],
                    vec![SwiftBodyItem::View(then_content)],
                ))],
                else_body: Some(vec![SwiftBodyItem::View(else_content)]),
            })],
        );
        Ok(SwiftComponentOut::Leaf {
            view,
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            post_surface_mods: Vec::new(),
        })
    }

    fn lower_compose_inner<'a>(
        ir: &LinkIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;

        let LinkIr {
            url,
            label,
            icon,
            typography,
            children,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        if !url.is_present() {
            return Err(CompileError::Internal("link node missing :url".to_string()));
        }
        let url_expr = emit_prop_string(&ctx.emit, url, env, KotlinExpr::LitStr(String::new()))?;
        let label_expr = if label.is_present() {
            let raw = emit_prop_string(&ctx.emit, label, env, KotlinExpr::LitStr(String::new()))?;
            Some(emit_compose_text_transform_for_prop(
                &ctx.emit,
                &typography.text_transform,
                env,
                raw,
            )?)
        } else {
            None
        };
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
        let extra_style_fields =
            emit_compose_extra_text_style_for_typo(&ctx.emit, typography, env, &size)?;
        let open_stmts = vec![
            KotlinStmt::val("__url", url_expr.grouped().method("trim", vec![])),
            KotlinStmt::IfElse {
                cond: KotlinExpr::call(
                    "refinelIsAllowedExternalUrl",
                    vec![(None, KotlinExpr::sym("__url"))],
                ),
                then_body: vec![KotlinStmt::Expr(KotlinExpr::TrailingLambdaCall {
                    callee: Box::new(KotlinExpr::sym("runCatching")),
                    args: vec![],
                    params: None,
                    body: vec![KotlinStmt::Expr(
                        KotlinExpr::sym("__uriHandler")
                            .method("openUri", vec![(None, KotlinExpr::sym("__url"))]),
                    )],
                    multiline: false,
                })],
                else_body: None,
                inline_single: true,
                brace_single: true,
            },
        ];
        let click_override =
            ComposeMod::lambda("clickable", vec![], ComposeLambda::inline_stmts(open_stmts));
        let (modifier, stamp) = c.leaf_modifier(&norm.style, Some(click_override))?;
        let mut style_fields: Vec<KotlinArg> = vec![
            (Some("fontSize"), size),
            (Some("fontWeight"), weight),
            (Some("fontFamily"), family),
            (Some("color"), fg.clone()),
        ];
        style_fields.extend(extra_style_fields);
        let style_expr = KotlinExpr::call("TextStyle", style_fields);
        let base_deps = vec![
            ComposeDep::Link,
            ComposeDep::Clickable,
            ComposeDep::BasicText,
        ];
        let out = if !children.is_empty() {
            let mut body_items = Vec::with_capacity(children.len());
            for child in children {
                body_items.push(ComposeBodyItem::Node(
                    c.lower_norm_child(child, env, key_suffix, false)?,
                ));
            }
            let mut deps = base_deps;
            deps.push(ComposeDep::Row);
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
                Some(body_items),
                deps,
            )
        } else if icon.is_present() {
            let icon_dp = emit_prop_dp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
            let icon_item =
                emit_compose_icon_prop_item(&ctx.emit, icon, icon_dp, fg, false, env)?.unwrap();
            if let Some(label) = label_expr {
                let mut deps = base_deps;
                deps.push(ComposeDep::Row);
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
                    Some(vec![
                        icon_item,
                        ComposeBodyItem::Node(ComposeNode::call_multi(
                            "BasicText",
                            vec![
                                (Some("text"), ComposeArgValue::Expr(label)),
                                (Some("style"), ComposeArgValue::Expr(style_expr)),
                            ],
                            None,
                            Vec::new(),
                        )),
                    ]),
                    deps,
                )
            } else {
                let mut deps = base_deps;
                deps.push(ComposeDep::Box);
                ComposeNode::call_multi(
                    "Box",
                    vec![
                        (Some("modifier"), ComposeArgValue::Mod(modifier)),
                        (
                            Some("contentAlignment"),
                            ComposeArgValue::Expr(KotlinExpr::sym("Alignment.Center")),
                        ),
                    ],
                    Some(vec![icon_item]),
                    deps,
                )
            }
        } else {
            let label = label_expr.unwrap_or_else(|| KotlinExpr::LitStr(String::new()));
            ComposeNode::call_multi(
                "BasicText",
                vec![
                    (Some("text"), ComposeArgValue::Expr(label)),
                    (Some("style"), ComposeArgValue::Expr(style_expr)),
                    (Some("modifier"), ComposeArgValue::Mod(modifier)),
                ],
                None,
                base_deps,
            )
        };
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "external_link_with_label_and_icon",
            rfl: r##"(app LinkContractApp
  (state visible_flag :bool true)
  (screen Home
    (view
      (vstack :id "root"
        (link :id "docs" :url "https://example.com/docs" :label "Documentation" :icon :icon/arrow-right :color "#2563EB" :visible visible_flag)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("docs"),
                ContractStep::SetBool {
                    state: "visible_flag",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("docs"),
            ],
            swift_must_contain: &["Link(destination:", "RefinelExternalURL.validated("],
            compose_must_contain: &["LocalUriHandler", "refinelIsAllowedExternalUrl("],
        }]
    }
}

impl NativeComponent for LinkComponent {
    type Ir<'a> = LinkIr<'a>;
    type Receipt = LinkReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Link];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, link_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, link_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
