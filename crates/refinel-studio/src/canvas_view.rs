use crate::backend::StudioClientState;
use crate::fonts::{FontCatalog, RefinelWeight, ui_font_family};
use crate::icons::{Icon, catalog_icon_transformed};
use crate::text_input::{StudioTextInput, TextHorizontalAlign, TextInputStyle};
use crate::theme::{self, ResolvedTheme};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, BoxShadow, ContentMask, Corners, CursorStyle,
    DispatchPhase, Element, ElementId, Entity, Font, FontFeatures, FontStyle, FontWeight,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels, Point, ShapedLine,
    SharedString, StrikethroughStyle, Style, TextAlign, TextRun, UnderlineStyle, Window,
    WrappedLine, canvas, div, fill, font, hsla, linear_color_stop, linear_gradient, point,
    prelude::*, px, relative, size,
};
use refinel_core::ast::ViewKind;
use refinel_core::{
    AlignAnchor, AxisAlign, MainAxisJustify, PropProvenance, RenderNode, ResolvedPropValue,
    RuntimeValue, ScrollAxis, TextWrap,
};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::f32::consts::PI;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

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
    pub tracks_hover: bool,
    pub tracks_press: bool,
    pub tracks_focus: bool,
}

#[derive(Debug, Default)]
pub struct NodeBoundsRegistry {
    pub canvas_bounds: Option<Bounds<Pixels>>,
    pub nodes: HashMap<String, NodeGeometry>,
    pub paint_order: Vec<String>,
    pub spacing_handles: Vec<(SpacingHandleKind, Bounds<Pixels>)>,
    any_tracks_hover: bool,
    any_tracks_press: bool,
    any_tracks_focus: bool,
    flags_authoritative: bool,
}

impl NodeBoundsRegistry {
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.paint_order.clear();
        self.spacing_handles.clear();
        self.any_tracks_hover = false;
        self.any_tracks_press = false;
        self.any_tracks_focus = false;
        self.flags_authoritative = true;
    }

    pub fn reset_for_prepaint(&mut self, bounds: Bounds<Pixels>) {
        self.canvas_bounds = Some(bounds);
        self.nodes.clear();
        self.paint_order.clear();
        self.spacing_handles.clear();
        self.any_tracks_hover = false;
        self.any_tracks_press = false;
        self.any_tracks_focus = false;
        self.flags_authoritative = true;
    }

    pub fn insert_node(&mut self, id: String, geom: NodeGeometry) {
        self.any_tracks_hover |= geom.tracks_hover;
        self.any_tracks_press |= geom.tracks_press;
        self.any_tracks_focus |= geom.tracks_focus;
        self.paint_order.push(id.clone());
        self.nodes.insert(id, geom);
    }

    pub fn hit_test_spacing_handle(&self, pos: Point<Pixels>) -> Option<SpacingHandleKind> {
        if let Some(cb) = self.canvas_bounds
            && !cb.contains(&pos)
        {
            return None;
        }
        for &(kind, bounds) in self.spacing_handles.iter().rev() {
            if bounds.contains(&pos) {
                return Some(kind);
            }
        }
        None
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

    pub fn has_hover_tracking(&self) -> bool {
        if self.flags_authoritative {
            self.any_tracks_hover
        } else {
            self.nodes.values().any(|g| g.tracks_hover)
        }
    }

    pub fn has_press_tracking(&self) -> bool {
        if self.flags_authoritative {
            self.any_tracks_press
        } else {
            self.nodes.values().any(|g| g.tracks_press)
        }
    }

    pub fn has_focus_tracking(&self) -> bool {
        if self.flags_authoritative {
            self.any_tracks_focus
        } else {
            self.nodes.values().any(|g| g.tracks_focus)
        }
    }

    pub fn hit_test_hovered_tracked(&self, pos: Point<Pixels>) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if let Some(cb) = self.canvas_bounds
            && !cb.contains(&pos)
        {
            return out;
        }
        for geom in self.nodes.values() {
            if geom.tracks_hover
                && f32::from(geom.bounds.size.width) > 0.5
                && f32::from(geom.bounds.size.height) > 0.5
                && geom.bounds.contains(&pos)
            {
                out.insert(geom.id.clone());
            }
        }
        out
    }

    pub fn hit_test_pressed_tracked(&self, pos: Point<Pixels>) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if let Some(cb) = self.canvas_bounds
            && !cb.contains(&pos)
        {
            return out;
        }
        for geom in self.nodes.values() {
            if geom.tracks_press
                && f32::from(geom.bounds.size.width) > 0.5
                && f32::from(geom.bounds.size.height) > 0.5
                && geom.bounds.contains(&pos)
            {
                out.insert(geom.id.clone());
            }
        }
        out
    }

    pub fn hit_test_deepest_focus_tracked(&self, pos: Point<Pixels>) -> Option<String> {
        if let Some(cb) = self.canvas_bounds
            && !cb.contains(&pos)
        {
            return None;
        }
        for id in self.paint_order.iter().rev() {
            if let Some(geom) = self.nodes.get(id)
                && geom.tracks_focus
                && f32::from(geom.bounds.size.width) > 0.5
                && f32::from(geom.bounds.size.height) > 0.5
                && geom.bounds.contains(&pos)
            {
                return Some(geom.id.clone());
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
            cursor = self.nodes.get(cur).and_then(|g| g.parent_id.as_deref());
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
                let mid_x =
                    f32::from(child.bounds.origin.x) + f32::from(child.bounds.size.width) * 0.5;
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
                    f32::from(container.bounds.origin.y) + f32::from(container.bounds.size.height)
                        - 12.0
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
                let mid_y =
                    f32::from(child.bounds.origin.y) + f32::from(child.bounds.size.height) * 0.5;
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
                    f32::from(container.bounds.origin.x) + f32::from(container.bounds.size.width)
                        - 24.0,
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpacingHandleLayout {
    pub kind: SpacingHandleKind,
    pub visual_bounds: Bounds<Pixels>,
    pub hit_bounds: Bounds<Pixels>,
    pub vertical: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ContainerSpacingHandles {
    pub padding: Option<SpacingHandleLayout>,
    pub gap: Option<SpacingHandleLayout>,
}

struct PreparedSpacingHandle {
    layout: SpacingHandleLayout,
    hitbox: Hitbox,
    current_value: f64,
}

struct PreparedPill {
    bounds: Bounds<Pixels>,
    line: ShapedLine,
}

struct EditOverlayPrepaint {
    node_pill: Option<PreparedPill>,
    spacing_handles: Vec<PreparedSpacingHandle>,
    drag_badge: Option<PreparedPill>,
}

#[derive(Debug, Clone)]
pub struct CanvasSliderDragStart {
    pub state_name: String,
    pub is_int: bool,
    pub min: f64,
    pub max: f64,
    pub step: Option<f64>,
    pub bounds: Bounds<Pixels>,
    pub pointer_x: Pixels,
    pub on_change: Option<(String, Vec<RuntimeValue>)>,
    pub change_event_source: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LongPressStart {
    pub node_id: String,
    pub action: String,
    pub args: Vec<RuntimeValue>,
    pub start_pos: Point<Pixels>,
    pub tap_fallback: Option<(String, Vec<RuntimeValue>)>,
    pub tap_event_source: Option<String>,
}

/// Callbacks wired from `StudioView` into the canvas tree renderer.
pub struct CanvasCallbacks {
    pub on_invoke_action: Rc<dyn Fn(String, Vec<RuntimeValue>, &mut Window, &mut gpui::App)>,
    pub on_invoke_event: Rc<dyn Fn(String, String, &mut Window, &mut gpui::App)>,
    pub on_set_state: Rc<dyn Fn(String, RuntimeValue, &mut Window, &mut gpui::App)>,
    pub on_start_canvas_slider_drag: Rc<dyn Fn(CanvasSliderDragStart, &mut Window, &mut gpui::App)>,
    pub on_start_long_press: Rc<dyn Fn(LongPressStart, &mut Window, &mut gpui::App)>,
    pub on_toggle_select: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_date_picker: Rc<dyn Fn(String, i32, u32, &mut Window, &mut gpui::App)>,
    pub on_navigate_date_picker: Rc<dyn Fn(i32, u32, &mut Window, &mut gpui::App)>,
    pub on_toggle_password_visibility: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_select_node: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_edit_text_node: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_right_click_node: Rc<dyn Fn(String, Point<Pixels>, &mut Window, &mut gpui::App)>,
    pub on_start_node_drag: Rc<dyn Fn(String, Point<Pixels>, &mut Window, &mut gpui::App)>,
    pub on_start_spacing_drag:
        Rc<dyn Fn(String, SpacingHandleKind, f64, Point<Pixels>, &mut Window, &mut gpui::App)>,
}

#[derive(Clone, Copy)]
pub struct InlineTextEditRender<'a> {
    pub node_id: &'a str,
    pub input: &'a Entity<StudioTextInput>,
}

pub struct PreparedCanvasTree {
    props_by_ptr: HashMap<usize, HashMap<String, ResolvedPropValue>>,
    wants_fill_by_ptr: HashMap<usize, bool>,
    animation_triggers: HashSet<String>,
    pub has_overlay_nodes: bool,
}

impl PreparedCanvasTree {
    pub fn build(
        root: &RenderNode,
        client: &StudioClientState,
        apply_live_overrides: bool,
        if_transitions: Option<&IfTransitionCache>,
    ) -> Self {
        let mut prepared = Self {
            props_by_ptr: HashMap::new(),
            wants_fill_by_ptr: HashMap::new(),
            animation_triggers: HashSet::new(),
            has_overlay_nodes: false,
        };
        prepared.visit(root, client, apply_live_overrides);
        if let Some(cache) = if_transitions {
            for entry in cache.entries.values() {
                if let Some(ref cached) = entry.cached_child {
                    prepared.visit(cached, client, apply_live_overrides);
                }
                if let Some(ref exiting) = entry.exiting_child {
                    prepared.visit(exiting, client, apply_live_overrides);
                }
            }
        }
        prepared
    }

    fn visit(
        &mut self,
        node: &RenderNode,
        client: &StudioClientState,
        apply_live_overrides: bool,
    ) -> bool {
        let ptr = node as *const RenderNode as usize;
        let props = node_props(node, client, apply_live_overrides);
        if let Some(ResolvedPropValue::Keyword { value }) = props.get("animate-on") {
            let trimmed = value.trim().trim_start_matches(':');
            if !trimmed.is_empty() {
                self.animation_triggers.insert(trimmed.to_string());
            }
        }
        if matches!(node.kind.as_str(), "sheet" | "dialog" | "alert") {
            self.has_overlay_nodes = true;
        }

        let mut children_want_fill = false;
        match node.kind.as_str() {
            "if" => {
                if let Some(active) = node.children.first() {
                    children_want_fill = self.visit(active, client, apply_live_overrides);
                }
            }
            "for" => {
                for child in &node.children {
                    children_want_fill |= self.visit(child, client, apply_live_overrides);
                }
            }
            _ => {
                for child in &node.children {
                    children_want_fill |= self.visit(child, client, apply_live_overrides);
                }
            }
        }

        let visible = bool_val(props.get("visible")) != Some(false);
        let wants_fill = if !visible {
            false
        } else if matches!(node.kind.as_str(), "if" | "for") {
            children_want_fill
        } else if is_fill_val(props.get("width")) {
            true
        } else {
            let has_fixed_w = number_val(props.get("width")).is_some()
                || percent_val(props.get("width")).is_some();
            !has_fixed_w
                && matches!(
                    node.kind.as_str(),
                    "vstack" | "hstack" | "box" | "zstack" | "grid"
                )
                && children_want_fill
        };

        self.props_by_ptr.insert(ptr, props);
        self.wants_fill_by_ptr.insert(ptr, wants_fill);
        wants_fill
    }

    pub fn props_for(&self, node: &RenderNode) -> Option<&HashMap<String, ResolvedPropValue>> {
        let ptr = node as *const RenderNode as usize;
        self.props_by_ptr.get(&ptr)
    }

    pub fn has_animation_trigger(&self, event: &str, source_id: &str) -> bool {
        if self.animation_triggers.is_empty() {
            return false;
        }
        self.animation_triggers.iter().any(|entry| {
            entry
                .split_once('/')
                .is_some_and(|(ev, src)| ev == event && src == source_id)
        })
    }

    pub fn node_wants_fill_width(&self, node: &RenderNode) -> Option<bool> {
        let ptr = node as *const RenderNode as usize;
        self.wants_fill_by_ptr.get(&ptr).copied()
    }
}

pub struct CanvasRenderOptions<'a> {
    pub scope_id: &'a str,
    pub allow_editing: bool,
    pub apply_live_overrides: bool,
    pub root_corner_radius: f32,
    pub hovered_node_id: Option<&'a str>,
    pub hovered_spacing_handle: Option<SpacingHandleKind>,
    pub active_spacing_drag: Option<(SpacingHandleKind, f64)>,
    pub active_drop_preview: Option<&'a DropTargetPreview>,
    /// Animation playback start timestamp in milliseconds; `None` disables preview transforms.
    pub animation_now_ms: Option<f64>,
    /// Per-node animation start timestamps in milliseconds keyed by rendered node id.
    pub animation_starts: Option<&'a HashMap<String, f64>>,
    /// Active on-canvas text editor rendered in place of the matching text/button content.
    pub inline_text_edit: Option<InlineTextEditRender<'a>>,
    pub open_select_id: Option<&'a str>,
    pub open_date_picker: Option<(&'a str, i32, u32)>,
    pub revealed_passwords: Option<&'a std::collections::HashSet<String>>,
    pub if_transitions: Option<&'a IfTransitionCache>,
    pub state_transitions: Option<&'a StateTransitionCache>,
    pub prepared: Option<&'a PreparedCanvasTree>,
    pub is_component_preview: bool,
    pub is_ui_test_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfTransitionKind {
    None,
    Fade,
    Scale,
    SlideUp,
    SlideDown,
    SlideLeft,
    SlideRight,
}

impl IfTransitionKind {
    pub fn from_keyword(kw: Option<&str>) -> Self {
        match kw.map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("fade") => Self::Fade,
            Some("scale") => Self::Scale,
            Some("slide-up") => Self::SlideUp,
            Some("slide-down") => Self::SlideDown,
            Some("slide-left") => Self::SlideLeft,
            Some("slide-right") => Self::SlideRight,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IfTransitionFrame {
    pub opacity: f32,
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale: f32,
}

impl Default for IfTransitionFrame {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            translate_x: 0.0,
            translate_y: 0.0,
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct IfTransitionEntry {
    pub last_visible: bool,
    pub cached_child: Option<RenderNode>,
    pub exiting_child: Option<RenderNode>,
    pub transition: IfTransitionKind,
    pub duration_ms: f32,
    pub anim_start_ms: Option<f64>,
    pub anim_entering: bool,
}

#[derive(Debug)]
pub enum IfTransitionView<'a> {
    Empty,
    Single(&'a RenderNode, Option<IfTransitionFrame>),
    Swap {
        entering: &'a RenderNode,
        enter_frame: IfTransitionFrame,
        exiting: &'a RenderNode,
        exit_frame: IfTransitionFrame,
    },
}

/// Tracks enter/exit animation state and caches the last non-empty child subtree for
/// transitioned `if` nodes (Plan M2) so exit transitions render smoothly without phantom gaps.
#[derive(Debug, Default, Clone)]
pub struct IfTransitionCache {
    pub entries: HashMap<String, IfTransitionEntry>,
}

/// Evaluates the `(0.4, 0.0, 0.2, 1.0)` Material/SwiftUI standard cubic-bezier curve.
pub(crate) fn cubic_bezier_fast_out_slow_in(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..14 {
        let u = 0.5 * (lo + hi);
        let inv = 1.0 - u;
        let x = 3.0 * inv * inv * u * 0.4 + 3.0 * inv * u * u * 0.2 + u * u * u;
        if x < t {
            lo = u;
        } else {
            hi = u;
        }
    }
    let u = 0.5 * (lo + hi);
    let inv = 1.0 - u;
    (3.0 * inv * u * u + u * u * u).clamp(0.0, 1.0)
}

pub(crate) fn evaluate_if_transition_frame(
    kind: IfTransitionKind,
    progress: f32,
    is_rtl: bool,
) -> IfTransitionFrame {
    let p = progress.clamp(0.0, 1.0);
    let inv = 1.0 - p;
    match kind {
        IfTransitionKind::None => IfTransitionFrame::default(),
        IfTransitionKind::Fade => IfTransitionFrame {
            opacity: p,
            ..Default::default()
        },
        IfTransitionKind::Scale => IfTransitionFrame {
            opacity: p,
            scale: 0.85 + 0.15 * p,
            ..Default::default()
        },
        IfTransitionKind::SlideUp => IfTransitionFrame {
            opacity: p,
            translate_y: inv * 24.0,
            ..Default::default()
        },
        IfTransitionKind::SlideDown => IfTransitionFrame {
            opacity: p,
            translate_y: -inv * 24.0,
            ..Default::default()
        },
        IfTransitionKind::SlideLeft => {
            let dir = if is_rtl { -1.0 } else { 1.0 };
            IfTransitionFrame {
                opacity: p,
                translate_x: inv * 32.0 * dir,
                ..Default::default()
            }
        }
        IfTransitionKind::SlideRight => {
            let dir = if is_rtl { -1.0 } else { 1.0 };
            IfTransitionFrame {
                opacity: p,
                translate_x: -inv * 32.0 * dir,
                ..Default::default()
            }
        }
    }
}

impl IfTransitionCache {
    pub fn sync_tree(
        &mut self,
        root: &RenderNode,
        now_ms: f64,
        client: &StudioClientState,
        apply_live_overrides: bool,
    ) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.sync_node(root, now_ms, client, apply_live_overrides, &mut seen);
        self.entries.retain(|id, _| seen.contains(id));
        self.has_active(now_ms)
    }

    fn sync_node(
        &mut self,
        node: &RenderNode,
        now_ms: f64,
        client: &StudioClientState,
        apply_live_overrides: bool,
        seen: &mut std::collections::HashSet<String>,
    ) {
        if node.kind == "if" && !node.id.is_empty() {
            let props = node_props(node, client, apply_live_overrides);
            let transition = IfTransitionKind::from_keyword(keyword_val(props.get("transition")));
            if transition != IfTransitionKind::None {
                seen.insert(node.id.clone());
                let duration_ms = number_val(props.get("duration"))
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(250.0);
                let visible = node.active_branch.unwrap_or(!node.children.is_empty());
                if let Some(entry) = self.entries.get_mut(&node.id) {
                    entry.transition = transition;
                    entry.duration_ms = duration_ms;
                    if visible {
                        let next_child = node.children.first();
                        if !entry.last_visible {
                            // If a previous branch was cached (2-branch `if` false -> true),
                            // animate it out while animating the new branch in.
                            entry.exiting_child = if next_child.is_some() {
                                entry.cached_child.take()
                            } else {
                                None
                            };
                            if let Some(child) = next_child {
                                entry.cached_child = Some(child.clone());
                            }
                            entry.last_visible = true;
                            entry.anim_entering = true;
                            entry.anim_start_ms = Some(now_ms);
                        } else {
                            if let Some(child) = next_child {
                                entry.cached_child = Some(child.clone());
                            }
                            if entry.anim_entering
                                && let Some(start) = entry.anim_start_ms
                                && (now_ms - start) >= f64::from(duration_ms)
                            {
                                entry.anim_start_ms = None;
                                entry.exiting_child = None;
                            }
                        }
                    } else if entry.last_visible {
                        if let Some(else_child) = node.children.first() {
                            // 2-branch `if` true -> false: move `then` to `exiting_child`
                            // and animate `else` in.
                            entry.exiting_child = entry.cached_child.take();
                            entry.cached_child = Some(else_child.clone());
                            entry.last_visible = false;
                            entry.anim_entering = true;
                            entry.anim_start_ms = Some(now_ms);
                        } else {
                            // 1-branch `if` hiding: keep `cached_child` for exit transition.
                            entry.exiting_child = None;
                            entry.last_visible = false;
                            entry.anim_entering = false;
                            entry.anim_start_ms = Some(now_ms);
                        }
                    } else if let Some(else_child) = node.children.first() {
                        entry.cached_child = Some(else_child.clone());
                        if let Some(start) = entry.anim_start_ms
                            && (now_ms - start) >= f64::from(duration_ms)
                        {
                            entry.anim_start_ms = None;
                            entry.exiting_child = None;
                        }
                    } else if let Some(start) = entry.anim_start_ms {
                        if (now_ms - start) >= f64::from(duration_ms) {
                            entry.anim_start_ms = None;
                            entry.cached_child = None;
                            entry.exiting_child = None;
                        }
                    } else {
                        entry.cached_child = None;
                        entry.exiting_child = None;
                    }
                } else {
                    self.entries.insert(
                        node.id.clone(),
                        IfTransitionEntry {
                            last_visible: visible,
                            cached_child: node.children.first().cloned(),
                            exiting_child: None,
                            transition,
                            duration_ms,
                            anim_start_ms: None,
                            anim_entering: true,
                        },
                    );
                }
            }
        }
        for child in &node.children {
            self.sync_node(child, now_ms, client, apply_live_overrides, seen);
        }
    }

    pub fn has_active(&self, now_ms: f64) -> bool {
        self.entries.values().any(|entry| {
            entry
                .anim_start_ms
                .is_some_and(|start| (now_ms - start).max(0.0) < f64::from(entry.duration_ms))
        })
    }

    /// Resolves the rendered child (live or cached-for-exit) and optional transition frame for an
    /// `if` node. Returns `None` when hidden and no exit animation is active (zero phantom gap).
    pub fn resolve_if_child<'a>(
        &'a self,
        node: &'a RenderNode,
        now_ms: Option<f64>,
        is_rtl: bool,
    ) -> Option<(&'a RenderNode, Option<IfTransitionFrame>)> {
        match self.resolve_if_transition_view(node, now_ms, is_rtl) {
            IfTransitionView::Empty => None,
            IfTransitionView::Single(child, frame) => Some((child, frame)),
            IfTransitionView::Swap {
                entering,
                enter_frame,
                ..
            } => Some((entering, Some(enter_frame))),
        }
    }

    /// Resolves single-branch enter/exit or simultaneous 2-branch swap transitions for an `if` node.
    pub fn resolve_if_transition_view<'a>(
        &'a self,
        node: &'a RenderNode,
        now_ms: Option<f64>,
        is_rtl: bool,
    ) -> IfTransitionView<'a> {
        let Some(entry) = self.entries.get(&node.id) else {
            return match node.children.first() {
                Some(c) => IfTransitionView::Single(c, None),
                None => IfTransitionView::Empty,
            };
        };
        let now = now_ms.unwrap_or(0.0);
        if let Some(start) = entry.anim_start_ms {
            let elapsed = (now - start).max(0.0) as f32;
            if elapsed < entry.duration_ms {
                let eased = cubic_bezier_fast_out_slow_in(elapsed / entry.duration_ms);
                if entry.anim_entering {
                    let enter_frame = evaluate_if_transition_frame(entry.transition, eased, is_rtl);
                    if let Some(ref exiting) = entry.exiting_child
                        && let Some(entering) =
                            node.children.first().or(entry.cached_child.as_ref())
                    {
                        let exit_frame =
                            evaluate_if_transition_frame(entry.transition, 1.0 - eased, is_rtl);
                        return IfTransitionView::Swap {
                            entering,
                            enter_frame,
                            exiting,
                            exit_frame,
                        };
                    }
                    if let Some(child) = node.children.first().or(entry.cached_child.as_ref()) {
                        return IfTransitionView::Single(child, Some(enter_frame));
                    }
                    return IfTransitionView::Empty;
                } else if let Some(ref cached) = entry.cached_child {
                    let exit_frame =
                        evaluate_if_transition_frame(entry.transition, 1.0 - eased, is_rtl);
                    return IfTransitionView::Single(cached, Some(exit_frame));
                }
                return IfTransitionView::Empty;
            }
        }
        match node.children.first() {
            Some(c) => IfTransitionView::Single(c, None),
            None => IfTransitionView::Empty,
        }
    }
}

const STATE_TRANSITION_PROPS: &[&str] = &[
    "opacity",
    "bg",
    "color",
    "border-color",
    "scale",
    "rotate",
    "offset-x",
    "offset-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "shadow-color",
    "shadow-x",
    "shadow-y",
    "shadow-blur",
    "shadow-spread",
];

fn parse_transition_easing(val: Option<&ResolvedPropValue>) -> refinel_core::CubicBezier {
    match val {
        Some(ResolvedPropValue::Keyword { value }) => {
            refinel_core::AnimationEasing::from_keyword(value)
                .map(refinel_core::AnimationEasing::to_bezier)
                .unwrap_or_else(|| refinel_core::AnimationEasing::EaseOut.to_bezier())
        }
        Some(ResolvedPropValue::String { value }) => refinel_core::CubicBezier::parse(value)
            .or_else(|_| {
                refinel_core::AnimationEasing::from_keyword(value)
                    .map(refinel_core::AnimationEasing::to_bezier)
                    .ok_or(())
            })
            .unwrap_or_else(|_| refinel_core::AnimationEasing::EaseOut.to_bezier()),
        _ => refinel_core::AnimationEasing::EaseOut.to_bezier(),
    }
}

fn solid_hsla_pair(val: Option<&ResolvedPropValue>) -> Option<(Hsla, Hsla)> {
    match val {
        Some(ResolvedPropValue::Color { light, dark }) => {
            Some((theme::parse_hex_hsla(light)?, theme::parse_hex_hsla(dark)?))
        }
        Some(ResolvedPropValue::String { value }) => {
            let c = theme::parse_hex_hsla(value)?;
            Some((c, c))
        }
        _ => None,
    }
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_hsla_via_rgba(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let ra: gpui::Rgba = a.into();
    let rb: gpui::Rgba = b.into();
    gpui::Rgba {
        r: lerp_f32(ra.r, rb.r, t),
        g: lerp_f32(ra.g, rb.g, t),
        b: lerp_f32(ra.b, rb.b, t),
        a: lerp_f32(ra.a, rb.a, t),
    }
    .into()
}

fn lerp_color_pair(a: (Hsla, Hsla), b: (Hsla, Hsla), t: f32) -> (Hsla, Hsla) {
    (
        lerp_hsla_via_rgba(a.0, b.0, t),
        lerp_hsla_via_rgba(a.1, b.1, t),
    )
}

fn hsla_approx_eq(a: Hsla, b: Hsla) -> bool {
    let ra: gpui::Rgba = a.into();
    let rb: gpui::Rgba = b.into();
    (ra.r - rb.r).abs() < 0.001
        && (ra.g - rb.g).abs() < 0.001
        && (ra.b - rb.b).abs() < 0.001
        && (ra.a - rb.a).abs() < 0.001
}

fn color_pair_approx_eq(a: Option<(Hsla, Hsla)>, b: Option<(Hsla, Hsla)>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => hsla_approx_eq(x.0, y.0) && hsla_approx_eq(x.1, y.1),
        _ => false,
    }
}

fn color_pair_to_prop(pair: (Hsla, Hsla)) -> ResolvedPropValue {
    ResolvedPropValue::Color {
        light: theme::rgba_to_hex(pair.0.into()),
        dark: theme::rgba_to_hex(pair.1.into()),
    }
}

fn node_has_live_visual_override(client: &StudioClientState, node: &RenderNode) -> bool {
    let check_map = |map: &std::collections::BTreeMap<String, ResolvedPropValue>| {
        STATE_TRANSITION_PROPS
            .iter()
            .any(|prop| map.contains_key(*prop))
    };
    if client
        .live_node_overrides
        .get(&node.id)
        .is_some_and(check_map)
    {
        return true;
    }
    if let Some(ref src_id) = node.source_id
        && client
            .live_node_overrides
            .get(src_id)
            .is_some_and(check_map)
    {
        return true;
    }
    !client.live_style_overrides.is_empty()
        || !client.live_color_token_overrides.is_empty()
        || !client.live_number_token_overrides.is_empty()
        || client
            .live_state_overrides
            .keys()
            .any(|(id, _)| id == &node.id || node.source_id.as_deref() == Some(id.as_str()))
}

#[derive(Debug, Clone, Copy)]
pub struct InterpolatedShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur_radius: f32,
    pub spread_radius: f32,
    pub color: Option<(Hsla, Hsla)>,
}

impl InterpolatedShadow {
    fn from_props(props: &HashMap<String, ResolvedPropValue>) -> Option<Self> {
        let has_structured = props.contains_key("shadow-color")
            || props.contains_key("shadow-x")
            || props.contains_key("shadow-y")
            || props.contains_key("shadow-blur")
            || props.contains_key("shadow-spread");
        if has_structured {
            let fallback_alpha = number_val(props.get("shadow"))
                .map(|s| refinel_core::shadow_alpha(f64::from(s)) as f32)
                .filter(|a| *a > 0.0)
                .unwrap_or(0.20);
            let default_col = hsla(0.0, 0.0, 0.0, fallback_alpha);
            let color =
                solid_hsla_pair(props.get("shadow-color")).or(Some((default_col, default_col)));
            Some(Self {
                offset_x: number_val(props.get("shadow-x"))
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0),
                offset_y: number_val(props.get("shadow-y"))
                    .filter(|v| v.is_finite())
                    .unwrap_or(refinel_core::SHADOW_OFFSET_Y as f32),
                blur_radius: number_val(props.get("shadow-blur"))
                    .filter(|v| v.is_finite())
                    .unwrap_or(refinel_core::SHADOW_BLUR_RADIUS as f32)
                    .max(0.0),
                spread_radius: number_val(props.get("shadow-spread"))
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0),
                color,
            })
        } else if let Some(strength) = number_val(props.get("shadow")) {
            let alpha = refinel_core::shadow_alpha(f64::from(strength)) as f32;
            let c = hsla(0.0, 0.0, 0.0, alpha.max(0.0));
            Some(Self {
                offset_x: 0.0,
                offset_y: refinel_core::SHADOW_OFFSET_Y as f32,
                blur_radius: refinel_core::SHADOW_BLUR_RADIUS as f32,
                spread_radius: 0.0,
                color: Some((c, c)),
            })
        } else {
            None
        }
    }

    fn zero_like(other: Self) -> Self {
        let transparent = other.color.map(|(l, d)| (l.opacity(0.0), d.opacity(0.0)));
        Self {
            offset_x: other.offset_x,
            offset_y: other.offset_y,
            blur_radius: other.blur_radius,
            spread_radius: other.spread_radius,
            color: transparent,
        }
    }

    fn approx_eq(a: Option<Self>, b: Option<Self>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(x), Some(y)) => {
                (x.offset_x - y.offset_x).abs() < 0.05
                    && (x.offset_y - y.offset_y).abs() < 0.05
                    && (x.blur_radius - y.blur_radius).abs() < 0.05
                    && (x.spread_radius - y.spread_radius).abs() < 0.05
                    && color_pair_approx_eq(x.color, y.color)
            }
            _ => false,
        }
    }

    fn lerp(a: Self, b: Self, t: f32) -> Self {
        let color = match (a.color, b.color) {
            (Some(ca), Some(cb)) => Some(lerp_color_pair(ca, cb, t)),
            (Some(ca), None) => Some(lerp_color_pair(
                ca,
                (ca.0.opacity(0.0), ca.1.opacity(0.0)),
                t,
            )),
            (None, Some(cb)) => Some(lerp_color_pair(
                (cb.0.opacity(0.0), cb.1.opacity(0.0)),
                cb,
                t,
            )),
            (None, None) => None,
        };
        Self {
            offset_x: lerp_f32(a.offset_x, b.offset_x, t),
            offset_y: lerp_f32(a.offset_y, b.offset_y, t),
            blur_radius: lerp_f32(a.blur_radius, b.blur_radius, t).max(0.0),
            spread_radius: lerp_f32(a.spread_radius, b.spread_radius, t),
            color,
        }
    }
}

/// Snapshot of visual properties interpolated when `(when ...)` state changes occur on a node
/// carrying `:transition-duration` (> 0 ms).
#[derive(Debug, Clone, Copy)]
pub struct InterpolatedVisualProps {
    pub opacity: f32,
    pub bg: Option<(Hsla, Hsla)>,
    pub color: Option<(Hsla, Hsla)>,
    pub border_color: Option<(Hsla, Hsla)>,
    pub scale: f32,
    pub rotate: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub corner_radii: (f32, f32, f32, f32),
    pub shadow: Option<InterpolatedShadow>,
}

impl InterpolatedVisualProps {
    pub fn from_props(props: &HashMap<String, ResolvedPropValue>) -> Self {
        Self {
            opacity: opacity_val(props.get("opacity")).unwrap_or(1.0),
            bg: solid_hsla_pair(props.get("bg")),
            color: solid_hsla_pair(props.get("color")),
            border_color: solid_hsla_pair(props.get("border-color")),
            scale: scale_val(props.get("scale")),
            rotate: rotate_val(props.get("rotate")),
            offset_x: number_val(props.get("offset-x")).unwrap_or(0.0),
            offset_y: number_val(props.get("offset-y")).unwrap_or(0.0),
            corner_radii: resolved_corner_radii(props, 0.0),
            shadow: InterpolatedShadow::from_props(props),
        }
    }

    fn approx_eq(&self, other: &Self) -> bool {
        (self.opacity - other.opacity).abs() < 0.002
            && color_pair_approx_eq(self.bg, other.bg)
            && color_pair_approx_eq(self.color, other.color)
            && color_pair_approx_eq(self.border_color, other.border_color)
            && (self.scale - other.scale).abs() < 0.002
            && (self.rotate - other.rotate).abs() < 0.05
            && (self.offset_x - other.offset_x).abs() < 0.05
            && (self.offset_y - other.offset_y).abs() < 0.05
            && (self.corner_radii.0 - other.corner_radii.0).abs() < 0.05
            && (self.corner_radii.1 - other.corner_radii.1).abs() < 0.05
            && (self.corner_radii.2 - other.corner_radii.2).abs() < 0.05
            && (self.corner_radii.3 - other.corner_radii.3).abs() < 0.05
            && InterpolatedShadow::approx_eq(self.shadow, other.shadow)
    }

    pub fn lerp(&self, to: &Self, t: f32) -> Self {
        let bg = match (self.bg, to.bg) {
            (Some(a), Some(b)) => Some(lerp_color_pair(a, b, t)),
            _ => to.bg,
        };
        let color = match (self.color, to.color) {
            (Some(a), Some(b)) => Some(lerp_color_pair(a, b, t)),
            _ => to.color,
        };
        let border_color = match (self.border_color, to.border_color) {
            (Some(a), Some(b)) => Some(lerp_color_pair(a, b, t)),
            _ => to.border_color,
        };
        let shadow = match (self.shadow, to.shadow) {
            (Some(a), Some(b)) => Some(InterpolatedShadow::lerp(a, b, t)),
            (Some(a), None) => Some(InterpolatedShadow::lerp(
                a,
                InterpolatedShadow::zero_like(a),
                t,
            )),
            (None, Some(b)) => Some(InterpolatedShadow::lerp(
                InterpolatedShadow::zero_like(b),
                b,
                t,
            )),
            (None, None) => None,
        };
        Self {
            opacity: lerp_f32(self.opacity, to.opacity, t).clamp(0.0, 1.0),
            bg,
            color,
            border_color,
            scale: lerp_f32(self.scale, to.scale, t).max(0.0),
            rotate: lerp_f32(self.rotate, to.rotate, t),
            offset_x: lerp_f32(self.offset_x, to.offset_x, t),
            offset_y: lerp_f32(self.offset_y, to.offset_y, t),
            corner_radii: (
                lerp_f32(self.corner_radii.0, to.corner_radii.0, t).max(0.0),
                lerp_f32(self.corner_radii.1, to.corner_radii.1, t).max(0.0),
                lerp_f32(self.corner_radii.2, to.corner_radii.2, t).max(0.0),
                lerp_f32(self.corner_radii.3, to.corner_radii.3, t).max(0.0),
            ),
            shadow,
        }
    }

