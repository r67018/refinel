use crate::backend::StudioClientState;
use crate::fonts::{RefinelWeight, FontCatalog};
use crate::icons::{Icon, lucide_icon};
use crate::text_input::{StudioTextInput, TextHorizontalAlign, TextInputStyle};
use crate::theme::{self, ResolvedTheme};
use refinel_core::{RenderNode, ResolvedPropValue, RuntimeValue};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Corners, Element, ElementId, Entity, FontWeight,
    GlobalElementId, Hsla, InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent,
    PathBuilder, Pixels, Point, SharedString, Style, Window, canvas, div, fill, point, prelude::*,
    px, relative, size,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::PI;
use std::rc::Rc;

/// Live geometry record captured from GPUI `canvas()` prepaint for every rendered node.
#[derive(Debug, Clone)]
pub struct NodeGeometry {
    pub id: String,
    pub kind: String,
    pub parent_id: Option<String>,
    pub child_ids: Vec<String>,
    pub bounds: Bounds<Pixels>,
    pub radius: f32,
    pub is_root: bool,
    pub is_container: bool,
    pub is_hstack: bool,
}

#[derive(Debug, Default)]
pub struct NodeBoundsRegistry {
    pub canvas_bounds: Option<Bounds<Pixels>>,
    pub nodes: HashMap<String, NodeGeometry>,
    pub paint_order: Vec<String>,
}

impl NodeBoundsRegistry {
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.paint_order.clear();
    }

    pub fn hit_test_deepest(&self, pos: Point<Pixels>) -> Option<&NodeGeometry> {
        if let Some(cb) = self.canvas_bounds
            && !cb.contains(&pos)
        {
            return None;
        }
        for id in self.paint_order.iter().rev() {
            if let Some(geom) = self.nodes.get(id)
                && f32::from(geom.bounds.size.width) > 0.5
                && f32::from(geom.bounds.size.height) > 0.5
                && geom.bounds.contains(&pos)
            {
                return Some(geom);
            }
        }
        None
    }

    pub fn is_descendant_of(&self, candidate_id: &str, ancestor_id: &str) -> bool {
        let mut cursor = Some(candidate_id);
        while let Some(cur) = cursor {
            if cur == ancestor_id {
                return true;
            }
            cursor = self
                .nodes
                .get(cur)
                .and_then(|g| g.parent_id.as_deref());
        }
        false
    }

    /// Computes live drag-reorder drop target (`target_parent_id`, `insert_index`, visual 3px indicator line).
    pub fn compute_drop_target(
        &self,
        dragged_node_id: &str,
        pointer: Point<Pixels>,
    ) -> Option<DropTargetPreview> {
        // Find deepest valid container under pointer that isn't the dragged node or its descendant.
        let container = self
            .paint_order
            .iter()
            .rev()
            .filter_map(|id| self.nodes.get(id))
            .find(|g| {
                g.is_container
                    && g.bounds.contains(&pointer)
                    && !self.is_descendant_of(&g.id, dragged_node_id)
            })?;

        let visible_children: Vec<&NodeGeometry> = container
            .child_ids
            .iter()
            .filter(|cid| cid.as_str() != dragged_node_id)
            .filter_map(|cid| self.nodes.get(cid))
            .filter(|g| {
                f32::from(g.bounds.size.width) > 1.0 && f32::from(g.bounds.size.height) > 1.0
            })
            .collect();

        if container.is_hstack {
            let mut insert_idx = visible_children.len();
            for (idx, child) in visible_children.iter().enumerate() {
                let mid_x = f32::from(child.bounds.origin.x) + f32::from(child.bounds.size.width) * 0.5;
                if f32::from(pointer.x) < mid_x {
                    insert_idx = idx;
                    break;
                }
            }
            let line_x = if visible_children.is_empty() {
                f32::from(container.bounds.origin.x) + f32::from(container.bounds.size.width) * 0.5
            } else if insert_idx == 0 {
                f32::from(visible_children[0].bounds.origin.x) - 5.0
            } else if insert_idx >= visible_children.len() {
                let last = visible_children[visible_children.len() - 1];
                f32::from(last.bounds.origin.x) + f32::from(last.bounds.size.width) + 5.0
            } else {
                let prev = visible_children[insert_idx - 1];
                let next = visible_children[insert_idx];
                (f32::from(prev.bounds.origin.x)
                    + f32::from(prev.bounds.size.width)
                    + f32::from(next.bounds.origin.x))
                    * 0.5
            };
            let top = visible_children
                .first()
                .map(|c| f32::from(c.bounds.origin.y) - 4.0)
                .unwrap_or_else(|| f32::from(container.bounds.origin.y) + 12.0);
            let bottom = visible_children
                .first()
                .map(|c| f32::from(c.bounds.origin.y) + f32::from(c.bounds.size.height) + 4.0)
                .unwrap_or_else(|| {
                    f32::from(container.bounds.origin.y) + f32::from(container.bounds.size.height) - 12.0
                });
            Some(DropTargetPreview {
                target_parent_id: container.id.clone(),
                index: insert_idx,
                line_bounds: Bounds::new(
                    point(px(line_x - 1.5), px(top)),
                    size(px(3.0), px((bottom - top).max(24.0))),
                ),
                horizontal: false,
            })
        } else {
            let mut insert_idx = visible_children.len();
            for (idx, child) in visible_children.iter().enumerate() {
                let mid_y = f32::from(child.bounds.origin.y) + f32::from(child.bounds.size.height) * 0.5;
                if f32::from(pointer.y) < mid_y {
                    insert_idx = idx;
                    break;
                }
            }
            let line_y = if visible_children.is_empty() {
                f32::from(container.bounds.origin.y) + f32::from(container.bounds.size.height) * 0.5
            } else if insert_idx == 0 {
                f32::from(visible_children[0].bounds.origin.y) - 6.0
            } else if insert_idx >= visible_children.len() {
                let last = visible_children[visible_children.len() - 1];
                f32::from(last.bounds.origin.y) + f32::from(last.bounds.size.height) + 6.0
            } else {
                let prev = visible_children[insert_idx - 1];
                let next = visible_children[insert_idx];
                (f32::from(prev.bounds.origin.y)
                    + f32::from(prev.bounds.size.height)
                    + f32::from(next.bounds.origin.y))
                    * 0.5
            };
            let left = visible_children
                .iter()
                .map(|c| f32::from(c.bounds.origin.x))
                .fold(f32::INFINITY, f32::min);
            let right = visible_children
                .iter()
                .map(|c| f32::from(c.bounds.origin.x) + f32::from(c.bounds.size.width))
                .fold(f32::NEG_INFINITY, f32::max);
            let (lx, rx) = if left.is_finite() && right.is_finite() {
                (left.min(right - 80.0), right.max(left + 80.0))
            } else {
                (
                    f32::from(container.bounds.origin.x) + 24.0,
                    f32::from(container.bounds.origin.x) + f32::from(container.bounds.size.width) - 24.0,
                )
            };
            Some(DropTargetPreview {
                target_parent_id: container.id.clone(),
                index: insert_idx,
                line_bounds: Bounds::new(
                    point(px(lx), px(line_y - 1.5)),
                    size(px((rx - lx).max(60.0)), px(3.0)),
                ),
                horizontal: true,
            })
        }
    }
}

