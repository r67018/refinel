use crate::client::GuiClientState;
use crate::fonts::{self, RefinelWeight, FontRegistry};
use crate::motion::{MotionStore, SpringSpec};
use crate::theme::{self, ResolvedTheme};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Rect, Sense, Shape, Shadow, Ui, Vec2,
    pos2, vec2,
};
use refinel_core::{AlignAnchor, AxisAlign, RenderNode, ResolvedPropValue, RuntimeValue};
use std::collections::{HashMap, VecDeque};

/// Events produced by interacting with the rendered S-expr tree in Run or Edit mode.
#[derive(Debug, Clone)]
pub enum RenderEvent {
    InvokeAction {
        action: String,
        args: Vec<RuntimeValue>,
    },
    SetState {
        name: String,
        value: RuntimeValue,
    },
    SelectNode {
        node_id: String,
    },
}

/// Echo-reconciling local text buffers so live `text-field` typing never stutters or loses keys.
#[derive(Debug, Default)]
pub struct TextFieldBufferStore {
    entries: HashMap<String, TextFieldEntry>,
}

#[derive(Debug, Default)]
struct TextFieldEntry {
    state_name: Option<String>,
    local_text: String,
    pending_echoes: VecDeque<String>,
    last_external: String,
}

impl TextFieldBufferStore {
    pub fn sync_and_get_mut(
        &mut self,
        key: &str,
        state_name: Option<&str>,
        external_value: &str,
    ) -> &mut String {
        let entry = self.entries.entry(key.to_string()).or_insert_with(|| TextFieldEntry {
            state_name: state_name.map(ToOwned::to_owned),
            local_text: external_value.to_string(),
            pending_echoes: VecDeque::new(),
            last_external: external_value.to_string(),
        });

        if entry.state_name.as_deref() != state_name {
            entry.state_name = state_name.map(ToOwned::to_owned);
            entry.pending_echoes.clear();
            entry.local_text = external_value.to_string();
            entry.last_external = external_value.to_string();
            return &mut entry.local_text;
        }

        if entry.last_external != external_value {
            entry.last_external = external_value.to_string();
            if let Some(idx) = entry
                .pending_echoes
                .iter()
                .position(|pending| pending == external_value)
            {
                for _ in 0..=idx {
                    entry.pending_echoes.pop_front();
                }
            } else {
                entry.pending_echoes.clear();
                if entry.local_text != external_value {
                    entry.local_text = external_value.to_string();
                }
            }
        }

        &mut entry.local_text
    }

    pub fn record_local_edit(&mut self, key: &str, new_value: String) {
        if let Some(entry) = self.entries.get_mut(key) {
            entry.pending_echoes.push_back(new_value);
            while entry.pending_echoes.len() > 32 {
                entry.pending_echoes.pop_front();
            }
        }
    }
}

pub struct RenderConfig<'a> {
    pub scope_id: &'a str,
    pub allow_editing: bool,
    pub apply_live_overrides: bool,
    pub block_edit_clicks: bool,
    pub root_corner_radius: f32,
}

#[derive(Debug, Clone)]
struct MeasuredNode {
    size: Vec2,
    children: Vec<MeasuredNode>,
}

