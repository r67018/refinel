use crate::client::{GuiClientState, InspectorPresentation, LiveColorPair};
use crate::fonts::{self, CURATED_CUSTOM_FONTS, RefinelWeight, FontRegistry};
use crate::icons::{self, Icon};
use crate::motion::{MotionStore, SpringSpec};
use crate::theme::{self, ResolvedTheme, SegmentStyle};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Mesh, Rect, Sense, Shape, Ui,
    Vec2, pos2, vec2,
};
use refinel_core::ast::{LiteralValue, TokenCategory};
use refinel_core::{PropProvenance, RenderNode, ResolvedProp, ResolvedPropValue, RewriteOp, TokensSnapshot};
use refinel_server::protocol::ClientMessage;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TokenEditMode {
    #[default]
    EditToken,
    DetachNode,
    AskAi,
}

impl TokenEditMode {
    fn index(self) -> usize {
        match self {
            Self::EditToken => 0,
            Self::DetachNode => 1,
            Self::AskAi => 2,
        }
    }

    fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::EditToken,
            1 => Self::DetachNode,
            _ => Self::AskAi,
        }
    }
}

/// Persistent UI drafts for inspector inputs, open dropdowns, and color pickers.
#[derive(Debug, Default)]
pub struct InspectorUiState {
    token_modes: HashMap<String, TokenEditMode>,
    text_drafts: HashMap<String, String>,
    numeric_drafts: HashMap<String, String>,
    custom_font_drafts: HashMap<String, String>,
    prop_ai_notes: HashMap<String, String>,
    node_ai_note: String,
    expanded_color_pickers: HashSet<String>,
    hex_drafts: HashMap<String, String>,
    hsv_cache: HashMap<String, (f32, f32, f32)>,
    color_last_synced_hex: HashMap<String, String>,
    add_prop_menu_open: bool,
    font_menu_open_key: Option<String>,
    requested_scroll_y: Option<f32>,
    scroll_to_selected_chip: bool,
}

impl InspectorUiState {
    pub fn on_selection_changed(&mut self) {
        self.add_prop_menu_open = false;
        self.font_menu_open_key = None;
        self.expanded_color_pickers.clear();
        self.text_drafts.clear();
        self.numeric_drafts.clear();
        self.custom_font_drafts.clear();
        self.hex_drafts.clear();
        self.hsv_cache.clear();
        self.color_last_synced_hex.clear();
        self.requested_scroll_y = Some(0.0);
        self.scroll_to_selected_chip = true;
    }

    pub fn set_scroll_offset(&mut self, y: f32) {
        self.requested_scroll_y = Some(y.max(0.0));
    }

    pub fn expand_color_picker(&mut self, picker_key: impl Into<String>) {
        let key = picker_key.into();
        self.color_last_synced_hex.remove(&key);
        self.expanded_color_pickers.insert(key);
    }

    pub fn on_presentation_changed(&mut self) {
        self.scroll_to_selected_chip = true;
    }

    /// Resyncs an expanded color picker's HSV cache and hex draft whenever the underlying
    /// property value changes externally (Undo/Redo, MCP edit, token swatch, or appearance switch).
    fn sync_color_picker_external(&mut self, picker_key: &str, current_hex: &str, current_color: Color32) {
        let changed_externally = self
            .color_last_synced_hex
            .get(picker_key)
            .is_none_or(|prev| !prev.eq_ignore_ascii_case(current_hex));
        if changed_externally {
            self.hsv_cache
                .insert(picker_key.to_string(), theme::rgb_to_hsv(current_color));
            self.hex_drafts
                .insert(picker_key.to_string(), current_hex.to_string());
            self.color_last_synced_hex
                .insert(picker_key.to_string(), current_hex.to_string());
        }
    }
}

/// Events emitted by the inspector back to `app.rs`.
#[derive(Debug)]
pub struct InspectorOutput {
    pub messages: Vec<ClientMessage>,
    pub toggle_presentation: bool,
    pub close_requested: bool,
    pub drag_delta: Option<Vec2>,
    pub drag_ended: bool,
}

impl InspectorOutput {
    fn new() -> Self {
        Self {
            messages: Vec::new(),
            toggle_presentation: false,
            close_requested: false,
            drag_delta: None,
            drag_ended: false,
        }
    }
}

/// Renders the inspector body inside either the draggable floating Popover or the docked SidePanel.
#[allow(clippy::too_many_arguments)]
pub fn render_inspector_contents(
    ui: &mut Ui,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts_reg: &FontRegistry,
    motion: &mut MotionStore,
    presentation: InspectorPresentation,
) -> InspectorOutput {
    let mut out = InspectorOutput::new();
    let is_popover = presentation == InspectorPresentation::Popover;

    // Header bar (drag grabber + node title + presentation toggle + close)
    render_header(ui, client, theme, motion, is_popover, &mut out);

    let Some(snapshot) = client.snapshot.clone() else {
        ui.add_space(36.0);
        ui.vertical_centered(|ui| {
            let (ic_rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
            icons::paint_icon(ui.painter(), ic_rect, Icon::Wifi, theme.text_secondary);
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("未接続")
                    .size(13.0)
                    .color(theme.text_secondary),
            );
        });
        return out;
    };

    // Compact hierarchy strip + "+ 追加" menu button
    render_hierarchy_and_add_row(ui, &snapshot.tree, client, ui_state, theme, motion, &mut out);

    // Compute exact horizontal geometry before entering ScrollArea so cards NEVER clip or overflow.
    let scroll_viewport_w = ui.available_width().max(220.0);
    let left_pad = 12.0_f32;
    let right_pad = 14.0_f32; // Reserves clean gutter for floating macOS overlay scrollbar
    let card_outer_w = (scroll_viewport_w - left_pad - right_pad).max(180.0);
    let card_pad = 12.0_f32;
    let card_inner_w = (card_outer_w - card_pad * 2.0).max(160.0);

    // Inline borderless Add Property drawer when opened (keeps everything strictly inside panel bounds)
    if ui_state.add_prop_menu_open
        && let Some(node) = client.selected_node().cloned()
    {
        ui.add_space(6.0);
        render_add_property_drawer(ui, &node, ui_state, theme, motion, card_inner_w, &mut out);
    }

    // Clean 10px immutable separation below fixed header + hierarchy strip so scrolled cards
    // clip neatly below the strip and NEVER collide with node pills!
    ui.add_space(10.0);

    // Scrollable property editor cards
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(("inspector_scroll", is_popover))
        .auto_shrink([false, false]);
    if let Some(target_y) = ui_state.requested_scroll_y.take() {
        scroll = scroll.vertical_scroll_offset(target_y);
    }
    scroll.show(ui, |ui| {
        ui.set_max_width(scroll_viewport_w);
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: left_pad as i8,
                right: right_pad as i8,
                top: 2,
                bottom: 16,
            })
            .show(ui, |ui| {
                ui.set_max_width(card_outer_w);
                if let Some(node) = client.selected_node().cloned() {
                    render_selected_node_cards(
                        ui,
                        &node,
                        &snapshot.tokens,
                        client,
                        ui_state,
                        theme,
                        fonts_reg,
                        motion,
                        card_inner_w,
                        &mut out,
                    );
                } else {
                    render_empty_selection(ui, theme);
                }
            });
    });

    out
}

fn render_header(
    ui: &mut Ui,
    client: &GuiClientState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    is_popover: bool,
    out: &mut InspectorOutput,
) {
    if is_popover {
        // Subtle macOS/iOS style top drag grabber
        let (grab_area, grab_resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::drag());
        let pill_rect = Rect::from_center_size(
            pos2(grab_area.center().x, grab_area.min.y + 9.0),
            vec2(34.0, 4.0),
        );
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::same(2), theme.grabber_fill);
        if grab_resp.dragged() {
            out.drag_delta = Some(grab_resp.drag_delta());
        }
        if grab_resp.drag_stopped() {
            out.drag_ended = true;
        }
    }

    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: 14,
            right: 12,
            top: if is_popover { 2 } else { 12 },
            bottom: 6,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // Draggable title region
                let right_buttons_w = 64.0;
                let title_w = (ui.available_width() - right_buttons_w).max(60.0);
                let (title_rect, title_resp) = ui.allocate_exact_size(
                    vec2(title_w, 26.0),
                    if is_popover {
                        Sense::drag()
                    } else {
                        Sense::hover()
                    },
                );
                if is_popover {
                    if title_resp.dragged() {
                        out.drag_delta = Some(title_resp.drag_delta());
                    }
                    if title_resp.drag_stopped() {
                        out.drag_ended = true;
                    }
                }

                if let Some(node) = client.selected_node() {
                    let icon_rect = Rect::from_center_size(
                        pos2(title_rect.min.x + 8.0, title_rect.center().y),
                        Vec2::splat(14.0),
                    );
                    icons::paint_icon(
                        ui.painter(),
                        icon_rect,
                        Icon::for_node_kind(&node.kind),
                        theme.text_secondary,
                    );
                    let font = FontId::new(13.0, FontFamily::Monospace);
                    let galley = ui.fonts(|f| {
                        f.layout_no_wrap(node.id.clone(), font, theme.text_primary)
                    });
                    let clipped = ui
                        .painter()
                        .with_clip_rect(title_rect.intersect(ui.clip_rect()));
                    let pos = pos2(
                        title_rect.min.x + 22.0,
                        title_rect.center().y - galley.size().y * 0.5,
                    );
                    clipped.galley(pos, galley.clone(), theme.text_primary);
                    clipped.galley(
                        pos + vec2(0.4, 0.0),
                        galley,
                        theme::with_alpha_scale(theme.text_primary, 0.55),
                    );
                } else {
                    let font = FontId::new(13.5, FontFamily::Proportional);
                    let galley = ui.fonts(|f| {
                        f.layout_no_wrap("Inspector".to_string(), font, theme.text_primary)
                    });
                    let pos = pos2(
                        title_rect.min.x,
                        title_rect.center().y - galley.size().y * 0.5,
                    );
                    ui.painter().galley(pos, galley, theme.text_primary);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_circle_button(
                        ui,
                        motion,
                        theme,
                        "insp_close",
                        Icon::CloseX,
                        26.0,
                        false,
                        true,
                        "閉じる",
                    )
                    .clicked()
                    {
                        out.close_requested = true;
                    }

                    ui.add_space(4.0);

                    let toggle_icon = if is_popover {
                        Icon::SidebarRight
                    } else {
                        Icon::FloatPanel
                    };
                    let toggle_tip = if is_popover {
                        "サイドパネルに切り替え"
                    } else {
                        "ポップオーバーに切り替え"
                    };
                    if theme::icon_circle_button(
                        ui,
                        motion,
                        theme,
                        "insp_toggle_pres",
                        toggle_icon,
                        26.0,
                        false,
                        true,
                        toggle_tip,
                    )
                    .clicked()
                    {
                        out.toggle_presentation = true;
                    }
                });
            });
        });
}

