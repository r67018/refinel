use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeComponentOut, ComposeDep, ComposeNode, KotlinExpr,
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

pub struct ImageComponent;

#[derive(Debug, Clone, Copy)]
pub struct ImageReceipt {
    pub src: crate::PropReceipt,
    pub alt: crate::PropReceipt,
    pub fit: crate::PropReceipt,
}

fn image_swiftui_receipt(ir: &ImageIr<'_>) -> ImageReceipt {
    ImageReceipt {
        src: crate::emit::swiftui::emit_prop_receipt(&ir.src),
        alt: crate::emit::swiftui::emit_prop_receipt(&ir.alt),
        fit: crate::emit::swiftui::emit_prop_receipt(&ir.fit),
    }
}

fn image_compose_receipt(ir: &ImageIr<'_>) -> ImageReceipt {
    ImageReceipt {
        src: crate::emit::compose::emit_prop_receipt(&ir.src),
        alt: crate::emit::compose::emit_prop_receipt(&ir.alt),
        fit: crate::emit::compose::emit_prop_receipt(&ir.fit),
    }
}

impl ImageComponent {
    fn lower_swiftui_inner<'a>(
        ir: &ImageIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::modifiers::*;

        let ImageIr { src, alt, fit } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let src_resolved = emit_prop_image_src_swift(ctx, src, env)?;
        let fit_is_dynamic = fit.has_state_override();
        let fit_enum = emit_prop_keyword_expr(
            ctx,
            fit,
            env,
            |kw| match kw {
                "contain" => SwiftExpr::DotCase("fit"),
                "fill" => SwiftExpr::Nil,
                _ => SwiftExpr::DotCase("fill"),
            },
            SwiftExpr::DotCase("fill"),
        )?;
        let fit_mod = match fit.static_keyword() {
            Some("contain") => Some(SwiftMod::call("scaledToFit", vec![])),
            Some("fill") => None,
            _ => Some(SwiftMod::call("scaledToFill", vec![])),
        };
        let aspect_expr = c.aspect_ratio_expr(&norm.style)?;
        let img_view = match src_resolved {
            SwiftImageSrc::Dynamic(src_expr) => SwiftView::call(
                "RefinelImageView",
                vec![(Some("src"), src_expr), (Some("fit"), fit_enum)],
            ),
            SwiftImageSrc::Static(src_val) if fit_is_dynamic => SwiftView::call(
                "RefinelImageView",
                vec![
                    (Some("src"), SwiftExpr::LitStr(src_val)),
                    (Some("fit"), fit_enum),
                ],
            ),
            SwiftImageSrc::Static(src_val)
                if src_val.starts_with("http://") || src_val.starts_with("https://") =>
            {
                let mut img_chain = SwiftExpr::sym("image").method("resizable", vec![]);
                if let Some(fm) = &fit_mod
                    && let SwiftMod::Call { name, .. } = fm
                {
                    img_chain = img_chain.method(*name, vec![]);
                }
                SwiftView::Block {
                    callee: "AsyncImage".to_string(),
                    args: vec![(
                        Some("url"),
                        SwiftExpr::call("URL", vec![(Some("string"), SwiftExpr::LitStr(src_val))]),
                    )],
                    force_parens: true,
                    param: Some("phase".to_string()),
                    body: vec![SwiftBodyItem::View(SwiftView::IfLet {
                        binding: "image".to_string(),
                        value: SwiftExpr::sym("phase.image"),
                        then_body: vec![SwiftBodyItem::stmt(SwiftStmt::Expr(img_chain))],
                        else_body: Some(vec![SwiftBodyItem::stmt(SwiftStmt::Expr(
                            SwiftExpr::sym("Color.secondary")
                                .method("opacity", vec![(None, SwiftExpr::LitFloat(0.12))]),
                        ))]),
                    })],
                    trailing: Vec::new(),
                    modifiers: Vec::new(),
                    hang_modifiers: false,
                }
            }
            SwiftImageSrc::Static(src_val) => {
                let asset_name = std::path::Path::new(&src_val)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&src_val);
                let mut mods = vec![SwiftMod::call("resizable", vec![])];
                if let Some(fm) = fit_mod {
                    mods.push(fm);
                }
                SwiftView::call(
                    "Image",
                    vec![(None, SwiftExpr::LitStr(asset_name.to_string()))],
                )
                .with_modifiers(mods)
            }
        };
        let view = if let Some(ratio) = &aspect_expr {
            let ar_mod = if norm.style.aspect_ratio.has_state_override() {
                SwiftMod::call(
                    "modifier",
                    vec![(
                        None,
                        SwiftExpr::call(
                            "RefinelConditionalAspectRatioModifier",
                            vec![(Some("ratio"), ratio.clone())],
                        ),
                    )],
                )
            } else {
                SwiftMod::call(
                    "aspectRatio",
                    vec![
                        (None, ratio.clone()),
                        (Some("contentMode"), SwiftExpr::DotCase("fit")),
                    ],
                )
            };
            SwiftView::expr(SwiftExpr::sym("Color.clear")).with_modifiers([
                ar_mod,
                SwiftMod::closure("overlay", vec![], None, vec![SwiftBodyItem::View(img_view)]),
            ])
        } else {
            img_view
        };
        let alt_label = if alt.is_present() {
            Some(emit_prop_string(
                ctx,
                alt,
                env,
                SwiftExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let pre_id_mods = c.image_pre_id_mods(&norm.style, aspect_expr.is_some(), alt_label)?;
        Ok(SwiftComponentOut::WithIdAndTail {
            view,
            pre_id_mods,
            post_id_mods: Vec::new(),
        })
    }

    fn lower_compose_inner<'a>(
        ir: &ImageIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::modifiers::*;

        let ImageIr { src, alt, fit } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let src_expr = emit_prop_image_src_compose(&ctx.emit, src, env)?;
        let alt_expr = emit_prop_string(&ctx.emit, alt, env, KotlinExpr::LitStr(String::new()))?;
        let content_scale = emit_prop_keyword_expr(
            &ctx.emit,
            fit,
            env,
            |kw| match kw {
                "contain" => KotlinExpr::sym("ContentScale.Fit"),
                "fill" => KotlinExpr::sym("ContentScale.FillBounds"),
                _ => KotlinExpr::sym("ContentScale.Crop"),
            },
            KotlinExpr::sym("ContentScale.Crop"),
        )?;
        let (modifier, stamp) = c.leaf_modifier(&norm.style, None)?;
        let out = ComposeNode::call_multi(
            "RefinelImage",
            vec![
                (Some("src"), ComposeArgValue::Expr(src_expr)),
                (Some("alt"), ComposeArgValue::Expr(alt_expr)),
                (Some("contentScale"), ComposeArgValue::Expr(content_scale)),
                (Some("modifier"), ComposeArgValue::Mod(modifier)),
            ],
            None,
            vec![ComposeDep::Image],
        );
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "image_fit_alt_and_common_styles",
            rfl: r##"(app ImageContractApp
  (state show_hero :bool true)
  (screen Home
    (view
      (vstack :id "root"
        (image :id "hero" :src "https://example.com/photo.png" :alt "Hero photo" :fit :cover :width 200 :height 120 :radius 12 :opacity 0.95 :visible show_hero)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("hero"),
                ContractStep::SetBool {
                    state: "show_hero",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("hero"),
            ],
            swift_must_contain: &["AsyncImage(", ".accessibilityLabel("],
            compose_must_contain: &["RefinelImage(", "ContentScale.Crop"],
        }]
    }
}

impl NativeComponent for ImageComponent {
    type Ir<'a> = ImageIr<'a>;
    type Receipt = ImageReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Image];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, image_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, image_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