    pub fn apply_to_props(&self, props: &mut HashMap<String, ResolvedPropValue>) {
        props.insert(
            "opacity".to_string(),
            ResolvedPropValue::Number {
                value: f64::from(self.opacity),
            },
        );
        if let Some(bg) = self.bg {
            props.insert("bg".to_string(), color_pair_to_prop(bg));
        }
        if let Some(col) = self.color {
            props.insert("color".to_string(), color_pair_to_prop(col));
        }
        if let Some(bc) = self.border_color {
            props.insert("border-color".to_string(), color_pair_to_prop(bc));
        }
        if (self.scale - 1.0).abs() > 0.001 || props.contains_key("scale") {
            props.insert(
                "scale".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(self.scale),
                },
            );
        }
        if self.rotate.abs() > 0.01 || props.contains_key("rotate") {
            props.insert(
                "rotate".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(self.rotate),
                },
            );
        }
        if self.offset_x.abs() > 0.01 || props.contains_key("offset-x") {
            props.insert(
                "offset-x".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(self.offset_x),
                },
            );
        }
        if self.offset_y.abs() > 0.01 || props.contains_key("offset-y") {
            props.insert(
                "offset-y".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(self.offset_y),
                },
            );
        }
        let (tl, tr, br, bl) = self.corner_radii;
        let has_radius = props.contains_key("radius")
            || props.contains_key("radius-top")
            || props.contains_key("radius-bottom")
            || props.contains_key("radius-top-left")
            || props.contains_key("radius-top-right")
            || props.contains_key("radius-bottom-right")
            || props.contains_key("radius-bottom-left")
            || tl > 0.01
            || tr > 0.01
            || br > 0.01
            || bl > 0.01;
        if has_radius {
            props.insert(
                "radius-top-left".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(tl),
                },
            );
            props.insert(
                "radius-top-right".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(tr),
                },
            );
            props.insert(
                "radius-bottom-right".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(br),
                },
            );
            props.insert(
                "radius-bottom-left".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(bl),
                },
            );
        }
        if let Some(sh) = self.shadow {
            props.insert(
                "shadow-x".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(sh.offset_x),
                },
            );
            props.insert(
                "shadow-y".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(sh.offset_y),
                },
            );
            props.insert(
                "shadow-blur".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(sh.blur_radius),
                },
            );
            props.insert(
                "shadow-spread".to_string(),
                ResolvedPropValue::Number {
                    value: f64::from(sh.spread_radius),
                },
            );
            if let Some(col) = sh.color {
                props.insert("shadow-color".to_string(), color_pair_to_prop(col));
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct StateTransitionEntry {
    pub from: InterpolatedVisualProps,
    pub target: InterpolatedVisualProps,
    pub duration_ms: f32,
    pub easing: refinel_core::CubicBezier,
    pub start_ms: Option<f64>,
}

impl StateTransitionEntry {
    pub fn evaluate(&self, now_ms: f64) -> InterpolatedVisualProps {
        let Some(start) = self.start_ms else {
            return self.target;
        };
        let elapsed = (now_ms - start).max(0.0) as f32;
        if elapsed >= self.duration_ms || self.duration_ms <= 0.0 {
            return self.target;
        }
        let raw_t = (elapsed / self.duration_ms).clamp(0.0, 1.0);
        let eased = self.easing.evaluate(raw_t);
        self.from.lerp(&self.target, eased)
    }

    pub fn is_active(&self, now_ms: f64) -> bool {
        self.start_ms
            .is_some_and(|start| (now_ms - start).max(0.0) < f64::from(self.duration_ms))
    }
}

/// Tracks smooth property interpolation for nodes carrying `:transition-duration` (> 0 ms)
/// when `(when ...)` state overrides change their resolved visual properties.
#[derive(Debug, Default, Clone)]
pub struct StateTransitionCache {
    pub entries: HashMap<String, StateTransitionEntry>,
}

impl StateTransitionCache {
    pub fn sync_tree(
        &mut self,
        root: &RenderNode,
        now_ms: f64,
        client: &StudioClientState,
        apply_live_overrides: bool,
    ) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.sync_node(root, now_ms, client, apply_live_overrides, &mut seen);
        self.entries.retain(|id, _| seen.contains(id));
        self.has_active(now_ms)
    }

    fn sync_node(
        &mut self,
        node: &RenderNode,
        now_ms: f64,
        client: &StudioClientState,
        apply_live_overrides: bool,
        seen: &mut std::collections::HashSet<String>,
    ) {
        if !node.id.is_empty() {
            let props = node_props(node, client, apply_live_overrides);
            let duration_ms =
                number_val(props.get("transition-duration")).filter(|v| v.is_finite() && *v > 0.0);
            if let Some(duration_ms) = duration_ms {
                seen.insert(node.id.clone());
                let easing = parse_transition_easing(props.get("transition-easing"));
                let target = InterpolatedVisualProps::from_props(&props);
                let live_drag = apply_live_overrides && node_has_live_visual_override(client, node);
                if let Some(entry) = self.entries.get_mut(&node.id) {
                    if live_drag {
                        entry.from = target;
                        entry.target = target;
                        entry.duration_ms = duration_ms;
                        entry.easing = easing;
                        entry.start_ms = None;
                    } else if !entry.target.approx_eq(&target) {
                        let current = entry.evaluate(now_ms);
                        entry.from = current;
                        entry.target = target;
                        entry.duration_ms = duration_ms;
                        entry.easing = easing;
                        entry.start_ms = Some(now_ms);
                    } else {
                        entry.duration_ms = duration_ms;
                        entry.easing = easing;
                        if entry.start_ms.is_some() && !entry.is_active(now_ms) {
                            entry.from = entry.target;
                            entry.start_ms = None;
                        }
                    }
                } else {
                    self.entries.insert(
                        node.id.clone(),
                        StateTransitionEntry {
                            from: target,
                            target,
                            duration_ms,
                            easing,
                            start_ms: None,
                        },
                    );
                }
            }
        }
        for child in &node.children {
            self.sync_node(child, now_ms, client, apply_live_overrides, seen);
        }
    }

    pub fn has_active(&self, now_ms: f64) -> bool {
        self.entries.values().any(|entry| entry.is_active(now_ms))
    }

    /// Returns interpolated visual properties for `node` only while a transition is active.
    pub fn evaluate_node(
        &self,
        node: &RenderNode,
        now_ms: Option<f64>,
    ) -> Option<InterpolatedVisualProps> {
        let now = now_ms?;
        let entry = self.entries.get(&node.id)?;
        if !entry.is_active(now) {
            return None;
        }
        Some(entry.evaluate(now))
    }

    pub fn apply_overlay<'p>(
        &self,
        node: &RenderNode,
        props: Cow<'p, HashMap<String, ResolvedPropValue>>,
        now_ms: Option<f64>,
    ) -> Cow<'p, HashMap<String, ResolvedPropValue>> {
        let Some(interp) = self.evaluate_node(node, now_ms) else {
            return props;
        };
        let mut owned = props.into_owned();
        interp.apply_to_props(&mut owned);
        Cow::Owned(owned)
    }
}

/// Applies `:text-transform` (`:none`, `:uppercase`, `:lowercase`, `:capitalize`) using
/// the shared core implementation.
pub(crate) fn apply_node_text_transform(
    text: &str,
    props: &HashMap<String, ResolvedPropValue>,
) -> String {
    match keyword_val(props.get("text-transform")) {
        Some(mode) => refinel_core::apply_text_transform(text, mode),
        None => text.to_string(),
    }
}

impl<'a> CanvasRenderOptions<'a> {
    pub fn animation_elapsed_ms(&self, node_id: &str) -> Option<f32> {
        let now = self.animation_now_ms?;
        let starts = self.animation_starts?;
        let start = *starts.get(node_id)?;
        Some((now - start).max(0.0) as f32)
    }

    pub(crate) fn node_props<'p>(
        &'p self,
        node: &RenderNode,
        client: &StudioClientState,
    ) -> Cow<'p, HashMap<String, ResolvedPropValue>> {
        if let Some(prep) = self.prepared
            && let Some(props) = prep.props_for(node)
        {
            return Cow::Borrowed(props);
        }
        Cow::Owned(node_props(node, client, self.apply_live_overrides))
    }

    pub(crate) fn has_animation_trigger(
        &self,
        client: &StudioClientState,
        event: &str,
        source_id: &str,
    ) -> bool {
        if let Some(prep) = self.prepared {
            return prep.has_animation_trigger(event, source_id);
        }
        client.has_animation_trigger(event, source_id)
    }

    pub(crate) fn subtree_wants_fill_width(
        &self,
        children: &[&RenderNode],
        client: &StudioClientState,
    ) -> bool {
        if let Some(prep) = self.prepared {
            let mut all_cached = true;
            for child in children {
                match prep.node_wants_fill_width(child) {
                    Some(true) => return true,
                    Some(false) => {}
                    None => {
                        all_cached = false;
                        break;
                    }
                }
            }
            if all_cached {
                return false;
            }
        }
        subtree_wants_fill_width(children, client, self.apply_live_overrides)
    }
}

/// Parses an optional node animation spec from resolved node properties.
pub fn animation_spec_from_props(
    props: &HashMap<String, ResolvedPropValue>,
) -> Option<refinel_core::AnimationSpec> {
    refinel_core::AnimationSpec::from_resolved_props(props)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct NodeMotionTransform {
    opacity: f32,
    translate_x: f32,
    translate_y: f32,
    scale: f32,
    rotation_deg: f32,
}

fn resolve_motion_and_offset(
    node: &RenderNode,
    props: &HashMap<String, ResolvedPropValue>,
    opts: &CanvasRenderOptions<'_>,
) -> Option<NodeMotionTransform> {
    let offset_x = number_val(props.get("offset-x")).unwrap_or(0.0);
    let offset_y = number_val(props.get("offset-y")).unwrap_or(0.0);
    let static_opacity = opacity_val(props.get("opacity"));
    let has_offset = offset_x.abs() > 0.01 || offset_y.abs() > 0.01;
    let anim_frame = animation_spec_from_props(props).and_then(|spec| {
        let triggered = props.contains_key("animate-on");
        match opts.animation_elapsed_ms(&node.id) {
            Some(elapsed) => Some(spec.evaluate(elapsed)),
            None if triggered => Some(spec.resting_frame()),
            None => None,
        }
    });

    if anim_frame.is_none() && !has_offset && static_opacity.is_none() {
        return None;
    }

    let frame = anim_frame.unwrap_or_default();
    let eff_opacity = (frame.opacity * static_opacity.unwrap_or(1.0)).clamp(0.0, 1.0);
    Some(NodeMotionTransform {
        opacity: eff_opacity,
        translate_x: frame.translate_x + offset_x,
        translate_y: frame.translate_y + offset_y,
        scale: frame.scale,
        rotation_deg: frame.rotation_deg,
    })
}

pub(crate) fn effective_node_scale(
    node: &RenderNode,
    props: &HashMap<String, ResolvedPropValue>,
    opts: &CanvasRenderOptions<'_>,
) -> f32 {
    let base = scale_val(props.get("scale"));
    let anim = resolve_motion_and_offset(node, props, opts)
        .map(|m| m.scale)
        .unwrap_or(1.0);
    (base * anim).clamp(0.0, 10.0)
}

pub(crate) fn effective_node_rotate_deg(
    node: &RenderNode,
    props: &HashMap<String, ResolvedPropValue>,
    opts: &CanvasRenderOptions<'_>,
) -> f32 {
    let base = rotate_val(props.get("rotate"));
    let anim = resolve_motion_and_offset(node, props, opts)
        .map(|m| m.rotation_deg)
        .unwrap_or(0.0);
    base + anim
}

pub(crate) fn apply_motion_and_transition(
    mut d: gpui::Stateful<gpui::Div>,
    node: &RenderNode,
    props: &HashMap<String, ResolvedPropValue>,
    opts: &CanvasRenderOptions<'_>,
    transition_frame: Option<IfTransitionFrame>,
) -> gpui::Stateful<gpui::Div> {
    let base = resolve_motion_and_offset(node, props, opts);
    if base.is_none() && transition_frame.is_none() {
        return d;
    }
    let m = base.unwrap_or(NodeMotionTransform {
        opacity: 1.0,
        translate_x: 0.0,
        translate_y: 0.0,
        scale: 1.0,
        rotation_deg: 0.0,
    });
    let tf = transition_frame.unwrap_or_default();
    let eff_opacity = (m.opacity * tf.opacity).clamp(0.0, 1.0);
    let eff_tx = m.translate_x + tf.translate_x;
    let eff_ty = m.translate_y + tf.translate_y;
    if eff_opacity < 0.999 {
        d = d.opacity(eff_opacity);
    }
    if eff_tx.abs() > 0.01 {
        d = d.left(px(eff_tx));
    }
    if eff_ty.abs() > 0.01 {
        d = d.top(px(eff_ty));
    }
    d
}

const COMPONENT_GRID_MINOR_STEP: f32 = 24.0;
const COMPONENT_GRID_MAJOR_INTERVAL: usize = 4;
const COMPONENT_GRID_LINE_THICKNESS: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ComponentGridColors {
    pub background: Hsla,
    pub minor_line: Hsla,
    pub major_line: Hsla,
}

/// Returns a dedicated neutral workbench surface + grid palette for standalone component editing.
/// Uses a slightly recessed light gray in Light mode and deep neutral charcoal in Dark mode so
/// white/dark component surfaces stand out clearly while text and shadows remain true to theme.
pub(crate) fn component_grid_colors(is_dark: bool) -> ComponentGridColors {
    if is_dark {
        ComponentGridColors {
            background: theme::rgb_u8(11, 13, 18), // #0B0D12
            minor_line: theme::rgba_u8(226, 232, 240, 20),
            major_line: theme::rgba_u8(226, 232, 240, 42),
        }
    } else {
        ComponentGridColors {
            background: theme::rgb_u8(235, 238, 243), // #EBEEF3
            minor_line: theme::rgba_u8(15, 23, 42, 20),
            major_line: theme::rgba_u8(15, 23, 42, 42),
        }
    }
}

pub(crate) fn component_grid_lines(
    origin: f32,
    extent: f32,
    step: f32,
    major_interval: usize,
) -> Vec<(f32, bool)> {
    if extent <= 0.0 || step <= 0.0 {
        return Vec::new();
    }
    let min_pos = origin + 0.5;
    let max_pos = origin + extent - 0.5;
    let mut lines = Vec::new();
    let mut index = 1usize;
    loop {
        let pos = (origin + (index as f32) * step).round();
        if pos >= max_pos {
            break;
        }
        if pos > min_pos {
            let is_major = major_interval > 0 && index.is_multiple_of(major_interval);
            lines.push((pos, is_major));
        }
        index += 1;
    }
    lines
}

fn paint_component_grid_background(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    colors: ComponentGridColors,
) {
    let x0 = f32::from(bounds.origin.x);
    let y0 = f32::from(bounds.origin.y);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 0.0 || height <= 0.0 {
        return;
    }

    window.paint_quad(fill(bounds, colors.background));

    for (x, is_major) in component_grid_lines(
        x0,
        width,
        COMPONENT_GRID_MINOR_STEP,
        COMPONENT_GRID_MAJOR_INTERVAL,
    ) {
        let color = if is_major {
            colors.major_line
        } else {
            colors.minor_line
        };
        window.paint_quad(fill(
            Bounds::new(
                point(px(x), px(y0)),
                size(px(COMPONENT_GRID_LINE_THICKNESS), px(height)),
            ),
            color,
        ));
    }

    for (y, is_major) in component_grid_lines(
        y0,
        height,
        COMPONENT_GRID_MINOR_STEP,
        COMPONENT_GRID_MAJOR_INTERVAL,
    ) {
        let color = if is_major {
            colors.major_line
        } else {
            colors.minor_line
        };
        window.paint_quad(fill(
            Bounds::new(
                point(px(x0), px(y)),
                size(px(width), px(COMPONENT_GRID_LINE_THICKNESS)),
            ),
            color,
        ));
    }
}

/// Renders a Refinel `RenderNode` tree inside GPUI with SwiftUI parity, live bounds tracking,
/// Edit Mode borderless elevation wash, spacing handles, and drag-reorder drop line.
#[allow(clippy::too_many_arguments)]
pub fn render_canvas_tree(
    root: &RenderNode,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    chrome_theme: &ResolvedTheme,
    fonts: &FontCatalog,
    text_inputs: &HashMap<String, Entity<StudioTextInput>>,
    bounds_reg: Rc<RefCell<NodeBoundsRegistry>>,
    opts: &CanvasRenderOptions<'_>,
    callbacks: &CanvasCallbacks,
) -> AnyElement {
    let is_edit_mode = opts.allow_editing && client.is_edit_mode();
    let reg_for_canvas = Rc::clone(&bounds_reg);
    let owned_prepared;
    let opts_with_prep;
    let opts = if opts.prepared.is_some() {
        opts
    } else {
        owned_prepared =
            PreparedCanvasTree::build(root, client, opts.apply_live_overrides, opts.if_transitions);
        opts_with_prep = CanvasRenderOptions {
            prepared: Some(&owned_prepared),
            ..*opts
        };
        &opts_with_prep
    };

    let tree_el = render_node(
        root,
        None,
        !opts.is_component_preview,
        false,
        false,
        None,
        client,
        theme,
        fonts,
        text_inputs,
        &bounds_reg,
        opts,
        callbacks,
        is_edit_mode,
    );

    let component_grid_colors = opts
        .is_component_preview
        .then(|| component_grid_colors(theme.is_dark));

    let scroll_content = if opts.is_component_preview {
        div()
            .w_full()
            .min_h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(48.0))
            .child(tree_el)
            .into_any_element()
    } else {
        tree_el
    };

    let scroll_wrap = div()
        .id(SharedString::from(format!(
            "canvas_scroll:{}",
            opts.scope_id
        )))
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .child(scroll_content);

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
                    reg.reset_for_prepaint(bounds);
                },
                move |bounds, _, window, _| {
                    if let Some(colors) = component_grid_colors {
                        paint_component_grid_background(window, bounds, colors);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(scroll_wrap);

    // Dedicated modal overlay pass with strict z-order: `sheet` < `dialog` < `alert`
    // (ZERO layout footprint in parent stacks; open overlays remain rendered and canvas-selectable
    // in Edit Mode per Plan M12).
    if opts.prepared.is_none_or(|p| p.has_overlay_nodes) {
        let open_sheets = collect_open_sheets(root, client, opts.apply_live_overrides);
        for (sheet_node, sheet_rtl) in &open_sheets {
            container = container.child(render_open_sheet_overlay(
                sheet_node,
                *sheet_rtl,
                client,
                theme,
                fonts,
                text_inputs,
                &bounds_reg,
                opts,
                callbacks,
                is_edit_mode,
            ));
        }
        let open_dialogs = collect_open_dialogs(root, client, opts.apply_live_overrides);
        for (dialog_node, dialog_rtl) in &open_dialogs {
            container = container.child(render_open_dialog_overlay(
                dialog_node,
                *dialog_rtl,
                client,
                theme,
                fonts,
                text_inputs,
                &bounds_reg,
                opts,
                callbacks,
                is_edit_mode,
            ));
        }
        let open_alerts = collect_open_alerts(root, client, opts.apply_live_overrides);
        if !open_alerts.is_empty() {
            container = container.child(render_open_alerts_overlay(
                &open_alerts,
                theme,
                callbacks,
                is_edit_mode,
            ));
        }
    }

    // Edit Mode overlay pass: runs AFTER `scroll_wrap` prepaint so dashed selection/hover
    // outlines, floating node pill, and interactive padding/gap handles always track current-frame
    // layout and scroll bounds with zero 1-frame lag.
    if is_edit_mode {
        let reg_prepaint = Rc::clone(&bounds_reg);
        let reg_paint = Rc::clone(&bounds_reg);
        let selected_id = client.selected_node_id.clone();
        let selected_id_for_paint = selected_id.clone();
        let hovered_id = opts.hovered_node_id.map(ToOwned::to_owned);
        let hovered_spacing = opts.hovered_spacing_handle;
        let active_spacing = opts.active_spacing_drag;
        let drop_preview = opts.active_drop_preview.cloned();
        let theme_copy = *chrome_theme;
        let on_start_spacing = Rc::clone(&callbacks.on_start_spacing_drag);

        let selected_meta = selected_id.as_deref().map(|sel_id| {
            let pill_label = client.display_label_for_node_id(sel_id);
            let spacing = client.selected_node().and_then(|sel_node| {
                let is_container = matches!(
                    sel_node.kind.as_str(),
                    "vstack" | "hstack" | "zstack" | "box" | "sheet" | "dialog"
                );
                if !is_container {
                    return None;
                }
                let eff_props = client.effective_props(sel_node);
                let default_pad = if matches!(sel_node.kind.as_str(), "sheet" | "dialog") {
                    20.0
                } else {
                    0.0
                };
                let cur_padding =
                    resolved_padding_edges(&eff_props, default_pad, default_pad).right;
                let cur_gap = number_val(eff_props.get("gap")).unwrap_or(0.0).max(0.0);
                let is_stack = matches!(
                    sel_node.kind.as_str(),
                    "vstack" | "hstack" | "sheet" | "dialog"
                );
                Some((cur_padding, cur_gap, is_stack))
            });
            (sel_id.to_string(), pill_label, spacing)
        });
        let selected_spacing_for_paint =
            selected_meta.as_ref().and_then(|(_, _, spacing)| *spacing);

        container = container.child(
            canvas(
                move |canvas_bounds, window, _| {
                    let mut prepaint = EditOverlayPrepaint {
                        node_pill: None,
                        spacing_handles: Vec::new(),
                        drag_badge: None,
                    };

                    let Some((ref sel_id, ref pill_label, spacing_info)) = selected_meta else {
                        return prepaint;
                    };

                    let mut reg = reg_prepaint.borrow_mut();
                    reg.spacing_handles.clear();

                    let Some(geom) = reg.nodes.get(sel_id).cloned() else {
                        return prepaint;
                    };

                    // Floating solid Apple-blue node ID pill (10px above selected node, clear of dashed border)
                    if !pill_label.is_empty()
                        && let Some((pill_bounds, line)) =
                            layout_node_pill(&geom, canvas_bounds, pill_label, theme_copy, window)
                    {
                        prepaint.node_pill = Some(PreparedPill {
                            bounds: pill_bounds,
                            line,
                        });
                    }

                    // Interactive padding & gap drag handles for selected container (`vstack`/`hstack`/`box`)
                    if let Some((cur_padding, cur_gap, is_stack)) = spacing_info {
                        let handles = compute_container_spacing_handles(
                            &geom,
                            &reg,
                            canvas_bounds,
                            cur_padding,
                            is_stack,
                            hovered_spacing,
                            active_spacing.map(|(k, _)| k),
                        );

                        if let Some(pad) = handles.padding {
                            reg.spacing_handles.push((pad.kind, pad.hit_bounds));
                            let hitbox = window.insert_hitbox(
                                pad.hit_bounds,
                                HitboxBehavior::BlockMouseExceptScroll,
                            );
                            prepaint.spacing_handles.push(PreparedSpacingHandle {
                                layout: pad,
                                hitbox,
                                current_value: cur_padding as f64,
                            });
                        }

                        if let Some(gap) = handles.gap {
                            reg.spacing_handles.push((gap.kind, gap.hit_bounds));
                            let hitbox = window.insert_hitbox(
                                gap.hit_bounds,
                                HitboxBehavior::BlockMouseExceptScroll,
                            );
                            prepaint.spacing_handles.push(PreparedSpacingHandle {
                                layout: gap,
                                hitbox,
                                current_value: cur_gap as f64,
                            });
                        }

                        // Compact live `pt` value pill while actively dragging a spacing handle
                        if let Some((drag_kind, drag_val)) = active_spacing
                            && let Some(active_handle) = prepaint
                                .spacing_handles
                                .iter()
                                .find(|h| h.layout.kind == drag_kind)
                        {
                            let (outline_bounds, _) = selection_outline_rect(&geom, canvas_bounds);
                            let badge_text = format!("{} pt", drag_val.round() as i64);
                            if let Some((badge_bounds, line)) = layout_drag_value_badge(
                                &active_handle.layout,
                                outline_bounds,
                                prepaint.node_pill.as_ref().map(|p| p.bounds),
                                canvas_bounds,
                                &badge_text,
                                theme_copy,
                                window,
                            ) {
                                prepaint.drag_badge = Some(PreparedPill {
                                    bounds: badge_bounds,
                                    line,
                                });
                            }
                        }
                    }

                    prepaint
                },
                move |canvas_bounds, prepaint, window, cx| {
                    let reg = reg_paint.borrow();

                    // Determine which spacing handle (if any) is hovered or actively dragged
                    let active_or_hovered_kind = active_spacing.map(|(k, _)| k).or_else(|| {
                        prepaint
                            .spacing_handles
                            .iter()
                            .find(|h| h.hitbox.is_hovered(window))
                            .map(|h| h.layout.kind)
                            .or(hovered_spacing)
                    });

                    // 1) Translucent spacing guide wash when hovering or dragging a spacing handle
                    if let (Some(sel_id), Some((cur_padding, _, _)), Some(guide_kind)) = (
                        selected_id_for_paint.as_deref(),
                        selected_spacing_for_paint,
                        active_or_hovered_kind,
                    ) && let Some(geom) = reg.nodes.get(sel_id)
                    {
                        let is_dragging = active_spacing.is_some();
                        paint_spacing_guide_washes(
                            window,
                            geom,
                            &reg,
                            guide_kind,
                            cur_padding,
                            is_dragging,
                            theme_copy.accent,
                        );
                    }

                    // 2) Hover & selection dashed outlines (suppress child hover when hovering a handle)
                    let suppress_node_hover = active_or_hovered_kind.is_some();
                    for id in &reg.paint_order {
                        let Some(geom) = reg.nodes.get(id) else {
                            continue;
                        };
                        let is_selected = selected_id_for_paint.as_deref() == Some(id.as_str());
                        let is_hovered = !suppress_node_hover
                            && !is_selected
                            && !geom.is_root
                            && hovered_id.as_deref() == Some(id.as_str());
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
                                theme_copy.hover_outline,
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
                                theme_copy.selection_outline,
                            );
                        }
                    }

                    // 3) Floating solid Apple-blue node ID pill
                    if let Some(ref pill) = prepaint.node_pill {
                        paint_overlay_pill(window, cx, pill, theme_copy);
                    }

                    // 4) Interactive padding & gap drag handle capsules
                    let handle_shadows = theme_copy.pill_shadows();
                    let current_view = window.current_view();
                    for handle in &prepaint.spacing_handles {
                        let is_dragging_this =
                            active_spacing.is_some_and(|(k, _)| k == handle.layout.kind);
                        let is_hovered_this = handle.hitbox.is_hovered(window)
                            || hovered_spacing == Some(handle.layout.kind);
                        let emphasized = is_dragging_this || is_hovered_this;

                        let mut visual = handle.layout.visual_bounds;
                        if emphasized {
                            if handle.layout.vertical {
                                let cx =
                                    f32::from(visual.origin.x) + f32::from(visual.size.width) * 0.5;
                                visual.origin.x = px(cx - SPACING_HANDLE_ACTIVE_THICKNESS * 0.5);
                                visual.size.width = px(SPACING_HANDLE_ACTIVE_THICKNESS);
                            } else {
                                let cy = f32::from(visual.origin.y)
                                    + f32::from(visual.size.height) * 0.5;
                                visual.origin.y = px(cy - SPACING_HANDLE_ACTIVE_THICKNESS * 0.5);
                                visual.size.height = px(SPACING_HANDLE_ACTIVE_THICKNESS);
                            }
                        }
                        let radius =
                            f32::from(visual.size.width).min(f32::from(visual.size.height)) * 0.5;
                        let corner_radii = Corners::all(px(radius));
                        let fill_color = if emphasized {
                            theme_copy.accent_hover
                        } else {
                            theme_copy.accent
                        };

                        window.paint_shadows(visual, corner_radii, &handle_shadows);
                        let mut quad = fill(visual, fill_color);
                        quad.corner_radii = corner_radii;
                        window.paint_quad(quad);

                        let cursor = if handle.layout.vertical {
                            CursorStyle::ResizeLeftRight
                        } else {
                            CursorStyle::ResizeUpDown
                        };
                        window.set_cursor_style(cursor, &handle.hitbox);

                        let hb_hover = handle.hitbox.clone();
                        let was_hovered = hb_hover.is_hovered(window);
                        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                            let now_hovered = hb_hover.is_hovered(window);
                            if phase == DispatchPhase::Capture && now_hovered != was_hovered {
                                cx.notify(current_view);
                            }
                        });

                        if let Some(ref sel_id) = selected_id_for_paint {
                            let hb_down = handle.hitbox.clone();
                            let on_start = Rc::clone(&on_start_spacing);
                            let sel_owned = sel_id.clone();
                            let kind = handle.layout.kind;
                            let cur_val = handle.current_value;
                            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                                if phase == DispatchPhase::Bubble
                                    && ev.button == MouseButton::Left
                                    && hb_down.is_hovered(window)
                                {
                                    cx.stop_propagation();
                                    on_start(
                                        sel_owned.clone(),
                                        kind,
                                        cur_val,
                                        ev.position,
                                        window,
                                        cx,
                                    );
                                }
                            });
                        }
                    }

                    // 5) Live numeric value pill while actively dragging a spacing handle
                    if let Some(ref badge) = prepaint.drag_badge {
                        paint_overlay_pill(window, cx, badge, theme_copy);
                    }

                    // 6) Crisp 3px Apple-blue drag-reorder drop indicator line + end dots
                    if let Some(ref drop) = drop_preview {
                        let mut line_q = fill(drop.line_bounds, theme_copy.accent);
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
                                Bounds::new(
                                    point(px(dx - 3.5), px(dy - 3.5)),
                                    size(px(7.0), px(7.0)),
                                ),
                                theme_copy.accent,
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
    }

    container.into_any_element()
}

const SPACING_HANDLE_IDLE_THICKNESS: f32 = 3.0;
const SPACING_HANDLE_ACTIVE_THICKNESS: f32 = 4.5;
const SPACING_HANDLE_HIT_HALF_BREADTH: f32 = 7.0;

fn visible_stack_children<'a>(
    geom: &NodeGeometry,
    reg: &'a NodeBoundsRegistry,
) -> Vec<&'a NodeGeometry> {
    geom.child_ids
        .iter()
        .filter_map(|cid| reg.nodes.get(cid))
        .filter(|g| f32::from(g.bounds.size.width) > 0.5 && f32::from(g.bounds.size.height) > 0.5)
        .collect()
}