fn render_hierarchy_and_add_row(
    ui: &mut Ui,
    tree: &RenderNode,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    out: &mut InspectorOutput,
) {
    let mut flat = Vec::new();
    flatten_nodes(tree, &mut flat);

    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: 14,
            right: 14,
            top: 2,
            bottom: 2,
        })
        .show(ui, |ui| {
            let row_w = ui.available_width().max(160.0);
            let has_selected = client.selected_node_id.is_some();
            let add_btn_w = 64.0_f32;
            let strip_gap = 8.0_f32;
            let strip_w = if has_selected {
                (row_w - add_btn_w - strip_gap).max(80.0)
            } else {
                row_w
            };
            let should_scroll_selected = ui_state.scroll_to_selected_chip;
            ui_state.scroll_to_selected_chip = false;

            // Lock hierarchy strip and `+ 追加` to the exact same 26px row rect (`min.y..max.y`)
            // using top_down(Align::Min) so ScrollArea starts at row_rect.min.y with 0.0px shift!
            let row_h = 26.0_f32;
            let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::hover());

            let strip_rect = Rect::from_min_size(row_rect.min, vec2(strip_w, row_h));
            let mut strip_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(strip_rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            strip_ui.set_clip_rect(strip_rect.intersect(ui.clip_rect()));
            egui::ScrollArea::horizontal()
                .id_salt("hierarchy_strip")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(&mut strip_ui, |ui| {
                    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for node in &flat {
                            let is_selected =
                                client.selected_node_id.as_deref() == Some(node.id.as_str());
                            let resp = hierarchy_node_chip(
                                ui,
                                motion,
                                theme,
                                &node.id,
                                &node.kind,
                                is_selected,
                            );
                            if is_selected && should_scroll_selected {
                                resp.scroll_to_me(Some(Align::Center));
                            }
                            if resp.clicked() {
                                let msg = client.select_node(Some(node.id.clone()), None, None);
                                out.messages.push(msg);
                                ui_state.on_selection_changed();
                            }
                        }
                    });
                });

            if has_selected {
                let add_rect = Rect::from_min_size(
                    pos2(row_rect.max.x - add_btn_w, row_rect.min.y),
                    vec2(add_btn_w, row_h),
                );
                let mut add_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(add_rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                add_ui.set_clip_rect(add_rect.intersect(ui.clip_rect()));
                let resp = theme::pill_button_sized(
                    &mut add_ui,
                    motion,
                    theme,
                    "add_prop_btn",
                    "追加",
                    Some(Icon::Plus),
                    ui_state.add_prop_menu_open,
                    true,
                    true,
                    Some(add_btn_w),
                    row_h,
                );
                if resp.clicked() {
                    ui_state.add_prop_menu_open = !ui_state.add_prop_menu_open;
                }
            }
        });
}

fn hierarchy_node_chip(
    ui: &mut Ui,
    motion: &mut MotionStore,
    theme: &ResolvedTheme,
    id: &str,
    kind: &str,
    selected: bool,
) -> egui::Response {
    let fg = if selected {
        theme.on_accent
    } else {
        theme.text_primary
    };
    let font = FontId::new(11.0, FontFamily::Monospace);
    let galley = ui.fonts(|f| f.layout_no_wrap(id.to_string(), font, fg));
    let w = 8.0 + 11.5 + 5.0 + galley.size().x + 8.5;
    let h = 26.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());

    let hover_t = motion.animate(
        &format!("hier_hover:{id}"),
        if resp.hovered() { 1.0 } else { 0.0 },
        SpringSpec::interactive(),
    );

    let fill = if selected {
        theme::lerp_color(theme.accent, theme.accent_hover, hover_t)
    } else {
        theme::lerp_color(theme.card_surface, theme.control_hover, hover_t)
    };

    let cr = CornerRadius::same(8);
    if selected {
        ui.painter()
            .add(Shape::from(theme.pill_shadow().as_shape(rect, cr)));
    }
    ui.painter().rect_filled(rect, cr, fill);

    let icon_rect = Rect::from_center_size(pos2(rect.min.x + 13.5, rect.center().y), Vec2::splat(11.5));
    icons::paint_icon(ui.painter(), icon_rect, Icon::for_node_kind(kind), fg);

    let text_pos = pos2(
        rect.min.x + 24.0,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);

    resp
}

fn render_add_property_drawer(
    ui: &mut Ui,
    node: &RenderNode,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    let existing: HashSet<&str> = node.props.iter().map(|p| p.name.as_str()).collect();
    let candidates: Vec<AddablePropSpec> = addable_props_for_kind(&node.kind)
        .into_iter()
        .filter(|spec| !existing.contains(spec.name))
        .collect();

    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: 12,
            right: 14,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            inspector_card(ui, theme, false, card_inner_w, |ui| {
                if candidates.is_empty() {
                    ui.label(
                        egui::RichText::new("追加可能なプロパティなし")
                            .size(11.5)
                            .color(theme.text_secondary),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for spec in candidates {
                            let resp = theme::pill_button(
                                ui,
                                motion,
                                theme,
                                &format!("add_prop:{}", spec.name),
                                spec.label,
                                Some(Icon::Plus),
                                false,
                                true,
                                true,
                                None,
                            );
                            if resp.clicked() {
                                out.messages.push(ClientMessage::CommitEdit {
                                    ops: vec![RewriteOp::SetNodePropLiteral {
                                        node_id: node.id.clone(),
                                        prop: spec.name.to_string(),
                                        value: spec.default_value,
                                    }],
                                });
                                ui_state.add_prop_menu_open = false;
                            }
                        }
                    });
                }
            });
        });
}

fn render_empty_selection(ui: &mut Ui, theme: &ResolvedTheme) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
        icons::paint_icon(ui.painter(), rect, Icon::Pointer, theme.text_secondary);
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("要素を選択")
                .size(13.0)
                .color(theme.text_secondary),
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn render_selected_node_cards(
    ui: &mut Ui,
    node: &RenderNode,
    tokens: &TokensSnapshot,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts_reg: &FontRegistry,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    let ordered = prioritized_props(node);
    if ordered.is_empty() {
        inspector_card(ui, theme, false, card_inner_w, |ui| {
            ui.label(
                egui::RichText::new("プロパティなし")
                    .size(12.0)
                    .color(theme.text_secondary),
            );
        });
        ui.add_space(10.0);
    } else {
        for prop in &ordered {
            let focused = client.selected_property.as_deref() == Some(prop.name.as_str());
            inspector_card(ui, theme, focused, card_inner_w, |ui| {
                render_property_card_inner(
                    ui,
                    node,
                    prop,
                    tokens,
                    client,
                    ui_state,
                    theme,
                    fonts_reg,
                    motion,
                    card_inner_w,
                    out,
                );
            });
            ui.add_space(10.0);
        }
    }

    // Node-level AI Request Card
    inspector_card(ui, theme, false, card_inner_w, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (ic_rect, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
            icons::paint_icon(ui.painter(), ic_rect, Icon::Sparkles, theme.text_secondary);
            ui.label(
                egui::RichText::new("AIに依頼")
                    .size(12.5)
                    .color(theme.text_secondary),
            );
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let gap = 6.0;
            let send_btn_w = 52.0;
            let input_w = (card_inner_w - send_btn_w - gap).max(80.0);
            ui.spacing_mut().item_spacing.x = gap;
            let resp = theme::borderless_text_input(
                ui,
                theme,
                &mut ui_state.node_ai_note,
                "変更内容を入力",
                input_w,
                false,
            );
            let submit_enter =
                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let trimmed = ui_state.node_ai_note.trim().to_string();
            let can_send = !trimmed.is_empty();
            let send_clicked = theme::pill_button(
                ui,
                motion,
                theme,
                "node_ai_send",
                "送信",
                None,
                can_send,
                can_send,
                false,
                Some(send_btn_w),
            )
            .clicked();
            if (submit_enter || send_clicked) && can_send {
                let msg = client.select_node(Some(node.id.clone()), None, Some(trimmed));
                out.messages.push(msg);
                client.show_toast("AIへ依頼を送信しました");
                ui_state.node_ai_note.clear();
            }
        });
    });
}

fn inspector_card(
    ui: &mut Ui,
    theme: &ResolvedTheme,
    elevated: bool,
    card_inner_w: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let mut shadow = theme.card_shadow();
    if elevated {
        shadow.blur = 12;
        shadow.color = Color32::from_black_alpha(if theme.is_dark { 82 } else { 28 });
    }
    egui::Frame::NONE
        .fill(theme.card_surface)
        .corner_radius(CornerRadius::same(12))
        .shadow(shadow)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(card_inner_w);
            ui.set_max_width(card_inner_w);
            add_contents(ui);
        });
}

