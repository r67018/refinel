use crate::client::{
    ConnectionState, GuiClientState, InspectorPresentation, TransportEvent, WsTransport,
};
use crate::comparison;
use crate::fonts::FontRegistry;
use crate::icons::{self, Icon};
use crate::inspector::{self, InspectorUiState};
use crate::layout::{RefinelPopoverLayout, LayoutRect};
use crate::motion::{MotionStore, SpringSpec};
use crate::renderer::{self, RenderConfig, RenderEvent, TextFieldBufferStore};
use crate::theme::{self, ColorSchemePreference, ResolvedTheme};
use crate::ui_test::UiTestDriver;
use eframe::egui::{
    self, Area, CornerRadius, FontFamily, FontId, Id, Key, Order, Rect, Sense, Vec2,
    ViewportCommand, pos2, vec2,
};
use refinel_server::protocol::ClientMessage;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const DEFAULT_WINDOW_WIDTH: f32 = 920.0;
const DEFAULT_WINDOW_HEIGHT: f32 = 620.0;
const MIN_WINDOW_WIDTH: f32 = 360.0;
const MIN_WINDOW_HEIGHT: f32 = 420.0;

/// Launches the cross-platform Refinel GUI developer preview window connected to `ws_url`.
pub fn run_preview(ws_url: String) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Refinel Preview")
            .with_inner_size([DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT])
            .with_min_inner_size([MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT]),
        ..Default::default()
    };

    eframe::run_native(
        "Refinel Preview",
        options,
        Box::new(move |cc| Ok(Box::new(RefinelPreviewApp::new(cc, ws_url)))),
    )
    .map_err(|err| format!("failed to launch Refinel Preview: {err}"))
}

pub struct RefinelPreviewApp {
    client: GuiClientState,
    transport: WsTransport,
    fonts: FontRegistry,
    motion: MotionStore,
    text_buffers: TextFieldBufferStore,
    inspector_ui: InspectorUiState,
    node_rects: HashMap<String, Rect>,
    popover_committed_offset: (f32, f32),
    popover_active_drag: (f32, f32),
    last_selected_node: Option<String>,
    was_comparing: bool,
    applied_side_panel_extra_width: f32,
    last_frame_instant: Instant,
    last_hud_rect: Option<Rect>,
    last_popover_rect: Option<Rect>,
    last_toast_text: String,
    is_dragging_popover: bool,
    last_window_theme: Option<egui::SystemTheme>,
    ui_test_driver: Option<UiTestDriver>,
}

impl RefinelPreviewApp {
    pub fn new(cc: &eframe::CreationContext<'_>, ws_url: String) -> Self {
        let fonts = FontRegistry::initialize(&cc.egui_ctx);
        let transport = WsTransport::start(ws_url.clone(), cc.egui_ctx.clone());
        let client = GuiClientState::new(ws_url);

        Self {
            client,
            transport,
            fonts,
            motion: MotionStore::new(),
            text_buffers: TextFieldBufferStore::default(),
            inspector_ui: InspectorUiState::default(),
            node_rects: HashMap::new(),
            popover_committed_offset: (0.0, 0.0),
            popover_active_drag: (0.0, 0.0),
            last_selected_node: None,
            was_comparing: false,
            applied_side_panel_extra_width: 0.0,
            last_frame_instant: Instant::now(),
            last_hud_rect: None,
            last_popover_rect: None,
            last_toast_text: String::new(),
            is_dragging_popover: false,
            last_window_theme: None,
            ui_test_driver: UiTestDriver::from_env(),
        }
    }

    fn drain_transport(&mut self) {
        for event in self.transport.drain_events() {
            match event {
                TransportEvent::ConnectionChanged(state) => {
                    self.client.connection_state = state;
                }
                TransportEvent::ServerMessage(msg) => {
                    if let Some(reply) = self.client.apply_server_message(*msg) {
                        self.transport.send(reply);
                    }
                }
            }
        }
    }