/// Renders a Refinel `RenderNode` tree inside `canvas_rect` with SwiftUI visual parity.
/// Records every node's screen-space `egui::Rect` into `node_rects` for popover anchoring.
#[allow(clippy::too_many_arguments)]
pub fn render_tree(
    ui: &mut Ui,
    canvas_rect: Rect,
    root: &RenderNode,
    client: &GuiClientState,
    theme: &ResolvedTheme,
    fonts_reg: &mut FontRegistry,
    motion: &mut MotionStore,
    text_buffers: &mut TextFieldBufferStore,
    config: &RenderConfig<'_>,
    node_rects: &mut HashMap<String, Rect>,
) -> Vec<RenderEvent> {
    let mut events = Vec::new();
    let is_edit_mode = config.allow_editing && client.is_edit_mode();

    // Pass 1: Measure subtree intrinsic dimensions so SwiftUI centering & alignment match pixel-for-pixel.
    let measured = measure_node(
        ui,
        root,
        canvas_rect.size(),
        true,
        client,
        fonts_reg,
        config.apply_live_overrides,
    );

    // Pass 2: Paint recursively, collecting rects and DFS paint order for deepest-first Edit hit-testing.
    let mut paint_order: Vec<(String, Rect, f32, bool)> = Vec::new();
    let mut ctx_bundle = PaintCtx {
        client,
        theme,
        fonts_reg,
        motion,
        text_buffers,
        config,
        is_edit_mode,
        node_rects,
        paint_order: &mut paint_order,
        events: &mut events,
    };

    paint_node(ui, root, &measured, canvas_rect, true, &mut ctx_bundle);

    // Edit Mode overlay pass: deepest-first hover wash, selection wash, and floating solid blue ID pill.
    if is_edit_mode {
        let pointer_pos = ui.ctx().pointer_latest_pos();
        let pointer_in_canvas = pointer_pos.is_some_and(|p| canvas_rect.contains(p));
        let hovered_id = if pointer_in_canvas && !config.block_edit_clicks {
            pointer_pos.and_then(|pos| {
                paint_order
                    .iter()
                    .rev()
                    .find(|(_, rect, _, _)| rect.width() > 0.5 && rect.height() > 0.5 && rect.contains(pos))
                    .map(|(id, _, _, _)| id.clone())
            })
        } else {
            None
        };

        // Detect primary click inside canvas to select deepest node.
        let primary_clicked = !config.block_edit_clicks
            && pointer_in_canvas
            && ui.input(|i| i.pointer.primary_clicked());

        if primary_clicked
            && let Some(ref target_id) = hovered_id
        {
            events.push(RenderEvent::SelectNode {
                node_id: target_id.clone(),
            });
        }

        // Paint hover & selection highlights (ZERO border strokes!).
        let selected_id = client.selected_node_id.as_deref();
        for (id, rect, radius, _is_root) in &paint_order {
            let is_selected = selected_id == Some(id.as_str());
            let is_hovered = !is_selected && hovered_id.as_deref() == Some(id.as_str());

            let hover_alpha = motion.animate(
                &format!("edit_hover:{id}"),
                if is_hovered { 1.0 } else { 0.0 },
                SpringSpec::interactive(),
            );
            let select_alpha = motion.animate(
                &format!("edit_select:{id}"),
                if is_selected { 1.0 } else { 0.0 },
                SpringSpec::snappy(),
            );

            let cr = CornerRadius::same((*radius).max(6.0).round().clamp(0.0, 40.0) as u8);

            if hover_alpha > 0.01 {
                ui.painter().rect_filled(
                    *rect,
                    cr,
                    theme::with_alpha_scale(theme.hover_wash, hover_alpha),
                );
            }

            if select_alpha > 0.01 {
                ui.painter().rect_filled(
                    *rect,
                    cr,
                    theme::with_alpha_scale(theme.selection_wash, select_alpha),
                );
            }
        }

        // Paint floating solid Apple-blue node ID capsule pill above the selected node.
        if let Some(sel_id) = selected_id
            && let Some((_, rect, _, is_root)) = paint_order.iter().find(|(id, _, _, _)| id == sel_id)
        {
            let pop = motion.animate_from(
                &format!("sel_pill_pop:{sel_id}"),
                0.0,
                1.0,
                SpringSpec::snappy(),
            );
            let scale = 0.86 + 0.14 * pop;
            let font = FontId::new(10.5, FontFamily::Monospace);
            let galley = ui.fonts(|f| f.layout_no_wrap(sel_id.to_string(), font, theme.on_accent));
            let pill_size = vec2(galley.size().x + 16.0, 20.0) * scale;
            let anchor = if *is_root {
                pos2(rect.min.x + 10.0, rect.min.y + 10.0)
            } else {
                let min_px = canvas_rect.min.x + 8.0;
                let max_px = (canvas_rect.max.x - pill_size.x - 8.0).max(min_px);
                let pill_x = rect.min.x.clamp(min_px, max_px);
                let pill_y = (rect.min.y - pill_size.y - 8.0).max(canvas_rect.min.y + 8.0);
                pos2(pill_x, pill_y)
            };
            let pill_rect = Rect::from_min_size(anchor, pill_size);
            let pill_cr = CornerRadius::same((pill_rect.height() * 0.5).round() as u8);
            let alpha_factor = pop.clamp(0.0, 1.0);

            let shadow = Shadow {
                offset: [0, 2],
                blur: 6,
                spread: 0,
                color: Color32::from_black_alpha((44.0 * alpha_factor).round() as u8),
            };
            ui.painter().add(Shape::from(shadow.as_shape(pill_rect, pill_cr)));
            ui.painter().rect_filled(
                pill_rect,
                pill_cr,
                theme::with_alpha_scale(theme.accent, alpha_factor),
            );
            let text_pos = pos2(
                pill_rect.center().x - galley.size().x * 0.5,
                pill_rect.center().y - galley.size().y * 0.5,
            );
            ui.painter().galley(
                text_pos,
                galley,
                theme::with_alpha_scale(theme.on_accent, alpha_factor),
            );
        }
    }

    events
}