#[derive(Debug, Clone)]
pub struct DropTargetPreview {
    pub target_parent_id: String,
    pub index: usize,
    pub line_bounds: Bounds<Pixels>,
    pub horizontal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpacingHandleKind {
    Padding,
    Gap,
}

/// Callbacks wired from `StudioView` into the canvas tree renderer.
pub struct CanvasCallbacks {
    pub on_invoke_action: Rc<dyn Fn(String, Vec<RuntimeValue>, &mut Window, &mut gpui::App)>,
    pub on_select_node: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_right_click_node: Rc<dyn Fn(String, Point<Pixels>, &mut Window, &mut gpui::App)>,
    pub on_start_node_drag: Rc<dyn Fn(String, Point<Pixels>, &mut Window, &mut gpui::App)>,
    pub on_start_spacing_drag:
        Rc<dyn Fn(String, SpacingHandleKind, f64, Point<Pixels>, &mut Window, &mut gpui::App)>,
}

pub struct CanvasRenderOptions<'a> {
    pub scope_id: &'a str,
    pub allow_editing: bool,
    pub apply_live_overrides: bool,
    pub root_corner_radius: f32,
    pub hovered_node_id: Option<&'a str>,
    pub active_drop_preview: Option<&'a DropTargetPreview>,
}

/// Renders a Refinel `RenderNode` tree inside GPUI with SwiftUI parity, live bounds tracking,
/// Edit Mode borderless elevation wash, spacing handles, and drag-reorder drop line.
#[allow(clippy::too_many_arguments)]
pub fn render_canvas_tree(
    root: &RenderNode,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    text_inputs: &HashMap<String, Entity<StudioTextInput>>,
    bounds_reg: Rc<RefCell<NodeBoundsRegistry>>,
    opts: &CanvasRenderOptions<'_>,
    callbacks: &CanvasCallbacks,
) -> AnyElement {
    let is_edit_mode = opts.allow_editing && client.is_edit_mode();
    let reg_for_canvas = Rc::clone(&bounds_reg);

    let tree_el = render_node(
        root,
        None,
        true,
        false,
        client,
        theme,
        fonts,
        text_inputs,
        &bounds_reg,
        opts,
        callbacks,
        is_edit_mode,
    );

    let scroll_wrap = div()
        .id(SharedString::from(format!("canvas_scroll:{}", opts.scope_id)))
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .child(tree_el);

    let mut container = div()
        .relative()
        .w_full()
        .h_full()
        .overflow_hidden()
        .when(opts.root_corner_radius > 0.0, |el| {
            el.rounded(px(opts.root_corner_radius))
        })
        .child(
            canvas(
                move |bounds, _, _| {
                    let mut reg = reg_for_canvas.borrow_mut();
                    reg.canvas_bounds = Some(bounds);
                    reg.paint_order.clear();
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .child(scroll_wrap);

    // Edit Mode overlay pass: dashed selection/hover outline surrounding the element,
    // floating solid blue node pill, container spacing/padding drag handles, and drag-reorder line.
    if is_edit_mode {
        let reg_overlay = Rc::clone(&bounds_reg);
        let selected_id = client.selected_node_id.clone();
        let hovered_id = opts.hovered_node_id.map(ToOwned::to_owned);
        let drop_preview = opts.active_drop_preview.cloned();
        let accent = theme.accent;
        let selection_outline = theme.selection_outline;
        let hover_outline = theme.hover_outline;
        let theme_copy = *theme;

        container = container.child(
            canvas(
                |_, _, _| {},
                move |canvas_bounds, _, window, _| {
                    let reg = reg_overlay.borrow();
                    for id in &reg.paint_order {
                        let Some(geom) = reg.nodes.get(id) else {
                            continue;
                        };
                        let is_selected = selected_id.as_deref() == Some(id.as_str());
                        let is_hovered =
                            !is_selected && !geom.is_root && hovered_id.as_deref() == Some(id.as_str());
                        if is_hovered {
                            let (outline_bounds, outline_radius) =
                                selection_outline_rect(geom, canvas_bounds);
                            paint_dashed_rounded_rect(
                                window,
                                outline_bounds,
                                outline_radius,
                                1.25,
                                5.0,
                                4.0,
                                hover_outline,
                            );
                        }
                        if is_selected {
                            let (outline_bounds, outline_radius) =
                                selection_outline_rect(geom, canvas_bounds);
                            paint_dashed_rounded_rect(
                                window,
                                outline_bounds,
                                outline_radius,
                                1.5,
                                5.5,
                                4.0,
                                selection_outline,
                            );
                        }
                    }

                    // Crisp 3px Apple-blue drag-reorder drop indicator line + end dots
                    if let Some(ref drop) = drop_preview {
                        let mut line_q = fill(drop.line_bounds, accent);
                        line_q.corner_radii = Corners::all(px(1.5));
                        window.paint_quad(line_q);

                        let (p1, p2) = if drop.horizontal {
                            let y = f32::from(drop.line_bounds.origin.y) + 1.5;
                            let x1 = f32::from(drop.line_bounds.origin.x);
                            let x2 = x1 + f32::from(drop.line_bounds.size.width);
                            ((x1, y), (x2, y))
                        } else {
                            let x = f32::from(drop.line_bounds.origin.x) + 1.5;
                            let y1 = f32::from(drop.line_bounds.origin.y);
                            let y2 = y1 + f32::from(drop.line_bounds.size.height);
                            ((x, y1), (x, y2))
                        };
                        for (dx, dy) in [p1, p2] {
                            let mut dot = fill(
                                Bounds::new(point(px(dx - 3.5), px(dy - 3.5)), size(px(7.0), px(7.0))),
                                accent,
                            );
                            dot.corner_radii = Corners::all(px(3.5));
                            window.paint_quad(dot);
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        );

        // Floating solid Apple-blue node ID pill (`10px` above selected node, clear of dashed border)
        // + on-canvas spacing handles
        if let Some(sel_id) = client.selected_node_id.as_deref() {
            let reg = bounds_reg.borrow();
            if let (Some(canvas_b), Some(geom)) = (reg.canvas_bounds, reg.nodes.get(sel_id)) {
                let rel_x = f32::from(geom.bounds.origin.x) - f32::from(canvas_b.origin.x);
                let rel_y = f32::from(geom.bounds.origin.y) - f32::from(canvas_b.origin.y);
                let gw = f32::from(geom.bounds.size.width);
                let gh = f32::from(geom.bounds.size.height);
                let cw = f32::from(canvas_b.size.width);
                let ch = f32::from(canvas_b.size.height);

                let pill_label = client.display_label_for_node_id(sel_id);
                let est_pill_w =
                    (pill_label.chars().count() as f32 * 6.5 + 18.0).clamp(42.0, 220.0);
                let (pill_x, pill_y) = if geom.is_root {
                    (14.0_f32, 14.0_f32)
                } else {
                    let px_clamped = rel_x.clamp(8.0, (cw - est_pill_w - 8.0).max(8.0));
                    let py_clamped = (rel_y - 20.0 - 10.0).clamp(8.0, (ch - 28.0).max(8.0));
                    (px_clamped, py_clamped)
                };

                container = container.child(
                    div()
                        .absolute()
                        .left(px(pill_x))
                        .top(px(pill_y))
                        .h(px(20.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(theme_copy.accent)
                        .shadow(theme_copy.pill_shadows())
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme_copy.on_accent)
                        .whitespace_nowrap()
                        .child(pill_label),
                );

                // On-canvas interactive spacing/padding drag handles for selected container (`vstack`/`hstack`/`box`)
                if geom.is_container
                    && let Some(sel_node) = client.selected_node()
                {
                    let eff_props = client.effective_props(sel_node);
                    let cur_padding = number_val(eff_props.get("padding")).unwrap_or(16.0) as f64;
                    let cur_gap = number_val(eff_props.get("gap")).unwrap_or(12.0) as f64;

                    // Right-edge padding handle capsule
                    let pad_x = (rel_x + gw - 14.0).clamp(12.0, (cw - 24.0).max(12.0));
                    let pad_y = (rel_y + gh * 0.5 - 16.0).clamp(12.0, (ch - 44.0).max(12.0));
                    let on_pad = Rc::clone(&callbacks.on_start_spacing_drag);
                    let sel_for_pad = sel_id.to_string();
                    container = container.child(
                        div()
                            .id(SharedString::from(format!("pad_handle:{sel_id}")))
                            .absolute()
                            .left(px(pad_x))
                            .top(px(pad_y))
                            .w(px(8.0))
                            .h(px(32.0))
                            .rounded_full()
                            .bg(theme_copy.accent)
                            .shadow(theme_copy.pill_shadows())
                            .cursor_col_resize()
                            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                                cx.stop_propagation();
                                on_pad(
                                    sel_for_pad.clone(),
                                    SpacingHandleKind::Padding,
                                    cur_padding,
                                    ev.position,
                                    window,
                                    cx,
                                );
                            }),
                    );

                    // Gap handle between first two visible children on stacks
                    if (sel_node.kind == "vstack" || sel_node.kind == "hstack")
                        && geom.child_ids.len() >= 2
                        && let (Some(c0), Some(c1)) = (
                            reg.nodes.get(&geom.child_ids[0]),
                            reg.nodes.get(&geom.child_ids[1]),
                        )
                    {
                        let on_gap = Rc::clone(&callbacks.on_start_spacing_drag);
                        let sel_for_gap = sel_id.to_string();
                        if geom.is_hstack {
                            let gx = ((f32::from(c0.bounds.origin.x)
                                + f32::from(c0.bounds.size.width)
                                + f32::from(c1.bounds.origin.x))
                                * 0.5)
                                - f32::from(canvas_b.origin.x)
                                - 3.0;
                            let gy = f32::from(c0.bounds.origin.y) - f32::from(canvas_b.origin.y)
                                + f32::from(c0.bounds.size.height) * 0.5
                                - 12.0;
                            container = container.child(
                                div()
                                    .id(SharedString::from(format!("gap_handle:{sel_id}")))
                                    .absolute()
                                    .left(px(gx))
                                    .top(px(gy))
                                    .w(px(6.0))
                                    .h(px(24.0))
                                    .rounded_full()
                                    .bg(theme_copy.accent)
                                    .shadow(theme_copy.pill_shadows())
                                    .cursor_col_resize()
                                    .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                                        cx.stop_propagation();
                                        on_gap(
                                            sel_for_gap.clone(),
                                            SpacingHandleKind::Gap,
                                            cur_gap,
                                            ev.position,
                                            window,
                                            cx,
                                        );
                                    }),
                            );
                        } else {
                            let gx = rel_x + gw * 0.5 - 16.0;
                            let gy = ((f32::from(c0.bounds.origin.y)
                                + f32::from(c0.bounds.size.height)
                                + f32::from(c1.bounds.origin.y))
                                * 0.5)
                                - f32::from(canvas_b.origin.y)
                                - 3.0;
                            container = container.child(
                                div()
                                    .id(SharedString::from(format!("gap_handle:{sel_id}")))
                                    .absolute()
                                    .left(px(gx))
                                    .top(px(gy))
                                    .w(px(32.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(theme_copy.accent)
                                    .shadow(theme_copy.pill_shadows())
                                    .cursor_row_resize()
                                    .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                                        cx.stop_propagation();
                                        on_gap(
                                            sel_for_gap.clone(),
                                            SpacingHandleKind::Gap,
                                            cur_gap,
                                            ev.position,
                                            window,
                                            cx,
                                        );
                                    }),
                            );
                        }
                    }
                }
            }
        }
    }

    container.into_any_element()
}

/// Computes the dashed selection/hover outline bounds and concentric corner radius around a node.
/// Non-root nodes receive an outward breathing gap; the root node is inset inside the viewport.
pub(crate) fn selection_outline_rect(
    geom: &NodeGeometry,
    canvas_bounds: Bounds<Pixels>,
) -> (Bounds<Pixels>, f32) {
    if geom.is_root {
        let inset = 4.0_f32;
        let x = f32::from(canvas_bounds.origin.x) + inset;
        let y = f32::from(canvas_bounds.origin.y) + inset;
        let w = (f32::from(canvas_bounds.size.width) - inset * 2.0).max(0.0);
        let h = (f32::from(canvas_bounds.size.height) - inset * 2.0).max(0.0);
        let r = if geom.radius > 0.5 {
            (geom.radius - inset).max(6.0)
        } else {
            8.0
        };
        return (Bounds::new(point(px(x), px(y)), size(px(w), px(h))), r);
    }

    let outset = 3.5_f32;
    let cx0 = f32::from(canvas_bounds.origin.x) + 1.5;
    let cy0 = f32::from(canvas_bounds.origin.y) + 1.5;
    let cx1 = f32::from(canvas_bounds.origin.x) + f32::from(canvas_bounds.size.width) - 1.5;
    let cy1 = f32::from(canvas_bounds.origin.y) + f32::from(canvas_bounds.size.height) - 1.5;

    let gx0 = f32::from(geom.bounds.origin.x);
    let gy0 = f32::from(geom.bounds.origin.y);
    let gx1 = gx0 + f32::from(geom.bounds.size.width);
    let gy1 = gy0 + f32::from(geom.bounds.size.height);

    let x0 = if gx0 >= cx0 {
        (gx0 - outset).max(cx0)
    } else {
        gx0 - outset
    };
    let y0 = if gy0 >= cy0 {
        (gy0 - outset).max(cy0)
    } else {
        gy0 - outset
    };
    let x1 = if gx1 <= cx1 {
        (gx1 + outset).min(cx1)
    } else {
        gx1 + outset
    };
    let y1 = if gy1 <= cy1 {
        (gy1 + outset).min(cy1)
    } else {
        gy1 + outset
    };

    let r = if geom.radius > 0.5 {
        geom.radius + outset
    } else {
        6.0
    };
    (
        Bounds::new(
            point(px(x0), px(y0)),
            size(px((x1 - x0).max(0.0)), px((y1 - y0).max(0.0))),
        ),
        r,
    )
}

/// Samples a closed rounded rectangle perimeter into evenly-distributed, mirror-symmetric dash
/// polylines that curve smoothly around corners with no seam discontinuity.
pub(crate) fn build_dashed_rounded_rect_segments(
    bounds: Bounds<Pixels>,
    radius: f32,
    target_dash: f32,
    target_gap: f32,
) -> Vec<Vec<(f32, f32)>> {
    let x0 = f32::from(bounds.origin.x);
    let y0 = f32::from(bounds.origin.y);
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w < 2.0 || h < 2.0 {
        return Vec::new();
    }
    let x1 = x0 + w;
    let y1 = y0 + h;
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    let mid_x = (x0 + x1) * 0.5;

    let mut contour: Vec<(f32, f32)> = Vec::with_capacity(48);
    let push_pt = |pts: &mut Vec<(f32, f32)>, p: (f32, f32)| {
        if let Some(&(lx, ly)) = pts.last()
            && (p.0 - lx).hypot(p.1 - ly) < 1e-3
        {
            return;
        }
        pts.push(p);
    };

    const ARC_STEPS: usize = 8;
    let push_arc = |pts: &mut Vec<(f32, f32)>, cx: f32, cy: f32, a0: f32, a1: f32| {
        if r < 0.5 {
            return;
        }
        for step in 1..=ARC_STEPS {
            let t = step as f32 / ARC_STEPS as f32;
            let a = a0 + (a1 - a0) * t;
            push_pt(pts, (cx + r * a.cos(), cy + r * a.sin()));
        }
    };

    // Start at top-center and walk clockwise so dash cadence is mirror-symmetric.
    push_pt(&mut contour, (mid_x, y0));
    push_pt(&mut contour, (x1 - r, y0));
    push_arc(&mut contour, x1 - r, y0 + r, -PI * 0.5, 0.0);
    push_pt(&mut contour, (x1, y1 - r));
    push_arc(&mut contour, x1 - r, y1 - r, 0.0, PI * 0.5);
    push_pt(&mut contour, (x0 + r, y1));
    push_arc(&mut contour, x0 + r, y1 - r, PI * 0.5, PI);
    push_pt(&mut contour, (x0, y0 + r));
    push_arc(&mut contour, x0 + r, y0 + r, PI, PI * 1.5);
    // Close explicitly back to top-center.
    if let Some(&(lx, ly)) = contour.last()
        && (mid_x - lx).hypot(y0 - ly) >= 1e-3
    {
        contour.push((mid_x, y0));
    }

    if contour.len() < 2 {
        return Vec::new();
    }

    let mut cum: Vec<f32> = Vec::with_capacity(contour.len());
    cum.push(0.0);
    for i in 1..contour.len() {
        let prev = contour[i - 1];
        let curr = contour[i];
        cum.push(cum[i - 1] + (curr.0 - prev.0).hypot(curr.1 - prev.1));
    }
    let total_len = *cum.last().unwrap_or(&0.0);
    if total_len < 4.0 {
        return Vec::new();
    }

    let target_period = (target_dash + target_gap).max(2.0);
    let raw_cycles = (total_len / target_period).round().max(4.0) as usize;
    let cycle_count = if raw_cycles % 2 == 1 {
        raw_cycles + 1
    } else {
        raw_cycles
    };
    let period = total_len / cycle_count as f32;
    let duty = (target_dash / target_period).clamp(0.25, 0.75);
    let dash_len = period * duty;

    let sample_at = |s: f32| -> (f32, f32) {
        let s = s.clamp(0.0, total_len);
        let idx = match cum.binary_search_by(|v| v.total_cmp(&s)) {
            Ok(i) => return contour[i],
            Err(i) => i.saturating_sub(1).min(contour.len() - 2),
        };
        let d0 = cum[idx];
        let d1 = cum[idx + 1];
        let span = (d1 - d0).max(1e-6);
        let t = ((s - d0) / span).clamp(0.0, 1.0);
        let p0 = contour[idx];
        let p1 = contour[idx + 1];
        (p0.0 + (p1.0 - p0.0) * t, p0.1 + (p1.1 - p0.1) * t)
    };

    let append_monotonic = |out: &mut Vec<(f32, f32)>, a: f32, b: f32| {
        if b <= a + 1e-4 {
            return;
        }
        let start_pt = sample_at(a);
        if out
            .last()
            .is_none_or(|&(lx, ly)| (start_pt.0 - lx).hypot(start_pt.1 - ly) >= 1e-3)
        {
            out.push(start_pt);
        }
        for (i, &d) in cum.iter().enumerate() {
            if d > a + 1e-4 && d < b - 1e-4 {
                out.push(contour[i]);
            }
        }
        let end_pt = sample_at(b);
        if out
            .last()
            .is_none_or(|&(lx, ly)| (end_pt.0 - lx).hypot(end_pt.1 - ly) >= 1e-3)
        {
            out.push(end_pt);
        }
    };

    let mut dashes = Vec::with_capacity(cycle_count);
    for i in 0..cycle_count {
        let center = i as f32 * period;
        let s0 = center - dash_len * 0.5;
        let s1 = center + dash_len * 0.5;
        let mut poly = Vec::new();
        if s0 < 0.0 {
            append_monotonic(&mut poly, s0 + total_len, total_len);
            append_monotonic(&mut poly, 0.0, s1);
        } else if s1 > total_len {
            append_monotonic(&mut poly, s0, total_len);
            append_monotonic(&mut poly, 0.0, s1 - total_len);
        } else {
            append_monotonic(&mut poly, s0, s1);
        }
        if poly.len() >= 2 {
            dashes.push(poly);
        }
    }
    dashes
}

fn paint_dashed_rounded_rect(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius: f32,
    stroke_width: f32,
    target_dash: f32,
    target_gap: f32,
    color: Hsla,
) {
    let dashes = build_dashed_rounded_rect_segments(bounds, radius, target_dash, target_gap);
    for seg in dashes {
        let mut b = PathBuilder::stroke(px(stroke_width));
        b.move_to(point(px(seg[0].0), px(seg[0].1)));
        for &(x, y) in &seg[1..] {
            b.line_to(point(px(x), px(y)));
        }
        if let Ok(path) = b.build() {
            window.paint_path(path, color);
        }
    }
}

/// Recursively expands transparent control-flow nodes (`"for"` and `"if"`) so their rendered
/// children participate directly in their enclosing container's layout and Edit Mode geometry.
pub fn flatten_transparent_children(children: &[RenderNode]) -> Vec<&RenderNode> {
    let mut out = Vec::new();
    collect_transparent_children(children, &mut out);
    out
}

fn collect_transparent_children<'a>(children: &'a [RenderNode], out: &mut Vec<&'a RenderNode>) {
    for child in children {
        match child.kind.as_str() {
            "if" => {
                if let Some(active) = child.children.first() {
                    collect_transparent_children(std::slice::from_ref(active), out);
                }
            }
            "for" => {
                collect_transparent_children(&child.children, out);
            }
            _ => out.push(child),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_node(
    node: &RenderNode,
    parent_id: Option<&str>,
    is_root: bool,
    parent_is_hstack: bool,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    text_inputs: &HashMap<String, Entity<StudioTextInput>>,
    bounds_reg: &Rc<RefCell<NodeBoundsRegistry>>,
    opts: &CanvasRenderOptions<'_>,
    callbacks: &CanvasCallbacks,
    is_edit_mode: bool,
) -> AnyElement {
    if node.kind == "if" {
        if let Some(active) = node.children.first() {
            return render_node(
                active,
                parent_id,
                is_root,
                parent_is_hstack,
                client,
                theme,
                fonts,
                text_inputs,
                bounds_reg,
                opts,
                callbacks,
                is_edit_mode,
            );
        }
        return div().w(px(0.0)).h(px(0.0)).into_any_element();
    }

    if node.kind == "for" {
        let visible_children = flatten_transparent_children(&node.children);
        let mut d = div()
            .id(SharedString::from(format!(
                "node:{}:{}",
                opts.scope_id, node.id
            )))
            .relative()
            .flex()
            .flex_col();
        if is_root {
            d = d.w_full().min_h_full().flex_shrink_0();
        }
        for child in visible_children {
            d = d.child(render_node(
                child,
                parent_id,
                false,
                false,
                client,
                theme,
                fonts,
                text_inputs,
                bounds_reg,
                opts,
                callbacks,
                is_edit_mode,
            ));
        }
        return d.into_any_element();
    }

    let props = node_props(node, client, opts.apply_live_overrides);
    let raw_radius = number_val(props.get("radius")).unwrap_or(0.0);
    let radius = if is_root && opts.root_corner_radius > 0.0 {
        raw_radius.max(opts.root_corner_radius)
    } else {
        raw_radius
    };

    let visible_children = flatten_transparent_children(&node.children);
    let direct_child_ids: Vec<String> = visible_children
        .iter()
        .filter(|c| !c.id.is_empty())
        .map(|c| c.id.clone())
        .collect();

    let reg_track = Rc::clone(bounds_reg);
    let node_id = node.id.clone();
    let node_kind = node.kind.clone();
    let parent_owned = parent_id.map(ToOwned::to_owned);
    let is_container = matches!(node.kind.as_str(), "vstack" | "hstack" | "box");
    let is_hstack = node.kind == "hstack";

    let bounds_tracker = canvas(
        move |bounds, _, _| {
            if !node_id.is_empty() {
                let mut reg = reg_track.borrow_mut();
                reg.paint_order.push(node_id.clone());
                reg.nodes.insert(
                    node_id.clone(),
                    NodeGeometry {
                        id: node_id.clone(),
                        kind: node_kind.clone(),
                        parent_id: parent_owned.clone(),
                        child_ids: direct_child_ids.clone(),
                        bounds,
                        radius,
                        is_root,
                        is_container,
                        is_hstack,
                    },
                );
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0();

    let wrap_interactive = |mut el: gpui::Stateful<gpui::Div>| -> gpui::Stateful<gpui::Div> {
        // Right-click context menu works in BOTH Run Mode and Edit Mode!
        if opts.allow_editing && !node.id.is_empty() {
            let on_rc = Rc::clone(&callbacks.on_right_click_node);
            let nid = node.id.clone();
            el = el.on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_rc(nid.clone(), ev.position, window, cx);
            });
        }
        if is_edit_mode && !node.id.is_empty() {
            let on_sel = Rc::clone(&callbacks.on_select_node);
            let on_drag = Rc::clone(&callbacks.on_start_node_drag);
            let nid = node.id.clone();
            el = el
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    on_sel(nid.clone(), window, cx);
                    if !is_root {
                        on_drag(nid.clone(), ev.position, window, cx);
                    }
                });
        }
        el
    };

    let elem_id = SharedString::from(format!("node:{}:{}", opts.scope_id, node.id));

    match node.kind.as_str() {
        "vstack" => {
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let gap = number_val(props.get("gap")).unwrap_or(0.0);
            let align = keyword_val(props.get("align")).unwrap_or("center");

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .justify_center()
                .p(px(padding))
                .gap(px(gap))
                .rounded(px(radius));

            d = match align.to_ascii_lowercase().as_str() {
                "leading" | "left" => d.items_start(),
                "trailing" | "right" => d.items_end(),
                _ => d.items_center(),
            };

            d = apply_size_and_bg(d, &props, is_root, theme);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            for child in &visible_children {
                d = d.child(render_node(
                    child,
                    Some(&node.id),
                    false,
                    false,
                    client,
                    theme,
                    fonts,
                    text_inputs,
                    bounds_reg,
                    opts,
                    callbacks,
                    is_edit_mode,
                ));
            }
            d.into_any_element()
        }
        "hstack" => {
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let gap = number_val(props.get("gap")).unwrap_or(0.0);
            let align = keyword_val(props.get("align")).unwrap_or("center");

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .justify_center()
                .p(px(padding))
                .gap(px(gap))
                .rounded(px(radius));

            d = match align.to_ascii_lowercase().as_str() {
                "top" => d.items_start(),
                "bottom" => d.items_end(),
                _ => d.items_center(),
            };

            d = apply_size_and_bg(d, &props, is_root, theme);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            for child in &visible_children {
                d = d.child(render_node(
                    child,
                    Some(&node.id),
                    false,
                    true,
                    client,
                    theme,
                    fonts,
                    text_inputs,
                    bounds_reg,
                    opts,
                    callbacks,
                    is_edit_mode,
                ));
            }
            d.into_any_element()
        }
        "box" => {
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let align = keyword_val(props.get("align")).unwrap_or("center");
            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .p(px(padding))
                .rounded(px(radius));

            d = match align.to_ascii_lowercase().as_str() {
                "leading" | "left" => d.justify_center().items_start(),
                "trailing" | "right" => d.justify_center().items_end(),
                "top" => d.justify_start().items_center(),
                "bottom" => d.justify_end().items_center(),
                "top-leading" => d.justify_start().items_start(),
                "top-trailing" => d.justify_start().items_end(),
                "bottom-leading" => d.justify_end().items_start(),
                "bottom-trailing" => d.justify_end().items_end(),
                _ => d.justify_center().items_center(),
            };

            d = apply_size_and_bg(d, &props, is_root, theme);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            for child in &visible_children {
                d = d.child(render_node(
                    child,
                    Some(&node.id),
                    false,
                    false,
                    client,
                    theme,
                    fonts,
                    text_inputs,
                    bounds_reg,
                    opts,
                    callbacks,
                    is_edit_mode,
                ));
            }
            d.into_any_element()
        }
        "text" => {
            let text = string_val(props.get("value")).unwrap_or_default();
            let size_pt = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
            let weight = RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Regular);
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let padding = number_val(props.get("padding")).unwrap_or(0.0);
            let icon = icon_val(props.get("icon"));

            let has_text = !text.is_empty();

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .when(icon.is_some() && has_text, |el| el.gap(px(6.0)))
                .p(px(padding))
                .rounded(px(radius))
                .font_family(family)
                .font_weight(weight.to_gpui())
                .text_size(px(size_pt))
                .line_height(px((size_pt * 1.24).max(16.0)))
                .text_color(fg);

            d = apply_size_and_bg(d, &props, is_root, theme);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            if let Some(ic) = icon {
                d = d.child(lucide_icon(ic, (size_pt * 0.92).clamp(12.0, 36.0), fg));
            }
            if has_text || icon.is_none() {
                d = d.child(text);
            }
            d.into_any_element()
        }
        "button" => {
            let label = string_val(props.get("label")).unwrap_or_default();
            let size_pt = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
            let weight = RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Medium);
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let bg = color_val(props.get("bg"), theme);
            let icon = icon_val(props.get("icon"));
            let action_call = action_val(props.get("on-tap"))
                .map(|(name, args)| (name.to_string(), args.to_vec()));

            let has_label = !label.is_empty();
            let is_icon_only = icon.is_some() && !has_label;
            let has_explicit_size = !is_root
                && (number_val(props.get("width")).is_some()
                    || number_val(props.get("height")).is_some());
            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None if is_icon_only && has_explicit_size => (0.0, 0.0),
                None if is_icon_only => (10.0, 10.0),
                None => (16.0, 10.0),
            };

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .when(icon.is_some() && has_label, |el| el.gap(px(6.0)))
                .px(px(pad_x))
                .py(px(pad_y))
                .rounded(px(radius))
                .font_family(family)
                .font_weight(weight.to_gpui())
                .text_size(px(size_pt))
                .line_height(px((size_pt * 1.24).max(18.0)))
                .text_color(fg)
                .cursor_pointer();

            if let Some(base_bg) = bg {
                let hover_bg = if theme.is_dark {
                    theme::lerp_hsla(base_bg, gpui::white(), 0.08)
                } else {
                    theme::lerp_hsla(base_bg, gpui::black(), 0.06)
                };
                d = d.bg(base_bg).hover(move |s| s.bg(hover_bg));
            }
            if is_root {
                d = d.w_full().min_h_full().flex_shrink_0();
            } else {
                if let Some(w) = number_val(props.get("width")) {
                    d = d.w(px(w));
                }
                if let Some(h) = number_val(props.get("height")) {
                    d = d.h(px(h));
                }
            }

            d = wrap_interactive(d);
            if !is_edit_mode
                && let Some((action, action_args)) = action_call
            {
                let on_act = Rc::clone(&callbacks.on_invoke_action);
                d = d.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_act(action.clone(), action_args.clone(), window, cx);
                });
            }

            d = d.child(bounds_tracker);
            if let Some(ic) = icon {
                d = d.child(lucide_icon(ic, (size_pt * 0.92).clamp(12.0, 28.0), fg));
            }
            if has_label || icon.is_none() {
                d = d.child(div().whitespace_nowrap().child(label));
            }
            d.into_any_element()
        }
        "text-field" => {
            let placeholder = string_val(props.get("placeholder")).unwrap_or_default();
            let bound = state_bind_val(props.get("bind"));
            let size_pt = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
            let weight = RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Regular);
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let bg = color_val(props.get("bg"), theme);
            let align_kw = keyword_val(props.get("align"));
            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None => (12.0, 10.0),
            };
            let ext_value = bound.as_ref().map(|(_, v)| v.as_str()).unwrap_or("");
            let input_key = format!("tf:{}:{}", opts.scope_id, node.id);

            let explicit_width = number_val(props.get("width"));
            let ideal_content_w = default_text_field_content_width(&placeholder, size_pt, pad_x);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .justify_center()
                .min_w_0()
                .rounded(px(radius));

            // Screen root always fills the viewport; otherwise SwiftUI TextField spans full
            // available container width unless `:width` is set.
            if is_root {
                d = d.w_full().min_h_full().flex_shrink_0();
            } else {
                if let Some(w) = explicit_width {
                    d = d.w(px(w));
                } else if parent_is_hstack {
                    d = d.flex_grow().flex_shrink().max_w_full();
                } else {
                    d = d.w_full().max_w_full();
                }
                if let Some(h) = number_val(props.get("height")) {
                    d = d.h(px(h));
                }
            }
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }

            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            if is_edit_mode {
                let display = if ext_value.is_empty() {
                    placeholder
                } else {
                    ext_value.to_string()
                };
                let text_col = if ext_value.is_empty() {
                    fg.opacity(0.38)
                } else {
                    fg
                };
                let mut text_row = div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex()
                    .items_center()
                    .font_family(family)
                    .font_weight(weight.to_gpui())
                    .text_size(px(size_pt))
                    .line_height(px((size_pt * 1.32).max(20.0)))
                    .text_color(text_col);
                text_row = match align_kw.map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("center") => text_row.justify_center(),
                    Some("trailing") | Some("right") => text_row.justify_end(),
                    _ => text_row.justify_start(),
                };
                let mut inner = div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .px(px(pad_x))
                    .py(px(pad_y))
                    .child(text_row.child(display));
                if explicit_width.is_none() {
                    inner = inner.child(IntrinsicWidthSpacer::new(ideal_content_w));
                }
                d = d.child(inner);
            } else if let Some(input_entity) = text_inputs.get(&input_key) {
                d = d.child(input_entity.clone());
            } else {
                // Fallback static render on first frame before entity creation
                let display = if ext_value.is_empty() {
                    placeholder
                } else {
                    ext_value.to_string()
                };
                let mut inner = div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .px(px(pad_x))
                    .py(px(pad_y))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family(family)
                            .font_weight(weight.to_gpui())
                            .text_size(px(size_pt))
                            .text_color(if ext_value.is_empty() {
                                fg.opacity(0.38)
                            } else {
                                fg
                            })
                            .child(display),
                    );
                if explicit_width.is_none() {
                    inner = inner.child(IntrinsicWidthSpacer::new(ideal_content_w));
                }
                d = d.child(inner);
            }
            d.into_any_element()
        }
        other => div()
            .id(elem_id)
            .text_size(px(12.0))
            .text_color(theme.text_secondary)
            .child(other.to_string())
            .into_any_element(),
    }
}