    fn handle_shortcuts_and_modifiers(&mut self, ctx: &egui::Context) {
        let (focused, alt_down, cmd_e, cmd_z, cmd_shift_z, esc_pressed) = ctx.input(|i| {
            let focused = i.focused;
            let alt = focused && i.modifiers.alt;
            let cmd = i.modifiers.command;
            let shift = i.modifiers.shift;
            let plain_esc = !i.modifiers.command
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && i.key_pressed(Key::Escape);
            (
                focused,
                alt,
                cmd && i.key_pressed(Key::E),
                cmd && !shift && i.key_pressed(Key::Z),
                cmd && shift && i.key_pressed(Key::Z),
                plain_esc,
            )
        });

        let _ = focused;
        self.client.set_option_held(alt_down);

        let wants_kb = ctx.wants_keyboard_input();

        if cmd_e {
            self.client.toggle_pinned_edit_mode();
        }
        if !wants_kb && cmd_shift_z && self.client.can_redo {
            self.client.cancel_pending_debounced_commits();
            self.transport.send(ClientMessage::Redo);
        } else if !wants_kb && cmd_z && self.client.can_undo {
            self.client.cancel_pending_debounced_commits();
            self.transport.send(ClientMessage::Undo);
        }
        if !wants_kb && esc_pressed && self.client.selected_node_id.is_some() {
            let msg = self.client.select_node(None, None, None);
            self.transport.send(msg);
        }
    }

    fn sync_selection_transitions(&mut self) {
        if self.last_selected_node != self.client.selected_node_id {
            let was_open = self.last_selected_node.is_some();
            self.last_selected_node = self.client.selected_node_id.clone();
            self.reset_popover_drag();
            self.inspector_ui.on_selection_changed();
            if !was_open || self.client.selected_node_id.is_none() {
                self.motion.reset("popover_open");
                self.motion.reset("popover_x");
                self.motion.reset("popover_y");
            }
            self.motion.reset_prefix("sel_pill_pop:");
        }

        let comparing = self.client.is_comparing_variants();
        if comparing != self.was_comparing {
            self.was_comparing = comparing;
            if comparing {
                self.motion.reset("comparison_enter");
            }
        }
    }