#[allow(clippy::too_many_arguments)]
fn render_property_card_inner(
    ui: &mut Ui,
    node: &RenderNode,
    prop: &ResolvedProp,
    tokens: &TokensSnapshot,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts_reg: &FontRegistry,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    // Card Header: Property Title + Provenance Status-Dot Pill + Optional Remove Trash Button
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(prop_display_title(&prop.name))
                .size(13.0)
                .color(theme.text_primary),
        );
        ui.add_space(4.0);
        match &prop.provenance {
            PropProvenance::Literal { .. } => {
                theme::status_dot_pill(ui, theme, theme.status_green, "直接値", false);
            }
            PropProvenance::Token { token_name, .. } => {
                theme::status_dot_pill(ui, theme, theme.accent, token_name, true);
            }
            PropProvenance::Expression { .. } => {
                theme::status_dot_pill(ui, theme, theme.status_orange, "式", false);
            }
        }

        if can_remove_prop(&node.kind, &prop.name) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_circle_button(
                    ui,
                    motion,
                    theme,
                    &format!("del:{}:{}", node.id, prop.name),
                    Icon::Trash,
                    24.0,
                    false,
                    true,
                    "プロパティを削除",
                )
                .clicked()
                {
                    out.messages.push(ClientMessage::CommitEdit {
                        ops: vec![RewriteOp::RemoveNodeProp {
                            node_id: node.id.clone(),
                            prop: prop.name.clone(),
                        }],
                    });
                }
            });
        }
    });

    ui.add_space(10.0);

    let effective = client.effective_value(&node.id, prop);

    match &prop.provenance {
        PropProvenance::Literal { .. } => {
            render_literal_editor(
                ui,
                node,
                prop,
                &effective,
                tokens,
                client,
                ui_state,
                theme,
                fonts_reg,
                motion,
                card_inner_w,
                out,
            );
        }
        PropProvenance::Token {
            category,
            token_name,
            ..
        } => {
            render_token_editor(
                ui,
                node,
                prop,
                &effective,
                category,
                token_name,
                tokens,
                client,
                ui_state,
                theme,
                motion,
                card_inner_w,
                out,
            );
        }
        PropProvenance::Expression { source } => {
            render_expression_editor(
                ui,
                node,
                prop,
                source,
                client,
                ui_state,
                theme,
                motion,
                card_inner_w,
                out,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_literal_editor(
    ui: &mut Ui,
    node: &RenderNode,
    prop: &ResolvedProp,
    effective: &ResolvedPropValue,
    tokens: &TokensSnapshot,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts_reg: &FontRegistry,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    match prop.name.as_str() {
        "font" => render_font_editor(
            ui,
            &node.id,
            &prop.name,
            effective,
            client,
            ui_state,
            theme,
            fonts_reg,
            motion,
            card_inner_w,
            out,
        ),
        "weight" => render_weight_editor(
            ui,
            &node.id,
            &prop.name,
            effective,
            client,
            theme,
            motion,
            card_inner_w,
            out,
        ),
        "bg" | "color" => render_literal_color_editor(
            ui,
            &node.id,
            &prop.name,
            effective,
            tokens,
            client,
            ui_state,
            theme,
            motion,
            card_inner_w,
            out,
        ),
        "size" | "padding" | "margin" | "gap" | "radius" | "width" | "height" => render_numeric_editor(
            ui,
            &node.id,
            prop,
            effective,
            tokens,
            client,
            ui_state,
            theme,
            motion,
            card_inner_w,
            out,
        ),
        "align" => render_keyword_pills(
            ui,
            &node.id,
            &prop.name,
            effective,
            align_options(&node.kind),
            client,
            theme,
            motion,
            out,
        ),
        _ => match effective {
            ResolvedPropValue::String { value } => {
                render_literal_string_editor(
                    ui,
                    &node.id,
                    &prop.name,
                    value,
                    client,
                    ui_state,
                    theme,
                    motion,
                    card_inner_w,
                    out,
                );
            }
            ResolvedPropValue::Number { .. } | ResolvedPropValue::Percent { .. } => render_numeric_editor(
                ui,
                &node.id,
                prop,
                effective,
                tokens,
                client,
                ui_state,
                theme,
                motion,
                card_inner_w,
                out,
            ),
            ResolvedPropValue::Bool { value } => {
                let mut current = *value;
                let clicked = theme::segmented_control(
                    ui,
                    motion,
                    theme,
                    &format!("bool:{}:{}", node.id, prop.name),
                    &["オフ", "オン"],
                    usize::from(current),
                    28.0,
                    12.0,
                    false,
                    SegmentStyle::Accent,
                );
                if let Some(idx) = clicked {
                    current = idx == 1;
                    client.set_live_node_override(
                        &node.id,
                        &prop.name,
                        ResolvedPropValue::Bool { value: current },
                    );
                    out.messages.push(ClientMessage::CommitEdit {
                        ops: vec![RewriteOp::SetNodePropLiteral {
                            node_id: node.id.clone(),
                            prop: prop.name.clone(),
                            value: LiteralValue::Bool(current),
                        }],
                    });
                }
            }
            ResolvedPropValue::Color { .. } => render_literal_color_editor(
                ui,
                &node.id,
                &prop.name,
                effective,
                tokens,
                client,
                ui_state,
                theme,
                motion,
                card_inner_w,
                out,
            ),
            ResolvedPropValue::Keyword { value } => {
                let kw = fonts::normalize_keyword(value).to_string();
                render_keyword_pills(
                    ui,
                    &node.id,
                    &prop.name,
                    effective,
                    &[kw.as_str()],
                    client,
                    theme,
                    motion,
                    out,
                );
            }
            ResolvedPropValue::Action { name } | ResolvedPropValue::StateBind { state_name: name, .. } => {
                ui.label(
                    egui::RichText::new(name)
                        .family(FontFamily::Monospace)
                        .size(12.0)
                        .color(theme.text_primary),
                );
            }
        },
    }
}

// MARK: - First-Class Font Property Editor

#[allow(clippy::too_many_arguments)]
fn render_font_editor(
    ui: &mut Ui,
    node_id: &str,
    prop_name: &str,
    effective: &ResolvedPropValue,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts_reg: &FontRegistry,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    const PRESETS: [(&str, &str); 4] = [
        ("system", "System"),
        ("rounded", "Rounded"),
        ("serif", "Serif"),
        ("mono", "Mono"),
    ];

    let active_preset = match effective {
        ResolvedPropValue::Keyword { value } => Some(fonts::canonical_preset_design(value)),
        _ => None,
    };
    let active_custom = match effective {
        ResolvedPropValue::String { value } => {
            let t = value.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        _ => None,
    };

    let key = format!("{node_id}:{prop_name}");

    if let Some(preset_kw) = active_preset {
        let sel_idx = PRESETS
            .iter()
            .position(|(k, _)| *k == preset_kw)
            .unwrap_or(0);
        let labels = ["System", "Rounded", "Serif", "Mono"];
        if let Some(new_idx) = theme::segmented_control(
            ui,
            motion,
            theme,
            &format!("font_seg:{key}"),
            &labels,
            sel_idx,
            30.0,
            11.5,
            false,
            SegmentStyle::Accent,
        ) {
            let chosen = PRESETS[new_idx].0;
            ui_state.custom_font_drafts.insert(key.clone(), String::new());
            ui_state.font_menu_open_key = None;
            client.set_live_node_override(
                node_id,
                prop_name,
                ResolvedPropValue::Keyword {
                    value: chosen.to_string(),
                },
            );
            out.messages.push(ClientMessage::CommitEdit {
                ops: vec![RewriteOp::SetNodePropLiteral {
                    node_id: node_id.to_string(),
                    prop: prop_name.to_string(),
                    value: LiteralValue::Keyword(chosen.to_string()),
                }],
            });
        }
    } else {
        // When a custom font is active, render 4 neutral preset buttons summing strictly to card_inner_w.
        ui.horizontal(|ui| {
            let gap = 5.0;
            let btn_w = ((card_inner_w - gap * 3.0) / 4.0).floor().max(40.0);
            ui.spacing_mut().item_spacing.x = gap;
            for (kw, label) in PRESETS {
                if theme::pill_button(
                    ui,
                    motion,
                    theme,
                    &format!("font_preset:{key}:{kw}"),
                    label,
                    None,
                    false,
                    true,
                    false,
                    Some(btn_w),
                )
                .clicked()
                {
                    ui_state.custom_font_drafts.insert(key.clone(), String::new());
                    ui_state.font_menu_open_key = None;
                    client.set_live_node_override(
                        node_id,
                        prop_name,
                        ResolvedPropValue::Keyword {
                            value: kw.to_string(),
                        },
                    );
                    out.messages.push(ClientMessage::CommitEdit {
                        ops: vec![RewriteOp::SetNodePropLiteral {
                            node_id: node_id.to_string(),
                            prop: prop_name.to_string(),
                            value: LiteralValue::Keyword(kw.to_string()),
                        }],
                    });
                }
            }
        });
    }

    ui.add_space(7.0);

    // Custom font picker dropdown button + direct custom font name text input
    let draft = ui_state
        .custom_font_drafts
        .entry(key.clone())
        .or_insert_with(|| active_custom.clone().unwrap_or_default());

    let menu_open = ui_state.font_menu_open_key.as_deref() == Some(key.as_str());
    let mut toggle_menu = false;
    let mut commit_custom: Option<String> = None;

    ui.horizontal(|ui| {
        let gap = 6.0;
        let btn_label = active_custom.as_deref().unwrap_or("カスタム");
        let custom_btn_w = 94.0_f32.min(card_inner_w * 0.42);
        let input_w = (card_inner_w - custom_btn_w - gap).max(80.0);
        ui.spacing_mut().item_spacing.x = gap;

        if theme::pill_button(
            ui,
            motion,
            theme,
            &format!("font_custom_menu:{key}"),
            btn_label,
            Some(Icon::ChevronUpDown),
            active_custom.is_some(),
            true,
            false,
            Some(custom_btn_w),
        )
        .clicked()
        {
            toggle_menu = true;
        }

        let resp = theme::borderless_text_input(ui, theme, draft, "フォント名", input_w, false);
        if !resp.has_focus() && !resp.lost_focus() {
            let expected = active_custom.as_deref().unwrap_or("");
            if draft.as_str() != expected {
                *draft = expected.to_string();
            }
        }
        if resp.lost_focus() {
            let trimmed = draft.trim().to_string();
            if !trimmed.is_empty() && active_custom.as_deref() != Some(trimmed.as_str()) {
                commit_custom = Some(trimmed);
            } else {
                *draft = active_custom.clone().unwrap_or_default();
            }
        }
    });

    if toggle_menu {
        ui_state.font_menu_open_key = if menu_open { None } else { Some(key.clone()) };
    }

    // Inline borderless curated + discovered font picker drawer
    if ui_state.font_menu_open_key.as_deref() == Some(key.as_str()) {
        ui.add_space(6.0);
        let drawer_inner_w = (card_inner_w - 16.0).max(120.0);
        egui::Frame::NONE
            .fill(theme.recessed_fill)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_width(drawer_inner_w);
                ui.set_max_width(drawer_inner_w);
                egui::ScrollArea::vertical()
                    .id_salt(("font_picker_list", &key))
                    .max_height(150.0)
                    .show(ui, |ui| {
                        let mut choices: Vec<String> = CURATED_CUSTOM_FONTS
                            .iter()
                            .map(|s| (*s).to_string())
                            .collect();
                        for f in fonts_reg.discovered_system_fonts().iter().take(48) {
                            if !choices.iter().any(|c| c.eq_ignore_ascii_case(f)) {
                                choices.push(f.clone());
                            }
                        }

                        for font_name in choices {
                            let selected = active_custom.as_deref() == Some(font_name.as_str());
                            let resp = theme::pill_button(
                                ui,
                                motion,
                                theme,
                                &format!("font_pick:{key}:{font_name}"),
                                &font_name,
                                selected.then_some(Icon::Check),
                                selected,
                                true,
                                false,
                                Some((drawer_inner_w - 6.0).max(100.0)),
                            );
                            if resp.clicked() {
                                commit_custom = Some(font_name);
                                ui_state.font_menu_open_key = None;
                            }
                            ui.add_space(3.0);
                        }
                    });
            });
    }

    if let Some(chosen_name) = commit_custom {
        ui_state
            .custom_font_drafts
            .insert(key, chosen_name.clone());
        client.set_live_node_override(
            node_id,
            prop_name,
            ResolvedPropValue::String {
                value: chosen_name.clone(),
            },
        );
        out.messages.push(ClientMessage::CommitEdit {
            ops: vec![RewriteOp::SetNodePropLiteral {
                node_id: node_id.to_string(),
                prop: prop_name.to_string(),
                value: LiteralValue::Str(chosen_name),
            }],
        });
    }
}

// MARK: - First-Class Weight Property Editor

#[allow(clippy::too_many_arguments)]
fn render_weight_editor(
    ui: &mut Ui,
    node_id: &str,
    prop_name: &str,
    effective: &ResolvedPropValue,
    client: &mut GuiClientState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    let current = match effective {
        ResolvedPropValue::Keyword { value } => {
            RefinelWeight::from_keyword(Some(value), RefinelWeight::Regular)
        }
        _ => RefinelWeight::Regular,
    };

    let mut steps: Vec<RefinelWeight> = RefinelWeight::PRIMARY_SIX.to_vec();
    if !steps.contains(&current) {
        steps.push(current);
    }
    let current_idx = steps.iter().position(|w| *w == current).unwrap_or(1);
    let mut slider_val = current_idx as f64;

    let (changed, stopped) = ui
        .allocate_ui(vec2(card_inner_w, 24.0), |ui| {
            theme::swiftui_slider(
                ui,
                motion,
                theme,
                &format!("weight:{node_id}:{prop_name}"),
                &mut slider_val,
                0.0,
                (steps.len() - 1) as f64,
                1.0,
            )
        })
        .inner;

    if changed {
        let idx = (slider_val.round() as usize).min(steps.len() - 1);
        let chosen = steps[idx];
        client.set_live_node_override(
            node_id,
            prop_name,
            ResolvedPropValue::Keyword {
                value: chosen.keyword().to_string(),
            },
        );
    }
    if stopped {
        let idx = (slider_val.round() as usize).min(steps.len() - 1);
        let chosen = steps[idx];
        out.messages.push(ClientMessage::CommitEdit {
            ops: vec![RewriteOp::SetNodePropLiteral {
                node_id: node_id.to_string(),
                prop: prop_name.to_string(),
                value: LiteralValue::Keyword(chosen.keyword().to_string()),
            }],
        });
    }

    ui.add_space(6.0);

    // Compact 3-column grid for instant weight taps (strictly bounded to card_inner_w)
    let cols = 3;
    let gap = 6.0;
    let cell_w = ((card_inner_w - gap * (cols - 1) as f32) / cols as f32).floor().max(48.0);
    for (row_idx, row) in steps.chunks(cols).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &w in row {
                let is_sel = w == current;
                if theme::pill_button(
                    ui,
                    motion,
                    theme,
                    &format!("w_pill:{node_id}:{}", w.keyword()),
                    w.label(),
                    None,
                    is_sel,
                    true,
                    false,
                    Some(cell_w),
                )
                .clicked()
                {
                    client.set_live_node_override(
                        node_id,
                        prop_name,
                        ResolvedPropValue::Keyword {
                            value: w.keyword().to_string(),
                        },
                    );
                    out.messages.push(ClientMessage::CommitEdit {
                        ops: vec![RewriteOp::SetNodePropLiteral {
                            node_id: node_id.to_string(),
                            prop: prop_name.to_string(),
                            value: LiteralValue::Keyword(w.keyword().to_string()),
                        }],
                    });
                }
            }
        });
        if (row_idx + 1) * cols < steps.len() {
            ui.add_space(5.0);
        }
    }
}