/// Collects desired `TextInputStyle` + external state for all `text-field` nodes in a tree so
/// `StudioView` can keep GPUI `Entity<StudioTextInput>` instances cleanly synced.
pub fn collect_text_field_specs(
    node: &RenderNode,
    scope_id: &str,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    apply_live_overrides: bool,
    out: &mut Vec<TextFieldSyncSpec>,
) {
    if node.kind == "if" {
        if let Some(active) = node.children.first() {
            collect_text_field_specs(
                active,
                scope_id,
                client,
                theme,
                fonts,
                apply_live_overrides,
                out,
            );
        }
        return;
    }

    if node.kind == "text-field" {
        let props = node_props(node, client, apply_live_overrides);
        let placeholder = string_val(props.get("placeholder")).unwrap_or_default();
        let bound = state_bind_val(props.get("bind"));
        let size_pt = number_val(props.get("size")).unwrap_or(16.0).clamp(6.0, 240.0);
        let weight = RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Regular);
        let family = fonts.resolve(props.get("font"));
        let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
        let (pad_x, pad_y) = match number_val(props.get("padding")) {
            Some(p) => (p, p),
            None => (12.0, 10.0),
        };
        let align = match keyword_val(props.get("align"))
            .map(|s| s.to_ascii_lowercase())
            .as_deref()
        {
            Some("center") => TextHorizontalAlign::Center,
            Some("trailing") | Some("right") => TextHorizontalAlign::Trailing,
            _ => TextHorizontalAlign::Leading,
        };
        let radius = number_val(props.get("radius")).unwrap_or(0.0);
        let explicit_width = number_val(props.get("width"));
        let intrinsic_content_width = explicit_width
            .is_none()
            .then(|| default_text_field_content_width(&placeholder, size_pt, pad_x));
        out.push(TextFieldSyncSpec {
            key: format!("tf:{scope_id}:{}", node.id),
            state_name: bound.as_ref().map(|(n, _)| n.clone()),
            external_value: bound.map(|(_, v)| v).unwrap_or_default(),
            placeholder,
            style: TextInputStyle {
                font_family: family,
                font_weight: weight.to_gpui(),
                font_size: size_pt,
                text_color: fg,
                placeholder_color: fg.opacity(0.38),
                selection_bg: theme.accent.opacity(0.28),
                caret_color: theme.accent,
                bg_color: None,
                radius,
                pad_x,
                pad_y,
                align,
                masked: false,
                multiline: false,
                max_lines: 1,
                intrinsic_content_width,
            },
        });
    }

    for child in &node.children {
        collect_text_field_specs(
            child,
            scope_id,
            client,
            theme,
            fonts,
            apply_live_overrides,
            out,
        );
    }
}