/// Computes exact current-frame window-space placement for a selected container's padding and gap
/// drag handles.
///
/// - The padding handle sits centered inside the actual right padding band (`[gx1 - padding, gx1]`)
///   so it never overlaps child content (such as text or trailing buttons) when padding is small
///   or zero, and tracks the middle of the padding band as padding grows.
/// - The gap handle sits centered between the first viewport-visible adjacent pair of non-empty
///   children, aligned to their cross-axis overlap so it stays visually anchored between them.
pub(crate) fn compute_container_spacing_handles(
    geom: &NodeGeometry,
    reg: &NodeBoundsRegistry,
    canvas_bounds: Bounds<Pixels>,
    cur_padding: f32,
    is_stack: bool,
    hovered_handle: Option<SpacingHandleKind>,
    active_handle: Option<SpacingHandleKind>,
) -> ContainerSpacingHandles {
    if !geom.is_container {
        return ContainerSpacingHandles {
            padding: None,
            gap: None,
        };
    }

    let cx0 = f32::from(canvas_bounds.origin.x);
    let cy0 = f32::from(canvas_bounds.origin.y);
    let cw = f32::from(canvas_bounds.size.width);
    let ch = f32::from(canvas_bounds.size.height);
    let cx1 = cx0 + cw;
    let cy1 = cy0 + ch;

    let gx0 = f32::from(geom.bounds.origin.x);
    let gy0 = f32::from(geom.bounds.origin.y);
    let gw = f32::from(geom.bounds.size.width);
    let gh = f32::from(geom.bounds.size.height);
    let gx1 = gx0 + gw;
    let gy1 = gy0 + gh;

    if gw < 8.0 || gh < 8.0 {
        return ContainerSpacingHandles {
            padding: None,
            gap: None,
        };
    }

    // 1) Right-edge padding handle centered inside the container's right padding band.
    let vis_y0 = gy0.max(cy0 + 8.0);
    let vis_y1 = gy1.min(cy1 - 8.0);
    let vis_h = vis_y1 - vis_y0;
    let mut padding_layout = if vis_h > 12.0 && gx1 > cx0 + 8.0 && gx0 < cx1 - 8.0 {
        let pad_emphasized = active_handle == Some(SpacingHandleKind::Padding)
            || hovered_handle == Some(SpacingHandleKind::Padding);
        let pad_w = if pad_emphasized {
            SPACING_HANDLE_ACTIVE_THICKNESS
        } else {
            SPACING_HANDLE_IDLE_THICKNESS
        };
        let pad_h = (vis_h * 0.36)
            .clamp(14.0, 24.0)
            .min((vis_h - 6.0).max(10.0));
        let eff_pad = cur_padding.clamp(0.0, gw * 0.5);
        let ideal_cx = gx1 - eff_pad * 0.5;
        let min_cx = (gx0 + 4.0).max(cx0 + 8.0);
        let max_cx = if geom.is_root {
            let (outline_b, _) = selection_outline_rect(geom, canvas_bounds);
            let outline_x1 = f32::from(outline_b.origin.x) + f32::from(outline_b.size.width);
            (outline_x1 - 5.5).max(min_cx)
        } else {
            (cx1 - 8.0).max(min_cx)
        };
        let pad_cx = ideal_cx.clamp(min_cx, max_cx);
        let pad_cy = (vis_y0 + vis_y1) * 0.5;
        let hit_h = (pad_h + 10.0).min(vis_h.max(pad_h));
        Some(SpacingHandleLayout {
            kind: SpacingHandleKind::Padding,
            visual_bounds: Bounds::new(
                point(px(pad_cx - pad_w * 0.5), px(pad_cy - pad_h * 0.5)),
                size(px(pad_w), px(pad_h)),
            ),
            hit_bounds: Bounds::new(
                point(
                    px(pad_cx - SPACING_HANDLE_HIT_HALF_BREADTH),
                    px(pad_cy - hit_h * 0.5),
                ),
                size(px(SPACING_HANDLE_HIT_HALF_BREADTH * 2.0), px(hit_h)),
            ),
            vertical: true,
        })
    } else {
        None
    };

    // 2) Gap handle between the first viewport-visible adjacent pair of non-empty stack children.
    let mut gap_layout = None;
    if is_stack {
        let visible_children = visible_stack_children(geom, reg);
        let gap_emphasized = active_handle == Some(SpacingHandleKind::Gap)
            || hovered_handle == Some(SpacingHandleKind::Gap);
        let gap_thick = if gap_emphasized {
            SPACING_HANDLE_ACTIVE_THICKNESS
        } else {
            SPACING_HANDLE_IDLE_THICKNESS
        };

        for pair in visible_children.windows(2) {
            let c0 = pair[0];
            let c1 = pair[1];
            let c0_x0 = f32::from(c0.bounds.origin.x);
            let c0_y0 = f32::from(c0.bounds.origin.y);
            let c0_w = f32::from(c0.bounds.size.width);
            let c0_h = f32::from(c0.bounds.size.height);
            let c1_x0 = f32::from(c1.bounds.origin.x);
            let c1_y0 = f32::from(c1.bounds.origin.y);
            let c1_w = f32::from(c1.bounds.size.width);
            let c1_h = f32::from(c1.bounds.size.height);

            if geom.is_hstack {
                let gap_cx = (c0_x0 + c0_w + c1_x0) * 0.5;
                if gap_cx < cx0 + 4.0 || gap_cx > cx1 - 4.0 {
                    continue;
                }
                let ov_y0 = c0_y0.max(c1_y0).max(cy0 + 8.0);
                let ov_y1 = (c0_y0 + c0_h).min(c1_y0 + c1_h).min(cy1 - 8.0);
                let (gap_cy, span_h) = if ov_y1 > ov_y0 + 4.0 {
                    ((ov_y0 + ov_y1) * 0.5, ov_y1 - ov_y0)
                } else {
                    let avg_cy = (c0_y0 + c0_h * 0.5 + c1_y0 + c1_h * 0.5) * 0.5;
                    if avg_cy < cy0 + 8.0 || avg_cy > cy1 - 8.0 {
                        continue;
                    }
                    (avg_cy, c0_h.min(c1_h).max(14.0))
                };
                if gap_cy < cy0 + 6.0 || gap_cy > cy1 - 6.0 {
                    continue;
                }
                let bar_h = (span_h * 0.42)
                    .clamp(12.0, 22.0)
                    .min((span_h - 4.0).max(10.0));
                let hit_h = (bar_h + 10.0).min(span_h.max(bar_h));
                gap_layout = Some(SpacingHandleLayout {
                    kind: SpacingHandleKind::Gap,
                    visual_bounds: Bounds::new(
                        point(px(gap_cx - gap_thick * 0.5), px(gap_cy - bar_h * 0.5)),
                        size(px(gap_thick), px(bar_h)),
                    ),
                    hit_bounds: Bounds::new(
                        point(
                            px(gap_cx - SPACING_HANDLE_HIT_HALF_BREADTH),
                            px(gap_cy - hit_h * 0.5),
                        ),
                        size(px(SPACING_HANDLE_HIT_HALF_BREADTH * 2.0), px(hit_h)),
                    ),
                    vertical: true,
                });
                break;
            } else {
                let gap_cy = (c0_y0 + c0_h + c1_y0) * 0.5;
                if gap_cy < cy0 + 4.0 || gap_cy > cy1 - 4.0 {
                    continue;
                }
                let ov_x0 = c0_x0.max(c1_x0).max(cx0 + 8.0);
                let ov_x1 = (c0_x0 + c0_w).min(c1_x0 + c1_w).min(cx1 - 8.0);
                let (mut gap_cx, span_w) = if ov_x1 > ov_x0 + 8.0 {
                    ((ov_x0 + ov_x1) * 0.5, ov_x1 - ov_x0)
                } else {
                    let vis_x0 = gx0.max(cx0 + 8.0);
                    let vis_x1 = gx1.min(cx1 - 8.0);
                    if vis_x1 <= vis_x0 + 8.0 {
                        continue;
                    }
                    ((vis_x0 + vis_x1) * 0.5, vis_x1 - vis_x0)
                };
                let mut bar_w = (span_w * 0.24)
                    .clamp(16.0, 28.0)
                    .min((span_w - 8.0).max(12.0));
                if let Some(pad) = padding_layout {
                    let pad_left = f32::from(pad.visual_bounds.origin.x);
                    let max_right = pad_left - 6.0;
                    if gap_cx + bar_w * 0.5 > max_right {
                        let available = (max_right - (gx0 + 6.0)).max(10.0);
                        bar_w = bar_w.min(available);
                        gap_cx = (max_right - bar_w * 0.5).max(gx0 + 6.0 + bar_w * 0.5);
                    }
                }
                if gap_cx < cx0 + 6.0 || gap_cx > cx1 - 6.0 {
                    continue;
                }
                let hit_w = (bar_w + 10.0).min(span_w.max(bar_w));
                gap_layout = Some(SpacingHandleLayout {
                    kind: SpacingHandleKind::Gap,
                    visual_bounds: Bounds::new(
                        point(px(gap_cx - bar_w * 0.5), px(gap_cy - gap_thick * 0.5)),
                        size(px(bar_w), px(gap_thick)),
                    ),
                    hit_bounds: Bounds::new(
                        point(
                            px(gap_cx - hit_w * 0.5),
                            px(gap_cy - SPACING_HANDLE_HIT_HALF_BREADTH),
                        ),
                        size(px(hit_w), px(SPACING_HANDLE_HIT_HALF_BREADTH * 2.0)),
                    ),
                    vertical: false,
                });
                break;
            }
        }
    }

    // Prevent horizontal hitboxes from overlapping on very narrow hstacks.
    if geom.is_hstack
        && let (Some(pad), Some(gap)) = (padding_layout.as_mut(), gap_layout.as_mut())
    {
        let pad_cx =
            f32::from(pad.visual_bounds.origin.x) + f32::from(pad.visual_bounds.size.width) * 0.5;
        let gap_cx =
            f32::from(gap.visual_bounds.origin.x) + f32::from(gap.visual_bounds.size.width) * 0.5;
        let dx = (pad_cx - gap_cx).abs();
        let max_half = (dx * 0.5 - 1.0).clamp(2.5, SPACING_HANDLE_HIT_HALF_BREADTH);
        if max_half < SPACING_HANDLE_HIT_HALF_BREADTH {
            pad.hit_bounds.origin.x = px(pad_cx - max_half);
            pad.hit_bounds.size.width = px(max_half * 2.0);
            gap.hit_bounds.origin.x = px(gap_cx - max_half);
            gap.hit_bounds.size.width = px(max_half * 2.0);
        }
    }

    ContainerSpacingHandles {
        padding: padding_layout,
        gap: gap_layout,
    }
}

fn shape_overlay_pill_line(
    label: &str,
    font_size: f32,
    theme: ResolvedTheme,
    window: &Window,
) -> ShapedLine {
    let text = SharedString::from(label.to_string());
    let mut f = font(ui_font_family());
    f.weight = FontWeight::SEMIBOLD;
    let run = TextRun {
        len: text.len(),
        font: f,
        color: theme.on_accent,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text, px(font_size), &[run], None)
}

fn layout_node_pill(
    geom: &NodeGeometry,
    canvas_bounds: Bounds<Pixels>,
    label: &str,
    theme: ResolvedTheme,
    window: &Window,
) -> Option<(Bounds<Pixels>, ShapedLine)> {
    let cx0 = f32::from(canvas_bounds.origin.x);
    let cy0 = f32::from(canvas_bounds.origin.y);
    let cw = f32::from(canvas_bounds.size.width);
    let ch = f32::from(canvas_bounds.size.height);
    let cx1 = cx0 + cw;
    let cy1 = cy0 + ch;

    let gx0 = f32::from(geom.bounds.origin.x);
    let gy0 = f32::from(geom.bounds.origin.y);
    let gx1 = gx0 + f32::from(geom.bounds.size.width);
    let gy1 = gy0 + f32::from(geom.bounds.size.height);

    // Hide the floating pill if a non-root node has scrolled completely out of the canvas viewport.
    if !geom.is_root && (gy1 < cy0 || gy0 > cy1 || gx1 < cx0 || gx0 > cx1) {
        return None;
    }

    let line = shape_overlay_pill_line(label, 10.5, theme, window);
    let pill_h = 20.0_f32;
    let pill_w = (f32::from(line.width) + 16.0).clamp(32.0, (cw - 16.0).max(32.0));

    let (pill_x, pill_y) = if geom.is_root {
        (cx0 + 14.0, cy0 + 14.0)
    } else {
        let px_clamped = gx0.clamp(cx0 + 8.0, (cx1 - pill_w - 8.0).max(cx0 + 8.0));
        let py_clamped =
            (gy0 - pill_h - 10.0).clamp(cy0 + 8.0, (cy1 - pill_h - 8.0).max(cy0 + 8.0));
        (px_clamped, py_clamped)
    };

    Some((
        Bounds::new(point(px(pill_x), px(pill_y)), size(px(pill_w), px(pill_h))),
        line,
    ))
}

fn layout_drag_value_badge(
    handle: &SpacingHandleLayout,
    outline_bounds: Bounds<Pixels>,
    node_pill_bounds: Option<Bounds<Pixels>>,
    canvas_bounds: Bounds<Pixels>,
    label: &str,
    theme: ResolvedTheme,
    window: &Window,
) -> Option<(Bounds<Pixels>, ShapedLine)> {
    let cx0 = f32::from(canvas_bounds.origin.x);
    let cy0 = f32::from(canvas_bounds.origin.y);
    let cw = f32::from(canvas_bounds.size.width);
    let ch = f32::from(canvas_bounds.size.height);
    let cx1 = cx0 + cw;
    let cy1 = cy0 + ch;

    let line = shape_overlay_pill_line(label, 10.0, theme, window);
    let badge_h = 18.0_f32;
    let badge_w = (f32::from(line.width) + 12.0).clamp(30.0, (cw - 16.0).max(30.0));

    let hx0 = f32::from(handle.visual_bounds.origin.x);
    let hy0 = f32::from(handle.visual_bounds.origin.y);
    let hw = f32::from(handle.visual_bounds.size.width);
    let hh = f32::from(handle.visual_bounds.size.height);
    let hx1 = hx0 + hw;
    let hy1 = hy0 + hh;
    let hcx = hx0 + hw * 0.5;
    let hcy = hy0 + hh * 0.5;
    let outline_x1 = f32::from(outline_bounds.origin.x) + f32::from(outline_bounds.size.width);

    let (raw_x, raw_y) = match handle.kind {
        SpacingHandleKind::Padding => {
            let outside_right_x = outline_x1.max(hx1) + 8.0;
            let x = if outside_right_x + badge_w <= cx1 - 8.0 {
                outside_right_x
            } else {
                hx0 - 8.0 - badge_w
            };
            (x, hcy - badge_h * 0.5)
        }
        SpacingHandleKind::Gap if handle.vertical => {
            let below_y = hy1 + 6.0;
            let y = if below_y + badge_h <= cy1 - 8.0 {
                below_y
            } else {
                hy0 - 6.0 - badge_h
            };
            (hcx - badge_w * 0.5, y)
        }
        SpacingHandleKind::Gap => {
            let right_x = hx1 + 8.0;
            let x = if right_x + badge_w <= cx1 - 8.0 {
                right_x
            } else {
                hx0 - 8.0 - badge_w
            };
            (x, hcy - badge_h * 0.5)
        }
    };

    let mut bx = raw_x.clamp(cx0 + 8.0, (cx1 - badge_w - 8.0).max(cx0 + 8.0));
    let mut by = raw_y.clamp(cy0 + 8.0, (cy1 - badge_h - 8.0).max(cy0 + 8.0));
    let mut bounds = Bounds::new(point(px(bx), px(by)), size(px(badge_w), px(badge_h)));

    // Nudge vertically if the drag badge would collide with the node ID pill.
    if let Some(pill_b) = node_pill_bounds
        && bounds.intersects(&pill_b)
    {
        let below = f32::from(pill_b.origin.y) + f32::from(pill_b.size.height) + 6.0;
        if below + badge_h <= cy1 - 8.0 {
            by = below;
        } else {
            bx = (f32::from(pill_b.origin.x) + f32::from(pill_b.size.width) + 6.0)
                .clamp(cx0 + 8.0, (cx1 - badge_w - 8.0).max(cx0 + 8.0));
        }
        bounds = Bounds::new(point(px(bx), px(by)), size(px(badge_w), px(badge_h)));
    }

    Some((bounds, line))
}

fn paint_overlay_pill(
    window: &mut Window,
    cx: &mut App,
    pill: &PreparedPill,
    theme: ResolvedTheme,
) {
    let h = f32::from(pill.bounds.size.height);
    let corner_radii = Corners::all(px(h * 0.5));
    let shadows = theme.pill_shadows();
    window.paint_shadows(pill.bounds, corner_radii, &shadows);

    let mut bg = fill(pill.bounds, theme.accent);
    bg.corner_radii = corner_radii;
    window.paint_quad(bg);

    let clip = pill.bounds.intersect(&window.content_mask().bounds);
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        let pill_w = f32::from(pill.bounds.size.width);
        let text_w = f32::from(pill.line.width);
        let text_x = if text_w + 12.0 <= pill_w {
            f32::from(pill.bounds.origin.x) + (pill_w - text_w) * 0.5
        } else {
            f32::from(pill.bounds.origin.x) + 8.0
        };
        let _ = pill.line.paint(
            point(px(text_x), pill.bounds.origin.y),
            pill.bounds.size.height,
            window,
            cx,
        );
    });
}

fn paint_spacing_guide_washes(
    window: &mut Window,
    geom: &NodeGeometry,
    reg: &NodeBoundsRegistry,
    kind: SpacingHandleKind,
    cur_padding: f32,
    is_dragging: bool,
    accent: Hsla,
) {
    let wash_color = accent.opacity(if is_dragging { 0.18 } else { 0.12 });
    let seam_color = accent.opacity(if is_dragging { 0.38 } else { 0.28 });

    let gx0 = f32::from(geom.bounds.origin.x);
    let gy0 = f32::from(geom.bounds.origin.y);
    let gw = f32::from(geom.bounds.size.width);
    let gh = f32::from(geom.bounds.size.height);
    let gx1 = gx0 + gw;
    let gy1 = gy0 + gh;

    match kind {
        SpacingHandleKind::Padding => {
            let eff_pad = cur_padding.clamp(0.0, (gw * 0.5).min(gh * 0.5));
            if eff_pad <= 0.5 {
                return;
            }
            let r = geom.radius.clamp(0.0, eff_pad);
            let inner_h = (gh - eff_pad * 2.0).max(0.0);

            // Top band
            let mut top_q = fill(
                Bounds::new(point(px(gx0), px(gy0)), size(px(gw), px(eff_pad))),
                wash_color,
            );
            top_q.corner_radii = Corners {
                top_left: px(r),
                top_right: px(r),
                bottom_right: px(0.0),
                bottom_left: px(0.0),
            };
            window.paint_quad(top_q);

            // Bottom band
            let mut bot_q = fill(
                Bounds::new(point(px(gx0), px(gy1 - eff_pad)), size(px(gw), px(eff_pad))),
                wash_color,
            );
            bot_q.corner_radii = Corners {
                top_left: px(0.0),
                top_right: px(0.0),
                bottom_right: px(r),
                bottom_left: px(r),
            };
            window.paint_quad(bot_q);

            // Left & right side bands between top and bottom (zero double-blended corners)
            if inner_h > 0.5 {
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(gx0), px(gy0 + eff_pad)),
                        size(px(eff_pad), px(inner_h)),
                    ),
                    wash_color,
                ));
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(gx1 - eff_pad), px(gy0 + eff_pad)),
                        size(px(eff_pad), px(inner_h)),
                    ),
                    wash_color,
                ));
            }
        }
        SpacingHandleKind::Gap => {
            let visible_children = visible_stack_children(geom, reg);
            for pair in visible_children.windows(2) {
                let a = pair[0];
                let b = pair[1];
                let ax0 = f32::from(a.bounds.origin.x);
                let ay0 = f32::from(a.bounds.origin.y);
                let aw = f32::from(a.bounds.size.width);
                let ah = f32::from(a.bounds.size.height);
                let bx0 = f32::from(b.bounds.origin.x);
                let by0 = f32::from(b.bounds.origin.y);
                let bw = f32::from(b.bounds.size.width);
                let bh = f32::from(b.bounds.size.height);

                if geom.is_hstack {
                    let x0 = ax0 + aw;
                    let x1 = bx0;
                    let y0 = ay0.min(by0);
                    let y1 = (ay0 + ah).max(by0 + bh);
                    let h = (y1 - y0).max(0.0);
                    if h <= 0.5 {
                        continue;
                    }
                    if x1 - x0 > 0.5 {
                        window.paint_quad(fill(
                            Bounds::new(point(px(x0), px(y0)), size(px(x1 - x0), px(h))),
                            wash_color,
                        ));
                    } else if (x1 - x0).abs() <= 0.5 {
                        let mid = (x0 + x1) * 0.5;
                        window.paint_quad(fill(
                            Bounds::new(point(px(mid - 0.75), px(y0)), size(px(1.5), px(h))),
                            seam_color,
                        ));
                    }
                } else {
                    let y0 = ay0 + ah;
                    let y1 = by0;
                    let x0 = ax0.min(bx0);
                    let x1 = (ax0 + aw).max(bx0 + bw);
                    let w = (x1 - x0).max(0.0);
                    if w <= 0.5 {
                        continue;
                    }
                    if y1 - y0 > 0.5 {
                        window.paint_quad(fill(
                            Bounds::new(point(px(x0), px(y0)), size(px(w), px(y1 - y0))),
                            wash_color,
                        ));
                    } else if (y1 - y0).abs() <= 0.5 {
                        let mid = (y0 + y1) * 0.5;
                        window.paint_quad(fill(
                            Bounds::new(point(px(x0), px(mid - 0.75)), size(px(w), px(1.5))),
                            seam_color,
                        ));
                    }
                }
            }
        }
    }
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

/// Returns the children that participate in container layout & stack gap calculation.
/// Expands transparent `if`/`for` nodes, skips `visible == false` nodes, AND skips `"alert"`,
/// `"sheet"`, and `"dialog"` nodes so overlays consume ZERO layout footprint and ZERO stack gap.
#[cfg(test)]
pub(crate) fn layout_visible_children<'a>(
    children: &'a [RenderNode],
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> Vec<&'a RenderNode> {
    flatten_transparent_children(children)
        .into_iter()
        .filter(|child| {
            if matches!(child.kind.as_str(), "alert" | "sheet" | "dialog") {
                return false;
            }
            let child_props = node_props(child, client, apply_live_overrides);
            bool_val(child_props.get("visible")) != Some(false)
        })
        .collect()
}

/// Transition-aware variant of `layout_visible_children` that keeps exiting `if :transition`
/// cached subtrees visible only while their exit animation is active, and yields nothing
/// (zero phantom gap) once hidden.
pub(crate) fn layout_visible_children_with_transitions<'a>(
    children: &'a [RenderNode],
    client: &StudioClientState,
    _apply_live_overrides: bool,
    opts: &CanvasRenderOptions<'a>,
    is_rtl: bool,
) -> Vec<(&'a RenderNode, Option<IfTransitionFrame>)> {
    let mut out = Vec::new();
    collect_visible_children_with_transitions(children, client, opts, is_rtl, &mut out);
    out
}

fn collect_visible_children_with_transitions<'a>(
    children: &'a [RenderNode],
    client: &StudioClientState,
    opts: &CanvasRenderOptions<'a>,
    is_rtl: bool,
    out: &mut Vec<(&'a RenderNode, Option<IfTransitionFrame>)>,
) {
    for child in children {
        match child.kind.as_str() {
            "if" => {
                if let Some(cache) = opts.if_transitions {
                    let props = opts.node_props(child, client);
                    let trans =
                        IfTransitionKind::from_keyword(keyword_val(props.get("transition")));
                    if trans != IfTransitionKind::None {
                        match cache.resolve_if_transition_view(child, opts.animation_now_ms, is_rtl)
                        {
                            IfTransitionView::Empty => {}
                            IfTransitionView::Single(resolved, frame) => {
                                if !matches!(resolved.kind.as_str(), "alert" | "sheet" | "dialog") {
                                    let rp = opts.node_props(resolved, client);
                                    if bool_val(rp.get("visible")) != Some(false) {
                                        out.push((resolved, frame));
                                    }
                                }
                            }
                            IfTransitionView::Swap { .. } => {
                                out.push((child, None));
                            }
                        }
                        continue;
                    }
                }
                if let Some(active) = child.children.first() {
                    collect_visible_children_with_transitions(
                        std::slice::from_ref(active),
                        client,
                        opts,
                        is_rtl,
                        out,
                    );
                }
            }
            "for" => {
                collect_visible_children_with_transitions(
                    &child.children,
                    client,
                    opts,
                    is_rtl,
                    out,
                );
            }
            "alert" | "sheet" | "dialog" => {}
            _ => {
                let child_props = opts.node_props(child, client);
                if bool_val(child_props.get("visible")) != Some(false) {
                    out.push((child, None));
                }
            }
        }
    }
}

/// Neutral adaptive surface background for `sheet` & `dialog` overlays when `:bg` is omitted:
/// `#FFFFFF` (light) / `#1C1C1E` (dark) per Plan R2-m1.
pub(crate) fn overlay_default_bg(theme: &ResolvedTheme) -> Hsla {
    if theme.is_dark {
        theme::rgb_u8(28, 28, 30) // #1C1C1E
    } else {
        theme::rgb_u8(255, 255, 255) // #FFFFFF
    }
}

/// Resolves `:layout-direction` (`:ltr` / `:rtl`), inheriting `inherited_rtl` when omitted.
pub(crate) fn resolve_layout_direction(
    props: &HashMap<String, ResolvedPropValue>,
    inherited_rtl: bool,
) -> bool {
    match keyword_val(props.get("layout-direction"))
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("rtl") => true,
        Some("ltr") => false,
        _ => inherited_rtl,
    }
}

/// Flips horizontal `AxisAlign::Start` <-> `AxisAlign::End` under RTL.
pub(crate) fn flip_axis_align_for_rtl(align: AxisAlign, is_rtl: bool) -> AxisAlign {
    if !is_rtl {
        return align;
    }
    match align {
        AxisAlign::Start => AxisAlign::End,
        AxisAlign::End => AxisAlign::Start,
        AxisAlign::Center => AxisAlign::Center,
    }
}

/// Resolves horizontal text alignment with RTL awareness (`leading` -> Right, `trailing` -> Left).
pub(crate) fn resolve_text_align_for_rtl(raw_align: Option<&str>, is_rtl: bool) -> TextAlign {
    match raw_align.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("center") => TextAlign::Center,
        Some("trailing") | Some("right") => {
            if is_rtl {
                TextAlign::Left
            } else {
                TextAlign::Right
            }
        }
        _ => {
            if is_rtl {
                TextAlign::Right
            } else {
                TextAlign::Left
            }
        }
    }
}

/// Resolves active `tab` index inside `tabs` using Plan M5 deterministic fallback:
/// 1. Tab whose `:value == bound_value`
/// 2. Else first enabled tab (`:disabled != true`)
/// 3. Else index `0` (or `None` if `tabs` is empty).
pub(crate) fn resolve_active_tab_index(
    tabs: &[&RenderNode],
    bound_value: &str,
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> Option<usize> {
    if tabs.is_empty() {
        return None;
    }
    if let Some(pos) = tabs.iter().position(|tab| {
        let tp = node_props(tab, client, apply_live_overrides);
        string_val(tp.get("value")).as_deref() == Some(bound_value)
    }) {
        return Some(pos);
    }
    if let Some(pos) = tabs.iter().position(|tab| {
        let tp = node_props(tab, client, apply_live_overrides);
        bool_val(tp.get("disabled")) != Some(true)
    }) {
        return Some(pos);
    }
    Some(0)
}

/// Extracts positive `:flex` weight (clamped `>= 0.001` matching Compose/SwiftUI).
pub(crate) fn flex_val(props: &HashMap<String, ResolvedPropValue>) -> Option<f32> {
    number_val(props.get("flex"))
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v.max(0.001))
}

/// Applies `:flex` proportional main-axis sizing (`flex_grow = weight`, `flex_basis = 0px`,
/// `min_w_0` / `min_h_0`, omitting `flex_shrink_0`).
pub(crate) fn apply_flex_prop(
    mut d: gpui::Stateful<gpui::Div>,
    weight: f32,
    parent_is_hstack: bool,
) -> gpui::Stateful<gpui::Div> {
    let s = d.style();
    s.flex_grow = Some(weight);
    s.flex_shrink = Some(1.0);
    s.flex_basis = Some(px(0.0).into());
    if parent_is_hstack {
        d.min_w_0()
    } else {
        d.min_h_0()
    }
}

/// Reference Pass 1 / Pass 2 flex distribution algorithm matching `RefinelFlexStackLayout`
/// and Compose `Row`/`Column` weighted sizing (`items`: `(fixed_size, Option<flex_weight>)`).
#[cfg(test)]
pub(crate) fn compute_flex_distribution(
    available_main: f32,
    spacing: f32,
    items: &[(f32, Option<f32>)],
) -> Vec<f32> {
    if items.is_empty() {
        return Vec::new();
    }
    let total_spacing = spacing * items.len().saturating_sub(1) as f32;
    let mut used_main = 0.0_f32;
    let mut total_weight = 0.0_f32;
    for &(fixed, weight) in items {
        if let Some(w) = weight.filter(|w| w.is_finite() && *w > 0.0) {
            total_weight += w.max(0.001);
        } else {
            used_main += fixed.max(0.0);
        }
    }
    let remaining = (available_main - total_spacing - used_main).max(0.0);
    items
        .iter()
        .map(|&(fixed, weight)| {
            if let Some(w) = weight.filter(|w| w.is_finite() && *w > 0.0) {
                if total_weight > 0.0 {
                    remaining * (w.max(0.001) / total_weight)
                } else {
                    0.0
                }
            } else {
                fixed.max(0.0)
            }
        })
        .collect()
}

