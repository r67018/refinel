mod motion_editor;
mod prop_editors;
mod responsive;
mod specs;
mod style_theme;
#[cfg(test)]
mod tests;
mod visual_editors;

use motion_editor::*;
pub use motion_editor::{
    motion_custom_conversion_ops, motion_preset_selection_ops, motion_trigger_selection_ops,
};
use prop_editors::*;
pub use prop_editors::{
    MARGIN_EDGE_PROPS, PADDING_EDGE_PROPS, STRUCTURED_SHADOW_PROPS, border_style_ops,
    gradient_angle_ops, gradient_mode_switch_ops, gradient_replace_stop_color_ops,
    gradient_reverse_stops_ops, has_active_shadow, is_per_side_spacing, layout_direction_ops,
    resolve_spacing_side_values, spacing_mode_switch_ops, text_bool_toggle_ops,
};
use responsive::*;
pub use responsive::{
    BreakpointOp, ResponsiveNumericRule, VIEWPORT_MAX_BP, VIEWPORT_MIN_BP, ViewportCondition,
    aspect_ratio_to_slider_t, build_upsert_responsive_state_op, clamp_breakpoint,
    clamp_prop_numeric_value, number_to_literal, parse_aspect_ratio_input,
    slider_t_to_aspect_ratio, snap_aspect_ratio_slider_literal,
};
use specs::*;
pub use specs::{
    InspectorInputSpec, PropertySlot, category_prop_slots, category_prop_slots_for_node,
    category_prop_slots_with_context, collect_inspector_input_specs, flatten_nodes, format_number,
    next_new_color_token, next_new_number_token, node_kind_display_name, parent_is_flex_stack,
    parent_kind_for_node, sanitize_token_name_input,
};
use style_theme::*;
use visual_editors::*;
pub(crate) use visual_editors::{gradient_kind_to_prop_value_spec, gradient_to_prop_value_spec};

use crate::backend::{
    InspectorPresentation, LeftDrawerKind, StudioClientState, display_node_label, editable_node_id,
    state_target_node_id, style_target_node_id,
};
use crate::canvas_view::inline_editable_text_prop;
use crate::chat_panel;
use crate::fonts::{self, FontCatalog, RefinelWeight};
use crate::icons::{Icon, catalog_icon, lucide_icon};
use crate::motion::MotionStore;
use crate::text_input::StudioTextInput;
use crate::theme::{self, ResolvedTheme};
use crate::widgets::{self, SegmentStyle};
use gpui::{
    AnyElement, Bounds, Entity, FontWeight, MouseButton, MouseDownEvent, Pixels, Point,
    ScrollHandle, SharedString, Window, div, prelude::*, px,
};
use refinel_core::ast::{
    AlignAnchor, AxisAlign, LiteralValue, PropEntry, PropValue, StyleDef, TokenCategory,
};
use refinel_core::{
    AnimationEasing, AnimationKeyframe, AnimationLoop, AnimationPreset, AnimationSpec, ColorPair,
    CubicBezier, MAX_KEYFRAMES, MAX_OFFSET_PX, PropProvenance, RenderNode, ResolvedProp,
    ResolvedPropValue, RewriteOp, TextWrap, TokensSnapshot, format_keyframes, parse_keyframes,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Editable channels of a custom animation keyframe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyframeChannel {
    Time,
    Opacity,
    X,
    Y,
    Scale,
    Rotate,
}

impl KeyframeChannel {
    pub const ALL: [Self; 6] = [
        Self::Time,
        Self::Opacity,
        Self::X,
        Self::Y,
        Self::Scale,
        Self::Rotate,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Opacity => "opacity",
            Self::X => "x",
            Self::Y => "y",
            Self::Scale => "scale",
            Self::Rotate => "rotate",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        match raw {
            "time" => Some(Self::Time),
            "opacity" => Some(Self::Opacity),
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            "scale" => Some(Self::Scale),
            "rotate" => Some(Self::Rotate),
            _ => None,
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Time | Self::Opacity => "%",
            Self::X | Self::Y => "pt",
            Self::Scale => "×",
            Self::Rotate => "°",
        }
    }

    pub fn slider_range(self) -> (f64, f64) {
        match self {
            Self::Time | Self::Opacity => (0.0, 100.0),
            Self::X | Self::Y => (-200.0, 200.0),
            Self::Scale => (0.1, 3.0),
            Self::Rotate => (-180.0, 180.0),
        }
    }

    pub fn value(self, keyframe: &AnimationKeyframe) -> f64 {
        match self {
            Self::Time => keyframe.at_percent as f64,
            Self::Opacity => keyframe.opacity as f64 * 100.0,
            Self::X => keyframe.x as f64,
            Self::Y => keyframe.y as f64,
            Self::Scale => keyframe.scale as f64,
            Self::Rotate => keyframe.rotate as f64,
        }
    }

    pub fn format_value(self, value: f64) -> String {
        match self {
            Self::Scale => refinel_core::animation::format_decimal(value as f32, 2),
            _ => format_number(value),
        }
    }
}

/// Default custom timeline used when a designer switches a node from no animation to custom.
pub fn default_custom_keyframes() -> Vec<AnimationKeyframe> {
    vec![
        AnimationKeyframe::new(0.0, 0.0, 0.0, 16.0),
        AnimationKeyframe::new(100.0, 1.0, 0.0, 0.0),
    ]
}

/// Keeps selected index valid after a keyframe is removed or lists change.
pub fn clamp_selected_keyframe(keyframes: &[AnimationKeyframe], selected: usize) -> usize {
    if keyframes.is_empty() {
        0
    } else {
        selected.min(keyframes.len() - 1)
    }
}

/// Applies a UI value to one keyframe channel, returning the clamped value actually stored.
pub fn update_keyframe_channel(
    keyframes: &mut [AnimationKeyframe],
    index: usize,
    channel: KeyframeChannel,
    raw: f64,
) -> f64 {
    if index >= keyframes.len() || !raw.is_finite() {
        return 0.0;
    }
    match channel {
        KeyframeChannel::Time => {
            if index == 0 {
                keyframes[0].at_percent = 0.0;
                return 0.0;
            }
            if index + 1 == keyframes.len() {
                let last = keyframes.len() - 1;
                keyframes[last].at_percent = 100.0;
                return 100.0;
            }
            let lower = (keyframes[index - 1].at_percent.round() + 1.0) as f64;
            let upper = (keyframes[index + 1].at_percent.round() - 1.0) as f64;
            if lower > upper {
                return keyframes[index].at_percent as f64;
            }
            let clamped = raw.round().clamp(lower, upper);
            keyframes[index].at_percent = clamped as f32;
            clamped
        }
        KeyframeChannel::Opacity => {
            let clamped = raw.round().clamp(0.0, 100.0);
            keyframes[index].opacity = (clamped / 100.0) as f32;
            clamped
        }
        KeyframeChannel::X => {
            let clamped = raw
                .round()
                .clamp(-MAX_OFFSET_PX as f64, MAX_OFFSET_PX as f64);
            keyframes[index].x = clamped as f32;
            clamped
        }
        KeyframeChannel::Y => {
            let clamped = raw
                .round()
                .clamp(-MAX_OFFSET_PX as f64, MAX_OFFSET_PX as f64);
            keyframes[index].y = clamped as f32;
            clamped
        }
        KeyframeChannel::Scale => {
            let clamped = ((raw * 100.0).round() / 100.0)
                .clamp(0.0, refinel_core::animation::MAX_SCALE as f64);
            keyframes[index].scale = clamped as f32;
            clamped
        }
        KeyframeChannel::Rotate => {
            let clamped = raw.round().clamp(-360.0, 360.0);
            keyframes[index].rotate = clamped as f32;
            clamped
        }
    }
}

/// Inserts an interpolated keyframe at the midpoint of the segment next to the selection.
pub fn insert_keyframe_at_midpoint(
    keyframes: &[AnimationKeyframe],
    selected: usize,
) -> Option<(Vec<AnimationKeyframe>, usize)> {
    if keyframes.len() < 2 || keyframes.len() >= MAX_KEYFRAMES {
        return None;
    }
    let selected = clamp_selected_keyframe(keyframes, selected);
    let (a_idx, b_idx, insert_idx) = if selected + 1 < keyframes.len() {
        (selected, selected + 1, selected + 1)
    } else {
        (
            keyframes.len() - 2,
            keyframes.len() - 1,
            keyframes.len() - 1,
        )
    };
    let a = keyframes[a_idx];
    let b = keyframes[b_idx];
    let span = b.at_percent - a.at_percent;
    if span < 2.0 {
        return None;
    }
    let mid = ((a.at_percent + b.at_percent) * 0.5).round();
    if mid <= a.at_percent + 0.5 || mid >= b.at_percent - 0.5 {
        return None;
    }
    let frac = (mid - a.at_percent) / span;
    let opacity_pct = ((a.opacity + (b.opacity - a.opacity) * frac) * 100.0)
        .round()
        .clamp(0.0, 100.0);
    let x = (a.x + (b.x - a.x) * frac).round();
    let y = (a.y + (b.y - a.y) * frac).round();
    let scale = (((a.scale + (b.scale - a.scale) * frac) * 100.0).round() / 100.0)
        .clamp(0.0, refinel_core::animation::MAX_SCALE);
    let rotate = (a.rotate + (b.rotate - a.rotate) * frac).round();
    let inserted = AnimationKeyframe::with_transform(mid, opacity_pct / 100.0, x, y, scale, rotate);
    let mut out = keyframes.to_vec();
    out.insert(insert_idx, inserted);
    Some((out, insert_idx))
}

/// Removes an internal keyframe; endpoints (0% and 100%) are always kept.
pub fn remove_keyframe_at(
    keyframes: &[AnimationKeyframe],
    selected: usize,
) -> Option<(Vec<AnimationKeyframe>, usize)> {
    if keyframes.len() <= 2 || selected == 0 || selected + 1 >= keyframes.len() {
        return None;
    }
    let mut out = keyframes.to_vec();
    out.remove(selected);
    let next_selected = selected.min(out.len() - 2);
    Some((out, next_selected))
}

/// Input key for a custom keyframe field, e.g. `kf:title:1:opacity`.
pub fn keyframe_input_key(node_id: &str, index: usize, channel: KeyframeChannel) -> String {
    format!("kf:{node_id}:{index}:{}", channel.key())
}

/// Parses a keyframe input key into `(node_id, keyframe_index, channel)`.
pub fn parse_keyframe_input_key(key: &str) -> Option<(String, usize, KeyframeChannel)> {
    let rest = key.strip_prefix("kf:")?;
    let (rest, channel_raw) = rest.rsplit_once(':')?;
    let (node_id, index_raw) = rest.rsplit_once(':')?;
    let index = index_raw.parse::<usize>().ok()?;
    let channel = KeyframeChannel::from_key(channel_raw)?;
    Some((node_id.to_string(), index, channel))
}

/// Inspector parameter categories displayed as Photoshop-style top tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum InspectorCategory {
    #[default]
    Text,
    Layout,
    Appearance,
    Motion,
}

impl InspectorCategory {
    /// Canonical tab order shared across all editable element kinds.
    pub const ALL: [Self; 4] = [Self::Text, Self::Appearance, Self::Layout, Self::Motion];

    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "テキスト",
            Self::Layout => "レイアウト",
            Self::Appearance => "見た目",
            Self::Motion => "動き",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Text => Icon::NodeText,
            Self::Layout => Icon::Spacing,
            Self::Appearance => Icon::Appearance,
            Self::Motion => Icon::Sparkles,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "text" | "テキスト" => Some(Self::Text),
            "layout" | "spacing" | "size" | "margin" | "レイアウト" | "余白" | "サイズ" => {
                Some(Self::Layout)
            }
            "appearance" | "look" | "visual" | "color" | "色" | "見た目" | "外観" => {
                Some(Self::Appearance)
            }
            "motion" | "animation" | "animate" | "動き" | "アニメーション" => {
                Some(Self::Motion)
            }
            _ => None,
        }
    }

    pub fn for_kind(kind: &str) -> &'static [Self] {
        match kind {
            "text" | "button" | "text-field" | "text-area" | "password-field" | "toggle"
            | "checkbox" | "select" | "date-picker" | "stepper" | "link" | "tabs"
            | "radio-group" | "disclosure" | "icon" => &Self::ALL,
            "span" => &[Self::Text, Self::Appearance],
            "sheet" | "dialog" => &[Self::Appearance, Self::Layout],
            "tab" | "option" => &[Self::Text, Self::Appearance],
            "disclosure-header" => &[Self::Text, Self::Appearance, Self::Layout],
            "vstack" | "hstack" | "zstack" | "box" | "grid" | "image" | "slider" | "spinner"
            | "divider" | "progress" | "segmented" => {
                &[Self::Appearance, Self::Layout, Self::Motion]
            }
            _ => &[],
        }
    }

    pub fn resolve_for_kind(self, kind: &str) -> Self {
        let tabs = Self::for_kind(kind);
        if tabs.contains(&self) {
            self
        } else {
            tabs.first().copied().unwrap_or(self)
        }
    }

    pub fn for_prop(kind: &str, prop_name: &str) -> Self {
        match prop_name {
            "color"
            | "bg"
            | "border-color"
            | "border-style"
            | "accent"
            | "radius"
            | "radius-top"
            | "radius-bottom"
            | "radius-top-left"
            | "radius-top-right"
            | "radius-bottom-right"
            | "radius-bottom-left"
            | "shadow"
            | "shadow-color"
            | "shadow-x"
            | "shadow-y"
            | "shadow-blur"
            | "shadow-spread"
            | "border"
            | "border-top"
            | "border-right"
            | "border-bottom"
            | "border-left"
            | "opacity"
            | "backdrop-blur"
            | "blur"
            | "src"
            | "alt"
            | "fit"
            | "orientation"
            | "thickness"
            | "min"
            | "max"
            | "step"
            | "disabled" => Self::Appearance,
            "width" | "height" | "min-width" | "max-width" | "min-height" | "max-height"
            | "aspect-ratio" | "flex" | "layout-direction" | "columns" | "column-gap"
            | "row-gap" | "padding" | "padding-x" | "padding-y" | "padding-top"
            | "padding-right" | "padding-bottom" | "padding-left" | "margin" | "margin-x"
            | "margin-y" | "margin-top" | "margin-right" | "margin-bottom" | "margin-left"
            | "z-index" | "gap" | "justify" | "scroll" | "offset-x" | "offset-y" | "scale"
            | "rotate" | "clip" | "ignores-safe-area" | "rows" | "visible" | "direction" => {
                Self::Layout
            }
            "animate"
            | "animate-on"
            | "duration"
            | "delay"
            | "loop"
            | "easing"
            | "keyframes"
            | "transition"
            | "transition-duration"
            | "transition-easing" => Self::Motion,
            "align" => {
                if matches!(
                    kind,
                    "text" | "text-field" | "text-area" | "password-field" | "select"
                ) {
                    Self::Text
                } else {
                    Self::Layout
                }
            }
            "icon" => Self::Text,
            "value" | "label" | "placeholder" | "font" | "weight" | "size" | "italic"
            | "tabular-nums" | "bind" | "on-tap" | "on-submit" | "line-height"
            | "letter-spacing" | "text-transform" | "max-lines" | "underline" | "strikethrough" => {
                Self::Text
            }
            _ => Self::for_kind(kind).first().copied().unwrap_or(Self::Text),
        }
    }
}