pub struct TextFieldSyncSpec {
    pub key: String,
    pub state_name: Option<String>,
    pub external_value: String,
    pub placeholder: String,
    pub style: TextInputStyle,
}

const DEFAULT_TEXT_FIELD_WIDTH: f32 = 200.0;
const MAX_DEFAULT_TEXT_FIELD_WIDTH: f32 = 260.0;

/// Computes the preferred inner content width (excluding horizontal padding) for a canvas
/// `text-field` that does not specify an explicit `:width`, so it never collapses to `0px`
/// inside auto-sized `box` / `vstack` / `hstack` containers.
pub(crate) fn default_text_field_content_width(
    placeholder: &str,
    size_pt: f32,
    pad_x: f32,
) -> f32 {
    let est_text_w: f32 = placeholder
        .chars()
        .map(|c| {
            if c.is_ascii() {
                size_pt * 0.58
            } else {
                size_pt * 1.02
            }
        })
        .sum::<f32>()
        + 16.0;
    let ideal_total = est_text_w.clamp(DEFAULT_TEXT_FIELD_WIDTH, MAX_DEFAULT_TEXT_FIELD_WIDTH);
    (ideal_total - pad_x * 2.0).max(96.0)
}

struct IntrinsicWidthSpacer {
    ideal_width: f32,
}