struct PaintCtx<'a> {
    client: &'a GuiClientState,
    theme: &'a ResolvedTheme,
    fonts_reg: &'a mut FontRegistry,
    motion: &'a mut MotionStore,
    text_buffers: &'a mut TextFieldBufferStore,
    config: &'a RenderConfig<'a>,
    is_edit_mode: bool,
    node_rects: &'a mut HashMap<String, Rect>,
    paint_order: &'a mut Vec<(String, Rect, f32, bool)>,
    events: &'a mut Vec<RenderEvent>,
}

fn node_props(
    node: &RenderNode,
    client: &GuiClientState,
    apply_live_overrides: bool,
) -> HashMap<String, ResolvedPropValue> {
    if apply_live_overrides {
        client.effective_props(node)
    } else {
        node.props
            .iter()
            .map(|p| (p.name.clone(), p.value.clone()))
            .collect()
    }
}

fn measure_node(
    ui: &Ui,
    node: &RenderNode,
    avail: Vec2,
    is_root: bool,
    client: &GuiClientState,
    fonts_reg: &mut FontRegistry,
    apply_live_overrides: bool,
) -> MeasuredNode {
    let props = node_props(node, client, apply_live_overrides);

    match node.kind.as_str() {
        "vstack" => {
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let gap = number_val(props.get("gap")).unwrap_or(0.0);
            let inner_avail = vec2(
                (avail.x - padding * 2.0).max(0.0),
                (avail.y - padding * 2.0).max(0.0),
            );
            let mut children = Vec::with_capacity(node.children.len());
            let mut max_w: f32 = 0.0;
            let mut total_h: f32 = 0.0;
            for (idx, child) in node.children.iter().enumerate() {
                let m = measure_node(
                    ui,
                    child,
                    inner_avail,
                    false,
                    client,
                    fonts_reg,
                    apply_live_overrides,
                );
                max_w = max_w.max(m.size.x);
                total_h += m.size.y;
                if idx + 1 < node.children.len() {
                    total_h += gap;
                }
                children.push(m);
            }
            let intrinsic = vec2(max_w + padding * 2.0, total_h + padding * 2.0);
            let sized = apply_explicit_size(intrinsic, &props, avail, is_root);
            MeasuredNode {
                size: sized,
                children,
            }
        }
        "hstack" => {
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let gap = number_val(props.get("gap")).unwrap_or(0.0);
            let inner_avail = vec2(
                (avail.x - padding * 2.0).max(0.0),
                (avail.y - padding * 2.0).max(0.0),
            );
            let mut children = Vec::with_capacity(node.children.len());
            let mut total_w: f32 = 0.0;
            let mut max_h: f32 = 0.0;
            for (idx, child) in node.children.iter().enumerate() {
                let m = measure_node(
                    ui,
                    child,
                    inner_avail,
                    false,
                    client,
                    fonts_reg,
                    apply_live_overrides,
                );
                total_w += m.size.x;
                max_h = max_h.max(m.size.y);
                if idx + 1 < node.children.len() {
                    total_w += gap;
                }
                children.push(m);
            }
            let intrinsic = vec2(total_w + padding * 2.0, max_h + padding * 2.0);
            let sized = apply_explicit_size(intrinsic, &props, avail, is_root);
            MeasuredNode {
                size: sized,
                children,
            }
        }
        "box" => {
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let inner_avail = vec2(
                (avail.x - padding * 2.0).max(0.0),
                (avail.y - padding * 2.0).max(0.0),
            );
            let mut children = Vec::with_capacity(node.children.len());
            let mut max_w: f32 = 0.0;
            let mut max_h: f32 = 0.0;
            for child in &node.children {
                let m = measure_node(
                    ui,
                    child,
                    inner_avail,
                    false,
                    client,
                    fonts_reg,
                    apply_live_overrides,
                );
                max_w = max_w.max(m.size.x);
                max_h = max_h.max(m.size.y);
                children.push(m);
            }
            let intrinsic = if node.children.is_empty() {
                vec2(0.0, 0.0)
            } else {
                vec2(max_w + padding * 2.0, max_h + padding * 2.0)
            };
            let sized = apply_explicit_size(intrinsic, &props, avail, is_root);
            MeasuredNode {
                size: sized,
                children,
            }
        }
        "text" => {
            let text = string_val(props.get("value")).unwrap_or_default();
            let size = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
            let weight = RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Regular);
            let (family, _) = fonts_reg.resolve_family(ui.ctx(), props.get("font"), weight);
            let font_id = FontId::new(size, family);
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let wrap_w = (number_val(props.get("width")).unwrap_or(avail.x) - padding * 2.0).max(20.0);
            let galley = ui.fonts(|f| f.layout(text, font_id, Color32::WHITE, wrap_w));
            let intrinsic = vec2(
                galley.size().x + padding * 2.0,
                galley.size().y.max(size * 1.2) + padding * 2.0,
            );
            let sized = apply_explicit_size(intrinsic, &props, avail, is_root);
            MeasuredNode {
                size: sized,
                children: Vec::new(),
            }
        }
        "button" => {
            let label = string_val(props.get("label")).unwrap_or_default();
            let size = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
            let weight = RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Medium);
            let (family, _) = fonts_reg.resolve_family(ui.ctx(), props.get("font"), weight);
            let font_id = FontId::new(size, family);
            let galley = ui.fonts(|f| f.layout_no_wrap(label, font_id, Color32::WHITE));
            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None => (16.0, 10.0),
            };
            let intrinsic = vec2(
                galley.size().x + pad_x * 2.0,
                galley.size().y.max(size * 1.2) + pad_y * 2.0,
            );
            let sized = apply_explicit_size(intrinsic, &props, avail, is_root);
            MeasuredNode {
                size: sized,
                children: Vec::new(),
            }
        }
        "text-field" => {
            let size = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None => (12.0, 10.0),
            };
            // Match SwiftUI `TextField` layout: span full available container inner width unless `:width` is set.
            let default_w = avail.x.max(80.0);
            let line_h = (size * 1.32).max(20.0);
            let intrinsic = vec2(default_w, line_h + pad_y * 2.0);
            let _ = pad_x;
            let sized = apply_explicit_size(intrinsic, &props, avail, is_root);
            MeasuredNode {
                size: sized,
                children: Vec::new(),
            }
        }
        "if" => {
            if let Some(active_child) = node.children.first() {
                let m = measure_node(
                    ui,
                    active_child,
                    avail,
                    is_root,
                    client,
                    fonts_reg,
                    apply_live_overrides,
                );
                MeasuredNode {
                    size: m.size,
                    children: vec![m],
                }
            } else {
                MeasuredNode {
                    size: Vec2::ZERO,
                    children: Vec::new(),
                }
            }
        }
        _ => MeasuredNode {
            size: vec2(80.0, 24.0),
            children: Vec::new(),
        },
    }
}