// MARK: - Numeric Property Editor (SwiftUI Slider + Direct Numeric Input)

#[allow(clippy::too_many_arguments)]
fn render_numeric_editor(
    ui: &mut Ui,
    node_id: &str,
    prop: &ResolvedProp,
    effective: &ResolvedPropValue,
    tokens: &TokensSnapshot,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    let (min_v, max_v) = slider_range(&prop.name);
    let current = match effective {
        ResolvedPropValue::Number { value } => *value,
        _ => 0.0,
    };
    let mut slider_val = current.clamp(min_v, max_v);
    let key = format!("{node_id}:{}", prop.name);

    let mut commit_num: Option<f64> = None;

    ui.horizontal(|ui| {
        let gap = 8.0;
        let num_box_w = 68.0_f32;
        let slider_w = (card_inner_w - num_box_w - gap).max(70.0);
        ui.spacing_mut().item_spacing.x = gap;

        let (changed, stopped) = ui
            .allocate_ui(vec2(slider_w, 26.0), |ui| {
                theme::swiftui_slider(
                    ui,
                    motion,
                    theme,
                    &format!("num:{key}"),
                    &mut slider_val,
                    min_v,
                    max_v,
                    1.0,
                )
            })
            .inner;

        if changed {
            let rounded = slider_val.round();
            client.set_live_node_override(
                node_id,
                &prop.name,
                ResolvedPropValue::Number { value: rounded },
            );
            ui_state
                .numeric_drafts
                .insert(key.clone(), format_number(rounded));
        }
        if stopped {
            commit_num = Some(slider_val.round());
        }

        let draft = ui_state
            .numeric_drafts
            .entry(key.clone())
            .or_insert_with(|| format_number(current));

        let (box_rect, _) = ui.allocate_exact_size(vec2(num_box_w, 26.0), Sense::hover());
        ui.painter()
            .rect_filled(box_rect, CornerRadius::same(7), theme.recessed_fill);

        let inner = box_rect.shrink2(vec2(7.0, 2.0));
        let mut inner_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::left_to_right(Align::Center)),
        );
        inner_ui.set_clip_rect(inner.intersect(ui.clip_rect()));
        inner_ui.spacing_mut().item_spacing.x = 3.0;
        let resp = inner_ui.add(
            egui::TextEdit::singleline(draft)
                .id(inner_ui.id().with(("num_input", &key)))
                .frame(false)
                .background_color(Color32::TRANSPARENT)
                .font(FontId::new(11.5, FontFamily::Monospace))
                .text_color(theme.text_primary)
                .horizontal_align(Align::Max)
                .desired_width(34.0)
                .min_size(vec2(34.0, 18.0)),
        );
        if !resp.has_focus() && !changed {
            let synced = format_number(current);
            if *draft != synced {
                *draft = synced;
            }
        }
        if resp.lost_focus() {
            if let Ok(parsed) = draft.trim().parse::<f64>() {
                let (lo, hi) = if prop.name == "size" {
                    (1.0, 240.0)
                } else {
                    (0.0, 1200.0)
                };
                let clamped = parsed.clamp(lo, hi);
                if (clamped - current).abs() > 0.001 {
                    client.set_live_node_override(
                        node_id,
                        &prop.name,
                        ResolvedPropValue::Number { value: clamped },
                    );
                    commit_num = Some(clamped);
                }
                *draft = format_number(clamped);
            } else {
                *draft = format_number(current);
            }
        }
        inner_ui.label(
            egui::RichText::new("pt")
                .size(10.5)
                .color(theme.text_secondary),
        );
    });

    if let Some(final_val) = commit_num {
        let lit = if (final_val - final_val.round()).abs() < 1e-6 {
            LiteralValue::Int(final_val.round() as i64)
        } else {
            LiteralValue::Float(final_val)
        };
        out.messages.push(ClientMessage::CommitEdit {
            ops: vec![RewriteOp::SetNodePropLiteral {
                node_id: node_id.to_string(),
                prop: prop.name.clone(),
                value: lit,
            }],
        });
    }

    // Optional quick token binding strip
    if let Some(cat) = suggested_token_category(&prop.name, tokens) {
        ui.add_space(7.0);
        render_token_picker_strip(ui, node_id, &prop.name, cat, None, tokens, theme, motion, out);
    }
}

// MARK: - Literal Color Editor + Interactive Borderless HSV Picker