impl IntrinsicWidthSpacer {
    fn new(ideal_width: f32) -> Self {
        Self { ideal_width }
    }
}

impl IntoElement for IntrinsicWidthSpacer {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for IntrinsicWidthSpacer {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let ideal_w = self.ideal_width;
        let min_w = ideal_w.min(96.0);
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.min_size.width = px(0.0).into();
        style.size.height = px(0.0).into();
        let layout_id = window.request_measured_layout(
            style,
            move |known_dimensions, available_space, _window, _cx| {
                let w = match known_dimensions.width {
                    Some(w) => w,
                    None => match available_space.width {
                        AvailableSpace::Definite(avail) => px(ideal_w).min(avail),
                        AvailableSpace::MaxContent => px(ideal_w),
                        AvailableSpace::MinContent => px(min_w),
                    },
                };
                size(w, px(0.0))
            },
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

fn apply_size_and_bg(
    mut d: gpui::Stateful<gpui::Div>,
    props: &HashMap<String, ResolvedPropValue>,
    is_root: bool,
    theme: &ResolvedTheme,
) -> gpui::Stateful<gpui::Div> {
    if is_root {
        d = d.w_full().min_h_full().flex_shrink_0();
    } else {
        if let Some(w) = number_val(props.get("width")) {
            d = d.w(px(w));
        }
        if let Some(h) = number_val(props.get("height")) {
            d = d.h(px(h));
        }
    }
    if let Some(bg) = color_val(props.get("bg"), theme) {
        d = d.bg(bg);
    }
    d
}

fn node_props(
    node: &RenderNode,
    client: &StudioClientState,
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

pub fn string_val(val: Option<&ResolvedPropValue>) -> Option<String> {
    match val? {
        ResolvedPropValue::String { value } => Some(value.clone()),
        ResolvedPropValue::Number { value } => Some(format!("{value}")),
        ResolvedPropValue::Bool { value } => {
            Some(if *value { "true" } else { "false" }.to_string())
        }
        ResolvedPropValue::Keyword { value } => Some(value.clone()),
        ResolvedPropValue::StateBind { value, .. } => Some(value.clone()),
        ResolvedPropValue::Icon { name } => Some(format!(":icon/{name}")),
        ResolvedPropValue::Color { .. } | ResolvedPropValue::Action { .. } => None,
    }
}

pub fn number_val(val: Option<&ResolvedPropValue>) -> Option<f32> {
    match val? {
        ResolvedPropValue::Number { value } => Some(*value as f32),
        _ => None,
    }
}

pub fn keyword_val(val: Option<&ResolvedPropValue>) -> Option<&str> {
    match val? {
        ResolvedPropValue::Keyword { value } | ResolvedPropValue::String { value } => {
            Some(value.trim().trim_start_matches(':'))
        }
        _ => None,
    }
}

pub fn icon_val(val: Option<&ResolvedPropValue>) -> Option<Icon> {
    match val? {
        ResolvedPropValue::Icon { name } => Icon::from_abstract_name(name),
        ResolvedPropValue::Keyword { value } => Icon::from_abstract_name(value),
        _ => None,
    }
}

pub fn color_val(val: Option<&ResolvedPropValue>, theme: &ResolvedTheme) -> Option<Hsla> {
    match val? {
        ResolvedPropValue::Color { light, dark } => {
            let hex = if theme.is_dark { dark } else { light };
            theme::parse_hex_hsla(hex)
        }
        ResolvedPropValue::String { value } => theme::parse_hex_hsla(value),
        _ => None,
    }
}

pub fn action_val(val: Option<&ResolvedPropValue>) -> Option<(&str, &[RuntimeValue])> {
    match val? {
        ResolvedPropValue::Action { name, args } => Some((name.as_str(), args.as_slice())),
        _ => None,
    }
}

pub fn state_bind_val(val: Option<&ResolvedPropValue>) -> Option<(String, String)> {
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
    fn computes_vertical_and_horizontal_drop_targets() {
        let mut reg = NodeBoundsRegistry {
            paint_order: vec!["home".into(), "title".into(), "memo".into()],
            ..Default::default()
        };
        reg.nodes.insert(
            "home".into(),
            NodeGeometry {
                id: "home".into(),
                kind: "vstack".into(),
                parent_id: None,
                child_ids: vec!["title".into(), "memo".into()],
                bounds: Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0))),
                radius: 0.0,
                is_root: true,
                is_container: true,
                is_hstack: false,
            },
        );
        reg.nodes.insert(
            "title".into(),
            NodeGeometry {
                id: "title".into(),
                kind: "text".into(),
                parent_id: Some("home".into()),
                child_ids: Vec::new(),
                bounds: Bounds::new(point(px(300.0), px(100.0)), size(px(200.0), px(50.0))),
                radius: 0.0,
                is_root: false,
                is_container: false,
                is_hstack: false,
            },
        );
        reg.nodes.insert(
            "memo".into(),
            NodeGeometry {
                id: "memo".into(),
                kind: "text-field".into(),
                parent_id: Some("home".into()),
                child_ids: Vec::new(),
                bounds: Bounds::new(point(px(40.0), px(180.0)), size(px(720.0), px(44.0))),
                radius: 8.0,
                is_root: false,
                is_container: false,
                is_hstack: false,
            },
        );

        let above = reg
            .compute_drop_target("memo", point(px(350.0), px(110.0)))
            .expect("drop target");
        assert_eq!(above.target_parent_id, "home");
        assert_eq!(above.index, 0);
        assert!(above.horizontal);

        let below = reg
            .compute_drop_target("memo", point(px(350.0), px(160.0)))
            .expect("drop target");
        assert_eq!(below.index, 1);
    }