fn apply_explicit_size(
    intrinsic: Vec2,
    props: &HashMap<String, ResolvedPropValue>,
    avail: Vec2,
    is_root: bool,
) -> Vec2 {
    let percent = |prop: &str| match props.get(prop) {
        Some(ResolvedPropValue::Percent { value }) => Some(*value as f32 / 100.0),
        _ => None,
    };
    let w = number_val(props.get("width"))
        .or_else(|| percent("width").map(|p| avail.x * p))
        .unwrap_or(intrinsic.x);
    let h = number_val(props.get("height"))
        .or_else(|| percent("height").map(|p| avail.y * p))
        .unwrap_or(intrinsic.y);
    let base = if is_root {
        vec2(avail.x.max(w), avail.y.max(h))
    } else {
        vec2(w, h)
    };
    let margin = number_val(props.get("margin")).unwrap_or(0.0);
    if margin > 0.0 {
        base + vec2(margin * 2.0, margin * 2.0)
    } else {
        base
    }
}

fn paint_node(
    ui: &mut Ui,
    node: &RenderNode,
    measured: &MeasuredNode,
    rect: Rect,
    is_root: bool,
    ctx: &mut PaintCtx<'_>,
) {
    let props = node_props(node, ctx.client, ctx.config.apply_live_overrides);
    let margin = number_val(props.get("margin")).unwrap_or(0.0);
    let rect = if margin > 0.0 { rect.shrink(margin) } else { rect };
    let raw_radius = number_val(props.get("radius")).unwrap_or(0.0);
    let radius = if is_root && ctx.config.root_corner_radius > 0.0 {
        raw_radius.max(ctx.config.root_corner_radius)
    } else {
        raw_radius
    };

    if node.kind == "if" {
        if let (Some(active_child), Some(child_m)) = (node.children.first(), measured.children.first())
        {
            paint_node(ui, active_child, child_m, rect, is_root, ctx);
        }
        return;
    }

    if !node.id.is_empty() {
        ctx.node_rects.insert(node.id.clone(), rect);
        ctx.paint_order
            .push((node.id.clone(), rect, radius, is_root));
    }

    match node.kind.as_str() {
        "vstack" => {
            paint_container_bg(ui, rect, &props, radius, ctx.theme);
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let gap = number_val(props.get("gap")).unwrap_or(0.0);
            let anchor = AlignAnchor::from_keyword(keyword_val(props.get("align")));
            let inner = rect.shrink(padding);

            let total_children_h: f32 = measured.children.iter().map(|c| c.size.y).sum::<f32>()
                + gap * measured.children.len().saturating_sub(1) as f32;
            let mut cursor_y = match anchor.vertical {
                AxisAlign::Start => inner.min.y,
                AxisAlign::End => (inner.max.y - total_children_h).max(inner.min.y),
                AxisAlign::Center => {
                    if total_children_h > inner.height() {
                        inner.min.y
                    } else {
                        inner.center().y - total_children_h * 0.5
                    }
                }
            };

            for (child, child_m) in node.children.iter().zip(measured.children.iter()) {
                let child_x = match anchor.horizontal {
                    AxisAlign::Start => inner.min.x,
                    AxisAlign::End => inner.max.x - child_m.size.x,
                    AxisAlign::Center => inner.center().x - child_m.size.x * 0.5,
                };
                let child_rect = Rect::from_min_size(pos2(child_x, cursor_y), child_m.size);
                paint_node(ui, child, child_m, child_rect, false, ctx);
                cursor_y += child_m.size.y + gap;
            }
        }
        "hstack" => {
            paint_container_bg(ui, rect, &props, radius, ctx.theme);
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let gap = number_val(props.get("gap")).unwrap_or(0.0);
            let anchor = AlignAnchor::from_keyword(keyword_val(props.get("align")));
            let inner = rect.shrink(padding);

            let total_children_w: f32 = measured.children.iter().map(|c| c.size.x).sum::<f32>()
                + gap * measured.children.len().saturating_sub(1) as f32;
            let mut cursor_x = match anchor.horizontal {
                AxisAlign::Start => inner.min.x,
                AxisAlign::End => (inner.max.x - total_children_w).max(inner.min.x),
                AxisAlign::Center => {
                    if total_children_w > inner.width() {
                        inner.min.x
                    } else {
                        inner.center().x - total_children_w * 0.5
                    }
                }
            };

            for (child, child_m) in node.children.iter().zip(measured.children.iter()) {
                let child_y = match anchor.vertical {
                    AxisAlign::Start => inner.min.y,
                    AxisAlign::End => inner.max.y - child_m.size.y,
                    AxisAlign::Center => inner.center().y - child_m.size.y * 0.5,
                };
                let child_rect = Rect::from_min_size(pos2(cursor_x, child_y), child_m.size);
                paint_node(ui, child, child_m, child_rect, false, ctx);
                cursor_x += child_m.size.x + gap;
            }
        }
        "box" => {
            paint_container_bg(ui, rect, &props, radius, ctx.theme);
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let anchor = AlignAnchor::from_keyword(keyword_val(props.get("align")));
            let inner = rect.shrink(padding);

            for (child, child_m) in node.children.iter().zip(measured.children.iter()) {
                let (cx, cy) = align_box_child(inner, child_m.size, anchor);
                let child_rect = Rect::from_min_size(pos2(cx, cy), child_m.size);
                paint_node(ui, child, child_m, child_rect, false, ctx);
            }
        }
        "text" => {
            paint_container_bg(ui, rect, &props, radius, ctx.theme);
            let text = string_val(props.get("value")).unwrap_or_default();
            let size = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
            let weight = RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Regular);
            let (family, has_native_w) =
                ctx.fonts_reg.resolve_family(ui.ctx(), props.get("font"), weight);
            let fg = color_val(props.get("color"), ctx.theme).unwrap_or(ctx.theme.text_primary);
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let align = keyword_val(props.get("align")).unwrap_or("leading");
            let inner = rect.shrink(padding);

            let font_id = FontId::new(size, family);
            let galley = ui.fonts(|f| f.layout(text, font_id, fg, inner.width().max(20.0)));
            let tx = match align.to_ascii_lowercase().as_str() {
                "center" => inner.center().x - galley.size().x * 0.5,
                "trailing" | "right" => inner.max.x - galley.size().x,
                _ => inner.min.x,
            };
            let ty = inner.center().y - galley.size().y * 0.5;
            fonts::paint_weighted_galley(
                ui.painter(),
                pos2(tx, ty),
                galley,
                fg,
                weight,
                size,
                has_native_w,
            );
        }
        "button" => {
            let label = string_val(props.get("label")).unwrap_or_default();
            let size = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
            let weight = RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Medium);
            let (family, has_native_w) =
                ctx.fonts_reg.resolve_family(ui.ctx(), props.get("font"), weight);
            let fg = color_val(props.get("color"), ctx.theme).unwrap_or(ctx.theme.text_primary);
            let bg = color_val(props.get("bg"), ctx.theme);
            let action_name = action_val(props.get("on-tap"));

            let btn_id = ui.id().with((ctx.config.scope_id, "btn", &node.id));
            let sense = if ctx.is_edit_mode {
                Sense::hover()
            } else {
                Sense::click()
            };
            let resp = ui.interact(rect, btn_id, sense);

            let anim_key_base = format!("node_btn:{}:{}", ctx.config.scope_id, node.id);
            let hover_t = ctx.motion.animate(
                &format!("{anim_key_base}:hover"),
                if !ctx.is_edit_mode && resp.hovered() {
                    1.0
                } else {
                    0.0
                },
                SpringSpec::interactive(),
            );
            let scale = ctx.motion.animate(
                &format!("{anim_key_base}:scale"),
                if !ctx.is_edit_mode && resp.is_pointer_button_down_on() {
                    0.965
                } else {
                    1.0
                },
                SpringSpec::interactive(),
            );

            let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
            let cr = CornerRadius::same(radius.round().clamp(0.0, 48.0) as u8);

            if let Some(base_bg) = bg {
                let hover_tint = if ctx.theme.is_dark {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                };
                let fill = theme::lerp_color(base_bg, hover_tint, hover_t * 0.06);
                ui.painter().rect_filled(draw_rect, cr, fill);
            } else if hover_t > 0.01 {
                ui.painter().rect_filled(
                    draw_rect,
                    cr,
                    theme::with_alpha_scale(ctx.theme.control_fill, hover_t),
                );
            }

            let font_id = FontId::new(size, family);
            let galley = ui.fonts(|f| f.layout_no_wrap(label, font_id, fg));
            let text_pos = pos2(
                draw_rect.center().x - galley.size().x * 0.5,
                draw_rect.center().y - galley.size().y * 0.5,
            );
            fonts::paint_weighted_galley(
                ui.painter(),
                text_pos,
                galley,
                fg,
                weight,
                size,
                has_native_w,
            );

            if !ctx.is_edit_mode
                && resp.clicked()
                && let Some(action) = action_name
            {
                ctx.events.push(RenderEvent::InvokeAction {
                    action: action.to_string(),
                    args: Vec::new(),
                });
            }
        }
        "text-field" => {
            let placeholder = string_val(props.get("placeholder")).unwrap_or_default();
            let bound = state_bind_val(props.get("bind"));
            let size = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
            let weight = RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Regular);
            let (family, has_native_w) =
                ctx.fonts_reg.resolve_family(ui.ctx(), props.get("font"), weight);
            let fg = color_val(props.get("color"), ctx.theme).unwrap_or(ctx.theme.text_primary);
            let bg = color_val(props.get("bg"), ctx.theme);
            let align_kw = keyword_val(props.get("align"));
            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None => (12.0, 10.0),
            };

            let cr = CornerRadius::same(radius.round().clamp(0.0, 48.0) as u8);
            if let Some(fill) = bg {
                ui.painter().rect_filled(rect, cr, fill);
            }

            let inner = Rect::from_min_max(
                pos2(rect.min.x + pad_x, rect.min.y + pad_y),
                pos2(
                    (rect.max.x - pad_x).max(rect.min.x + pad_x + 4.0),
                    (rect.max.y - pad_y).max(rect.min.y + pad_y + 4.0),
                ),
            );

            let buf_key = format!("{}:{}", ctx.config.scope_id, node.id);
            let state_name = bound.as_ref().map(|(name, _)| name.as_str());
            let ext_value = bound.as_ref().map(|(_, val)| val.as_str()).unwrap_or("");
            let font_id = FontId::new(size, family);
            let opt_fg = if has_native_w {
                fg
            } else {
                fonts::scale_alpha(fg, weight.optical_alpha_factor())
            };

            if ctx.is_edit_mode {
                // Non-interactive preview in Edit Mode so clicks select the text-field immediately.
                let display_text = if ext_value.is_empty() {
                    placeholder
                } else {
                    ext_value.to_string()
                };
                let display_color = if ext_value.is_empty() {
                    theme::with_alpha_scale(fg, 0.38)
                } else {
                    fg
                };
                let galley = ui.fonts(|f| f.layout_no_wrap(display_text, font_id, display_color));
                let tx = match align_kw.map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("center") => inner.center().x - galley.size().x * 0.5,
                    Some("trailing") | Some("right") => inner.max.x - galley.size().x,
                    _ => inner.min.x,
                };
                let ty = inner.center().y - galley.size().y * 0.5;
                let clipped = ui.painter().with_clip_rect(inner);
                fonts::paint_weighted_galley(
                    &clipped,
                    pos2(tx, ty),
                    galley,
                    display_color,
                    weight,
                    size,
                    has_native_w,
                );
            } else {
                let local_buf = ctx
                    .text_buffers
                    .sync_and_get_mut(&buf_key, state_name, ext_value);
                let prev_text = local_buf.clone();

                let h_align = match align_kw.map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("center") => Align::Center,
                    Some("trailing") | Some("right") => Align::Max,
                    _ => Align::Min,
                };

                let mut child_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inner)
                        .layout(egui::Layout::left_to_right(Align::Center)),
                );
                let hint_color = theme::with_alpha_scale(fg, 0.38);
                let output = egui::TextEdit::singleline(local_buf)
                    .id(ui.id().with((ctx.config.scope_id, "tf", &node.id)))
                    .frame(false)
                    .background_color(Color32::TRANSPARENT)
                    .font(font_id)
                    .text_color(opt_fg)
                    .hint_text(egui::RichText::new(placeholder).color(hint_color))
                    .horizontal_align(h_align)
                    .desired_width(inner.width())
                    .show(&mut child_ui);

                // Apply weight reinforcement directly over TextEdit galley for crisp 60fps weight feedback!
                if !local_buf.is_empty() {
                    let clipped = ui.painter().with_clip_rect(inner);
                    fonts::paint_weight_reinforcement(
                        &clipped,
                        output.galley_pos,
                        &output.galley,
                        fg,
                        weight,
                        size,
                        has_native_w,
                    );
                }

                if *local_buf != prev_text {
                    let updated = local_buf.clone();
                    ctx.text_buffers.record_local_edit(&buf_key, updated.clone());
                    if let Some((name, _)) = bound {
                        ctx.events.push(RenderEvent::SetState {
                            name,
                            value: RuntimeValue::Str(updated),
                        });
                    }
                }
            }
        }
        other => {
            let font_id = FontId::new(12.0, FontFamily::Monospace);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                other,
                font_id,
                ctx.theme.text_secondary,
            );
        }
    }
}