/// Uncommitted (or in-flight) responsive state tab armed locally before the server snapshot
/// reflects the new `(when ...)` state block.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingResponsiveState {
    pub node_id: String,
    pub state_name: String,
    pub condition: ViewportCondition,
    pub upsert_sent: bool,
}

impl PendingResponsiveState {
    pub fn matches(&self, node_id: &str, state_name: &str) -> bool {
        self.node_id == node_id && self.state_name == state_name
    }
}

/// Persistent UI state for the Inspector (active category tab, expanded HSV pickers, token edit tabs, HSV caches).
#[derive(Debug, Default)]
pub struct InspectorUiState {
    pub active_category: InspectorCategory,
    pub selected_style: Option<String>,
    pub selected_theme_color: Option<String>,
    pub selected_theme_space: Option<String>,
    pub selected_theme_radius: Option<String>,
    pub theme_token_menu_open: Option<TokenCategory>,
    pub theme_token_drawer_scroll: ScrollHandle,
    pub theme_color_is_dark: Option<bool>,
    pub weight_menu_open_key: Option<String>,
    pub weight_custom_keys: HashSet<String>,
    /// Last opened category tab for each editable element, so selecting an element without a
    /// category (such as Text on containers) never discards what the previous element had open.
    category_by_node: HashMap<String, InspectorCategory>,
    selected_node_key: Option<String>,
    pub expanded_color_pickers: HashSet<String>,
    pub hsv_cache: HashMap<String, (f32, f32, f32)>,
    pub color_last_synced_hex: HashMap<String, String>,
    pub font_menu_open_key: Option<String>,
    pub font_drawer_scroll: ScrollHandle,
    pub icon_menu_open_key: Option<String>,
    pub icon_drawer_scroll: ScrollHandle,
    pub style_menu_open_key: Option<String>,
    pub style_drawer_scroll: ScrollHandle,
    pub trigger_target_menu_open_key: Option<String>,
    pub trigger_target_drawer_scroll: ScrollHandle,
    /// Selected keyframe index for each node's custom motion timeline.
    pub selected_keyframe: HashMap<String, usize>,
    /// Selected component state per editable node ID (`None` = 通常 / base state).
    pub selected_node_state: HashMap<String, Option<String>>,
    /// Properties explicitly armed for state-specific override (`(editable_node_id, state_name, prop)`).
    pub armed_state_overrides: HashSet<(String, String, String)>,
    /// Whether the inline `+ 項目を追加` picker is open on a component state tab.
    pub state_prop_menu_open: bool,
    /// Selected gradient stop index per `"{node_id}:{prop}"` key.
    pub selected_gradient_stop: HashMap<String, usize>,
    /// Last gradient cached per `"{node_id}:{prop}"` key for solid <-> gradient toggling.
    pub last_gradients: HashMap<String, (f64, Vec<refinel_core::ResolvedGradientStop>)>,
    /// Manual individual-mode override for radius / border cards before first edit.
    pub individual_radius_nodes: HashMap<String, bool>,
    pub individual_border_nodes: HashMap<String, bool>,
    /// Most recently focused individual edge/corner prop name (for token strip targeting).
    pub focused_edge_prop: Option<String>,
    /// Whether the overflow state picker dropdown is open when a node has many states.
    pub state_menu_open: bool,
    pub state_drawer_scroll: ScrollHandle,
    /// Live viewport-width breakpoint condition during slider drag (`(base_edit_id, state_name)`).
    pub live_state_bp: HashMap<(String, String), ViewportCondition>,
    /// Uncommitted (or in-flight) responsive state tab armed locally before the server confirms it.
    pub pending_responsive_state: Option<PendingResponsiveState>,
    /// Whether the inline `+` responsive state preset menu is open under the top state bar.
    pub add_responsive_state_menu_open: bool,
    /// Latest canvas viewport width in logical points.
    pub preview_viewport_width: f64,
    /// Latest measured rendered `(width, height)` of the selected node for smart constraint defaults.
    pub selected_node_size: Option<(f64, f64)>,
}

impl InspectorUiState {
    pub fn on_selection_changed(
        &mut self,
        node: Option<&RenderNode>,
        selected_property: Option<&str>,
    ) {
        self.font_menu_open_key = None;
        self.weight_menu_open_key = None;
        self.font_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.icon_menu_open_key = None;
        self.icon_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.style_menu_open_key = None;
        self.style_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.theme_token_menu_open = None;
        self.theme_token_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.trigger_target_menu_open_key = None;
        self.trigger_target_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.state_menu_open = false;
        self.state_prop_menu_open = false;
        self.add_responsive_state_menu_open = false;
        self.focused_edge_prop = None;
        self.state_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.armed_state_overrides.clear();
        self.live_state_bp.clear();
        self.pending_responsive_state = None;
        self.selected_keyframe.clear();
        self.expanded_color_pickers.clear();
        self.hsv_cache.clear();
        self.color_last_synced_hex.clear();
        let Some(n) = node else {
            self.selected_node_key = None;
            return;
        };
        let node_key = editable_node_id(n).to_string();
        let has_valid_state = self
            .selected_node_state
            .get(&node_key)
            .is_some_and(|st| match st {
                None => true,
                Some(name) => n.states.iter().any(|s| s.name == *name),
            });
        if !has_valid_state {
            let initial_state = n.states.iter().find(|s| s.active).map(|s| s.name.clone());
            self.selected_node_state
                .insert(node_key.clone(), initial_state);
        }
        let category = if let Some(prop) = selected_property {
            InspectorCategory::for_prop(&n.kind, prop)
        } else {
            self.category_by_node
                .get(&node_key)
                .copied()
                .unwrap_or_else(|| {
                    InspectorCategory::for_kind(&n.kind)
                        .first()
                        .copied()
                        .unwrap_or_default()
                })
        };
        let category = category.resolve_for_kind(&n.kind);
        self.active_category = category;
        self.category_by_node.insert(node_key.clone(), category);
        self.selected_node_key = Some(node_key);
    }

    pub fn active_node_state(&self, node: &RenderNode) -> Option<String> {
        let node_key = editable_node_id(node);
        match self.selected_node_state.get(node_key) {
            Some(Some(name))
                if node.states.iter().any(|s| s.name == *name)
                    || self
                        .pending_responsive_state
                        .as_ref()
                        .is_some_and(|p| p.matches(node_key, name)) =>
            {
                Some(name.clone())
            }
            _ => None,
        }
    }

    pub fn set_node_state(&mut self, node_id: &str, state_name: Option<String>) {
        if self.pending_responsive_state.as_ref().is_some_and(|p| {
            p.node_id != node_id || state_name.as_deref() != Some(p.state_name.as_str())
        }) {
            self.pending_responsive_state = None;
        }
        self.selected_node_state
            .insert(node_id.to_string(), state_name);
        self.state_menu_open = false;
        self.state_prop_menu_open = false;
        self.add_responsive_state_menu_open = false;
        self.focused_edge_prop = None;
        self.state_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.armed_state_overrides.clear();
        self.live_state_bp.clear();
        self.font_menu_open_key = None;
        self.weight_menu_open_key = None;
        self.icon_menu_open_key = None;
        self.style_menu_open_key = None;
        self.trigger_target_menu_open_key = None;
        self.expanded_color_pickers.clear();
        self.hsv_cache.clear();
        self.color_last_synced_hex.clear();
    }

    pub fn set_category(&mut self, category: InspectorCategory) {
        self.active_category = category;
        if let Some(node_key) = &self.selected_node_key {
            self.category_by_node.insert(node_key.clone(), category);
        }
        self.font_menu_open_key = None;
        self.weight_menu_open_key = None;
        self.font_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.style_menu_open_key = None;
        self.style_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.theme_token_menu_open = None;
        self.theme_token_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.trigger_target_menu_open_key = None;
        self.trigger_target_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.add_responsive_state_menu_open = false;
        self.expanded_color_pickers.clear();
    }

    pub fn toggle_style_menu(&mut self, key: &str) {
        if self.style_menu_open_key.as_deref() == Some(key) {
            self.style_menu_open_key = None;
        } else {
            self.style_menu_open_key = Some(key.to_string());
        }
        self.style_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
    }

    pub fn selected_theme_token(&self, category: TokenCategory) -> Option<&str> {
        match category {
            TokenCategory::Color => self.selected_theme_color.as_deref(),
            TokenCategory::Space => self.selected_theme_space.as_deref(),
            TokenCategory::Radius => self.selected_theme_radius.as_deref(),
        }
    }

    pub fn set_selected_theme_token(&mut self, category: TokenCategory, name: Option<String>) {
        match category {
            TokenCategory::Color => self.selected_theme_color = name,
            TokenCategory::Space => self.selected_theme_space = name,
            TokenCategory::Radius => self.selected_theme_radius = name,
        }
    }

    pub fn toggle_theme_token_menu(&mut self, category: TokenCategory) {
        if self.theme_token_menu_open == Some(category) {
            self.theme_token_menu_open = None;
        } else {
            self.theme_token_menu_open = Some(category);
        }
        self.theme_token_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
    }

    pub fn toggle_icon_menu(&mut self, key: &str) {
        if self.icon_menu_open_key.as_deref() == Some(key) {
            self.icon_menu_open_key = None;
        } else {
            self.icon_menu_open_key = Some(key.to_string());
        }
        self.icon_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
    }

    pub fn toggle_trigger_target_menu(&mut self, key: &str) {
        if self.trigger_target_menu_open_key.as_deref() == Some(key) {
            self.trigger_target_menu_open_key = None;
        } else {
            self.trigger_target_menu_open_key = Some(key.to_string());
        }
        self.trigger_target_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
    }

    pub fn selected_keyframe(&self, node_id: &str, len: usize) -> usize {
        if len == 0 {
            0
        } else {
            self.selected_keyframe
                .get(node_id)
                .copied()
                .unwrap_or(0)
                .min(len - 1)
        }
    }

    pub fn set_selected_keyframe(&mut self, node_id: &str, index: usize) {
        self.selected_keyframe.insert(node_id.to_string(), index);
    }

    pub fn expand_color_picker(&mut self, picker_key: impl Into<String>) {
        let key = picker_key.into();
        self.color_last_synced_hex.remove(&key);
        self.expanded_color_pickers.insert(key);
    }

    pub fn toggle_color_picker(&mut self, picker_key: &str) {
        if self.expanded_color_pickers.contains(picker_key) {
            self.expanded_color_pickers.remove(picker_key);
        } else {
            self.color_last_synced_hex.remove(picker_key);
            self.expanded_color_pickers.insert(picker_key.to_string());
        }
    }

    pub fn sync_color_picker_external(
        &mut self,
        picker_key: &str,
        current_hex: &str,
    ) -> (f32, f32, f32) {
        let changed = self
            .color_last_synced_hex
            .get(picker_key)
            .is_none_or(|prev| !prev.eq_ignore_ascii_case(current_hex));
        if changed {
            let rgba = theme::parse_hex_rgba(current_hex).unwrap_or(gpui::Rgba {
                r: 0.15,
                g: 0.39,
                b: 0.92,
                a: 1.0,
            });
            let hsv = theme::rgb_to_hsv(rgba);
            self.hsv_cache.insert(picker_key.to_string(), hsv);
            self.color_last_synced_hex
                .insert(picker_key.to_string(), current_hex.to_string());
            hsv
        } else {
            *self.hsv_cache.get(picker_key).unwrap_or(&(0.6, 0.7, 0.9))
        }
    }
}

/// Slider drag targets handled at root window level for silky 120fps drag-outside-bounds tracking.
#[derive(Debug, Clone)]
pub enum SliderTarget {
    Weight {
        node_id: String,
        prop: String,
        steps: Vec<RefinelWeight>,
    },
    NodeNumber {
        node_id: String,
        prop: String,
        min: f64,
        max: f64,
        percent: bool,
    },
    TokenNumber {
        category: TokenCategory,
        token_name: String,
        min: f64,
        max: f64,
    },
    MotionKeyframe {
        node_id: String,
        keyframe_index: usize,
        channel: KeyframeChannel,
        min: f64,
        max: f64,
    },
    BgAlpha {
        node_id: String,
        prop: String,
        base_hex: String,
    },
    GradientAngle {
        node_id: String,
        prop: String,
    },
    GradientStopPosition {
        node_id: String,
        prop: String,
        stop_index: usize,
    },
    StateViewportBreakpoint {
        node_id: String,
        state_name: String,
        condition: ViewportCondition,
        slot: &'static str,
    },
}

/// HSV color picker drag targets handled at root window level.
#[derive(Debug, Clone)]
pub enum ColorTarget {
    LiteralNodeProp {
        picker_key: String,
        node_id: String,
        prop: String,
    },
    TokenColor {
        picker_key: String,
        token_name: String,
        is_dark: bool,
        other_hex: String,
    },
    GradientStop {
        picker_key: String,
        node_id: String,
        prop: String,
        stop_index: usize,
    },
}

pub struct InspectorCallbacks {
    pub on_toggle_presentation: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_start_popover_drag: Rc<dyn Fn(Point<Pixels>, &mut Window, &mut gpui::App)>,
    pub on_select_category: Rc<dyn Fn(InspectorCategory, &mut Window, &mut gpui::App)>,
    pub on_select_node_state: Rc<dyn Fn(String, Option<String>, &mut Window, &mut gpui::App)>,
    pub on_arm_responsive_state:
        Rc<dyn Fn(String, String, ViewportCondition, bool, &mut Window, &mut gpui::App)>,
    pub on_toggle_responsive_state_menu: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_add_interaction_state:
        Rc<dyn Fn(String, refinel_core::InteractionQueryKind, &mut Window, &mut gpui::App)>,
    pub on_remove_node_state: Rc<dyn Fn(String, String, &mut Window, &mut gpui::App)>,
    pub on_select_gradient_stop: Rc<dyn Fn(String, usize, &mut Window, &mut gpui::App)>,
    pub on_cache_gradient: Rc<
        dyn Fn(String, f64, Vec<refinel_core::ResolvedGradientStop>, &mut Window, &mut gpui::App),
    >,
    pub on_set_individual_mode: Rc<dyn Fn(String, bool, bool, &mut Window, &mut gpui::App)>,
    pub on_set_focused_edge_prop: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_prop_state_override:
        Rc<dyn Fn(String, String, String, bool, &mut Window, &mut gpui::App)>,
    pub on_toggle_state_prop_menu: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_state_menu: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_edit_style: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_select_style: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_select_theme_color_mode: Rc<dyn Fn(bool, &mut Window, &mut gpui::App)>,
    pub on_toggle_theme_token_menu: Rc<dyn Fn(TokenCategory, &mut Window, &mut gpui::App)>,
    pub on_select_theme_token: Rc<dyn Fn(TokenCategory, String, &mut Window, &mut gpui::App)>,
    pub on_add_theme_token: Rc<dyn Fn(TokenCategory, &mut Window, &mut gpui::App)>,
    pub on_delete_theme_token: Rc<dyn Fn(TokenCategory, String, &mut Window, &mut gpui::App)>,
    pub on_toggle_weight_menu: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_set_weight_custom: Rc<dyn Fn(String, bool, &mut Window, &mut gpui::App)>,
    pub on_toggle_font_menu: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_icon_menu: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_style_menu: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_trigger_target_menu: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_pick_icon: Rc<dyn Fn(String, String, String, String, &mut Window, &mut gpui::App)>,
    pub on_open_font_menu: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_pick_custom_font:
        Rc<dyn Fn(String, String, String, String, &mut Window, &mut gpui::App)>,
    pub on_toggle_color_picker: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_commit_ops: Rc<dyn Fn(Vec<RewriteOp>, &mut Window, &mut gpui::App)>,
    pub on_start_slider_drag:
        Rc<dyn Fn(SliderTarget, Bounds<Pixels>, &MouseDownEvent, &mut Window, &mut gpui::App)>,
    pub on_start_hsv_sv_drag:
        Rc<dyn Fn(ColorTarget, Bounds<Pixels>, &MouseDownEvent, &mut Window, &mut gpui::App)>,
    pub on_start_hsv_hue_drag:
        Rc<dyn Fn(ColorTarget, Bounds<Pixels>, &MouseDownEvent, &mut Window, &mut gpui::App)>,
    pub on_start_curve_drag:
        Rc<dyn Fn(String, usize, Bounds<Pixels>, &MouseDownEvent, &mut Window, &mut gpui::App)>,
    pub on_replay_animation: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_animation_pause: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_motion_select_keyframe: Rc<dyn Fn(String, usize, &mut Window, &mut gpui::App)>,
    pub on_motion_update_keyframes:
        Rc<dyn Fn(String, Vec<AnimationKeyframe>, Option<usize>, &mut Window, &mut gpui::App)>,
    pub on_send_node_ai: Rc<dyn Fn(String, String, &mut Window, &mut gpui::App)>,
    pub on_cancel_node_ai: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_clear_node_ai: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_open_ai_settings: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_open_component_tab: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_set_component_param:
        Rc<dyn Fn(String, refinel_core::RuntimeValue, &mut Window, &mut gpui::App)>,
}