    #[test]
    fn text_field_without_explicit_width_receives_nonzero_intrinsic_width() {
        let src = r##"(app TestApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (state memo :string "")
    (state note :string "")
    (view
      (vstack :id "home" :bg :color/bg
        (box :id "auto_card" :padding 12 :bg :color/surface
          (text-field :id "auto_input" :placeholder "メモを入力" :bind memo :color :color/text))
        (text-field :id "fixed_input" :placeholder "固定幅" :bind note :width 140 :color :color/text)))))"##;

        let app = refinel_core::parse_app(src).expect("parse");
        let rt = refinel_core::Runtime::new(app).expect("runtime");
        let snap = rt.snapshot();
        let client = StudioClientState::new("ws://127.0.0.1:0/ws".into(), true);
        let theme = ResolvedTheme::for_dark(true);
        let fonts = FontCatalog::from_names(Vec::new());

        let mut specs = Vec::new();
        collect_text_field_specs(&snap.tree, "variant:v1", &client, &theme, &fonts, false, &mut specs);
        assert_eq!(specs.len(), 2);

        let auto_spec = specs
            .iter()
            .find(|s| s.key == "tf:variant:v1:auto_input")
            .expect("auto_input spec");
        let auto_w = auto_spec
            .style
            .intrinsic_content_width
            .expect("auto-width text-field must have non-zero intrinsic content width");
        assert!(
            auto_w >= 140.0,
            "expected >= 140px content width so Japanese placeholder never collapses, got {auto_w}"
        );