fn paint_container_bg(
    ui: &Ui,
    rect: Rect,
    props: &HashMap<String, ResolvedPropValue>,
    radius: f32,
    theme: &ResolvedTheme,
) {
    if let Some(bg) = color_val(props.get("bg"), theme) {
        let cr = CornerRadius::same(radius.round().clamp(0.0, 48.0) as u8);
        ui.painter().rect_filled(rect, cr, bg);
    }
}

fn align_box_child(inner: Rect, child_size: Vec2, anchor: AlignAnchor) -> (f32, f32) {
    let cx = inner.center().x - child_size.x * 0.5;
    let cy = inner.center().y - child_size.y * 0.5;
    let left = inner.min.x;
    let right = inner.max.x - child_size.x;
    let top = inner.min.y;
    let bottom = inner.max.y - child_size.y;

    let x = match anchor.horizontal {
        AxisAlign::Start => left,
        AxisAlign::Center => cx,
        AxisAlign::End => right,
    };
    let y = match anchor.vertical {
        AxisAlign::Start => top,
        AxisAlign::Center => cy,
        AxisAlign::End => bottom,
    };
    (x, y)
}

fn string_val(val: Option<&ResolvedPropValue>) -> Option<String> {
    match val? {
        ResolvedPropValue::String { value } => Some(value.clone()),
        ResolvedPropValue::Number { value } => Some(format!("{value}")),
        ResolvedPropValue::Percent { value } => Some(format!("{value}%")),
        ResolvedPropValue::Bool { value } => Some(if *value { "true" } else { "false" }.to_string()),
        ResolvedPropValue::Keyword { value } => Some(value.clone()),
        ResolvedPropValue::StateBind { value, .. } => Some(value.clone()),
        ResolvedPropValue::Color { .. } | ResolvedPropValue::Action { .. } => None,
    }
}