/// Keyed inspector `StudioTextInput` entities + current drafts so every text/numeric/hex field
/// renders natively in GPUI with full IME and keyboard support.
pub struct InspectorInputs<'a> {
    pub entities: &'a HashMap<String, Entity<StudioTextInput>>,
    pub drafts: &'a HashMap<String, String>,
    pub node_ai_input: &'a Entity<StudioTextInput>,
    pub node_ai_draft: &'a str,
    pub icon_search_input: &'a Entity<StudioTextInput>,
    pub icon_search_query: &'a str,
    pub style_search_input: &'a Entity<StudioTextInput>,
    pub style_search_query: &'a str,
    pub trigger_target_search_input: &'a Entity<StudioTextInput>,
    pub trigger_target_search_query: &'a str,
}

/// Renders the scrollable content for a project-level resource editor (`Styles` / `Theme` /
/// `Assets`) hosted inside the left drawer.
#[allow(clippy::too_many_arguments)]
pub fn render_resource_editor(
    kind: LeftDrawerKind,
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    panel_width: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let Some(snapshot) = client.snapshot.as_ref() else {
        return div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .child(lucide_icon(Icon::Wifi, 22.0, theme.text_secondary))
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme.text_secondary)
                    .child("未接続"),
            )
            .into_any_element();
    };
    let card_outer_w = (panel_width - 24.0).max(120.0);
    let card_inner_w = (card_outer_w - 24.0).max(96.0);
    match kind {
        LeftDrawerKind::Styles => render_style_editor(
            client,
            &snapshot.tokens,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_outer_w,
            card_inner_w,
            inputs,
            callbacks,
        ),
        LeftDrawerKind::Theme => render_theme_editor(
            client,
            &snapshot.tokens,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_outer_w,
            card_inner_w,
            inputs,
            callbacks,
        ),
        LeftDrawerKind::Assets => render_assets_editor(
            &snapshot.tokens,
            theme,
            fonts,
            card_outer_w,
            inputs,
            callbacks,
        ),
        _ => div().into_any_element(),
    }
}

/// Renders the full Inspector body inside either the draggable floating Popover (`336px`)
/// or the inset Side Panel docked in the right-hand sidebar.
#[allow(clippy::too_many_arguments)]
pub fn render_inspector(
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    animation_paused: bool,
    presentation: InspectorPresentation,
    panel_width: f32,
    scroll_handle: &ScrollHandle,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let is_popover = presentation == InspectorPresentation::Popover;
    let card_outer_w = (panel_width - 24.0).max(120.0);
    let card_inner_w = (card_outer_w - 24.0).max(96.0);

    let mut root = div()
        .id("refinel_inspector_panel")
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(px(panel_width))
        .bg(if is_popover {
            theme.popover_surface
        } else {
            theme.side_panel_surface
        })
        .when(is_popover, |el| {
            el.h_full()
                .rounded(px(16.0))
                .shadow(theme.popover_shadows())
        })
        .when(!is_popover, |el| el.flex_1().min_h_0())
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

    let Some(snapshot) = client.snapshot.as_ref() else {
        root = root.child(render_disconnected_header(theme, is_popover, callbacks));
        return root
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .child(lucide_icon(Icon::Wifi, 22.0, theme.text_secondary))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_secondary)
                            .child("未接続"),
                    ),
            )
            .into_any_element();
    };

    let Some(node) = client.selected_node() else {
        if let Some(comp_name) = client.active_component_name()
            && let Some(comp) = snapshot
                .tokens
                .components
                .iter()
                .find(|c| c.name == comp_name)
        {
            let editable_params: Vec<_> =
                comp.params.iter().filter(|p| p.kind != "action").collect();
            if !editable_params.is_empty() {
                root = root.child(render_component_preview_header(
                    comp_name, theme, is_popover, callbacks,
                ));
                let active_params = client.active_component_params();
                let mut rows = div().flex().flex_col().gap(px(8.0)).w_full();
                for param in editable_params {
                    let pname = param.name.clone();
                    if param.kind == "bool" {
                        let current = match active_params.get(&param.name) {
                            Some(refinel_core::RuntimeValue::Bool(b)) => *b,
                            _ => param.default_preview.as_deref() != Some("false"),
                        };
                        let on_set = Rc::clone(&callbacks.on_set_component_param);
                        let pn = pname.clone();
                        let seg_key = format!("comp_param_bool:{comp_name}:{pname}");
                        let seg = widgets::segmented_control(
                            "comp_param_bool",
                            &seg_key,
                            &["オフ", "オン"],
                            usize::from(current),
                            card_inner_w,
                            26.0,
                            11.5,
                            false,
                            SegmentStyle::Accent,
                            theme,
                            motion,
                            move |idx, window, cx| {
                                on_set(
                                    pn.clone(),
                                    refinel_core::RuntimeValue::Bool(idx == 1),
                                    window,
                                    cx,
                                );
                            },
                        )
                        .into_any_element();
                        rows = rows.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_secondary)
                                        .child(pname),
                                )
                                .child(seg),
                        );
                    } else {
                        let key = format!("comp_param:{comp_name}:{pname}");
                        if let Some(entity) = inputs.entities.get(&key) {
                            rows = rows.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.text_secondary)
                                            .child(pname),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .rounded(px(7.0))
                                            .bg(theme.recessed_fill)
                                            .child(entity.clone()),
                                    ),
                            );
                        }
                    }
                }
                let card = inspector_card(theme, card_outer_w, false, |c| {
                    c.child(editor_section_title("プレビュー値", theme))
                        .child(rows)
                });
                let cards_col = div()
                    .id("refinel_inspector_scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(scroll_handle)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(panel_width))
                            .px(px(12.0))
                            .pt(px(4.0))
                            .pb(px(16.0))
                            .gap(px(10.0))
                            .child(card),
                    );
                return root.child(cards_col).into_any_element();
            }
        }
        root = root.child(render_disconnected_header(theme, is_popover, callbacks));
        return root
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .child(lucide_icon(Icon::Pointer, 24.0, theme.text_secondary))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_secondary)
                            .child("要素を選択"),
                    ),
            )
            .into_any_element();
    };

    let selected_state = ui_state.active_node_state(node);
    let base_edit_id = editable_node_id(node).to_string();
    let (base_edit_node, _) = resolve_editing_node(node, None);
    let (state_edit_node, state_overridden_props) = if let Some(sname) = selected_state.as_deref() {
        let (snode, overridden) = resolve_editing_node(node, Some(sname));
        let is_pending = ui_state
            .pending_responsive_state
            .as_ref()
            .is_some_and(|p| p.matches(&base_edit_id, sname));
        if is_pending && overridden.is_none() {
            let mut virtual_node = base_edit_node.clone();
            virtual_node.id = state_target_node_id(&base_edit_id, sname);
            virtual_node.source_id = None;
            (Some(virtual_node), Some(HashSet::new()))
        } else {
            (Some(snode), overridden)
        }
    } else {
        (None, None)
    };

    let is_root = !client.is_component_tab_active() && client.is_root_node(&node.id);
    root = root.child(render_selected_node_header(
        node, client, theme, is_popover, callbacks,
    ));

    if !matches!(
        node.kind.as_str(),
        "if" | "for" | "alert" | "tab" | "option" | "disclosure-header"
    ) {
        root = root.child(render_node_state_bar(
            node,
            is_root,
            selected_state.as_deref(),
            ui_state,
            card_outer_w,
            theme,
            motion,
            callbacks,
        ));
    }

    if let (Some(sname), Some(snode)) = (selected_state.as_deref(), state_edit_node.as_ref()) {
        // State tab shows ONLY properties overridden for this state plus a `+ 項目を追加` button.
        root = root.child(div().h(px(10.0)).flex_shrink_0());

        let mut cards_inner = div()
            .flex()
            .flex_col()
            .w(px(panel_width))
            .px(px(12.0))
            .pb(px(16.0))
            .gap(px(10.0));

        let empty_overridden = HashSet::new();
        let overridden_set = state_overridden_props.as_ref().unwrap_or(&empty_overridden);

        let is_persisted_state = node.states.iter().any(|s| s.name == sname);
        let pending_cond = ui_state
            .pending_responsive_state
            .as_ref()
            .filter(|p| p.matches(&base_edit_id, sname))
            .map(|p| p.condition);
        if let Some(cond) = ui_state
            .live_state_bp
            .get(&(base_edit_id.clone(), sname.to_string()))
            .copied()
            .or(pending_cond)
            .or_else(|| {
                node.states
                    .iter()
                    .find(|s| s.name == sname)
                    .and_then(|s| ViewportCondition::parse(&s.condition_source))
            })
        {
            cards_inner = cards_inner.child(render_responsive_state_condition_card(
                &base_edit_id,
                sname,
                cond,
                is_persisted_state,
                theme,
                fonts,
                motion,
                card_outer_w,
                card_inner_w,
                inputs,
                callbacks,
            ));
        }

        let style_active = state_prop_is_active(
            overridden_set,
            &ui_state.armed_state_overrides,
            &base_edit_id,
            sname,
            "style",
        );
        if style_active && !matches!(node.kind.as_str(), "if" | "for" | "alert") {
            cards_inner = cards_inner.child(render_style_picker_card(
                snode,
                &base_edit_id,
                Some(sname),
                &snapshot.tokens.styles,
                ui_state,
                theme,
                card_outer_w,
                card_inner_w,
                inputs,
                callbacks,
            ));
        }

        let is_root = !client.is_component_tab_active() && client.is_root_node(&node.id);
        let active_slots = state_override_slots(
            snode,
            overridden_set,
            &ui_state.armed_state_overrides,
            &base_edit_id,
            sname,
            is_root,
        );
        for slot in &active_slots {
            let focused = client.selected_property.as_deref() == Some(slot.name.as_str());
            cards_inner = cards_inner.child(render_property_card(
                snode,
                &base_edit_id,
                Some(sname),
                slot,
                &snapshot.tokens,
                client,
                ui_state,
                theme,
                preview_is_dark,
                fonts,
                motion,
                card_outer_w,
                card_inner_w,
                focused,
                inputs,
                callbacks,
            ));
        }

        let available_groups = available_state_override_groups(
            &base_edit_node,
            overridden_set,
            &ui_state.armed_state_overrides,
            &base_edit_id,
            sname,
            is_root,
            !snapshot.tokens.styles.is_empty(),
        );
        if !available_groups.is_empty() {
            cards_inner = cards_inner.child(render_add_state_prop_section(
                &node.kind,
                &base_edit_id,
                sname,
                &available_groups,
                ui_state.state_prop_menu_open,
                card_outer_w,
                theme,
                callbacks,
            ));
        }

        // Remove state button at bottom of state override tab
        let on_rm_state = Rc::clone(&callbacks.on_remove_node_state);
        let bid_rm = base_edit_id.clone();
        let st_rm = sname.to_string();
        cards_inner = cards_inner.child(
            div()
                .id(SharedString::from(format!(
                    "remove_state_btn:{base_edit_id}:{sname}"
                )))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .w(px(card_outer_w))
                .h(px(28.0))
                .rounded(px(8.0))
                .text_color(theme.text_tertiary)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_rm_state(bid_rm.clone(), st_rm.clone(), window, cx);
                })
                .child(lucide_icon(Icon::Trash, 12.0, theme.text_tertiary))
                .child(div().text_size(px(11.5)).child("この状態を削除")),
        );

        let cards_col = div()
            .id("refinel_inspector_scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(scroll_handle)
            .child(cards_inner);

        root = root.child(cards_col);
        root = root.child(render_node_ai_footer(
            node, client, theme, fonts, inputs, callbacks,
        ));
        return root.into_any_element();
    }

    let has_style_binding = base_edit_node
        .props
        .iter()
        .any(|prop| prop.name == "style" && matches!(prop.value, ResolvedPropValue::String { .. }));
    if !matches!(
        node.kind.as_str(),
        "if" | "for" | "alert" | "tab" | "option" | "disclosure-header"
    ) && (!snapshot.tokens.styles.is_empty() || has_style_binding)
    {
        root = root.child(
            div()
                .w_full()
                .px(px(12.0))
                .pt(px(2.0))
                .pb(px(6.0))
                .flex_shrink_0()
                .child(render_style_picker_card(
                    &base_edit_node,
                    &base_edit_id,
                    None,
                    &snapshot.tokens.styles,
                    ui_state,
                    theme,
                    card_outer_w,
                    card_inner_w,
                    inputs,
                    callbacks,
                )),
        );
    }

    // Photoshop-style category tab bar (`テキスト` / `見た目` / `レイアウト` / `動き`)
    let active_category = ui_state.active_category.resolve_for_kind(&node.kind);
    let tabs = InspectorCategory::for_kind(&node.kind);
    if !tabs.is_empty() {
        root = root.child(render_category_bar(
            node,
            tabs,
            active_category,
            card_outer_w,
            theme,
            motion,
            callbacks,
        ));
    }

    // Clean 10px immutable gap below fixed header/tabs so scrolled cards never collide
    root = root.child(div().h(px(10.0)).flex_shrink_0());

    // Scrollable property cards list (explicit width prevents Taffy from shrinking cards inside scroll!)
    let mut cards_inner = div()
        .flex()
        .flex_col()
        .w(px(panel_width))
        .px(px(12.0))
        .pb(px(16.0))
        .gap(px(10.0));

    // Unified `並び方` card (`縦並び` / `横並び` / `グリッド`, with inline `列数` on `grid`)
    if active_category == InspectorCategory::Layout
        && matches!(node.kind.as_str(), "vstack" | "hstack" | "grid")
    {
        cards_inner = cards_inner.child(render_container_layout_card(
            &base_edit_node,
            &node.states,
            &snapshot.tokens,
            client,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_outer_w,
            card_inner_w,
            inputs,
            callbacks,
        ));
    }

    if active_category == InspectorCategory::Motion {
        cards_inner = cards_inner.child(render_motion_editor(
            &base_edit_node,
            client,
            ui_state,
            theme,
            fonts,
            motion,
            card_outer_w,
            card_inner_w,
            animation_paused,
            inputs,
            callbacks,
        ));
    } else {
        let is_root = !client.is_component_tab_active() && client.is_root_node(&node.id);
        let in_flex_stack = !is_root && parent_is_flex_stack(&snapshot.tree, &node.id);
        let slots = category_prop_slots_with_context(
            &base_edit_node,
            active_category,
            is_root,
            in_flex_stack,
        );
        let has_unified_size = active_category == InspectorCategory::Layout
            && !is_root
            && !matches!(
                node.kind.as_str(),
                "if" | "for"
                    | "alert"
                    | "sheet"
                    | "dialog"
                    | "tab"
                    | "option"
                    | "disclosure-header"
            );
        let has_container_layout = active_category == InspectorCategory::Layout
            && matches!(node.kind.as_str(), "vstack" | "hstack" | "grid");
        let has_composite_extras = match active_category {
            InspectorCategory::Appearance => node_supports_effects(&base_edit_node.kind),
            InspectorCategory::Layout => {
                (!is_root && node_supports_transform(&base_edit_node.kind))
                    || has_unified_size
                    || has_container_layout
            }
            InspectorCategory::Text => node_supports_typography_details(&base_edit_node.kind),
            InspectorCategory::Motion => false,
        };

        let italic_slot = slots.iter().find(|s| s.name == "italic");
        let tabular_slot = slots.iter().find(|s| s.name == "tabular-nums");
        let unified_typo_precheck = active_category == InspectorCategory::Text
            && node_supports_typography_details(&base_edit_node.kind);
        let combine_text_toggles = active_category == InspectorCategory::Text
            && !unified_typo_precheck
            && italic_slot.is_some()
            && tabular_slot.is_some()
            && !matches!(
                italic_slot
                    .and_then(|s| s.prop.as_ref())
                    .map(|p| &p.provenance),
                Some(PropProvenance::Expression { .. })
            )
            && !matches!(
                tabular_slot
                    .and_then(|s| s.prop.as_ref())
                    .map(|p| &p.provenance),
                Some(PropProvenance::Expression { .. })
            );

        let rendered_slots: Vec<&PropertySlot> = slots
            .iter()
            .filter(|slot| {
                if has_unified_size
                    && matches!(slot.name.as_str(), "width" | "height" | "aspect-ratio")
                {
                    return false;
                }
                if has_container_layout && node.kind == "grid" && slot.name == "columns" {
                    return false;
                }
                if combine_text_toggles && slot.name == "tabular-nums" {
                    return false;
                }
                true
            })
            .collect();

        if rendered_slots.is_empty() && !has_composite_extras {
            cards_inner = cards_inner.child(inspector_card(theme, card_outer_w, false, |d| {
                d.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("編集項目なし"),
                )
            }));
        } else {
            let unified_border = active_category == InspectorCategory::Appearance
                && node_supports_individual_border(&base_edit_node.kind);
            let unified_radius = active_category == InspectorCategory::Appearance
                && node_supports_individual_radius(&base_edit_node.kind);
            let unified_effects = active_category == InspectorCategory::Appearance
                && node_supports_effects(&base_edit_node.kind);
            let unified_transform = active_category == InspectorCategory::Layout
                && !is_root
                && node_supports_transform(&base_edit_node.kind);
            let unified_typo = active_category == InspectorCategory::Text
                && node_supports_typography_details(&base_edit_node.kind);
            let mut rendered_typo_card = false;

            for slot in rendered_slots {
                let pname = slot.name.as_str();
                if combine_text_toggles && pname == "italic" {
                    let focused = matches!(
                        client.selected_property.as_deref(),
                        Some("italic") | Some("tabular-nums")
                    );
                    if let (Some(it_slot), Some(tab_slot)) = (italic_slot, tabular_slot) {
                        cards_inner = cards_inner.child(render_text_style_card(
                            &base_edit_node,
                            it_slot,
                            tab_slot,
                            client,
                            theme,
                            preview_is_dark,
                            card_outer_w,
                            card_inner_w,
                            focused,
                            callbacks,
                        ));
                    }
                    continue;
                }
                if unified_border
                    && matches!(
                        pname,
                        "border-color"
                            | "border-style"
                            | "border-top"
                            | "border-right"
                            | "border-bottom"
                            | "border-left"
                    )
                {
                    continue;
                }
                if unified_radius
                    && matches!(
                        pname,
                        "radius-top"
                            | "radius-bottom"
                            | "radius-top-left"
                            | "radius-top-right"
                            | "radius-bottom-right"
                            | "radius-bottom-left"
                    )
                {
                    continue;
                }
                if unified_effects && matches!(pname, "opacity" | "backdrop-blur" | "blur") {
                    continue;
                }
                if unified_transform && matches!(pname, "scale" | "rotate") {
                    continue;
                }
                if unified_typo
                    && matches!(
                        pname,
                        "line-height"
                            | "letter-spacing"
                            | "underline"
                            | "strikethrough"
                            | "italic"
                            | "tabular-nums"
                            | "text-transform"
                    )
                {
                    continue;
                }
                if active_category == InspectorCategory::Text
                    && base_edit_node.kind == "text"
                    && pname == "max-lines"
                {
                    continue;
                }

                let focused = client.selected_property.as_deref() == Some(pname);
                if unified_border && pname == "border" {
                    let border_focused = focused
                        || matches!(
                            client.selected_property.as_deref(),
                            Some(
                                "border-color"
                                    | "border-style"
                                    | "border-top"
                                    | "border-right"
                                    | "border-bottom"
                                    | "border-left"
                            )
                        );
                    cards_inner = cards_inner.child(render_unified_border_card(
                        &base_edit_node,
                        &snapshot.tokens,
                        client,
                        ui_state,
                        theme,
                        preview_is_dark,
                        fonts,
                        motion,
                        card_outer_w,
                        card_inner_w,
                        border_focused,
                        inputs,
                        callbacks,
                    ));
                    continue;
                }
                if unified_radius && pname == "radius" {
                    let radius_focused = focused
                        || matches!(
                            client.selected_property.as_deref(),
                            Some(
                                "radius-top"
                                    | "radius-bottom"
                                    | "radius-top-left"
                                    | "radius-top-right"
                                    | "radius-bottom-right"
                                    | "radius-bottom-left"
                            )
                        );
                    cards_inner = cards_inner.child(render_unified_radius_card(
                        &base_edit_node,
                        &snapshot.tokens,
                        client,
                        ui_state,
                        theme,
                        preview_is_dark,
                        fonts,
                        card_outer_w,
                        card_inner_w,
                        radius_focused,
                        inputs,
                        callbacks,
                    ));
                    continue;
                }
                cards_inner = cards_inner.child(render_property_card(
                    &base_edit_node,
                    &base_edit_id,
                    None,
                    slot,
                    &snapshot.tokens,
                    client,
                    ui_state,
                    theme,
                    preview_is_dark,
                    fonts,
                    motion,
                    card_outer_w,
                    card_inner_w,
                    focused,
                    inputs,
                    callbacks,
                ));

                if unified_typo && pname == "size" && !rendered_typo_card {
                    rendered_typo_card = true;
                    cards_inner = cards_inner.child(render_typography_details_card(
                        &base_edit_node,
                        client,
                        theme,
                        preview_is_dark,
                        fonts,
                        card_outer_w,
                        inputs,
                        callbacks,
                    ));
                }
            }

            if unified_typo && !rendered_typo_card {
                cards_inner = cards_inner.child(render_typography_details_card(
                    &base_edit_node,
                    client,
                    theme,
                    preview_is_dark,
                    fonts,
                    card_outer_w,
                    inputs,
                    callbacks,
                ));
            }
            if unified_effects {
                cards_inner = cards_inner.child(render_effects_card(
                    &base_edit_node,
                    client,
                    theme,
                    preview_is_dark,
                    fonts,
                    card_outer_w,
                    card_inner_w,
                    inputs,
                    callbacks,
                ));
            }
            if unified_transform {
                cards_inner = cards_inner.child(render_transform_card(
                    &base_edit_node,
                    client,
                    theme,
                    preview_is_dark,
                    fonts,
                    card_outer_w,
                    card_inner_w,
                    inputs,
                    callbacks,
                ));
            }
            if has_unified_size {
                cards_inner = cards_inner.child(render_unified_size_card(
                    &base_edit_node,
                    &node.states,
                    &snapshot.tokens,
                    client,
                    ui_state,
                    theme,
                    preview_is_dark,
                    fonts,
                    motion,
                    card_outer_w,
                    card_inner_w,
                    inputs,
                    callbacks,
                ));
            }
        }
    }

    let cards_col = div()
        .id("refinel_inspector_scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .track_scroll(scroll_handle)
        .child(cards_inner);

    root = root.child(cards_col);

    root = root.child(render_node_ai_footer(
        node, client, theme, fonts, inputs, callbacks,
    ));

    root.into_any_element()
}

