use crate::backend::StudioClientState;
use crate::fonts::{RefinelWeight, FontCatalog};
use crate::icons::{Icon, lucide_icon};
use crate::text_input::{StudioTextInput, TextHorizontalAlign, TextInputStyle};
use crate::theme::{self, ResolvedTheme};
use refinel_core::{RenderNode, ResolvedPropValue, RuntimeValue};
use gpui::{
    AnyElement, Bounds, Corners, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent, Pixels,
    Point, SharedString, Window, canvas, div, fill, point, prelude::*, px, size,
};
use std::cell::RefCell;
use std::collections::HashMap;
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
        client,
        theme,
        fonts,
        text_inputs,
        &bounds_reg,
        opts,
        callbacks,
        is_edit_mode,
    );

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
        .child(tree_el);

    // Edit Mode overlay pass: borderless selection/hover elevation wash, floating solid blue node pill,
    // container spacing/padding drag handles, and drag-reorder insertion line!
    if is_edit_mode {
        let reg_overlay = Rc::clone(&bounds_reg);
        let selected_id = client.selected_node_id.clone();
        let hovered_id = opts.hovered_node_id.map(ToOwned::to_owned);
        let drop_preview = opts.active_drop_preview.cloned();
        let accent = theme.accent;
        let selection_wash = theme.selection_wash;
        let hover_wash = theme.hover_wash;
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
                        let is_hovered = !is_selected && hovered_id.as_deref() == Some(id.as_str());
                        let r = geom.radius.max(6.0);
                        if is_hovered {
                            let mut q = fill(geom.bounds, hover_wash);
                            q.corner_radii = Corners::all(px(r));
                            window.paint_quad(q);
                        }
                        if is_selected {
                            let mut q = fill(geom.bounds, selection_wash);
                            q.corner_radii = Corners::all(px(r));
                            window.paint_quad(q);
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
                    let _ = canvas_bounds;
                },
            )
            .absolute()
            .inset_0(),
        );

        // Floating solid Apple-blue node ID pill (`8px` above selected node) + on-canvas spacing handles
        if let Some(sel_id) = client.selected_node_id.as_deref() {
            let reg = bounds_reg.borrow();
            if let (Some(canvas_b), Some(geom)) = (reg.canvas_bounds, reg.nodes.get(sel_id)) {
                let rel_x = f32::from(geom.bounds.origin.x) - f32::from(canvas_b.origin.x);
                let rel_y = f32::from(geom.bounds.origin.y) - f32::from(canvas_b.origin.y);
                let gw = f32::from(geom.bounds.size.width);
                let gh = f32::from(geom.bounds.size.height);
                let cw = f32::from(canvas_b.size.width);

                let est_pill_w = (sel_id.len() as f32 * 6.5 + 18.0).clamp(42.0, 220.0);
                let (pill_x, pill_y) = if geom.is_root {
                    (12.0_f32, 12.0_f32)
                } else {
                    let px_clamped = rel_x.clamp(8.0, (cw - est_pill_w - 8.0).max(8.0));
                    let py_clamped = (rel_y - 20.0 - 8.0).max(8.0);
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
                        .child(sel_id.to_string()),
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
                    let pad_y = (rel_y + gh * 0.5 - 16.0).max(12.0);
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

#[allow(clippy::too_many_arguments)]
fn render_node(
    node: &RenderNode,
    parent_id: Option<&str>,
    is_root: bool,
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

    let props = node_props(node, client, opts.apply_live_overrides);
    let raw_radius = number_val(props.get("radius")).unwrap_or(0.0);
    let radius = if is_root && opts.root_corner_radius > 0.0 {
        raw_radius.max(opts.root_corner_radius)
    } else {
        raw_radius
    };

    let direct_child_ids: Vec<String> = node
        .children
        .iter()
        .filter_map(|c| {
            if c.kind == "if" {
                c.children.first().map(|inner| inner.id.clone())
            } else {
                Some(c.id.clone())
            }
        })
        .filter(|id| !id.is_empty())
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

            for child in &node.children {
                d = d.child(render_node(
                    child,
                    Some(&node.id),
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

            for child in &node.children {
                d = d.child(render_node(
                    child,
                    Some(&node.id),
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

            for child in &node.children {
                d = d.child(render_node(
                    child,
                    Some(&node.id),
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

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(6.0))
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
            d = d.child(text);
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
            let action_name = action_val(props.get("on-tap")).map(ToOwned::to_owned);

            let (pad_x, pad_y) = match number_val(props.get("padding")) {
                Some(p) => (p, p),
                None => (16.0, 10.0),
            };

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(6.0))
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
            if let Some(w) = number_val(props.get("width")) {
                d = d.w(px(w));
            }
            if let Some(h) = number_val(props.get("height")) {
                d = d.h(px(h));
            }

            d = wrap_interactive(d);
            if !is_edit_mode
                && let Some(action) = action_name
            {
                let on_act = Rc::clone(&callbacks.on_invoke_action);
                d = d.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_act(action.clone(), Vec::new(), window, cx);
                });
            }

            d = d.child(bounds_tracker);
            if let Some(ic) = icon {
                d = d.child(lucide_icon(ic, (size_pt * 0.92).clamp(12.0, 28.0), fg));
            }
            d = d.child(div().whitespace_nowrap().child(label));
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

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .items_center()
                .rounded(px(radius));

            // SwiftUI TextField spans full available container width unless `:width` is set.
            if let Some(w) = number_val(props.get("width")) {
                d = d.w(px(w));
            } else {
                d = d.w_full();
            }
            if let Some(h) = number_val(props.get("height")) {
                d = d.h(px(h));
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
                let mut inner = div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex()
                    .items_center()
                    .px(px(pad_x))
                    .py(px(pad_y))
                    .font_family(family)
                    .font_weight(weight.to_gpui())
                    .text_size(px(size_pt))
                    .line_height(px((size_pt * 1.32).max(20.0)))
                    .text_color(text_col);
                inner = match align_kw.map(|s| s.to_ascii_lowercase()).as_deref() {
                    Some("center") => inner.justify_center(),
                    Some("trailing") | Some("right") => inner.justify_end(),
                    _ => inner.justify_start(),
                };
                d = d.child(inner.child(display));
            } else if let Some(input_entity) = text_inputs.get(&input_key) {
                d = d.child(input_entity.clone());
            } else {
                // Fallback static render on first frame before entity creation
                let display = if ext_value.is_empty() {
                    placeholder
                } else {
                    ext_value.to_string()
                };
                d = d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .px(px(pad_x))
                        .py(px(pad_y))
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

fn apply_size_and_bg(
    mut d: gpui::Stateful<gpui::Div>,
    props: &HashMap<String, ResolvedPropValue>,
    is_root: bool,
    theme: &ResolvedTheme,
) -> gpui::Stateful<gpui::Div> {
    if is_root {
        d = d.w_full().h_full();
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

pub fn action_val(val: Option<&ResolvedPropValue>) -> Option<&str> {
    match val? {
        ResolvedPropValue::Action { name } => Some(name.as_str()),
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
}