fn number_val(val: Option<&ResolvedPropValue>) -> Option<f32> {
    match val? {
        ResolvedPropValue::Number { value } => Some(*value as f32),
        _ => None,
    }
}

fn keyword_val(val: Option<&ResolvedPropValue>) -> Option<&str> {
    match val? {
        ResolvedPropValue::Keyword { value } | ResolvedPropValue::String { value } => {
            Some(value.trim().trim_start_matches(':'))
        }
        _ => None,
    }
}

fn color_val(val: Option<&ResolvedPropValue>, theme: &ResolvedTheme) -> Option<Color32> {
    match val? {
        ResolvedPropValue::Color { light, dark } => {
            let hex = if theme.is_dark { dark } else { light };
            theme::parse_hex_color(hex)
        }
        ResolvedPropValue::String { value } => theme::parse_hex_color(value),
        _ => None,
    }
}

fn action_val(val: Option<&ResolvedPropValue>) -> Option<&str> {
    match val? {
        ResolvedPropValue::Action { name } => Some(name.as_str()),
        _ => None,
    }
}

fn state_bind_val(val: Option<&ResolvedPropValue>) -> Option<(String, String)> {
    match val? {
        ResolvedPropValue::StateBind { state_name, value } => {
            Some((state_name.clone(), value.clone()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_box_child_supports_leading_center_and_trailing() {
        let inner = Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 100.0));
        let child = Vec2::new(40.0, 20.0);
        assert_eq!(
            align_box_child(inner, child, AlignAnchor::LEADING),
            (0.0, 40.0)
        );
        assert_eq!(
            align_box_child(inner, child, AlignAnchor::CENTER),
            (80.0, 40.0)
        );
        assert_eq!(
            align_box_child(
                inner,
                child,
                AlignAnchor::new(AxisAlign::End, AxisAlign::End)
            ),
            (160.0, 80.0)
        );
    }
}