fn render_popover_grabber(theme: &ResolvedTheme, callbacks: &InspectorCallbacks) -> AnyElement {
    let on_drag = Rc::clone(&callbacks.on_start_popover_drag);
    div()
        .id("popover_grabber")
        .w_full()
        .h(px(16.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_grab()
        .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
            cx.stop_propagation();
            on_drag(ev.position, window, cx);
        })
        .child(
            div()
                .w(px(34.0))
                .h(px(4.0))
                .rounded_full()
                .bg(theme.grabber_fill),
        )
        .into_any_element()
}

fn render_presentation_toggle_button(
    is_popover: bool,
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let on_toggle = Rc::clone(&callbacks.on_toggle_presentation);
    let toggle_icon = if is_popover {
        Icon::SidebarRight
    } else {
        Icon::FloatPanel
    };
    widgets::icon_circle_button(
        "insp_toggle_pres",
        toggle_icon,
        26.0,
        false,
        true,
        theme,
        move |window, cx| on_toggle(window, cx),
    )
    .into_any_element()
}

fn render_disconnected_header(
    theme: &ResolvedTheme,
    is_popover: bool,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut col = div().flex().flex_col().w_full().flex_shrink_0();
    if is_popover {
        col = col.child(render_popover_grabber(theme, callbacks));
    }
    col.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .w_full()
            .h(px(30.0 + if is_popover { 2.0 } else { 10.0 } + 8.0))
            .px(px(12.0))
            .pt(px(if is_popover { 2.0 } else { 10.0 }))
            .pb(px(8.0))
            .child(render_presentation_toggle_button(
                is_popover, theme, callbacks,
            )),
    )
    .into_any_element()
}

fn render_component_preview_header(
    comp_name: &str,
    theme: &ResolvedTheme,
    is_popover: bool,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut col = div().flex().flex_col().w_full().flex_shrink_0();
    if is_popover {
        col = col.child(render_popover_grabber(theme, callbacks));
    }
    let on_drag = Rc::clone(&callbacks.on_start_popover_drag);
    let mut row = div()
        .id("inspector_top_bar")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .w_full()
        .px(px(12.0))
        .pt(px(if is_popover { 2.0 } else { 10.0 }))
        .pb(px(8.0))
        .flex_shrink_0()
        .overflow_hidden()
        .child(catalog_icon("component", 14.0, theme.text_secondary))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(comp_name.to_string()),
        )
        .child(render_presentation_toggle_button(
            is_popover, theme, callbacks,
        ));
    if is_popover {
        row = row
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                cx.stop_propagation();
                on_drag(ev.position, window, cx);
            });
    }
    col.child(row).into_any_element()
}

fn addable_interaction_states(
    node: &RenderNode,
    is_root: bool,
) -> Vec<refinel_core::InteractionQueryKind> {
    use refinel_core::InteractionQueryKind;
    if is_root
        || matches!(
            node.kind.as_str(),
            "if" | "for" | "divider" | "spacer" | "span" | "spinner"
        )
    {
        return Vec::new();
    }
    let has_tap = node.props.iter().any(|p| p.name == "on-tap");
    let can_hover_press = matches!(
        node.kind.as_str(),
        "button"
            | "text-field"
            | "text-area"
            | "password-field"
            | "toggle"
            | "checkbox"
            | "slider"
            | "select"
            | "date-picker"
            | "box"
            | "vstack"
            | "hstack"
            | "zstack"
    ) || has_tap;
    let can_focus = matches!(
        node.kind.as_str(),
        "text-field" | "text-area" | "password-field"
    );
    let has_cond = |cond: &str| {
        node.states
            .iter()
            .any(|s| s.condition_source.trim() == cond)
    };
    let mut out = Vec::new();
    if can_hover_press && !has_cond("(pressed?)") {
        out.push(InteractionQueryKind::Pressed);
    }
    if can_hover_press && !has_cond("(hovered?)") {
        out.push(InteractionQueryKind::Hovered);
    }
    if can_focus && !has_cond("(focused?)") {
        out.push(InteractionQueryKind::Focused);
    }
    out
}

fn render_selected_node_header(
    node: &RenderNode,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    is_popover: bool,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let raw_label = display_node_label(&node.id, node.source_id.as_deref());
    let label = if raw_label.is_empty() {
        node_kind_display_name(&node.kind).to_string()
    } else {
        raw_label
    };
    let edit_component_name = node
        .component_name
        .as_deref()
        .filter(|name| *name != "__slot" && client.active_component_name() != Some(*name))
        .map(ToOwned::to_owned);

    let mut col = div().flex().flex_col().w_full().flex_shrink_0();
    if is_popover {
        col = col.child(render_popover_grabber(theme, callbacks));
    }

    let on_drag = Rc::clone(&callbacks.on_start_popover_drag);
    let mut row = div()
        .id("inspector_selected_node_title")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .w_full()
        .px(px(12.0))
        .pt(px(if is_popover { 2.0 } else { 10.0 }))
        .pb(px(8.0))
        .flex_shrink_0()
        .overflow_hidden()
        .child(lucide_icon(
            Icon::for_node_kind(&node.kind),
            14.0,
            theme.text_secondary,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(label),
        );

    if is_popover {
        row = row
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                cx.stop_propagation();
                on_drag(ev.position, window, cx);
            });
    }

    if let Some(comp_name) = edit_component_name {
        let on_open = Rc::clone(&callbacks.on_open_component_tab);
        let cname = comp_name.clone();
        row = row.child(
            div()
                .id("inspector_edit_component_btn")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(7.0))
                .bg(theme.control_fill)
                .flex_shrink_0()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_open(cname.clone(), window, cx);
                })
                .child(catalog_icon("component", 11.5, theme.accent))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child(format!("{comp_name} を編集")),
                ),
        );
    }

    row = row.child(render_presentation_toggle_button(
        is_popover, theme, callbacks,
    ));

    col.child(row).into_any_element()
}