#[allow(clippy::too_many_arguments)]
fn render_literal_color_editor(
    ui: &mut Ui,
    node_id: &str,
    prop_name: &str,
    effective: &ResolvedPropValue,
    tokens: &TokensSnapshot,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    if !tokens.colors.is_empty() {
        render_token_picker_strip(
            ui,
            node_id,
            prop_name,
            TokenCategory::Color,
            None,
            tokens,
            theme,
            motion,
            out,
        );
        ui.add_space(8.0);
    }

    let current_hex = extract_hex(effective, theme.is_dark).unwrap_or("#2563EB").to_string();
    let picker_key = format!("lit_color:{node_id}:{prop_name}");
    let debounce_key = format!("node:{node_id}:{prop_name}");

    if let Some((new_hex, commit_now)) = render_inline_color_picker(
        ui,
        &picker_key,
        "カスタム",
        &current_hex,
        ui_state,
        theme,
        motion,
        card_inner_w,
    ) {
        client.set_live_node_override(
            node_id,
            prop_name,
            ResolvedPropValue::Color {
                light: new_hex.clone(),
                dark: new_hex.clone(),
            },
        );
        let ops = vec![RewriteOp::SetNodePropLiteral {
            node_id: node_id.to_string(),
            prop: prop_name.to_string(),
            value: LiteralValue::Str(new_hex),
        }];
        if commit_now {
            let _ = client.flush_debounced_commit(&debounce_key);
            out.messages.push(ClientMessage::CommitEdit { ops });
        } else {
            client.schedule_debounced_commit(&debounce_key, 350, ops);
        }
    }
}

/// Interactive borderless HSV color picker with swatch trigger row, SV gradient mesh,
/// rainbow Hue bar, and hex input. Returns `Some((hex, commit_immediately))` on change/release.
#[allow(clippy::too_many_arguments)]
fn render_inline_color_picker(
    ui: &mut Ui,
    picker_key: &str,
    label: &str,
    current_hex: &str,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
) -> Option<(String, bool)> {
    let current_color = theme::parse_hex_color(current_hex).unwrap_or(theme.accent);
    let is_expanded = ui_state.expanded_color_pickers.contains(picker_key);

    // Compact recessed trigger row strictly sized to card_inner_w
    let mut toggle = false;
    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(card_inner_w, 32.0), Sense::click());
    let hover_t = motion.animate(
        &format!("swatch_row_h:{picker_key}"),
        if row_resp.hovered() { 1.0 } else { 0.0 },
        SpringSpec::interactive(),
    );
    let bg = theme::lerp_color(theme.recessed_fill, theme.control_fill, hover_t * 0.5);
    ui.painter()
        .rect_filled(row_rect, CornerRadius::same(8), bg);
    if row_resp.clicked() {
        toggle = true;
    }

    let inner = row_rect.shrink2(vec2(10.0, 4.0));
    let mut inner_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    inner_ui.set_clip_rect(inner.intersect(ui.clip_rect()));
    inner_ui.label(
        egui::RichText::new(label)
            .size(11.5)
            .color(theme.text_secondary),
    );
    inner_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        // Clickable elevated circular color swatch (ZERO border stroke!)
        let (sw_rect, sw_resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
        let scale = motion.animate(
            &format!("swatch_s:{picker_key}"),
            if sw_resp.hovered() || row_resp.hovered() {
                1.07
            } else {
                1.0
            },
            SpringSpec::interactive(),
        );
        let r = 8.5 * scale;
        let shadow_rect = Rect::from_center_size(sw_rect.center(), Vec2::splat(r * 2.0));
        ui.painter().add(Shape::from(
            theme
                .knob_shadow()
                .as_shape(shadow_rect, CornerRadius::same(r.ceil() as u8)),
        ));
        ui.painter()
            .circle_filled(sw_rect.center(), r, current_color);
        if sw_resp.clicked() {
            toggle = true;
        }

        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(current_hex)
                .family(FontFamily::Monospace)
                .size(11.5)
                .color(theme.text_badge),
        );
    });

    if toggle {
        if is_expanded {
            ui_state.expanded_color_pickers.remove(picker_key);
        } else {
            ui_state.expanded_color_pickers.insert(picker_key.to_string());
            ui_state.color_last_synced_hex.remove(picker_key);
            ui_state.sync_color_picker_external(picker_key, current_hex, current_color);
        }
    }

    if !ui_state.expanded_color_pickers.contains(picker_key) {
        return None;
    }

    ui_state.sync_color_picker_external(picker_key, current_hex, current_color);

    ui.add_space(7.0);

    let hsv = *ui_state
        .hsv_cache
        .entry(picker_key.to_string())
        .or_insert_with(|| theme::rgb_to_hsv(current_color));
    let (mut h, mut s, mut v) = hsv;
    let mut changed = false;
    let mut commit_now = false;

    // 1) Smooth 2D Saturation / Value plane (borderless Mesh)
    let sv_w = card_inner_w.max(120.0);
    let sv_h = 112.0;
    let (sv_rect, sv_resp) = ui.allocate_exact_size(vec2(sv_w, sv_h), Sense::click_and_drag());
    paint_sv_mesh(ui.painter(), sv_rect, h);

    if (sv_resp.dragged() || sv_resp.clicked())
        && let Some(pos) = sv_resp.interact_pointer_pos()
    {
        s = ((pos.x - sv_rect.min.x) / sv_rect.width()).clamp(0.0, 1.0);
        v = (1.0 - (pos.y - sv_rect.min.y) / sv_rect.height()).clamp(0.0, 1.0);
        changed = true;
    }
    if sv_resp.drag_stopped() || (sv_resp.clicked() && !sv_resp.dragged()) {
        commit_now = true;
    }

    // Concentric filled circular selector thumb (ZERO border stroke!)
    let sv_thumb = pos2(
        sv_rect.min.x + s * sv_rect.width(),
        sv_rect.min.y + (1.0 - v) * sv_rect.height(),
    );
    let preview_rgb = theme::hsv_to_rgb(h, s, v, 255);
    let sv_knob_rect = Rect::from_center_size(sv_thumb, Vec2::splat(16.0));
    ui.painter().add(Shape::from(
        theme
            .knob_shadow()
            .as_shape(sv_knob_rect, CornerRadius::same(8)),
    ));
    ui.painter().circle_filled(sv_thumb, 7.5, Color32::WHITE);
    ui.painter().circle_filled(sv_thumb, 5.0, preview_rgb);

    ui.add_space(8.0);

    // 2) Smooth horizontal Hue spectrum bar (borderless Mesh)
    let (hue_rect, hue_resp) = ui.allocate_exact_size(vec2(sv_w, 16.0), Sense::click_and_drag());
    paint_hue_mesh(ui.painter(), hue_rect);

    if (hue_resp.dragged() || hue_resp.clicked())
        && let Some(pos) = hue_resp.interact_pointer_pos()
    {
        h = ((pos.x - hue_rect.min.x) / hue_rect.width()).clamp(0.0, 0.9999);
        changed = true;
    }
    if hue_resp.drag_stopped() || (hue_resp.clicked() && !hue_resp.dragged()) {
        commit_now = true;
    }

    let hue_thumb = pos2(hue_rect.min.x + h * hue_rect.width(), hue_rect.center().y);
    let hue_color = theme::hsv_to_rgb(h, 1.0, 1.0, 255);
    let hue_knob_rect = Rect::from_center_size(hue_thumb, Vec2::splat(18.0));
    ui.painter().add(Shape::from(
        theme
            .knob_shadow()
            .as_shape(hue_knob_rect, CornerRadius::same(9)),
    ));
    ui.painter().circle_filled(hue_thumb, 8.5, Color32::WHITE);
    ui.painter().circle_filled(hue_thumb, 5.5, hue_color);

    ui.add_space(7.0);

    // 3) Direct Hex Input
    let hex_draft = ui_state
        .hex_drafts
        .entry(picker_key.to_string())
        .or_insert_with(|| current_hex.to_string());

    if changed {
        let new_rgb = theme::hsv_to_rgb(h, s, v, 255);
        let new_hex = theme::color_to_hex(new_rgb);
        *hex_draft = new_hex.clone();
        ui_state.hsv_cache.insert(picker_key.to_string(), (h, s, v));
        ui_state
            .color_last_synced_hex
            .insert(picker_key.to_string(), new_hex.clone());
        return Some((new_hex, commit_now));
    }

    let hex_resp = theme::borderless_text_input(ui, theme, hex_draft, "#2563EB", sv_w, true);
    if !hex_resp.has_focus()
        && !hex_resp.lost_focus()
        && !hex_draft.eq_ignore_ascii_case(current_hex)
    {
        *hex_draft = current_hex.to_string();
    }
    if hex_resp.lost_focus() {
        if let Some(parsed) = theme::parse_hex_color(hex_draft) {
            let normalized = theme::color_to_hex(parsed);
            *hex_draft = normalized.clone();
            ui_state
                .hsv_cache
                .insert(picker_key.to_string(), theme::rgb_to_hsv(parsed));
            ui_state
                .color_last_synced_hex
                .insert(picker_key.to_string(), normalized.clone());
            if !normalized.eq_ignore_ascii_case(current_hex) {
                return Some((normalized, true));
            }
        } else {
            *hex_draft = current_hex.to_string();
        }
    }

    if commit_now {
        let new_rgb = theme::hsv_to_rgb(h, s, v, 255);
        return Some((theme::color_to_hex(new_rgb), true));
    }

    None
}

fn paint_sv_mesh(painter: &egui::Painter, rect: Rect, hue: f32) {
    let cols = 16usize;
    let rows = 12usize;
    let mut mesh = Mesh::default();
    for r in 0..=rows {
        let v = 1.0 - (r as f32 / rows as f32);
        let y = rect.min.y + (r as f32 / rows as f32) * rect.height();
        for c in 0..=cols {
            let s = c as f32 / cols as f32;
            let x = rect.min.x + s * rect.width();
            let col = theme::hsv_to_rgb(hue, s, v, 255);
            mesh.colored_vertex(pos2(x, y), col);
        }
    }
    let stride = (cols + 1) as u32;
    for r in 0..rows as u32 {
        for c in 0..cols as u32 {
            let tl = r * stride + c;
            let tr = tl + 1;
            let bl = (r + 1) * stride + c;
            let br = bl + 1;
            mesh.add_triangle(tl, tr, br);
            mesh.add_triangle(tl, br, bl);
        }
    }
    painter.add(Shape::mesh(mesh));
}

