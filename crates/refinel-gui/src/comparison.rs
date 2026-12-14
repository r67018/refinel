use crate::client::GuiClientState;
use crate::fonts::FontRegistry;
use crate::motion::{MotionStore, SpringSpec};
use crate::renderer::{self, RenderConfig, RenderEvent, TextFieldBufferStore};
use crate::theme::{self, ResolvedTheme};
use eframe::egui::{self, Align, CornerRadius, FontFamily, FontId, Layout, Rect, Ui, pos2, vec2};
use refinel_server::protocol::ClientMessage;
use std::collections::HashMap;

/// Side-by-side live comparison mode for AI-proposed UI variants.
/// Renders elevated borderless columns with live synced interactive trees and solid accent `採用` CTA.
#[allow(clippy::too_many_arguments)]
pub fn render_comparison(
    ui: &mut Ui,
    canvas_rect: Rect,
    client: &GuiClientState,
    theme: &ResolvedTheme,
    fonts_reg: &mut FontRegistry,
    motion: &mut MotionStore,
    text_buffers: &mut TextFieldBufferStore,
) -> Vec<ClientMessage> {
    let mut messages = Vec::new();

    // Comparison entrance spring (`0.0 -> 1.0`)
    let entrance = motion.animate_from("comparison_enter", 0.0, 1.0, SpringSpec::gentle());
    let y_shift = (1.0 - entrance) * 14.0;

    ui.painter()
        .rect_filled(canvas_rect, CornerRadius::ZERO, theme.comparison_bg);

    let horizontal_pad = 20.0;
    let top_pad = 60.0 + y_shift;
    let bottom_pad = 20.0;
    let spacing = 16.0;
    let count = client.variants.len().max(1);
    let avail_w =
        (canvas_rect.width() - horizontal_pad * 2.0 - spacing * (count - 1) as f32).max(280.0);
    let col_w = (avail_w / count as f32).max(280.0);
    let col_h = (canvas_rect.height() - top_pad - bottom_pad).max(300.0);

    let scroll_area_rect = Rect::from_min_max(
        pos2(canvas_rect.min.x, canvas_rect.min.y + top_pad),
        pos2(canvas_rect.max.x, canvas_rect.max.y - bottom_pad),
    );

    let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(scroll_area_rect));
    egui::ScrollArea::horizontal()
        .id_salt("comparison_columns_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut child_ui, |ui| {
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(horizontal_pad as i8, 0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = spacing;

                        for variant in &client.variants {
                            let (col_rect, _) =
                                ui.allocate_exact_size(vec2(col_w, col_h), egui::Sense::hover());

                            theme::paint_elevated_surface(
                                ui.painter(),
                                col_rect,
                                16,
                                theme::with_alpha_scale(
                                    theme.card_surface_solid,
                                    entrance.clamp(0.0, 1.0),
                                ),
                                &[theme.popover_contact_shadow(), theme.card_shadow()],
                            );

                            // Column header: variant title + solid accent `採用` button (NO subtitle!)
                            let header_rect = Rect::from_min_size(col_rect.min, vec2(col_w, 48.0));
                            let header_inner = header_rect.shrink2(vec2(14.0, 8.0));
                            let mut header_ui = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(header_inner)
                                    .layout(Layout::left_to_right(Align::Center)),
                            );

                            header_ui.label(
                                egui::RichText::new(&variant.title)
                                    .font(FontId::new(14.5, FontFamily::Proportional))
                                    .color(theme.text_primary),
                            );
                            header_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if theme::pill_button(
                                    ui,
                                    motion,
                                    theme,
                                    &format!("adopt_variant:{}", variant.id),
                                    "採用",
                                    None,
                                    true,
                                    true,
                                    true,
                                    Some(56.0),
                                )
                                .clicked()
                                {
                                    messages.push(ClientMessage::AdoptVariant {
                                        variant_id: variant.id.clone(),
                                    });
                                }
                            });

                            // Live interactive variant canvas with 12px rounded inner corners matching SwiftUI
                            let body_rect = Rect::from_min_max(
                                pos2(col_rect.min.x + 10.0, col_rect.min.y + 48.0),
                                pos2(col_rect.max.x - 10.0, col_rect.max.y - 10.0),
                            );
                            ui.painter().rect_filled(
                                body_rect,
                                CornerRadius::same(12),
                                theme.canvas_bg,
                            );
                            let mut variant_rects = HashMap::new();
                            let scope = format!("variant:{}", variant.id);
                            let config = RenderConfig {
                                scope_id: &scope,
                                allow_editing: false,
                                apply_live_overrides: false,
                                block_edit_clicks: false,
                                root_corner_radius: 12.0,
                            };

                            let mut body_ui =
                                ui.new_child(egui::UiBuilder::new().max_rect(body_rect));
                            body_ui.set_clip_rect(body_rect.intersect(ui.clip_rect()));
                            let events = renderer::render_tree(
                                &mut body_ui,
                                body_rect,
                                &variant.snapshot.tree,
                                client,
                                theme,
                                fonts_reg,
                                motion,
                                text_buffers,
                                &config,
                                &mut variant_rects,
                            );

                            for ev in events {
                                match ev {
                                    RenderEvent::InvokeAction { action, args } => {
                                        messages.push(ClientMessage::InvokeVariantAction {
                                            variant_id: variant.id.clone(),
                                            action,
                                            args,
                                        });
                                    }
                                    RenderEvent::SetState { name, value } => {
                                        messages.push(ClientMessage::SetVariantState {
                                            variant_id: variant.id.clone(),
                                            name,
                                            value,
                                        });
                                    }
                                    RenderEvent::SelectNode { .. } => {}
                                }
                            }
                        }
                    });
                });
        });

    messages
}