fn render_node_ai_footer(
    node: &RenderNode,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let matches_this_node = client.node_ai.node_id.as_deref() == Some(node.id.as_str());
    let is_busy_here = client.node_ai.busy && matches_this_node;
    let is_busy_any = client.node_ai.busy;
    let reply_text = if matches_this_node {
        client.node_ai.last_reply.as_deref()
    } else {
        None
    };
    let error_text = if matches_this_node {
        client.node_ai.last_error.as_deref()
    } else {
        None
    };

    let mut footer = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w_full()
        .min_w_0()
        .gap(px(6.0))
        .px(px(12.0))
        .pt(px(8.0))
        .pb(px(12.0));

    if is_busy_here || reply_text.is_some() || error_text.is_some() {
        let mut status_card = div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(10.0))
            .bg(theme.card_surface)
            .shadow(theme.card_shadows(false));

        let (body_text, body_color) = if is_busy_here {
            let s = client.node_ai.streaming_text.trim();
            if s.is_empty() {
                ("調整中...".to_string(), theme.text_secondary)
            } else {
                (s.to_string(), theme.text_primary)
            }
        } else if let Some(err) = error_text {
            (err.to_string(), theme.text_primary)
        } else {
            (
                reply_text.unwrap_or_default().to_string(),
                theme.text_primary,
            )
        };

        let mut header_row = div()
            .flex()
            .flex_row()
            .items_start()
            .justify_between()
            .gap(px(6.0))
            .w_full()
            .min_w_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_h(px(72.0))
                    .overflow_hidden()
                    .whitespace_normal()
                    .text_size(px(11.5))
                    .line_height(px(16.0))
                    .text_color(body_color)
                    .child(body_text),
            );

        if !is_busy_here {
            let on_clear = Rc::clone(&callbacks.on_clear_node_ai);
            header_row = header_row.child(widgets::icon_circle_button(
                "node_ai_dismiss",
                Icon::CloseX,
                20.0,
                false,
                true,
                theme,
                move |window, cx| on_clear(window, cx),
            ));
        }
        status_card = status_card.child(header_row);

        if is_busy_here && !client.node_ai.active_tools.is_empty() {
            status_card = status_card.child(chat_panel::render_tool_log(
                &client.node_ai.active_tools,
                fonts,
                theme,
            ));
        }

        if error_text.is_some() && !client.ai_config.is_active_backend_configured() {
            let on_open_settings = Rc::clone(&callbacks.on_open_ai_settings);
            status_card = status_card.child(div().flex().flex_row().child(widgets::pill_button(
                "node_ai_open_settings",
                "接続設定を開く",
                Some(Icon::Settings),
                true,
                true,
                true,
                None,
                24.0,
                11.0,
                theme,
                move |window, cx| on_open_settings(window, cx),
            )));
        }

        footer = footer.child(status_card);
    }

    let can_send = !is_busy_any && !inputs.node_ai_draft.trim().is_empty();
    let on_send = Rc::clone(&callbacks.on_send_node_ai);
    let on_cancel = Rc::clone(&callbacks.on_cancel_node_ai);
    let target_node_id = node.id.clone();
    let draft_owned = inputs.node_ai_draft.trim().to_string();

    let action_btn = if is_busy_any {
        div()
            .id("node_ai_cancel_btn")
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .w(px(28.0))
            .h(px(28.0))
            .rounded_full()
            .bg(theme.status_red)
            .shadow(theme.pill_shadows())
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_cancel(window, cx);
            })
            .child(lucide_icon(Icon::StopSquare, 13.0, theme.on_accent))
            .into_any_element()
    } else {
        let mut btn = div()
            .id("node_ai_send_btn")
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .w(px(28.0))
            .h(px(28.0))
            .rounded_full()
            .bg(if can_send {
                theme.accent
            } else {
                theme.control_disabled
            })
            .child(lucide_icon(
                Icon::ArrowUp,
                14.5,
                if can_send {
                    theme.on_accent
                } else {
                    theme.text_tertiary
                },
            ));
        if can_send {
            btn = btn
                .shadow(theme.pill_shadows())
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    if !draft_owned.is_empty() {
                        on_send(target_node_id.clone(), draft_owned.clone(), window, cx);
                    }
                });
        }
        btn.into_any_element()
    };

    let input_bg = if theme.is_dark {
        theme.card_surface
    } else {
        theme.recessed_fill
    };

    footer = footer.child(
        div()
            .flex()
            .flex_row()
            .items_end()
            .gap(px(6.0))
            .w_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(28.0))
                    .rounded(px(9.0))
                    .bg(input_bg)
                    .child(inputs.node_ai_input.clone()),
            )
            .child(action_btn),
    );

    footer.into_any_element()
}