    fn sync_outward_side_panel_window_size(&mut self, ctx: &egui::Context, side_panel_visible: bool) {
        let is_fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if is_fullscreen {
            self.applied_side_panel_extra_width = 0.0;
            return;
        }

        let desired_extra = if side_panel_visible {
            RefinelPopoverLayout::DEFAULT_WIDTH
        } else {
            0.0
        };
        let delta = desired_extra - self.applied_side_panel_extra_width;
        if delta.abs() <= 0.5 {
            return;
        }

        let current_size = ctx
            .input(|i| i.viewport().inner_rect.map(|r| r.size()))
            .unwrap_or_else(|| ctx.screen_rect().size());
        let next_w = (current_size.x + delta).max(MIN_WINDOW_WIDTH);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(next_w, current_size.y)));
        self.applied_side_panel_extra_width = desired_extra;
    }

    fn reset_popover_drag(&mut self) {
        self.popover_committed_offset = (0.0, 0.0);
        self.popover_active_drag = (0.0, 0.0);
        self.is_dragging_popover = false;
    }

    fn render_floating_hud(
        &mut self,
        ctx: &egui::Context,
        canvas_rect: Rect,
        theme: &ResolvedTheme,
    ) {
        let is_comparing = self.client.is_comparing_variants();
        let hud_pos = pos2(canvas_rect.max.x - 12.0, canvas_rect.min.y + 12.0);

        let area_resp = Area::new(Id::new("refinel_floating_hud"))
            .order(Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(hud_pos)
            .show(ctx, |ui| {
                let frame = egui::Frame::NONE
                    .fill(theme.hud_surface)
                    .corner_radius(CornerRadius::same(18))
                    .shadow(theme.hud_shadow())
                    .inner_margin(egui::Margin::symmetric(10, 6));

                frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;

                        // Connection status dot
                        let dot_color = match self.client.connection_state {
                            ConnectionState::Connected => theme.status_green,
                            ConnectionState::Connecting | ConnectionState::Reconnecting { .. } => {
                                theme.status_orange
                            }
                            ConnectionState::Disconnected => theme.status_red,
                        };
                        let (dot_rect, dot_resp) =
                            ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                        theme::paint_dot_at(ui.painter(), dot_rect.center(), 4.0, dot_color);
                        dot_resp.on_hover_text(self.client.connection_state.label());

                        if is_comparing {
                            if theme::pill_button(
                                ui,
                                &mut self.motion,
                                theme,
                                "hud_dismiss_comp",
                                "比較を閉じる",
                                None,
                                false,
                                true,
                                true,
                                None,
                            )
                            .clicked()
                            {
                                self.transport.send(ClientMessage::DismissVariants);
                            }
                        } else {
                            // Sliding segmented toggle (`操作` / `編集`)
                            let mode_idx = usize::from(self.client.is_edit_mode());
                            if let Some(new_idx) = theme::compact_segmented_control(
                                ui,
                                &mut self.motion,
                                theme,
                                "hud_mode_seg",
                                &["操作", "編集"],
                                mode_idx,
                                46.0,
                                25.0,
                            ) {
                                self.client.is_pinned_edit_mode = new_idx == 1;
                            }

                            // Spring-animated Option/Alt momentary indicator badge
                            let opt_t = self.motion.animate(
                                "hud_option_badge",
                                if self.client.is_option_held { 1.0 } else { 0.0 },
                                SpringSpec::snappy(),
                            );
                            if opt_t > 0.05 {
                                let w = 30.0 * opt_t;
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
                                let cr = CornerRadius::same(11);
                                ui.painter().rect_filled(
                                    rect,
                                    cr,
                                    theme::with_alpha_scale(theme.control_fill, opt_t),
                                );
                                if opt_t > 0.45 {
                                    theme::paint_dot_at(
                                        ui.painter(),
                                        pos2(rect.min.x + 8.0, rect.center().y),
                                        3.0,
                                        theme::with_alpha_scale(theme.accent, opt_t),
                                    );
                                    let font = FontId::new(11.0, FontFamily::Proportional);
                                    let fg = theme::with_alpha_scale(theme.text_primary, opt_t);
                                    ui.painter().text(
                                        pos2(rect.min.x + 19.0, rect.center().y),
                                        egui::Align2::CENTER_CENTER,
                                        "⌥",
                                        font,
                                        fg,
                                    );
                                }
                                resp.on_hover_text("Optionキーで一時編集中");
                            }
                        }

                        // Undo / Redo
                        if theme::icon_circle_button(
                            ui,
                            &mut self.motion,
                            theme,
                            "hud_undo",
                            Icon::Undo,
                            24.0,
                            false,
                            self.client.can_undo,
                            "元に戻す",
                        )
                        .clicked()
                        {
                            self.client.cancel_pending_debounced_commits();
                            self.transport.send(ClientMessage::Undo);
                        }

                        if theme::icon_circle_button(
                            ui,
                            &mut self.motion,
                            theme,
                            "hud_redo",
                            Icon::Redo,
                            24.0,
                            false,
                            self.client.can_redo,
                            "やり直す",
                        )
                        .clicked()
                        {
                            self.client.cancel_pending_debounced_commits();
                            self.transport.send(ClientMessage::Redo);
                        }

                        // Appearance toggle (Auto / Light / Dark)
                        if theme::icon_circle_button(
                            ui,
                            &mut self.motion,
                            theme,
                            "hud_appearance",
                            self.client.color_scheme_pref.icon(),
                            24.0,
                            false,
                            true,
                            self.client.color_scheme_pref.help_label(),
                        )
                        .clicked()
                        {
                            self.client.color_scheme_pref = self.client.color_scheme_pref.next();
                        }

                        // OS / Mock capability toggle
                        let mock_tip = if self.client.mock_mode {
                            "モック有効"
                        } else {
                            "OS機能を使用"
                        };
                        let cap_icon = if self.client.mock_mode {
                            Icon::MockFlask
                        } else {
                            Icon::OsCube
                        };
                        if theme::icon_circle_button(
                            ui,
                            &mut self.motion,
                            theme,
                            "hud_mock",
                            cap_icon,
                            24.0,
                            self.client.mock_mode,
                            true,
                            mock_tip,
                        )
                        .clicked()
                        {
                            self.client.mock_mode = !self.client.mock_mode;
                            self.transport.send(ClientMessage::SetMockMode {
                                enabled: self.client.mock_mode,
                            });
                        }
                    });
                });
            });

        self.last_hud_rect = Some(area_resp.response.rect);
    }

    fn render_floating_popover(
        &mut self,
        ctx: &egui::Context,
        canvas_rect: Rect,
        selected_id: &str,
        theme: &ResolvedTheme,
    ) {
        let (pop_w, pop_h) = RefinelPopoverLayout::popover_size(
            canvas_rect.width(),
            canvas_rect.height(),
            RefinelPopoverLayout::DEFAULT_WIDTH,
            RefinelPopoverLayout::DEFAULT_MAX_HEIGHT,
            RefinelPopoverLayout::DEFAULT_MARGIN,
            Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
        );

        let anchor = self
            .node_rects
            .get(selected_id)
            .map(|r| LayoutRect::from_egui_rect(*r, canvas_rect.min));
        let total_drag = (
            self.popover_committed_offset.0 + self.popover_active_drag.0,
            self.popover_committed_offset.1 + self.popover_active_drag.1,
        );
        let placed = RefinelPopoverLayout::placement(
            anchor,
            canvas_rect.width(),
            canvas_rect.height(),
            pop_w,
            pop_h,
            total_drag,
            RefinelPopoverLayout::DEFAULT_SPACING,
            RefinelPopoverLayout::DEFAULT_MARGIN,
            Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
        );

        // SwiftUI spring entrance: scale `0.93 -> 1.0`, opacity `0 -> 1`, Y offset `8 -> 0`
        let open_t = self
            .motion
            .animate_from("popover_open", 0.0, 1.0, SpringSpec::gentle());
        let scale = 0.93 + 0.07 * open_t;
        let y_offset = (1.0 - open_t) * 8.0;
        let alpha = open_t.clamp(0.0, 1.0);

        let target_rect = placed.to_egui_rect(canvas_rect.min);
        let (glided_x, glided_y) = if self.is_dragging_popover {
            self.motion.reset("popover_x");
            self.motion.reset("popover_y");
            (target_rect.min.x, target_rect.min.y)
        } else {
            let gx = self.motion.animate("popover_x", target_rect.min.x, SpringSpec::swiftui_default());
            let gy = self.motion.animate("popover_y", target_rect.min.y, SpringSpec::swiftui_default());
            (gx, gy)
        };
        let glided_rect = Rect::from_min_size(pos2(glided_x, glided_y), target_rect.size());
        let animated_size = glided_rect.size() * scale;
        let animated_rect = Rect::from_center_size(
            pos2(glided_rect.center().x, glided_rect.center().y + y_offset),
            animated_size,
        );

        let mut inspector_output = None;

        Area::new(Id::new("refinel_floating_popover"))
            .order(Order::Foreground)
            .fixed_pos(animated_rect.min)
            .show(ctx, |ui| {
                ui.set_min_size(animated_rect.size());
                ui.set_max_size(animated_rect.size());

                let outer_rect = Rect::from_min_size(ui.cursor().min, animated_rect.size());
                theme::paint_elevated_surface(
                    ui.painter(),
                    outer_rect,
                    16,
                    theme::with_alpha_scale(theme.popover_surface, alpha),
                    &[
                        theme.popover_ambient_shadow(),
                        theme.popover_contact_shadow(),
                    ],
                );

                let mut inner_ui = ui.new_child(egui::UiBuilder::new().max_rect(outer_rect));
                inner_ui.set_clip_rect(outer_rect);
                if alpha < 0.99 {
                    inner_ui.multiply_opacity(alpha);
                }

                inspector_output = Some(inspector::render_inspector_contents(
                    &mut inner_ui,
                    &mut self.client,
                    &mut self.inspector_ui,
                    theme,
                    &self.fonts,
                    &mut self.motion,
                    InspectorPresentation::Popover,
                ));
            });

        self.last_popover_rect = Some(animated_rect);

        if let Some(out) = inspector_output {
            if let Some(delta) = out.drag_delta {
                self.is_dragging_popover = true;
                self.popover_active_drag.0 += delta.x;
                self.popover_active_drag.1 += delta.y;
            }
            if out.drag_ended {
                self.is_dragging_popover = false;
                let end_drag = (
                    self.popover_committed_offset.0 + self.popover_active_drag.0,
                    self.popover_committed_offset.1 + self.popover_active_drag.1,
                );
                let final_placed = RefinelPopoverLayout::placement(
                    anchor,
                    canvas_rect.width(),
                    canvas_rect.height(),
                    pop_w,
                    pop_h,
                    end_drag,
                    RefinelPopoverLayout::DEFAULT_SPACING,
                    RefinelPopoverLayout::DEFAULT_MARGIN,
                    Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
                );
                self.popover_committed_offset =
                    (final_placed.clamped_drag_x, final_placed.clamped_drag_y);
                self.popover_active_drag = (0.0, 0.0);
            }
            self.apply_inspector_output(out);
        }
    }

    fn apply_inspector_output(&mut self, out: inspector::InspectorOutput) {
        for msg in out.messages {
            self.transport.send(msg);
        }
        if out.toggle_presentation {
            self.reset_popover_drag();
            self.client.presentation = self.client.presentation.toggle();
            self.inspector_ui.on_presentation_changed();
            self.motion.reset("popover_open");
            self.motion.reset("popover_x");
            self.motion.reset("popover_y");
        }
        if out.close_requested {
            let msg = self.client.select_node(None, None, None);
            self.transport.send(msg);
        }
    }

    fn render_toast(&mut self, ctx: &egui::Context, canvas_rect: Rect, theme: &ResolvedTheme) {
        if let Some(ref toast) = self.client.toast {
            self.last_toast_text = toast.message.clone();
        }
        let visible_t = self.motion.animate(
            "toast_vis",
            if self.client.toast.is_some() { 1.0 } else { 0.0 },
            SpringSpec::snappy(),
        );
        if visible_t <= 0.02 || self.last_toast_text.is_empty() {
            return;
        }
        let message = self.last_toast_text.clone();

        let y_shift = (1.0 - visible_t) * 20.0;
        let anchor = pos2(canvas_rect.center().x, canvas_rect.max.y - 16.0 + y_shift);
        let alpha = visible_t.clamp(0.0, 1.0);

        Area::new(Id::new("refinel_toast"))
            .order(Order::Tooltip)
            .interactable(false)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(anchor)
            .show(ctx, |ui| {
                let frame = egui::Frame::NONE
                    .fill(theme::with_alpha_scale(theme.hud_surface, alpha))
                    .corner_radius(CornerRadius::same(16))
                    .shadow(theme.hud_shadow())
                    .inner_margin(egui::Margin::symmetric(14, 8));

                frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        let (dot_rect, _) =
                            ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                        theme::paint_dot_at(
                            ui.painter(),
                            dot_rect.center(),
                            3.5,
                            theme::with_alpha_scale(theme.status_green, alpha),
                        );
                        ui.label(
                            egui::RichText::new(message)
                                .size(12.0)
                                .color(theme::with_alpha_scale(theme.text_primary, alpha)),
                        );
                    });
                });
            });
    }
}