        let fixed_spec = specs
            .iter()
            .find(|s| s.key == "tf:variant:v1:fixed_input")
            .expect("fixed_input spec");
        assert_eq!(
            fixed_spec.style.intrinsic_content_width, None,
            "explicit :width text-field should defer strictly to its fixed width"
        );
    }

    #[test]
    fn default_text_field_content_width_respects_floor_and_ceiling() {
        let empty = default_text_field_content_width("", 16.0, 12.0);
        assert!((170.0..=180.0).contains(&empty), "empty={empty}");

        let jp = default_text_field_content_width("メモを入力", 16.0, 12.0);
        assert!((170.0..=240.0).contains(&jp), "jp={jp}");

        let very_long =
            default_text_field_content_width("これは非常に長いプレースホルダ文字列テストです", 16.0, 12.0);
        assert!(
            very_long <= MAX_DEFAULT_TEXT_FIELD_WIDTH - 24.0 + 0.5,
            "very_long={very_long}"
        );
    }

    #[test]
    fn flattens_nested_for_and_if_transparent_children_and_extracts_action_args() {
        let src = r##"(app NestedListApp
  (record Row
    (id :int)
    (active :bool)
    (tags (list :string)))
  (screen Home
    (state show_list :bool true)
    (state rows (list Row)
      [(Row :id 1 :active true :tags ["a" "b"])
       (Row :id 2 :active false :tags ["c"])])
    (state empty_rows (list Row) [])
    (action pick [id :int] (do (set! show_list show_list)))
    (action reset [] (do (set! show_list true)))
    (view
      (vstack :id "home"
        (button :id "reset_btn" :label "Reset" :on-tap (call reset))
        (if :id "list_switch" show_list
          (for :id "row_loop" [row rows] :key (. row id)
            (if :id "row_cond" (. row active)
              (for :id "tag_loop" [tag (. row tags)] :key tag
                (button :id "tag_btn" :label tag :on-tap (call pick (. row id))))
              (text :id "inactive_lbl" :value "off")))
          (text :id "hidden_lbl" :value "hidden"))
        (for :id "empty_loop" [r empty_rows] :key (. r id)
          (text :id "never_shown" :value "none"))))))"##;

        let app = refinel_core::parse_app(src).expect("parse");
        let rt = refinel_core::Runtime::new(app).expect("runtime");
        let snap = rt.snapshot();

        let visible = flatten_transparent_children(&snap.tree.children);
        let visible_ids: Vec<&str> = visible.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(
            visible_ids,
            vec!["reset_btn", "tag_btn#1#a", "tag_btn#1#b", "inactive_lbl#2"]
        );

        // No-arg action
        let reset_prop = visible[0]
            .props
            .iter()
            .find(|p| p.name == "on-tap")
            .expect("reset on-tap");
        assert_eq!(action_val(Some(&reset_prop.value)), Some(("reset", &[][..])));

        // Action with resolved item field argument
        let tag_a_prop = visible[1]
            .props
            .iter()
            .find(|p| p.name == "on-tap")
            .expect("tag_a on-tap");
        let (act_name, act_args) = action_val(Some(&tag_a_prop.value)).expect("action_val");
        assert_eq!(act_name, "pick");
        assert_eq!(act_args, &[RuntimeValue::Int(1)]);

        // Non-action values return None
        assert_eq!(
            action_val(Some(&ResolvedPropValue::String {
                value: "hello".to_string()
            })),
            None
        );
    }

    #[test]
    fn hit_test_deepest_respects_canvas_bounds_when_scrolled() {
        let mut reg = NodeBoundsRegistry {
            canvas_bounds: Some(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(400.0), px(300.0)),
            )),
            paint_order: vec!["row#1".into()],
            ..Default::default()
        };
        reg.nodes.insert(
            "row#1".into(),
            NodeGeometry {
                id: "row#1".into(),
                kind: "hstack".into(),
                parent_id: Some("home".into()),
                child_ids: Vec::new(),
                bounds: Bounds::new(point(px(20.0), px(250.0)), size(px(360.0), px(100.0))),
                radius: 8.0,
                is_root: false,
                is_container: true,
                is_hstack: true,
            },
        );

        assert!(reg.hit_test_deepest(point(px(100.0), px(280.0))).is_some());
        // Below canvas viewport (clipped portion of scrolled node) must not hit-test.
        assert!(reg.hit_test_deepest(point(px(100.0), px(330.0))).is_none());
    }

    #[test]
    fn selection_outline_rect_outsets_children_concentrically_and_insets_root() {
        let canvas_b = Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)));
        let btn = NodeGeometry {
            id: "add_btn".into(),
            kind: "button".into(),
            parent_id: Some("home".into()),
            child_ids: Vec::new(),
            bounds: Bounds::new(point(px(100.0), px(120.0)), size(px(84.0), px(38.0))),
            radius: 10.0,
            is_root: false,
            is_container: false,
            is_hstack: false,
        };
        let (btn_rect, btn_r) = selection_outline_rect(&btn, canvas_b);
        assert!((f32::from(btn_rect.origin.x) - 96.5).abs() < 1e-3);
        assert!((f32::from(btn_rect.origin.y) - 116.5).abs() < 1e-3);
        assert!((f32::from(btn_rect.size.width) - 91.0).abs() < 1e-3);
        assert!((f32::from(btn_rect.size.height) - 45.0).abs() < 1e-3);
        assert!((btn_r - 13.5).abs() < 1e-3);

        let root = NodeGeometry {
            id: "home".into(),
            kind: "vstack".into(),
            parent_id: None,
            child_ids: Vec::new(),
            bounds: canvas_b,
            radius: 0.0,
            is_root: true,
            is_container: true,
            is_hstack: false,
        };
        let (root_rect, root_r) = selection_outline_rect(&root, canvas_b);
        assert!((f32::from(root_rect.origin.x) - 4.0).abs() < 1e-3);
        assert!((f32::from(root_rect.origin.y) - 4.0).abs() < 1e-3);
        assert!((f32::from(root_rect.size.width) - 792.0).abs() < 1e-3);
        assert!((f32::from(root_rect.size.height) - 592.0).abs() < 1e-3);
        assert!((root_r - 8.0).abs() < 1e-3);
    }

    #[test]
    fn dashed_rounded_rect_produces_even_uniform_segments_within_bounds() {
        let b = Bounds::new(point(px(40.0), px(60.0)), size(px(120.0), px(48.0)));
        let segs = build_dashed_rounded_rect_segments(b, 12.0, 5.5, 4.0);
        assert!(segs.len() >= 4 && segs.len().is_multiple_of(2));

        let lengths: Vec<f32> = segs
            .iter()
            .map(|poly| {
                poly.windows(2)
                    .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
                    .sum()
            })
            .collect();
        let first_len = lengths[0];
        for (idx, len) in lengths.iter().enumerate() {
            assert!(
                (*len - first_len).abs() < 0.05,
                "dash {idx} length {len} deviated from {first_len}"
            );
        }
        for poly in &segs {
            for &(x, y) in poly {
                assert!((39.9..=160.1).contains(&x), "x={x} out of bounds");
                assert!((59.9..=108.1).contains(&y), "y={y} out of bounds");
            }
        }
    }
}