fn render_category_bar(
    node: &RenderNode,
    tabs: &'static [InspectorCategory],
    active: InspectorCategory,
    bar_width: f32,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let selected_idx = tabs.iter().position(|c| *c == active).unwrap_or(0);
    let items: Vec<(Icon, &'static str)> = tabs.iter().map(|c| (c.icon(), c.label())).collect();
    let on_select = Rc::clone(&callbacks.on_select_category);

    div()
        .w_full()
        .px(px(12.0))
        .pt(px(6.0))
        .flex_shrink_0()
        .child(widgets::icon_segmented_control(
            "insp_cat",
            &format!("insp_cat:{}", node.id),
            &items,
            selected_idx,
            bar_width,
            34.0,
            11.0,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                if let Some(&cat) = tabs.get(idx) {
                    on_select(cat, window, cx);
                }
            },
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_container_layout_card(
    node: &RenderNode,
    existing_states: &[refinel_core::RenderNodeState],
    tokens: &TokensSnapshot,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let current_idx = match node.kind.as_str() {
        "hstack" => 1,
        "grid" => 2,
        _ => 0,
    };
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let edit_id = editable_node_id(node).to_string();
    let nid = edit_id.clone();

    inspector_card(theme, card_outer_w, false, |mut card| {
        card = card
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("並び方"),
                    ),
            )
            .child(widgets::segmented_control(
                "stack_axis",
                &format!("axis:{}", node.id),
                &["縦並び", "横並び", "グリッド"],
                current_idx,
                card_inner_w,
                29.0,
                11.0,
                false,
                SegmentStyle::Accent,
                theme,
                motion,
                move |idx, window, cx| {
                    if idx == current_idx {
                        return;
                    }
                    let target_kind = match idx {
                        1 => "hstack",
                        2 => "grid",
                        _ => "vstack",
                    };
                    on_commit(
                        vec![RewriteOp::SetContainerLayout {
                            node_id: nid.clone(),
                            kind: target_kind.to_string(),
                        }],
                        window,
                        cx,
                    );
                },
            ));

        if node.kind == "grid" {
            let cols_prop = node.props.iter().find(|p| p.name == "columns").cloned();
            let has_live = live_override_value(client, node, "columns").is_some();
            let inherited = cols_prop.as_ref().is_some_and(prop_is_inherited_style);
            let slot = PropertySlot {
                name: "columns".to_string(),
                prop: cols_prop.clone(),
            };
            let effective = effective_slot_value(client, node, &slot, preview_is_dark);

            let mut cols_header = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child("列数"),
                );
            if !inherited && cols_prop.is_some() {
                let on_reset = Rc::clone(&callbacks.on_commit_ops);
                let reset_nid = edit_id.clone();
                cols_header = cols_header.child(widgets::icon_circle_button(
                    format!("del:{}:columns", node.id),
                    Icon::RotateCcw,
                    22.0,
                    false,
                    true,
                    theme,
                    move |window, cx| {
                        on_reset(
                            vec![RewriteOp::RemoveNodeProp {
                                node_id: reset_nid.clone(),
                                prop: "columns".to_string(),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }

            let cols_body = match cols_prop.as_ref().map(|p| &p.provenance) {
                Some(PropProvenance::Expression { source }) => {
                    if let Some(rule) = ResponsiveNumericRule::parse(source) {
                        render_responsive_expression_bridge(
                            node,
                            "columns",
                            &rule,
                            &effective,
                            existing_states,
                            theme,
                            preview_is_dark,
                            fonts,
                            callbacks,
                        )
                    } else {
                        render_expression_editor(
                            "columns",
                            &effective,
                            theme,
                            preview_is_dark,
                            fonts,
                        )
                    }
                }
                _ => render_numeric_editor(
                    node,
                    "columns",
                    &effective,
                    cols_prop.is_some() || has_live,
                    tokens,
                    None,
                    theme,
                    preview_is_dark,
                    fonts,
                    card_inner_w,
                    inputs,
                    callbacks,
                ),
            };

            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .w_full()
                    .child(cols_header)
                    .child(cols_body),
            );
        }

        card
    })
}

#[allow(clippy::too_many_arguments)]
fn render_unified_size_card(
    node: &RenderNode,
    existing_states: &[refinel_core::RenderNodeState],
    tokens: &TokensSnapshot,
    client: &StudioClientState,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node);
    let (measured_w, measured_h) = ui_state.selected_node_size.unwrap_or((320.0, 120.0));
    let smart_w = (measured_w.round() as i64).clamp(40, 1200);
    let smart_h = (measured_h.round() as i64).clamp(24, 1200);

    let extra_specs: [(&str, &str, LiteralValue); 5] = [
        (
            "aspect-ratio",
            "比率",
            LiteralValue::Str("16:9".to_string()),
        ),
        ("min-width", "最小幅", LiteralValue::Int(smart_w.min(160))),
        ("max-width", "最大幅", LiteralValue::Int(smart_w.max(240))),
        ("min-height", "最小高さ", LiteralValue::Int(smart_h.min(64))),
        (
            "max-height",
            "最大高さ",
            LiteralValue::Int(smart_h.max(120)),
        ),
    ];

    let any_size_set = [
        "width",
        "height",
        "aspect-ratio",
        "min-width",
        "max-width",
        "min-height",
        "max-height",
    ]
    .iter()
    .any(|p| {
        node.props.iter().any(|prop| prop.name == *p)
            || live_override_value(client, node, p).is_some()
    });

    inspector_card(theme, card_outer_w, false, |mut card| {
        card = card.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .min_h(px(24.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(if any_size_set {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if any_size_set {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .child("サイズ"),
                ),
        );

        // Primary width & height controls
        for (prop, label) in [("width", "幅"), ("height", "高さ")] {
            let existing = node.props.iter().find(|p| p.name == prop).cloned();
            let has_live = live_override_value(client, node, prop).is_some();
            let inherited = existing.as_ref().is_some_and(prop_is_inherited_style);
            let slot = PropertySlot {
                name: prop.to_string(),
                prop: existing.clone(),
            };
            let effective = effective_slot_value(client, node, &slot, preview_is_dark);

            let mut row_header = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(label),
                );
            if !inherited && existing.is_some() {
                let on_reset = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop.to_string();
                row_header = row_header.child(widgets::icon_circle_button(
                    format!("del:{}:{prop}", node.id),
                    Icon::RotateCcw,
                    22.0,
                    false,
                    true,
                    theme,
                    move |window, cx| {
                        on_reset(
                            vec![RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }

            let editor = match existing.as_ref().map(|p| &p.provenance) {
                Some(PropProvenance::Expression { source }) => {
                    if let Some(rule) = ResponsiveNumericRule::parse(source) {
                        render_responsive_expression_bridge(
                            node,
                            prop,
                            &rule,
                            &effective,
                            existing_states,
                            theme,
                            preview_is_dark,
                            fonts,
                            callbacks,
                        )
                    } else {
                        render_expression_editor(prop, &effective, theme, preview_is_dark, fonts)
                    }
                }
                _ => render_size_editor(
                    node,
                    prop,
                    &effective,
                    existing.is_some() || has_live,
                    existing.is_some(),
                    tokens,
                    theme,
                    preview_is_dark,
                    fonts,
                    motion,
                    card_inner_w,
                    inputs,
                    callbacks,
                ),
            };

            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .w_full()
                    .child(row_header)
                    .child(editor),
            );
        }

        // Aspect ratio (always open on `image`, toggleable via `+ 比率` elsewhere) & min/max constraints
        let mut unset_pills = Vec::new();
        for (prop, label, default_lit) in &extra_specs {
            let existing = node.props.iter().find(|p| p.name == *prop).cloned();
            let has_live = live_override_value(client, node, prop).is_some();
            let always_open = node.kind == "image" && *prop == "aspect-ratio";
            if !always_open && existing.is_none() && !has_live {
                unset_pills.push((*prop, *label, default_lit.clone()));
                continue;
            }
            let inherited = existing.as_ref().is_some_and(prop_is_inherited_style);
            let slot = PropertySlot {
                name: (*prop).to_string(),
                prop: existing.clone(),
            };
            let effective = effective_slot_value(client, node, &slot, preview_is_dark);

            let mut row_header = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(*label),
                );
            if !inherited && existing.is_some() {
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = (*prop).to_string();
                row_header = row_header.child(widgets::icon_circle_button(
                    format!("del:{}:{prop}", node.id),
                    Icon::CloseX,
                    22.0,
                    false,
                    true,
                    theme,
                    move |window, cx| {
                        on_commit(
                            vec![RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }

            let editor = match existing.as_ref().map(|p| &p.provenance) {
                Some(PropProvenance::Expression { source }) => {
                    if let Some(rule) = ResponsiveNumericRule::parse(source) {
                        render_responsive_expression_bridge(
                            node,
                            prop,
                            &rule,
                            &effective,
                            existing_states,
                            theme,
                            preview_is_dark,
                            fonts,
                            callbacks,
                        )
                    } else {
                        render_expression_editor(prop, &effective, theme, preview_is_dark, fonts)
                    }
                }
                _ if *prop == "aspect-ratio" => render_aspect_ratio_editor(
                    node,
                    &effective,
                    existing.is_some() || has_live,
                    theme,
                    fonts,
                    card_inner_w,
                    inputs,
                    callbacks,
                ),
                _ => render_dimension_constraint_editor(
                    node,
                    prop,
                    &effective,
                    true,
                    tokens,
                    None,
                    theme,
                    preview_is_dark,
                    fonts,
                    motion,
                    card_inner_w,
                    inputs,
                    callbacks,
                ),
            };

            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .w_full()
                    .child(row_header)
                    .child(editor),
            );
        }

        if !unset_pills.is_empty() {
            let mut pills_row = div().flex().flex_row().flex_wrap().gap(px(6.0)).w_full();
            for (prop, label, default_lit) in unset_pills {
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop.to_string();
                pills_row = pills_row.child(widgets::pill_button(
                    format!("add_constraint:{}:{prop}", node.id),
                    label,
                    Some(Icon::Plus),
                    false,
                    true,
                    false,
                    None,
                    26.0,
                    11.0,
                    theme,
                    move |window, cx| {
                        on_commit(
                            vec![RewriteOp::SetNodePropLiteral {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                value: default_lit.clone(),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }
            card = card.child(pills_row);
        }

        card
    })
}

#[allow(clippy::too_many_arguments)]
fn render_responsive_state_condition_card(
    base_edit_id: &str,
    state_name: &str,
    cond: ViewportCondition,
    is_persisted_state: bool,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let on_remove_commit = Rc::clone(&callbacks.on_commit_ops);
    let on_remove_select = Rc::clone(&callbacks.on_select_node_state);
    let rm_nid = base_edit_id.to_string();
    let rm_sname = state_name.to_string();

    let on_mode_commit = Rc::clone(&callbacks.on_commit_ops);
    let on_mode_arm = Rc::clone(&callbacks.on_arm_responsive_state);
    let mode_nid = base_edit_id.to_string();
    let mode_sname = state_name.to_string();

    inspector_card(theme, card_outer_w, false, |mut card| {
        card = card.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .min_h(px(24.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child("画面幅の条件"),
                )
                .child(widgets::icon_circle_button(
                    format!("del_resp_state:{base_edit_id}:{state_name}"),
                    Icon::CloseX,
                    24.0,
                    false,
                    true,
                    theme,
                    move |window, cx| {
                        if is_persisted_state {
                            on_remove_commit(
                                vec![RewriteOp::RemoveNodeState {
                                    node_id: rm_nid.clone(),
                                    state_name: rm_sname.clone(),
                                }],
                                window,
                                cx,
                            );
                        }
                        on_remove_select(rm_nid.clone(), None, window, cx);
                    },
                )),
        );

        card = card.child(widgets::segmented_control(
            "resp_cond_mode",
            &format!("resp_cond_mode:{base_edit_id}:{state_name}"),
            &["未満", "範囲", "以上"],
            cond.mode_index(),
            card_inner_w,
            27.0,
            11.0,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                if idx == cond.mode_index() {
                    return;
                }
                let next = cond.with_mode(idx);
                if is_persisted_state {
                    on_mode_commit(
                        vec![RewriteOp::SetNodeStateCondition {
                            node_id: mode_nid.clone(),
                            state_name: mode_sname.clone(),
                            when: next.to_expr_spec(),
                        }],
                        window,
                        cx,
                    );
                } else {
                    on_mode_arm(
                        mode_nid.clone(),
                        mode_sname.clone(),
                        next,
                        false,
                        window,
                        cx,
                    );
                }
            },
        ));

        let render_bp_row =
            |label: Option<&'static str>, slot: &'static str, val: f64| -> AnyElement {
                let input_key = format!("state_vp:{base_edit_id}:{state_name}:{slot}");
                let num_box_w = 70.0_f32;
                let gap = 8.0_f32;
                let slider_w = (card_inner_w - num_box_w - gap).max(70.0);
                let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
                let target = SliderTarget::StateViewportBreakpoint {
                    node_id: base_edit_id.to_string(),
                    state_name: state_name.to_string(),
                    condition: cond,
                    slot,
                };
                let mut num_box = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap(px(2.0))
                    .w(px(num_box_w))
                    .h(px(26.0))
                    .px(px(6.0))
                    .rounded(px(7.0))
                    .bg(theme.recessed_fill)
                    .flex_shrink_0();
                if let Some(entity) = inputs.entities.get(&input_key) {
                    num_box = num_box.child(div().flex_1().min_w_0().child(entity.clone()));
                } else {
                    num_box = num_box.child(
                        div()
                            .font_family(fonts.mono())
                            .text_size(px(11.5))
                            .text_color(theme.text_primary)
                            .child(format!("{}", val.round() as i64)),
                    );
                }
                num_box = num_box.child(
                    div()
                        .text_size(px(10.5))
                        .text_color(theme.text_secondary)
                        .child("pt"),
                );

                let slider_row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(gap))
                    .w_full()
                    .child(widgets::swiftui_slider(
                        format!("state_vp_slider:{base_edit_id}:{state_name}:{slot}"),
                        slider_w,
                        val.clamp(240.0, 1600.0),
                        240.0,
                        1600.0,
                        None,
                        true,
                        theme,
                        move |ev, bounds, window, cx| {
                            on_drag(target.clone(), bounds, ev, window, cx);
                        },
                    ))
                    .child(num_box);

                if let Some(text) = label {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .w_full()
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.text_secondary)
                                .child(text),
                        )
                        .child(slider_row)
                        .into_any_element()
                } else {
                    slider_row.into_any_element()
                }
            };

        match cond {
            ViewportCondition::Below { width, .. } | ViewportCondition::AtLeast { width, .. } => {
                card = card.child(render_bp_row(None, "w", width));
            }
            ViewportCondition::Between { min, max, .. } => {
                card = card
                    .child(render_bp_row(Some("下限"), "min", min))
                    .child(render_bp_row(Some("上限"), "max", max));
            }
        }

        card
    })
}

fn inspector_card(
    theme: &ResolvedTheme,
    card_outer_w: f32,
    elevated: bool,
    build: impl FnOnce(gpui::Div) -> gpui::Div,
) -> AnyElement {
    let base = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(px(card_outer_w))
        .p(px(12.0))
        .gap(px(10.0))
        .rounded(px(12.0))
        .bg(theme.card_surface)
        .shadow(theme.card_shadows(elevated))
        .overflow_hidden();
    build(base).into_any_element()
}

fn render_style_option_row(
    id: String,
    label: String,
    selected: bool,
    theme: &ResolvedTheme,
    row_w: f32,
    on_pick: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let base_fill = if selected {
        theme.accent
    } else {
        theme.control_fill
    };
    let fg = if selected {
        theme.on_accent
    } else {
        theme.text_primary
    };
    let mut row = div()
        .id(SharedString::from(id))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .flex_shrink_0()
        .gap(px(6.0))
        .w(px(row_w))
        .h(px(27.0))
        .px(px(9.0))
        .rounded(px(8.0))
        .bg(base_fill)
        .text_size(px(11.5))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .overflow_hidden()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_pick(window, cx);
        })
        .child(div().flex_1().min_w_0().truncate().child(label));
    if selected {
        row = row
            .shadow(theme.pill_shadows())
            .child(lucide_icon(Icon::Check, 12.0, fg));
    }
    row.into_any_element()
}

/// Builds the virtual `RenderNode` edited by property cards when either the base
/// component (`None`) or a specific component state (`Some(state_name)`) is selected.
pub fn resolve_editing_node(
    node: &RenderNode,
    selected_state: Option<&str>,
) -> (RenderNode, Option<HashSet<String>>) {
    let base_props: &[ResolvedProp] = if node.base_props.is_empty() {
        &node.props
    } else {
        &node.base_props
    };
    let Some(state_name) = selected_state else {
        return (
            RenderNode {
                id: node.id.clone(),
                source_id: node.source_id.clone(),
                component_name: node.component_name.clone(),
                kind: node.kind.clone(),
                props: base_props.to_vec(),
                base_props: Vec::new(),
                states: Vec::new(),
                active_branch: node.active_branch,
                tracks_hover: node.tracks_hover,
                tracks_press: node.tracks_press,
                tracks_focus: node.tracks_focus,
                children: node.children.clone(),
            },
            None,
        );
    };
    let Some(state_entry) = node.states.iter().find(|s| s.name == state_name) else {
        return (
            RenderNode {
                id: node.id.clone(),
                source_id: node.source_id.clone(),
                component_name: node.component_name.clone(),
                kind: node.kind.clone(),
                props: base_props.to_vec(),
                base_props: Vec::new(),
                states: Vec::new(),
                active_branch: node.active_branch,
                tracks_hover: node.tracks_hover,
                tracks_press: node.tracks_press,
                tracks_focus: node.tracks_focus,
                children: node.children.clone(),
            },
            None,
        );
    };

    let mut merged = base_props.to_vec();
    let mut overridden = HashSet::new();
    for sp in &state_entry.props {
        if !prop_is_inherited_style(sp) {
            overridden.insert(sp.name.clone());
        }
        if let Some(existing) = merged.iter_mut().find(|p| p.name == sp.name) {
            *existing = sp.clone();
        } else {
            merged.push(sp.clone());
        }
    }

    (
        RenderNode {
            id: state_target_node_id(editable_node_id(node), state_name),
            source_id: None,
            component_name: node.component_name.clone(),
            kind: node.kind.clone(),
            props: merged,
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
            children: Vec::new(),
        },
        Some(overridden),
    )
}

fn state_prop_is_active(
    state_overridden_props: &HashSet<String>,
    armed_state_overrides: &HashSet<(String, String, String)>,
    base_edit_id: &str,
    state_name: &str,
    prop_name: &str,
) -> bool {
    state_overridden_props.contains(prop_name)
        || armed_state_overrides.contains(&(
            base_edit_id.to_string(),
            state_name.to_string(),
            prop_name.to_string(),
        ))
}

/// Returns only the properties overridden or armed for a component state, in deterministic order
/// (`見た目` -> `テキスト` -> `レイアウト` -> any extra state overrides).
pub fn state_override_slots(
    state_node: &RenderNode,
    state_overridden_props: &HashSet<String>,
    armed_state_overrides: &HashSet<(String, String, String)>,
    base_edit_id: &str,
    state_name: &str,
    is_root: bool,
) -> Vec<PropertySlot> {
    if matches!(
        state_node.kind.as_str(),
        "if" | "for" | "alert" | "tab" | "option" | "disclosure-header"
    ) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for category in [
        InspectorCategory::Appearance,
        InspectorCategory::Text,
        InspectorCategory::Layout,
    ] {
        for &name in standard_category_props(&state_node.kind, category) {
            if is_root && matches!(name, "width" | "height" | "aspect-ratio" | "z-index") {
                continue;
            }
            if state_prop_is_active(
                state_overridden_props,
                armed_state_overrides,
                base_edit_id,
                state_name,
                name,
            ) && seen.insert(name.to_string())
            {
                let prop = state_node.props.iter().find(|p| p.name == name).cloned();
                out.push(PropertySlot {
                    name: name.to_string(),
                    prop,
                });
            }
        }
        if category == InspectorCategory::Appearance {
            let std_app = standard_category_props(&state_node.kind, InspectorCategory::Appearance);
            if std_app.contains(&"border")
                && state_prop_is_active(
                    state_overridden_props,
                    armed_state_overrides,
                    base_edit_id,
                    state_name,
                    "border-style",
                )
                && seen.insert("border-style".to_string())
            {
                let prop = state_node
                    .props
                    .iter()
                    .find(|p| p.name == "border-style")
                    .cloned();
                out.push(PropertySlot {
                    name: "border-style".to_string(),
                    prop,
                });
            }
            if std_app.contains(&"shadow") {
                for name in STRUCTURED_SHADOW_PROPS {
                    if state_prop_is_active(
                        state_overridden_props,
                        armed_state_overrides,
                        base_edit_id,
                        state_name,
                        name,
                    ) && seen.insert(name.to_string())
                    {
                        let prop = state_node.props.iter().find(|p| p.name == name).cloned();
                        out.push(PropertySlot {
                            name: name.to_string(),
                            prop,
                        });
                    }
                }
            }
        }
        if category == InspectorCategory::Layout {
            let extra_layout: &[&str] = match state_node.kind.as_str() {
                "grid" => &[
                    "visible",
                    "column-gap",
                    "row-gap",
                    "padding-x",
                    "padding-y",
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                    "margin-x",
                    "margin-y",
                    "margin-top",
                    "margin-right",
                    "margin-bottom",
                    "margin-left",
                    "min-width",
                    "max-width",
                    "min-height",
                    "max-height",
                    "aspect-ratio",
                ],
                "vstack" | "hstack" => &[
                    "visible",
                    "direction",
                    "padding-x",
                    "padding-y",
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                    "margin-x",
                    "margin-y",
                    "margin-top",
                    "margin-right",
                    "margin-bottom",
                    "margin-left",
                    "min-width",
                    "max-width",
                    "min-height",
                    "max-height",
                    "aspect-ratio",
                ],
                "divider" => &[
                    "visible",
                    "margin-x",
                    "margin-y",
                    "margin-top",
                    "margin-right",
                    "margin-bottom",
                    "margin-left",
                    "min-width",
                    "max-width",
                    "min-height",
                    "max-height",
                    "aspect-ratio",
                ],
                _ => &[
                    "visible",
                    "padding-x",
                    "padding-y",
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                    "margin-x",
                    "margin-y",
                    "margin-top",
                    "margin-right",
                    "margin-bottom",
                    "margin-left",
                    "min-width",
                    "max-width",
                    "min-height",
                    "max-height",
                    "aspect-ratio",
                ],
            };
            for &name in extra_layout {
                if is_root
                    && matches!(
                        name,
                        "visible"
                            | "min-width"
                            | "max-width"
                            | "min-height"
                            | "max-height"
                            | "aspect-ratio"
                            | "z-index"
                    )
                {
                    continue;
                }
                if state_prop_is_active(
                    state_overridden_props,
                    armed_state_overrides,
                    base_edit_id,
                    state_name,
                    name,
                ) && seen.insert(name.to_string())
                {
                    let prop = state_node.props.iter().find(|p| p.name == name).cloned();
                    out.push(PropertySlot {
                        name: name.to_string(),
                        prop,
                    });
                }
            }
        }
    }
    for p in &state_node.props {
        if is_excluded_from_fallback_slots(&state_node.kind, &p.name) {
            continue;
        }
        if is_root
            && matches!(
                p.name.as_str(),
                "width"
                    | "height"
                    | "min-width"
                    | "max-width"
                    | "min-height"
                    | "max-height"
                    | "aspect-ratio"
                    | "z-index"
            )
        {
            continue;
        }
        if state_prop_is_active(
            state_overridden_props,
            armed_state_overrides,
            base_edit_id,
            state_name,
            &p.name,
        ) && seen.insert(p.name.clone())
        {
            out.push(PropertySlot {
                name: p.name.clone(),
                prop: Some(p.clone()),
            });
        }
    }
    out
}

/// Groups remaining addable properties for a component state's `+ 項目を追加` menu.
pub fn available_state_override_groups(
    base_node: &RenderNode,
    state_overridden_props: &HashSet<String>,
    armed_state_overrides: &HashSet<(String, String, String)>,
    base_edit_id: &str,
    state_name: &str,
    is_root: bool,
    has_styles: bool,
) -> Vec<(&'static str, Vec<&'static str>)> {
    if matches!(
        base_node.kind.as_str(),
        "if" | "for" | "alert" | "tab" | "option" | "disclosure-header"
    ) {
        return Vec::new();
    }
    let is_expression_prop = |prop_name: &str| {
        base_node
            .props
            .iter()
            .find(|p| p.name == prop_name)
            .is_some_and(|p| matches!(p.provenance, PropProvenance::Expression { .. }))
    };
    let mut groups: Vec<(&'static str, Vec<&'static str>)> = Vec::new();
    let allowed_from_schema: Option<&'static [&'static str]> =
        refinel_core::ast::ViewKind::from_tag(&base_node.kind)
            .map(refinel_core::schema::allowed_props_for_view);
    const EXTRA_STATE_PROPS: [(&str, InspectorCategory); 10] = [
        ("opacity", InspectorCategory::Appearance),
        ("backdrop-blur", InspectorCategory::Appearance),
        ("blur", InspectorCategory::Appearance),
        ("scale", InspectorCategory::Layout),
        ("rotate", InspectorCategory::Layout),
        ("line-height", InspectorCategory::Text),
        ("letter-spacing", InspectorCategory::Text),
        ("max-lines", InspectorCategory::Text),
        ("underline", InspectorCategory::Text),
        ("strikethrough", InspectorCategory::Text),
    ];
    for (label, category) in [
        ("見た目", InspectorCategory::Appearance),
        ("テキスト", InspectorCategory::Text),
        ("レイアウト", InspectorCategory::Layout),
    ] {
        let mut names = Vec::new();
        if category == InspectorCategory::Appearance
            && has_styles
            && !state_prop_is_active(
                state_overridden_props,
                armed_state_overrides,
                base_edit_id,
                state_name,
                "style",
            )
        {
            names.push("style");
        }
        for &name in standard_category_props(&base_node.kind, category) {
            if is_root && matches!(name, "width" | "height" | "aspect-ratio" | "z-index") {
                continue;
            }
            if is_expression_prop(name) {
                continue;
            }
            if !state_prop_is_active(
                state_overridden_props,
                armed_state_overrides,
                base_edit_id,
                state_name,
                name,
            ) {
                names.push(name);
            }
        }
        if category == InspectorCategory::Appearance {
            let std_app = standard_category_props(&base_node.kind, InspectorCategory::Appearance);
            if std_app.contains(&"border")
                && !is_expression_prop("border-style")
                && !state_prop_is_active(
                    state_overridden_props,
                    armed_state_overrides,
                    base_edit_id,
                    state_name,
                    "border-style",
                )
            {
                names.push("border-style");
            }
            if std_app.contains(&"shadow") {
                for name in STRUCTURED_SHADOW_PROPS {
                    if !is_expression_prop(name)
                        && !state_prop_is_active(
                            state_overridden_props,
                            armed_state_overrides,
                            base_edit_id,
                            state_name,
                            name,
                        )
                    {
                        names.push(name);
                    }
                }
            }
        }
        for &(extra, extra_cat) in &EXTRA_STATE_PROPS {
            if extra_cat != category {
                continue;
            }
            if is_root && matches!(extra, "scale" | "rotate") {
                continue;
            }
            let allowed = allowed_from_schema.is_some_and(|list| list.contains(&extra));
            if !allowed || names.contains(&extra) || is_expression_prop(extra) {
                continue;
            }
            if !state_prop_is_active(
                state_overridden_props,
                armed_state_overrides,
                base_edit_id,
                state_name,
                extra,
            ) {
                names.push(extra);
            }
        }
        if category == InspectorCategory::Layout {
            let extra_layout: &[&str] = match base_node.kind.as_str() {
                "grid" => &[
                    "visible",
                    "column-gap",
                    "row-gap",
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                    "margin-top",
                    "margin-right",
                    "margin-bottom",
                    "margin-left",
                    "min-width",
                    "max-width",
                    "min-height",
                    "max-height",
                    "aspect-ratio",
                ],
                "vstack" | "hstack" => &[
                    "visible",
                    "direction",
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                    "margin-top",
                    "margin-right",
                    "margin-bottom",
                    "margin-left",
                    "min-width",
                    "max-width",
                    "min-height",
                    "max-height",
                    "aspect-ratio",
                ],
                "divider" => &[
                    "visible",
                    "margin-top",
                    "margin-right",
                    "margin-bottom",
                    "margin-left",
                    "min-width",
                    "max-width",
                    "min-height",
                    "max-height",
                    "aspect-ratio",
                ],
                _ => &[
                    "visible",
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                    "margin-top",
                    "margin-right",
                    "margin-bottom",
                    "margin-left",
                    "min-width",
                    "max-width",
                    "min-height",
                    "max-height",
                    "aspect-ratio",
                ],
            };
            for &name in extra_layout {
                if is_root
                    && matches!(
                        name,
                        "visible"
                            | "min-width"
                            | "max-width"
                            | "min-height"
                            | "max-height"
                            | "aspect-ratio"
                            | "z-index"
                    )
                {
                    continue;
                }
                if names.contains(&name) || is_expression_prop(name) {
                    continue;
                }
                if !state_prop_is_active(
                    state_overridden_props,
                    armed_state_overrides,
                    base_edit_id,
                    state_name,
                    name,
                ) {
                    names.push(name);
                }
            }
        }
        if !names.is_empty() {
            groups.push((label, names));
        }
    }
    groups
}

#[allow(clippy::too_many_arguments)]
fn render_add_state_prop_section(
    kind: &str,
    base_edit_id: &str,
    state_name: &str,
    groups: &[(&'static str, Vec<&'static str>)],
    menu_open: bool,
    card_outer_w: f32,
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut col = div().flex().flex_col().w(px(card_outer_w)).gap(px(8.0));

    let on_toggle_menu = Rc::clone(&callbacks.on_toggle_state_prop_menu);
    let label_color = if menu_open {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    col = col.child(
        div()
            .id(SharedString::from(format!(
                "state_add_prop_btn:{base_edit_id}:{state_name}"
            )))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .w(px(card_outer_w))
            .h(px(32.0))
            .rounded(px(8.0))
            .text_color(label_color)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_toggle_menu(window, cx);
            })
            .child(lucide_icon(Icon::Plus, 13.0, label_color))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .child("項目を追加"),
            ),
    );

    if menu_open {
        col = col.child(inspector_card(theme, card_outer_w, false, |mut card| {
            for (group_label, prop_names) in groups {
                let mut group_col = div().flex().flex_col().w_full().gap(px(6.0));
                group_col = group_col.child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(*group_label),
                );
                let mut pills = div().flex().flex_row().flex_wrap().gap(px(6.0)).w_full();
                for &prop_name in prop_names {
                    let on_add = Rc::clone(&callbacks.on_toggle_prop_state_override);
                    let bid = base_edit_id.to_string();
                    let st = state_name.to_string();
                    let pname = prop_name.to_string();
                    pills = pills.child(
                        div()
                            .id(SharedString::from(format!(
                                "state_add_opt:{base_edit_id}:{state_name}:{prop_name}"
                            )))
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.control_fill)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                on_add(bid.clone(), st.clone(), pname.clone(), true, window, cx);
                            })
                            .child(prop_display_title(kind, prop_name).to_string()),
                    );
                }
                group_col = group_col.child(pills);
                card = card.child(group_col);
            }
            card
        }));
    }

    col.into_any_element()
}

fn display_node_state_label(name: &str) -> String {
    refinel_core::schema::localize_node_state_label(name, refinel_core::schema::UiLocale::Ja)
}

fn should_use_state_segment_bar(labels: &[&str], width: f32) -> bool {
    if labels.is_empty() || labels.len() > 4 {
        return false;
    }
    let inner_w = (width - 5.0).max(20.0);
    let seg_usable_w = (inner_w / labels.len() as f32) - 10.0;
    if seg_usable_w < 36.0 {
        return false;
    }
    labels.iter().all(|label| {
        let est_w: f32 = label
            .chars()
            .map(|c| if c.is_ascii() { 7.0 } else { 11.8 })
            .sum();
        est_w <= seg_usable_w
    })
}

fn display_state_entry_label(st: &refinel_core::RenderNodeState) -> String {
    if let Some(cond) = ViewportCondition::parse(&st.condition_source) {
        cond.display_label_ja(&st.name)
    } else {
        display_node_state_label(&st.name)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_node_state_bar(
    node: &RenderNode,
    is_root: bool,
    selected_state: Option<&str>,
    ui_state: &InspectorUiState,
    bar_width: f32,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let base_label =
        refinel_core::schema::base_node_state_label(refinel_core::schema::UiLocale::Ja);
    let mut state_entries: Vec<(String, String)> = node
        .states
        .iter()
        .map(|st| (st.name.clone(), display_state_entry_label(st)))
        .collect();
    if let Some(pending) = &ui_state.pending_responsive_state
        && pending.node_id == edit_id
        && !state_entries
            .iter()
            .any(|(name, _)| name == &pending.state_name)
    {
        state_entries.push((
            pending.state_name.clone(),
            pending.condition.display_label_ja(&pending.state_name),
        ));
    }
    let addable_interactions = addable_interaction_states(node, is_root);
    let addable_presets: Vec<&ResponsiveStatePreset> = RESPONSIVE_STATE_PRESETS
        .iter()
        .filter(|preset| {
            find_matching_responsive_state(&node.states, preset).is_none()
                && !ui_state.pending_responsive_state.as_ref().is_some_and(|p| {
                    p.node_id == edit_id
                        && (p.state_name == preset.id || p.state_name == preset.fallback_id)
                })
        })
        .collect();
    let has_add_btn = !addable_presets.is_empty() || !addable_interactions.is_empty();
    let add_btn_w = if has_add_btn { 28.0_f32 } else { 0.0 };
    let add_gap = if has_add_btn { 6.0_f32 } else { 0.0 };
    let main_w = (bar_width - add_btn_w - add_gap).max(100.0);

    let display_labels: Vec<String> = std::iter::once(base_label.to_string())
        .chain(state_entries.iter().map(|(_, label)| label.clone()))
        .collect();
    let labels: Vec<&str> = display_labels.iter().map(String::as_str).collect();
    let selected_idx = selected_state
        .and_then(|name| {
            state_entries
                .iter()
                .position(|(n, _)| n == name)
                .map(|i| i + 1)
        })
        .unwrap_or(0);

    let add_btn_el = has_add_btn.then(|| {
        let on_toggle_add = Rc::clone(&callbacks.on_toggle_responsive_state_menu);
        let active = ui_state.add_responsive_state_menu_open;
        div()
            .id(SharedString::from(format!("resp_add_state_btn:{edit_id}")))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .w(px(28.0))
            .h(px(28.0))
            .rounded(px(9.0))
            .bg(if active {
                theme.accent
            } else {
                theme.recessed_fill
            })
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_toggle_add(window, cx);
            })
            .child(lucide_icon(
                Icon::Plus,
                14.0,
                if active {
                    theme.on_accent
                } else {
                    theme.text_secondary
                },
            ))
    });

    let add_drawer_el = (has_add_btn && ui_state.add_responsive_state_menu_open).then(|| {
        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .w(px(bar_width))
            .p(px(5.0))
            .rounded(px(10.0))
            .bg(theme.recessed_fill);
        for &kind in &addable_interactions {
            let state_id = match kind {
                refinel_core::InteractionQueryKind::Hovered => "hovered",
                refinel_core::InteractionQueryKind::Pressed => "pressed",
                refinel_core::InteractionQueryKind::Focused => "focused",
            };
            let label = display_node_state_label(state_id);
            let on_add = Rc::clone(&callbacks.on_add_interaction_state);
            let nid = edit_id.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "add_istate:{edit_id}:{state_id}"
                    )))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .w_full()
                    .h(px(28.0))
                    .px(px(9.0))
                    .rounded(px(8.0))
                    .bg(theme.control_fill)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_add(nid.clone(), kind, window, cx);
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_secondary)
                            .child("操作状態"),
                    ),
            );
        }
        for preset in &addable_presets {
            let on_arm = Rc::clone(&callbacks.on_arm_responsive_state);
            let nid = edit_id.clone();
            let target_id = target_id_for_responsive_preset(&node.states, preset);
            let cond = preset.condition;
            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "resp_add_preset:{edit_id}:{}",
                        preset.id
                    )))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .w_full()
                    .h(px(28.0))
                    .px(px(9.0))
                    .rounded(px(8.0))
                    .bg(theme.control_fill)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_arm(nid.clone(), target_id.clone(), cond, false, window, cx);
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(preset.label_ja),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_secondary)
                            .child(cond.summary_ja()),
                    ),
            );
        }
        list
    });

    if should_use_state_segment_bar(&labels, main_w) {
        let state_names: Vec<String> = state_entries.into_iter().map(|(n, _)| n).collect();
        let on_select = Rc::clone(&callbacks.on_select_node_state);
        let mut top_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(add_gap))
            .w(px(bar_width))
            .child(widgets::segmented_control(
                "node_state",
                &format!("node_state:{edit_id}"),
                &labels,
                selected_idx,
                main_w,
                28.0,
                11.2,
                false,
                SegmentStyle::Elevated,
                theme,
                motion,
                move |idx, window, cx| {
                    let next = if idx == 0 {
                        None
                    } else {
                        state_names.get(idx - 1).cloned()
                    };
                    on_select(edit_id.clone(), next, window, cx);
                },
            ));
        if let Some(btn) = add_btn_el {
            top_row = top_row.child(btn);
        }
        let mut wrapper = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .w_full()
            .px(px(12.0))
            .pb(px(8.0))
            .flex_shrink_0()
            .child(top_row);
        if let Some(drawer) = add_drawer_el {
            wrapper = wrapper.child(drawer);
        }
        return wrapper.into_any_element();
    }

    let current_label = selected_state
        .and_then(|name| {
            state_entries
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, label)| label.clone())
        })
        .unwrap_or_else(|| base_label.to_string());
    let on_toggle_menu = Rc::clone(&callbacks.on_toggle_state_menu);

    let mut top_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(add_gap))
        .w(px(bar_width))
        .child(
            div()
                .id(SharedString::from(format!("node_state_trigger:{edit_id}")))
                .w(px(main_w))
                .h(px(28.0))
                .px(px(10.0))
                .rounded(px(9.0))
                .bg(theme.recessed_fill)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle_menu(window, cx);
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.2))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(current_label),
                )
                .child(lucide_icon(Icon::ChevronUpDown, 13.0, theme.text_tertiary)),
        );
    if let Some(btn) = add_btn_el {
        top_row = top_row.child(btn);
    }

    let mut wrapper = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w_full()
        .px(px(12.0))
        .pb(px(8.0))
        .flex_shrink_0()
        .child(top_row);
    if let Some(drawer) = add_drawer_el {
        wrapper = wrapper.child(drawer);
    }

    if ui_state.state_menu_open {
        let row_w = (bar_width - 10.0).max(120.0);
        let mut list = div()
            .id(SharedString::from(format!("node_state_drawer:{edit_id}")))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(3.0))
            .w_full()
            .max_h(px(180.0))
            .overflow_y_scroll()
            .track_scroll(&ui_state.state_drawer_scroll)
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

        let base_selected = selected_state.is_none();
        let on_select_base = Rc::clone(&callbacks.on_select_node_state);
        let base_nid = edit_id.clone();
        list = list.child(render_style_option_row(
            format!("node_state_opt:{edit_id}:base"),
            base_label.to_string(),
            base_selected,
            theme,
            row_w,
            move |window, cx| {
                on_select_base(base_nid.clone(), None, window, cx);
            },
        ));

        for (sname_entry, slabel) in &state_entries {
            let is_sel = selected_state == Some(sname_entry.as_str());
            let on_select = Rc::clone(&callbacks.on_select_node_state);
            let nid = edit_id.clone();
            let sname = sname_entry.clone();
            list = list.child(render_style_option_row(
                format!("node_state_opt:{edit_id}:{sname_entry}"),
                slabel.clone(),
                is_sel,
                theme,
                row_w,
                move |window, cx| {
                    on_select(nid.clone(), Some(sname.clone()), window, cx);
                },
            ));
        }

        wrapper = wrapper.child(
            div()
                .flex()
                .flex_col()
                .w(px(bar_width))
                .p(px(5.0))
                .rounded(px(10.0))
                .bg(theme.recessed_fill)
                .child(list),
        );
    }

    wrapper.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_style_picker_card(
    node: &RenderNode,
    base_edit_id: &str,
    selected_state: Option<&str>,
    styles: &[String],
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let current = node.props.iter().find_map(|prop| {
        if prop.name == "style"
            && let ResolvedPropValue::String { value } = &prop.value
        {
            Some(value.clone())
        } else {
            None
        }
    });
    let edit_id = editable_node_id(node).to_string();
    let menu_key = node.id.clone();
    let is_open = ui_state.style_menu_open_key.as_deref() == Some(menu_key.as_str());

    inspector_card(theme, card_outer_w, false, |mut card| {
        let title_active = selected_state.is_some() || current.is_some();
        let title_row = div()
            .text_size(px(13.0))
            .font_weight(if title_active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(if title_active {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .child("スタイル");

        let mut actions = div().flex().flex_row().items_center().gap(px(4.0));
        if let Some(style_name) = current.clone() {
            let on_edit = Rc::clone(&callbacks.on_edit_style);
            actions = actions.child(widgets::pill_button(
                format!("style_edit:{}", node.id),
                "編集",
                Some(Icon::Edit),
                false,
                true,
                true,
                None,
                24.0,
                10.5,
                theme,
                move |window, cx| {
                    on_edit(style_name.clone(), window, cx);
                },
            ));
        }
        if let Some(sname) = selected_state {
            let on_toggle = Rc::clone(&callbacks.on_toggle_prop_state_override);
            let bid = base_edit_id.to_string();
            let st = sname.to_string();
            actions = actions.child(widgets::icon_circle_button(
                format!("state_remove:{bid}:{st}:style"),
                Icon::CloseX,
                24.0,
                false,
                true,
                theme,
                move |window, cx| {
                    on_toggle(
                        bid.clone(),
                        st.clone(),
                        "style".to_string(),
                        false,
                        window,
                        cx,
                    );
                },
            ));
        }

        let style_header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .w_full()
            .min_h(px(24.0))
            .child(title_row)
            .child(actions);
        card = card.child(style_header);

        let on_toggle = Rc::clone(&callbacks.on_toggle_style_menu);
        if is_open {
            let on_close = Rc::clone(&callbacks.on_toggle_style_menu);
            let close_key = menu_key.clone();
            card = card.child(
                div()
                    .id(SharedString::from(format!(
                        "style_picker_trigger:{}",
                        node.id
                    )))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .w_full()
                    .h(px(34.0))
                    .px(px(10.0))
                    .rounded(px(9.0))
                    .bg(theme.recessed_fill)
                    .child(lucide_icon(Icon::Search, 13.0, theme.text_tertiary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(inputs.style_search_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                on_close(close_key.clone(), window, cx);
                            })
                            .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
                    ),
            );
        } else {
            let trigger_label = current.clone().unwrap_or_else(|| "なし".to_string());
            let trigger_fg = if current.is_some() {
                theme.text_primary
            } else {
                theme.text_secondary
            };
            let open_key = menu_key.clone();
            card = card.child(
                div()
                    .id(SharedString::from(format!(
                        "style_picker_trigger:{}",
                        node.id
                    )))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .w_full()
                    .h(px(34.0))
                    .px(px(10.0))
                    .rounded(px(9.0))
                    .bg(theme.recessed_fill)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_toggle(open_key.clone(), window, cx);
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(if current.is_some() {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(trigger_fg)
                            .child(trigger_label),
                    )
                    .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
            );
        }

        if is_open {
            let query = inputs.style_search_query.trim();
            let query_lower = query.to_ascii_lowercase();
            let row_w = (card_inner_w - 12.0).max(120.0);

            let mut dropdown = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .w_full()
                .p(px(6.0))
                .rounded(px(10.0))
                .bg(theme.recessed_fill);

            let show_none =
                query.is_empty() || "なし".contains(query) || "none".contains(query_lower.as_str());
            let mut options: Vec<(String, Option<String>)> = Vec::new();
            if show_none {
                options.push(("なし".to_string(), None));
            }
            for style_name in styles {
                if query.is_empty()
                    || style_name
                        .to_ascii_lowercase()
                        .contains(query_lower.as_str())
                {
                    options.push((style_name.clone(), Some(style_name.clone())));
                }
            }

            let mut list = div()
                .id(SharedString::from(format!("style_drawer:{}", node.id)))
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(3.0))
                .w_full()
                .max_h(px(180.0))
                .overflow_y_scroll()
                .track_scroll(&ui_state.style_drawer_scroll)
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

            if options.is_empty() {
                list = list.child(
                    div()
                        .w(px(row_w))
                        .py(px(10.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.5))
                        .text_color(theme.text_tertiary)
                        .child("一致するスタイルなし"),
                );
            } else {
                for (label, option_name) in options {
                    let selected = match &option_name {
                        Some(name) => current.as_deref() == Some(name.as_str()),
                        None => current.is_none(),
                    };
                    let on_commit = Rc::clone(&callbacks.on_commit_ops);
                    let on_toggle = Rc::clone(&callbacks.on_toggle_style_menu);
                    let nid = edit_id.clone();
                    let close_key = menu_key.clone();
                    let current_snapshot = current.clone();
                    let row_id = match &option_name {
                        Some(name) => format!("style_pick:{}:{}", node.id, name),
                        None => format!("style_pick:{}:none", node.id),
                    };
                    list = list.child(render_style_option_row(
                        row_id,
                        label,
                        selected,
                        theme,
                        row_w,
                        move |window, cx| {
                            let is_same = match (&option_name, current_snapshot.as_deref()) {
                                (Some(name), Some(cur)) => name == cur,
                                (None, None) => true,
                                _ => false,
                            };
                            if !is_same {
                                let ops = match &option_name {
                                    Some(name) => vec![RewriteOp::SetNodePropLiteral {
                                        node_id: nid.clone(),
                                        prop: "style".to_string(),
                                        value: LiteralValue::Keyword(format!("style/{name}")),
                                    }],
                                    None => vec![RewriteOp::RemoveNodeProp {
                                        node_id: nid.clone(),
                                        prop: "style".to_string(),
                                    }],
                                };
                                on_commit(ops, window, cx);
                            }
                            on_toggle(close_key.clone(), window, cx);
                        },
                    ));
                }
            }

            dropdown = dropdown.child(list);
            card = card.child(dropdown);
        }

        card
    })
}

fn prop_is_inherited_style(prop: &ResolvedProp) -> bool {
    matches!(&prop.provenance, PropProvenance::Token { category, .. } if category == "style")
}

#[allow(clippy::too_many_arguments)]
fn render_property_card(
    node: &RenderNode,
    base_edit_id: &str,
    selected_state: Option<&str>,
    slot: &PropertySlot,
    tokens: &TokensSnapshot,
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    focused: bool,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let inherited_style = slot.prop.as_ref().is_some_and(prop_is_inherited_style);
    let has_live_override = live_override_value(client, node, &slot.name).is_some();
    let is_grid_split_gap = selected_state.is_none()
        && node.kind == "grid"
        && slot.name == "gap"
        && (node
            .props
            .iter()
            .any(|p| matches!(p.name.as_str(), "column-gap" | "row-gap"))
            || live_override_value(client, node, "column-gap").is_some()
            || live_override_value(client, node, "row-gap").is_some());
    let is_spacing_card =
        selected_state.is_none() && matches!(slot.name.as_str(), "padding" | "margin");
    let is_per_side_spacing_active =
        is_spacing_card && is_per_side_spacing(client, node, &slot.name);
    let spacing_local_props: Vec<String> = if is_spacing_card {
        spacing_family_props(&slot.name)
            .into_iter()
            .filter(|name| {
                node.props
                    .iter()
                    .any(|p| p.name == *name && !prop_is_inherited_style(p))
            })
            .map(str::to_string)
            .collect()
    } else {
        Vec::new()
    };
    let is_border_card = selected_state.is_none() && slot.name == "border";
    let border_style_local = is_border_card
        && node
            .props
            .iter()
            .any(|p| p.name == "border-style" && !prop_is_inherited_style(p));
    let border_style_any = is_border_card
        && (node.props.iter().any(|p| p.name == "border-style")
            || live_override_value(client, node, "border-style").is_some());
    let is_shadow_card = selected_state.is_none() && slot.name == "shadow";
    let shadow_sub_local_props: Vec<String> = if is_shadow_card {
        STRUCTURED_SHADOW_PROPS
            .into_iter()
            .filter(|name| {
                node.props
                    .iter()
                    .any(|p| p.name == *name && !prop_is_inherited_style(p))
            })
            .map(str::to_string)
            .collect()
    } else {
        Vec::new()
    };
    let shadow_expanded = is_shadow_card && has_active_shadow(client, node);
    let is_local_set = (slot.prop.is_some() && !inherited_style)
        || is_grid_split_gap
        || !spacing_local_props.is_empty()
        || border_style_local
        || !shadow_sub_local_props.is_empty();
    let is_set_or_live = slot.prop.is_some()
        || has_live_override
        || is_grid_split_gap
        || is_per_side_spacing_active
        || border_style_any
        || shadow_expanded;
    let title_highlighted = selected_state.is_some() || is_set_or_live;
    let effective = effective_slot_value(client, node, slot, preview_is_dark);

    inspector_card(theme, card_outer_w, focused, |mut card| {
        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .w_full()
            .min_h(px(24.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(if title_highlighted {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if title_highlighted {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .whitespace_nowrap()
                    .child(prop_display_title(&node.kind, &slot.name).to_string()),
            );

        if let Some(sname) = selected_state {
            let on_toggle = Rc::clone(&callbacks.on_toggle_prop_state_override);
            let bid = base_edit_id.to_string();
            let st = sname.to_string();
            let pname = slot.name.clone();
            header = header.child(widgets::icon_circle_button(
                format!("state_remove:{bid}:{st}:{}", slot.name),
                Icon::CloseX,
                24.0,
                false,
                true,
                theme,
                move |window, cx| {
                    on_toggle(bid.clone(), st.clone(), pname.clone(), false, window, cx);
                },
            ));
        } else if is_local_set && can_remove_prop(&node.kind, &slot.name) {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = editable_node_id(node).to_string();
            let pname = slot.name.clone();
            let remove_grid_gaps = is_grid_split_gap;
            let has_gap_prop = slot.prop.is_some() && !inherited_style;
            let has_col_gap = node.props.iter().any(|p| p.name == "column-gap");
            let has_row_gap = node.props.iter().any(|p| p.name == "row-gap");
            let remove_spacing_props = spacing_local_props.clone();
            let remove_border_style = border_style_local;
            let has_main_prop = slot.prop.is_some() && !inherited_style;
            let remove_shadow_sub_props = shadow_sub_local_props.clone();
            header = header.child(widgets::icon_circle_button(
                format!("del:{}:{}", node.id, slot.name),
                Icon::RotateCcw,
                24.0,
                false,
                true,
                theme,
                move |window, cx| {
                    let mut ops = Vec::new();
                    if remove_grid_gaps {
                        if has_gap_prop {
                            ops.push(RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "gap".to_string(),
                            });
                        }
                        if has_col_gap {
                            ops.push(RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "column-gap".to_string(),
                            });
                        }
                        if has_row_gap {
                            ops.push(RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "row-gap".to_string(),
                            });
                        }
                    } else if !remove_spacing_props.is_empty() {
                        for prop in &remove_spacing_props {
                            ops.push(RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: prop.clone(),
                            });
                        }
                    } else if remove_border_style || !remove_shadow_sub_props.is_empty() {
                        if has_main_prop {
                            ops.push(RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                            });
                        }
                        if remove_border_style {
                            ops.push(RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: "border-style".to_string(),
                            });
                        }
                        for prop in &remove_shadow_sub_props {
                            ops.push(RewriteOp::RemoveNodeProp {
                                node_id: nid.clone(),
                                prop: prop.clone(),
                            });
                        }
                    } else {
                        ops.push(RewriteOp::RemoveNodeProp {
                            node_id: nid.clone(),
                            prop: pname.clone(),
                        });
                    }
                    if !ops.is_empty() {
                        on_commit(ops, window, cx);
                    }
                },
            ));
        }

        card = card.child(header);

        let body = if slot.name == "wrap" && node.kind == "text" && selected_state.is_none() {
            render_unified_wrap_editor(
                node,
                &effective,
                client,
                theme,
                fonts,
                motion,
                card_inner_w,
                callbacks,
            )
        } else if selected_state.is_none()
            && node.kind == "grid"
            && slot.name == "gap"
            && !matches!(
                slot.prop.as_ref().map(|p| &p.provenance),
                Some(PropProvenance::Expression { .. })
            )
        {
            render_grid_gap_editor(
                node,
                slot,
                tokens,
                client,
                theme,
                preview_is_dark,
                fonts,
                motion,
                card_inner_w,
                inputs,
                callbacks,
            )
        } else if is_spacing_card
            && (!matches!(
                slot.prop.as_ref().map(|p| &p.provenance),
                Some(PropProvenance::Expression { .. })
            ) || is_per_side_spacing_active)
        {
            render_spacing_edges_editor(
                node,
                slot,
                tokens,
                client,
                theme,
                preview_is_dark,
                fonts,
                motion,
                card_inner_w,
                inputs,
                callbacks,
            )
        } else if slot.name == "bg"
            && let Some(ResolvedProp {
                provenance:
                    PropProvenance::Token {
                        category,
                        token_name,
                        ..
                    },
                ..
            }) = slot.prop.as_ref()
            && category == "color"
        {
            render_background_editor(
                node,
                &slot.name,
                &effective,
                is_set_or_live,
                tokens,
                Some(token_name.as_str()),
                ui_state,
                theme,
                preview_is_dark,
                fonts,
                motion,
                card_inner_w,
                inputs,
                callbacks,
            )
        } else {
            match slot.prop.as_ref() {
                None => render_literal_editor(
                    node,
                    &slot.name,
                    &effective,
                    is_set_or_live,
                    tokens,
                    ui_state,
                    theme,
                    preview_is_dark,
                    fonts,
                    motion,
                    card_inner_w,
                    inputs,
                    callbacks,
                ),
                Some(ResolvedProp {
                    provenance: PropProvenance::Literal { .. },
                    ..
                }) => render_literal_editor(
                    node,
                    &slot.name,
                    &effective,
                    is_set_or_live,
                    tokens,
                    ui_state,
                    theme,
                    preview_is_dark,
                    fonts,
                    motion,
                    card_inner_w,
                    inputs,
                    callbacks,
                ),
                Some(ResolvedProp {
                    provenance: PropProvenance::Token { category, .. },
                    ..
                }) if matches!(category.as_str(), "style" | "asset") => render_literal_editor(
                    node,
                    &slot.name,
                    &effective,
                    is_set_or_live,
                    tokens,
                    ui_state,
                    theme,
                    preview_is_dark,
                    fonts,
                    motion,
                    card_inner_w,
                    inputs,
                    callbacks,
                ),
                Some(ResolvedProp {
                    provenance:
                        PropProvenance::Token {
                            category,
                            token_name,
                            ..
                        },
                    ..
                }) => render_token_editor(
                    node,
                    &slot.name,
                    &effective,
                    category,
                    token_name,
                    tokens,
                    ui_state,
                    theme,
                    preview_is_dark,
                    fonts,
                    card_inner_w,
                    inputs,
                    callbacks,
                ),
                Some(ResolvedProp {
                    provenance: PropProvenance::Expression { source },
                    ..
                }) => {
                    if let Some(rule) = ResponsiveNumericRule::parse(source) {
                        let states_ref = client
                            .selected_node()
                            .map(|n| n.states.as_slice())
                            .unwrap_or(&[]);
                        render_responsive_expression_bridge(
                            node,
                            &slot.name,
                            &rule,
                            &effective,
                            states_ref,
                            theme,
                            preview_is_dark,
                            fonts,
                            callbacks,
                        )
                    } else {
                        render_expression_editor(
                            &slot.name,
                            &effective,
                            theme,
                            preview_is_dark,
                            fonts,
                        )
                    }
                }
            }
        };
        card = card.child(body);
        if is_border_card {
            card = card.child(render_border_style_section(
                node,
                client,
                theme,
                preview_is_dark,
                fonts,
                motion,
                card_inner_w,
                callbacks,
            ));
        }
        if shadow_expanded {
            card = card.child(render_structured_shadow_controls(
                node,
                tokens,
                client,
                ui_state,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ));
        }
        card
    })
}