impl eframe::App for RefinelPreviewApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_instant)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_frame_instant = now;

        self.motion.begin_frame(dt);
        self.drain_transport();

        for ops in self.client.poll_ready_debounced_commits(now) {
            self.transport.send(ClientMessage::CommitEdit { ops });
        }
        self.client.expire_toast_if_needed(now);

        self.handle_shortcuts_and_modifiers(ctx);
        if let Some(mut driver) = self.ui_test_driver.take() {
            let mut reset_popover = false;
            driver.step(
                ctx,
                &mut self.client,
                &self.transport,
                &mut self.inspector_ui,
                &mut self.motion,
                &mut reset_popover,
            );
            if reset_popover {
                self.reset_popover_drag();
            }
            if driver.is_active() {
                self.ui_test_driver = Some(driver);
            }
        }
        self.sync_selection_transitions();

        let desired_window_theme = match self.client.color_scheme_pref {
            ColorSchemePreference::System => egui::SystemTheme::SystemDefault,
            ColorSchemePreference::Light => egui::SystemTheme::Light,
            ColorSchemePreference::Dark => egui::SystemTheme::Dark,
        };
        if self.last_window_theme != Some(desired_window_theme) {
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(desired_window_theme));
            self.last_window_theme = Some(desired_window_theme);
        }

        let os_dark = ctx.system_theme() == Some(egui::Theme::Dark);
        let is_dark = self.client.color_scheme_pref.is_dark(os_dark);
        let theme = ResolvedTheme::for_dark(is_dark);
        theme::apply_egui_visuals(ctx, &theme);

        let is_comparing = self.client.is_comparing_variants();
        let is_inspector_visible = !is_comparing && self.client.selected_node_id.is_some();
        let is_side_panel_visible =
            is_inspector_visible && self.client.presentation == InspectorPresentation::SidePanel;
        let is_popover_visible =
            is_inspector_visible && self.client.presentation == InspectorPresentation::Popover;

        self.sync_outward_side_panel_window_size(ctx, is_side_panel_visible);

        // Determine if pointer is currently inside an overlay so canvas clicks don't bleed through.
        let pointer_pos = ctx.pointer_latest_pos();
        let pointer_over_overlay = pointer_pos.is_some_and(|p| {
            self.last_hud_rect.is_some_and(|r| r.contains(p))
                || (is_popover_visible && self.last_popover_rect.is_some_and(|r| r.contains(p)))
        });
        if !is_popover_visible {
            self.last_popover_rect = None;
        }

        let mut canvas_rect = ctx.screen_rect();
        let mut side_panel_output = None;

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme.canvas_bg))
            .show(ctx, |ui| {
                let total_rect = ui.max_rect();
                let side_w = if is_side_panel_visible {
                    RefinelPopoverLayout::DEFAULT_WIDTH.min((total_rect.width() * 0.55).max(240.0))
                } else {
                    0.0
                };
                canvas_rect = Rect::from_min_max(
                    total_rect.min,
                    pos2((total_rect.max.x - side_w).max(total_rect.min.x + 120.0), total_rect.max.y),
                );

                // Main canvas workspace
                let mut canvas_ui = ui.new_child(egui::UiBuilder::new().max_rect(canvas_rect));
                canvas_ui.set_clip_rect(canvas_rect);

                if is_comparing {
                    let comp_msgs = comparison::render_comparison(
                        &mut canvas_ui,
                        canvas_rect,
                        &self.client,
                        &theme,
                        &mut self.fonts,
                        &mut self.motion,
                        &mut self.text_buffers,
                    );
                    for msg in comp_msgs {
                        self.transport.send(msg);
                    }
                } else if let Some(snapshot) = self.client.snapshot.clone() {
                    self.node_rects.clear();
                    let config = RenderConfig {
                        scope_id: "main",
                        allow_editing: true,
                        apply_live_overrides: true,
                        block_edit_clicks: pointer_over_overlay,
                        root_corner_radius: 0.0,
                    };
                    let events = renderer::render_tree(
                        &mut canvas_ui,
                        canvas_rect,
                        &snapshot.tree,
                        &self.client,
                        &theme,
                        &mut self.fonts,
                        &mut self.motion,
                        &mut self.text_buffers,
                        &config,
                        &mut self.node_rects,
                    );
                    for ev in events {
                        match ev {
                            RenderEvent::InvokeAction { action, args } => {
                                self.transport
                                    .send(ClientMessage::InvokeAction { action, args });
                            }
                            RenderEvent::SetState { name, value } => {
                                self.transport.send(ClientMessage::SetState { name, value });
                            }
                            RenderEvent::SelectNode { node_id } => {
                                let msg = self.client.select_node(Some(node_id), None, None);
                                self.transport.send(msg);
                            }
                        }
                    }
                } else {
                    render_connecting_placeholder(
                        &mut canvas_ui,
                        canvas_rect,
                        self.client.connection_state.label(),
                        &theme,
                    );
                }

                // Docked Outward Side Panel
                if is_side_panel_visible {
                    let panel_rect = Rect::from_min_max(
                        pos2(canvas_rect.max.x, total_rect.min.y),
                        total_rect.max,
                    );
                    theme::paint_elevated_surface(
                        ui.painter(),
                        panel_rect,
                        0,
                        theme.side_panel_surface,
                        &[theme.side_panel_shadow()],
                    );
                    let mut panel_ui = ui.new_child(egui::UiBuilder::new().max_rect(panel_rect));
                    panel_ui.set_clip_rect(panel_rect);
                    side_panel_output = Some(inspector::render_inspector_contents(
                        &mut panel_ui,
                        &mut self.client,
                        &mut self.inspector_ui,
                        &theme,
                        &self.fonts,
                        &mut self.motion,
                        InspectorPresentation::SidePanel,
                    ));
                }
            });

        if let Some(out) = side_panel_output {
            self.apply_inspector_output(out);
        }

        // Floating HUD & Popover & Bottom Toast
        self.render_floating_hud(ctx, canvas_rect, &theme);

        if is_popover_visible
            && let Some(selected_id) = self.client.selected_node_id.clone()
        {
            self.render_floating_popover(ctx, canvas_rect, &selected_id, &theme);
        }

        self.render_toast(ctx, canvas_rect, &theme);

        // Flush any newly loaded custom OS fonts to egui.
        self.fonts.apply_if_dirty(ctx);

        // Zero idle CPU: only request repaints while springs are active or a timed task is pending.
        if self.motion.should_repaint() {
            ctx.request_repaint();
        } else {
            let mut next_wake: Option<Duration> = None;
            if let Some(deadline) = self.client.next_debounced_deadline() {
                let wait = deadline.saturating_duration_since(now);
                next_wake = Some(next_wake.map_or(wait, |cur| cur.min(wait)));
            }
            if let Some(ref toast) = self.client.toast {
                let end = toast.created_at + toast.duration;
                let wait = end.saturating_duration_since(now);
                next_wake = Some(next_wake.map_or(wait, |cur| cur.min(wait)));
            }
            if let Some(wait) = next_wake {
                ctx.request_repaint_after(wait.max(Duration::from_millis(16)));
            }
        }
    }
}

fn render_connecting_placeholder(
    ui: &mut egui::Ui,
    canvas_rect: Rect,
    status_label: &str,
    theme: &ResolvedTheme,
) {
    let center = canvas_rect.center();
    let icon_rect = Rect::from_center_size(pos2(center.x, center.y - 18.0), Vec2::splat(26.0));
    icons::paint_icon(ui.painter(), icon_rect, Icon::Wifi, theme.text_secondary);

    let font = FontId::new(13.5, FontFamily::Proportional);
    ui.painter().text(
        pos2(center.x, center.y + 14.0),
        egui::Align2::CENTER_CENTER,
        status_label,
        font,
        theme.text_secondary,
    );
}