fn paint_hue_mesh(painter: &egui::Painter, rect: Rect) {
    let stops = 24usize;
    let mut mesh = Mesh::default();
    let bar = Rect::from_min_max(
        pos2(rect.min.x, rect.center().y - 5.0),
        pos2(rect.max.x, rect.center().y + 5.0),
    );
    for i in 0..=stops {
        let t = i as f32 / stops as f32;
        let x = bar.min.x + t * bar.width();
        let col = theme::hsv_to_rgb(t * 0.999, 1.0, 1.0, 255);
        mesh.colored_vertex(pos2(x, bar.min.y), col);
        mesh.colored_vertex(pos2(x, bar.max.y), col);
    }
    for i in 0..stops as u32 {
        let i0 = i * 2;
        mesh.add_triangle(i0, i0 + 2, i0 + 3);
        mesh.add_triangle(i0, i0 + 3, i0 + 1);
    }
    painter.add(Shape::mesh(mesh));
}

// MARK: - Literal String & Keyword Editors

#[allow(clippy::too_many_arguments)]
fn render_literal_string_editor(
    ui: &mut Ui,
    node_id: &str,
    prop_name: &str,
    current: &str,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    let key = format!("{node_id}:{prop_name}");
    let draft = ui_state
        .text_drafts
        .entry(key.clone())
        .or_insert_with(|| current.to_string());

    let prev = draft.clone();
    let mut commit = false;

    ui.horizontal(|ui| {
        let gap = 6.0;
        let btn_w = 52.0;
        let input_w = (card_inner_w - btn_w - gap).max(80.0);
        ui.spacing_mut().item_spacing.x = gap;
        let resp = theme::borderless_text_input(ui, theme, draft, "テキスト", input_w, false);
        if *draft != prev {
            client.set_live_node_override(
                node_id,
                prop_name,
                ResolvedPropValue::String {
                    value: draft.clone(),
                },
            );
        } else if !resp.has_focus() && !resp.lost_focus() && draft.as_str() != current {
            *draft = current.to_string();
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            commit = true;
        }
        if theme::pill_button(
            ui,
            motion,
            theme,
            &format!("str_apply:{key}"),
            "適用",
            None,
            false,
            true,
            false,
            Some(btn_w),
        )
        .clicked()
        {
            commit = true;
        }
    });

    if commit {
        out.messages.push(ClientMessage::CommitEdit {
            ops: vec![RewriteOp::SetNodePropLiteral {
                node_id: node_id.to_string(),
                prop: prop_name.to_string(),
                value: LiteralValue::Str(draft.clone()),
            }],
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_keyword_pills(
    ui: &mut Ui,
    node_id: &str,
    prop_name: &str,
    effective: &ResolvedPropValue,
    options: &[&str],
    client: &mut GuiClientState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    out: &mut InspectorOutput,
) {
    let current = match effective {
        ResolvedPropValue::Keyword { value } => fonts::normalize_keyword(value).to_string(),
        _ => options.first().copied().unwrap_or("center").to_string(),
    };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        for &opt in options {
            let is_sel = opt.eq_ignore_ascii_case(&current);
            if theme::pill_button(
                ui,
                motion,
                theme,
                &format!("kw:{node_id}:{prop_name}:{opt}"),
                opt,
                None,
                is_sel,
                true,
                false,
                None,
            )
            .clicked()
            {
                client.set_live_node_override(
                    node_id,
                    prop_name,
                    ResolvedPropValue::Keyword {
                        value: opt.to_string(),
                    },
                );
                out.messages.push(ClientMessage::CommitEdit {
                    ops: vec![RewriteOp::SetNodePropLiteral {
                        node_id: node_id.to_string(),
                        prop: prop_name.to_string(),
                        value: LiteralValue::Keyword(opt.to_string()),
                    }],
                });
            }
        }
    });
}

// MARK: - Provenance-Aware 3-Way Token Editor

#[allow(clippy::too_many_arguments)]
fn render_token_editor(
    ui: &mut Ui,
    node: &RenderNode,
    prop: &ResolvedProp,
    effective: &ResolvedPropValue,
    category: &str,
    token_name: &str,
    tokens: &TokensSnapshot,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    let is_color = category == "color";
    let mode_key = format!("tok_mode:{}:{}", node.id, prop.name);
    let current_mode = *ui_state
        .token_modes
        .entry(mode_key.clone())
        .or_insert(TokenEditMode::EditToken);

    let labels = if is_color {
        ["テーマ色を変更", "この要素だけ変更", "AIに任せる"]
    } else {
        ["トークンを変更", "この要素だけ変更", "AIに任せる"]
    };

    if let Some(new_idx) = ui
        .allocate_ui(vec2(card_inner_w, 29.0), |ui| {
            theme::segmented_control(
                ui,
                motion,
                theme,
                &format!("tok_seg:{mode_key}"),
                &labels,
                current_mode.index(),
                29.0,
                10.5,
                false,
                SegmentStyle::Elevated,
            )
        })
        .inner
    {
        ui_state
            .token_modes
            .insert(mode_key.clone(), TokenEditMode::from_index(new_idx));
    }

    ui.add_space(9.0);

    let active_mode = *ui_state
        .token_modes
        .get(&mode_key)
        .unwrap_or(&TokenEditMode::EditToken);

    match active_mode {
        TokenEditMode::EditToken => {
            if is_color {
                let pair = client
                    .effective_color_token(token_name)
                    .unwrap_or_else(|| LiveColorPair::new("#2563EB", "#60A5FA"));
                let is_dark = theme.is_dark;
                let active_hex = if is_dark { &pair.dark } else { &pair.light };
                let picker_key = format!("tok_color:{}:{}:{}", node.id, prop.name, token_name);
                let debounce_key = format!(
                    "token:color:{token_name}:{}",
                    if is_dark { "dark" } else { "light" }
                );

                if let Some((new_hex, commit_now)) = render_inline_color_picker(
                    ui,
                    &picker_key,
                    if is_dark { "Dark" } else { "Light" },
                    active_hex,
                    ui_state,
                    theme,
                    motion,
                    card_inner_w,
                ) {
                    let next_light = if is_dark {
                        pair.light.clone()
                    } else {
                        new_hex.clone()
                    };
                    let next_dark = if is_dark {
                        new_hex.clone()
                    } else {
                        pair.dark.clone()
                    };
                    client.set_live_color_token_override(token_name, next_light, next_dark);
                    let ops = vec![RewriteOp::UpdateColorToken {
                        name: token_name.to_string(),
                        light: (!is_dark).then(|| new_hex.clone()),
                        dark: is_dark.then_some(new_hex),
                    }];
                    if commit_now {
                        let _ = client.flush_debounced_commit(&debounce_key);
                        out.messages.push(ClientMessage::CommitEdit { ops });
                    } else {
                        client.schedule_debounced_commit(&debounce_key, 350, ops);
                    }
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    color_pair_preview_pill(ui, theme, "Light", &pair.light, !is_dark);
                    color_pair_preview_pill(ui, theme, "Dark", &pair.dark, is_dark);
                });
            } else if let Some(cat) = parse_token_category(category) {
                let (min_v, max_v) = match cat {
                    TokenCategory::Space => (0.0, 64.0),
                    TokenCategory::Radius => (0.0, 40.0),
                    TokenCategory::Color => (0.0, 64.0),
                };
                let current_val = client
                    .effective_number_token(cat, token_name)
                    .or(match effective {
                        ResolvedPropValue::Number { value } => Some(*value),
                        _ => None,
                    })
                    .unwrap_or(12.0);
                let mut slider_val = current_val.clamp(min_v, max_v);

                ui.horizontal(|ui| {
                    let gap = 8.0;
                    let label_w = 42.0;
                    let slider_w = (card_inner_w - label_w - gap).max(70.0);
                    ui.spacing_mut().item_spacing.x = gap;
                    let (changed, stopped) = ui
                        .allocate_ui(vec2(slider_w, 24.0), |ui| {
                            theme::swiftui_slider(
                                ui,
                                motion,
                                theme,
                                &format!("tok_num:{}:{}:{}", node.id, prop.name, token_name),
                                &mut slider_val,
                                min_v,
                                max_v,
                                1.0,
                            )
                        })
                        .inner;
                    if changed {
                        client.set_live_number_token_override(cat, token_name, slider_val.round());
                    }
                    if stopped {
                        out.messages.push(ClientMessage::CommitEdit {
                            ops: vec![RewriteOp::UpdateNumberToken {
                                category: cat,
                                name: token_name.to_string(),
                                value: slider_val.round(),
                            }],
                        });
                    }
                    ui.allocate_ui_with_layout(
                        vec2(label_w, 24.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.label(
                                egui::RichText::new(format!("{} pt", slider_val.round() as i64))
                                    .family(FontFamily::Monospace)
                                    .size(11.5)
                                    .color(theme.text_secondary),
                            );
                        },
                    );
                });
            }
        }
        TokenEditMode::DetachNode => {
            if let Some(cat) = parse_token_category(category) {
                render_token_picker_strip(
                    ui,
                    &node.id,
                    &prop.name,
                    cat,
                    Some(token_name),
                    tokens,
                    theme,
                    motion,
                    out,
                );
                ui.add_space(8.0);
            }
            if is_color {
                let current_hex = extract_hex(effective, theme.is_dark).unwrap_or("#2563EB").to_string();
                let picker_key = format!("detach_color:{}:{}", node.id, prop.name);
                let debounce_key = format!("detach:{}:{}", node.id, prop.name);
                if let Some((new_hex, commit_now)) = render_inline_color_picker(
                    ui,
                    &picker_key,
                    "直接指定",
                    &current_hex,
                    ui_state,
                    theme,
                    motion,
                    card_inner_w,
                ) {
                    client.set_live_node_override(
                        &node.id,
                        &prop.name,
                        ResolvedPropValue::Color {
                            light: new_hex.clone(),
                            dark: new_hex.clone(),
                        },
                    );
                    let ops = vec![RewriteOp::SetNodePropLiteral {
                        node_id: node.id.clone(),
                        prop: prop.name.clone(),
                        value: LiteralValue::Str(new_hex),
                    }];
                    if commit_now {
                        let _ = client.flush_debounced_commit(&debounce_key);
                        out.messages.push(ClientMessage::CommitEdit { ops });
                    } else {
                        client.schedule_debounced_commit(&debounce_key, 350, ops);
                    }
                }
            } else {
                let (min_v, max_v) = slider_range(&prop.name);
                let current_val = match effective {
                    ResolvedPropValue::Number { value } => *value,
                    _ => 12.0,
                };
                let mut slider_val = current_val.clamp(min_v, max_v);
                ui.horizontal(|ui| {
                    let gap = 8.0;
                    let label_w = 42.0;
                    let slider_w = (card_inner_w - label_w - gap).max(70.0);
                    ui.spacing_mut().item_spacing.x = gap;
                    let (changed, stopped) = ui
                        .allocate_ui(vec2(slider_w, 24.0), |ui| {
                            theme::swiftui_slider(
                                ui,
                                motion,
                                theme,
                                &format!("detach_num:{}:{}", node.id, prop.name),
                                &mut slider_val,
                                min_v,
                                max_v,
                                1.0,
                            )
                        })
                        .inner;
                    if changed {
                        client.set_live_node_override(
                            &node.id,
                            &prop.name,
                            ResolvedPropValue::Number {
                                value: slider_val.round(),
                            },
                        );
                    }
                    if stopped {
                        out.messages.push(ClientMessage::CommitEdit {
                            ops: vec![RewriteOp::SetNodePropLiteral {
                                node_id: node.id.clone(),
                                prop: prop.name.clone(),
                                value: LiteralValue::Int(slider_val.round() as i64),
                            }],
                        });
                    }
                    ui.allocate_ui_with_layout(
                        vec2(label_w, 24.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.label(
                                egui::RichText::new(format!("{} pt", slider_val.round() as i64))
                                    .family(FontFamily::Monospace)
                                    .size(11.5)
                                    .color(theme.text_secondary),
                            );
                        },
                    );
                });
            }
        }
        TokenEditMode::AskAi => {
            render_prop_ai_input(
                ui,
                &node.id,
                &prop.name,
                "変更内容を入力",
                client,
                ui_state,
                theme,
                motion,
                card_inner_w,
                out,
            );
        }
    }
}

// MARK: - Provenance-Aware Expression Editor

#[allow(clippy::too_many_arguments)]
fn render_expression_editor(
    ui: &mut Ui,
    node: &RenderNode,
    prop: &ResolvedProp,
    source: &str,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    let (box_rect, _) = ui.allocate_exact_size(vec2(card_inner_w, 30.0), Sense::hover());
    ui.painter()
        .rect_filled(box_rect, CornerRadius::same(8), theme.recessed_fill);

    let inner = box_rect.shrink2(vec2(10.0, 4.0));
    let mut inner_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    inner_ui.set_clip_rect(inner.intersect(ui.clip_rect()));
    inner_ui.spacing_mut().item_spacing.x = 7.0;
    let (ic_rect, _) = inner_ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
    icons::paint_icon(
        inner_ui.painter(),
        ic_rect,
        Icon::CodeAction,
        theme.text_secondary,
    );
    inner_ui.add(
        egui::Label::new(
            egui::RichText::new(source)
                .family(FontFamily::Monospace)
                .size(11.5)
                .color(theme.text_primary),
        )
        .truncate(),
    );

    ui.add_space(7.0);
    render_prop_ai_input(
        ui,
        &node.id,
        &prop.name,
        "AIへの変更依頼を入力",
        client,
        ui_state,
        theme,
        motion,
        card_inner_w,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_prop_ai_input(
    ui: &mut Ui,
    node_id: &str,
    prop_name: &str,
    placeholder: &str,
    client: &mut GuiClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    out: &mut InspectorOutput,
) {
    let key = format!("{node_id}:{prop_name}");
    let note = ui_state.prop_ai_notes.entry(key.clone()).or_default();

    ui.horizontal(|ui| {
        let gap = 6.0;
        let send_btn_w = 52.0;
        let input_w = (card_inner_w - send_btn_w - gap).max(80.0);
        ui.spacing_mut().item_spacing.x = gap;
        let resp = theme::borderless_text_input(ui, theme, note, placeholder, input_w, false);
        let submit_enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let trimmed = note.trim().to_string();
        let can_send = !trimmed.is_empty();
        let clicked = theme::pill_button(
            ui,
            motion,
            theme,
            &format!("prop_ai_send:{key}"),
            "送信",
            None,
            can_send,
            can_send,
            false,
            Some(send_btn_w),
        )
        .clicked();
        if (submit_enter || clicked) && can_send {
            let msg = client.select_node(
                Some(node_id.to_string()),
                Some(prop_name.to_string()),
                Some(trimmed),
            );
            out.messages.push(msg);
            client.show_toast("AIへ依頼を送信しました");
            note.clear();
        }
    });
}

// MARK: - Token Picker Strip & Helpers

#[allow(clippy::too_many_arguments)]
fn render_token_picker_strip(
    ui: &mut Ui,
    node_id: &str,
    prop_name: &str,
    category: TokenCategory,
    active_token: Option<&str>,
    tokens: &TokensSnapshot,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    out: &mut InspectorOutput,
) {
    egui::ScrollArea::horizontal()
        .id_salt(("tok_strip", node_id, prop_name))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                match category {
                    TokenCategory::Color => {
                        for tok in &tokens.colors {
                            let is_cur = active_token == Some(tok.name.as_str());
                            let hex = if theme.is_dark { &tok.dark } else { &tok.light };
                            let swatch = theme::parse_hex_color(hex).unwrap_or(Color32::GRAY);
                            if color_token_pill(
                                ui,
                                motion,
                                theme,
                                &format!("ctok:{node_id}:{prop_name}:{}", tok.name),
                                &tok.name,
                                swatch,
                                is_cur,
                            ) {
                                out.messages.push(ClientMessage::CommitEdit {
                                    ops: vec![RewriteOp::SetNodePropToken {
                                        node_id: node_id.to_string(),
                                        prop: prop_name.to_string(),
                                        token_ref: format!(":color/{}", tok.name),
                                    }],
                                });
                            }
                        }
                    }
                    TokenCategory::Space => {
                        for tok in &tokens.spaces {
                            let is_cur = active_token == Some(tok.name.as_str());
                            let label = format!("{} {}", tok.name, tok.value.round() as i64);
                            if theme::pill_button(
                                ui,
                                motion,
                                theme,
                                &format!("stok:{node_id}:{prop_name}:{}", tok.name),
                                &label,
                                None,
                                is_cur,
                                true,
                                true,
                                None,
                            )
                            .clicked()
                            {
                                out.messages.push(ClientMessage::CommitEdit {
                                    ops: vec![RewriteOp::SetNodePropToken {
                                        node_id: node_id.to_string(),
                                        prop: prop_name.to_string(),
                                        token_ref: format!(":space/{}", tok.name),
                                    }],
                                });
                            }
                        }
                    }
                    TokenCategory::Radius => {
                        for tok in &tokens.radii {
                            let is_cur = active_token == Some(tok.name.as_str());
                            let label = format!("{} {}", tok.name, tok.value.round() as i64);
                            if theme::pill_button(
                                ui,
                                motion,
                                theme,
                                &format!("rtok:{node_id}:{prop_name}:{}", tok.name),
                                &label,
                                None,
                                is_cur,
                                true,
                                true,
                                None,
                            )
                            .clicked()
                            {
                                out.messages.push(ClientMessage::CommitEdit {
                                    ops: vec![RewriteOp::SetNodePropToken {
                                        node_id: node_id.to_string(),
                                        prop: prop_name.to_string(),
                                        token_ref: format!(":radius/{}", tok.name),
                                    }],
                                });
                            }
                        }
                    }
                }
            });
        });
}