pub(crate) fn z_index_val(props: &HashMap<String, ResolvedPropValue>) -> f32 {
    number_val(props.get("z-index"))
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

/// Stable-sorts sibling nodes by `:z-index` ascending (higher paints later / on top),
/// preserving original source order for equal z-index values.
pub(crate) fn sort_children_by_z_index<'a>(
    mut children: Vec<&'a RenderNode>,
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> Vec<&'a RenderNode> {
    let mut keyed: Vec<(f32, usize, &'a RenderNode)> = children
        .drain(..)
        .enumerate()
        .map(|(idx, child)| {
            let props = node_props(child, client, apply_live_overrides);
            (z_index_val(&props), idx, child)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, _, child)| child).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OpenAlertSpec {
    pub id: String,
    pub state_name: Option<String>,
    pub title: String,
    pub message: Option<String>,
    pub confirm_label: String,
    pub cancel_label: Option<String>,
    pub on_confirm: Option<(String, Vec<RuntimeValue>)>,
    pub on_dismiss: Option<(String, Vec<RuntimeValue>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AlertDismissCommand {
    pub state_name: Option<String>,
    pub on_dismiss: Option<(String, Vec<RuntimeValue>)>,
}

fn is_alert_open(
    props: &HashMap<String, ResolvedPropValue>,
    client: &StudioClientState,
) -> (bool, Option<String>) {
    if let Some((state_name, fallback)) = state_bind_val(props.get("bind")) {
        let open = if let Some(RuntimeValue::Bool(b)) = client
            .snapshot
            .as_ref()
            .and_then(|s| s.state.get(&state_name))
        {
            *b
        } else {
            fallback == "true"
        };
        return (open, Some(state_name));
    }
    (bool_val(props.get("bind")).unwrap_or(false), None)
}

/// Walks the entire render tree (including inside `if`/`for`/containers) and collects all
/// currently open `alert` nodes (`:bind` bool == true) for the dedicated modal overlay pass.
pub(crate) fn collect_open_alerts(
    node: &RenderNode,
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> Vec<OpenAlertSpec> {
    let mut out = Vec::new();
    collect_open_alerts_inner(node, client, apply_live_overrides, &mut out);
    out
}

fn collect_open_alerts_inner(
    node: &RenderNode,
    client: &StudioClientState,
    apply_live_overrides: bool,
    out: &mut Vec<OpenAlertSpec>,
) {
    if node.kind == "if" {
        if let Some(active) = node.children.first() {
            collect_open_alerts_inner(active, client, apply_live_overrides, out);
        }
        return;
    }
    if node.kind == "alert" {
        let props = node_props(node, client, apply_live_overrides);
        let (open, state_name) = is_alert_open(&props, client);
        if open {
            let title = string_val(props.get("title")).unwrap_or_default();
            let message = string_val(props.get("message")).filter(|m| !m.is_empty());
            let confirm_label = string_val(props.get("confirm-label"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "OK".to_string());
            let cancel_label = string_val(props.get("cancel-label")).filter(|s| !s.is_empty());
            let on_confirm =
                action_val(props.get("on-confirm")).map(|(n, a)| (n.to_string(), a.to_vec()));
            let on_dismiss =
                action_val(props.get("on-dismiss")).map(|(n, a)| (n.to_string(), a.to_vec()));
            out.push(OpenAlertSpec {
                id: node.id.clone(),
                state_name,
                title,
                message,
                confirm_label,
                cancel_label,
                on_confirm,
                on_dismiss,
            });
        }
        return;
    }
    let props = node_props(node, client, apply_live_overrides);
    if bool_val(props.get("visible")) == Some(false) {
        return;
    }
    for child in &node.children {
        collect_open_alerts_inner(child, client, apply_live_overrides, out);
    }
}

/// Returns the Escape-key dismissal command for the topmost open `alert` that defines
/// `:cancel-label`. Alerts without `:cancel-label` cannot be dismissed via Escape.
#[cfg(test)]
pub(crate) fn open_alert_escape_dismiss_action(
    root: &RenderNode,
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> Option<AlertDismissCommand> {
    let alerts = collect_open_alerts(root, client, apply_live_overrides);
    let top = alerts.last()?;
    top.cancel_label.as_ref()?;
    Some(AlertDismissCommand {
        state_name: top.state_name.clone(),
        on_dismiss: top.on_dismiss.clone(),
    })
}

/// Collects all currently open `sheet` nodes (`:bind` bool == true) with inherited RTL flag.
pub(crate) fn collect_open_sheets<'a>(
    node: &'a RenderNode,
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> Vec<(&'a RenderNode, bool)> {
    let mut out = Vec::new();
    collect_open_overlay_nodes_inner(node, "sheet", false, client, apply_live_overrides, &mut out);
    out
}

/// Collects all currently open `dialog` nodes (`:bind` bool == true) with inherited RTL flag.
pub(crate) fn collect_open_dialogs<'a>(
    node: &'a RenderNode,
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> Vec<(&'a RenderNode, bool)> {
    let mut out = Vec::new();
    collect_open_overlay_nodes_inner(
        node,
        "dialog",
        false,
        client,
        apply_live_overrides,
        &mut out,
    );
    out
}

fn collect_open_overlay_nodes_inner<'a>(
    node: &'a RenderNode,
    target_kind: &str,
    inherited_rtl: bool,
    client: &StudioClientState,
    apply_live_overrides: bool,
    out: &mut Vec<(&'a RenderNode, bool)>,
) {
    if node.kind == "if" {
        if let Some(active) = node.children.first() {
            collect_open_overlay_nodes_inner(
                active,
                target_kind,
                inherited_rtl,
                client,
                apply_live_overrides,
                out,
            );
        }
        return;
    }
    let props = node_props(node, client, apply_live_overrides);
    let next_rtl = resolve_layout_direction(&props, inherited_rtl);
    if node.kind == target_kind {
        let (open, _) = is_alert_open(&props, client);
        if open {
            out.push((node, next_rtl));
        }
        return;
    }
    if matches!(node.kind.as_str(), "alert" | "sheet" | "dialog") {
        return;
    }
    if bool_val(props.get("visible")) == Some(false) {
        return;
    }
    for child in &node.children {
        collect_open_overlay_nodes_inner(
            child,
            target_kind,
            next_rtl,
            client,
            apply_live_overrides,
            out,
        );
    }
}

/// Returns all currently open overlays ordered strictly by paint z-order (`sheet < dialog < alert`).
#[cfg(test)]
pub(crate) fn collect_open_overlays_z_order(
    root: &RenderNode,
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for (sheet, _) in collect_open_sheets(root, client, apply_live_overrides) {
        out.push(("sheet", sheet.id.clone()));
    }
    for (dialog, _) in collect_open_dialogs(root, client, apply_live_overrides) {
        out.push(("dialog", dialog.id.clone()));
    }
    for alert in collect_open_alerts(root, client, apply_live_overrides) {
        out.push(("alert", alert.id));
    }
    out
}

/// Unified Escape-key dismissal across all open overlays in strict reverse z-order:
/// `alert` (topmost, only if `:cancel-label` set), then `dialog` (only if `:dismissible` != false),
/// then `sheet` (always dismissible). A non-dismissible higher overlay blocks Escape from reaching
/// lower overlays.
pub(crate) fn open_overlay_escape_dismiss_action(
    root: &RenderNode,
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> Option<AlertDismissCommand> {
    let alerts = collect_open_alerts(root, client, apply_live_overrides);
    if let Some(top_alert) = alerts.last() {
        top_alert.cancel_label.as_ref()?;
        return Some(AlertDismissCommand {
            state_name: top_alert.state_name.clone(),
            on_dismiss: top_alert.on_dismiss.clone(),
        });
    }
    let dialogs = collect_open_dialogs(root, client, apply_live_overrides);
    if let Some((top_dialog, _)) = dialogs.last() {
        let props = node_props(top_dialog, client, apply_live_overrides);
        let dismissible = bool_val(props.get("dismissible")).unwrap_or(true);
        if !dismissible {
            return None;
        }
        let (_, state_name) = is_alert_open(&props, client);
        let on_dismiss =
            action_val(props.get("on-dismiss")).map(|(n, a)| (n.to_string(), a.to_vec()));
        return Some(AlertDismissCommand {
            state_name,
            on_dismiss,
        });
    }
    let sheets = collect_open_sheets(root, client, apply_live_overrides);
    if let Some((top_sheet, _)) = sheets.last() {
        let props = node_props(top_sheet, client, apply_live_overrides);
        let (_, state_name) = is_alert_open(&props, client);
        let on_dismiss =
            action_val(props.get("on-dismiss")).map(|(n, a)| (n.to_string(), a.to_vec()));
        return Some(AlertDismissCommand {
            state_name,
            on_dismiss,
        });
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn render_open_sheet_overlay(
    node: &RenderNode,
    is_rtl: bool,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    text_inputs: &HashMap<String, Entity<StudioTextInput>>,
    bounds_reg: &Rc<RefCell<NodeBoundsRegistry>>,
    opts: &CanvasRenderOptions<'_>,
    callbacks: &CanvasCallbacks,
    is_edit_mode: bool,
) -> AnyElement {
    let props = opts.node_props(node, client);
    let props = match opts.state_transitions {
        Some(cache) => cache.apply_overlay(node, props, opts.animation_now_ms),
        None => props,
    };
    let (_, state_name) = is_alert_open(&props, client);
    let on_dismiss = action_val(props.get("on-dismiss")).map(|(n, a)| (n.to_string(), a.to_vec()));
    let eff_is_rtl = resolve_layout_direction(&props, is_rtl);
    let pad = resolved_padding_edges(&props, 20.0, 20.0);
    let gap = number_val(props.get("gap")).unwrap_or(0.0);
    let base_radius = number_val(props.get("radius")).unwrap_or(16.0).max(0.0);
    let corner_radii = (
        number_val(props.get("radius-top-left"))
            .or_else(|| number_val(props.get("radius-top")))
            .unwrap_or(base_radius)
            .max(0.0),
        number_val(props.get("radius-top-right"))
            .or_else(|| number_val(props.get("radius-top")))
            .unwrap_or(base_radius)
            .max(0.0),
        number_val(props.get("radius-bottom-right"))
            .or_else(|| number_val(props.get("radius-bottom")))
            .unwrap_or(0.0)
            .max(0.0),
        number_val(props.get("radius-bottom-left"))
            .or_else(|| number_val(props.get("radius-bottom")))
            .unwrap_or(0.0)
            .max(0.0),
    );
    let max_radius = corner_radii
        .0
        .max(corner_radii.1)
        .max(corner_radii.2)
        .max(corner_radii.3);
    let anchor =
        AlignAnchor::from_keyword_for_kind(ViewKind::Sheet, keyword_val(props.get("align")));
    let horiz = flip_axis_align_for_rtl(anchor.horizontal, eff_is_rtl);

    let visible_children = layout_visible_children_with_transitions(
        &node.children,
        client,
        opts.apply_live_overrides,
        opts,
        eff_is_rtl,
    );
    let direct_child_ids: Vec<String> = visible_children
        .iter()
        .filter(|(c, _)| !c.id.is_empty())
        .map(|(c, _)| c.id.clone())
        .collect();

    let reg_track = Rc::clone(bounds_reg);
    let node_id = node.id.clone();
    let tracks_hover = node.tracks_hover;
    let tracks_press = node.tracks_press;
    let tracks_focus = node.tracks_focus;
    let bounds_tracker = canvas(
        move |bounds, _, _| {
            if !node_id.is_empty() {
                let mut reg = reg_track.borrow_mut();
                reg.insert_node(
                    node_id.clone(),
                    NodeGeometry {
                        id: node_id.clone(),
                        kind: "sheet".to_string(),
                        parent_id: None,
                        child_ids: direct_child_ids.clone(),
                        bounds,
                        radius: max_radius,
                        is_root: false,
                        is_container: true,
                        is_hstack: false,
                        tracks_hover,
                        tracks_press,
                        tracks_focus,
                    },
                );
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0();

    let has_custom_bg = matches!(
        props.get("bg"),
        Some(
            ResolvedPropValue::LinearGradient { .. }
                | ResolvedPropValue::RadialGradient { .. }
                | ResolvedPropValue::Color { .. }
                | ResolvedPropValue::String { .. }
        )
    );
    let custom_shadows = resolve_element_shadows(&props, theme);
    let mut card = div()
        .id(SharedString::from(format!(
            "sheet_card:{}:{}",
            opts.scope_id, node.id
        )))
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(gap));
    if let Some(pct) = percent_val(props.get("max-height")) {
        card = card.max_h(relative(pct / 100.0));
    } else if let Some(mh) = number_val(props.get("max-height")) {
        card = card.max_h(px(mh));
    } else {
        card = card.max_h(relative(0.85));
    }
    let is_clip = bool_val(props.get("clip")).unwrap_or(false);
    if is_clip {
        card = card.overflow_hidden();
    } else {
        card = card.overflow_y_scroll();
    }
    if custom_shadows.is_empty() {
        card = card.shadow(theme.popover_shadows());
    } else {
        card = card.shadow(custom_shadows);
    }
    if let Some(op) = opacity_val(props.get("opacity"))
        && op < 0.999
    {
        card = card.opacity(op);
    }
    card = apply_padding_edges(card, pad);
    card = apply_corner_radii(card, corner_radii);
    card = match horiz {
        AxisAlign::Start => card.items_start(),
        AxisAlign::End => card.items_end(),
        AxisAlign::Center => card.items_center(),
    };
    if has_custom_bg {
        card = apply_background_fill_with_rotation(card, &props, 0.0, theme);
    } else {
        card = card.bg(overlay_default_bg(theme));
    }
    card = apply_backdrop_and_border_with_rotation(card, &props, corner_radii, 0.0, theme);

    // Edit Mode: selecting open sheet card & right-click menu (M12).
    if opts.allow_editing && !node.id.is_empty() {
        let on_rc = Rc::clone(&callbacks.on_right_click_node);
        let nid = node.id.clone();
        card = card.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
            cx.stop_propagation();
            on_rc(nid.clone(), ev.position, window, cx);
        });
    }
    if is_edit_mode && !node.id.is_empty() {
        let on_sel = Rc::clone(&callbacks.on_select_node);
        let nid = node.id.clone();
        card = card
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_sel(nid.clone(), window, cx);
            });
    } else {
        card = card.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }

    card = card.child(bounds_tracker);
    if is_clip {
        let mut body = div()
            .id(SharedString::from(format!(
                "sheet_body:{}:{}",
                opts.scope_id, node.id
            )))
            .w_full()
            .flex_shrink()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(gap));
        body = match horiz {
            AxisAlign::Start => body.items_start(),
            AxisAlign::End => body.items_end(),
            AxisAlign::Center => body.items_center(),
        };
        for (child, frame) in &visible_children {
            body = body.child(render_node(
                child,
                Some(&node.id),
                false,
                false,
                eff_is_rtl,
                *frame,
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
        card = card.child(body);
    } else {
        for (child, frame) in &visible_children {
            card = card.child(render_node(
                child,
                Some(&node.id),
                false,
                false,
                eff_is_rtl,
                *frame,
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
    }

    let backdrop_bg = hsla(0.0, 0.0, 0.0, if theme.is_dark { 0.50 } else { 0.36 });
    let mut backdrop = div()
        .id(SharedString::from(format!(
            "sheet_backdrop:{}:{}",
            opts.scope_id, node.id
        )))
        .absolute()
        .inset_0()
        .bg(backdrop_bg)
        .flex()
        .flex_col()
        .justify_end();
    if !is_edit_mode {
        let on_set_state = Rc::clone(&callbacks.on_set_state);
        let on_act = Rc::clone(&callbacks.on_invoke_action);
        backdrop = backdrop.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            if let Some(name) = &state_name {
                on_set_state(name.clone(), RuntimeValue::Bool(false), window, cx);
            }
            if let Some((action, args)) = &on_dismiss {
                on_act(action.clone(), args.clone(), window, cx);
            }
        });
    } else {
        backdrop = backdrop.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }
    backdrop.child(card).into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_open_dialog_overlay(
    node: &RenderNode,
    is_rtl: bool,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    text_inputs: &HashMap<String, Entity<StudioTextInput>>,
    bounds_reg: &Rc<RefCell<NodeBoundsRegistry>>,
    opts: &CanvasRenderOptions<'_>,
    callbacks: &CanvasCallbacks,
    is_edit_mode: bool,
) -> AnyElement {
    let props = opts.node_props(node, client);
    let props = match opts.state_transitions {
        Some(cache) => cache.apply_overlay(node, props, opts.animation_now_ms),
        None => props,
    };
    let (_, state_name) = is_alert_open(&props, client);
    let dismissible = bool_val(props.get("dismissible")).unwrap_or(true);
    let on_dismiss = action_val(props.get("on-dismiss")).map(|(n, a)| (n.to_string(), a.to_vec()));
    let eff_is_rtl = resolve_layout_direction(&props, is_rtl);
    let pad = resolved_padding_edges(&props, 20.0, 20.0);
    let gap = number_val(props.get("gap")).unwrap_or(0.0);
    let max_w = number_val(props.get("max-width"))
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(420.0);
    let explicit_w = number_val(props.get("width")).filter(|v| v.is_finite() && *v > 0.0);
    let has_any_radius_prop = props.contains_key("radius")
        || props.contains_key("radius-top")
        || props.contains_key("radius-bottom")
        || props.contains_key("radius-top-left")
        || props.contains_key("radius-top-right")
        || props.contains_key("radius-bottom-right")
        || props.contains_key("radius-bottom-left");
    let corner_radii = if has_any_radius_prop {
        resolved_corner_radii(&props, 0.0)
    } else {
        (16.0, 16.0, 16.0, 16.0)
    };
    let max_radius = corner_radii
        .0
        .max(corner_radii.1)
        .max(corner_radii.2)
        .max(corner_radii.3);
    let anchor =
        AlignAnchor::from_keyword_for_kind(ViewKind::Dialog, keyword_val(props.get("align")));
    let horiz = flip_axis_align_for_rtl(anchor.horizontal, eff_is_rtl);

    let visible_children = layout_visible_children_with_transitions(
        &node.children,
        client,
        opts.apply_live_overrides,
        opts,
        eff_is_rtl,
    );
    let direct_child_ids: Vec<String> = visible_children
        .iter()
        .filter(|(c, _)| !c.id.is_empty())
        .map(|(c, _)| c.id.clone())
        .collect();

    let reg_track = Rc::clone(bounds_reg);
    let node_id = node.id.clone();
    let tracks_hover = node.tracks_hover;
    let tracks_press = node.tracks_press;
    let tracks_focus = node.tracks_focus;
    let bounds_tracker = canvas(
        move |bounds, _, _| {
            if !node_id.is_empty() {
                let mut reg = reg_track.borrow_mut();
                reg.insert_node(
                    node_id.clone(),
                    NodeGeometry {
                        id: node_id.clone(),
                        kind: "dialog".to_string(),
                        parent_id: None,
                        child_ids: direct_child_ids.clone(),
                        bounds,
                        radius: max_radius,
                        is_root: false,
                        is_container: true,
                        is_hstack: false,
                        tracks_hover,
                        tracks_press,
                        tracks_focus,
                    },
                );
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0();

    let has_custom_bg = matches!(
        props.get("bg"),
        Some(
            ResolvedPropValue::LinearGradient { .. }
                | ResolvedPropValue::RadialGradient { .. }
                | ResolvedPropValue::Color { .. }
                | ResolvedPropValue::String { .. }
        )
    );
    let custom_shadows = resolve_element_shadows(&props, theme);
    let mut card = div()
        .id(SharedString::from(format!(
            "dialog_card:{}:{}",
            opts.scope_id, node.id
        )))
        .relative()
        .flex()
        .flex_col()
        .gap(px(gap));
    if let Some(pct) = percent_val(props.get("max-height")) {
        card = card.max_h(relative(pct / 100.0));
    } else if let Some(mh) = number_val(props.get("max-height")) {
        card = card.max_h(px(mh));
    } else {
        card = card.max_h(relative(0.86));
    }
    let is_clip = bool_val(props.get("clip")).unwrap_or(false);
    if is_clip {
        card = card.overflow_hidden();
    } else {
        card = card.overflow_y_scroll();
    }
    if let Some(op) = opacity_val(props.get("opacity"))
        && op < 0.999
    {
        card = card.opacity(op);
    }
    // Exact B5 width & outer margin contract (backdrop applies `px(24.0)` outer horizontal margin).
    if let Some(w) = explicit_w {
        card = card.w(px(w.min(max_w))).max_w_full();
    } else {
        card = card.w_full().max_w(px(max_w));
    }
    card = apply_padding_edges(card, pad);
    card = apply_corner_radii(card, corner_radii);
    card = match horiz {
        AxisAlign::Start => card.items_start(),
        AxisAlign::End => card.items_end(),
        AxisAlign::Center => card.items_center(),
    };
    if has_custom_bg {
        card = apply_background_fill_with_rotation(card, &props, 0.0, theme);
    } else {
        card = card.bg(overlay_default_bg(theme));
    }
    if custom_shadows.is_empty() {
        card = card.shadow(theme.popover_shadows());
    } else {
        card = card.shadow(custom_shadows);
    }
    card = apply_backdrop_and_border_with_rotation(card, &props, corner_radii, 0.0, theme);

    // Edit Mode: selecting open dialog card & right-click menu (M12).
    if opts.allow_editing && !node.id.is_empty() {
        let on_rc = Rc::clone(&callbacks.on_right_click_node);
        let nid = node.id.clone();
        card = card.on_mouse_down(MouseButton::Right, move |ev, window, cx| {
            cx.stop_propagation();
            on_rc(nid.clone(), ev.position, window, cx);
        });
    }
    if is_edit_mode && !node.id.is_empty() {
        let on_sel = Rc::clone(&callbacks.on_select_node);
        let nid = node.id.clone();
        card = card
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_sel(nid.clone(), window, cx);
            });
    } else {
        card = card.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }

    card = card.child(bounds_tracker);
    if is_clip {
        let mut body = div()
            .id(SharedString::from(format!(
                "dialog_body:{}:{}",
                opts.scope_id, node.id
            )))
            .w_full()
            .flex_shrink()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(gap));
        body = match horiz {
            AxisAlign::Start => body.items_start(),
            AxisAlign::End => body.items_end(),
            AxisAlign::Center => body.items_center(),
        };
        for (child, frame) in &visible_children {
            body = body.child(render_node(
                child,
                Some(&node.id),
                false,
                false,
                eff_is_rtl,
                *frame,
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
        card = card.child(body);
    } else {
        for (child, frame) in &visible_children {
            card = card.child(render_node(
                child,
                Some(&node.id),
                false,
                false,
                eff_is_rtl,
                *frame,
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
    }

    let backdrop_bg = hsla(0.0, 0.0, 0.0, if theme.is_dark { 0.54 } else { 0.40 });
    let mut backdrop = div()
        .id(SharedString::from(format!(
            "dialog_backdrop:{}:{}",
            opts.scope_id, node.id
        )))
        .absolute()
        .inset_0()
        .px(px(24.0))
        .bg(backdrop_bg)
        .flex()
        .items_center()
        .justify_center();
    if !is_edit_mode {
        let on_set_state = Rc::clone(&callbacks.on_set_state);
        let on_act = Rc::clone(&callbacks.on_invoke_action);
        backdrop = backdrop.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            if dismissible {
                if let Some(name) = &state_name {
                    on_set_state(name.clone(), RuntimeValue::Bool(false), window, cx);
                }
                if let Some((action, args)) = &on_dismiss {
                    on_act(action.clone(), args.clone(), window, cx);
                }
            }
        });
    } else {
        backdrop = backdrop.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }
    backdrop.child(card).into_any_element()
}

fn render_open_alerts_overlay(
    alerts: &[OpenAlertSpec],
    theme: &ResolvedTheme,
    callbacks: &CanvasCallbacks,
    is_edit_mode: bool,
) -> AnyElement {
    let Some(alert) = alerts.last() else {
        return div().into_any_element();
    };
    let backdrop_bg = hsla(0.0, 0.0, 0.0, if theme.is_dark { 0.56 } else { 0.42 });
    let mut card_bg = theme.popover_surface;
    card_bg.a = 1.0;

    let mut actions_row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .pt(px(6.0));

    if let Some(cancel_label) = &alert.cancel_label {
        let mut cancel_btn = div()
            .id(SharedString::from(format!("alert_cancel:{}", alert.id)))
            .px(px(14.0))
            .py(px(8.0))
            .rounded(px(8.0))
            .bg(theme.control_fill)
            .hover(|s| s.bg(theme.control_hover))
            .font_family(ui_font_family())
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(13.5))
            .text_color(theme.text_primary)
            .when(!is_edit_mode, |el| el.cursor_pointer())
            .child(cancel_label.clone());
        if !is_edit_mode {
            let state_name = alert.state_name.clone();
            let on_dismiss = alert.on_dismiss.clone();
            let on_set_state = Rc::clone(&callbacks.on_set_state);
            let on_act = Rc::clone(&callbacks.on_invoke_action);
            cancel_btn = cancel_btn.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                if let Some(name) = &state_name {
                    on_set_state(name.clone(), RuntimeValue::Bool(false), window, cx);
                }
                if let Some((action, args)) = &on_dismiss {
                    on_act(action.clone(), args.clone(), window, cx);
                }
            });
        }
        actions_row = actions_row.child(cancel_btn);
    }

    let mut confirm_btn = div()
        .id(SharedString::from(format!("alert_confirm:{}", alert.id)))
        .px(px(14.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .bg(theme.accent)
        .hover(|s| s.bg(theme.accent_hover))
        .font_family(ui_font_family())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(13.5))
        .text_color(theme.on_accent)
        .when(!is_edit_mode, |el| el.cursor_pointer())
        .child(alert.confirm_label.clone());
    if !is_edit_mode {
        let state_name = alert.state_name.clone();
        let on_confirm = alert.on_confirm.clone();
        let on_set_state = Rc::clone(&callbacks.on_set_state);
        let on_act = Rc::clone(&callbacks.on_invoke_action);
        confirm_btn = confirm_btn.on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            if let Some(name) = &state_name {
                on_set_state(name.clone(), RuntimeValue::Bool(false), window, cx);
            }
            if let Some((action, args)) = &on_confirm {
                on_act(action.clone(), args.clone(), window, cx);
            }
        });
    }
    actions_row = actions_row.child(confirm_btn);

    let mut card = div()
        .id(SharedString::from(format!("alert_dialog:{}", alert.id)))
        .w(px(300.0))
        .max_w(relative(0.86))
        .p(px(20.0))
        .rounded(px(14.0))
        .bg(card_bg)
        .shadow(theme.popover_shadows())
        .flex()
        .flex_col()
        .gap(px(10.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .font_family(ui_font_family())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(16.0))
                .text_color(theme.text_primary)
                .child(alert.title.clone()),
        );
    if let Some(message) = &alert.message {
        card = card.child(
            div()
                .font_family(ui_font_family())
                .font_weight(FontWeight::NORMAL)
                .text_size(px(13.5))
                .text_color(theme.text_secondary)
                .child(message.clone()),
        );
    }
    card = card.child(actions_row);

    div()
        .id(SharedString::from(format!("alert_backdrop:{}", alert.id)))
        .absolute()
        .inset_0()
        .bg(backdrop_bg)
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(card)
        .into_any_element()
}

/// Only `vstack`, `hstack`, `zstack`, `box`, `grid`, `text`, `image`, and `icon` support
/// `:on-long-press` and `:on-double-tap` (explicitly NOT `button`).
pub(crate) fn supports_run_mode_gestures(kind: &str) -> bool {
    matches!(
        kind,
        "vstack" | "hstack" | "zstack" | "box" | "grid" | "text" | "image" | "icon"
    )
}

/// Guard for Run Mode double-tap dispatch: never fires in Edit Mode or on unsupported kinds.
pub(crate) fn should_dispatch_double_tap(
    kind: &str,
    is_edit_mode: bool,
    click_count: usize,
    has_on_double_tap: bool,
) -> bool {
    !is_edit_mode && supports_run_mode_gestures(kind) && has_on_double_tap && click_count >= 2
}

/// Guard for Run Mode 500 ms left-button press-and-hold start: never fires in Edit Mode or on unsupported kinds.
pub(crate) fn should_start_long_press(
    kind: &str,
    is_edit_mode: bool,
    click_count: usize,
    has_on_long_press: bool,
) -> bool {
    !is_edit_mode && supports_run_mode_gestures(kind) && has_on_long_press && click_count == 1
}

/// Guard for interactive button taps in Run Mode: disabled buttons suppress click dispatch.
pub(crate) fn is_button_interactive(is_edit_mode: bool, disabled: bool) -> bool {
    !is_edit_mode && !disabled
}

static ENV_UI_TEST_ACTIVE: LazyLock<bool> = LazyLock::new(|| {
    std::env::var_os(crate::storage::UI_TEST_SCRIPT_ENV).is_some_and(|v| !v.is_empty())
});

/// Guard for `link` URL opening: Run Mode ONLY, never in UI-test mode, and allowed schemes only.
pub(crate) fn should_open_link_url(url: &str, is_edit_mode: bool, is_ui_test_active: bool) -> bool {
    if is_edit_mode || is_ui_test_active || *ENV_UI_TEST_ACTIVE {
        return false;
    }
    refinel_core::is_allowed_external_url(url)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_run_mode_gestures(
    mut el: gpui::Stateful<gpui::Div>,
    node: &RenderNode,
    props: &HashMap<String, ResolvedPropValue>,
    client: &StudioClientState,
    opts: &CanvasRenderOptions<'_>,
    callbacks: &CanvasCallbacks,
    is_edit_mode: bool,
) -> gpui::Stateful<gpui::Div> {
    if is_edit_mode {
        return el;
    }
    let is_tappable = matches!(
        node.kind.as_str(),
        "vstack" | "hstack" | "zstack" | "box" | "grid" | "text" | "image" | "icon"
    );
    let can_gesture = supports_run_mode_gestures(&node.kind);

    let on_tap = if is_tappable {
        action_val(props.get("on-tap")).map(|(name, args)| (name.to_string(), args.to_vec()))
    } else {
        None
    };
    let on_double_tap = if can_gesture {
        action_val(props.get("on-double-tap")).map(|(name, args)| (name.to_string(), args.to_vec()))
    } else {
        None
    };
    let on_long_press = if can_gesture {
        action_val(props.get("on-long-press")).map(|(name, args)| (name.to_string(), args.to_vec()))
    } else {
        None
    };
    let source_id = node.source_id.clone().unwrap_or_else(|| node.id.clone());
    let has_tap_trigger = is_tappable && opts.has_animation_trigger(client, "tap", &source_id);

    if on_tap.is_none() && on_double_tap.is_none() && on_long_press.is_none() && !has_tap_trigger {
        return el;
    }

    let kind = node.kind.clone();
    let node_id = node.id.clone();
    let on_act = Rc::clone(&callbacks.on_invoke_action);
    let on_event = Rc::clone(&callbacks.on_invoke_event);
    let on_lp = Rc::clone(&callbacks.on_start_long_press);
    el = el.cursor_pointer().on_mouse_down(
        MouseButton::Left,
        move |ev: &MouseDownEvent, window, cx| {
            if should_dispatch_double_tap(&kind, false, ev.click_count, on_double_tap.is_some()) {
                cx.stop_propagation();
                if let Some((action, args)) = &on_double_tap {
                    on_act(action.clone(), args.clone(), window, cx);
                }
                return;
            }
            if should_start_long_press(&kind, false, ev.click_count, on_long_press.is_some()) {
                cx.stop_propagation();
                if let Some((action, args)) = &on_long_press {
                    on_lp(
                        LongPressStart {
                            node_id: node_id.clone(),
                            action: action.clone(),
                            args: args.clone(),
                            start_pos: ev.position,
                            tap_fallback: on_tap.clone(),
                            tap_event_source: has_tap_trigger.then(|| source_id.clone()),
                        },
                        window,
                        cx,
                    );
                }
                return;
            }
            if on_tap.is_some() || has_tap_trigger {
                cx.stop_propagation();
                if let Some((action, action_args)) = &on_tap {
                    on_act(action.clone(), action_args.clone(), window, cx);
                }
                if has_tap_trigger {
                    on_event("tap".to_string(), source_id.clone(), window, cx);
                }
            }
        },
    );
    el
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn make_child_bounds_tracker(
    node: &RenderNode,
    parent_id: Option<&str>,
    radius: f32,
    is_container: bool,
    is_hstack: bool,
    bounds_reg: &Rc<RefCell<NodeBoundsRegistry>>,
) -> AnyElement {
    let reg_track = Rc::clone(bounds_reg);
    let node_id = node.id.clone();
    let node_kind = node.kind.clone();
    let parent_owned = parent_id.map(ToOwned::to_owned);
    let child_ids: Vec<String> = node
        .children
        .iter()
        .filter(|c| !c.id.is_empty())
        .map(|c| c.id.clone())
        .collect();
    let tracks_hover = node.tracks_hover;
    let tracks_press = node.tracks_press;
    let tracks_focus = node.tracks_focus;
    canvas(
        move |bounds, _, _| {
            if !node_id.is_empty() {
                let mut reg = reg_track.borrow_mut();
                reg.insert_node(
                    node_id.clone(),
                    NodeGeometry {
                        id: node_id.clone(),
                        kind: node_kind.clone(),
                        parent_id: parent_owned.clone(),
                        child_ids: child_ids.clone(),
                        bounds,
                        radius,
                        is_root: false,
                        is_container,
                        is_hstack,
                        tracks_hover,
                        tracks_press,
                        tracks_focus,
                    },
                );
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

pub(crate) fn wrap_child_interactive(
    mut el: gpui::Stateful<gpui::Div>,
    node: &RenderNode,
    opts: &CanvasRenderOptions<'_>,
    callbacks: &CanvasCallbacks,
    is_edit_mode: bool,
) -> gpui::Stateful<gpui::Div> {
    if opts.allow_editing && !node.id.is_empty() {
        let on_rc = Rc::clone(&callbacks.on_right_click_node);
        let nid = node.id.clone();
        el = el.on_mouse_down(
            MouseButton::Right,
            move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_rc(nid.clone(), ev.position, window, cx);
            },
        );
    }
    if is_edit_mode && !node.id.is_empty() {
        let on_sel = Rc::clone(&callbacks.on_select_node);
        let nid = node.id.clone();
        el = el.cursor_pointer().on_mouse_down(
            MouseButton::Left,
            move |_ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_sel(nid.clone(), window, cx);
            },
        );
    }
    el
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_node(
    node: &RenderNode,
    parent_id: Option<&str>,
    is_root: bool,
    parent_is_hstack: bool,
    inherited_rtl: bool,
    transition_frame: Option<IfTransitionFrame>,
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
        if let Some(cache) = opts.if_transitions {
            let props = opts.node_props(node, client);
            let trans = IfTransitionKind::from_keyword(keyword_val(props.get("transition")));
            if trans != IfTransitionKind::None {
                match cache.resolve_if_transition_view(node, opts.animation_now_ms, inherited_rtl) {
                    IfTransitionView::Empty => {
                        return div().w(px(0.0)).h(px(0.0)).into_any_element();
                    }
                    IfTransitionView::Single(resolved, frame) => {
                        return render_node(
                            resolved,
                            parent_id,
                            is_root,
                            parent_is_hstack,
                            inherited_rtl,
                            frame.or(transition_frame),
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
                    IfTransitionView::Swap {
                        entering,
                        enter_frame,
                        exiting,
                        exit_frame,
                    } => {
                        let enter_el = render_node(
                            entering,
                            parent_id,
                            false,
                            parent_is_hstack,
                            inherited_rtl,
                            Some(enter_frame),
                            client,
                            theme,
                            fonts,
                            text_inputs,
                            bounds_reg,
                            opts,
                            callbacks,
                            is_edit_mode,
                        );
                        let exit_el = render_node(
                            exiting,
                            parent_id,
                            false,
                            parent_is_hstack,
                            inherited_rtl,
                            Some(exit_frame),
                            client,
                            theme,
                            fonts,
                            text_inputs,
                            bounds_reg,
                            opts,
                            callbacks,
                            is_edit_mode,
                        );
                        return div()
                            .relative()
                            .flex()
                            .flex_col()
                            .when(is_root, |el| el.w_full().min_h_full().flex_shrink_0())
                            .child(div().absolute().inset_0().child(exit_el))
                            .child(enter_el)
                            .into_any_element();
                    }
                }
            }
        }
        if let Some(active) = node.children.first() {
            return render_node(
                active,
                parent_id,
                is_root,
                parent_is_hstack,
                inherited_rtl,
                transition_frame,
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

    if matches!(
        node.kind.as_str(),
        "alert" | "sheet" | "dialog" | "tab" | "option" | "disclosure-header"
    ) {
        return div().into_any_element();
    }

    if node.kind == "for" {
        let visible_children = layout_visible_children_with_transitions(
            &node.children,
            client,
            opts.apply_live_overrides,
            opts,
            inherited_rtl,
        );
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
        for (child, child_frame) in visible_children {
            d = d.child(render_node(
                child,
                parent_id,
                false,
                false,
                inherited_rtl,
                child_frame,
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

    let props = opts.node_props(node, client);
    let props = match opts.state_transitions {
        Some(cache) => cache.apply_overlay(node, props, opts.animation_now_ms),
        None => props,
    };
    if bool_val(props.get("visible")) == Some(false) {
        return div().into_any_element();
    }
    let is_rtl = resolve_layout_direction(&props, inherited_rtl);
    let eff_scale = (effective_node_scale(node, &props, opts)
        * transition_frame.map(|f| f.scale).unwrap_or(1.0))
    .clamp(0.0, 10.0);
    let eff_rotate_deg = effective_node_rotate_deg(node, &props, opts);
    let corner_radii = resolved_corner_radii(
        &props,
        if is_root && opts.root_corner_radius > 0.0 {
            opts.root_corner_radius
        } else {
            0.0
        },
    );
    let radius = corner_radii
        .0
        .max(corner_radii.1)
        .max(corner_radii.2)
        .max(corner_radii.3);

    let visible_children_with_frames = layout_visible_children_with_transitions(
        &node.children,
        client,
        opts.apply_live_overrides,
        opts,
        is_rtl,
    );
    let visible_children: Vec<&RenderNode> = visible_children_with_frames
        .iter()
        .map(|(c, _)| *c)
        .collect();
    let direct_child_ids: Vec<String> = visible_children
        .iter()
        .filter(|c| !c.id.is_empty())
        .map(|c| c.id.clone())
        .collect();

    let Some(raw_view_kind) = node.view_kind() else {
        let elem_id = SharedString::from(format!("node:{}:{}", opts.scope_id, node.id));
        return div()
            .id(elem_id)
            .text_size(px(12.0))
            .text_color(theme.text_secondary)
            .child(node.kind.clone())
            .into_any_element();
    };
    let effective_view_kind = match (raw_view_kind, keyword_val(props.get("direction"))) {
        (ViewKind::VStack | ViewKind::HStack, Some(dir))
            if dir.eq_ignore_ascii_case("horizontal") =>
        {
            ViewKind::HStack
        }
        (ViewKind::VStack | ViewKind::HStack, Some(dir))
            if dir.eq_ignore_ascii_case("vertical") =>
        {
            ViewKind::VStack
        }
        (kind, _) => kind,
    };
    let effective_kind = effective_view_kind.as_str();

    let reg_track = Rc::clone(bounds_reg);
    let node_id = node.id.clone();
    let node_kind = effective_kind.to_string();
    let parent_owned = parent_id.map(ToOwned::to_owned);
    let is_container = matches!(
        effective_kind,
        "vstack" | "hstack" | "zstack" | "box" | "grid"
    );
    let is_hstack = effective_kind == "hstack";
    let tracks_hover = node.tracks_hover;
    let tracks_press = node.tracks_press;
    let tracks_focus = node.tracks_focus;

    let tracker_borders =
        if eff_rotate_deg.abs() > 0.01 || (scale_val(props.get("scale")) - 1.0).abs() > 0.005 {
            (0.0, 0.0, 0.0, 0.0)
        } else {
            gpui_border_layout_widths(&props, corner_radii)
        };
    let bounds_tracker = canvas(
        move |bounds, _, _| {
            let bounds = expand_bounds_by_border(bounds, tracker_borders);
            if !node_id.is_empty() {
                let mut reg = reg_track.borrow_mut();
                reg.insert_node(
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
                        tracks_hover,
                        tracks_press,
                        tracks_focus,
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
            el = el.on_mouse_down(
                MouseButton::Right,
                move |ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    on_rc(nid.clone(), ev.position, window, cx);
                },
            );
        }
        if is_edit_mode && !node.id.is_empty() {
            let on_sel = Rc::clone(&callbacks.on_select_node);
            let on_drag = Rc::clone(&callbacks.on_start_node_drag);
            let on_edit_text = Rc::clone(&callbacks.on_edit_text_node);
            let can_inline_edit =
                inline_editable_text_prop(node).is_some() || inline_editable_rich_text(node);
            let nid = node.id.clone();
            let nid_for_edit = node.id.clone();
            el = el.cursor_pointer().on_mouse_down(
                MouseButton::Left,
                move |ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    on_sel(nid.clone(), window, cx);
                    if ev.click_count >= 2 {
                        if can_inline_edit {
                            on_edit_text(nid_for_edit.clone(), window, cx);
                        }
                    } else if !is_root {
                        on_drag(nid.clone(), ev.position, window, cx);
                    }
                },
            );
        }
        el
    };

    let elem_id = SharedString::from(format!("node:{}:{}", opts.scope_id, node.id));
    let wrap_container_tap = |el: gpui::Stateful<gpui::Div>| -> gpui::Stateful<gpui::Div> {
        apply_run_mode_gestures(el, node, &props, client, opts, callbacks, is_edit_mode)
    };

    match effective_view_kind {
        ViewKind::VStack => {
            let pad = resolved_padding_edges(&props, 0.0, 0.0).scaled(eff_scale);
            let gap = number_val(props.get("gap")).unwrap_or(0.0);
            let anchor = AlignAnchor::from_keyword_for_kind(
                ViewKind::VStack,
                keyword_val(props.get("align")),
            );
            let justify = resolved_justify(&props);
            let scroll = resolved_scroll(&props);
            let wrap = resolved_container_wrap(&props);
            let clip = bool_val(props.get("clip")).unwrap_or(false);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .gap(px(gap))
                .when(wrap, |el| el.flex_wrap());
            d = apply_padding_edges(d, pad);
            d = apply_corner_radii(d, corner_radii);
            d = apply_container_scroll(d, scroll, clip);
            d = apply_main_axis_justify(d, justify, anchor.vertical);
            d = match flip_axis_align_for_rtl(anchor.horizontal, is_rtl) {
                AxisAlign::Start => d.items_start(),
                AxisAlign::End => d.items_end(),
                _ => d.items_center(),
            };

            d = apply_size_and_bg(
                d,
                effective_kind,
                &props,
                is_root,
                parent_is_hstack,
                eff_scale,
                eff_rotate_deg,
                theme,
            );
            let has_explicit_w = number_val(props.get("width")).is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"))
                || (parent_is_hstack && flex_val(&props).is_some());
            if !is_root
                && !has_explicit_w
                && opts.subtree_wants_fill_width(&visible_children, client)
            {
                d = if parent_is_hstack {
                    d.flex_1().min_w_0()
                } else {
                    d.w_full().min_w_0()
                };
                d = apply_size_constraints(d, &props, is_root);
            }
            d = wrap_interactive(d);
            d = wrap_container_tap(d);
            d = apply_backdrop_and_border_with_rotation(
                d,
                &props,
                corner_radii,
                eff_rotate_deg,
                theme,
            );
            d = d.child(bounds_tracker);

            for (child, child_frame) in &visible_children_with_frames {
                d = d.child(render_node(
                    child,
                    Some(&node.id),
                    false,
                    false,
                    is_rtl,
                    *child_frame,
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
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::HStack => {
            let pad = resolved_padding_edges(&props, 0.0, 0.0).scaled(eff_scale);
            let gap = number_val(props.get("gap")).unwrap_or(0.0);
            let anchor = AlignAnchor::from_keyword_for_kind(
                ViewKind::HStack,
                keyword_val(props.get("align")),
            );
            let justify = resolved_justify(&props);
            let scroll = resolved_scroll(&props);
            let wrap = resolved_container_wrap(&props);
            let clip = bool_val(props.get("clip")).unwrap_or(false);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .when(is_rtl, |el| el.flex_row_reverse())
                .when(!is_rtl, |el| el.flex_row())
                .gap(px(gap))
                .when(wrap, |el| el.flex_wrap());
            d = apply_padding_edges(d, pad);
            d = apply_corner_radii(d, corner_radii);
            d = apply_container_scroll(d, scroll, clip);
            d = apply_main_axis_justify(d, justify, anchor.horizontal);
            d = match anchor.vertical {
                AxisAlign::Start => d.items_start(),
                AxisAlign::End => d.items_end(),
                _ => d.items_center(),
            };

            d = apply_size_and_bg(
                d,
                &node.kind,
                &props,
                is_root,
                parent_is_hstack,
                eff_scale,
                eff_rotate_deg,
                theme,
            );
            let has_explicit_w = number_val(props.get("width")).is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"))
                || (parent_is_hstack && flex_val(&props).is_some());
            if !is_root
                && !has_explicit_w
                && opts.subtree_wants_fill_width(&visible_children, client)
            {
                d = if parent_is_hstack {
                    d.flex_1().min_w_0()
                } else {
                    d.w_full().min_w_0()
                };
                d = apply_size_constraints(d, &props, is_root);
            }
            d = wrap_interactive(d);
            d = wrap_container_tap(d);
            d = apply_backdrop_and_border_with_rotation(
                d,
                &props,
                corner_radii,
                eff_rotate_deg,
                theme,
            );
            d = d.child(bounds_tracker);

            for (child, child_frame) in &visible_children_with_frames {
                d = d.child(render_node(
                    child,
                    Some(&node.id),
                    false,
                    true,
                    is_rtl,
                    *child_frame,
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
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::Box => {
            let pad = resolved_padding_edges(&props, 0.0, 0.0).scaled(eff_scale);
            let anchor =
                AlignAnchor::from_keyword_for_kind(ViewKind::Box, keyword_val(props.get("align")));
            let scroll = resolved_scroll(&props);
            let clip = bool_val(props.get("clip")).unwrap_or(false);
            let mut d = div().id(elem_id).relative().flex().flex_col();
            d = apply_padding_edges(d, pad);
            d = apply_corner_radii(d, corner_radii);
            d = apply_container_scroll(d, scroll, clip);

            d = match anchor.vertical {
                AxisAlign::Start => d.justify_start(),
                AxisAlign::End => d.justify_end(),
                AxisAlign::Center => d.justify_center(),
            };
            d = match flip_axis_align_for_rtl(anchor.horizontal, is_rtl) {
                AxisAlign::Start => d.items_start(),
                AxisAlign::End => d.items_end(),
                AxisAlign::Center => d.items_center(),
            };

            d = apply_size_and_bg(
                d,
                &node.kind,
                &props,
                is_root,
                parent_is_hstack,
                eff_scale,
                eff_rotate_deg,
                theme,
            );
            let has_explicit_w = number_val(props.get("width")).is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"))
                || (parent_is_hstack && flex_val(&props).is_some());
            if !is_root
                && !has_explicit_w
                && opts.subtree_wants_fill_width(&visible_children, client)
            {
                d = if parent_is_hstack {
                    d.flex_1().min_w_0()
                } else {
                    d.w_full().min_w_0()
                };
                d = apply_size_constraints(d, &props, is_root);
            }
            d = wrap_interactive(d);
            d = wrap_container_tap(d);
            d = apply_backdrop_and_border_with_rotation(
                d,
                &props,
                corner_radii,
                eff_rotate_deg,
                theme,
            );
            d = d.child(bounds_tracker);

            for (child, child_frame) in &visible_children_with_frames {
                d = d.child(render_node(
                    child,
                    Some(&node.id),
                    false,
                    false,
                    is_rtl,
                    *child_frame,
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
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::ZStack => {
            let pad = resolved_padding_edges(&props, 0.0, 0.0).scaled(eff_scale);
            let anchor = AlignAnchor::from_keyword_for_kind(
                ViewKind::ZStack,
                keyword_val(props.get("align")),
            );
            let horiz = flip_axis_align_for_rtl(anchor.horizontal, is_rtl);
            let clip = bool_val(props.get("clip")).unwrap_or(false);
            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .when(clip, |el| el.overflow_hidden());
            d = apply_padding_edges(d, pad);
            d = apply_corner_radii(d, corner_radii);
            d = match anchor.vertical {
                AxisAlign::Start => d.justify_start(),
                AxisAlign::End => d.justify_end(),
                AxisAlign::Center => d.justify_center(),
            };
            d = match horiz {
                AxisAlign::Start => d.items_start(),
                AxisAlign::End => d.items_end(),
                AxisAlign::Center => d.items_center(),
            };

            d = apply_size_and_bg(
                d,
                &node.kind,
                &props,
                is_root,
                parent_is_hstack,
                eff_scale,
                eff_rotate_deg,
                theme,
            );
            let has_explicit_w = number_val(props.get("width")).is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"))
                || (parent_is_hstack && flex_val(&props).is_some());
            if !is_root
                && !has_explicit_w
                && opts.subtree_wants_fill_width(&visible_children, client)
            {
                d = if parent_is_hstack {
                    d.flex_1().min_w_0()
                } else {
                    d.w_full().min_w_0()
                };
                d = apply_size_constraints(d, &props, is_root);
            }
            d = wrap_interactive(d);
            d = wrap_container_tap(d);
            d = apply_backdrop_and_border_with_rotation(
                d,
                &props,
                corner_radii,
                eff_rotate_deg,
                theme,
            );
            d = d.child(bounds_tracker);

            let frame_by_id: HashMap<&str, Option<IfTransitionFrame>> =
                visible_children_with_frames
                    .iter()
                    .map(|(c, f)| (c.id.as_str(), *f))
                    .collect();
            let sorted_children =
                sort_children_by_z_index(visible_children, client, opts.apply_live_overrides);
            for (idx, child) in sorted_children.iter().enumerate() {
                let child_frame = frame_by_id.get(child.id.as_str()).copied().flatten();
                let rendered = render_node(
                    child,
                    Some(&node.id),
                    false,
                    false,
                    is_rtl,
                    child_frame,
                    client,
                    theme,
                    fonts,
                    text_inputs,
                    bounds_reg,
                    opts,
                    callbacks,
                    is_edit_mode,
                );
                if idx == 0 {
                    d = d.child(rendered);
                } else {
                    let mut layer = div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .pt(px(pad.top))
                        .pr(px(pad.right))
                        .pb(px(pad.bottom))
                        .pl(px(pad.left));
                    layer = match anchor.vertical {
                        AxisAlign::Start => layer.justify_start(),
                        AxisAlign::End => layer.justify_end(),
                        AxisAlign::Center => layer.justify_center(),
                    };
                    layer = match horiz {
                        AxisAlign::Start => layer.items_start(),
                        AxisAlign::End => layer.items_end(),
                        AxisAlign::Center => layer.items_center(),
                    };
                    layer = layer.child(rendered);
                    d = d.child(layer);
                }
            }
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::Grid => {
            let pad = resolved_padding_edges(&props, 0.0, 0.0).scaled(eff_scale);
            let gap = number_val(props.get("gap")).unwrap_or(0.0);
            let col_gap = number_val(props.get("column-gap")).unwrap_or(gap);
            let row_gap = number_val(props.get("row-gap")).unwrap_or(gap);
            let cols = number_val(props.get("columns"))
                .map(|v| v.round().clamp(1.0, 12.0) as usize)
                .unwrap_or(2);
            let has_explicit_align = keyword_val(props.get("align")).is_some();
            let anchor =
                AlignAnchor::from_keyword_for_kind(ViewKind::Grid, keyword_val(props.get("align")));
            let horiz = flip_axis_align_for_rtl(anchor.horizontal, is_rtl);
            let scroll = resolved_scroll(&props);
            let clip = bool_val(props.get("clip")).unwrap_or(false);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .gap(px(row_gap));
            d = apply_padding_edges(d, pad);
            d = apply_corner_radii(d, corner_radii);
            d = apply_container_scroll(d, scroll, clip);

            d = apply_size_and_bg(
                d,
                &node.kind,
                &props,
                is_root,
                parent_is_hstack,
                eff_scale,
                eff_rotate_deg,
                theme,
            );
            let has_explicit_w = number_val(props.get("width")).is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"))
                || (parent_is_hstack && flex_val(&props).is_some());
            if !is_root && !has_explicit_w {
                if parent_is_hstack {
                    d = d.flex_1().min_w_0();
                } else {
                    d = d.w_full().min_w_0();
                }
                d = apply_size_constraints(d, &props, is_root);
            }
            d = wrap_interactive(d);
            d = wrap_container_tap(d);
            d = apply_backdrop_and_border_with_rotation(
                d,
                &props,
                corner_radii,
                eff_rotate_deg,
                theme,
            );
            d = d.child(bounds_tracker);

            for row_children in visible_children_with_frames.chunks(cols) {
                let mut row = div()
                    .w_full()
                    .flex()
                    .when(is_rtl, |el| el.flex_row_reverse())
                    .when(!is_rtl, |el| el.flex_row())
                    .gap(px(col_gap));
                row = match anchor.vertical {
                    AxisAlign::Start => row.items_start(),
                    AxisAlign::End => row.items_end(),
                    AxisAlign::Center => row.items_center(),
                };
                for (child, child_frame) in row_children {
                    let child_props = opts.node_props(child, client);
                    let child_has_fixed_w = number_val(child_props.get("width")).is_some()
                        || percent_val(child_props.get("width")).is_some();
                    let mut cell = div().w_full().min_w_0().flex().flex_col();
                    if has_explicit_align && child_has_fixed_w {
                        cell = match horiz {
                            AxisAlign::Start => cell.items_start(),
                            AxisAlign::End => cell.items_end(),
                            AxisAlign::Center => cell.items_center(),
                        };
                    }
                    cell = cell.child(render_node(
                        child,
                        Some(&node.id),
                        false,
                        false,
                        is_rtl,
                        *child_frame,
                        client,
                        theme,
                        fonts,
                        text_inputs,
                        bounds_reg,
                        opts,
                        callbacks,
                        is_edit_mode,
                    ));
                    row = row.child(cell);
                }
                for _ in row_children.len()..cols {
                    row = row.child(div().w_full().min_w_0());
                }
                d = d.child(row);
            }
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::Tabs => {
            let bound = state_bind_val(props.get("bind"));
            let current_val = bound
                .as_ref()
                .and_then(|(name, fallback)| {
                    client
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.state.get(name))
                        .and_then(|v| v.as_str().map(ToOwned::to_owned))
                        .or_else(|| Some(fallback.clone()))
                })
                .unwrap_or_default();
            let is_bottom = keyword_val(props.get("position"))
                .is_some_and(|kw| kw.eq_ignore_ascii_case("bottom"));
            let on_change =
                action_val(props.get("on-change")).map(|(n, a)| (n.to_string(), a.to_vec()));
            let source_id = node.source_id.clone().unwrap_or_else(|| node.id.clone());
            let has_change_trigger = opts.has_animation_trigger(client, "change", &source_id);
            let accent = color_val(props.get("accent"), theme).unwrap_or(theme.accent);
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let family = fonts.resolve(props.get("font"));
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Medium,
            );
            let default_font_size = if is_bottom { 11.0 } else { 14.0 };
            let size_pt = number_val(props.get("size"))
                .unwrap_or(default_font_size)
                .clamp(9.0, 36.0);
            let pad = resolved_padding_edges(&props, 0.0, 0.0).scaled(eff_scale);

            let tab_nodes: Vec<&RenderNode> =
                node.children.iter().filter(|c| c.kind == "tab").collect();
            let active_idx = resolve_active_tab_index(
                &tab_nodes,
                &current_val,
                client,
                opts.apply_live_overrides,
            );

            let mut d = div().id(elem_id).relative().flex().flex_col();
            d = apply_padding_edges(d, pad);
            d = apply_corner_radii(d, corner_radii);
            d = apply_size_and_bg(
                d,
                &node.kind,
                &props,
                is_root,
                parent_is_hstack,
                eff_scale,
                eff_rotate_deg,
                theme,
            );
            let has_explicit_w = number_val(props.get("width")).is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"))
                || (parent_is_hstack && flex_val(&props).is_some());
            if !is_root && !has_explicit_w {
                if parent_is_hstack {
                    d = d.flex_1().min_w_0();
                } else {
                    d = d.w_full().min_w_0();
                }
                d = apply_size_constraints(d, &props, is_root);
            }
            d = wrap_interactive(d);
            d = apply_backdrop_and_border_with_rotation(
                d,
                &props,
                corner_radii,
                eff_rotate_deg,
                theme,
            );
            d = d.child(bounds_tracker);

            // Custom-drawn 44px top / 56px bottom tab bar (Plan M6)
            let hairline_color = fg.opacity(0.12);
            let bar_h = if is_bottom { 56.0 } else { 44.0 };
            let mut tab_bar = div()
                .w_full()
                .h(px(bar_h))
                .flex_shrink_0()
                .relative()
                .flex()
                .when(is_rtl, |el| el.flex_row_reverse())
                .when(!is_rtl, |el| el.flex_row())
                .items_center();

            // Subtle 1px hairline
            if is_bottom {
                tab_bar = tab_bar.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(1.0))
                        .bg(hairline_color),
                );
            } else {
                tab_bar = tab_bar.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(1.0))
                        .bg(hairline_color),
                );
            }

            for (idx, tab_node) in tab_nodes.iter().enumerate() {
                let tp = opts.node_props(tab_node, client);
                let tab_value = string_val(tp.get("value")).unwrap_or_default();
                let tab_label = apply_node_text_transform(
                    &string_val(tp.get("label")).unwrap_or_default(),
                    &tp,
                );
                let tab_icon = icon_name_val(tp.get("icon"));
                let tab_disabled = bool_val(tp.get("disabled")).unwrap_or(false);
                let is_active = active_idx == Some(idx);
                let tab_accent = color_val(tp.get("accent"), theme).unwrap_or(accent);
                let tab_fg = color_val(tp.get("color"), theme).unwrap_or(fg);
                let tab_family = if tp.contains_key("font") {
                    fonts.resolve(tp.get("font"))
                } else {
                    family.clone()
                };
                let tab_weight = RefinelWeight::from_keyword(keyword_val(tp.get("weight")), weight);
                let tab_size_pt = number_val(tp.get("size"))
                    .unwrap_or(size_pt)
                    .clamp(9.0, 36.0);
                let item_color = if is_active {
                    tab_accent
                } else {
                    tab_fg.opacity(0.65)
                };

                let mut item = div()
                    .id(SharedString::from(format!(
                        "tab_item:{}:{}:{idx}",
                        opts.scope_id, node.id
                    )))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(tab_disabled, |el| el.opacity(0.4))
                    .when(!tab_disabled && !is_edit_mode, |el| el.cursor_pointer())
                    .child(make_child_bounds_tracker(
                        tab_node,
                        Some(&node.id),
                        0.0,
                        false,
                        false,
                        bounds_reg,
                    ));
                item = wrap_child_interactive(item, tab_node, opts, callbacks, is_edit_mode);

                if is_bottom {
                    item = item.flex_col().gap(px(3.0));
                    if let Some(ref icon_name) = tab_icon {
                        item = item.child(catalog_icon_transformed(
                            icon_name, 20.0, item_color, 1.0, 0.0,
                        ));
                    }
                    item = item.child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family(tab_family)
                            .font_weight(tab_weight.to_gpui())
                            .text_size(px(tab_size_pt))
                            .text_color(item_color)
                            .child(tab_label),
                    );
                } else {
                    item = item
                        .when(is_rtl, |el| el.flex_row_reverse())
                        .when(!is_rtl, |el| el.flex_row())
                        .gap(px(6.0));
                    if let Some(ref icon_name) = tab_icon {
                        item = item.child(catalog_icon_transformed(
                            icon_name, 16.0, item_color, 1.0, 0.0,
                        ));
                    }
                    item = item.child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_family(tab_family)
                            .font_weight(tab_weight.to_gpui())
                            .text_size(px(tab_size_pt))
                            .text_color(item_color)
                            .child(tab_label),
                    );
                    if is_active {
                        item = item.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(px(2.0))
                                .bg(tab_accent),
                        );
                    }
                }

                if !is_edit_mode
                    && !tab_disabled
                    && let Some((state_name, _)) = &bound
                {
                    let sname = state_name.clone();
                    let next_val = tab_value.clone();
                    let on_set = Rc::clone(&callbacks.on_set_state);
                    let on_act = Rc::clone(&callbacks.on_invoke_action);
                    let on_evt = Rc::clone(&callbacks.on_invoke_event);
                    let on_change_cb = on_change.clone();
                    let src_for_evt = source_id.clone();
                    item = item.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_set(
                            sname.clone(),
                            RuntimeValue::Str(next_val.clone()),
                            window,
                            cx,
                        );
                        if let Some((action, args)) = &on_change_cb {
                            on_act(action.clone(), args.clone(), window, cx);
                        }
                        if has_change_trigger {
                            on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                        }
                    });
                }
                tab_bar = tab_bar.child(item);
            }

            let mut tab_body = div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .when(is_bottom, |el| el.flex_1().min_h_0());
            if let Some(active_tab) = active_idx.and_then(|i| tab_nodes.get(i)) {
                let body_children = layout_visible_children_with_transitions(
                    &active_tab.children,
                    client,
                    opts.apply_live_overrides,
                    opts,
                    is_rtl,
                );
                for (child, child_frame) in &body_children {
                    tab_body = tab_body.child(render_node(
                        child,
                        Some(&node.id),
                        false,
                        false,
                        is_rtl,
                        *child_frame,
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
            }

            if is_bottom {
                d = d.child(tab_body).child(tab_bar);
            } else {
                d = d.child(tab_bar).child(tab_body);
            }
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::Disclosure => {
            let bound = state_bind_val(props.get("bind"));
            let expanded = bound
                .as_ref()
                .map(|(n, fallback)| {
                    if let Some(RuntimeValue::Bool(b)) =
                        client.snapshot.as_ref().and_then(|s| s.state.get(n))
                    {
                        *b
                    } else {
                        fallback == "true"
                    }
                })
                .unwrap_or(false);
            let label = apply_node_text_transform(
                &string_val(props.get("label")).unwrap_or_default(),
                &props,
            );
            let disabled = bool_val(props.get("disabled")).unwrap_or(false);
            let icon_name = icon_name_val(props.get("icon"));
            let gap = number_val(props.get("gap")).unwrap_or(8.0);
            let pad = resolved_padding_edges(&props, 0.0, 0.0).scaled(eff_scale);
            let size_pt = number_val(props.get("size"))
                .unwrap_or(15.0)
                .clamp(10.0, 48.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Medium,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let chevron_color = color_val(props.get("accent"), theme).unwrap_or(fg);
            let on_change =
                action_val(props.get("on-change")).map(|(n, a)| (n.to_string(), a.to_vec()));
            let source_id = node.source_id.clone().unwrap_or_else(|| node.id.clone());
            let has_change_trigger = opts.has_animation_trigger(client, "change", &source_id);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .when(disabled, |el| el.opacity(0.45));
            d = apply_padding_edges(d, pad);
            d = apply_corner_radii(d, corner_radii);
            d = apply_size_and_bg(
                d,
                &node.kind,
                &props,
                is_root,
                parent_is_hstack,
                eff_scale,
                eff_rotate_deg,
                theme,
            );
            let has_explicit_w = number_val(props.get("width")).is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"))
                || (parent_is_hstack && flex_val(&props).is_some());
            if !is_root && !has_explicit_w {
                if parent_is_hstack {
                    d = d.flex_1().min_w_0();
                } else {
                    d = d.w_full().min_w_0();
                }
                d = apply_size_constraints(d, &props, is_root);
            }
            d = wrap_interactive(d);
            d = apply_backdrop_and_border_with_rotation(
                d,
                &props,
                corner_radii,
                eff_rotate_deg,
                theme,
            );
            d = d.child(bounds_tracker);

            let disc_header = node.children.iter().find(|c| c.kind == "disclosure-header");
            let disc_header_props = disc_header.map(|hdr| opts.node_props(hdr, client));
            let chevron_color = disc_header_props
                .as_ref()
                .and_then(|hp| color_val(hp.get("accent"), theme))
                .unwrap_or(chevron_color);

            // Custom-drawn header row + trailing 14px 0°->90° vector chevron (Plan M6)
            let chevron_canvas = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let angle_rad = if expanded {
                        PI * 0.5
                    } else if is_rtl {
                        PI
                    } else {
                        0.0
                    };
                    let (sin_a, cos_a) = angle_rad.sin_cos();
                    let rot = |dx: f32, dy: f32| {
                        point(
                            px(cx + dx * cos_a - dy * sin_a),
                            px(cy + dx * sin_a + dy * cos_a),
                        )
                    };
                    let mut b = PathBuilder::stroke(px(2.0));
                    b.move_to(rot(-2.5, -4.5));
                    b.line_to(rot(2.5, 0.0));
                    b.line_to(rot(-2.5, 4.5));
                    if let Ok(path) = b.build() {
                        window.paint_path(path, chevron_color);
                    }
                },
            )
            .w(px(14.0))
            .h(px(14.0))
            .flex_shrink_0();

            let mut header = div()
                .id(SharedString::from(format!(
                    "disc_hdr:{}:{}",
                    opts.scope_id, node.id
                )))
                .w_full()
                .min_h(px(36.0))
                .flex()
                .when(is_rtl, |el| el.flex_row_reverse())
                .when(!is_rtl, |el| el.flex_row())
                .items_center()
                .gap(px(8.0))
                .when(!disabled && !is_edit_mode, |el| el.cursor_pointer());

            if !is_edit_mode
                && !disabled
                && let Some((state_name, _)) = bound
            {
                let on_set = Rc::clone(&callbacks.on_set_state);
                let on_act = Rc::clone(&callbacks.on_invoke_action);
                let on_evt = Rc::clone(&callbacks.on_invoke_event);
                let on_change_cb = on_change.clone();
                let src_for_evt = source_id.clone();
                header = header.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_set(
                        state_name.clone(),
                        RuntimeValue::Bool(!expanded),
                        window,
                        cx,
                    );
                    if let Some((action, args)) = &on_change_cb {
                        on_act(action.clone(), args.clone(), window, cx);
                    }
                    if has_change_trigger {
                        on_evt("change".to_string(), src_for_evt.clone(), window, cx);
                    }
                });
            }

            if let (Some(hdr_node), Some(hp)) = (disc_header, disc_header_props.as_ref()) {
                let hdr_is_rtl = resolve_layout_direction(hp, is_rtl);
                let hdr_gap = number_val(hp.get("gap")).unwrap_or(8.0);
                let hdr_pad = resolved_padding_edges(hp, 0.0, 0.0).scaled(eff_scale);
                let hdr_radii = resolved_corner_radii(hp, 0.0);
                let hdr_radius = hdr_radii
                    .0
                    .max(hdr_radii.1)
                    .max(hdr_radii.2)
                    .max(hdr_radii.3);
                let hdr_anchor = AlignAnchor::from_keyword_for_kind(
                    ViewKind::HStack,
                    keyword_val(hp.get("align")),
                );
                let mut hdr_el = div()
                    .id(SharedString::from(format!(
                        "disc_hdr_node:{}:{}",
                        opts.scope_id, hdr_node.id
                    )))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(hdr_is_rtl, |el| el.flex_row_reverse())
                    .when(!hdr_is_rtl, |el| el.flex_row())
                    .gap(px(hdr_gap));
                hdr_el = match hdr_anchor.vertical {
                    AxisAlign::Start => hdr_el.items_start(),
                    AxisAlign::End => hdr_el.items_end(),
                    _ => hdr_el.items_center(),
                };
                hdr_el = apply_padding_edges(hdr_el, hdr_pad);
                hdr_el = apply_corner_radii(hdr_el, hdr_radii);
                if let Some(hdr_bg) = color_val(hp.get("bg"), theme) {
                    hdr_el = hdr_el.bg(hdr_bg);
                }
                if hp.contains_key("font") {
                    hdr_el = hdr_el.font_family(fonts.resolve(hp.get("font")));
                }
                if let Some(hdr_weight) = keyword_val(hp.get("weight")) {
                    hdr_el = hdr_el.font_weight(
                        RefinelWeight::from_keyword(Some(hdr_weight), weight).to_gpui(),
                    );
                }
                if let Some(hdr_size) = number_val(hp.get("size")) {
                    hdr_el = hdr_el.text_size(px(hdr_size.clamp(9.0, 48.0)));
                }
                if let Some(hdr_fg) = color_val(hp.get("color"), theme) {
                    hdr_el = hdr_el.text_color(hdr_fg);
                }
                hdr_el = hdr_el.child(make_child_bounds_tracker(
                    hdr_node,
                    Some(&node.id),
                    hdr_radius,
                    true,
                    true,
                    bounds_reg,
                ));
                hdr_el = wrap_child_interactive(hdr_el, hdr_node, opts, callbacks, is_edit_mode);
                let hdr_children = layout_visible_children_with_transitions(
                    &hdr_node.children,
                    client,
                    opts.apply_live_overrides,
                    opts,
                    hdr_is_rtl,
                );
                for (child, child_frame) in &hdr_children {
                    hdr_el = hdr_el.child(render_node(
                        child,
                        Some(&hdr_node.id),
                        false,
                        true,
                        hdr_is_rtl,
                        *child_frame,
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
                header = header.child(hdr_el).child(chevron_canvas);
            } else {
                if let Some(ref name) = icon_name {
                    header = header.child(catalog_icon_transformed(name, 16.0, fg, 1.0, 0.0));
                }
                header = header
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .when(is_rtl, |el| el.justify_end())
                            .font_family(family)
                            .font_weight(weight.to_gpui())
                            .text_size(px(size_pt))
                            .text_color(fg)
                            .child(label),
                    )
                    .child(chevron_canvas);
            }

            d = d.child(header);

            if expanded {
                let mut body = div().w_full().flex().flex_col().gap(px(gap)).pt(px(gap));
                for (child, child_frame) in &visible_children_with_frames {
                    if child.kind == "disclosure-header" {
                        continue;
                    }
                    body = body.child(render_node(
                        child,
                        Some(&node.id),
                        false,
                        false,
                        is_rtl,
                        *child_frame,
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
                d = d.child(body);
            }

            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::Spacer => {
            let mut d = div().id(elem_id).relative();
            let explicit_w = number_val(props.get("width"));
            let explicit_h = number_val(props.get("height"));
            let width_percent = percent_val(props.get("width"));
            let height_percent = percent_val(props.get("height"));
            let has_explicit_w = explicit_w.is_some() || width_percent.is_some();
            let has_explicit_h = explicit_h.is_some() || height_percent.is_some();
            if let Some(pct) = width_percent {
                d = d.w(relative(pct / 100.0)).flex_shrink_0();
            } else if let Some(w) = explicit_w {
                d = d.w(px(w)).flex_shrink_0();
            }
            if let Some(pct) = height_percent {
                d = d.h(relative(pct / 100.0)).flex_shrink_0();
            } else if let Some(h) = explicit_h {
                d = d.h(px(h)).flex_shrink_0();
            }
            if let Some(weight) = flex_val(&props) {
                d = apply_flex_prop(d, weight, parent_is_hstack);
            } else {
                let needs_main_axis_flex = if parent_is_hstack {
                    !has_explicit_w
                } else {
                    !has_explicit_h
                };
                if needs_main_axis_flex {
                    if parent_is_hstack {
                        d = d.flex_1().min_w_0();
                    } else {
                        d = d.flex_1().min_h_0();
                    }
                }
            }
            d = apply_size_constraints(d, &props, is_root);
            d = wrap_interactive(d);
            d = d.child(bounds_tracker);
            d.into_any_element()
        }
        ViewKind::Text => {
            let raw_text = string_val(props.get("value")).unwrap_or_default();
            let inline_edit = opts
                .inline_text_edit
                .as_ref()
                .filter(|edit| edit.node_id == node.id);
            let text = if inline_edit.is_some() {
                raw_text.clone()
            } else {
                apply_node_text_transform(&raw_text, &props)
            };
            let scale = eff_scale;
            let rotate_deg = eff_rotate_deg;
            let base_size_pt = number_val(props.get("size"))
                .unwrap_or(16.0)
                .clamp(6.0, 240.0);
            let size_pt = (base_size_pt * scale).clamp(4.0, 360.0);
            let explicit_line_height = match props.get("line-height") {
                Some(ResolvedPropValue::Number { value }) if *value > 0.0 => Some(*value as f32),
                Some(ResolvedPropValue::Percent { value }) if *value > 0.0 => {
                    Some(base_size_pt * (*value as f32 / 100.0))
                }
                _ => None,
            };
            let line_height_pt =
                explicit_line_height.unwrap_or_else(|| resolved_line_height(&props, base_size_pt));
            let letter_spacing = number_val(props.get("letter-spacing")).unwrap_or(0.0);
            let blur_r = number_val(props.get("blur")).unwrap_or(0.0).max(0.0);
            let max_lines = number_val(props.get("max-lines")).map(|v| (v.round() as usize).max(1));
            let underline = bool_val(props.get("underline")).unwrap_or(false);
            let strikethrough = bool_val(props.get("strikethrough")).unwrap_or(false);
            let italic = bool_val(props.get("italic")).unwrap_or(false);
            let tabular_nums = bool_val(props.get("tabular-nums")).unwrap_or(false);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let pad = resolved_padding_edges(&props, 0.0, 0.0);
            let icon_name = icon_name_val(props.get("icon"));
            let wrap_mode = TextWrap::from_resolved(props.get("wrap"));
            let text_align = keyword_val(props.get("align"))
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "leading".to_string());

            let has_spans = !visible_children.is_empty();
            let has_text = !text.is_empty() || has_spans;
            let has_icon_present = icon_name.is_some();

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .when(is_rtl, |el| el.flex_row_reverse())
                .when(!is_rtl, |el| el.flex_row())
                .items_center()
                .when(icon_name.is_some() && has_text, |el| el.gap(px(6.0)))
                .font_family(family.clone())
                .font_weight(weight.to_gpui())
                .text_size(px(size_pt))
                .text_color(fg);
            if let Some(lh) = explicit_line_height {
                d = d.line_height(px(lh));
            }
            d = apply_padding_edges(d, pad);
            d = apply_div_typography_flags(d, italic, tabular_nums);
            d = apply_corner_radii(d, corner_radii);
            let rtl_text_align = resolve_text_align_for_rtl(Some(text_align.as_str()), is_rtl);
            d = match rtl_text_align {
                TextAlign::Center => d.justify_center(),
                TextAlign::Right => {
                    if is_rtl {
                        d.justify_start()
                    } else {
                        d.justify_end()
                    }
                }
                _ => {
                    if is_rtl {
                        d.justify_end()
                    } else {
                        d.justify_start()
                    }
                }
            };
            if !is_root
                && number_val(props.get("width")).is_none()
                && percent_val(props.get("width")).is_none()
                && !is_fill_val(props.get("width"))
                && flex_val(&props).is_none()
            {
                d = d.max_w_full().min_w_0();
            }

            d = apply_size_and_bg(
                d,
                &node.kind,
                &props,
                is_root,
                parent_is_hstack,
                scale,
                rotate_deg,
                theme,
            );
            let has_explicit_w = number_val(props.get("width")).is_some()
                || percent_val(props.get("width")).is_some()
                || is_fill_val(props.get("width"))
                || (parent_is_hstack && flex_val(&props).is_some());
            if !is_root
                && !has_explicit_w
                && opts.subtree_wants_fill_width(&visible_children, client)
            {
                d = if parent_is_hstack {
                    d.flex_1().min_w_0()
                } else {
                    d.w_full().min_w_0()
                };
                d = apply_size_constraints(d, &props, is_root);
            }
            if inline_edit.is_some()
                && !is_root
                && number_val(props.get("width")).is_none()
                && percent_val(props.get("width")).is_none()
            {
                d = d.min_w(px((size_pt * 2.5).max(64.0)));
            }
            d = wrap_interactive(d);
            d = wrap_container_tap(d);
            d = apply_backdrop_and_border_with_rotation(d, &props, corner_radii, rotate_deg, theme);
            d = d.child(bounds_tracker);

            if let Some(ref name) = icon_name {
                let icon_base = (base_size_pt * 0.92).clamp(12.0, 36.0);
                d = d.child(catalog_icon_transformed(
                    name, icon_base, fg, scale, rotate_deg,
                ));
            }
            if has_text || !has_icon_present {
                let needs_rich = has_spans
                    || max_lines.is_some()
                    || letter_spacing.abs() > 0.01
                    || underline
                    || strikethrough
                    || blur_r > 0.01
                    || wrap_mode == TextWrap::Ellipsis;
                if needs_rich {
                    let align = rtl_text_align;
                    let mut segments: Vec<RichTextSegment> = Vec::new();
                    if !text.is_empty() {
                        segments.push(RichTextSegment {
                            text: text.clone(),
                            font_family: family.clone(),
                            weight: weight.to_gpui(),
                            italic,
                            tabular_nums,
                            font_size: None,
                            letter_spacing: None,
                            color: fg,
                            bg: None,
                            underline,
                            strikethrough,
                        });
                    }
                    for span_node in &visible_children {
                        if span_node.kind != "span" {
                            continue;
                        }
                        let sp = opts.node_props(span_node, client);
                        let raw_stxt = string_val(sp.get("value")).unwrap_or_default();
                        if raw_stxt.is_empty() {
                            continue;
                        }
                        let stxt = if sp.contains_key("text-transform") {
                            apply_node_text_transform(&raw_stxt, &sp)
                        } else {
                            apply_node_text_transform(&raw_stxt, &props)
                        };
                        let s_family = if sp.contains_key("font") {
                            fonts.resolve(sp.get("font"))
                        } else {
                            family.clone()
                        };
                        let s_weight = if sp.contains_key("weight") {
                            RefinelWeight::from_keyword(keyword_val(sp.get("weight")), weight)
                        } else {
                            weight
                        };
                        let s_size =
                            number_val(sp.get("size")).map(|v| px((v * scale).clamp(4.0, 360.0)));
                        let s_ls = number_val(sp.get("letter-spacing")).map(px);
                        let mut s_fg = color_val(sp.get("color"), theme).unwrap_or(fg);
                        if let Some(op) = opacity_val(sp.get("opacity")) {
                            s_fg = s_fg.opacity(op);
                        }
                        let s_bg = color_val(sp.get("bg"), theme);
                        let s_ul = bool_val(sp.get("underline")).unwrap_or(underline);
                        let s_st = bool_val(sp.get("strikethrough")).unwrap_or(strikethrough);
                        let s_italic = bool_val(sp.get("italic")).unwrap_or(italic);
                        let s_tnum = bool_val(sp.get("tabular-nums")).unwrap_or(tabular_nums);
                        segments.push(RichTextSegment {
                            text: stxt,
                            font_family: s_family,
                            weight: s_weight.to_gpui(),
                            italic: s_italic,
                            tabular_nums: s_tnum,
                            font_size: s_size,
                            letter_spacing: s_ls,
                            color: s_fg,
                            bg: s_bg,
                            underline: s_ul,
                            strikethrough: s_st,
                        });
                    }
                    let effective_max_lines = match (max_lines, wrap_mode) {
                        (Some(m), _) => Some(m),
                        (None, TextWrap::Ellipsis) => Some(1),
                        _ => None,
                    };
                    let allow_wrap = wrap_mode != TextWrap::NoWrap;
                    d = d.child(CanvasRichText {
                        segments,
                        font_size: px(size_pt),
                        line_height: px(line_height_pt),
                        letter_spacing: px(letter_spacing),
                        blur_radius: blur_r,
                        align,
                        allow_wrap,
                        max_lines: effective_max_lines,
                        hidden: inline_edit.is_some(),
                    });
                } else if matches!(wrap_mode, TextWrap::Wrap | TextWrap::NoWrap) {
                    let align = rtl_text_align;
                    d = d.child(CanvasWrappedText {
                        text: SharedString::from(text),
                        font_size: px(size_pt),
                        line_height: explicit_line_height.filter(|_| scale == 1.0).map(px),
                        color: fg,
                        align,
                        hidden: inline_edit.is_some(),
                        flex_grow: icon_name.is_some(),
                        allow_wrap: wrap_mode == TextWrap::Wrap,
                    });
                } else {
                    let text_el = div()
                        .when(inline_edit.is_some(), |el| el.opacity(0.0))
                        .min_w_0()
                        .whitespace_nowrap()
                        .flex_shrink_0()
                        .child(text);
                    d = d.child(text_el);
                }
            }
            if let Some(edit) = inline_edit {
                d = d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .child(edit.input.clone()),
                );
            }
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::Icon => {
            let raw_name = icon_name_val(props.get("icon")).or_else(|| match props.get("icon") {
                Some(ResolvedPropValue::Icon { name, .. }) if !name.trim().is_empty() => {
                    Some(name.clone())
                }
                Some(ResolvedPropValue::Keyword { value }) if !value.trim().is_empty() => {
                    Some(value.clone())
                }
                _ => None,
            });
            let base_size_pt = number_val(props.get("size"))
                .unwrap_or(24.0)
                .clamp(4.0, 240.0);
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let pad = resolved_padding_edges(&props, 0.0, 0.0).scaled(eff_scale);
            let clip = bool_val(props.get("clip")).unwrap_or(false);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .when(clip, |el| el.overflow_hidden());
            d = apply_padding_edges(d, pad);
            d = apply_corner_radii(d, corner_radii);
            d = apply_size_and_bg(
                d,
                &node.kind,
                &props,
                is_root,
                parent_is_hstack,
                eff_scale,
                eff_rotate_deg,
                theme,
            );
            d = wrap_interactive(d);
            d = wrap_container_tap(d);
            d = apply_backdrop_and_border_with_rotation(
                d,
                &props,
                corner_radii,
                eff_rotate_deg,
                theme,
            );
            d = d.child(bounds_tracker);
            if let Some(ref icon_name) = raw_name {
                d = d.child(catalog_icon_transformed(
                    icon_name,
                    base_size_pt,
                    fg,
                    eff_scale,
                    eff_rotate_deg,
                ));
            } else {
                d = d.child(catalog_icon_transformed(
                    "info",
                    base_size_pt,
                    fg.opacity(0.45),
                    eff_scale,
                    eff_rotate_deg,
                ));
            }
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::Span => div().w(px(0.0)).h(px(0.0)).into_any_element(),
        ViewKind::Button => {
            let raw_label = string_val(props.get("label")).unwrap_or_default();
            let inline_edit = opts
                .inline_text_edit
                .as_ref()
                .filter(|edit| edit.node_id == node.id);
            let label = if inline_edit.is_some() {
                raw_label
            } else {
                apply_node_text_transform(&raw_label, &props)
            };
            let disabled = bool_val(props.get("disabled")).unwrap_or(false);
            let scale = eff_scale;
            let rotate_deg = eff_rotate_deg;
            let base_size_pt = number_val(props.get("size"))
                .unwrap_or(16.0)
                .clamp(6.0, 240.0);
            let size_pt = (base_size_pt * scale).clamp(4.0, 360.0);
            let line_height_pt = resolved_line_height(&props, size_pt).max(18.0);
            let underline = bool_val(props.get("underline")).unwrap_or(false);
            let strikethrough = bool_val(props.get("strikethrough")).unwrap_or(false);
            let italic = bool_val(props.get("italic")).unwrap_or(false);
            let tabular_nums = bool_val(props.get("tabular-nums")).unwrap_or(false);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Medium,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let bg = color_val(props.get("bg"), theme);
            let has_gradient_bg = matches!(
                props.get("bg"),
                Some(
                    ResolvedPropValue::LinearGradient { .. }
                        | ResolvedPropValue::RadialGradient { .. }
                )
            );
            let icon_name = icon_name_val(props.get("icon"));
            let action_call = action_val(props.get("on-tap"))
                .map(|(name, args)| (name.to_string(), args.to_vec()));

            let has_label = !label.is_empty();
            let is_icon_only = icon_name.is_some() && !has_label;
            let has_explicit_size = !is_root
                && (props.get("width").is_some_and(|v| {
                    number_val(Some(v)).is_some()
                        || percent_val(Some(v)).is_some()
                        || is_fill_val(Some(v))
                }) || props.get("height").is_some_and(|v| {
                    number_val(Some(v)).is_some()
                        || percent_val(Some(v)).is_some()
                        || is_fill_val(Some(v))
                }));
            let (default_pad_x, default_pad_y) =
                if !visible_children.is_empty() || (is_icon_only && has_explicit_size) {
                    (0.0, 0.0)
                } else if is_icon_only {
                    (10.0, 10.0)
                } else {
                    (16.0, 10.0)
                };
            let pad = resolved_padding_edges(&props, default_pad_x, default_pad_y).scaled(scale);
            let margin = resolved_margin_edges(&props);

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .when(is_rtl, |el| el.flex_row_reverse())
                .when(!is_rtl, |el| el.flex_row())
                .items_center()
                .justify_center()
                .when(
                    visible_children.is_empty() && icon_name.is_some() && has_label,
                    |el| el.gap(px(6.0)),
                )
                .font_family(family)
                .font_weight(weight.to_gpui())
                .text_size(px(size_pt))
                .line_height(px(line_height_pt))
                .text_color(fg)
                .when(underline, |el| el.underline())
                .when(strikethrough, |el| el.line_through())
                .when(disabled, |el| el.opacity(0.45))
                .when(!disabled || is_edit_mode, |el| el.cursor_pointer());
            d = apply_padding_edges(d, pad);
            d = apply_margin_edges(d, margin);
            d = apply_div_typography_flags(d, italic, tabular_nums);
            d = apply_corner_radii(d, corner_radii);

            let uses_custom_surface = node_uses_custom_surface_paint(&props);
            if uses_custom_surface {
                // Painted via transformed/multi-stop canvas layer so scale/rotate never shifts layout.
            } else if has_gradient_bg {
                d = apply_background_fill_with_rotation(d, &props, rotate_deg, theme);
            } else if let Some(base_bg) = bg {
                let hover_bg = if theme.is_dark {
                    theme::lerp_hsla(base_bg, gpui::white(), 0.08)
                } else {
                    theme::lerp_hsla(base_bg, gpui::black(), 0.06)
                };
                if rotate_deg.abs() <= 0.01 {
                    d = d.bg(base_bg);
                    if !node.tracks_hover && !disabled {
                        d = d.hover(move |s| s.bg(hover_bg));
                    }
                }
            }
            d = apply_element_shadow(d, &props, theme);
            if is_root {
                d = d.w_full().min_h_full().flex_shrink_0();
            } else {
                let explicit_w = number_val(props.get("width"));
                let explicit_h = number_val(props.get("height"));
                let width_percent = percent_val(props.get("width"));
                let height_percent = percent_val(props.get("height"));
                let width_fill = is_fill_val(props.get("width"));
                let height_fill = is_fill_val(props.get("height"));
                let flex_weight = flex_val(&props);
                if let Some(weight) = flex_weight {
                    d = apply_flex_prop(d, weight, parent_is_hstack);
                }
                if !(parent_is_hstack && flex_weight.is_some()) {
                    if width_fill {
                        if parent_is_hstack {
                            d = d.flex_1().min_w_0();
                        } else {
                            d = d.w_full().min_w_0();
                        }
                    } else if let Some(pct) = width_percent {
                        d = d.w(relative(pct / 100.0)).min_w_0();
                    } else if let Some(w) = explicit_w {
                        d = d.w(px(w * scale));
                    }
                }
                if !(!parent_is_hstack && flex_weight.is_some()) {
                    if height_fill {
                        if parent_is_hstack {
                            d = d.h_full();
                        } else {
                            d = d.flex_1().min_h_0();
                        }
                    } else if let Some(pct) = height_percent {
                        d = d.h(relative(pct / 100.0)).min_h_0();
                    } else if let Some(h) = explicit_h {
                        d = d.h(px(h * scale));
                    }
                }
                let main_axis_fill = flex_weight.is_some()
                    || if parent_is_hstack {
                        width_fill
                    } else {
                        height_fill
                    };
                if !main_axis_fill
                    && should_prevent_flex_shrink(
                        "button",
                        explicit_w.is_some() || width_percent.is_some(),
                        explicit_h.is_some() || height_percent.is_some(),
                        parent_is_hstack,
                    )
                {
                    d = d.flex_shrink_0();
                }
                d = apply_size_constraints(d, &props, is_root);
            }
            if inline_edit.is_some()
                && !is_root
                && number_val(props.get("width")).is_none()
                && percent_val(props.get("width")).is_none()
            {
                d = d.min_w(px((size_pt * 2.5).max(64.0)));
            }

            d = wrap_interactive(d);
            d = apply_backdrop_and_border_with_rotation(d, &props, corner_radii, rotate_deg, theme);
            let source_id = node.source_id.clone().unwrap_or_else(|| node.id.clone());
            let has_tap_trigger = opts.has_animation_trigger(client, "tap", &source_id);
            if is_button_interactive(is_edit_mode, disabled)
                && (action_call.is_some() || has_tap_trigger)
            {
                let on_act = Rc::clone(&callbacks.on_invoke_action);
                let on_event = Rc::clone(&callbacks.on_invoke_event);
                let source_for_event = source_id.clone();
                d = d.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    if let Some((action, action_args)) = &action_call {
                        on_act(action.clone(), action_args.clone(), window, cx);
                    }
                    if has_tap_trigger {
                        on_event("tap".to_string(), source_for_event.clone(), window, cx);
                    }
                });
            }

            d = d.child(bounds_tracker);
            if !visible_children.is_empty() {
                for (child, child_frame) in &visible_children_with_frames {
                    d = d.child(render_node(
                        child,
                        Some(&node.id),
                        false,
                        true,
                        is_rtl,
                        *child_frame,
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
            } else {
                if let Some(ref name) = icon_name {
                    d = d.child(catalog_icon_transformed(
                        name,
                        (base_size_pt * 0.92).clamp(12.0, 28.0),
                        fg,
                        scale,
                        rotate_deg,
                    ));
                }
                if has_label || icon_name.is_none() {
                    d = d.child(
                        div()
                            .when(inline_edit.is_some(), |el| el.opacity(0.0))
                            .whitespace_nowrap()
                            .child(label),
                    );
                }
                if let Some(edit) = inline_edit {
                    d = d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .child(edit.input.clone()),
                    );
                }
            }
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        ViewKind::TextField => {
            let placeholder = string_val(props.get("placeholder")).unwrap_or_default();
            let bound = state_bind_val(props.get("bind"));
            let disabled = bool_val(props.get("disabled")).unwrap_or(false);
            let italic = bool_val(props.get("italic")).unwrap_or(false);
            let tabular_nums = bool_val(props.get("tabular-nums")).unwrap_or(false);
            let size_pt = number_val(props.get("size"))
                .unwrap_or(16.0)
                .clamp(6.0, 240.0);
            let weight = RefinelWeight::from_keyword(
                keyword_val(props.get("weight")),
                RefinelWeight::Regular,
            );
            let family = fonts.resolve(props.get("font"));
            let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
            let bg = color_val(props.get("bg"), theme);
            let align_kw = keyword_val(props.get("align"));
            let pad = resolved_padding_edges(&props, 12.0, 10.0);
            let margin = resolved_margin_edges(&props);
            let ext_value = bound.as_ref().map(|(_, v)| v.as_str()).unwrap_or("");
            let input_key = format!("tf:{}:{}", opts.scope_id, node.id);

            let explicit_width = number_val(props.get("width"));
            let width_percent = percent_val(props.get("width"));
            let width_fill = is_fill_val(props.get("width"));
            let height_fill = is_fill_val(props.get("height"));
            let has_explicit_width =
                explicit_width.is_some() || width_percent.is_some() || width_fill;
            let ideal_content_w = default_text_field_content_width(
                &placeholder,
                size_pt,
                (pad.left + pad.right) * 0.5,
            );

            let mut d = div()
                .id(elem_id)
                .relative()
                .flex()
                .flex_col()
                .justify_center()
                .min_w_0()
                .when(disabled, |el| el.opacity(0.45));
            d = apply_margin_edges(d, margin);
            d = apply_corner_radii(d, corner_radii);

            // Screen root always fills the viewport; otherwise SwiftUI TextField spans full
            // available container width unless `:width` is set.
            if is_root {
                d = d.w_full().min_h_full().flex_shrink_0();
            } else {
                let explicit_h = number_val(props.get("height"));
                let height_percent = percent_val(props.get("height"));
                let flex_weight = flex_val(&props);
                if let Some(weight) = flex_weight {
                    d = apply_flex_prop(d, weight, parent_is_hstack);
                }
                if !(parent_is_hstack && flex_weight.is_some()) {
                    if width_fill {
                        if parent_is_hstack {
                            d = d.flex_1().min_w_0();
                        } else {
                            d = d.w_full().max_w_full();
                        }
                    } else if let Some(pct) = width_percent {
                        d = d.w(relative(pct / 100.0)).min_w_0();
                    } else if let Some(w) = explicit_width {
                        d = d.w(px(w * eff_scale));
                    } else if parent_is_hstack {
                        d = d.flex_grow().flex_shrink().max_w_full();
                    } else {
                        d = d.w_full().max_w_full();
                    }
                }
                if !(!parent_is_hstack && flex_weight.is_some()) {
                    if height_fill {
                        if parent_is_hstack {
                            d = d.h_full();
                        } else {
                            d = d.flex_1().min_h_0();
                        }
                    } else if let Some(pct) = height_percent {
                        d = d.h(relative(pct / 100.0)).min_h_0();
                    } else if let Some(h) = explicit_h {
                        d = d.h(px(h * eff_scale));
                    }
                }
                let main_axis_fill = flex_weight.is_some()
                    || if parent_is_hstack {
                        width_fill
                    } else {
                        height_fill
                    };
                if !main_axis_fill
                    && should_prevent_flex_shrink(
                        "text-field",
                        explicit_width.is_some() || width_percent.is_some() || width_fill,
                        explicit_h.is_some() || height_percent.is_some() || height_fill,
                        parent_is_hstack,
                    )
                {
                    d = d.flex_shrink_0();
                }
                d = apply_size_constraints(d, &props, is_root);
            }
            if let Some(fill_bg) = bg {
                d = d.bg(fill_bg);
            }
            d = apply_border_with_rotation(d, &props, eff_rotate_deg, theme);
            d = apply_element_shadow(d, &props, theme);

            d = wrap_interactive(d);
            d = d.child(bounds_tracker);

            if is_edit_mode || disabled {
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
                text_row = apply_plain_div_typography_flags(text_row, italic, tabular_nums);
                text_row = match resolve_text_align_for_rtl(align_kw, is_rtl) {
                    TextAlign::Center => text_row.justify_center(),
                    TextAlign::Right => text_row.justify_end(),
                    _ => text_row.justify_start(),
                };
                let mut inner = div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .pt(px(pad.top))
                    .pr(px(pad.right))
                    .pb(px(pad.bottom))
                    .pl(px(pad.left))
                    .child(text_row.child(display));
                if !has_explicit_width {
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
                let mut text_div = div()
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
                    });
                text_div = apply_plain_div_typography_flags(text_div, italic, tabular_nums);
                let mut inner = div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .pt(px(pad.top))
                    .pr(px(pad.right))
                    .pb(px(pad.bottom))
                    .pl(px(pad.left))
                    .child(text_div.child(display));
                if !has_explicit_width {
                    inner = inner.child(IntrinsicWidthSpacer::new(ideal_content_w));
                }
                d = d.child(inner);
            }
            d = apply_motion_and_transition(d, node, &props, opts, transition_frame);
            d.into_any_element()
        }
        other @ (ViewKind::Image
        | ViewKind::Toggle
        | ViewKind::Checkbox
        | ViewKind::Slider
        | ViewKind::Select
        | ViewKind::DatePicker
        | ViewKind::TextArea
        | ViewKind::PasswordField
        | ViewKind::Spinner
        | ViewKind::Divider
        | ViewKind::Progress
        | ViewKind::Segmented
        | ViewKind::Stepper
        | ViewKind::Link
        | ViewKind::RadioGroup
        | ViewKind::Alert
        | ViewKind::Sheet
        | ViewKind::Dialog
        | ViewKind::Tab
        | ViewKind::DisclosureHeader
        | ViewKind::Option
        | ViewKind::If
        | ViewKind::For) => {
            if let Some(el) = crate::canvas_controls::render_extended_node(
                other,
                node,
                elem_id.clone(),
                &props,
                radius,
                is_root,
                parent_is_hstack,
                is_rtl,
                transition_frame,
                client,
                theme,
                fonts,
                text_inputs,
                bounds_reg,
                opts,
                callbacks,
                is_edit_mode,
                bounds_tracker.into_any_element(),
                wrap_interactive,
            ) {
                return el;
            }
            div()
                .id(elem_id)
                .text_size(px(12.0))
                .text_color(theme.text_secondary)
                .child(other.as_str().to_string())
                .into_any_element()
        }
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
    collect_text_field_specs_inner(
        node,
        scope_id,
        false,
        client,
        theme,
        fonts,
        apply_live_overrides,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
fn collect_text_field_specs_inner(
    node: &RenderNode,
    scope_id: &str,
    inherited_rtl: bool,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    apply_live_overrides: bool,
    out: &mut Vec<TextFieldSyncSpec>,
) {
    if node.kind == "if" {
        if let Some(active) = node.children.first() {
            collect_text_field_specs_inner(
                active,
                scope_id,
                inherited_rtl,
                client,
                theme,
                fonts,
                apply_live_overrides,
                out,
            );
        }
        return;
    }

    if !matches!(
        node.kind.as_str(),
        "text-field" | "text-area" | "password-field"
    ) {
        let needs_effective_dir = apply_live_overrides
            && (!client.live_node_overrides.is_empty()
                || !client.remote_preview.node_overrides.is_empty()
                || !client.live_state_overrides.is_empty()
                || client.preview_node_state.is_some());
        let dir_rtl = if needs_effective_dir {
            let props = node_props(node, client, apply_live_overrides);
            resolve_layout_direction(&props, inherited_rtl)
        } else {
            let raw_dir = node
                .props
                .iter()
                .find(|p| p.name == "layout-direction")
                .map(|p| &p.value);
            match keyword_val(raw_dir)
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
            {
                Some("rtl") => true,
                Some("ltr") => false,
                _ => inherited_rtl,
            }
        };
        for child in &node.children {
            collect_text_field_specs_inner(
                child,
                scope_id,
                dir_rtl,
                client,
                theme,
                fonts,
                apply_live_overrides,
                out,
            );
        }
        return;
    }

    let props = node_props(node, client, apply_live_overrides);
    let is_rtl = resolve_layout_direction(&props, inherited_rtl);

    if matches!(
        node.kind.as_str(),
        "text-field" | "text-area" | "password-field"
    ) {
        let is_area = node.kind == "text-area";
        let is_password = node.kind == "password-field";
        let placeholder = string_val(props.get("placeholder")).unwrap_or_default();
        let bound = state_bind_val(props.get("bind"));
        let on_submit = if is_area {
            None
        } else {
            action_val(props.get("on-submit")).map(|(name, args)| (name.to_string(), args.to_vec()))
        };
        let on_change = action_val(props.get("on-change"))
            .map(|(name, args)| (name.to_string(), args.to_vec()));
        let size_pt = number_val(props.get("size"))
            .unwrap_or(if is_area { 15.0 } else { 16.0 })
            .clamp(6.0, 240.0);
        let rows = number_val(props.get("rows"))
            .unwrap_or(4.0)
            .clamp(1.0, 24.0) as usize;
        let max_length = number_val(props.get("max-length"))
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.floor() as usize);
        let weight =
            RefinelWeight::from_keyword(keyword_val(props.get("weight")), RefinelWeight::Regular);
        let family = fonts.resolve(props.get("font"));
        let italic = bool_val(props.get("italic")).unwrap_or(false);
        let tabular_nums = bool_val(props.get("tabular-nums")).unwrap_or(false);
        let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
        let pad = resolved_padding_edges(&props, 12.0, 10.0);
        let align = match resolve_text_align_for_rtl(keyword_val(props.get("align")), is_rtl) {
            TextAlign::Center => TextHorizontalAlign::Center,
            TextAlign::Right => TextHorizontalAlign::Trailing,
            _ => TextHorizontalAlign::Leading,
        };
        let radius = number_val(props.get("radius")).unwrap_or(0.0);
        let explicit_width = number_val(props.get("width"));
        let has_explicit_width = explicit_width.is_some()
            || percent_val(props.get("width")).is_some()
            || is_fill_val(props.get("width"));
        let intrinsic_content_width = (!has_explicit_width).then(|| {
            default_text_field_content_width(&placeholder, size_pt, (pad.left + pad.right) * 0.5)
        });
        out.push(TextFieldSyncSpec {
            key: format!("tf:{scope_id}:{}", node.id),
            node_id: node.id.clone(),
            is_password,
            source_id: node.source_id.clone().unwrap_or_else(|| node.id.clone()),
            state_name: bound.as_ref().map(|(n, _)| n.clone()),
            on_submit,
            on_change,
            external_value: bound.map(|(_, v)| v).unwrap_or_default(),
            placeholder,
            style: TextInputStyle {
                font_family: family,
                font_weight: weight.to_gpui(),
                font_size: size_pt,
                italic,
                tabular_nums,
                text_color: fg,
                placeholder_color: fg.opacity(0.38),
                selection_bg: theme.accent.opacity(0.28),
                caret_color: theme.accent,
                bg_color: None,
                radius,
                pad_x: (pad.left + pad.right) * 0.5,
                pad_y: (pad.top + pad.bottom) * 0.5,
                pad_top: Some(pad.top),
                pad_right: Some(pad.right),
                pad_bottom: Some(pad.bottom),
                pad_left: Some(pad.left),
                align,
                masked: is_password,
                multiline: is_area,
                enter_inserts_newline: is_area,
                max_lines: if is_area { rows } else { 1 },
                max_length,
                line_height: None,
                intrinsic_content_width,
            },
        });
    }

    for child in &node.children {
        collect_text_field_specs_inner(
            child,
            scope_id,
            is_rtl,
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
    pub node_id: String,
    pub is_password: bool,
    pub source_id: String,
    pub state_name: Option<String>,
    pub on_submit: Option<(String, Vec<RuntimeValue>)>,
    pub on_change: Option<(String, Vec<RuntimeValue>)>,
    pub external_value: String,
    pub placeholder: String,
    pub style: TextInputStyle,
}

const DEFAULT_TEXT_FIELD_WIDTH: f32 = 200.0;
const MAX_DEFAULT_TEXT_FIELD_WIDTH: f32 = 260.0;

/// Computes the preferred inner content width (excluding horizontal padding) for a canvas
/// `text-field` that does not specify an explicit `:width`, so it never collapses to `0px`
/// inside auto-sized `box` / `vstack` / `hstack` containers.
pub(crate) fn default_text_field_content_width(placeholder: &str, size_pt: f32, pad_x: f32) -> f32 {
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

pub(crate) struct IntrinsicWidthSpacer {
    ideal_width: f32,
}

impl IntrinsicWidthSpacer {
    pub(crate) fn new(ideal_width: f32) -> Self {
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

/// Determines whether a non-root flex child should set `flex-shrink: 0` so Taffy never squishes
/// explicit main-axis dimensions (or atomic controls like buttons) when a stack overflows.
pub(crate) fn should_prevent_flex_shrink(
    kind: &str,
    has_explicit_width: bool,
    has_explicit_height: bool,
    parent_is_hstack: bool,
) -> bool {
    if kind == "button" {
        return true;
    }
    if parent_is_hstack {
        has_explicit_width
    } else {
        has_explicit_height
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EdgeInsets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl EdgeInsets {
    pub(crate) fn scaled(self, scale: f32) -> Self {
        Self {
            top: self.top * scale,
            right: self.right * scale,
            bottom: self.bottom * scale,
            left: self.left * scale,
        }
    }

    pub(crate) fn min_side(self) -> f32 {
        self.top.min(self.right).min(self.bottom).min(self.left)
    }
}

/// Resolves 4-sided padding with precedence: specific side > axis (`padding-x`/`padding-y`) > uniform (`padding`) > default.
pub(crate) fn resolved_padding_edges(
    props: &HashMap<String, ResolvedPropValue>,
    default_x: f32,
    default_y: f32,
) -> EdgeInsets {
    let base = number_val(props.get("padding"));
    let px_val = number_val(props.get("padding-x"))
        .or(base)
        .unwrap_or(default_x);
    let py_val = number_val(props.get("padding-y"))
        .or(base)
        .unwrap_or(default_y);
    EdgeInsets {
        top: number_val(props.get("padding-top"))
            .unwrap_or(py_val)
            .max(0.0),
        right: number_val(props.get("padding-right"))
            .unwrap_or(px_val)
            .max(0.0),
        bottom: number_val(props.get("padding-bottom"))
            .unwrap_or(py_val)
            .max(0.0),
        left: number_val(props.get("padding-left"))
            .unwrap_or(px_val)
            .max(0.0),
    }
}

/// Resolves 4-sided margin with precedence: specific side > axis (`margin-x`/`margin-y`) > uniform (`margin`) > 0.
pub(crate) fn resolved_margin_edges(props: &HashMap<String, ResolvedPropValue>) -> EdgeInsets {
    let base = number_val(props.get("margin"));
    let mx_val = number_val(props.get("margin-x")).or(base).unwrap_or(0.0);
    let my_val = number_val(props.get("margin-y")).or(base).unwrap_or(0.0);
    EdgeInsets {
        top: number_val(props.get("margin-top"))
            .unwrap_or(my_val)
            .max(0.0),
        right: number_val(props.get("margin-right"))
            .unwrap_or(mx_val)
            .max(0.0),
        bottom: number_val(props.get("margin-bottom"))
            .unwrap_or(my_val)
            .max(0.0),
        left: number_val(props.get("margin-left"))
            .unwrap_or(mx_val)
            .max(0.0),
    }
}

pub(crate) fn apply_padding_edges(
    d: gpui::Stateful<gpui::Div>,
    edges: EdgeInsets,
) -> gpui::Stateful<gpui::Div> {
    d.pt(px(edges.top))
        .pr(px(edges.right))
        .pb(px(edges.bottom))
        .pl(px(edges.left))
}

pub(crate) fn apply_margin_edges(
    d: gpui::Stateful<gpui::Div>,
    edges: EdgeInsets,
) -> gpui::Stateful<gpui::Div> {
    d.when(edges.top > 0.0, |el| el.mt(px(edges.top)))
        .when(edges.right > 0.0, |el| el.mr(px(edges.right)))
        .when(edges.bottom > 0.0, |el| el.mb(px(edges.bottom)))
        .when(edges.left > 0.0, |el| el.ml(px(edges.left)))
}

pub(crate) fn tabular_nums_features() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".to_string(), 1)]))
}

pub(crate) fn apply_font_style_and_features(mut f: Font, italic: bool, tabular_nums: bool) -> Font {
    if italic {
        f.style = FontStyle::Italic;
    }
    if tabular_nums {
        f.features = tabular_nums_features();
    }
    f
}

pub(crate) fn apply_div_typography_flags(
    mut d: gpui::Stateful<gpui::Div>,
    italic: bool,
    tabular_nums: bool,
) -> gpui::Stateful<gpui::Div> {
    if italic {
        d = d.italic();
    }
    if tabular_nums {
        d.text_style()
            .get_or_insert_with(Default::default)
            .font_features = Some(tabular_nums_features());
    }
    d
}

pub(crate) fn apply_plain_div_typography_flags(
    mut d: gpui::Div,
    italic: bool,
    tabular_nums: bool,
) -> gpui::Div {
    if italic {
        d = d.italic();
    }
    if tabular_nums {
        d.text_style()
            .get_or_insert_with(Default::default)
            .font_features = Some(tabular_nums_features());
    }
    d
}

fn resolved_justify(props: &HashMap<String, ResolvedPropValue>) -> Option<MainAxisJustify> {
    keyword_val(props.get("justify")).and_then(MainAxisJustify::from_keyword)
}

fn resolved_scroll(props: &HashMap<String, ResolvedPropValue>) -> ScrollAxis {
    match props.get("scroll") {
        Some(ResolvedPropValue::Keyword { value }) | Some(ResolvedPropValue::String { value }) => {
            ScrollAxis::from_keyword(value).unwrap_or(ScrollAxis::None)
        }
        Some(ResolvedPropValue::Bool { value: true }) => ScrollAxis::Vertical,
        _ => ScrollAxis::None,
    }
}

fn resolved_container_wrap(props: &HashMap<String, ResolvedPropValue>) -> bool {
    match props.get("wrap") {
        Some(ResolvedPropValue::Bool { value }) => *value,
        Some(ResolvedPropValue::Keyword { value }) | Some(ResolvedPropValue::String { value }) => {
            matches!(
                value
                    .trim()
                    .trim_start_matches(':')
                    .to_ascii_lowercase()
                    .as_str(),
                "wrap"
            )
        }
        _ => false,
    }
}

fn apply_main_axis_justify(
    mut d: gpui::Stateful<gpui::Div>,
    justify: Option<MainAxisJustify>,
    fallback: AxisAlign,
) -> gpui::Stateful<gpui::Div> {
    match justify {
        Some(MainAxisJustify::Start) => d.justify_start(),
        Some(MainAxisJustify::Center) => d.justify_center(),
        Some(MainAxisJustify::End) => d.justify_end(),
        Some(MainAxisJustify::SpaceBetween) => d.justify_between(),
        Some(MainAxisJustify::SpaceAround) => d.justify_around(),
        Some(MainAxisJustify::SpaceEvenly) => {
            d.style().justify_content = Some(gpui::JustifyContent::SpaceEvenly);
            d
        }
        None => match fallback {
            AxisAlign::Start => d.justify_start(),
            AxisAlign::End => d.justify_end(),
            AxisAlign::Center => d.justify_center(),
        },
    }
}

fn apply_container_scroll(
    d: gpui::Stateful<gpui::Div>,
    scroll: ScrollAxis,
    clip: bool,
) -> gpui::Stateful<gpui::Div> {
    match scroll {
        ScrollAxis::Vertical => d.overflow_y_scroll().min_h_0(),
        ScrollAxis::Horizontal => d.overflow_x_scroll().min_w_0(),
        ScrollAxis::Both => d.overflow_scroll().min_w_0().min_h_0(),
        ScrollAxis::None => d.when(clip, |el| el.overflow_hidden()),
    }
}

fn subtree_wants_fill_width(
    children: &[&RenderNode],
    client: &StudioClientState,
    apply_live_overrides: bool,
) -> bool {
    for child in children {
        let props = node_props(child, client, apply_live_overrides);
        if bool_val(props.get("visible")) == Some(false) {
            continue;
        }
        if is_fill_val(props.get("width")) {
            return true;
        }
        let has_fixed_w =
            number_val(props.get("width")).is_some() || percent_val(props.get("width")).is_some();
        if !has_fixed_w
            && matches!(
                child.kind.as_str(),
                "vstack" | "hstack" | "box" | "zstack" | "grid"
            )
        {
            let nested = flatten_transparent_children(&child.children);
            if subtree_wants_fill_width(&nested, client, apply_live_overrides) {
                return true;
            }
        }
    }
    false
}

pub fn opacity_val(val: Option<&ResolvedPropValue>) -> Option<f32> {
    match val? {
        ResolvedPropValue::Number { value } => Some((*value as f32).clamp(0.0, 1.0)),
        ResolvedPropValue::Percent { value } => Some((*value as f32 / 100.0).clamp(0.0, 1.0)),
        _ => None,
    }
}

pub fn scale_val(val: Option<&ResolvedPropValue>) -> f32 {
    match val {
        Some(ResolvedPropValue::Number { value }) => (*value as f32).max(0.0),
        Some(ResolvedPropValue::Percent { value }) => (*value as f32 / 100.0).max(0.0),
        _ => 1.0,
    }
}

pub fn rotate_val(val: Option<&ResolvedPropValue>) -> f32 {
    match val {
        Some(ResolvedPropValue::Number { value }) => *value as f32,
        _ => 0.0,
    }
}

pub fn resolved_line_height(props: &HashMap<String, ResolvedPropValue>, font_size: f32) -> f32 {
    match props.get("line-height") {
        Some(ResolvedPropValue::Number { value }) if *value > 0.0 => *value as f32,
        Some(ResolvedPropValue::Percent { value }) if *value > 0.0 => {
            font_size * (*value as f32 / 100.0)
        }
        _ => (font_size * 1.24).max(16.0),
    }
}

pub fn resolved_corner_radii(
    props: &HashMap<String, ResolvedPropValue>,
    min_radius: f32,
) -> (f32, f32, f32, f32) {
    let base = number_val(props.get("radius")).unwrap_or(0.0).max(0.0);
    let top = number_val(props.get("radius-top")).unwrap_or(base).max(0.0);
    let bottom = number_val(props.get("radius-bottom"))
        .unwrap_or(base)
        .max(0.0);
    let tl = number_val(props.get("radius-top-left"))
        .unwrap_or(top)
        .max(min_radius);
    let tr = number_val(props.get("radius-top-right"))
        .unwrap_or(top)
        .max(min_radius);
    let br = number_val(props.get("radius-bottom-right"))
        .unwrap_or(bottom)
        .max(min_radius);
    let bl = number_val(props.get("radius-bottom-left"))
        .unwrap_or(bottom)
        .max(min_radius);
    (tl, tr, br, bl)
}

pub(crate) fn apply_corner_radii(
    mut d: gpui::Stateful<gpui::Div>,
    radii: (f32, f32, f32, f32),
) -> gpui::Stateful<gpui::Div> {
    let (tl, tr, br, bl) = radii;
    let s = d.style();
    s.corner_radii.top_left = Some(px(tl).into());
    s.corner_radii.top_right = Some(px(tr).into());
    s.corner_radii.bottom_right = Some(px(br).into());
    s.corner_radii.bottom_left = Some(px(bl).into());
    d
}

/// Computes the Plan M8 radial gradient radius (`min(width, height) / 2`).
pub(crate) fn radial_gradient_radius(width: f32, height: f32) -> f32 {
    width.min(height).max(0.0) * 0.5
}

/// Samples a sorted list of `(Hsla, position)` gradient stops at `t` in `[0.0, 1.0]`.
pub(crate) fn sample_gradient_stops(stops: &[(Hsla, f32)], t: f32) -> Hsla {
    sample_gradient_rgba(stops, t)
}

fn node_uses_custom_surface_paint(props: &HashMap<String, ResolvedPropValue>) -> bool {
    let rotate_deg = rotate_val(props.get("rotate"));
    let scale = scale_val(props.get("scale"));
    let multi_stop_grad = matches!(
        props.get("bg"),
        Some(ResolvedPropValue::LinearGradient { stops, .. }) if stops.len() > 2
    );
    rotate_deg.abs() > 0.01 || (scale - 1.0).abs() > 0.005 || multi_stop_grad
}

fn build_rounded_rect_polygon(
    bounds: Bounds<Pixels>,
    radii: (f32, f32, f32, f32),
    scale: f32,
    rotate_deg: f32,
) -> Vec<(f32, f32)> {
    let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
    let w = (f32::from(bounds.size.width) * scale).max(0.0);
    let h = (f32::from(bounds.size.height) * scale).max(0.0);
    let hw = w * 0.5;
    let hh = h * 0.5;
    let max_r = hw.min(hh);
    let tl = (radii.0 * scale).clamp(0.0, max_r);
    let tr = (radii.1 * scale).clamp(0.0, max_r);
    let br = (radii.2 * scale).clamp(0.0, max_r);
    let bl = (radii.3 * scale).clamp(0.0, max_r);

    let (sin_r, cos_r) = rotate_deg.to_radians().sin_cos();
    let transform = |dx: f32, dy: f32| -> (f32, f32) {
        (cx + dx * cos_r - dy * sin_r, cy + dx * sin_r + dy * cos_r)
    };

    let mut pts = Vec::with_capacity(32);
    let mut push_arc = |acx: f32, acy: f32, r: f32, start_a: f32, end_a: f32| {
        if r <= 0.25 {
            pts.push(transform(acx, acy));
            return;
        }
        const STEPS: usize = 6;
        for i in 0..=STEPS {
            let t = i as f32 / STEPS as f32;
            let a = start_a + (end_a - start_a) * t;
            pts.push(transform(acx + r * a.cos(), acy + r * a.sin()));
        }
    };
    // Top-right, bottom-right, bottom-left, top-left (clockwise in screen coords)
    push_arc(hw - tr, -hh + tr, tr, -PI * 0.5, 0.0);
    push_arc(hw - br, hh - br, br, 0.0, PI * 0.5);
    push_arc(-hw + bl, hh - bl, bl, PI * 0.5, PI);
    push_arc(-hw + tl, -hh + tl, tl, PI, PI * 1.5);
    pts
}

fn clip_polygon_half_plane(
    poly: &[(f32, f32)],
    nx: f32,
    ny: f32,
    min_dot: f32,
    keep_greater: bool,
) -> Vec<(f32, f32)> {
    if poly.is_empty() {
        return Vec::new();
    }
    let inside = |p: (f32, f32)| -> bool {
        let d = p.0 * nx + p.1 * ny;
        if keep_greater {
            d >= min_dot - 1e-4
        } else {
            d <= min_dot + 1e-4
        }
    };
    let mut out = Vec::with_capacity(poly.len() + 2);
    let mut prev = *poly.last().unwrap();
    let mut prev_in = inside(prev);
    for &curr in poly {
        let curr_in = inside(curr);
        if curr_in != prev_in {
            let d0 = prev.0 * nx + prev.1 * ny;
            let d1 = curr.0 * nx + curr.1 * ny;
            let denom = d1 - d0;
            if denom.abs() > 1e-6 {
                let t = ((min_dot - d0) / denom).clamp(0.0, 1.0);
                out.push((
                    prev.0 + (curr.0 - prev.0) * t,
                    prev.1 + (curr.1 - prev.1) * t,
                ));
            }
        }
        if curr_in {
            out.push(curr);
        }
        prev = curr;
        prev_in = curr_in;
    }
    out
}

fn sample_gradient_rgba(stops: &[(Hsla, f32)], t: f32) -> Hsla {
    if stops.is_empty() {
        return gpui::transparent_black();
    }
    let t = t.clamp(0.0, 1.0);
    if t <= stops[0].1 || stops.len() == 1 {
        return stops[0].0;
    }
    let last = stops.len() - 1;
    if t >= stops[last].1 {
        return stops[last].0;
    }
    for pair in stops.windows(2) {
        let (c0, p0) = pair[0];
        let (c1, p1) = pair[1];
        if t <= p1 {
            let span = (p1 - p0).max(1e-5);
            let frac = ((t - p0) / span).clamp(0.0, 1.0);
            let r0: gpui::Rgba = c0.into();
            let r1: gpui::Rgba = c1.into();
            let blended = gpui::Rgba {
                r: r0.r + (r1.r - r0.r) * frac,
                g: r0.g + (r1.g - r0.g) * frac,
                b: r0.b + (r1.b - r0.b) * frac,
                a: r0.a + (r1.a - r0.a) * frac,
            };
            return blended.into();
        }
    }
    stops[last].0
}

fn paint_polygon_fill(window: &mut Window, poly: &[(f32, f32)], color: Hsla) {
    if poly.len() < 3 {
        return;
    }
    let mut b = PathBuilder::fill();
    b.move_to(point(px(poly[0].0), px(poly[0].1)));
    for &(x, y) in &poly[1..] {
        b.line_to(point(px(x), px(y)));
    }
    b.close();
    if let Ok(path) = b.build() {
        window.paint_path(path, color);
    }
}

fn paint_multi_stop_gradient_in_polygon(
    window: &mut Window,
    poly: &[(f32, f32)],
    angle_deg: f32,
    stops: &[(Hsla, f32)],
) {
    if poly.len() < 3 || stops.is_empty() {
        return;
    }
    if stops.len() == 1 {
        paint_polygon_fill(window, poly, stops[0].0);
        return;
    }
    let rad = angle_deg.to_radians();
    let nx = rad.sin();
    let ny = -rad.cos();
    let mut min_d = f32::INFINITY;
    let mut max_d = f32::NEG_INFINITY;
    for &(x, y) in poly {
        let d = x * nx + y * ny;
        min_d = min_d.min(d);
        max_d = max_d.max(d);
    }
    let span = max_d - min_d;
    if span <= 0.5 {
        paint_polygon_fill(window, poly, stops[0].0);
        return;
    }
    const BANDS: usize = 48;
    let overlap = (span / BANDS as f32) * 0.08 + 0.35;
    for i in 0..BANDS {
        let t0 = i as f32 / BANDS as f32;
        let t1 = (i + 1) as f32 / BANDS as f32;
        let d0 = min_d + span * t0 - if i > 0 { overlap } else { 0.0 };
        let d1 = min_d + span * t1 + if i + 1 < BANDS { overlap } else { 0.0 };
        let clipped_lo = clip_polygon_half_plane(poly, nx, ny, d0, true);
        let slab = clip_polygon_half_plane(&clipped_lo, nx, ny, d1, false);
        if slab.len() >= 3 {
            let col = sample_gradient_rgba(stops, (t0 + t1) * 0.5);
            paint_polygon_fill(window, &slab, col);
        }
    }
}

pub(crate) fn paint_multi_stop_gradient_in_polygon_pub(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radii: (f32, f32, f32, f32),
    angle_deg: f32,
    stops: &[(Hsla, f32)],
) {
    let poly = build_rounded_rect_polygon(bounds, radii, 1.0, 0.0);
    paint_multi_stop_gradient_in_polygon(window, &poly, angle_deg, stops);
}

fn resolved_radial_stops(
    props: &HashMap<String, ResolvedPropValue>,
    theme: &ResolvedTheme,
) -> Option<Vec<(Hsla, f32)>> {
    let ResolvedPropValue::RadialGradient { stops } = props.get("bg")? else {
        return None;
    };
    if stops.len() < 2 {
        return None;
    }
    let mut out: Vec<(Hsla, f32)> = stops
        .iter()
        .map(|s| {
            let hex = if theme.is_dark { &s.dark } else { &s.light };
            let c = theme::parse_hex_hsla(hex).unwrap_or_else(gpui::transparent_black);
            (c, (s.position as f32).clamp(0.0, 1.0))
        })
        .collect();
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    Some(out)
}

pub(crate) fn apply_background_fill_with_rotation(
    mut d: gpui::Stateful<gpui::Div>,
    props: &HashMap<String, ResolvedPropValue>,
    rotate_deg: f32,
    theme: &ResolvedTheme,
) -> gpui::Stateful<gpui::Div> {
    if node_uses_custom_surface_paint(props) || rotate_deg.abs() > 0.01 {
        // Painted via transformed/multi-stop canvas layer in `apply_backdrop_and_border_with_rotation`.
        return d;
    }
    match props.get("bg") {
        Some(ResolvedPropValue::LinearGradient { angle, stops }) if stops.len() == 2 => {
            let first = &stops[0];
            let last = &stops[1];
            let c0 = theme::parse_hex_hsla(if theme.is_dark {
                &first.dark
            } else {
                &first.light
            })
            .unwrap_or_else(gpui::transparent_black);
            let c1 = theme::parse_hex_hsla(if theme.is_dark {
                &last.dark
            } else {
                &last.light
            })
            .unwrap_or_else(gpui::transparent_black);
            d = d.bg(linear_gradient(
                *angle as f32,
                linear_color_stop(c0, first.position as f32),
                linear_color_stop(c1, last.position as f32),
            ));
        }
        Some(ResolvedPropValue::RadialGradient { .. }) => {
            // Painted via concentric multi-ring canvas layer in `apply_backdrop_and_border_with_rotation`.
        }
        _ => {
            if let Some(bg) = color_val(props.get("bg"), theme) {
                d = d.bg(bg);
            }
        }
    }
    d
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DecorationOverlayLayer {
    RadialGradient,
    RotatedFillAndBorder,
    BackdropBlur,
    PartialCircularBorder,
    StyledBorder,
}

fn resolved_border_widths(props: &HashMap<String, ResolvedPropValue>) -> (f32, f32, f32, f32) {
    let base = number_val(props.get("border")).unwrap_or(0.0).max(0.0);
    let top = number_val(props.get("border-top")).unwrap_or(base).max(0.0);
    let right = number_val(props.get("border-right"))
        .unwrap_or(base)
        .max(0.0);
    let bottom = number_val(props.get("border-bottom"))
        .unwrap_or(base)
        .max(0.0);
    let left = number_val(props.get("border-left"))
        .unwrap_or(base)
        .max(0.0);
    (top, right, bottom, left)
}

fn has_styled_border_overlay(props: &HashMap<String, ResolvedPropValue>) -> bool {
    let (top, right, bottom, left) = resolved_border_widths(props);
    (top > 0.0 || right > 0.0 || bottom > 0.0 || left > 0.0) && border_style_val(props) != "solid"
}

fn rotated_fill_color(
    props: &HashMap<String, ResolvedPropValue>,
    theme: &ResolvedTheme,
) -> Option<Hsla> {
    match props.get("bg") {
        Some(ResolvedPropValue::LinearGradient { stops, .. })
        | Some(ResolvedPropValue::RadialGradient { stops })
            if !stops.is_empty() =>
        {
            let s0 = &stops[0];
            theme::parse_hex_hsla(if theme.is_dark { &s0.dark } else { &s0.light })
        }
        other => color_val(other, theme),
    }
}

fn is_circular_border_candidate(
    props: &HashMap<String, ResolvedPropValue>,
    radii: (f32, f32, f32, f32),
) -> bool {
    let min_r = radii.0.min(radii.1).min(radii.2).min(radii.3);
    if min_r <= 0.0 {
        return false;
    }
    if let (Some(w), Some(h)) = (
        number_val(props.get("width")),
        number_val(props.get("height")),
    ) {
        let min_dim = w.min(h);
        min_dim > 0.0 && min_r >= min_dim * 0.45
    } else {
        min_r >= 100.0
    }
}

fn has_partial_circular_solid_border(
    props: &HashMap<String, ResolvedPropValue>,
    radii: (f32, f32, f32, f32),
) -> bool {
    if border_style_val(props) != "solid" || !is_circular_border_candidate(props, radii) {
        return false;
    }
    let (top, right, bottom, left) = resolved_border_widths(props);
    let has_any = top > 0.0 || right > 0.0 || bottom > 0.0 || left > 0.0;
    let uniform = (top - right).abs() < 0.01
        && (top - bottom).abs() < 0.01
        && (top - left).abs() < 0.01
        && top > 0.0;
    has_any && !uniform
}

pub(crate) fn circular_border_arc_segments(widths: (f32, f32, f32, f32)) -> Vec<(f32, f32, f32)> {
    let (top, right, bottom, left) = widths;
    let uniform = (top - right).abs() < 0.01
        && (top - bottom).abs() < 0.01
        && (top - left).abs() < 0.01
        && top > 0.0;
    if uniform {
        return vec![(top, 0.0, std::f32::consts::TAU)];
    }
    let sides = [
        (top, -3.0 * PI * 0.25, -PI * 0.25),
        (right, -PI * 0.25, PI * 0.25),
        (bottom, PI * 0.25, 3.0 * PI * 0.25),
        (left, 3.0 * PI * 0.25, 5.0 * PI * 0.25),
    ];
    let mut segments: Vec<(f32, f32, f32)> = Vec::with_capacity(4);
    for (stroke_w, start, end) in sides {
        if stroke_w <= 0.0 {
            continue;
        }
        if let Some(prev) = segments.last_mut()
            && (prev.0 - stroke_w).abs() < 0.01
            && (prev.2 - start).abs() < 0.01
        {
            prev.2 = end;
        } else {
            segments.push((stroke_w, start, end));
        }
    }
    // Wrap-around merge when left connects back to top.
    if segments.len() >= 2
        && (segments[0].0 - segments.last().unwrap().0).abs() < 0.01
        && ((segments.last().unwrap().2 - std::f32::consts::TAU) - segments[0].1).abs() < 0.01
    {
        let last = segments.pop().unwrap();
        segments[0].1 = last.1 - std::f32::consts::TAU;
    }
    segments
}

fn paint_circular_border_arcs(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    widths: (f32, f32, f32, f32),
    rotate_rad: f32,
    border_color: Hsla,
) {
    use crate::canvas_controls::{ArcStroke, paint_arc_stroke};
    let (top, right, bottom, left) = widths;
    let max_stroke = top.max(right).max(bottom).max(left);
    if max_stroke <= 0.0 {
        return;
    }
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    let cx = f32::from(bounds.origin.x) + bw * 0.5;
    let cy = f32::from(bounds.origin.y) + bh * 0.5;
    let radius = (bw.min(bh) * 0.5 - max_stroke * 0.5).max(1.0);
    for (stroke_w, start, end) in circular_border_arc_segments(widths) {
        let span = (end - start).abs();
        let steps = ((span / (PI * 0.5)) * 18.0).round().clamp(12.0, 48.0) as usize;
        paint_arc_stroke(
            window,
            ArcStroke {
                cx,
                cy,
                radius,
                start: start + rotate_rad,
                end: end + rotate_rad,
                stroke_w,
                color: border_color,
                steps,
            },
        );
    }
}

/// Returns the deterministic paint order of `.absolute().inset_0()` decoration canvas layers
/// for a node. Backdrop layers (radial gradient, backdrop blur) always precede styled
/// dashed/dotted borders so borders remain visible above opaque radial-gradient fills.
pub(crate) fn decoration_overlay_order(
    props: &HashMap<String, ResolvedPropValue>,
    rotate_deg: f32,
    theme: &ResolvedTheme,
) -> Vec<DecorationOverlayLayer> {
    let mut layers = Vec::new();
    let radii = resolved_corner_radii(props, 0.0);
    if rotate_deg.abs() <= 0.01 && resolved_radial_stops(props, theme).is_some() {
        layers.push(DecorationOverlayLayer::RadialGradient);
    }
    if rotate_deg.abs() > 0.01 {
        let fill_color = rotated_fill_color(props, theme);
        let (top, right, bottom, left) = resolved_border_widths(props);
        if fill_color.is_some() || top > 0.0 || right > 0.0 || bottom > 0.0 || left > 0.0 {
            layers.push(DecorationOverlayLayer::RotatedFillAndBorder);
        }
    }
    if number_val(props.get("backdrop-blur")).unwrap_or(0.0) > 0.0 {
        layers.push(DecorationOverlayLayer::BackdropBlur);
    }
    if rotate_deg.abs() <= 0.01 && has_partial_circular_solid_border(props, radii) {
        layers.push(DecorationOverlayLayer::PartialCircularBorder);
    }
    if rotate_deg.abs() <= 0.01 && has_styled_border_overlay(props) {
        layers.push(DecorationOverlayLayer::StyledBorder);
    }
    layers
}

pub(crate) fn apply_backdrop_and_border_with_rotation(
    mut d: gpui::Stateful<gpui::Div>,
    props: &HashMap<String, ResolvedPropValue>,
    radii: (f32, f32, f32, f32),
    rotate_deg: f32,
    theme: &ResolvedTheme,
) -> gpui::Stateful<gpui::Div> {
    let scale = scale_val(props.get("scale"));
    let eff_rotate = if rotate_deg.abs() > 0.01 {
        rotate_deg
    } else {
        rotate_val(props.get("rotate"))
    };
    let is_transformed = eff_rotate.abs() > 0.01 || (scale - 1.0).abs() > 0.005;
    let grad_data: Option<(f32, Vec<(Hsla, f32)>)> = match props.get("bg") {
        Some(ResolvedPropValue::LinearGradient { angle, stops }) if stops.len() >= 2 => {
            let mut resolved: Vec<(Hsla, f32)> = stops
                .iter()
                .map(|s| {
                    let c = theme::parse_hex_hsla(if theme.is_dark { &s.dark } else { &s.light })
                        .unwrap_or_else(gpui::transparent_black);
                    (c, (s.position as f32).clamp(0.0, 1.0))
                })
                .collect();
            resolved.sort_by(|a, b| a.1.total_cmp(&b.1));
            Some((*angle as f32, resolved))
        }
        _ => None,
    };
    let needs_custom_linear_bg = (is_transformed
        && !matches!(
            props.get("bg"),
            Some(ResolvedPropValue::RadialGradient { .. })
        ))
        || grad_data.as_ref().is_some_and(|(_, s)| s.len() > 2);

    d = apply_solid_border_if_needed(d, props, eff_rotate, theme);

    if needs_custom_linear_bg {
        let solid_bg = if grad_data.is_none()
            && !matches!(
                props.get("bg"),
                Some(ResolvedPropValue::RadialGradient { .. })
            ) {
            color_val(props.get("bg"), theme)
        } else {
            None
        };
        let (b_top, b_right, b_bottom, b_left) = resolved_border_widths(props);
        let has_border =
            is_transformed && (b_top > 0.0 || b_right > 0.0 || b_bottom > 0.0 || b_left > 0.0);
        let border_color =
            color_val(props.get("border-color"), theme).unwrap_or(theme.text_primary);
        if grad_data.is_some() || solid_bg.is_some() || has_border {
            d = d.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let poly = build_rounded_rect_polygon(bounds, radii, scale, eff_rotate);
                        if let Some((angle, ref stops)) = grad_data {
                            paint_multi_stop_gradient_in_polygon(
                                window,
                                &poly,
                                angle + eff_rotate,
                                stops,
                            );
                        } else if let Some(bg) = solid_bg {
                            paint_polygon_fill(window, &poly, bg);
                        }
                        if has_border {
                            let min_r = radii.0.min(radii.1).min(radii.2).min(radii.3);
                            let bw = f32::from(bounds.size.width);
                            let bh = f32::from(bounds.size.height);
                            let is_circle = min_r > 0.0 && min_r >= bw.min(bh) * 0.45;
                            if is_circle {
                                paint_circular_border_arcs(
                                    window,
                                    bounds,
                                    (b_top, b_right, b_bottom, b_left),
                                    eff_rotate.to_radians(),
                                    border_color,
                                );
                                return;
                            }
                            let uniform = (b_top - b_right).abs() < 0.05
                                && (b_top - b_bottom).abs() < 0.05
                                && (b_top - b_left).abs() < 0.05;
                            if uniform && b_top > 0.0 {
                                let mut b = PathBuilder::stroke(px(b_top * scale));
                                b.move_to(point(px(poly[0].0), px(poly[0].1)));
                                for &(x, y) in &poly[1..] {
                                    b.line_to(point(px(x), px(y)));
                                }
                                b.close();
                                if let Ok(path) = b.build() {
                                    window.paint_path(path, border_color);
                                }
                            } else {
                                let cx = f32::from(bounds.origin.x) + bw * 0.5;
                                let cy = f32::from(bounds.origin.y) + bh * 0.5;
                                let hw = bw * scale * 0.5;
                                let hh = bh * scale * 0.5;
                                let (sin_r, cos_r) = eff_rotate.to_radians().sin_cos();
                                let rp = |dx: f32, dy: f32| {
                                    point(
                                        px(cx + dx * cos_r - dy * sin_r),
                                        px(cy + dx * sin_r + dy * cos_r),
                                    )
                                };
                                let edges = [
                                    (b_top, rp(-hw, -hh), rp(hw, -hh)),
                                    (b_right, rp(hw, -hh), rp(hw, hh)),
                                    (b_bottom, rp(hw, hh), rp(-hw, hh)),
                                    (b_left, rp(-hw, hh), rp(-hw, -hh)),
                                ];
                                for (edge_w, p0, p1) in edges {
                                    if edge_w > 0.0 {
                                        let mut b = PathBuilder::stroke(px(edge_w * scale));
                                        b.move_to(p0);
                                        b.line_to(p1);
                                        if let Ok(path) = b.build() {
                                            window.paint_path(path, border_color);
                                        }
                                    }
                                }
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
    }

    for layer in decoration_overlay_order(props, eff_rotate, theme) {
        match layer {
            DecorationOverlayLayer::RadialGradient => {
                if let Some(stops) = resolved_radial_stops(props, theme) {
                    let (tl, tr, br, bl) = radii;
                    d = d.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let bw = f32::from(bounds.size.width) * scale;
                                let bh = f32::from(bounds.size.height) * scale;
                                if bw <= 0.5 || bh <= 0.5 {
                                    return;
                                }
                                let cx =
                                    f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                                let cy = f32::from(bounds.origin.y)
                                    + f32::from(bounds.size.height) * 0.5;
                                let scaled_bounds = Bounds::new(
                                    point(px(cx - bw * 0.5), px(cy - bh * 0.5)),
                                    size(px(bw), px(bh)),
                                );
                                let outer_color = sample_gradient_stops(&stops, 1.0);
                                let mut base_q = fill(scaled_bounds, outer_color);
                                base_q.corner_radii = Corners {
                                    top_left: px(tl * scale),
                                    top_right: px(tr * scale),
                                    bottom_right: px(br * scale),
                                    bottom_left: px(bl * scale),
                                };
                                window.paint_quad(base_q);

                                let radius = radial_gradient_radius(bw, bh);
                                if radius <= 0.5 {
                                    return;
                                }
                                const RINGS: usize = 24;
                                for step in (1..=RINGS).rev() {
                                    let t = (step as f32 - 0.5) / RINGS as f32;
                                    let r = radius * (step as f32 / RINGS as f32);
                                    let color = sample_gradient_stops(&stops, t);
                                    let circle_bounds = Bounds::new(
                                        point(px(cx - r), px(cy - r)),
                                        size(px(r * 2.0), px(r * 2.0)),
                                    );
                                    let mut q = fill(circle_bounds, color);
                                    q.corner_radii = Corners::all(px(r));
                                    window.paint_quad(q);
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    );
                }
            }
            DecorationOverlayLayer::RotatedFillAndBorder => {
                // Already handled by `needs_custom_linear_bg` above when linear/solid.
            }
            DecorationOverlayLayer::BackdropBlur => {
                let backdrop_blur = number_val(props.get("backdrop-blur")).unwrap_or(0.0);
                if backdrop_blur > 0.0 {
                    let strength = (backdrop_blur / 24.0).clamp(0.15, 1.0);
                    let glass_tint = if theme.is_dark {
                        hsla(220.0 / 360.0, 0.22, 0.72, 0.12 + 0.14 * strength)
                    } else {
                        hsla(0.0, 0.0, 1.0, 0.32 + 0.24 * strength)
                    };
                    let top_sheen = if theme.is_dark {
                        hsla(0.0, 0.0, 1.0, 0.16 * strength)
                    } else {
                        hsla(0.0, 0.0, 1.0, 0.55 * strength)
                    };
                    let (tl, tr, br, bl) = radii;
                    d = d.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                if is_transformed {
                                    let poly = build_rounded_rect_polygon(
                                        bounds, radii, scale, eff_rotate,
                                    );
                                    paint_multi_stop_gradient_in_polygon(
                                        window,
                                        &poly,
                                        180.0 + eff_rotate,
                                        &[(top_sheen, 0.0), (glass_tint, 0.35), (glass_tint, 1.0)],
                                    );
                                } else {
                                    let mut q = fill(
                                        bounds,
                                        linear_gradient(
                                            180.0,
                                            linear_color_stop(top_sheen, 0.0),
                                            linear_color_stop(glass_tint, 0.35),
                                        ),
                                    );
                                    q.corner_radii = Corners {
                                        top_left: px(tl),
                                        top_right: px(tr),
                                        bottom_right: px(br),
                                        bottom_left: px(bl),
                                    };
                                    window.paint_quad(q);
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    );
                }
            }
            DecorationOverlayLayer::PartialCircularBorder => {
                if !is_transformed {
                    let widths = resolved_border_widths(props);
                    let border_color =
                        color_val(props.get("border-color"), theme).unwrap_or(theme.text_primary);
                    d = d.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                paint_circular_border_arcs(
                                    window,
                                    bounds,
                                    widths,
                                    0.0,
                                    border_color,
                                );
                            },
                        )
                        .absolute()
                        .inset_0(),
                    );
                }
            }
            DecorationOverlayLayer::StyledBorder => {
                d = append_styled_border_canvas(d, props, theme);
            }
        }
    }

    let blur_r = number_val(props.get("blur")).unwrap_or(0.0).max(0.0);
    if blur_r > 0.0 && props.contains_key("bg") {
        let frost_alpha = (blur_r / 28.0).clamp(0.08, 0.34);
        let veil = color_val(props.get("bg"), theme)
            .map(|c| c.opacity(frost_alpha))
            .unwrap_or_else(|| {
                if theme.is_dark {
                    hsla(0.0, 0.0, 1.0, frost_alpha * 0.5)
                } else {
                    hsla(0.0, 0.0, 1.0, frost_alpha)
                }
            });
        d = d.child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let poly = build_rounded_rect_polygon(bounds, radii, scale, eff_rotate);
                    paint_polygon_fill(window, &poly, veil);
                },
            )
            .absolute()
            .inset_0(),
        );
    }
    d
}

#[allow(clippy::too_many_arguments)]
fn apply_size_and_bg(
    mut d: gpui::Stateful<gpui::Div>,
    kind: &str,
    props: &HashMap<String, ResolvedPropValue>,
    is_root: bool,
    parent_is_hstack: bool,
    scale: f32,
    rotate_deg: f32,
    theme: &ResolvedTheme,
) -> gpui::Stateful<gpui::Div> {
    let margin = resolved_margin_edges(props);
    d = apply_margin_edges(d, margin);
    if is_root {
        d = d.w_full().min_h_full().flex_shrink_0();
    } else {
        let explicit_w = number_val(props.get("width"));
        let explicit_h = number_val(props.get("height"));
        let width_percent = percent_val(props.get("width"));
        let height_percent = percent_val(props.get("height"));
        let width_fill = is_fill_val(props.get("width"));
        let height_fill = is_fill_val(props.get("height"));
        let flex_weight = flex_val(props);
        if let Some(weight) = flex_weight {
            d = apply_flex_prop(d, weight, parent_is_hstack);
        }
        if !(parent_is_hstack && flex_weight.is_some()) {
            if width_fill {
                if parent_is_hstack {
                    d = d.flex_1().min_w_0();
                } else {
                    d = d.w_full().min_w_0();
                }
            } else if let Some(pct) = width_percent {
                d = d.w(relative(pct / 100.0)).min_w_0();
            } else if let Some(w) = explicit_w {
                d = d.w(px(w * scale));
            }
        }
        if !(!parent_is_hstack && flex_weight.is_some()) {
            if height_fill {
                if parent_is_hstack {
                    d = d.h_full();
                } else {
                    d = d.flex_1().min_h_0();
                }
            } else if let Some(pct) = height_percent {
                d = d.h(relative(pct / 100.0)).min_h_0();
            } else if let Some(h) = explicit_h {
                d = d.h(px(h * scale));
            }
        }
        let main_axis_fill = flex_weight.is_some()
            || if parent_is_hstack {
                width_fill
            } else {
                height_fill
            };
        if !main_axis_fill
            && should_prevent_flex_shrink(
                kind,
                explicit_w.is_some() || width_percent.is_some(),
                explicit_h.is_some() || height_percent.is_some(),
                parent_is_hstack,
            )
        {
            d = d.flex_shrink_0();
        }
        d = apply_size_constraints(d, props, is_root);
    }
    d = apply_background_fill_with_rotation(d, props, rotate_deg, theme);
    apply_element_shadow(d, props, theme)
}

pub(crate) fn aspect_ratio_val(val: Option<&ResolvedPropValue>) -> Option<f32> {
    match val {
        Some(ResolvedPropValue::Number { value }) if value.is_finite() && *value > 0.0 => {
            Some(*value as f32)
        }
        Some(ResolvedPropValue::String { value }) => {
            refinel_core::parse_aspect_ratio_str(value).map(|r| r as f32)
        }
        _ => None,
    }
}

pub(crate) fn apply_size_constraints(
    mut d: gpui::Stateful<gpui::Div>,
    props: &HashMap<String, ResolvedPropValue>,
    is_root: bool,
) -> gpui::Stateful<gpui::Div> {
    if is_root {
        return d;
    }
    if let Some(pct) = percent_val(props.get("min-width")) {
        d = d.min_w(relative(pct / 100.0));
    } else if let Some(w) = number_val(props.get("min-width")) {
        d = d.min_w(px(w));
    }
    if let Some(pct) = percent_val(props.get("max-width")) {
        d = d.max_w(relative(pct / 100.0));
    } else if let Some(w) = number_val(props.get("max-width")) {
        d = d.max_w(px(w));
    }
    if let Some(pct) = percent_val(props.get("min-height")) {
        d = d.min_h(relative(pct / 100.0));
    } else if let Some(h) = number_val(props.get("min-height")) {
        d = d.min_h(px(h));
    }
    if let Some(pct) = percent_val(props.get("max-height")) {
        d = d.max_h(relative(pct / 100.0));
    } else if let Some(h) = number_val(props.get("max-height")) {
        d = d.max_h(px(h));
    }
    if let Some(ratio) = aspect_ratio_val(props.get("aspect-ratio")) {
        d.style().aspect_ratio = Some(ratio);
    }
    d
}

/// Resolves drop shadows for a node. When ANY structured shadow prop (`:shadow-color`,
/// `:shadow-x`, `:shadow-y`, `:shadow-blur`) is set, legacy `:shadow` is suppressed and
/// replaced by the structured drop shadow (Plan m5).
pub(crate) fn resolve_element_shadows(
    props: &HashMap<String, ResolvedPropValue>,
    theme: &ResolvedTheme,
) -> Vec<BoxShadow> {
    let mut shadows = Vec::new();
    let has_structured = props.contains_key("shadow-color")
        || props.contains_key("shadow-x")
        || props.contains_key("shadow-y")
        || props.contains_key("shadow-blur")
        || props.contains_key("shadow-spread");
    if has_structured {
        let color = color_val(props.get("shadow-color"), theme).unwrap_or_else(|| {
            let alpha = number_val(props.get("shadow"))
                .map(|s| refinel_core::shadow_alpha(f64::from(s)) as f32)
                .filter(|a| *a > 0.0)
                .unwrap_or(0.20);
            hsla(0.0, 0.0, 0.0, alpha)
        });
        let offset_x = number_val(props.get("shadow-x"))
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        let offset_y = number_val(props.get("shadow-y"))
            .filter(|v| v.is_finite())
            .unwrap_or(refinel_core::SHADOW_OFFSET_Y as f32);
        let blur_radius = number_val(props.get("shadow-blur"))
            .filter(|v| v.is_finite())
            .unwrap_or(refinel_core::SHADOW_BLUR_RADIUS as f32)
            .max(0.0);
        let spread_radius = number_val(props.get("shadow-spread"))
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        shadows.push(BoxShadow {
            color,
            offset: point(px(offset_x), px(offset_y)),
            blur_radius: px(blur_radius),
            spread_radius: px(spread_radius),
        });
    } else if let Some(strength) = number_val(props.get("shadow")) {
        let alpha = refinel_core::shadow_alpha(f64::from(strength)) as f32;
        if alpha > 0.0 {
            shadows.push(BoxShadow {
                color: hsla(0.0, 0.0, 0.0, alpha),
                offset: point(px(0.0), px(refinel_core::SHADOW_OFFSET_Y as f32)),
                blur_radius: px(refinel_core::SHADOW_BLUR_RADIUS as f32),
                spread_radius: px(0.0),
            });
        }
    }
    if let Some(blur_r) = number_val(props.get("blur"))
        && blur_r > 0.0
    {
        let tint = match props.get("bg") {
            Some(ResolvedPropValue::Color { light, .. }) => theme::parse_hex_hsla(light)
                .map(|c| c.opacity((blur_r / 22.0).clamp(0.18, 0.45)))
                .unwrap_or_else(|| hsla(0.0, 0.0, 0.5, 0.14)),
            Some(ResolvedPropValue::LinearGradient { stops, .. }) if !stops.is_empty() => {
                theme::parse_hex_hsla(&stops[0].light)
                    .map(|c| c.opacity((blur_r / 22.0).clamp(0.18, 0.45)))
                    .unwrap_or_else(|| hsla(0.0, 0.0, 0.5, 0.14))
            }
            _ => hsla(0.0, 0.0, 0.5, (blur_r / 32.0).clamp(0.06, 0.18)),
        };
        shadows.push(BoxShadow {
            color: tint,
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(blur_r * 1.8),
            spread_radius: px(blur_r * 0.2),
        });
    }
    shadows
}

pub(crate) fn apply_element_shadow(
    mut d: gpui::Stateful<gpui::Div>,
    props: &HashMap<String, ResolvedPropValue>,
    theme: &ResolvedTheme,
) -> gpui::Stateful<gpui::Div> {
    let shadows = resolve_element_shadows(props, theme);
    if !shadows.is_empty() {
        d = d.shadow(shadows);
    }
    d
}

pub(crate) fn border_style_val(props: &HashMap<String, ResolvedPropValue>) -> &'static str {
    match keyword_val(props.get("border-style"))
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("dashed") => "dashed",
        Some("dotted") => "dotted",
        _ => "solid",
    }
}

fn paint_dotted_rounded_rect(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius: f32,
    stroke_w: f32,
    gap: f32,
    color: Hsla,
) {
    let segs = build_dashed_rounded_rect_segments(bounds, radius, stroke_w.max(1.0), gap);
    let dot_r = (stroke_w * 0.5).max(0.75);
    for seg in segs {
        if let Some(&(x, y)) = seg.first() {
            let mut q = fill(
                Bounds::new(
                    point(px(x - dot_r), px(y - dot_r)),
                    size(px(dot_r * 2.0), px(dot_r * 2.0)),
                ),
                color,
            );
            q.corner_radii = Corners::all(px(dot_r));
            window.paint_quad(q);
        }
    }
}

fn paint_styled_line(
    window: &mut Window,
    p0: (f32, f32),
    p1: (f32, f32),
    stroke_w: f32,
    dotted: bool,
    color: Hsla,
) {
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let len = dx.hypot(dy);
    if len < 0.5 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    if dotted {
        let gap = (stroke_w * 2.5).max(4.0);
        let step = stroke_w + gap;
        let dot_r = (stroke_w * 0.5).max(0.75);
        let mut s = dot_r;
        while s <= len - dot_r * 0.5 {
            let x = p0.0 + ux * s;
            let y = p0.1 + uy * s;
            let mut q = fill(
                Bounds::new(
                    point(px(x - dot_r), px(y - dot_r)),
                    size(px(dot_r * 2.0), px(dot_r * 2.0)),
                ),
                color,
            );
            q.corner_radii = Corners::all(px(dot_r));
            window.paint_quad(q);
            s += step;
        }
    } else {
        let dash = (stroke_w * 4.0).max(6.0);
        let gap = (stroke_w * 3.0).max(4.0);
        let period = dash + gap;
        let mut s = 0.0_f32;
        while s < len {
            let s_end = (s + dash).min(len);
            let mut b = PathBuilder::stroke(px(stroke_w));
            b.move_to(point(px(p0.0 + ux * s), px(p0.1 + uy * s)));
            b.line_to(point(px(p0.0 + ux * s_end), px(p0.1 + uy * s_end)));
            if let Ok(path) = b.build() {
                window.paint_path(path, color);
            }
            s += period;
        }
    }
}

fn gpui_border_layout_widths(
    props: &HashMap<String, ResolvedPropValue>,
    radii: (f32, f32, f32, f32),
) -> (f32, f32, f32, f32) {
    if border_style_val(props) != "solid" || has_partial_circular_solid_border(props, radii) {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let (top, right, bottom, left) = resolved_border_widths(props);
    if top <= 0.0 && right <= 0.0 && bottom <= 0.0 && left <= 0.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    (top, right, bottom, left)
}

fn expand_bounds_by_border(
    bounds: Bounds<Pixels>,
    borders: (f32, f32, f32, f32),
) -> Bounds<Pixels> {
    let (top, right, bottom, left) = borders;
    if top <= 0.0 && right <= 0.0 && bottom <= 0.0 && left <= 0.0 {
        return bounds;
    }
    Bounds::new(
        point(
            px(f32::from(bounds.origin.x) - left),
            px(f32::from(bounds.origin.y) - top),
        ),
        size(
            px(f32::from(bounds.size.width) + left + right),
            px(f32::from(bounds.size.height) + top + bottom),
        ),
    )
}

fn apply_solid_border_if_needed(
    mut d: gpui::Stateful<gpui::Div>,
    props: &HashMap<String, ResolvedPropValue>,
    rotate_deg: f32,
    theme: &ResolvedTheme,
) -> gpui::Stateful<gpui::Div> {
    if rotate_deg.abs() > 0.01
        || (scale_val(props.get("scale")) - 1.0).abs() > 0.005
        || border_style_val(props) != "solid"
        || has_partial_circular_solid_border(props, resolved_corner_radii(props, 0.0))
    {
        return d;
    }
    let (top, right, bottom, left) = resolved_border_widths(props);
    if top > 0.0 || right > 0.0 || bottom > 0.0 || left > 0.0 {
        let color = color_val(props.get("border-color"), theme).unwrap_or(theme.text_primary);
        d = d.border_color(color);
        let s = d.style();
        if top > 0.0 {
            s.border_widths.top = Some(px(top).into());
        }
        if right > 0.0 {
            s.border_widths.right = Some(px(right).into());
        }
        if bottom > 0.0 {
            s.border_widths.bottom = Some(px(bottom).into());
        }
        if left > 0.0 {
            s.border_widths.left = Some(px(left).into());
        }
    }
    d
}

fn append_styled_border_canvas(
    mut d: gpui::Stateful<gpui::Div>,
    props: &HashMap<String, ResolvedPropValue>,
    theme: &ResolvedTheme,
) -> gpui::Stateful<gpui::Div> {
    let (top, right, bottom, left) = resolved_border_widths(props);
    if top <= 0.0 && right <= 0.0 && bottom <= 0.0 && left <= 0.0 {
        return d;
    }
    let style = border_style_val(props);
    if style == "solid" {
        return d;
    }
    let color = color_val(props.get("border-color"), theme).unwrap_or(theme.text_primary);
    let dotted = style == "dotted";
    let radii = resolved_corner_radii(props, 0.0);
    let max_r = radii.0.max(radii.1).max(radii.2).max(radii.3);
    let uniform = (top - right).abs() < 0.01
        && (top - bottom).abs() < 0.01
        && (top - left).abs() < 0.01
        && top > 0.0;
    d = d.child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let x0 = f32::from(bounds.origin.x);
                let y0 = f32::from(bounds.origin.y);
                let bw = f32::from(bounds.size.width);
                let bh = f32::from(bounds.size.height);
                if uniform {
                    let w = top;
                    let half = w * 0.5;
                    if bw <= w || bh <= w {
                        return;
                    }
                    let inset_bounds = Bounds::new(
                        point(px(x0 + half), px(y0 + half)),
                        size(px(bw - w), px(bh - w)),
                    );
                    let inset_r = (max_r - half).max(0.0);
                    if dotted {
                        let gap = (w * 2.5).max(4.0);
                        paint_dotted_rounded_rect(window, inset_bounds, inset_r, w, gap, color);
                    } else {
                        let dash = (w * 4.0).max(6.0);
                        let gap = (w * 3.0).max(4.0);
                        paint_dashed_rounded_rect(
                            window,
                            inset_bounds,
                            inset_r,
                            w,
                            dash,
                            gap,
                            color,
                        );
                    }
                } else {
                    if top > 0.0 {
                        let y = y0 + top * 0.5;
                        paint_styled_line(window, (x0, y), (x0 + bw, y), top, dotted, color);
                    }
                    if right > 0.0 {
                        let x = x0 + bw - right * 0.5;
                        paint_styled_line(window, (x, y0), (x, y0 + bh), right, dotted, color);
                    }
                    if bottom > 0.0 {
                        let y = y0 + bh - bottom * 0.5;
                        paint_styled_line(window, (x0, y), (x0 + bw, y), bottom, dotted, color);
                    }
                    if left > 0.0 {
                        let x = x0 + left * 0.5;
                        paint_styled_line(window, (x, y0), (x, y0 + bh), left, dotted, color);
                    }
                }
            },
        )
        .absolute()
        .inset_0(),
    );
    d
}

pub(crate) fn apply_border_with_rotation(
    mut d: gpui::Stateful<gpui::Div>,
    props: &HashMap<String, ResolvedPropValue>,
    rotate_deg: f32,
    theme: &ResolvedTheme,
) -> gpui::Stateful<gpui::Div> {
    if rotate_deg.abs() > 0.01 {
        return d;
    }
    d = apply_solid_border_if_needed(d, props, rotate_deg, theme);
    if has_styled_border_overlay(props) {
        d = append_styled_border_canvas(d, props, theme);
    }
    d
}

struct CanvasWrappedText {
    text: SharedString,
    font_size: Pixels,
    /// Explicit `:line-height` when present. `None` means natural font metrics
    /// (matching SwiftUI/Compose default line box height).
    line_height: Option<Pixels>,
    color: Hsla,
    align: TextAlign,
    hidden: bool,
    flex_grow: bool,
    allow_wrap: bool,
}

#[derive(Default)]
struct CanvasWrappedTextState {
    lines: Vec<WrappedLine>,
    line_height: Pixels,
}

impl CanvasWrappedText {
    fn effective_line_height(
        explicit: Option<Pixels>,
        font: &Font,
        font_size: Pixels,
        window: &Window,
    ) -> Pixels {
        if let Some(lh) = explicit {
            return lh;
        }
        let ts = window.text_system();
        let font_id = ts.resolve_font(font);
        let h = f32::from(ts.ascent(font_id, font_size) - ts.descent(font_id, font_size));
        px(h.max(f32::from(font_size)))
    }
}

impl IntoElement for CanvasWrappedText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for CanvasWrappedText {
    type RequestLayoutState = CanvasWrappedTextState;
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
        let mut style = Style::default();
        style.min_size.width = px(0.0).into();
        style.max_size.width = relative(1.0).into();
        if self.flex_grow {
            style.flex_grow = 1.0;
        }
        style.flex_shrink = 1.0;

        let text = self.text.clone();
        let font = window.text_style().font();
        let font_size = self.font_size;
        let allow_wrap = self.allow_wrap;
        let line_height = Self::effective_line_height(self.line_height, &font, font_size, window);
        let color = self.color;

        let layout_id = window.request_measured_layout(
            style,
            move |known_dimensions, available_space, window, _cx| {
                if text.is_empty() {
                    return size(px(0.0), line_height);
                }
                let wrap_width = if allow_wrap {
                    known_dimensions.width.or(match available_space.width {
                        AvailableSpace::Definite(w) if f32::from(w) > 1.0 => Some(w),
                        AvailableSpace::Definite(_) => None,
                        AvailableSpace::MinContent => Some(px(1.0)),
                        AvailableSpace::MaxContent => None,
                    })
                } else {
                    None
                };
                let runs = vec![TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }];
                let Ok(lines) = window.text_system().shape_text(
                    text.clone(),
                    font_size,
                    &runs,
                    wrap_width,
                    None,
                ) else {
                    return size(px(0.0), line_height);
                };
                let mut total = size(px(0.0), px(0.0));
                for line in &lines {
                    let ls = line.size(line_height);
                    total.width = total.width.max(ls.width).ceil();
                    total.height += ls.height;
                }
                if total.height < line_height {
                    total.height = line_height;
                }
                total
            },
        );
        (
            layout_id,
            CanvasWrappedTextState {
                lines: Vec::new(),
                line_height,
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let font = window.text_style().font();
        state.line_height =
            Self::effective_line_height(self.line_height, &font, self.font_size, window);
        if self.text.is_empty() {
            state.lines.clear();
            return;
        }
        let wrap_width = if self.allow_wrap {
            Some((bounds.size.width + px(0.5)).max(px(1.0)))
        } else {
            None
        };
        let runs = vec![TextRun {
            len: self.text.len(),
            font,
            color: self.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
        state.lines = window
            .text_system()
            .shape_text(self.text.clone(), self.font_size, &runs, wrap_width, None)
            .map(|sl| sl.into_iter().collect())
            .unwrap_or_default();
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.hidden || state.lines.is_empty() {
            return;
        }
        let mut y = bounds.origin.y;
        for line in &state.lines {
            let line_size = line.size(state.line_height);
            let _ = line.paint(
                point(bounds.origin.x, y),
                state.line_height,
                self.align,
                Some(bounds),
                window,
                cx,
            );
            y += line_size.height;
        }
    }
}

#[derive(Clone)]
struct RichTextSegment {
    text: String,
    font_family: SharedString,
    weight: FontWeight,
    italic: bool,
    tabular_nums: bool,
    font_size: Option<Pixels>,
    letter_spacing: Option<Pixels>,
    color: Hsla,
    bg: Option<Hsla>,
    underline: bool,
    strikethrough: bool,
}

struct CanvasRichText {
    segments: Vec<RichTextSegment>,
    font_size: Pixels,
    line_height: Pixels,
    letter_spacing: Pixels,
    blur_radius: f32,
    align: TextAlign,
    allow_wrap: bool,
    max_lines: Option<usize>,
    hidden: bool,
}

struct SpacedGlyph {
    shaped: ShapedLine,
    x: Pixels,
    width: Pixels,
    font_size: Pixels,
    color: Hsla,
    bg: Option<Hsla>,
    underline: bool,
    strikethrough: bool,
}

struct SpacedLine {
    glyphs: Vec<SpacedGlyph>,
    width: Pixels,
}

enum RichTextLayoutMode {
    Wrapped(Vec<WrappedLine>),
    Spaced(Vec<SpacedLine>),
}

struct CanvasRichTextLayout {
    mode: RichTextLayoutMode,
    available_width: Pixels,
}

impl CanvasRichText {
    fn uses_spaced_layout(&self) -> bool {
        f32::from(self.letter_spacing).abs() > 0.01
            || self
                .segments
                .iter()
                .any(|s| s.font_size.is_some() || s.letter_spacing.is_some())
            || (self.max_lines != Some(1)
                && self.segments.len() > 1
                && self
                    .segments
                    .iter()
                    .any(|s| s.strikethrough || s.bg.is_some()))
    }

    fn build_full_text_and_runs(&self, flatten_newlines: bool) -> (SharedString, Vec<TextRun>) {
        let mut full = String::new();
        let mut runs = Vec::with_capacity(self.segments.len());
        let blur_alpha = if self.blur_radius > 0.01 {
            (0.42 - (self.blur_radius / 32.0).min(0.24)).max(0.16)
        } else {
            1.0
        };
        for seg in &self.segments {
            let chunk = if flatten_newlines {
                seg.text.replace("\r\n", " ").replace(['\r', '\n'], " ")
            } else {
                seg.text.clone()
            };
            if chunk.is_empty() {
                continue;
            }
            let mut f = font(seg.font_family.clone());
            f.weight = seg.weight;
            f = apply_font_style_and_features(f, seg.italic, seg.tabular_nums);
            let col = if self.blur_radius > 0.01 {
                seg.color.opacity(blur_alpha)
            } else {
                seg.color
            };
            runs.push(TextRun {
                len: chunk.len(),
                font: f,
                color: col,
                background_color: seg.bg,
                underline: seg.underline.then_some(UnderlineStyle {
                    thickness: px((f32::from(self.font_size) * 0.075).clamp(1.0, 2.5)),
                    color: Some(col),
                    wavy: false,
                }),
                strikethrough: seg.strikethrough.then_some(StrikethroughStyle {
                    thickness: px((f32::from(self.font_size) * 0.075).clamp(1.0, 2.5)),
                    color: Some(col),
                }),
            });
            full.push_str(&chunk);
        }
        (SharedString::from(full), runs)
    }

    fn layout_spaced_lines(&self, max_width: Option<Pixels>, window: &Window) -> Vec<SpacedLine> {
        let limit = max_width.map(f32::from).unwrap_or(f32::INFINITY);
        let blur_alpha = if self.blur_radius > 0.01 {
            (0.42 - (self.blur_radius / 32.0).min(0.24)).max(0.16)
        } else {
            1.0
        };
        let mut lines: Vec<SpacedLine> = vec![SpacedLine {
            glyphs: Vec::new(),
            width: px(0.0),
        }];
        let mut cur_x = 0.0_f32;
        for seg in &self.segments {
            let mut f = font(seg.font_family.clone());
            f.weight = seg.weight;
            f = apply_font_style_and_features(f, seg.italic, seg.tabular_nums);
            let seg_fs = seg.font_size.unwrap_or(self.font_size);
            let ls = f32::from(seg.letter_spacing.unwrap_or(self.letter_spacing));
            let col = if self.blur_radius > 0.01 {
                seg.color.opacity(blur_alpha)
            } else {
                seg.color
            };
            for ch in seg.text.chars() {
                if ch == '\r' {
                    continue;
                }
                if ch == '\n' {
                    if self.allow_wrap {
                        lines.push(SpacedLine {
                            glyphs: Vec::new(),
                            width: px(0.0),
                        });
                        cur_x = 0.0;
                    }
                    continue;
                }
                let s = SharedString::from(ch.to_string());
                let run = TextRun {
                    len: s.len(),
                    font: f.clone(),
                    color: col,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(s, seg_fs, &[run], None);
                let gw = f32::from(shaped.width);
                if self.allow_wrap && cur_x > 0.0 && cur_x + gw > limit {
                    lines.push(SpacedLine {
                        glyphs: Vec::new(),
                        width: px(0.0),
                    });
                    cur_x = 0.0;
                }
                let line = lines.last_mut().unwrap();
                line.glyphs.push(SpacedGlyph {
                    shaped,
                    x: px(cur_x),
                    width: px(gw),
                    font_size: seg_fs,
                    color: col,
                    bg: seg.bg,
                    underline: seg.underline,
                    strikethrough: seg.strikethrough,
                });
                cur_x += gw + ls;
                line.width = px((cur_x - ls).max(0.0));
            }
        }
        if let Some(max_l) = self.max_lines
            && lines.len() > max_l
        {
            lines.truncate(max_l);
            if let Some(last_line) = lines.last_mut()
                && let Some(first_seg) = self.segments.first()
            {
                let mut f = font(first_seg.font_family.clone());
                f.weight = first_seg.weight;
                let ell = SharedString::from("…");
                let run = TextRun {
                    len: ell.len(),
                    font: f,
                    color: first_seg.color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window
                    .text_system()
                    .shape_line(ell, self.font_size, &[run], None);
                let ew = f32::from(shaped.width);
                while let Some(prev) = last_line.glyphs.last() {
                    if f32::from(prev.x) + f32::from(prev.width) + ew <= limit {
                        break;
                    }
                    last_line.glyphs.pop();
                }
                let ex = last_line
                    .glyphs
                    .last()
                    .map(|g| f32::from(g.x) + f32::from(g.width))
                    .unwrap_or(0.0);
                last_line.glyphs.push(SpacedGlyph {
                    shaped,
                    x: px(ex),
                    width: px(ew),
                    font_size: self.font_size,
                    color: first_seg.color,
                    bg: None,
                    underline: false,
                    strikethrough: false,
                });
                last_line.width = px(ex + ew);
            }
        }
        lines
    }
}

impl IntoElement for CanvasRichText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for CanvasRichText {
    type RequestLayoutState = Option<CanvasRichTextLayout>;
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
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let use_spaced = self.uses_spaced_layout();
        let single_line_ellipsis = self.max_lines == Some(1);
        let (natural_width, natural_lines) = if use_spaced {
            let lines = self.layout_spaced_lines(None, window);
            let max_w = lines
                .iter()
                .map(|l| f32::from(l.width))
                .fold(0.0_f32, f32::max);
            (
                px(if max_w > 0.0 { max_w.ceil() + 1.0 } else { 0.0 }),
                lines.len().max(1),
            )
        } else {
            let (full_text, runs) = self.build_full_text_and_runs(single_line_ellipsis);
            if full_text.is_empty() {
                (px(0.0), 1)
            } else {
                let shaped = window
                    .text_system()
                    .shape_text(full_text, self.font_size, &runs, None, self.max_lines)
                    .ok();
                let max_w = shaped
                    .as_ref()
                    .map(|ls| {
                        ls.iter()
                            .map(|l| f32::from(l.unwrapped_layout.width))
                            .fold(0.0_f32, f32::max)
                    })
                    .unwrap_or(0.0);
                let count = shaped
                    .as_ref()
                    .map(|ls| {
                        ls.iter()
                            .map(|l| l.wrap_boundaries.len() + 1)
                            .sum::<usize>()
                            .max(1)
                    })
                    .unwrap_or(1);
                (
                    px(if max_w > 0.0 { max_w.ceil() + 1.0 } else { 0.0 }),
                    count,
                )
            }
        };

        let mut style = Style::default();
        if self.allow_wrap {
            style.size.width = natural_width.into();
            style.min_size.width = px(0.0).into();
            style.flex_grow = 0.0;
            style.flex_shrink = 1.0;
        } else {
            style.size.width = natural_width.into();
            style.min_size.width = natural_width.into();
            style.flex_shrink = 0.0;
        }
        let clamp_count = self
            .max_lines
            .map(|m| natural_lines.min(m))
            .unwrap_or(natural_lines);
        let height = px(f32::from(self.line_height) * clamp_count as f32);
        style.size.height = height.into();
        style.min_size.height = self.line_height.into();

        // Use a dynamic measure callback when wrapping so multi-line height adapts to actual width!
        let layout_id = if self.allow_wrap && !single_line_ellipsis {
            let segments_clone = self.segments.clone();
            let font_size = self.font_size;
            let line_height = self.line_height;
            let letter_spacing = self.letter_spacing;
            let blur_radius = self.blur_radius;
            let max_lines = self.max_lines;
            let allow_wrap = self.allow_wrap;
            let align = self.align;
            window.request_measured_layout(style, move |known, available, window, _cx| {
                let wrap_w = match known.width {
                    Some(w) => Some(w),
                    None => match available.width {
                        AvailableSpace::Definite(w) => Some(w),
                        AvailableSpace::MinContent => Some(px(1.0)),
                        AvailableSpace::MaxContent => None,
                    },
                };
                let probe = CanvasRichText {
                    segments: segments_clone.clone(),
                    font_size,
                    line_height,
                    letter_spacing,
                    blur_radius,
                    align,
                    allow_wrap,
                    max_lines,
                    hidden: false,
                };
                if probe.uses_spaced_layout() {
                    let lines = probe.layout_spaced_lines(wrap_w, window);
                    let w = lines
                        .iter()
                        .map(|l| f32::from(l.width))
                        .fold(0.0_f32, f32::max);
                    let count = lines.len().max(1);
                    let w_px = px(if w > 0.0 { w.ceil() + 1.0 } else { 0.0 });
                    size(
                        w_px.min(wrap_w.unwrap_or(w_px)),
                        px(f32::from(line_height) * count as f32),
                    )
                } else {
                    let (full_text, runs) = probe.build_full_text_and_runs(false);
                    if full_text.is_empty() {
                        return size(px(0.0), line_height);
                    }
                    let shaped = window
                        .text_system()
                        .shape_text(full_text, font_size, &runs, wrap_w, max_lines)
                        .ok();
                    let (w, count) = shaped
                        .as_ref()
                        .map(|ls| {
                            let mut total_lines = 0usize;
                            let mut max_w = 0.0_f32;
                            for l in ls {
                                let sz = l.size(line_height);
                                max_w = max_w.max(f32::from(sz.width));
                                total_lines += l.wrap_boundaries.len() + 1;
                            }
                            (max_w, total_lines.max(1))
                        })
                        .unwrap_or((0.0, 1));
                    let clamped_lines = max_lines.map(|m| count.min(m)).unwrap_or(count);
                    let w_px = px(if w > 0.0 { w.ceil() + 1.0 } else { 0.0 });
                    size(
                        w_px.min(wrap_w.unwrap_or(w_px)),
                        px(f32::from(line_height) * clamped_lines as f32),
                    )
                }
            })
        } else {
            window.request_layout(style, [], cx)
        };
        (layout_id, None)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let max_width = (bounds.size.width).max(px(1.0));
        let use_spaced = self.uses_spaced_layout();
        if use_spaced {
            let wrap_w = if self.allow_wrap {
                Some(max_width)
            } else {
                None
            };
            let lines = self.layout_spaced_lines(wrap_w, window);
            *state = Some(CanvasRichTextLayout {
                mode: RichTextLayoutMode::Spaced(lines),
                available_width: max_width,
            });
            return;
        }
        let single_line_ellipsis = self.max_lines == Some(1);
        let (full_text, mut runs) = self.build_full_text_and_runs(single_line_ellipsis);
        if full_text.is_empty() {
            *state = Some(CanvasRichTextLayout {
                mode: RichTextLayoutMode::Wrapped(Vec::new()),
                available_width: max_width,
            });
            return;
        }
        let lines = if single_line_ellipsis {
            let base_font = runs
                .first()
                .map(|r| r.font.clone())
                .unwrap_or_else(|| window.text_style().font());
            let mut wrapper = window.text_system().line_wrapper(base_font, self.font_size);
            let truncated = wrapper.truncate_line(
                full_text,
                (max_width - px(1.0)).max(px(1.0)),
                "…",
                &mut runs,
            );
            window
                .text_system()
                .shape_text(truncated, self.font_size, &runs, None, Some(1))
                .map(|sv| sv.into_iter().collect())
                .unwrap_or_default()
        } else {
            let wrap_w = if self.allow_wrap {
                Some(max_width)
            } else {
                None
            };
            window
                .text_system()
                .shape_text(full_text, self.font_size, &runs, wrap_w, self.max_lines)
                .map(|sv| sv.into_iter().collect())
                .unwrap_or_default()
        };
        *state = Some(CanvasRichTextLayout {
            mode: RichTextLayoutMode::Wrapped(lines),
            available_width: max_width,
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.hidden {
            return;
        }
        let Some(layout) = state.as_ref() else {
            return;
        };
        let blur_offsets: Vec<(f32, f32)> = if self.blur_radius > 0.01 {
            let r = (self.blur_radius * 0.55).clamp(0.6, 10.0);
            let mut offs = Vec::with_capacity(9);
            offs.push((0.0, 0.0));
            for i in 0..8 {
                let a = (i as f32) * (std::f32::consts::TAU / 8.0);
                offs.push((r * a.cos(), r * a.sin()));
            }
            offs
        } else {
            vec![(0.0, 0.0)]
        };
        match &layout.mode {
            RichTextLayoutMode::Wrapped(lines) => {
                let mut y = bounds.origin.y;
                let mut remaining = self.max_lines.unwrap_or(usize::MAX);
                for line in lines {
                    if remaining == 0 {
                        break;
                    }
                    let visual_lines = line.wrap_boundaries.len() + 1;
                    let draw_lines = visual_lines.min(remaining);
                    let clip_h = px(f32::from(self.line_height) * draw_lines as f32);
                    let clip_bounds =
                        Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, clip_h));
                    for &(dx, dy) in &blur_offsets {
                        let _ = line.paint(
                            point(bounds.origin.x + px(dx), y + px(dy)),
                            self.line_height,
                            self.align,
                            if self.blur_radius > 0.01 {
                                None
                            } else {
                                Some(clip_bounds)
                            },
                            window,
                            cx,
                        );
                    }
                    y += clip_h;
                    remaining = remaining.saturating_sub(draw_lines);
                }
            }
            RichTextLayoutMode::Spaced(lines) => {
                let mut y = bounds.origin.y;
                let lh = f32::from(self.line_height);
                for line in lines {
                    let x_offset = match self.align {
                        TextAlign::Center => {
                            (layout.available_width - line.width).max(px(0.0)) * 0.5
                        }
                        TextAlign::Right => (layout.available_width - line.width).max(px(0.0)),
                        _ => px(0.0),
                    };
                    for g in &line.glyphs {
                        let gx = bounds.origin.x + x_offset + g.x;
                        let gfs = f32::from(g.font_size);
                        let deco_h = (gfs * 0.075).clamp(1.0, 2.5);
                        if let Some(bg) = g.bg {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(gx, y),
                                    size(
                                        g.width + self.letter_spacing.max(px(0.0)),
                                        self.line_height,
                                    ),
                                ),
                                bg,
                            ));
                        }
                        for &(dx, dy) in &blur_offsets {
                            let _ = g.shaped.paint(
                                point(gx + px(dx), y + px(dy)),
                                self.line_height,
                                window,
                                cx,
                            );
                        }
                        if g.underline {
                            let uy = y + px((lh + gfs) * 0.5 - deco_h);
                            window.paint_quad(fill(
                                Bounds::new(point(gx, uy), size(g.width, px(deco_h))),
                                g.color,
                            ));
                        }
                        if g.strikethrough {
                            let sy = y + px(lh * 0.5);
                            window.paint_quad(fill(
                                Bounds::new(point(gx, sy), size(g.width, px(deco_h))),
                                g.color,
                            ));
                        }
                    }
                    y += self.line_height;
                }
            }
        }
    }
}

pub(crate) fn node_props(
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
        ResolvedPropValue::Percent { value } => Some(format!("{value}%")),
        ResolvedPropValue::Bool { value } => {
            Some(if *value { "true" } else { "false" }.to_string())
        }
        ResolvedPropValue::Keyword { value } => Some(value.clone()),
        ResolvedPropValue::StateBind { value, .. } => Some(value.clone()),
        ResolvedPropValue::Icon { name, .. } => Some(format!(":icon/{name}")),
        ResolvedPropValue::Asset { name, .. } => Some(format!(":asset/{name}")),
        ResolvedPropValue::StringList { values } => Some(values.join(", ")),
        ResolvedPropValue::Color { .. }
        | ResolvedPropValue::LinearGradient { .. }
        | ResolvedPropValue::RadialGradient { .. }
        | ResolvedPropValue::Action { .. } => None,
    }
}

pub fn number_val(val: Option<&ResolvedPropValue>) -> Option<f32> {
    match val? {
        ResolvedPropValue::Number { value } => Some(*value as f32),
        _ => None,
    }
}

pub fn percent_val(val: Option<&ResolvedPropValue>) -> Option<f32> {
    match val? {
        ResolvedPropValue::Percent { value } => Some(*value as f32),
        _ => None,
    }
}

pub fn bool_val(val: Option<&ResolvedPropValue>) -> Option<bool> {
    match val? {
        ResolvedPropValue::Bool { value } => Some(*value),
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

pub fn is_fill_val(val: Option<&ResolvedPropValue>) -> bool {
    matches!(
        val,
        Some(ResolvedPropValue::Keyword { value })
            if value.trim().trim_start_matches(':').eq_ignore_ascii_case("fill")
    )
}

pub fn icon_val(val: Option<&ResolvedPropValue>) -> Option<Icon> {
    match val? {
        ResolvedPropValue::Icon { name, .. } => Icon::from_abstract_name(name),
        ResolvedPropValue::Keyword { value } => Icon::from_abstract_name(value),
        _ => None,
    }
}

/// Returns the canonical catalog name for a node `:icon` property value.
pub fn icon_name_val(val: Option<&ResolvedPropValue>) -> Option<String> {
    match val? {
        ResolvedPropValue::Icon { name, .. } => {
            refinel_core::canonical_icon_name(name).map(str::to_string)
        }
        ResolvedPropValue::Keyword { value } => {
            refinel_core::canonical_icon_name(value).map(str::to_string)
        }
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

/// Returns the literal text property that can be edited directly on the canvas for a node.
/// Dynamic expressions and icon-bearing nodes stay inspector-editable only.
pub fn inline_editable_text_prop(node: &RenderNode) -> Option<&'static str> {
    if (node.kind == "button" || node.kind == "text") && !node.children.is_empty() {
        return None;
    }
    let prop = match node.kind.as_str() {
        "text" => "value",
        "button" => "label",
        _ => return None,
    };
    if let Some(icon) = node.props.iter().find(|p| p.name == "icon") {
        let has_icon = match &icon.provenance {
            PropProvenance::Literal { .. } => icon_name_val(Some(&icon.value)).is_some(),
            _ => true,
        };
        if has_icon {
            return None;
        }
    }
    let value_prop = node.props.iter().find(|p| p.name == prop)?;
    matches!(value_prop.provenance, PropProvenance::Literal { .. }).then_some(prop)
}

/// Returns true when a `text` node consists solely of literal `(span ...)` children and has no icon,
/// so it can be edited directly on the canvas with rich inline formatting.
pub fn inline_editable_rich_text(node: &RenderNode) -> bool {
    if node.kind != "text" || node.children.is_empty() {
        return false;
    }
    if let Some(icon) = node.props.iter().find(|p| p.name == "icon") {
        let has_icon = match &icon.provenance {
            PropProvenance::Literal { .. } => icon_name_val(Some(&icon.value)).is_some(),
            _ => true,
        };
        if has_icon {
            return false;
        }
    }
    node.children.iter().all(|c| {
        c.kind == "span"
            && c.props
                .iter()
                .find(|p| p.name == "value")
                .is_some_and(|p| matches!(p.provenance, PropProvenance::Literal { .. }))
    })
}

/// Builds an inline editor style that matches the node's rendered text appearance.
pub fn inline_text_edit_style(
    node: &RenderNode,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
) -> Option<TextInputStyle> {
    if inline_editable_text_prop(node).is_none() && !inline_editable_rich_text(node) {
        return None;
    }
    let is_button = node.kind == "button";
    let props = client.effective_props(node);
    let size_pt = number_val(props.get("size"))
        .unwrap_or(16.0)
        .clamp(6.0, 240.0);
    let weight = RefinelWeight::from_keyword(
        keyword_val(props.get("weight")),
        if is_button {
            RefinelWeight::Medium
        } else {
            RefinelWeight::Regular
        },
    );
    let family = fonts.resolve(props.get("font"));
    let italic = bool_val(props.get("italic")).unwrap_or(false);
    let tabular_nums = bool_val(props.get("tabular-nums")).unwrap_or(false);
    let fg = color_val(props.get("color"), theme).unwrap_or(theme.text_primary);
    let (default_px, default_py) = if is_button { (16.0, 10.0) } else { (0.0, 0.0) };
    let pad = resolved_padding_edges(&props, default_px, default_py);
    let line_height = if is_button {
        resolved_line_height(&props, size_pt).max(18.0)
    } else {
        resolved_line_height(&props, size_pt)
    };
    let align = if is_button {
        TextHorizontalAlign::Center
    } else {
        match keyword_val(props.get("align"))
            .map(|s| s.to_ascii_lowercase())
            .as_deref()
        {
            Some("center") => TextHorizontalAlign::Center,
            Some("trailing") | Some("right") => TextHorizontalAlign::Trailing,
            _ => TextHorizontalAlign::Leading,
        }
    };
    Some(TextInputStyle {
        font_family: family,
        font_weight: weight.to_gpui(),
        font_size: size_pt,
        italic,
        tabular_nums,
        text_color: fg,
        placeholder_color: fg.opacity(0.38),
        selection_bg: theme.accent.opacity(0.28),
        caret_color: theme.accent,
        bg_color: None,
        radius: 0.0,
        pad_x: (pad.left + pad.right) * 0.5,
        pad_y: (pad.top + pad.bottom) * 0.5,
        pad_top: Some(pad.top),
        pad_right: Some(pad.right),
        pad_bottom: Some(pad.bottom),
        pad_left: Some(pad.left),
        align,
        masked: false,
        multiline: false,
        enter_inserts_newline: false,
        max_lines: 1,
        max_length: None,
        line_height: Some(line_height),
        intrinsic_content_width: None,
    })
}

#[cfg(test)]
#[path = "canvas_view_tests.rs"]
mod tests;