fn color_token_pill(
    ui: &mut Ui,
    motion: &mut MotionStore,
    theme: &ResolvedTheme,
    key: &str,
    name: &str,
    swatch: Color32,
    active: bool,
) -> bool {
    let fg = if active {
        theme.on_accent
    } else {
        theme.text_primary
    };
    let font = FontId::new(11.0, FontFamily::Monospace);
    let galley = ui.fonts(|f| f.layout_no_wrap(name.to_string(), font, fg));
    let w = 9.0 + 11.0 + 6.0 + galley.size().x + 9.0;
    let h = 23.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());

    let hover_t = motion.animate(
        &format!("ctok_h:{key}"),
        if resp.hovered() { 1.0 } else { 0.0 },
        SpringSpec::interactive(),
    );

    let fill = if active {
        theme::lerp_color(theme.accent, theme.accent_hover, hover_t)
    } else {
        theme::lerp_color(theme.control_fill, theme.control_hover, hover_t)
    };

    ui.painter().rect_filled(
        rect,
        CornerRadius::same((h * 0.5).round() as u8),
        fill,
    );
    let dot_center = pos2(rect.min.x + 13.5, rect.center().y);
    let sw_rect = Rect::from_center_size(dot_center, Vec2::splat(10.4));
    ui.painter().add(Shape::from(
        theme.pill_shadow().as_shape(sw_rect, CornerRadius::same(6)),
    ));
    ui.painter().circle_filled(dot_center, 5.2, swatch);
    let text_pos = pos2(
        rect.min.x + 24.0,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);

    resp.clicked()
}

fn color_pair_preview_pill(
    ui: &mut Ui,
    theme: &ResolvedTheme,
    label: &str,
    hex: &str,
    active: bool,
) {
    let swatch = theme::parse_hex_color(hex).unwrap_or(Color32::GRAY);
    let text = format!("{label} {hex}");
    let font = FontId::new(10.5, FontFamily::Monospace);
    let fg = if active {
        theme.text_primary
    } else {
        theme.text_badge
    };
    let galley = ui.fonts(|f| f.layout_no_wrap(text, font, fg));
    let w = 8.0 + 10.0 + 5.0 + galley.size().x + 8.0;
    let h = 21.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same((h * 0.5).round() as u8),
        if active {
            theme.control_hover
        } else {
            theme.badge_fill
        },
    );
    let dot_center = pos2(rect.min.x + 12.0, rect.center().y);
    let sw_rect = Rect::from_center_size(dot_center, Vec2::splat(9.0));
    ui.painter().add(Shape::from(
        theme.pill_shadow().as_shape(sw_rect, CornerRadius::same(5)),
    ));
    ui.painter().circle_filled(dot_center, 4.5, swatch);
    ui.painter().galley(
        pos2(rect.min.x + 21.5, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
}

// MARK: - Metadata & Ordering Helpers

struct AddablePropSpec {
    name: &'static str,
    label: &'static str,
    default_value: LiteralValue,
}

fn addable_props_for_kind(kind: &str) -> Vec<AddablePropSpec> {
    match kind {
        "text-field" => vec![
            AddablePropSpec { name: "font", label: "フォント", default_value: LiteralValue::Keyword("rounded".into()) },
            AddablePropSpec { name: "weight", label: "ウェイト", default_value: LiteralValue::Keyword("medium".into()) },
            AddablePropSpec { name: "size", label: "サイズ", default_value: LiteralValue::Int(16) },
            AddablePropSpec { name: "color", label: "文字色", default_value: LiteralValue::Str("#0F172A".into()) },
            AddablePropSpec { name: "placeholder", label: "プレースホルダ", default_value: LiteralValue::Str("Type here".into()) },
            AddablePropSpec { name: "align", label: "テキスト揃え", default_value: LiteralValue::Keyword("leading".into()) },
            AddablePropSpec { name: "bg", label: "背景色", default_value: LiteralValue::Str("#FFFFFF".into()) },
            AddablePropSpec { name: "padding", label: "パディング", default_value: LiteralValue::Int(12) },
            AddablePropSpec { name: "radius", label: "角丸", default_value: LiteralValue::Int(12) },
            AddablePropSpec { name: "width", label: "幅", default_value: LiteralValue::Int(240) },
            AddablePropSpec { name: "height", label: "高さ", default_value: LiteralValue::Int(44) },
        ],
        "text" => vec![
            AddablePropSpec { name: "font", label: "フォント", default_value: LiteralValue::Keyword("rounded".into()) },
            AddablePropSpec { name: "weight", label: "ウェイト", default_value: LiteralValue::Keyword("semibold".into()) },
            AddablePropSpec { name: "size", label: "サイズ", default_value: LiteralValue::Int(16) },
            AddablePropSpec { name: "color", label: "文字色", default_value: LiteralValue::Str("#2563EB".into()) },
            AddablePropSpec { name: "align", label: "テキスト揃え", default_value: LiteralValue::Keyword("center".into()) },
            AddablePropSpec { name: "bg", label: "背景色", default_value: LiteralValue::Str("#E2E8F0".into()) },
            AddablePropSpec { name: "padding", label: "パディング", default_value: LiteralValue::Int(8) },
            AddablePropSpec { name: "radius", label: "角丸", default_value: LiteralValue::Int(8) },
            AddablePropSpec { name: "width", label: "幅", default_value: LiteralValue::Int(160) },
            AddablePropSpec { name: "height", label: "高さ", default_value: LiteralValue::Int(40) },
        ],
        "button" => vec![
            AddablePropSpec { name: "font", label: "フォント", default_value: LiteralValue::Keyword("rounded".into()) },
            AddablePropSpec { name: "weight", label: "ウェイト", default_value: LiteralValue::Keyword("semibold".into()) },
            AddablePropSpec { name: "size", label: "サイズ", default_value: LiteralValue::Int(16) },
            AddablePropSpec { name: "color", label: "文字色", default_value: LiteralValue::Str("#FFFFFF".into()) },
            AddablePropSpec { name: "bg", label: "背景色", default_value: LiteralValue::Str("#2563EB".into()) },
            AddablePropSpec { name: "padding", label: "パディング", default_value: LiteralValue::Int(12) },
            AddablePropSpec { name: "radius", label: "角丸", default_value: LiteralValue::Int(12) },
            AddablePropSpec { name: "width", label: "幅", default_value: LiteralValue::Int(120) },
            AddablePropSpec { name: "height", label: "高さ", default_value: LiteralValue::Int(44) },
        ],
        "vstack" | "hstack" => vec![
            AddablePropSpec { name: "gap", label: "要素間隔", default_value: LiteralValue::Int(12) },
            AddablePropSpec { name: "padding", label: "パディング", default_value: LiteralValue::Int(16) },
            AddablePropSpec { name: "align", label: "整列", default_value: LiteralValue::Keyword("center".into()) },
            AddablePropSpec { name: "bg", label: "背景色", default_value: LiteralValue::Str("#F1F5F9".into()) },
            AddablePropSpec { name: "radius", label: "角丸", default_value: LiteralValue::Int(12) },
            AddablePropSpec { name: "width", label: "幅", default_value: LiteralValue::Int(240) },
            AddablePropSpec { name: "height", label: "高さ", default_value: LiteralValue::Int(120) },
        ],
        "box" => vec![
            AddablePropSpec { name: "padding", label: "パディング", default_value: LiteralValue::Int(12) },
            AddablePropSpec { name: "align", label: "整列", default_value: LiteralValue::Keyword("center".into()) },
            AddablePropSpec { name: "bg", label: "背景色", default_value: LiteralValue::Str("#F1F5F9".into()) },
            AddablePropSpec { name: "radius", label: "角丸", default_value: LiteralValue::Int(12) },
            AddablePropSpec { name: "width", label: "幅", default_value: LiteralValue::Int(120) },
            AddablePropSpec { name: "height", label: "高さ", default_value: LiteralValue::Int(48) },
        ],
        _ => Vec::new(),
    }
}

fn prioritized_props(node: &RenderNode) -> Vec<ResolvedProp> {
    if !matches!(node.kind.as_str(), "text-field" | "text" | "button") {
        return node.props.clone();
    }
    const PRIORITY: [&str; 4] = ["font", "weight", "size", "color"];
    let mut out = Vec::with_capacity(node.props.len());
    for name in PRIORITY {
        if let Some(p) = node.props.iter().find(|p| p.name == name) {
            out.push(p.clone());
        }
    }
    for p in &node.props {
        if !PRIORITY.contains(&p.name.as_str()) {
            out.push(p.clone());
        }
    }
    out
}

fn flatten_nodes<'a>(node: &'a RenderNode, out: &mut Vec<&'a RenderNode>) {
    if !node.id.is_empty() && node.kind != "if" {
        out.push(node);
    }
    for child in &node.children {
        flatten_nodes(child, out);
    }
}

fn can_remove_prop(kind: &str, prop: &str) -> bool {
    if prop == "on-tap" {
        return false;
    }
    if kind == "text" && prop == "value" {
        return false;
    }
    if kind == "button" && prop == "label" {
        return false;
    }
    if kind == "text-field" && prop == "bind" {
        return false;
    }
    true
}

fn prop_display_title(name: &str) -> &str {
    match name {
        "font" => "フォント",
        "weight" => "ウェイト",
        "size" => "サイズ",
        "color" => "文字色",
        "bg" => "背景色",
        "padding" => "パディング",
        "margin" => "マージン",
        "gap" => "要素間隔",
        "radius" => "角丸",
        "width" => "幅",
        "height" => "高さ",
        "align" => "整列",
        "placeholder" => "プレースホルダ",
        "bind" => "バインド",
        "label" => "ラベル",
        "value" => "テキスト",
        "on-tap" => "アクション",
        other => other,
    }
}

fn slider_range(prop_name: &str) -> (f64, f64) {
    match prop_name {
        "size" => (8.0, 72.0),
        "padding" | "margin" | "gap" => (0.0, 64.0),
        "radius" => (0.0, 40.0),
        "width" | "height" => (0.0, 400.0),
        _ => (0.0, 100.0),
    }
}

fn align_options(kind: &str) -> &'static [&'static str] {
    match kind {
        "vstack" | "text" | "text-field" => &["leading", "center", "trailing"],
        "hstack" => &["top", "center", "bottom"],
        "box" => &[
            "center",
            "leading",
            "trailing",
            "top",
            "bottom",
            "top-leading",
            "top-trailing",
            "bottom-leading",
            "bottom-trailing",
        ],
        _ => &["center"],
    }
}

fn suggested_token_category(prop_name: &str, tokens: &TokensSnapshot) -> Option<TokenCategory> {
    match prop_name {
        "bg" | "color" if !tokens.colors.is_empty() => Some(TokenCategory::Color),
        "padding" | "margin" | "gap" if !tokens.spaces.is_empty() => Some(TokenCategory::Space),
        "radius" if !tokens.radii.is_empty() => Some(TokenCategory::Radius),
        _ => None,
    }
}

fn parse_token_category(raw: &str) -> Option<TokenCategory> {
    match raw {
        "color" => Some(TokenCategory::Color),
        "space" => Some(TokenCategory::Space),
        "radius" => Some(TokenCategory::Radius),
        _ => None,
    }
}

fn extract_hex(val: &ResolvedPropValue, is_dark: bool) -> Option<&str> {
    match val {
        ResolvedPropValue::Color { light, dark } => Some(if is_dark { dark } else { light }),
        ResolvedPropValue::String { value } => Some(value),
        _ => None,
    }
}

fn format_number(val: f64) -> String {
    if (val - val.round()).abs() < 1e-6 {
        format!("{}", val.round() as i64)
    } else {
        format!("{val:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanded_color_picker_resyncs_on_external_undo_or_mcp_update() {
        let mut state = InspectorUiState::default();
        let key = "lit_color:title:color";
        let blue = theme::parse_hex_color("#2563EB").expect("valid hex");
        let red = theme::parse_hex_color("#EF4444").expect("valid hex");

        state.sync_color_picker_external(key, "#2563EB", blue);
        assert_eq!(state.hex_drafts.get(key).map(String::as_str), Some("#2563EB"));
        let blue_hsv = *state.hsv_cache.get(key).expect("hsv cached");

        // External Undo/Redo/MCP update changes the prop hex while the picker stays open.
        state.sync_color_picker_external(key, "#EF4444", red);
        assert_eq!(state.hex_drafts.get(key).map(String::as_str), Some("#EF4444"));
        let red_hsv = *state.hsv_cache.get(key).expect("hsv updated");
        assert!((red_hsv.0 - blue_hsv.0).abs() > 0.2);

        // Same external hex does NOT clobber an in-progress user hex edit.
        state.hex_drafts.insert(key.to_string(), "#EF".to_string());
        state.sync_color_picker_external(key, "#EF4444", red);
        assert_eq!(state.hex_drafts.get(key).map(String::as_str), Some("#EF"));
    }
}
