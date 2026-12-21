use crate::backend::{
    InspectorPresentation, StudioClientState, display_node_label, editable_node_id,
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

/// Top-level editing panes inside the right-hand 編集 panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EditPane {
    #[default]
    Element,
    Style,
    Theme,
}

impl EditPane {
    pub const ALL: [Self; 3] = [Self::Element, Self::Style, Self::Theme];

    pub fn index(self) -> usize {
        match self {
            Self::Element => 0,
            Self::Style => 1,
            Self::Theme => 2,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::Element,
            1 => Self::Style,
            _ => Self::Theme,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Element => "要素",
            Self::Style => "スタイル",
            Self::Theme => "テーマ",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "element" | "node" | "要素" | "個別編集" => Some(Self::Element),
            "style" | "styles" | "スタイル" => Some(Self::Style),
            "theme" | "tokens" | "テーマ" => Some(Self::Theme),
            _ => None,
        }
    }
}

/// Editable channels of a custom animation keyframe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyframeChannel {
    Time,
    Opacity,
    X,
    Y,
}

impl KeyframeChannel {
    pub const ALL: [Self; 4] = [Self::Time, Self::Opacity, Self::X, Self::Y];

    pub fn key(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Opacity => "opacity",
            Self::X => "x",
            Self::Y => "y",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        match raw {
            "time" => Some(Self::Time),
            "opacity" => Some(Self::Opacity),
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            _ => None,
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Time | Self::Opacity => "%",
            Self::X | Self::Y => "pt",
        }
    }

    pub fn slider_range(self) -> (f64, f64) {
        match self {
            Self::Time | Self::Opacity => (0.0, 100.0),
            Self::X | Self::Y => (-200.0, 200.0),
        }
    }

    pub fn value(self, keyframe: &AnimationKeyframe) -> f64 {
        match self {
            Self::Time => keyframe.at_percent as f64,
            Self::Opacity => keyframe.opacity as f64 * 100.0,
            Self::X => keyframe.x as f64,
            Self::Y => keyframe.y as f64,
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
    let inserted = AnimationKeyframe::new(
        mid,
        opacity_pct / 100.0,
        x,
        y,
    );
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
            "text" | "button" | "text-field" => &Self::ALL,
            "vstack" | "hstack" | "zstack" | "box" => &[Self::Appearance, Self::Layout, Self::Motion],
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
            "color" | "bg" | "border-color" | "radius" | "shadow" | "border" => Self::Appearance,
            "width" | "height" | "padding" | "margin" | "gap" | "offset-x" | "offset-y"
            | "clip" => Self::Layout,
            "animate" | "animate-on" | "duration" | "delay" | "loop" | "easing"
            | "keyframes" => Self::Motion,
            "align" => {
                if matches!(kind, "text" | "text-field") {
                    Self::Text
                } else {
                    Self::Layout
                }
            }
            "value" | "label" | "placeholder" | "font" | "weight" | "size" | "icon" | "bind"
            | "on-tap" | "on-submit" => Self::Text,
            _ => Self::for_kind(kind).first().copied().unwrap_or(Self::Text),
        }
    }
}

/// Persistent UI state for the Inspector (active category tab, expanded HSV pickers, token edit tabs, HSV caches).
#[derive(Debug, Default)]
pub struct InspectorUiState {
    pub active_category: InspectorCategory,
    pub edit_pane: EditPane,
    pub selected_style: Option<String>,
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
    /// Whether the overflow state picker dropdown is open when a node has many states.
    pub state_menu_open: bool,
    pub state_drawer_scroll: ScrollHandle,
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
        self.trigger_target_menu_open_key = None;
        self.trigger_target_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.state_menu_open = false;
        self.state_prop_menu_open = false;
        self.state_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.armed_state_overrides.clear();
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
            Some(Some(name)) if node.states.iter().any(|s| s.name == *name) => Some(name.clone()),
            _ => None,
        }
    }

    pub fn set_node_state(&mut self, node_id: &str, state_name: Option<String>) {
        self.selected_node_state
            .insert(node_id.to_string(), state_name);
        self.state_menu_open = false;
        self.state_prop_menu_open = false;
        self.state_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.armed_state_overrides.clear();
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
        self.trigger_target_menu_open_key = None;
        self.trigger_target_drawer_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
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
}

pub struct InspectorCallbacks {
    pub on_toggle_presentation: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_start_popover_drag: Rc<dyn Fn(Point<Pixels>, &mut Window, &mut gpui::App)>,
    pub on_select_edit_pane: Rc<dyn Fn(EditPane, &mut Window, &mut gpui::App)>,
    pub on_select_category: Rc<dyn Fn(InspectorCategory, &mut Window, &mut gpui::App)>,
    pub on_select_node_state: Rc<dyn Fn(String, Option<String>, &mut Window, &mut gpui::App)>,
    pub on_toggle_prop_state_override:
        Rc<dyn Fn(String, String, String, bool, &mut Window, &mut gpui::App)>,
    pub on_toggle_state_prop_menu: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_state_menu: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_edit_style: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_select_style: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_select_theme_color_mode: Rc<dyn Fn(bool, &mut Window, &mut gpui::App)>,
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

    // Top bar (drag grabber in Popover mode + `要素`/`スタイル`/`テーマ` switcher + presentation toggle)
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

    // Shared editing pane switcher (`要素` / `スタイル` / `テーマ`) sits on the top row
    // alongside the presentation toggle so styles and theme need no duplicate heading.
    root = root.child(render_top_pane_header(
        ui_state.edit_pane,
        card_outer_w,
        theme,
        is_popover,
        motion,
        callbacks,
    ));

    if ui_state.edit_pane != EditPane::Element {
        let content = match ui_state.edit_pane {
            EditPane::Style => render_style_editor(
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
            EditPane::Theme => render_theme_editor(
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
            EditPane::Element => unreachable!(),
        };
        let cards_inner = div()
            .flex()
            .flex_col()
            .w(px(panel_width))
            .px(px(12.0))
            .pt(px(4.0))
            .pb(px(16.0))
            .gap(px(10.0))
            .child(content);
        let cards_col = div()
            .id("refinel_inspector_scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(scroll_handle)
            .child(cards_inner);
        return root.child(cards_col).into_any_element();
    }

    let Some(node) = client.selected_node() else {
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
    let (state_edit_node, state_overridden_props) = if selected_state.is_some() {
        let (snode, overridden) = resolve_editing_node(node, selected_state.as_deref());
        (Some(snode), overridden)
    } else {
        (None, None)
    };

    root = root.child(render_selected_node_header(node, theme));

    if !matches!(node.kind.as_str(), "if" | "for") && !node.states.is_empty() {
        root = root.child(render_node_state_bar(
            node,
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
        let style_active = state_prop_is_active(
            overridden_set,
            &ui_state.armed_state_overrides,
            &base_edit_id,
            sname,
            "style",
        );
        if style_active && !matches!(node.kind.as_str(), "if" | "for") {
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

        let is_root = client.is_root_node(&node.id);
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
    if !matches!(node.kind.as_str(), "if" | "for")
        && (!snapshot.tokens.styles.is_empty() || has_style_binding)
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

    // Layout axis toggle card (`縦並び` / `横並び`) inside `レイアウト` on `vstack`/`hstack`
    if active_category == InspectorCategory::Layout
        && (node.kind == "vstack" || node.kind == "hstack")
    {
        cards_inner = cards_inner.child(render_stack_axis_card(
            node,
            theme,
            motion,
            card_outer_w,
            card_inner_w,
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
        let is_root = client.is_root_node(&node.id);
        let slots = category_prop_slots_for_node(&base_edit_node, active_category, is_root);
        if slots.is_empty()
            && !(active_category == InspectorCategory::Layout
                && (node.kind == "vstack" || node.kind == "hstack"))
        {
            cards_inner = cards_inner.child(inspector_card(theme, card_outer_w, false, |d| {
                d.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("編集項目なし"),
                )
            }));
        } else {
            for slot in &slots {
                let focused = client.selected_property.as_deref() == Some(slot.name.as_str());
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

fn render_popover_grabber(
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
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
            .px(px(12.0))
            .pt(px(if is_popover { 2.0 } else { 10.0 }))
            .pb(px(6.0))
            .child(render_presentation_toggle_button(
                is_popover, theme, callbacks,
            )),
    )
    .into_any_element()
}

fn render_top_pane_header(
    active: EditPane,
    card_outer_w: f32,
    theme: &ResolvedTheme,
    is_popover: bool,
    motion: &mut MotionStore,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let labels = [
        EditPane::Element.label(),
        EditPane::Style.label(),
        EditPane::Theme.label(),
    ];
    let on_pane = Rc::clone(&callbacks.on_select_edit_pane);
    let seg_width = (card_outer_w - 34.0).max(120.0);

    let mut col = div().flex().flex_col().w_full().flex_shrink_0();
    if is_popover {
        col = col.child(render_popover_grabber(theme, callbacks));
    }
    let on_drag = Rc::clone(&callbacks.on_start_popover_drag);
    let mut bar = div()
        .id("inspector_top_bar")
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .w_full()
        .px(px(12.0))
        .pt(px(if is_popover { 2.0 } else { 10.0 }))
        .pb(px(8.0))
        .flex_shrink_0();
    if is_popover {
        bar = bar
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                cx.stop_propagation();
                on_drag(ev.position, window, cx);
            });
    }

    col.child(
        bar.child(widgets::segmented_control(
            "edit_pane",
            "edit_pane_seg",
            &labels,
            active.index(),
            seg_width,
            30.0,
            11.2,
            false,
            SegmentStyle::Elevated,
            theme,
            motion,
            move |idx, window, cx| {
                on_pane(EditPane::from_index(idx), window, cx);
            },
        ))
        .child(render_presentation_toggle_button(
            is_popover, theme, callbacks,
        )),
    )
    .into_any_element()
}

fn render_selected_node_header(node: &RenderNode, theme: &ResolvedTheme) -> AnyElement {
    let raw_label = display_node_label(&node.id, node.source_id.as_deref());
    let label = if raw_label.is_empty() {
        node_kind_display_name(&node.kind).to_string()
    } else {
        raw_label
    };
    div()
        .id("inspector_selected_node_title")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .w_full()
        .px(px(14.0))
        .pt(px(2.0))
        .pb(px(6.0))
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
        )
        .into_any_element()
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
            let hover_bg = theme.accent_hover;
            btn = btn
                .shadow(theme.pill_shadows())
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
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

fn render_stack_axis_card(
    node: &RenderNode,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let is_hstack = node.kind == "hstack";
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = editable_node_id(node).to_string();

    inspector_card(theme, card_outer_w, false, |card| {
        card.child(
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
                        .child("並び方向"),
                ),
        )
        .child(widgets::segmented_control(
            "stack_axis",
            &format!("axis:{}", node.id),
            &["縦並び", "横並び"],
            usize::from(is_hstack),
            card_inner_w,
            29.0,
            11.5,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let want_hstack = idx == 1;
                if want_hstack != is_hstack {
                    on_commit(
                        vec![RewriteOp::ToggleStackAxis {
                            node_id: nid.clone(),
                        }],
                        window,
                        cx,
                    );
                }
            },
        ))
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
    let hover_fill = if selected {
        theme.accent_hover
    } else {
        theme.control_hover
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
        .hover(move |s| s.bg(hover_fill))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_pick(window, cx);
        })
        .child(div().flex_1().min_w_0().truncate().child(label));
    if selected {
        row = row.shadow(theme.pill_shadows()).child(lucide_icon(Icon::Check, 12.0, fg));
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
                kind: node.kind.clone(),
                props: base_props.to_vec(),
                base_props: Vec::new(),
                states: Vec::new(),
                active_branch: node.active_branch,
                children: Vec::new(),
            },
            None,
        );
    };
    let Some(state_entry) = node.states.iter().find(|s| s.name == state_name) else {
        return (
            RenderNode {
                id: node.id.clone(),
                source_id: node.source_id.clone(),
                kind: node.kind.clone(),
                props: base_props.to_vec(),
                base_props: Vec::new(),
                states: Vec::new(),
                active_branch: node.active_branch,
                children: Vec::new(),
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
            kind: node.kind.clone(),
            props: merged,
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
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
    if state_node.kind == "if" || state_node.kind == "for" {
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
            if is_root && matches!(name, "width" | "height") {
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
    for p in &state_node.props {
        if matches!(
            p.name.as_str(),
            "bind" | "on-tap" | "on-submit" | "style" | "animate-on"
        ) {
            continue;
        }
        if is_root && matches!(p.name.as_str(), "width" | "height") {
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
    if base_node.kind == "if" || base_node.kind == "for" {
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
            if is_root && matches!(name, "width" | "height") {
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
            .h(px(36.0))
            .rounded(px(12.0))
            .bg(if menu_open {
                theme.control_hover
            } else {
                theme.control_fill
            })
            .hover(|el| el.bg(theme.control_hover))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_toggle_menu(window, cx);
            })
            .child(lucide_icon(Icon::Plus, 13.0, theme.text_primary))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_primary)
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
                            .hover(|el| el.bg(theme.control_hover))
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

fn render_node_state_bar(
    node: &RenderNode,
    selected_state: Option<&str>,
    ui_state: &InspectorUiState,
    bar_width: f32,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let base_label = refinel_core::schema::base_node_state_label(refinel_core::schema::UiLocale::Ja);
    let display_labels: Vec<String> = std::iter::once(base_label.to_string())
        .chain(node.states.iter().map(|st| display_node_state_label(&st.name)))
        .collect();
    let labels: Vec<&str> = display_labels.iter().map(String::as_str).collect();
    let selected_idx = selected_state
        .and_then(|name| {
            node.states
                .iter()
                .position(|s| s.name == name)
                .map(|i| i + 1)
        })
        .unwrap_or(0);

    if should_use_state_segment_bar(&labels, bar_width) {
        let state_names: Vec<String> = node.states.iter().map(|s| s.name.clone()).collect();
        let on_select = Rc::clone(&callbacks.on_select_node_state);
        return div()
            .w_full()
            .px(px(12.0))
            .pb(px(8.0))
            .flex_shrink_0()
            .child(widgets::segmented_control(
                "node_state",
                &format!("node_state:{edit_id}"),
                &labels,
                selected_idx,
                bar_width,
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
            ))
            .into_any_element();
    }

    let current_label = selected_state
        .map(display_node_state_label)
        .unwrap_or_else(|| base_label.to_string());
    let on_toggle_menu = Rc::clone(&callbacks.on_toggle_state_menu);
    let hover_bg = theme.control_hover;

    let mut wrapper = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w_full()
        .px(px(12.0))
        .pb(px(8.0))
        .flex_shrink_0()
        .child(
            div()
                .id(SharedString::from(format!("node_state_trigger:{edit_id}")))
                .w(px(bar_width))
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
                .hover(move |s| s.bg(hover_bg))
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

        for st in &node.states {
            let is_sel = selected_state == Some(st.name.as_str());
            let on_select = Rc::clone(&callbacks.on_select_node_state);
            let nid = edit_id.clone();
            let sname = st.name.clone();
            list = list.child(render_style_option_row(
                format!("node_state_opt:{edit_id}:{}", st.name),
                display_node_state_label(&st.name),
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
                    on_toggle(bid.clone(), st.clone(), "style".to_string(), false, window, cx);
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

            let show_none = query.is_empty()
                || "なし".contains(query)
                || "none".contains(query_lower.as_str());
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
    let inherited_style = slot
        .prop
        .as_ref()
        .is_some_and(prop_is_inherited_style);
    let has_live_override = live_override_value(client, node, &slot.name).is_some();
    let is_local_set = slot.prop.is_some() && !inherited_style;
    let is_set_or_live = slot.prop.is_some() || has_live_override;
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
            header = header.child(widgets::icon_circle_button(
                format!("del:{}:{}", node.id, slot.name),
                Icon::RotateCcw,
                24.0,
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

        card = card.child(header);

        let body = match slot.prop.as_ref() {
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
                provenance:
                    PropProvenance::Token {
                        category,
                        ..
                    },
                ..
            }) if category == "style" => render_literal_editor(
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
                provenance: PropProvenance::Expression { .. },
                ..
            }) => render_expression_editor(&effective, theme, preview_is_dark, fonts),
        };
        card.child(body)
    })
}

#[allow(clippy::too_many_arguments)]
fn render_literal_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    match prop_name {
        "font" => render_font_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            ui_state,
            theme,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "weight" => render_weight_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            ui_state,
            theme,
            card_inner_w,
            callbacks,
        ),
        "bg" | "color" | "border-color" => render_literal_color_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            tokens,
            None,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "icon" => render_icon_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            ui_state,
            theme,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "animate" => render_animation_preset_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            theme,
            card_inner_w,
            callbacks,
        ),
        "duration" | "delay" => render_numeric_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            tokens,
            None,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "loop" => render_keyword_pills(
            node,
            prop_name,
            effective,
            is_set_or_live,
            &["once", "infinite", "alternate"],
            theme,
            callbacks,
        ),
        "easing" => render_keyword_pills(
            node,
            prop_name,
            effective,
            is_set_or_live,
            &["linear", "ease-in", "ease-out", "ease-in-out", "spring"],
            theme,
            callbacks,
        ),
        "width" | "height" => render_size_editor(
            node,
            prop_name,
            effective,
            is_set_or_live,
            node.props.iter().any(|p| p.name == prop_name),
            tokens,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "size" | "padding" | "margin" | "gap" | "radius" | "shadow" | "border" => {
            render_numeric_editor(
                node,
                prop_name,
                effective,
                is_set_or_live,
                tokens,
                None,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            )
        }
        "align" if matches!(node.kind.as_str(), "vstack" | "hstack" | "zstack" | "box") => {
            render_align_editor(
                node,
                prop_name,
                effective,
                theme,
                motion,
                card_inner_w,
                callbacks,
            )
        }
        "align" => render_keyword_pills(
            node,
            prop_name,
            effective,
            is_set_or_live,
            &["leading", "center", "trailing"],
            theme,
            callbacks,
        ),
        "wrap" => render_wrap_editor(
            node,
            prop_name,
            effective,
            theme,
            motion,
            card_inner_w,
            callbacks,
        ),
        _ => match effective {
            ResolvedPropValue::String { .. } => {
                render_literal_string_editor(&node.id, prop_name, theme, inputs)
            }
            ResolvedPropValue::Number { .. } | ResolvedPropValue::Percent { .. } => {
                render_numeric_editor(
                    node,
                    prop_name,
                    effective,
                    is_set_or_live,
                    tokens,
                    None,
                    theme,
                    preview_is_dark,
                    fonts,
                    card_inner_w,
                    inputs,
                    callbacks,
                )
            }
            ResolvedPropValue::Bool { value } => {
                let current = *value;
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = editable_node_id(node).to_string();
                let pname = prop_name.to_string();
                widgets::segmented_control(
                    "bool_seg",
                    &format!("bool:{}:{prop_name}", node.id),
                    &["オフ", "オン"],
                    usize::from(current),
                    card_inner_w,
                    28.0,
                    12.0,
                    false,
                    SegmentStyle::Accent,
                    theme,
                    motion,
                    move |idx, window, cx| {
                        on_commit(
                            vec![RewriteOp::SetNodePropLiteral {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                value: LiteralValue::Bool(idx == 1),
                            }],
                            window,
                            cx,
                        );
                    },
                )
                .into_any_element()
            }
            ResolvedPropValue::Color { .. } => render_literal_color_editor(
                node,
                prop_name,
                effective,
                is_set_or_live,
                tokens,
                None,
                ui_state,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ),
            ResolvedPropValue::Icon { .. } => render_icon_editor(
                node,
                prop_name,
                effective,
                is_set_or_live,
                ui_state,
                theme,
                card_inner_w,
                inputs,
                callbacks,
            ),
            ResolvedPropValue::Keyword { value } => {
                let kw = fonts::normalize_keyword(value).to_string();
                render_keyword_pills(
                    node,
                    prop_name,
                    effective,
                    is_set_or_live,
                    &[kw.as_str()],
                    theme,
                    callbacks,
                )
            }
            ResolvedPropValue::Action { .. } | ResolvedPropValue::StateBind { .. } => {
                render_expression_editor(effective, theme, preview_is_dark, fonts)
            }
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn render_font_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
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
    let key = format!("{ui_id}:{prop_name}");
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();

    let preset_font_size = if card_inner_w < 220.0 { 10.5 } else { 11.5 };
    if card_inner_w < 190.0 {
        let gap = 5.0_f32;
        let btn_w = ((card_inner_w - gap) / 2.0).floor().max(40.0);
        for chunk in PRESETS.chunks(2) {
            let mut row = div().flex().flex_row().gap(px(gap)).w_full();
            for &(kw, label) in chunk {
                let is_sel = is_set_or_live && active_preset == Some(kw);
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                row = row.child(widgets::pill_button(
                    format!("font_preset:{key}:{kw}"),
                    label,
                    None,
                    is_sel,
                    true,
                    false,
                    Some(btn_w),
                    27.0,
                    preset_font_size,
                    theme,
                    move |window, cx| {
                        on_commit(
                            vec![RewriteOp::SetNodePropLiteral {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                value: LiteralValue::Keyword(kw.to_string()),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }
            col = col.child(row);
        }
    } else if let Some(preset_kw) = active_preset {
        let sel_idx = PRESETS
            .iter()
            .position(|(k, _)| *k == preset_kw)
            .unwrap_or(0);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let pname = prop_name.to_string();
        col = col.child(widgets::segmented_control(
            "font_seg",
            &format!("font_seg:{key}"),
            &["System", "Rounded", "Serif", "Mono"],
            sel_idx,
            card_inner_w,
            30.0,
            preset_font_size,
            false,
            if is_set_or_live {
                SegmentStyle::Accent
            } else {
                SegmentStyle::Elevated
            },
            theme,
            motion,
            move |idx, window, cx| {
                let chosen = PRESETS[idx].0;
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: pname.clone(),
                        value: LiteralValue::Keyword(chosen.to_string()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    } else {
        let gap = 5.0_f32;
        let btn_w = ((card_inner_w - gap * 3.0) / 4.0).floor().max(40.0);
        let mut row = div().flex().flex_row().gap(px(gap)).w_full();
        for (kw, label) in PRESETS {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = edit_id.to_string();
            let pname = prop_name.to_string();
            row = row.child(widgets::pill_button(
                format!("font_preset:{key}:{kw}"),
                label,
                None,
                false,
                true,
                false,
                Some(btn_w),
                28.0,
                preset_font_size,
                theme,
                move |window, cx| {
                    on_commit(
                        vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: pname.clone(),
                            value: LiteralValue::Keyword(kw.to_string()),
                        }],
                        window,
                        cx,
                    );
                },
            ));
        }
        col = col.child(row);
    }

    // Custom font picker dropdown button (fixed label, never overflows) + searchable font input
    let on_menu = Rc::clone(&callbacks.on_toggle_font_menu);
    let key_menu = key.clone();
    let input_key = format!("font_custom:{key}");

    let custom_btn_w = if card_inner_w < 190.0 { 74.0 } else { 84.0 };
    let mut custom_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .w_full()
        .child(widgets::pill_button(
            format!("font_custom_menu:{key}"),
            "カスタム",
            Some(Icon::ChevronUpDown),
            active_custom.is_some(),
            true,
            false,
            Some(custom_btn_w),
            28.0,
            if card_inner_w < 190.0 { 10.5 } else { 11.5 },
            theme,
            move |window, cx| on_menu(key_menu.clone(), window, cx),
        ));

    if let Some(entity) = inputs.entities.get(&input_key) {
        let on_open = Rc::clone(&callbacks.on_open_font_menu);
        let key_open = key.clone();
        custom_row = custom_row.child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(28.0))
                .pl(px(8.0))
                .rounded(px(8.0))
                .bg(theme.recessed_fill)
                .flex()
                .flex_row()
                .items_center()
                .overflow_hidden()
                .capture_any_mouse_down(move |_, window, cx| {
                    on_open(key_open.clone(), window, cx);
                })
                .child(lucide_icon(Icon::Search, 12.0, theme.text_tertiary))
                .child(div().flex_1().min_w_0().child(entity.clone())),
        );
    }
    col = col.child(custom_row);

    // Inline borderless searchable curated + system font picker drawer
    if ui_state.font_menu_open_key.as_deref() == Some(key.as_str()) {
        let query = inputs
            .drafts
            .get(&input_key)
            .map(String::as_str)
            .unwrap_or("");
        let choices = fonts.filter_choices(query, active_custom.as_deref());
        let row_w = (card_inner_w - 12.0).max(120.0);

        let mut list = div()
            .id(SharedString::from(format!("font_drawer:{key}")))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(3.0))
            .w_full()
            .max_h(px(156.0))
            .p(px(6.0))
            .rounded(px(10.0))
            .bg(theme.recessed_fill)
            .overflow_y_scroll()
            .track_scroll(&ui_state.font_drawer_scroll)
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

        if choices.is_empty() {
            list = list.child(
                div()
                    .w(px(row_w))
                    .py(px(10.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .text_color(theme.text_tertiary)
                    .child("一致するフォントなし"),
            );
        } else {
            for font_name in choices {
                let selected = active_custom
                    .as_deref()
                    .is_some_and(|cur| cur.eq_ignore_ascii_case(&font_name));
                let on_pick = Rc::clone(&callbacks.on_pick_custom_font);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                let fname = font_name.clone();
                let k_close = key.clone();
                let base_fill = if selected {
                    theme.accent
                } else {
                    theme.control_fill
                };
                let hover_fill = if selected {
                    theme.accent_hover
                } else {
                    theme.control_hover
                };
                let fg = if selected {
                    theme.on_accent
                } else {
                    theme.text_primary
                };

                let mut item = div()
                    .id(SharedString::from(format!("font_pick:{key}:{font_name}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .gap(px(6.0))
                    .w(px(row_w))
                    .h(px(26.0))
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
                    .hover(move |s| s.bg(hover_fill))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        on_pick(
                            nid.clone(),
                            pname.clone(),
                            fname.clone(),
                            k_close.clone(),
                            window,
                            cx,
                        );
                    })
                    .child(div().flex_1().min_w_0().truncate().child(font_name));
                if selected {
                    item =
                        item.shadow(theme.pill_shadows())
                            .child(lucide_icon(Icon::Check, 12.0, fg));
                }
                list = list.child(item);
            }
        }
        col = col.child(list);
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_weight_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let current = match effective {
        ResolvedPropValue::Keyword { value } => {
            RefinelWeight::from_keyword(Some(value), RefinelWeight::Regular)
        }
        _ => RefinelWeight::Regular,
    };
    let key = format!("{ui_id}:{prop_name}");
    let is_custom_active = ui_state.weight_custom_keys.contains(&key)
        || !RefinelWeight::PRIMARY_SIX.contains(&current);
    let menu_open = ui_state.weight_menu_open_key.as_deref() == Some(key.as_str());

    let mut col = div().flex().flex_col().gap(px(6.0)).w_full();
    let on_toggle = Rc::clone(&callbacks.on_toggle_weight_menu);
    let key_toggle = key.clone();
    let trigger_label = if is_custom_active {
        "カスタム".to_string()
    } else {
        current.label().to_string()
    };
    let hover_bg = theme.control_hover;
    col = col.child(
        div()
            .id(SharedString::from(format!("weight_trigger:{key}")))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(9.0))
            .bg(theme.recessed_fill)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                on_toggle(key_toggle.clone(), window, cx);
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(if is_set_or_live {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if is_set_or_live {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .whitespace_nowrap()
                    .child(trigger_label),
            )
            .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
    );

    if menu_open {
        let cell_gap = 4.0_f32;
        let row_w = ((card_inner_w - 12.0 - cell_gap) / 2.0)
            .floor()
            .max(96.0);
        let mut list = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(cell_gap))
            .w_full()
            .p(px(6.0))
            .rounded(px(10.0))
            .bg(theme.recessed_fill);
        let options: Vec<Option<RefinelWeight>> = RefinelWeight::PRIMARY_SIX
            .iter()
            .copied()
            .map(Some)
            .chain(std::iter::once(None))
            .collect();
        for option in options {
            let (label, selected, value_kw) = match option {
                Some(weight) => (
                    weight.label().to_string(),
                    !is_custom_active && weight == current,
                    Some(weight.keyword()),
                ),
                None => ("カスタム".to_string(), is_custom_active, None),
            };
            let option_id = match option {
                Some(weight) => format!("weight_pick:{key}:{}", weight.keyword()),
                None => format!("weight_pick:{key}:custom"),
            };
            let on_toggle_close = Rc::clone(&callbacks.on_toggle_weight_menu);
            let on_custom = Rc::clone(&callbacks.on_set_weight_custom);
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let key_close = key.clone();
            let nid = edit_id.to_string();
            let pname = prop_name.to_string();
            list = list.child(render_style_option_row(
                option_id,
                label,
                selected,
                theme,
                row_w,
                move |window, cx| {
                    on_toggle_close(key_close.clone(), window, cx);
                    match value_kw {
                        Some(kw) => {
                            on_custom(key_close.clone(), false, window, cx);
                            on_commit(
                                vec![RewriteOp::SetNodePropLiteral {
                                    node_id: nid.clone(),
                                    prop: pname.clone(),
                                    value: LiteralValue::Keyword(kw.to_string()),
                                }],
                                window,
                                cx,
                            );
                        }
                        None => on_custom(key_close.clone(), true, window, cx),
                    }
                },
            ));
        }
        col = col.child(list);
    }

    if is_custom_active {
        let steps: Vec<RefinelWeight> = RefinelWeight::ALL.to_vec();
        let current_idx = steps.iter().position(|w| *w == current).unwrap_or(3);
        let target = SliderTarget::Weight {
            node_id: edit_id.to_string(),
            prop: prop_name.to_string(),
            steps: steps.clone(),
        };
        let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
        let value_w = 64.0_f32;
        let gap = 8.0_f32;
        let slider_w = (card_inner_w - value_w - gap).max(70.0);
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(gap))
                .w_full()
                .child(widgets::swiftui_slider(
                    format!("weight_slider:{ui_id}:{prop_name}"),
                    slider_w,
                    current_idx as f64,
                    0.0,
                    (steps.len() - 1) as f64,
                    Some(steps.len()),
                    is_set_or_live,
                    theme,
                    move |ev, bounds, window, cx| {
                        on_drag(target.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(
                    div()
                        .w(px(value_w))
                        .flex()
                        .justify_end()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(current.label()),
                ),
        );
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_numeric_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    tokens: &TokensSnapshot,
    active_token: Option<&str>,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let is_percent_dimension =
        matches!(prop_name, "width" | "height") && size_unit_is_percent(effective);
    let (min_v, max_v) = if is_percent_dimension {
        (0.0, 100.0)
    } else {
        slider_range(prop_name)
    };
    let current = match effective {
        ResolvedPropValue::Number { value } | ResolvedPropValue::Percent { value } => *value,
        _ => 0.0,
    };
    let clamped = current.clamp(min_v, max_v);
    let key = format!("{ui_id}:{prop_name}");
    let is_auto = !is_set_or_live;
    let num_box_w = 68.0_f32;
    let gap = 8.0_f32;
    let slider_w = (card_inner_w - num_box_w - gap).max(70.0);

    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let target = SliderTarget::NodeNumber {
        node_id: edit_id.to_string(),
        prop: prop_name.to_string(),
        min: min_v,
        max: max_v,
        percent: is_percent_dimension,
    };

    let input_key = format!("num:{key}");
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
        if is_auto {
            num_box = num_box.child(div().flex_1().min_w_0().child(entity.clone()));
        } else {
            num_box = num_box.child(div().w(px(36.0)).child(entity.clone()));
        }
    } else if is_auto {
        num_box = num_box.child(
            div()
                .text_size(px(11.0))
                .text_color(theme.text_tertiary)
                .child(if prop_name == "shadow" { "0" } else { "自動" }),
        );
    } else {
        num_box = num_box.child(
            div()
                .font_family(fonts.mono())
                .text_size(px(11.5))
                .text_color(theme.text_primary)
                .child(format_number(current)),
        );
    }
    if !is_auto || prop_name == "shadow" {
        let unit = if matches!(prop_name, "duration" | "delay") {
            "ms"
        } else if prop_name == "shadow" || is_percent_dimension {
            "%"
        } else {
            "pt"
        };
        num_box = num_box.child(
            div()
                .text_size(px(10.5))
                .text_color(theme.text_secondary)
                .child(unit),
        );
    }

    let mut col = div().flex().flex_col().gap(px(7.0)).w_full().child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(gap))
            .w_full()
            .child(widgets::swiftui_slider(
                format!("num_slider:{key}"),
                slider_w,
                clamped,
                min_v,
                max_v,
                None,
                is_set_or_live,
                theme,
                move |ev, bounds, window, cx| {
                    on_drag(target.clone(), bounds, ev, window, cx);
                },
            ))
            .child(num_box),
    );

    if let Some(cat) = suggested_token_category(prop_name, tokens) {
        col = col.child(render_token_picker_strip(
            node,
            prop_name,
            cat,
            active_token,
            tokens,
            theme,
            preview_is_dark,
            callbacks,
        ));
    }

    col.into_any_element()
}

const DEFAULT_FIXED_SIZE: i64 = 100;

fn size_mode_index(effective: &ResolvedPropValue, is_set_or_live: bool) -> usize {
    match effective {
        ResolvedPropValue::Keyword { value }
            if value
                .trim()
                .trim_start_matches(':')
                .eq_ignore_ascii_case("fill") =>
        {
            1
        }
        ResolvedPropValue::Number { .. } | ResolvedPropValue::Percent { .. } if is_set_or_live => 2,
        _ => 0,
    }
}

fn size_unit_is_percent(effective: &ResolvedPropValue) -> bool {
    matches!(effective, ResolvedPropValue::Percent { .. })
}

fn size_unit_ops(
    node_id: &str,
    prop_name: &str,
    to_percent: bool,
    effective: &ResolvedPropValue,
) -> Vec<RewriteOp> {
    if size_unit_is_percent(effective) == to_percent {
        return Vec::new();
    }
    let current = match effective {
        ResolvedPropValue::Number { value } | ResolvedPropValue::Percent { value } => *value,
        _ => {
            if to_percent {
                50.0
            } else {
                DEFAULT_FIXED_SIZE as f64
            }
        }
    };
    let value = if to_percent {
        LiteralValue::Percent(current.clamp(0.0, 100.0))
    } else {
        let clamped = current.clamp(0.0, 1200.0);
        if (clamped - clamped.round()).abs() < 1e-6 {
            LiteralValue::Int(clamped.round() as i64)
        } else {
            LiteralValue::Float(clamped)
        }
    };
    vec![RewriteOp::SetNodePropLiteral {
        node_id: node_id.to_string(),
        prop: prop_name.to_string(),
        value,
    }]
}

fn size_mode_ops(
    node_id: &str,
    prop_name: &str,
    target_mode: usize,
    has_source_prop: bool,
    is_set_or_live: bool,
    effective: &ResolvedPropValue,
) -> Vec<RewriteOp> {
    let current_mode = size_mode_index(effective, is_set_or_live);
    if target_mode == current_mode {
        return Vec::new();
    }
    match target_mode {
        0 => {
            if has_source_prop {
                vec![RewriteOp::RemoveNodeProp {
                    node_id: node_id.to_string(),
                    prop: prop_name.to_string(),
                }]
            } else {
                Vec::new()
            }
        }
        1 => vec![RewriteOp::SetNodePropLiteral {
            node_id: node_id.to_string(),
            prop: prop_name.to_string(),
            value: LiteralValue::Keyword("fill".to_string()),
        }],
        2 => vec![RewriteOp::SetNodePropLiteral {
            node_id: node_id.to_string(),
            prop: prop_name.to_string(),
            value: LiteralValue::Int(DEFAULT_FIXED_SIZE),
        }],
        _ => Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_size_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    has_source_prop: bool,
    tokens: &TokensSnapshot,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node);
    let mode = size_mode_index(effective, is_set_or_live);
    let seg_w = ((card_inner_w - 5.0) / 3.0).max(1.0);
    let font_size = ((seg_w - 4.0) / 8.0).clamp(8.0, 10.5);
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = edit_id.to_string();
    let pname = prop_name.to_string();
    let effective_for_cb = effective.clone();
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();
    col = col.child(widgets::segmented_control(
        "size_mode",
        &format!("size_mode:{}:{}", node.id, prop_name),
        &["中身に合わせる", "親要素に合わせる", "サイズ指定"],
        mode,
        card_inner_w,
        29.0,
        font_size,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            let ops = size_mode_ops(
                &nid,
                &pname,
                idx,
                has_source_prop,
                is_set_or_live,
                &effective_for_cb,
            );
            if !ops.is_empty() {
                on_commit(ops, window, cx);
            }
        },
    ));
    if mode == 2 {
        let is_percent = size_unit_is_percent(effective);
        let on_commit_unit = Rc::clone(&callbacks.on_commit_ops);
        let unit_nid = edit_id.to_string();
        let unit_pname = prop_name.to_string();
        let unit_effective = effective.clone();
        col = col.child(widgets::segmented_control(
            "size_unit",
            &format!("size_unit:{}:{}", node.id, prop_name),
            &["ポイント", "割合"],
            usize::from(is_percent),
            card_inner_w,
            27.0,
            11.0,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                let ops = size_unit_ops(&unit_nid, &unit_pname, idx == 1, &unit_effective);
                if !ops.is_empty() {
                    on_commit_unit(ops, window, cx);
                }
            },
        ));
        col = col.child(render_numeric_editor(
            node,
            prop_name,
            effective,
            true,
            tokens,
            None,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ));
    }
    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_icon_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let key = format!("{ui_id}:{prop_name}");
    let current = match effective {
        ResolvedPropValue::Icon { name } => refinel_core::canonical_icon_name(name)
            .unwrap_or(name.as_str())
            .to_string(),
        ResolvedPropValue::Keyword { value } if !value.trim().is_empty() => {
            refinel_core::canonical_icon_name(value)
                .unwrap_or(value.trim())
                .to_string()
        }
        _ => String::new(),
    };
    let is_open = ui_state.icon_menu_open_key.as_deref() == Some(key.as_str());

    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();

    // Single searchable field: clicking it opens the list and focuses the same text input.
    let on_open = Rc::clone(&callbacks.on_toggle_icon_menu);
    let key_for_open = key.clone();
    let mut field = div()
        .id(SharedString::from(format!("icon_search_field:{key}")))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .w_full()
        .h(px(34.0))
        .px(px(9.0))
        .rounded(px(9.0))
        .bg(theme.recessed_fill)
        .when(!is_open, |el| {
            el.capture_any_mouse_down(move |_, window, cx| {
                cx.stop_propagation();
                on_open(key_for_open.clone(), window, cx);
            })
        });
    if current.is_empty() {
        field = field.child(lucide_icon(Icon::Search, 14.0, theme.text_tertiary));
    } else {
        field = field.child(catalog_icon(&current, 18.0, theme.text_primary));
    }
    field = field.child(
        div()
            .flex_1()
            .min_w_0()
            .child(inputs.icon_search_input.clone()),
    );
    col = col.child(field);

    if is_open {
        let query = inputs.icon_search_query;
        let matches_owned: Vec<&'static str> = refinel_core::search_icons(query);
        let match_count = matches_owned.len();
        let cell = 36.0_f32;
        let gap = 8.0_f32;
        let row_step = cell + gap;
        let list_pad = 8.0_f32;
        let available_w = (card_inner_w - list_pad * 2.0).max(120.0);
        let per_row = (((available_w + gap) / row_step).floor() as usize).max(3);
        let row_w = per_row as f32 * cell + (per_row.saturating_sub(1) as f32) * gap;
        let total_rows = match_count.div_ceil(per_row);
        let viewport_h = 232.0_f32;
        let scroll_y = (-f32::from(ui_state.icon_drawer_scroll.offset().y)).max(0.0);
        let start_row = ((scroll_y / row_step).floor() as usize).saturating_sub(1);
        let visible_rows = ((viewport_h / row_step).ceil() as usize) + 2;
        let end_row = (start_row + visible_rows).min(total_rows);

        let mut list = div()
            .id(SharedString::from(format!("icon_drawer:{key}")))
            .flex()
            .flex_col()
            .items_center()
            .flex_shrink_0()
            .w_full()
            .max_h(px(viewport_h))
            .p(px(list_pad))
            .rounded(px(10.0))
            .bg(theme.recessed_fill)
            .overflow_y_scroll()
            .track_scroll(&ui_state.icon_drawer_scroll)
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());

        if match_count == 0 {
            list = list.child(
                div()
                    .w_full()
                    .py(px(12.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .text_color(theme.text_tertiary)
                    .child("一致するアイコンなし"),
            );
        } else {
            if start_row > 0 {
                list = list.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .h(px(start_row as f32 * row_step)),
                );
            }
            for row_idx in start_row..end_row {
                let mut row_el = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_shrink_0()
                    .gap(px(gap))
                    .w(px(row_w))
                    .h(px(cell))
                    .mb(px(gap));
                let row_start = row_idx * per_row;
                let row_end = (row_start + per_row).min(match_count);
                for name in matches_owned[row_start..row_end].iter().copied() {
                    let selected = current.eq_ignore_ascii_case(name);
                    let on_pick = Rc::clone(&callbacks.on_pick_icon);
                    let nid = edit_id.to_string();
                    let pname = prop_name.to_string();
                    let icon_name = name.to_string();
                    let icon_name_for_closure = icon_name.clone();
                    let k_close = key.clone();
                    let base_fill = if selected {
                        theme.accent
                    } else {
                        theme.control_fill
                    };
                    let hover_fill = if selected {
                        theme.accent_hover
                    } else {
                        theme.control_hover
                    };
                    let fg = if selected {
                        theme.on_accent
                    } else {
                        theme.text_primary
                    };
                    let mut cell_el = div()
                        .id(SharedString::from(format!("icon_pick:{key}:{name}")))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .w(px(cell))
                        .h(px(cell))
                        .rounded(px(9.0))
                        .bg(base_fill)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_fill))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_pick(
                                nid.clone(),
                                pname.clone(),
                                icon_name_for_closure.clone(),
                                k_close.clone(),
                                window,
                                cx,
                            );
                        })
                        .child(catalog_icon(icon_name.as_str(), 18.0, fg));
                    if selected {
                        cell_el = cell_el.shadow(theme.pill_shadows());
                    }
                    row_el = row_el.child(cell_el);
                }
                list = list.child(row_el);
            }
            if end_row < total_rows {
                list = list.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .h(px((total_rows - end_row) as f32 * row_step)),
                );
            }
        }
        col = col.child(list);
    }

    // Quick curated strip remains visible while closed so choosing a common icon is one click.
    if !is_open && is_set_or_live {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let pname = prop_name.to_string();
        col = col.child(widgets::pill_button(
            format!("icon_clear:{key}"),
            "アイコンを外す",
            Some(Icon::CloseX),
            false,
            true,
            true,
            None,
            24.0,
            10.5,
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

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_motion_editor(
    node: &RenderNode,
    client: &StudioClientState,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    _motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    animation_paused: bool,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let ui_id = node.id.clone();
    let props = client.effective_props(node);
    let spec = AnimationSpec::from_resolved_props(&props);
    let animate_raw = resolved_keyword(&props, "animate");
    let raw_keyframes = props.get("keyframes").and_then(|v| match v {
        ResolvedPropValue::String { value } => Some(value.as_str()),
        _ => None,
    });
    let parsed_keyframes = raw_keyframes.and_then(|raw| parse_keyframes(raw).ok());
    let is_custom = animate_raw.as_deref() == Some("custom")
        || (animate_raw.is_none() && parsed_keyframes.is_some());
    let current_preset = spec
        .as_ref()
        .and_then(|s| s.preset)
        .or_else(|| animate_raw.as_deref().and_then(AnimationPreset::from_keyword));
    let is_active = spec.is_some() || is_custom;
    let custom_keyframes = if is_custom {
        parsed_keyframes.unwrap_or_else(default_custom_keyframes)
    } else {
        Vec::new()
    };
    let selected_keyframe = ui_state.selected_keyframe(&ui_id, custom_keyframes.len());
    let effective_duration = spec.as_ref().map(|s| s.duration_ms).unwrap_or_else(|| {
        current_preset
            .map(AnimationSpec::default_duration_ms)
            .unwrap_or(refinel_core::animation::DEFAULT_DURATION_MS)
    });
    let effective_delay = spec.as_ref().map(|s| s.delay_ms).unwrap_or(0.0);
    let default_loop = current_preset
        .map(AnimationSpec::default_loop)
        .unwrap_or(AnimationLoop::Once);
    let current_loop = spec.as_ref().map(|s| s.loop_mode).unwrap_or(default_loop);
    let easing_custom_selected = matches!(
        props.get("easing"),
        Some(ResolvedPropValue::String { .. })
    );
    let current_easing = match props.get("easing") {
        Some(ResolvedPropValue::Keyword { value }) => AnimationEasing::from_keyword(value),
        Some(ResolvedPropValue::String { .. }) => None,
        _ => Some(AnimationEasing::EaseOut),
    };
    let current_curve = spec
        .as_ref()
        .map(|s| s.easing_curve())
        .or_else(|| match props.get("easing") {
            Some(ResolvedPropValue::String { value }) => CubicBezier::parse(value).ok(),
            Some(ResolvedPropValue::Keyword { value }) => {
                AnimationEasing::from_keyword(value).map(AnimationEasing::to_bezier)
            }
            _ => Some(AnimationEasing::EaseOut.to_bezier()),
        })
        .unwrap_or_else(|| AnimationEasing::EaseOut.to_bezier());
    let easing_is_set = node.props.iter().any(|p| p.name == "easing");

    let mut panel = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .w(px(card_outer_w))
        .flex_shrink_0();

    panel = panel.child(render_motion_preset_card(
        node,
        spec.as_ref(),
        current_preset,
        is_custom,
        card_outer_w,
        card_inner_w,
        theme,
        callbacks,
    ));

    if is_active {
        panel = panel.child(render_motion_preview_card(
            &edit_id,
            animation_paused,
            theme,
            card_outer_w,
            card_inner_w,
            callbacks,
        ));
        let current_trigger = props.get("animate-on").and_then(|value| match value {
            ResolvedPropValue::Keyword { value } => {
                Some(value.trim().trim_start_matches(':').to_string())
            }
            _ => None,
        });
        panel = panel.child(render_motion_trigger_card(
            node,
            client,
            &edit_id,
            &ui_id,
            current_trigger.as_deref(),
            ui_state,
            theme,
            card_outer_w,
            card_inner_w,
            inputs,
            callbacks,
        ));
        if is_custom {
            panel = panel.child(render_motion_keyframes_card(
                &edit_id,
                &ui_id,
                &custom_keyframes,
                selected_keyframe,
                theme,
                fonts,
                card_outer_w,
                card_inner_w,
                inputs,
                callbacks,
            ));
        }
        panel = panel.child(render_motion_timing_card(
            &edit_id,
            &ui_id,
            effective_duration,
            effective_delay,
            theme,
            fonts,
            card_outer_w,
            card_inner_w,
            inputs,
            callbacks,
        ));
        panel = panel.child(render_motion_easing_card(
            &edit_id,
            &ui_id,
            easing_custom_selected,
            current_easing,
            current_curve,
            easing_is_set,
            theme,
            card_outer_w,
            card_inner_w,
            callbacks,
        ));
        panel = panel.child(render_motion_loop_card(
            &edit_id,
            current_loop,
            theme,
            card_outer_w,
            card_inner_w,
            callbacks,
        ));
    }

    panel.into_any_element()
}

fn resolved_keyword(props: &HashMap<String, ResolvedPropValue>, name: &str) -> Option<String> {
    match props.get(name) {
        Some(ResolvedPropValue::Keyword { value }) => {
            Some(value.trim().trim_start_matches(':').to_ascii_lowercase())
        }
        Some(ResolvedPropValue::String { value }) if name == "animate" || name == "loop" => {
            Some(value.trim().trim_start_matches(':').to_ascii_lowercase())
        }
        _ => None,
    }
}

fn motion_card_title(title: &'static str, theme: &ResolvedTheme) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .whitespace_nowrap()
                .child(title),
        )
}

/// Ops for selecting a built-in preset or removing the animation entirely.
pub fn motion_preset_selection_ops(
    edit_id: &str,
    preset: Option<AnimationPreset>,
    has_animate_prop: bool,
    has_keyframes_prop: bool,
) -> Vec<RewriteOp> {
    let mut ops = Vec::new();
    match preset {
        None => {
            if has_animate_prop {
                ops.push(RewriteOp::RemoveNodeProp {
                    node_id: edit_id.to_string(),
                    prop: "animate".to_string(),
                });
            }
            if has_keyframes_prop {
                ops.push(RewriteOp::RemoveNodeProp {
                    node_id: edit_id.to_string(),
                    prop: "keyframes".to_string(),
                });
            }
        }
        Some(preset) => {
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: edit_id.to_string(),
                prop: "animate".to_string(),
                value: LiteralValue::Keyword(preset.keyword().to_string()),
            });
            if has_keyframes_prop {
                ops.push(RewriteOp::RemoveNodeProp {
                    node_id: edit_id.to_string(),
                    prop: "keyframes".to_string(),
                });
            }
        }
    }
    ops
}

/// Ops that convert a node's current motion (or a default entrance) into an editable custom timeline.
pub fn motion_custom_conversion_ops(
    edit_id: &str,
    spec: Option<&AnimationSpec>,
    has_duration_prop: bool,
    has_loop_prop: bool,
) -> Vec<RewriteOp> {
    let source_keyframes = spec
        .map(|s| s.timeline())
        .unwrap_or_else(default_custom_keyframes);
    let convert_duration = spec
        .map(|s| s.duration_ms.round() as i64)
        .unwrap_or(refinel_core::animation::DEFAULT_DURATION_MS as i64);
    let convert_loop = spec.map(|s| s.loop_mode).unwrap_or(AnimationLoop::Once);
    let mut ops = vec![
        RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "animate".to_string(),
            value: LiteralValue::Keyword("custom".to_string()),
        },
        RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "keyframes".to_string(),
            value: LiteralValue::Str(format_keyframes(&source_keyframes)),
        },
    ];
    if !has_duration_prop {
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "duration".to_string(),
            value: LiteralValue::Int(convert_duration),
        });
    }
    if !has_loop_prop {
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "loop".to_string(),
            value: LiteralValue::Keyword(convert_loop.keyword().to_string()),
        });
    }
    ops
}

#[allow(clippy::too_many_arguments)]
fn render_motion_preset_card(
    node: &RenderNode,
    spec: Option<&AnimationSpec>,
    current_preset: Option<AnimationPreset>,
    is_custom: bool,
    card_outer_w: f32,
    card_inner_w: f32,
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node).to_string();
    let ui_id = node.id.clone();
    let has_animate_prop = node.props.iter().any(|p| p.name == "animate");
    let has_keyframes_prop = node.props.iter().any(|p| p.name == "keyframes");
    let has_animate_on_prop = node.props.iter().any(|p| p.name == "animate-on");
    let options: [(&str, &str, Icon); 10] = [
        ("none", "なし", Icon::CloseX),
        ("fade-in", "フェードイン", Icon::Sparkles),
        ("slide-up", "下から", Icon::ArrowUp),
        ("slide-down", "上から", Icon::ChevronDown),
        ("slide-left", "右から", Icon::ArrowRight),
        ("slide-right", "左から", Icon::ChevronRight),
        ("pulse", "脈動", Icon::Sparkles),
        ("float", "ふわふわ", Icon::ArrowUp),
        ("bounce", "弾む", Icon::ArrowUp),
        ("shake", "揺れる", Icon::Refresh),
    ];
    let mut grid = div().flex().flex_row().flex_wrap().gap(px(5.0)).w_full();
    let cols = 2usize;
    let cell_gap = 5.0_f32;
    for (idx, (value, label, icon)) in options.iter().enumerate() {
        let selected = if *value == "none" {
            !is_custom && current_preset.is_none() && spec.is_none()
        } else {
            !is_custom && current_preset.map(|p| p.keyword()) == Some(*value)
        };
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let preset_choice = if *value == "none" {
            None
        } else {
            AnimationPreset::from_keyword(value)
        };
        let mut ops = motion_preset_selection_ops(
            &edit_id,
            preset_choice,
            has_animate_prop,
            has_keyframes_prop,
        );
        if preset_choice.is_none() && has_animate_on_prop {
            ops.push(RewriteOp::RemoveNodeProp {
                node_id: edit_id.clone(),
                prop: "animate-on".to_string(),
            });
        }
        grid = grid.child(widgets::pill_button(
            format!("anim_preset:{ui_id}:{value}"),
            *label,
            Some(*icon),
            selected,
            true,
            false,
            Some(cell_inner_width(card_inner_w, cols, cell_gap, idx)),
            27.0,
            11.0,
            theme,
            move |window, cx| {
                if !ops.is_empty() {
                    on_commit(ops.clone(), window, cx);
                }
            },
        ));
    }

    // Converting from a preset keeps its keyframes, duration, and loop so fine-tuning starts
    // from what the designer already sees.
    let conversion_ops = motion_custom_conversion_ops(
        &edit_id,
        spec,
        node.props.iter().any(|p| p.name == "duration"),
        node.props.iter().any(|p| p.name == "loop"),
    );
    let on_commit_custom = Rc::clone(&callbacks.on_commit_ops);
    let already_custom = is_custom;
    let custom_button = widgets::pill_button(
        format!("anim_preset:{ui_id}:custom"),
        "カスタム",
        Some(Icon::Edit),
        is_custom,
        true,
        false,
        Some(card_inner_w),
        29.0,
        11.5,
        theme,
        move |window, cx| {
            if already_custom {
                return;
            }
            on_commit_custom(conversion_ops.clone(), window, cx);
        },
    );

    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("アニメーション", theme))
            .child(grid)
            .child(custom_button)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AnimationTriggerSource {
    event: &'static str,
    source_id: String,
}

fn collect_animation_trigger_sources(
    node: &RenderNode,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<AnimationTriggerSource>,
) {
    if node.kind == "button" || node.kind == "text-field" {
        let source_id = node
            .source_id
            .clone()
            .unwrap_or_else(|| node.id.clone());
        if seen.insert(source_id.clone()) {
            let event = if node.kind == "button" { "tap" } else { "submit" };
            out.push(AnimationTriggerSource { event, source_id });
        }
    }
    for child in &node.children {
        collect_animation_trigger_sources(child, seen, out);
    }
}

fn matching_animation_trigger_targets<'a>(
    sources: &'a [AnimationTriggerSource],
    event: &str,
    query: &str,
) -> Vec<&'a AnimationTriggerSource> {
    let query_lower = query.trim().to_ascii_lowercase();
    sources
        .iter()
        .filter(|source| {
            source.event == event
                && (query_lower.is_empty()
                    || source
                        .source_id
                        .to_ascii_lowercase()
                        .contains(query_lower.as_str()))
        })
        .collect()
}

fn parse_animation_trigger_keyword(current: Option<&str>) -> (Option<&str>, Option<&str>) {
    let Some(trigger) = current else {
        return (None, None);
    };
    let Some((event, source_id)) = trigger.trim().trim_start_matches(':').split_once('/') else {
        return (None, None);
    };
    let event = if event
        .trim()
        .trim_start_matches(':')
        .eq_ignore_ascii_case("tap")
    {
        "tap"
    } else if event
        .trim()
        .trim_start_matches(':')
        .eq_ignore_ascii_case("submit")
    {
        "submit"
    } else {
        return (None, None);
    };
    (Some(event), Some(source_id.trim()))
}

fn motion_trigger_target_selection_ops(
    edit_id: &str,
    event: &str,
    source_id: &str,
) -> Vec<RewriteOp> {
    vec![RewriteOp::SetNodePropLiteral {
        node_id: edit_id.to_string(),
        prop: "animate-on".to_string(),
        value: LiteralValue::Keyword(format!("{event}/{source_id}")),
    }]
}

fn motion_trigger_event_selection_ops(
    edit_id: &str,
    event: Option<&str>,
    current_target: Option<&str>,
    sources: &[AnimationTriggerSource],
    has_trigger_prop: bool,
) -> Vec<RewriteOp> {
    let Some(event) = event else {
        return motion_trigger_selection_ops(edit_id, None, has_trigger_prop);
    };
    let target = current_target
        .and_then(|target| {
            sources
                .iter()
                .find(|source| source.event == event && source.source_id == target)
        })
        .or_else(|| sources.iter().find(|source| source.event == event));
    let Some(target) = target else {
        return Vec::new();
    };
    motion_trigger_target_selection_ops(edit_id, event, &target.source_id)
}

fn trigger_field_label(label: &'static str, theme: &ResolvedTheme) -> gpui::Div {
    div()
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_secondary)
        .child(label)
}

#[allow(clippy::too_many_arguments)]
fn render_motion_trigger_card(
    node: &RenderNode,
    client: &StudioClientState,
    edit_id: &str,
    ui_id: &str,
    current_trigger: Option<&str>,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut sources = Vec::new();
    if let Some(snapshot) = client.snapshot.as_ref() {
        let mut seen = std::collections::HashSet::new();
        collect_animation_trigger_sources(&snapshot.tree, &mut seen, &mut sources);
    }
    let (current_event, current_target) = parse_animation_trigger_keyword(current_trigger);
    let has_trigger_prop = node.props.iter().any(|p| p.name == "animate-on")
        || current_trigger.is_some();
    let has_tap = sources.iter().any(|source| source.event == "tap");
    let has_submit = sources.iter().any(|source| source.event == "submit");
    let events: [(&str, &str, bool); 3] = [
        ("appear", "表示したとき", true),
        ("tap", "押したとき", has_tap),
        ("submit", "送信したとき", has_submit),
    ];
    let menu_key = format!("{ui_id}:trigger_target");
    let target_menu_open = ui_state.trigger_target_menu_open_key.as_deref()
        == Some(menu_key.as_str());

    let cols = 3usize;
    let gap = 5.0_f32;
    let mut event_row = div().flex().flex_row().gap(px(gap)).w_full();
    for (idx, (event_key, label, enabled)) in events.iter().enumerate() {
        let selected = match current_event {
            Some(event) => *event_key == event,
            None => *event_key == "appear",
        };
        let event_choice = if *event_key == "appear" {
            None
        } else {
            Some(*event_key)
        };
        let ops = motion_trigger_event_selection_ops(
            edit_id,
            event_choice,
            current_target,
            &sources,
            has_trigger_prop,
        );
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let on_close_menu = Rc::clone(&callbacks.on_toggle_trigger_target_menu);
        let close_key = menu_key.clone();
        let close_on_commit = target_menu_open;
        event_row = event_row.child(widgets::pill_button(
            format!("anim_trigger_event:{ui_id}:{event_key}"),
            *label,
            None,
            selected,
            *enabled,
            false,
            Some(cell_inner_width(card_inner_w, cols, gap, idx)),
            27.0,
            11.0,
            theme,
            move |window, cx| {
                if !ops.is_empty() {
                    on_commit(ops.clone(), window, cx);
                }
                if close_on_commit {
                    on_close_menu(close_key.clone(), window, cx);
                }
            },
        ));
    }

    let mut fields = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w_full()
        .child(trigger_field_label("イベント", theme))
        .child(event_row);

    if let Some(event) = current_event {
        let display_target = current_target.unwrap_or("なし").to_string();
        let has_target = current_target.is_some();
        let mut target_col = div().flex().flex_col().gap(px(6.0)).w_full();
        if target_menu_open {
            let on_close = Rc::clone(&callbacks.on_toggle_trigger_target_menu);
            let close_key = menu_key.clone();
            target_col = target_col.child(
                div()
                    .id(SharedString::from(format!(
                        "trigger_target_trigger:{ui_id}"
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
                            .child(inputs.trigger_target_search_input.clone()),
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
            let on_open = Rc::clone(&callbacks.on_toggle_trigger_target_menu);
            let open_key = menu_key.clone();
            target_col = target_col.child(
                div()
                    .id(SharedString::from(format!(
                        "trigger_target_trigger:{ui_id}"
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
                        on_open(open_key.clone(), window, cx);
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(if has_target {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if has_target {
                                theme.text_primary
                            } else {
                                theme.text_secondary
                            })
                            .child(display_target),
                    )
                    .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
            );
        }

        if target_menu_open {
            let row_w = (card_inner_w - 12.0).max(120.0);
            let matching =
                matching_animation_trigger_targets(&sources, event, inputs.trigger_target_search_query);
            let mut list = div()
                .id(SharedString::from(format!(
                    "trigger_target_drawer:{ui_id}"
                )))
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(3.0))
                .w_full()
                .max_h(px(180.0))
                .overflow_y_scroll()
                .track_scroll(&ui_state.trigger_target_drawer_scroll)
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation());
            if matching.is_empty() {
                list = list.child(
                    div()
                        .w(px(row_w))
                        .py(px(10.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.5))
                        .text_color(theme.text_tertiary)
                        .child("一致するターゲットなし"),
                );
            } else {
                for source in matching {
                    let selected = current_target == Some(source.source_id.as_str());
                    let ops = motion_trigger_target_selection_ops(edit_id, event, &source.source_id);
                    let on_commit = Rc::clone(&callbacks.on_commit_ops);
                    let on_close = Rc::clone(&callbacks.on_toggle_trigger_target_menu);
                    let close_key = menu_key.clone();
                    list = list.child(render_style_option_row(
                        format!("trigger_target_pick:{ui_id}:{}", source.source_id),
                        source.source_id.clone(),
                        selected,
                        theme,
                        row_w,
                        move |window, cx| {
                            if !ops.is_empty() && !selected {
                                on_commit(ops.clone(), window, cx);
                            }
                            on_close(close_key.clone(), window, cx);
                        },
                    ));
                }
            }
            target_col = target_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .w_full()
                    .p(px(6.0))
                    .rounded(px(10.0))
                    .bg(theme.recessed_fill)
                    .child(list),
            );
        }

        fields = fields
            .child(trigger_field_label("ターゲット", theme))
            .child(target_col);
    }

    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("トリガー", theme))
            .child(fields)
    })
}

pub fn motion_trigger_selection_ops(
    edit_id: &str,
    keyword: Option<&str>,
    has_trigger_prop: bool,
) -> Vec<RewriteOp> {
    match keyword {
        Some(keyword) => vec![RewriteOp::SetNodePropLiteral {
            node_id: edit_id.to_string(),
            prop: "animate-on".to_string(),
            value: LiteralValue::Keyword(keyword.to_string()),
        }],
        None if has_trigger_prop => vec![RewriteOp::RemoveNodeProp {
            node_id: edit_id.to_string(),
            prop: "animate-on".to_string(),
        }],
        None => Vec::new(),
    }
}

fn render_motion_preview_card(
    edit_id: &str,
    animation_paused: bool,
    theme: &ResolvedTheme,
    card_outer_w: f32,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let on_replay = Rc::clone(&callbacks.on_replay_animation);
    let replay_id = edit_id.to_string();
    let on_pause = Rc::clone(&callbacks.on_toggle_animation_pause);
    let btn_w = cell_inner_width(card_inner_w, 2, 6.0, 0);
    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("プレビュー", theme))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(6.0))
                    .w_full()
                    .child(widgets::pill_button(
                        format!("motion_replay:{edit_id}"),
                        "再生",
                        Some(Icon::Play),
                        false,
                        true,
                        true,
                        Some(btn_w),
                        29.0,
                        11.5,
                        theme,
                        move |window, cx| {
                            on_replay(replay_id.clone(), window, cx);
                        },
                    ))
                    .child(widgets::pill_button(
                        format!("motion_pause:{edit_id}"),
                        if animation_paused { "再開" } else { "一時停止" },
                        Some(if animation_paused { Icon::Play } else { Icon::Pause }),
                        false,
                        true,
                        true,
                        Some(btn_w),
                        29.0,
                        11.5,
                        theme,
                        move |window, cx| {
                            on_pause(window, cx);
                        },
                    )),
            )
    })
}

#[allow(clippy::too_many_arguments)]
fn render_motion_timing_card(
    edit_id: &str,
    ui_id: &str,
    duration_ms: f32,
    delay_ms: f32,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mono = fonts.mono();
    let duration_key = format!("num:{ui_id}:duration");
    let delay_key = format!("num:{ui_id}:delay");
    let duration_entity = inputs.entities.get(&duration_key);
    let delay_entity = inputs.entities.get(&delay_key);
    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let duration_drag: Rc<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App)> = {
        let on_drag = Rc::clone(&on_drag);
        let target = SliderTarget::NodeNumber {
            node_id: edit_id.to_string(),
            prop: "duration".to_string(),
            min: 50.0,
            max: 5000.0,
            percent: false,
        };
        Rc::new(move |ev, bounds, window, cx| {
            on_drag(target.clone(), bounds, ev, window, cx);
        })
    };
    let delay_drag: Rc<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App)> = {
        let target = SliderTarget::NodeNumber {
            node_id: edit_id.to_string(),
            prop: "delay".to_string(),
            min: 0.0,
            max: 3000.0,
            percent: false,
        };
        Rc::new(move |ev, bounds, window, cx| {
            on_drag(target.clone(), bounds, ev, window, cx);
        })
    };
    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("タイミング", theme))
            .child(render_motion_channel_row(
                format!("motion_duration:{ui_id}"),
                "時間",
                duration_ms.clamp(50.0, 5000.0) as f64,
                50.0,
                5000.0,
                "ms",
                duration_entity,
                None,
                mono.clone(),
                card_inner_w,
                theme,
                duration_drag,
            ))
            .child(render_motion_channel_row(
                format!("motion_delay:{ui_id}"),
                "開始まで",
                delay_ms.clamp(0.0, 3000.0) as f64,
                0.0,
                3000.0,
                "ms",
                delay_entity,
                None,
                mono,
                card_inner_w,
                theme,
                delay_drag,
            ))
    })
}

#[allow(clippy::too_many_arguments)]
fn render_motion_easing_card(
    edit_id: &str,
    ui_id: &str,
    custom_selected: bool,
    current_easing: Option<AnimationEasing>,
    current_curve: CubicBezier,
    easing_is_set: bool,
    theme: &ResolvedTheme,
    card_outer_w: f32,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let options: [(&str, &str, AnimationEasing); 5] = [
        ("linear", "一定", AnimationEasing::Linear),
        ("ease-in", "ゆっくり開始", AnimationEasing::EaseIn),
        ("ease-out", "ゆっくり停止", AnimationEasing::EaseOut),
        ("ease-in-out", "なめらか", AnimationEasing::EaseInOut),
        ("spring", "バネ", AnimationEasing::Spring),
    ];
    let cols = 3usize;
    let gap = 5.0_f32;
    let mut grid = div().flex().flex_row().flex_wrap().gap(px(gap)).w_full();
    for (idx, (value, label, easing)) in options.iter().enumerate() {
        let selected = !custom_selected && current_easing == Some(*easing);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let ref_val = value.to_string();
        grid = grid.child(widgets::pill_button(
            format!("anim_easing:{ui_id}:{value}"),
            *label,
            None,
            selected,
            true,
            false,
            Some(cell_inner_width(card_inner_w, cols, gap, idx)),
            27.0,
            11.0,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: "easing".to_string(),
                        value: LiteralValue::Keyword(ref_val.clone()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }
    let custom_encoded = current_curve.encode();
    let on_commit_custom = Rc::clone(&callbacks.on_commit_ops);
    let custom_nid = edit_id.to_string();
    let custom_already = custom_selected;
    grid = grid.child(widgets::pill_button(
        format!("anim_easing:{ui_id}:custom"),
        "カスタム",
        None,
        custom_selected,
        true,
        false,
        Some(cell_inner_width(card_inner_w, cols, gap, 5)),
        27.0,
        11.0,
        theme,
        move |window, cx| {
            if custom_already {
                return;
            }
            on_commit_custom(
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: custom_nid.clone(),
                    prop: "easing".to_string(),
                    value: LiteralValue::Str(custom_encoded.clone()),
                }],
                window,
                cx,
            );
        },
    ));

    let on_curve = Rc::clone(&callbacks.on_start_curve_drag);
    let curve_node = edit_id.to_string();
    let graph = widgets::motion_curve_graph(
        format!("motion_curve:{ui_id}"),
        card_inner_w,
        112.0,
        current_curve,
        theme,
        move |handle, bounds, ev, window, cx| {
            on_curve(curve_node.clone(), handle, bounds, ev, window, cx);
        },
    );

    let reset_btn = if easing_is_set {
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        Some(widgets::icon_circle_button(
            format!("motion_easing_reset:{ui_id}"),
            Icon::RotateCcw,
            24.0,
            false,
            true,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::RemoveNodeProp {
                        node_id: nid.clone(),
                        prop: "easing".to_string(),
                    }],
                    window,
                    cx,
                );
            },
        ))
    } else {
        None
    };

    inspector_card(theme, card_outer_w, false, |card| {
        let mut header = motion_card_title("動きの緩急", theme);
        if let Some(reset) = reset_btn {
            header = header.child(reset);
        }
        card.child(header).child(grid).child(graph)
    })
}

fn render_motion_loop_card(
    edit_id: &str,
    current_loop: AnimationLoop,
    theme: &ResolvedTheme,
    card_outer_w: f32,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let options: [(&str, &str, AnimationLoop); 3] = [
        ("once", "1回", AnimationLoop::Once),
        ("infinite", "繰り返す", AnimationLoop::Infinite),
        ("alternate", "往復", AnimationLoop::Alternate),
    ];
    let cols = 3usize;
    let gap = 5.0_f32;
    let mut row = div().flex().flex_row().gap(px(gap)).w_full();
    for (idx, (value, label, mode)) in options.iter().enumerate() {
        let selected = current_loop == *mode;
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let ref_val = value.to_string();
        row = row.child(widgets::pill_button(
            format!("anim_loop:{nid}:{value}"),
            *label,
            None,
            selected,
            true,
            false,
            Some(cell_inner_width(card_inner_w, cols, gap, idx)),
            27.0,
            11.0,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: "loop".to_string(),
                        value: LiteralValue::Keyword(ref_val.clone()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }
    inspector_card(theme, card_outer_w, false, |card| {
        card.child(motion_card_title("繰り返し", theme)).child(row)
    })
}

#[allow(clippy::too_many_arguments)]
fn render_motion_keyframes_card(
    edit_id: &str,
    ui_id: &str,
    keyframes: &[AnimationKeyframe],
    selected: usize,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let selected = clamp_selected_keyframe(keyframes, selected);
    let len = keyframes.len();
    let add_payload = insert_keyframe_at_midpoint(keyframes, selected);
    let remove_payload = remove_keyframe_at(keyframes, selected);
    let can_add = add_payload.is_some();
    let can_remove = remove_payload.is_some();
    let on_update = Rc::clone(&callbacks.on_motion_update_keyframes);
    let on_update_remove = Rc::clone(&on_update);
    let update_id_add = edit_id.to_string();
    let update_id_remove = edit_id.to_string();
    let add_button = widgets::pill_button(
        format!("motion_kf_add:{ui_id}"),
        "追加",
        None,
        false,
        can_add,
        true,
        None,
        24.0,
        10.5,
        theme,
        move |window, cx| {
            if let Some((next, next_selected)) = add_payload.clone() {
                on_update(update_id_add.clone(), next, Some(next_selected), window, cx);
            }
        },
    );
    let remove_button = widgets::pill_button(
        format!("motion_kf_remove:{ui_id}"),
        "削除",
        None,
        false,
        can_remove,
        true,
        None,
        24.0,
        10.5,
        theme,
        move |window, cx| {
            if let Some((next, next_selected)) = remove_payload.clone() {
                on_update_remove(
                    update_id_remove.clone(),
                    next,
                    Some(next_selected),
                    window,
                    cx,
                );
            }
        },
    );
    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .w_full()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .whitespace_nowrap()
                        .child("キーフレーム"),
                )
                .child(widgets::neutral_badge_pill(
                    format!("{} / {}", selected + 1, len),
                    false,
                    theme,
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(add_button)
                .child(remove_button),
        );

    let on_select = Rc::clone(&callbacks.on_motion_select_keyframe);
    let select_ui_id = ui_id.to_string();
    let timeline = widgets::motion_keyframe_timeline(
        "motion_kf_track",
        ui_id,
        card_inner_w,
        keyframes,
        selected,
        theme,
        move |idx, window, cx| {
            on_select(select_ui_id.clone(), idx, window, cx);
        },
    );

    let selected_kf = keyframes[selected];
    let mono = fonts.mono();
    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let make_channel_drag = |channel: KeyframeChannel,
                             index: usize,
                             min: f64,
                             max: f64|
     -> Rc<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App)> {
        let on_drag = Rc::clone(&on_drag);
        let target = SliderTarget::MotionKeyframe {
            node_id: edit_id.to_string(),
            keyframe_index: index,
            channel,
            min,
            max,
        };
        Rc::new(move |ev, bounds, window, cx| {
            on_drag(target.clone(), bounds, ev, window, cx);
        })
    };

    let mut card_col = div().flex().flex_col().gap(px(6.0)).w_full();
    // Endpoints stay anchored at 0% / 100%; only internal keyframes expose an editable position row.
    if selected > 0 && selected + 1 < len {
        let time_min = (keyframes[selected - 1].at_percent.round() + 1.0) as f64;
        let time_max = (keyframes[selected + 1].at_percent.round() - 1.0) as f64;
        if time_min <= time_max {
            let time_key = keyframe_input_key(ui_id, selected, KeyframeChannel::Time);
            let time_entity = inputs.entities.get(&time_key);
            let time_value = (selected_kf.at_percent as f64).clamp(time_min, time_max);
            card_col = card_col.child(render_motion_channel_row(
                format!("motion_kf_time:{ui_id}"),
                "位置",
                time_value,
                time_min,
                time_max,
                "%",
                time_entity,
                Some(format_number(time_value)),
                mono.clone(),
                card_inner_w,
                theme,
                make_channel_drag(KeyframeChannel::Time, selected, time_min, time_max),
            ));
        }
    }
    for (channel, label) in [
        (KeyframeChannel::Opacity, "不透明度"),
        (KeyframeChannel::X, "横移動"),
        (KeyframeChannel::Y, "縦移動"),
    ] {
        let (target_min, target_max) = channel.slider_range();
        let value = channel.value(&selected_kf);
        let key = keyframe_input_key(ui_id, selected, channel);
        let entity = inputs.entities.get(&key);
        card_col = card_col.child(render_motion_channel_row(
            format!("motion_kf_{}:{ui_id}:{selected}", channel.key()),
            label,
            value.clamp(target_min, target_max),
            target_min,
            target_max,
            channel.unit(),
            entity,
            Some(format_number(value)),
            mono.clone(),
            card_inner_w,
            theme,
            make_channel_drag(channel, selected, target_min, target_max),
        ));
    }

    inspector_card(theme, card_outer_w, false, |card| {
        card.child(header).child(timeline).child(card_col)
    })
}

#[allow(clippy::too_many_arguments)]
fn render_motion_channel_row(
    id: String,
    label: &'static str,
    value: f64,
    min: f64,
    max: f64,
    unit: &'static str,
    input_entity: Option<&Entity<StudioTextInput>>,
    fallback_text: Option<String>,
    mono: SharedString,
    row_width: f32,
    theme: &ResolvedTheme,
    on_start_drag: Rc<dyn Fn(&MouseDownEvent, Bounds<Pixels>, &mut Window, &mut gpui::App)>,
) -> AnyElement {
    let label_w = 54.0_f32;
    let box_w = 58.0_f32;
    let unit_w = 18.0_f32;
    let slider_w = (row_width - label_w - box_w - unit_w - 22.0).max(64.0);
    let num_box = if let Some(entity) = input_entity {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .w(px(box_w))
            .h(px(26.0))
            .px(px(6.0))
            .rounded(px(7.0))
            .bg(theme.recessed_fill)
            .flex_shrink_0()
            .child(div().flex_1().min_w_0().child(entity.clone()))
    } else {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .w(px(box_w))
            .h(px(26.0))
            .px(px(6.0))
            .rounded(px(7.0))
            .bg(theme.recessed_fill)
            .flex_shrink_0()
            .child(
                div()
                    .font_family(mono)
                    .text_size(px(11.5))
                    .text_color(theme.text_primary)
                    .child(fallback_text.unwrap_or_else(|| format_number(value))),
            )
    };
    div()
        .id(SharedString::from(format!("motion_row:{id}")))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .w_full()
        .min_h(px(26.0))
        .child(
            div()
                .w(px(label_w))
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(theme.text_secondary)
                .whitespace_nowrap()
                .child(label),
        )
        .child(widgets::swiftui_slider(
            format!("motion_slider:{id}"),
            slider_w,
            value.clamp(min, max),
            min,
            max,
            None,
            true,
            theme,
            move |ev, bounds, window, cx| {
                on_start_drag(ev, bounds, window, cx);
            },
        ))
        .child(num_box)
        .child(
            div()
                .w(px(unit_w))
                .flex_shrink_0()
                .text_size(px(10.5))
                .text_color(theme.text_secondary)
                .child(unit),
        )
        .into_any_element()
}

/// Builds keyframe input specs for the Motion tab's custom timeline.
fn collect_motion_input_specs(
    client: &StudioClientState,
    node: &RenderNode,
    ui_state: &InspectorUiState,
    specs: &mut Vec<InspectorInputSpec>,
) {
    let props = client.effective_props(node);
    let spec = AnimationSpec::from_resolved_props(&props);
    let animate_raw = resolved_keyword(&props, "animate");
    let parsed_keyframes = props.get("keyframes").and_then(|v| match v {
        ResolvedPropValue::String { value } => parse_keyframes(value).ok(),
        _ => None,
    });
    let is_custom = animate_raw.as_deref() == Some("custom")
        || (animate_raw.is_none() && parsed_keyframes.is_some());
    let current_preset = spec
        .as_ref()
        .and_then(|s| s.preset)
        .or_else(|| animate_raw.as_deref().and_then(AnimationPreset::from_keyword));
    let is_active = spec.is_some() || is_custom;
    if !is_active {
        return;
    }
    let duration_default = spec.as_ref().map(|s| s.duration_ms).unwrap_or_else(|| {
        current_preset
            .map(AnimationSpec::default_duration_ms)
            .unwrap_or(refinel_core::animation::DEFAULT_DURATION_MS)
    });
    for (prop, default_value) in [("duration", duration_default), ("delay", 0.0_f32)] {
        let is_set_or_live = props.contains_key(prop);
        let value = match prop {
            "duration" => spec.as_ref().map(|s| s.duration_ms).unwrap_or(default_value),
            _ => spec.as_ref().map(|s| s.delay_ms).unwrap_or(default_value),
        };
        specs.push(InspectorInputSpec {
            key: format!("num:{}:{prop}", node.id),
            initial_value: if is_set_or_live {
                format_number(value as f64)
            } else {
                String::new()
            },
            placeholder: format_number(default_value as f64),
            monospace: true,
            align_right: true,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
    }
    if !is_custom {
        return;
    }
    let keyframes = parsed_keyframes.unwrap_or_else(default_custom_keyframes);
    let selected = ui_state.selected_keyframe(&node.id, keyframes.len());
    let kf = keyframes[selected];
    let time_is_internal = selected > 0 && selected + 1 < keyframes.len();
    if time_is_internal {
        let time_min = keyframes[selected - 1].at_percent.round() + 1.0;
        let time_max = keyframes[selected + 1].at_percent.round() - 1.0;
        if time_min <= time_max {
            specs.push(InspectorInputSpec {
                key: keyframe_input_key(&node.id, selected, KeyframeChannel::Time),
                initial_value: format_number(kf.at_percent as f64),
                placeholder: String::new(),
                monospace: true,
                align_right: true,
                sync_from_external: true,
                multiline: false,
                max_lines: 1,
            });
        }
    }
    for channel in [
        KeyframeChannel::Opacity,
        KeyframeChannel::X,
        KeyframeChannel::Y,
    ] {
        specs.push(InspectorInputSpec {
            key: keyframe_input_key(&node.id, selected, channel),
            initial_value: format_number(channel.value(&kf)),
            placeholder: String::new(),
            monospace: true,
            align_right: true,
            sync_from_external: true,
            multiline: false,
            max_lines: 1,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_animation_preset_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    theme: &ResolvedTheme,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node);
    let current = match effective {
        ResolvedPropValue::Keyword { value } => value.trim().trim_start_matches(':').to_string(),
        _ => String::new(),
    };
    let options: [(&str, &str, Icon); 10] = [
        ("none", "なし", Icon::CloseX),
        ("fade-in", "フェードイン", Icon::Sparkles),
        ("slide-up", "下から", Icon::ArrowUp),
        ("slide-down", "上から", Icon::ChevronDown),
        ("slide-left", "右から", Icon::ArrowRight),
        ("slide-right", "左から", Icon::ChevronRight),
        ("pulse", "脈動", Icon::Sparkles),
        ("float", "ふわふわ", Icon::ArrowUp),
        ("bounce", "弾む", Icon::ArrowUp),
        ("shake", "揺れる", Icon::Refresh),
    ];
    let mut grid = div().flex().flex_row().flex_wrap().gap(px(2.0)).w_full();
    let label_w = 16.0_f32;
    let cols = 2usize;
    let cell_gap = 5.0_f32;
    let per_cell = ((card_inner_w - cell_gap) / cols as f32).floor().max(70.0);
    for (idx, (value, label, icon)) in options.iter().enumerate() {
        let selected = if *value == "none" {
            !is_set_or_live || current.is_empty() || current == "none"
        } else {
            is_set_or_live && current.eq_ignore_ascii_case(value)
        };
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let pname = prop_name.to_string();
        let ref_val = value.to_string();
        if *value == "none" {
            grid = grid.child(widgets::pill_button(
                format!("anim_preset:{}:{value}", node.id),
                *label,
                Some(*icon),
                selected,
                true,
                false,
                Some(cell_inner_width(card_inner_w, cols, cell_gap, idx)),
                27.0,
                11.0,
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
        } else {
            grid = grid.child(widgets::pill_button(
                format!("anim_preset:{}:{value}", node.id),
                *label,
                Some(*icon),
                selected,
                true,
                false,
                Some(cell_inner_width(card_inner_w, cols, cell_gap, idx)),
                27.0,
                11.0,
                theme,
                move |window, cx| {
                    on_commit(
                        vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: pname.clone(),
                            value: LiteralValue::Keyword(ref_val.clone()),
                        }],
                        window,
                        cx,
                    );
                },
            ));
        }
    }
    let _ = label_w;
    let _ = per_cell;
    grid.into_any_element()
}

fn cell_inner_width(card_inner_w: f32, cols: usize, gap: f32, _idx: usize) -> f32 {
    ((card_inner_w - gap * (cols as f32 - 1.0)) / cols as f32)
        .floor()
        .max(58.0)
}

#[allow(clippy::too_many_arguments)]
fn render_literal_color_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    tokens: &TokensSnapshot,
    active_token: Option<&str>,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();
    if !tokens.colors.is_empty() {
        col = col.child(render_token_picker_strip(
            node,
            prop_name,
            TokenCategory::Color,
            active_token,
            tokens,
            theme,
            preview_is_dark,
            callbacks,
        ));
    }
    let current_hex = extract_hex(effective, preview_is_dark)
        .unwrap_or("#2563EB")
        .to_string();
    let picker_key = format!("lit_color:{ui_id}:{prop_name}");
    let target = ColorTarget::LiteralNodeProp {
        picker_key: picker_key.clone(),
        node_id: edit_id.to_string(),
        prop: prop_name.to_string(),
    };
    col = col.child(render_inline_color_picker(
        &picker_key,
        "カスタム",
        &current_hex,
        is_set_or_live,
        prop_name == "bg",
        target,
        ui_state,
        theme,
        fonts,
        card_inner_w,
        inputs,
        callbacks,
    ));
    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_inline_color_picker(
    picker_key: &str,
    label: &str,
    current_hex: &str,
    is_set_or_live: bool,
    is_transparent_when_unset: bool,
    target: ColorTarget,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let swatch_col = theme::parse_hex_hsla(current_hex).unwrap_or(theme.accent);
    let is_expanded = ui_state.expanded_color_pickers.contains(picker_key);
    let on_toggle = Rc::clone(&callbacks.on_toggle_color_picker);
    let pk_toggle = picker_key.to_string();
    let hover_bg = theme::lerp_hsla(theme.recessed_fill, theme.control_fill, 0.55);

    let swatch_el: AnyElement = if !is_set_or_live && is_transparent_when_unset {
        let slash_color = theme.text_tertiary;
        div()
            .w(px(17.0))
            .h(px(17.0))
            .rounded_full()
            .bg(theme.control_fill)
            .flex()
            .items_center()
            .justify_center()
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let ox = f32::from(bounds.origin.x);
                        let oy = f32::from(bounds.origin.y);
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height);
                        let mut b = gpui::PathBuilder::stroke(px(1.5));
                        b.move_to(gpui::point(px(ox + w * 0.24), px(oy + h * 0.76)));
                        b.line_to(gpui::point(px(ox + w * 0.76), px(oy + h * 0.24)));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, slash_color);
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    } else {
        div()
            .w(px(17.0))
            .h(px(17.0))
            .rounded_full()
            .bg(swatch_col)
            .shadow(theme.knob_shadows())
            .into_any_element()
    };

    let value_label: AnyElement = if is_set_or_live {
        div()
            .font_family(fonts.mono())
            .text_size(px(11.5))
            .text_color(theme.text_badge)
            .child(current_hex.to_string())
            .into_any_element()
    } else {
        div()
            .text_size(px(11.0))
            .text_color(theme.text_tertiary)
            .child("未設定")
            .into_any_element()
    };

    let trigger_row = div()
        .id(SharedString::from(format!("color_row:{picker_key}")))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .bg(theme.recessed_fill)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_toggle(pk_toggle.clone(), window, cx);
        })
        .child(
            div()
                .text_size(px(11.5))
                .text_color(theme.text_secondary)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(value_label)
                .child(swatch_el),
        );

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(7.0))
        .w_full()
        .child(trigger_row);

    if !is_expanded {
        return col.into_any_element();
    }

    let (h, s, v) = ui_state.sync_color_picker_external(picker_key, current_hex);
    let on_sv = Rc::clone(&callbacks.on_start_hsv_sv_drag);
    let target_sv = target.clone();
    let on_hue = Rc::clone(&callbacks.on_start_hsv_hue_drag);
    let target_hue = target;

    col = col
        .child(widgets::hsv_sv_plane(
            format!("hsv_sv:{picker_key}"),
            card_inner_w,
            112.0,
            h,
            s,
            v,
            theme.is_dark,
            move |ev, bounds, window, cx| {
                on_sv(target_sv.clone(), bounds, ev, window, cx);
            },
        ))
        .child(widgets::hsv_hue_bar(
            format!("hsv_hue:{picker_key}"),
            card_inner_w,
            h,
            theme.is_dark,
            move |ev, bounds, window, cx| {
                on_hue(target_hue.clone(), bounds, ev, window, cx);
            },
        ));

    let hex_key = format!("hex:{picker_key}");
    if let Some(entity) = inputs.entities.get(&hex_key) {
        col = col.child(
            div()
                .w_full()
                .h(px(28.0))
                .rounded(px(8.0))
                .bg(theme.recessed_fill)
                .flex()
                .items_center()
                .child(entity.clone()),
        );
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_token_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    category: &str,
    token_name: &str,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let edit_id = editable_node_id(node);
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();
    if let Some(cat) = parse_token_category(category) {
        col = col.child(render_token_picker_strip(
            node,
            prop_name,
            cat,
            Some(token_name),
            tokens,
            theme,
            preview_is_dark,
            callbacks,
        ));
    }
    if category == "color" {
        let current_hex = extract_hex(effective, preview_is_dark)
            .unwrap_or("#2563EB")
            .to_string();
        let picker_key = format!("detach_color:{}:{}", node.id, prop_name);
        let target = ColorTarget::LiteralNodeProp {
            picker_key: picker_key.clone(),
            node_id: edit_id.to_string(),
            prop: prop_name.to_string(),
        };
        col = col.child(render_inline_color_picker(
            &picker_key,
            "カスタム",
            &current_hex,
            true,
            false,
            target,
            ui_state,
            theme,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ));
    } else {
        let (min_v, max_v) = slider_range(prop_name);
        let current_val = match effective {
            ResolvedPropValue::Number { value } => *value,
            _ => 12.0,
        }
        .clamp(min_v, max_v);
        let label_w = 46.0_f32;
        let gap = 8.0_f32;
        let slider_w = (card_inner_w - label_w - gap).max(70.0);
        let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
        let target = SliderTarget::NodeNumber {
            node_id: edit_id.to_string(),
            prop: prop_name.to_string(),
            min: min_v,
            max: max_v,
            percent: false,
        };
        col = col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(gap))
                .w_full()
                .child(widgets::swiftui_slider(
                    format!("detach_num:{}:{}", node.id, prop_name),
                    slider_w,
                    current_val,
                    min_v,
                    max_v,
                    None,
                    true,
                    theme,
                    move |ev, bounds, window, cx| {
                        on_drag(target.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(
                    div()
                        .w(px(label_w))
                        .flex()
                        .justify_end()
                        .font_family(fonts.mono())
                        .text_size(px(11.5))
                        .text_color(theme.text_secondary)
                        .child(format!("{} pt", current_val.round() as i64)),
                ),
        );
    }
    col.into_any_element()
}

fn parse_style_defs(client: &StudioClientState) -> Vec<StyleDef> {
    if client.source_code.trim().is_empty() {
        return Vec::new();
    }
    refinel_core::parse_styles_from_source(&client.source_code).unwrap_or_default()
}

fn resolve_style_prop(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    style_name: &str,
    prop: &PropEntry,
) -> ResolvedPropValue {
    if let Some(value) = client
        .live_style_overrides
        .get(style_name)
        .and_then(|props| props.get(&prop.name))
    {
        return value.clone();
    }
    let is_color_prop = matches!(prop.name.as_str(), "bg" | "color" | "border-color");
    match &prop.value {
        PropValue::Literal(lit) => match lit {
            LiteralValue::Str(s) if is_color_prop => ResolvedPropValue::Color {
                light: s.clone(),
                dark: s.clone(),
            },
            LiteralValue::Str(s) => ResolvedPropValue::String { value: s.clone() },
            LiteralValue::Int(i) => ResolvedPropValue::Number { value: *i as f64 },
            LiteralValue::Float(f) => ResolvedPropValue::Number { value: *f },
            LiteralValue::Percent(p) => ResolvedPropValue::Percent { value: *p },
            LiteralValue::Bool(b) => ResolvedPropValue::Bool { value: *b },
            LiteralValue::Keyword(kw) => ResolvedPropValue::Keyword { value: kw.clone() },
        },
        PropValue::TokenRef { category, name, .. } => match category {
            TokenCategory::Color => {
                if let Some(pair) = client.effective_color_token(name) {
                    ResolvedPropValue::Color {
                        light: pair.light,
                        dark: pair.dark,
                    }
                } else if let Some(tok) = tokens.colors.iter().find(|c| c.name == *name) {
                    ResolvedPropValue::Color {
                        light: tok.light.clone(),
                        dark: tok.dark.clone(),
                    }
                } else {
                    ResolvedPropValue::Color {
                        light: "#2563EB".to_string(),
                        dark: "#60A5FA".to_string(),
                    }
                }
            }
            TokenCategory::Space | TokenCategory::Radius => {
                let value = client
                    .effective_number_token(*category, name)
                    .or_else(|| match category {
                        TokenCategory::Space => {
                            tokens.spaces.iter().find(|s| s.name == *name).map(|s| s.value)
                        }
                        TokenCategory::Radius => {
                            tokens.radii.iter().find(|r| r.name == *name).map(|r| r.value)
                        }
                        TokenCategory::Color => None,
                    })
                    .unwrap_or(0.0);
                ResolvedPropValue::Number { value }
            }
        },
        PropValue::IconRef { name, .. } => ResolvedPropValue::Icon { name: name.clone() },
        _ => ResolvedPropValue::String {
            value: String::new(),
        },
    }
}

fn editor_section_title(title: &'static str, theme: &ResolvedTheme) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_style_editor(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .w(px(card_outer_w))
        .flex_shrink_0();
    if tokens.styles.is_empty() {
        return column
            .child(inspector_card(theme, card_outer_w, false, |card| {
                card.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("スタイルなし"),
                )
            }))
            .into_any_element();
    }
    if !ui_state
        .selected_style
        .as_ref()
        .is_some_and(|selected| tokens.styles.iter().any(|name| name == selected))
    {
        ui_state.selected_style = Some(tokens.styles[0].clone());
    }
    let selected = ui_state.selected_style.clone().unwrap_or_default();
    const STYLE_EDITOR_MENU_KEY: &str = "@style_editor";
    let menu_open = ui_state.style_menu_open_key.as_deref() == Some(STYLE_EDITOR_MENU_KEY);
    let on_toggle = Rc::clone(&callbacks.on_toggle_style_menu);
    let trigger_key = STYLE_EDITOR_MENU_KEY.to_string();
    let mut picker = div().flex().flex_col().gap(px(6.0)).w_full();
    if menu_open {
        let on_close = Rc::clone(&callbacks.on_toggle_style_menu);
        let close_key = STYLE_EDITOR_MENU_KEY.to_string();
        picker = picker.child(
            div()
                .id("style_editor_search_trigger")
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
        let trigger_fg = theme.text_primary;
        let hover_bg = theme.control_hover;
        picker = picker.child(
            div()
                .id("style_editor_trigger")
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
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle(trigger_key.clone(), window, cx);
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(trigger_fg)
                        .child(selected.clone()),
                )
                .child(lucide_icon(Icon::ChevronUpDown, 14.0, theme.text_tertiary)),
        );
    }
    if menu_open {
        let query = inputs.style_search_query.trim();
        let query_lower = query.to_ascii_lowercase();
        let row_w = (card_inner_w - 12.0).max(120.0);
        let mut list = div()
            .id("style_editor_drawer")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(3.0))
            .w_full()
            .max_h(px(180.0))
            .overflow_y_scroll()
            .track_scroll(&ui_state.style_drawer_scroll)
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation());
        let matching: Vec<&String> = tokens
            .styles
            .iter()
            .filter(|name| {
                query.is_empty() || name.to_ascii_lowercase().contains(query_lower.as_str())
            })
            .collect();
        if matching.is_empty() {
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
            for style_name in matching {
                let on_select = Rc::clone(&callbacks.on_select_style);
                let on_close = Rc::clone(&callbacks.on_toggle_style_menu);
                let picked = style_name.clone();
                let close_key = STYLE_EDITOR_MENU_KEY.to_string();
                list = list.child(render_style_option_row(
                    format!("style_editor_pick:{style_name}"),
                    style_name.clone(),
                    selected == *style_name,
                    theme,
                    row_w,
                    move |window, cx| {
                        on_select(picked.clone(), window, cx);
                        on_close(close_key.clone(), window, cx);
                    },
                ));
            }
        }
        picker = picker.child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .w_full()
                .p(px(6.0))
                .rounded(px(10.0))
                .bg(theme.recessed_fill)
                .child(list),
        );
    }
    column = column.child(inspector_card(theme, card_outer_w, false, |card| {
        card.child(editor_section_title("スタイル", theme))
            .child(picker)
    }));

    let defs = parse_style_defs(client);
    let Some(def) = defs.iter().find(|style| style.name == selected) else {
        return column
            .child(inspector_card(theme, card_outer_w, false, |card| {
                card.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("スタイル定義を読み込めません"),
                )
            }))
            .into_any_element();
    };
    if def.props.is_empty() {
        column = column.child(inspector_card(theme, card_outer_w, false, |card| {
            card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text_secondary)
                    .child("編集項目なし"),
            )
        }));
        return column.into_any_element();
    }
    let style_node = RenderNode {
        id: style_target_node_id(&selected),
        source_id: None,
        kind: "box".to_string(),
        props: Vec::new(),
        base_props: Vec::new(),
        states: Vec::new(),
        active_branch: None,
        children: Vec::new(),
    };
    for prop in &def.props {
        let effective = resolve_style_prop(client, tokens, &selected, prop);
        let active_token = match &prop.value {
            PropValue::TokenRef { name, .. } => Some(name.as_str()),
            _ => None,
        };
        column = column.child(render_style_property_card(
            &style_node,
            &selected,
            prop,
            &effective,
            active_token,
            tokens,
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
    column.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_style_property_card(
    style_node: &RenderNode,
    style_name: &str,
    prop: &PropEntry,
    effective: &ResolvedPropValue,
    active_token: Option<&str>,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let prop_name = prop.name.as_str();
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let style_for_delete = style_name.to_string();
    let prop_for_delete = prop_name.to_string();
    let header = div()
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
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .whitespace_nowrap()
                .child(prop_display_title("box", prop_name).to_string()),
        )
        .child(widgets::icon_circle_button(
            format!("style_del:{style_name}:{prop_name}"),
            Icon::Trash,
            24.0,
            false,
            true,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::RemoveStyleProp {
                        style_name: style_for_delete.clone(),
                        prop: prop_for_delete.clone(),
                    }],
                    window,
                    cx,
                );
            },
        ));
    let body = match prop_name {
        "font" => render_font_editor(
            style_node,
            prop_name,
            effective,
            true,
            ui_state,
            theme,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "weight" => render_weight_editor(
            style_node,
            prop_name,
            effective,
            true,
            ui_state,
            theme,
            card_inner_w,
            callbacks,
        ),
        "bg" | "color" | "border-color" => render_literal_color_editor(
            style_node,
            prop_name,
            effective,
            true,
            tokens,
            active_token,
            ui_state,
            theme,
            preview_is_dark,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "icon" => render_icon_editor(
            style_node,
            prop_name,
            effective,
            true,
            ui_state,
            theme,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "align" => render_align_editor(
            style_node,
            prop_name,
            effective,
            theme,
            motion,
            card_inner_w,
            callbacks,
        ),
        "wrap" => render_wrap_editor(
            style_node,
            prop_name,
            effective,
            theme,
            motion,
            card_inner_w,
            callbacks,
        ),
        "width" | "height" => render_size_editor(
            style_node,
            prop_name,
            effective,
            true,
            true,
            tokens,
            theme,
            preview_is_dark,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "size" | "padding" | "margin" | "gap" | "radius" | "shadow" | "border" => {
            render_numeric_editor(
                style_node,
                prop_name,
                effective,
                true,
                tokens,
                active_token,
                theme,
                preview_is_dark,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            )
        }
        _ => render_literal_editor(
            style_node,
            prop_name,
            effective,
            true,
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
    };
    inspector_card(theme, card_outer_w, false, |card| {
        card.child(header).child(body)
    })
}

#[allow(clippy::too_many_arguments)]
fn render_theme_editor(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_outer_w: f32,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .w(px(card_outer_w))
        .flex_shrink_0();
    if tokens.colors.is_empty() && tokens.spaces.is_empty() && tokens.radii.is_empty() {
        return column
            .child(inspector_card(theme, card_outer_w, false, |card| {
                card.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("テーマ項目なし"),
                )
            }))
            .into_any_element();
    }

    if !tokens.colors.is_empty() {
        let selected_is_dark = ui_state.theme_color_is_dark.unwrap_or(preview_is_dark);
        let mode_labels = ["ライト", "ダーク"];
        let on_mode = Rc::clone(&callbacks.on_select_theme_color_mode);
        let mode_control = widgets::segmented_control(
            "theme_color_mode",
            "theme_color_mode_seg",
            &mode_labels,
            usize::from(selected_is_dark),
            card_inner_w,
            29.0,
            11.5,
            false,
            SegmentStyle::Accent,
            theme,
            motion,
            move |idx, window, cx| {
                on_mode(idx == 1, window, cx);
            },
        );
        let mut body = div().flex().flex_col().gap(px(8.0)).w_full();
        for tok in &tokens.colors {
            let pair = client
                .effective_color_token(&tok.name)
                .unwrap_or(ColorPair {
                    light: tok.light.clone(),
                    dark: tok.dark.clone(),
                });
            let (mode_key, hex, other_hex) = if selected_is_dark {
                ("dark", pair.dark.clone(), pair.light.clone())
            } else {
                ("light", pair.light.clone(), pair.dark.clone())
            };
            let picker_key = format!("tok_color:theme:{mode_key}:{}", tok.name);
            let target = ColorTarget::TokenColor {
                picker_key: picker_key.clone(),
                token_name: tok.name.clone(),
                is_dark: selected_is_dark,
                other_hex,
            };
            body = body.child(render_inline_color_picker(
                &picker_key,
                &tok.name,
                &hex,
                true,
                false,
                target,
                ui_state,
                theme,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ));
        }
        column = column.child(inspector_card(theme, card_outer_w, false, |card| {
            card.child(editor_section_title("カラー", theme))
                .child(mode_control)
                .child(body)
        }));
    }

    for (title, category, items) in [
        ("余白", TokenCategory::Space, tokens.spaces.as_slice()),
        ("角丸", TokenCategory::Radius, tokens.radii.as_slice()),
    ] {
        if items.is_empty() {
            continue;
        }
        let (min_v, max_v) = match category {
            TokenCategory::Space => (0.0, 64.0),
            TokenCategory::Radius => (0.0, 40.0),
            TokenCategory::Color => (0.0, 64.0),
        };
        let mut body = div().flex().flex_col().gap(px(10.0)).w_full();
        for tok in items {
            let value = client
                .effective_number_token(category, &tok.name)
                .unwrap_or(tok.value)
                .clamp(min_v, max_v);
            let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
            let target = SliderTarget::TokenNumber {
                category,
                token_name: tok.name.clone(),
                min: min_v,
                max: max_v,
            };
            let id_category = category.as_str();
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_primary)
                                    .child(tok.name.clone()),
                            )
                            .child(
                                div()
                                    .font_family(fonts.mono())
                                    .text_size(px(11.5))
                                    .text_color(theme.text_secondary)
                                    .child(format!("{} pt", value.round() as i64)),
                            ),
                    )
                    .child(widgets::swiftui_slider(
                        format!("theme_num:{id_category}:{}", tok.name),
                        card_inner_w,
                        value,
                        min_v,
                        max_v,
                        None,
                        true,
                        theme,
                        move |ev, bounds, window, cx| {
                            on_drag(target.clone(), bounds, ev, window, cx);
                        },
                    )),
            );
        }
        column = column.child(inspector_card(theme, card_outer_w, false, |card| {
            card.child(editor_section_title(title, theme))
                .child(body)
        }));
    }

    column.into_any_element()
}

fn render_expression_editor(
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
) -> AnyElement {
    if let Some(preview_row) = render_dynamic_value_preview(effective, theme, preview_is_dark, fonts)
    {
        preview_row
    } else {
        let (left_label, right_label) = match effective {
            ResolvedPropValue::Action { .. } => ("状態", "設定済み"),
            _ => ("現在の表示", "連動中"),
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .bg(theme.recessed_fill)
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.text_secondary)
                    .child(left_label),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.text_tertiary)
                    .child(right_label),
            )
            .into_any_element()
    }
}

fn render_dynamic_value_preview(
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
) -> Option<AnyElement> {
    let value_el: AnyElement = match effective {
        ResolvedPropValue::Action { .. } | ResolvedPropValue::StateBind { .. } => return None,
        ResolvedPropValue::String { value } => {
            if value.trim().is_empty() {
                return None;
            }
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_end()
                .overflow_hidden()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(value.clone()),
                )
                .into_any_element()
        }
        ResolvedPropValue::Number { value } => div()
            .font_family(fonts.mono())
            .text_size(px(11.5))
            .text_color(theme.text_primary)
            .whitespace_nowrap()
            .child(format!("{} pt", format_number(*value)))
            .into_any_element(),
        ResolvedPropValue::Percent { value } => div()
            .font_family(fonts.mono())
            .text_size(px(11.5))
            .text_color(theme.text_primary)
            .whitespace_nowrap()
            .child(format!("{}%", format_number(*value)))
            .into_any_element(),
        ResolvedPropValue::Bool { value } => div()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .child(if *value { "オン" } else { "オフ" })
            .into_any_element(),
        ResolvedPropValue::Color { light, dark } => {
            let hex = if preview_is_dark { dark } else { light };
            let swatch = theme::parse_hex_hsla(hex).unwrap_or(theme.accent);
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .child(
                    div()
                        .font_family(fonts.mono())
                        .text_size(px(11.5))
                        .text_color(theme.text_badge)
                        .child(hex.clone()),
                )
                .child(
                    div()
                        .w(px(15.0))
                        .h(px(15.0))
                        .rounded_full()
                        .bg(swatch)
                        .shadow(theme.knob_shadows()),
                )
                .into_any_element()
        }
        ResolvedPropValue::Keyword { value } => div()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .child(keyword_display_label(fonts::normalize_keyword(value)).to_string())
            .into_any_element(),
        ResolvedPropValue::Icon { name } => {
            catalog_icon(name, 14.0, theme.text_primary).into_any_element()
        }
    };

    Some(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .w_full()
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .bg(theme.recessed_fill)
            .overflow_hidden()
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.text_secondary)
                    .whitespace_nowrap()
                    .flex_shrink_0()
                    .child("現在の表示"),
            )
            .child(value_el)
            .into_any_element(),
    )
}

fn render_literal_string_editor(
    node_id: &str,
    prop_name: &str,
    theme: &ResolvedTheme,
    inputs: &InspectorInputs<'_>,
) -> AnyElement {
    let key = format!("str:{node_id}:{prop_name}");
    let mut box_el = div()
        .w_full()
        .h(px(28.0))
        .rounded(px(8.0))
        .bg(theme.recessed_fill)
        .flex()
        .items_center();
    if let Some(entity) = inputs.entities.get(&key) {
        box_el = box_el.child(entity.clone());
    }
    box_el.into_any_element()
}

fn render_keyword_pills(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    is_set_or_live: bool,
    options: &[&str],
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let current = match effective {
        ResolvedPropValue::Keyword { value } => fonts::normalize_keyword(value).to_string(),
        _ => options.first().copied().unwrap_or("center").to_string(),
    };
    let mut wrap = div().flex().flex_row().flex_wrap().gap(px(5.0)).w_full();
    for &opt in options {
        let is_sel = is_set_or_live && opt.eq_ignore_ascii_case(&current);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = edit_id.to_string();
        let pname = prop_name.to_string();
        let opt_s = opt.to_string();
        wrap = wrap.child(widgets::pill_button(
            format!("kw:{ui_id}:{prop_name}:{opt}"),
            keyword_display_label(opt).to_string(),
            None,
            is_sel,
            true,
            false,
            None,
            26.0,
            11.5,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.clone(),
                        prop: pname.clone(),
                        value: LiteralValue::Keyword(opt_s.clone()),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }
    wrap.into_any_element()
}

fn render_wrap_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let current = match TextWrap::from_resolved(Some(effective)) {
        TextWrap::Wrap => 0,
        TextWrap::NoWrap => 1,
        TextWrap::Ellipsis => 2,
    };
    let font_size = (((card_inner_w - 6.0) / 3.0 - 6.0) / 6.0).clamp(9.5, 11.5);
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = editable_node_id(node).to_string();
    let pname = prop_name.to_string();
    widgets::segmented_control(
        "wrap_mode",
        &format!("wrap_mode:{}:{}", node.id, prop_name),
        &["折り返す", "折り返さない", "省略"],
        current,
        card_inner_w,
        29.0,
        font_size,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            let keyword = match idx {
                1 => "nowrap",
                2 => "ellipsis",
                _ => "wrap",
            };
            on_commit(
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: nid.clone(),
                    prop: pname.clone(),
                    value: LiteralValue::Keyword(keyword.to_string()),
                }],
                window,
                cx,
            );
        },
    )
    .into_any_element()
}

fn render_align_editor(
    node: &RenderNode,
    prop_name: &str,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let current = match effective {
        ResolvedPropValue::Keyword { value } => fonts::normalize_keyword(value).to_string(),
        _ => "leading".to_string(),
    };
    let anchor = AlignAnchor::from_keyword(Some(current.as_str()));
    let edit_id = editable_node_id(node).to_string();
    let label_w = 24.0;
    let gap = 8.0;
    let control_w = (card_inner_w - label_w - gap).max(80.0);

    let make_axis_row = |label: &'static str, control: AnyElement| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(gap))
            .w_full()
            .child(
                div()
                    .w(px(label_w))
                    .flex_shrink_0()
                    .text_size(px(11.5))
                    .text_color(theme.text_secondary)
                    .child(label),
            )
            .child(control)
    };

    let on_commit_h = Rc::clone(&callbacks.on_commit_ops);
    let nid_h = edit_id.clone();
    let pname_h = prop_name.to_string();
    let current_for_h = current.clone();
    let horizontal_control = widgets::segmented_control(
        "align_h",
        &format!("align_h:{}:{}", node.id, prop_name),
        &["左揃え", "中央", "右揃え"],
        axis_align_index(anchor.horizontal),
        control_w,
        29.0,
        11.5,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            let horizontal = match idx {
                0 => AxisAlign::Start,
                2 => AxisAlign::End,
                _ => AxisAlign::Center,
            };
            let keyword =
                align_axis_keyword(Some(current_for_h.as_str()), Some(horizontal), None);
            on_commit_h(
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: nid_h.clone(),
                    prop: pname_h.clone(),
                    value: LiteralValue::Keyword(keyword.to_string()),
                }],
                window,
                cx,
            );
        },
    )
    .into_any_element();

    let on_commit_v = Rc::clone(&callbacks.on_commit_ops);
    let nid_v = edit_id;
    let pname_v = prop_name.to_string();
    let current_for_v = current;
    let vertical_control = widgets::segmented_control(
        "align_v",
        &format!("align_v:{}:{}", node.id, prop_name),
        &["上揃え", "中央", "下揃え"],
        axis_align_index(anchor.vertical),
        control_w,
        29.0,
        11.5,
        false,
        SegmentStyle::Accent,
        theme,
        motion,
        move |idx, window, cx| {
            let vertical = match idx {
                0 => AxisAlign::Start,
                2 => AxisAlign::End,
                _ => AxisAlign::Center,
            };
            let keyword =
                align_axis_keyword(Some(current_for_v.as_str()), None, Some(vertical));
            on_commit_v(
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: nid_v.clone(),
                    prop: pname_v.clone(),
                    value: LiteralValue::Keyword(keyword.to_string()),
                }],
                window,
                cx,
            );
        },
    )
    .into_any_element();

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w_full()
        .child(make_axis_row("左右", horizontal_control))
        .child(make_axis_row("上下", vertical_control))
        .into_any_element()
}

fn axis_align_index(align: AxisAlign) -> usize {
    match align {
        AxisAlign::Start => 0,
        AxisAlign::Center => 1,
        AxisAlign::End => 2,
    }
}

fn align_axis_keyword(
    current_keyword: Option<&str>,
    horizontal: Option<AxisAlign>,
    vertical: Option<AxisAlign>,
) -> &'static str {
    let mut anchor = AlignAnchor::from_keyword(current_keyword);
    if let Some(horizontal) = horizontal {
        anchor.horizontal = horizontal;
    }
    if let Some(vertical) = vertical {
        anchor.vertical = vertical;
    }
    anchor.keyword()
}

#[allow(clippy::too_many_arguments)]
fn render_token_picker_strip(
    node: &RenderNode,
    prop_name: &str,
    category: TokenCategory,
    active_token: Option<&str>,
    tokens: &TokensSnapshot,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let ui_id = node.id.as_str();
    let edit_id = editable_node_id(node);
    let mut row = div()
        .id(SharedString::from(format!("tok_strip:{ui_id}:{prop_name}")))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .w_full()
        .overflow_x_scroll();

    match category {
        TokenCategory::Color => {
            for tok in &tokens.colors {
                let is_cur = active_token == Some(tok.name.as_str());
                let hex = if preview_is_dark { &tok.dark } else { &tok.light };
                let swatch = theme::parse_hex_hsla(hex).unwrap_or(theme.text_secondary);
                let fill = if is_cur {
                    theme.accent
                } else {
                    theme.control_fill
                };
                let hover_fill = if is_cur {
                    theme.accent_hover
                } else {
                    theme.control_hover
                };
                let fg = if is_cur {
                    theme.on_accent
                } else {
                    theme.text_primary
                };
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                let tref = format!(":color/{}", tok.name);

                row = row.child(
                    div()
                        .id(SharedString::from(format!(
                            "ctok:{ui_id}:{prop_name}:{}",
                            tok.name
                        )))
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_shrink_0()
                        .gap(px(6.0))
                        .h(px(23.0))
                        .px(px(9.0))
                        .rounded_full()
                        .bg(fill)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_fill))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            on_commit(
                                vec![RewriteOp::SetNodePropToken {
                                    node_id: nid.clone(),
                                    prop: pname.clone(),
                                    token_ref: tref.clone(),
                                }],
                                window,
                                cx,
                            );
                        })
                        .child(
                            div()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded_full()
                                .bg(swatch)
                                .shadow(theme.pill_shadows()),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(fg)
                                .whitespace_nowrap()
                                .child(tok.name.clone()),
                        ),
                );
            }
        }
        TokenCategory::Space => {
            for tok in &tokens.spaces {
                let is_cur = active_token == Some(tok.name.as_str());
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                let tref = format!(":space/{}", tok.name);
                row = row.child(widgets::pill_button(
                    format!("stok:{ui_id}:{prop_name}:{}", tok.name),
                    format!("{} {}", tok.name, tok.value.round() as i64),
                    None,
                    is_cur,
                    true,
                    true,
                    None,
                    23.0,
                    11.0,
                    theme,
                    move |window, cx| {
                        on_commit(
                            vec![RewriteOp::SetNodePropToken {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                token_ref: tref.clone(),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }
        }
        TokenCategory::Radius => {
            for tok in &tokens.radii {
                let is_cur = active_token == Some(tok.name.as_str());
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = edit_id.to_string();
                let pname = prop_name.to_string();
                let tref = format!(":radius/{}", tok.name);
                row = row.child(widgets::pill_button(
                    format!("rtok:{ui_id}:{prop_name}:{}", tok.name),
                    format!("{} {}", tok.name, tok.value.round() as i64),
                    None,
                    is_cur,
                    true,
                    true,
                    None,
                    23.0,
                    11.0,
                    theme,
                    move |window, cx| {
                        on_commit(
                            vec![RewriteOp::SetNodePropToken {
                                node_id: nid.clone(),
                                prop: pname.clone(),
                                token_ref: tref.clone(),
                            }],
                            window,
                            cx,
                        );
                    },
                ));
            }
        }
    }

    row.into_any_element()
}

/// Collects desired text-input descriptors needed by the currently selected node in the Inspector,
/// so `StudioView` can keep GPUI `Entity<StudioTextInput>` instances up to date.
#[derive(Debug, Clone)]
pub struct InspectorInputSpec {
    pub key: String,
    pub initial_value: String,
    pub placeholder: String,
    pub monospace: bool,
    pub align_right: bool,
    pub sync_from_external: bool,
    pub multiline: bool,
    pub max_lines: usize,
}

pub fn collect_inspector_input_specs(
    client: &StudioClientState,
    ui_state: &InspectorUiState,
    is_dark: bool,
) -> Vec<InspectorInputSpec> {
    let mut specs = Vec::new();
    let Some(snapshot) = client.snapshot.as_ref() else {
        return specs;
    };
    match ui_state.edit_pane {
        EditPane::Style => {
            collect_style_input_specs(client, &snapshot.tokens, ui_state, is_dark, &mut specs);
            return specs;
        }
        EditPane::Theme => {
            collect_theme_input_specs(client, &snapshot.tokens, ui_state, is_dark, &mut specs);
            return specs;
        }
        EditPane::Element => {}
    }
    let Some(raw_node) = client.selected_node() else {
        return specs;
    };
    let selected_state = ui_state.active_node_state(raw_node);
    let base_edit_id = editable_node_id(raw_node).to_string();
    let (base_edit_node, _) = resolve_editing_node(raw_node, None);
    let (state_edit_node, state_overridden_props) = if selected_state.is_some() {
        let (snode, overridden) = resolve_editing_node(raw_node, selected_state.as_deref());
        (Some(snode), overridden)
    } else {
        (None, None)
    };
    let is_root = client.is_root_node(&raw_node.id);

    let (node, slots) = if let (Some(sname), Some(snode)) =
        (selected_state.as_deref(), state_edit_node.as_ref())
    {
        let empty = HashSet::new();
        let overridden_set = state_overridden_props.as_ref().unwrap_or(&empty);
        (
            snode,
            state_override_slots(
                snode,
                overridden_set,
                &ui_state.armed_state_overrides,
                &base_edit_id,
                sname,
                is_root,
            ),
        )
    } else {
        let active_cat = ui_state.active_category.resolve_for_kind(&raw_node.kind);
        if active_cat == InspectorCategory::Motion {
            collect_motion_input_specs(client, &base_edit_node, ui_state, &mut specs);
            return specs;
        }
        (
            &base_edit_node,
            category_prop_slots_for_node(&base_edit_node, active_cat, is_root),
        )
    };

    for slot in slots {
        let has_live = live_override_value(client, node, &slot.name).is_some();
        let is_set_or_live = slot.prop.is_some() || has_live;
        let effective = effective_slot_value(client, node, &slot, is_dark);
        let spec_node_id = node.id.clone();
        let is_literal_like = match slot.prop.as_ref().map(|p| &p.provenance) {
            None | Some(PropProvenance::Literal { .. }) => true,
            Some(PropProvenance::Token { category, .. }) => category == "style",
            _ => false,
        };

        if is_literal_like {
            match slot.name.as_str() {
                "font" => {
                    let custom = match &effective {
                        ResolvedPropValue::String { value } => value.trim().to_string(),
                        _ => String::new(),
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("font_custom:{}:{}", spec_node_id, slot.name),
                        initial_value: custom,
                        placeholder: "フォントを検索".to_string(),
                        monospace: false,
                        align_right: false,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                "icon" => {
                    if ui_state.icon_menu_open_key.as_deref()
                        == Some(format!("{}:{}", spec_node_id, slot.name).as_str())
                    {
                        specs.push(InspectorInputSpec {
                            key: format!("icon_search:{}:{}", spec_node_id, slot.name),
                            initial_value: String::new(),
                            placeholder: "アイコンを検索".to_string(),
                            monospace: false,
                            align_right: false,
                            sync_from_external: false,
                            multiline: false,
                            max_lines: 1,
                        });
                    }
                }
                "duration" | "delay" => {
                    let val_str = match &effective {
                        ResolvedPropValue::Number { value } => format_number(*value),
                        _ => "0".to_string(),
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{}", spec_node_id, slot.name),
                        initial_value: if is_set_or_live {
                            val_str
                        } else {
                            String::new()
                        },
                        placeholder: if slot.name == "duration" {
                            "340".to_string()
                        } else {
                            "0".to_string()
                        },
                        monospace: true,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                "width" | "height" => {
                    if is_set_or_live {
                        let value = match &effective {
                            ResolvedPropValue::Number { value }
                            | ResolvedPropValue::Percent { value } => Some(*value),
                            _ => None,
                        };
                        if let Some(value) = value {
                            specs.push(InspectorInputSpec {
                                key: format!("num:{}:{}", spec_node_id, slot.name),
                                initial_value: format_number(value),
                                placeholder: "0".to_string(),
                                monospace: true,
                                align_right: true,
                                sync_from_external: true,
                                multiline: false,
                                max_lines: 1,
                            });
                        }
                    }
                }
                "size" | "padding" | "margin" | "gap" | "radius" | "shadow" | "border" => {
                    let val_str = match &effective {
                        ResolvedPropValue::Number { value } => format_number(*value),
                        _ => "0".to_string(),
                    };
                    let (initial_value, placeholder) = if is_set_or_live {
                        (val_str, "0".to_string())
                    } else if slot.name == "shadow" {
                        (String::new(), "0".to_string())
                    } else {
                        (String::new(), "自動".to_string())
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{}", spec_node_id, slot.name),
                        initial_value,
                        placeholder,
                        monospace: is_set_or_live,
                        align_right: true,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
                "bg" | "color" | "border-color" => {
                    let pk = format!("lit_color:{}:{}", spec_node_id, slot.name);
                    if ui_state.expanded_color_pickers.contains(&pk) {
                        let hex = extract_hex(&effective, is_dark)
                            .unwrap_or("#2563EB")
                            .to_string();
                        let (initial_value, placeholder) = if is_set_or_live {
                            (hex, "#2563EB".to_string())
                        } else {
                            (String::new(), hex)
                        };
                        specs.push(InspectorInputSpec {
                            key: format!("hex:{pk}"),
                            initial_value,
                            placeholder,
                            monospace: true,
                            align_right: false,
                            sync_from_external: true,
                            multiline: false,
                            max_lines: 1,
                        });
                    }
                }
                _ => {
                    if let ResolvedPropValue::String { value } = &effective {
                        let placeholder = if slot.name == "placeholder" {
                            "プレースホルダ"
                        } else {
                            "テキスト"
                        };
                        specs.push(InspectorInputSpec {
                            key: format!("str:{}:{}", spec_node_id, slot.name),
                            initial_value: if is_set_or_live {
                                value.clone()
                            } else {
                                String::new()
                            },
                            placeholder: placeholder.to_string(),
                            monospace: false,
                            align_right: false,
                            sync_from_external: true,
                            multiline: false,
                            max_lines: 1,
                        });
                    }
                }
            }
        } else if let Some(PropProvenance::Token { category, .. }) =
            slot.prop.as_ref().map(|p| &p.provenance)
            && category == "color"
        {
            let pk = format!("detach_color:{}:{}", node.id, slot.name);
            if ui_state.expanded_color_pickers.contains(&pk) {
                let hex = extract_hex(&effective, is_dark)
                    .unwrap_or("#2563EB")
                    .to_string();
                specs.push(InspectorInputSpec {
                    key: format!("hex:{pk}"),
                    initial_value: hex,
                    placeholder: "#2563EB".to_string(),
                    monospace: true,
                    align_right: false,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            }
        }
    }

    specs
}

fn collect_style_input_specs(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    ui_state: &InspectorUiState,
    is_dark: bool,
    specs: &mut Vec<InspectorInputSpec>,
) {
    if tokens.styles.is_empty() {
        return;
    }
    let style_name = ui_state
        .selected_style
        .as_deref()
        .filter(|name| tokens.styles.iter().any(|s| s == name))
        .or_else(|| tokens.styles.first().map(String::as_str))
        .unwrap_or("");
    if style_name.is_empty() {
        return;
    }
    let defs = parse_style_defs(client);
    let Some(def) = defs.iter().find(|style| style.name == style_name) else {
        return;
    };
    let style_node_id = style_target_node_id(style_name);
    for prop in &def.props {
        let effective = resolve_style_prop(client, tokens, style_name, prop);
        match prop.name.as_str() {
            "font" => {
                let custom = match &effective {
                    ResolvedPropValue::String { value } => value.trim().to_string(),
                    _ => String::new(),
                };
                specs.push(InspectorInputSpec {
                    key: format!("font_custom:{style_node_id}:font"),
                    initial_value: custom,
                    placeholder: "フォントを検索".to_string(),
                    monospace: false,
                    align_right: false,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            }
            "icon" => {
                if ui_state.icon_menu_open_key.as_deref()
                    == Some(format!("{style_node_id}:icon").as_str())
                {
                    specs.push(InspectorInputSpec {
                        key: format!("icon_search:{style_node_id}:icon"),
                        initial_value: String::new(),
                        placeholder: "アイコンを検索".to_string(),
                        monospace: false,
                        align_right: false,
                        sync_from_external: false,
                        multiline: false,
                        max_lines: 1,
                    });
                }
            }
            "size" | "padding" | "margin" | "gap" | "radius" | "shadow" | "border" | "width"
            | "height" => {
                let initial_value = match &effective {
                    ResolvedPropValue::Number { value }
                    | ResolvedPropValue::Percent { value } => format_number(*value),
                    _ => "0".to_string(),
                };
                specs.push(InspectorInputSpec {
                    key: format!("num:{style_node_id}:{}", prop.name),
                    initial_value,
                    placeholder: "0".to_string(),
                    monospace: true,
                    align_right: true,
                    sync_from_external: true,
                    multiline: false,
                    max_lines: 1,
                });
            }
            "bg" | "color" | "border-color" => {
                let pk = format!("lit_color:{style_node_id}:{}", prop.name);
                if ui_state.expanded_color_pickers.contains(&pk) {
                    let hex = extract_hex(&effective, is_dark)
                        .unwrap_or("#2563EB")
                        .to_string();
                    specs.push(InspectorInputSpec {
                        key: format!("hex:{pk}"),
                        initial_value: hex,
                        placeholder: "#2563EB".to_string(),
                        monospace: true,
                        align_right: false,
                        sync_from_external: true,
                        multiline: false,
                        max_lines: 1,
                    });
                }
            }
            _ => {}
        }
    }
}

fn collect_theme_input_specs(
    client: &StudioClientState,
    tokens: &TokensSnapshot,
    ui_state: &InspectorUiState,
    preview_is_dark: bool,
    specs: &mut Vec<InspectorInputSpec>,
) {
    let selected_is_dark = ui_state.theme_color_is_dark.unwrap_or(preview_is_dark);
    let (mode, is_dark) = if selected_is_dark {
        ("dark", true)
    } else {
        ("light", false)
    };
    for tok in &tokens.colors {
        let pk = format!("tok_color:theme:{mode}:{}", tok.name);
        if ui_state.expanded_color_pickers.contains(&pk) {
            let hex = client
                .effective_color_token(&tok.name)
                .map(|pair| if is_dark { pair.dark } else { pair.light })
                .unwrap_or_else(|| {
                    if is_dark {
                        tok.dark.clone()
                    } else {
                        tok.light.clone()
                    }
                });
            specs.push(InspectorInputSpec {
                key: format!("hex:{pk}"),
                initial_value: hex,
                placeholder: "#2563EB".to_string(),
                monospace: true,
                align_right: false,
                sync_from_external: true,
                multiline: false,
                max_lines: 1,
            });
        }
    }
}

// MARK: - Metadata & Ordering Helpers

#[derive(Debug, Clone)]
pub struct PropertySlot {
    pub name: String,
    pub prop: Option<ResolvedProp>,
}

fn live_override_value(
    client: &StudioClientState,
    node: &RenderNode,
    prop_name: &str,
) -> Option<ResolvedPropValue> {
    client
        .live_node_prop_override(&node.id, node.source_id.as_deref(), prop_name)
        .cloned()
}

fn effective_slot_value(
    client: &StudioClientState,
    node: &RenderNode,
    slot: &PropertySlot,
    is_dark: bool,
) -> ResolvedPropValue {
    if let Some(prop) = slot.prop.as_ref() {
        return client.effective_value_for_node(node, prop);
    }
    if let Some(live) = live_override_value(client, node, &slot.name) {
        return live;
    }
    default_prop_value(&node.kind, &slot.name, is_dark)
}

fn default_prop_value(kind: &str, prop_name: &str, _is_dark: bool) -> ResolvedPropValue {
    match prop_name {
        "font" => ResolvedPropValue::Keyword {
            value: "system".to_string(),
        },
        "weight" => ResolvedPropValue::Keyword {
            value: if kind == "button" {
                "medium".to_string()
            } else {
                "regular".to_string()
            },
        },
        "size" => ResolvedPropValue::Number { value: 16.0 },
        "padding" => ResolvedPropValue::Number {
            value: if matches!(kind, "button" | "text-field") {
                12.0
            } else {
                0.0
            },
        },
        "margin" | "gap" | "radius" | "shadow" | "border" | "width" | "height" => {
            ResolvedPropValue::Number { value: 0.0 }
        }
        "align" => ResolvedPropValue::Keyword {
            value: "leading".to_string(),
        },
        "wrap" => ResolvedPropValue::Keyword {
            value: "wrap".to_string(),
        },
        "icon" => ResolvedPropValue::Icon {
            name: String::new(),
        },
        "animate" => ResolvedPropValue::Keyword {
            value: "none".to_string(),
        },
        "duration" => ResolvedPropValue::Number { value: 340.0 },
        "delay" => ResolvedPropValue::Number { value: 0.0 },
        "easing" => ResolvedPropValue::Keyword {
            value: "ease-out".to_string(),
        },
        "loop" => ResolvedPropValue::Keyword {
            value: "once".to_string(),
        },
        "color" => ResolvedPropValue::Color {
            light: "#0F172A".to_string(),
            dark: "#F8FAFC".to_string(),
        },
        "bg" => ResolvedPropValue::Color {
            light: "#F1F5F9".to_string(),
            dark: "#1E293B".to_string(),
        },
        "border-color" => ResolvedPropValue::Color {
            light: "#0F172A".to_string(),
            dark: "#F8FAFC".to_string(),
        },
        _ => ResolvedPropValue::String {
            value: String::new(),
        },
    }
}

fn standard_category_props(kind: &str, category: InspectorCategory) -> &'static [&'static str] {
    match (kind, category) {
        ("text", InspectorCategory::Text) => {
            &["value", "font", "weight", "size", "align", "wrap", "icon"]
        }
        ("button", InspectorCategory::Text) => &["label", "font", "weight", "size", "icon"],
        ("text-field", InspectorCategory::Text) => {
            &["placeholder", "font", "weight", "size", "align"]
        }
        ("vstack" | "hstack", InspectorCategory::Layout) => {
            &["gap", "padding", "margin", "align", "width", "height"]
        }
        ("box" | "zstack", InspectorCategory::Layout) => {
            &["padding", "margin", "align", "width", "height"]
        }
        ("text" | "button" | "text-field", InspectorCategory::Layout) => {
            &["padding", "margin", "width", "height"]
        }
        ("text" | "button" | "text-field", InspectorCategory::Appearance) => {
            &["color", "bg", "border-color", "radius", "shadow", "border"]
        }
        ("vstack" | "hstack" | "zstack" | "box", InspectorCategory::Appearance) => {
            &["bg", "border-color", "radius", "shadow", "border"]
        }
        (
            "vstack" | "hstack" | "zstack" | "box" | "text" | "button" | "text-field",
            InspectorCategory::Motion,
        ) => &["animate", "duration", "delay", "easing", "loop"],
        _ => &[],
    }
}

/// Returns every configurable property slot for `(node, category)` in deterministic order:
/// all supported properties for the node kind in that category (whether explicitly set or unset),
/// followed by any non-standard existing properties that belong to the category (e.g. `on-tap`, `bind`).
pub fn category_prop_slots(node: &RenderNode, category: InspectorCategory) -> Vec<PropertySlot> {
    category_prop_slots_for_node(node, category, false)
}

/// Same as `category_prop_slots`, excluding `width` and `height` for the screen root node
/// because screen roots always fill the viewport across Studio and all compiled targets.
pub fn category_prop_slots_for_node(
    node: &RenderNode,
    category: InspectorCategory,
    is_root: bool,
) -> Vec<PropertySlot> {
    if node.kind == "if" || node.kind == "for" {
        return Vec::new();
    }
    let standard = standard_category_props(&node.kind, category);
    // Text and button labels that support on-canvas inline editing don't need a duplicate
    // inspector field. Keep the field for icon-bearing or expression-backed content.
    let inline_text_prop = inline_editable_text_prop(node);
    let mut out = Vec::with_capacity(standard.len() + 2);
    let mut included: HashSet<&str> = HashSet::with_capacity(standard.len() + 2);

    for &name in standard {
        if inline_text_prop == Some(name) {
            continue;
        }
        if is_root && matches!(name, "width" | "height") {
            continue;
        }
        let existing = node.props.iter().find(|p| p.name == name).cloned();
        out.push(PropertySlot {
            name: name.to_string(),
            prop: existing,
        });
        included.insert(name);
    }

    for p in &node.props {
        if matches!(
            p.name.as_str(),
            "bind" | "on-tap" | "on-submit" | "style" | "animate-on"
        ) {
            continue;
        }
        if inline_text_prop == Some(p.name.as_str()) {
            continue;
        }
        if is_root && matches!(p.name.as_str(), "width" | "height") {
            continue;
        }
        if !included.contains(p.name.as_str())
            && InspectorCategory::for_prop(&node.kind, &p.name) == category
        {
            out.push(PropertySlot {
                name: p.name.clone(),
                prop: Some(p.clone()),
            });
            included.insert(p.name.as_str());
        }
    }

    out
}

pub fn node_kind_display_name(kind: &str) -> &'static str {
    match kind {
        "vstack" => "縦並び",
        "hstack" => "横並び",
        "zstack" => "重ね合わせ",
        "box" => "ボックス",
        "text" => "テキスト",
        "button" => "ボタン",
        "text-field" => "入力欄",
        "if" => "条件分岐",
        "for" => "リスト",
        _ => "要素",
    }
}

pub fn flatten_nodes<'a>(node: &'a RenderNode, out: &mut Vec<&'a RenderNode>) {
    if !node.id.is_empty() && node.kind != "if" && node.kind != "for" {
        out.push(node);
    }
    for child in &node.children {
        flatten_nodes(child, out);
    }
}

fn can_remove_prop(kind: &str, prop: &str) -> bool {
    if matches!(prop, "on-tap" | "on-submit") {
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

fn prop_display_title<'a>(kind: &str, name: &'a str) -> &'a str {
    match name {
        "font" => "フォント",
        "style" => "スタイル",
        "weight" => "ウェイト",
        "size" => "文字サイズ",
        "color" => "文字色",
        "bg" => "背景色",
        "border" => "外枠",
        "border-color" => "外枠の色",
        "icon" => "アイコン",
        "padding" => "パディング",
        "margin" => "マージン",
        "gap" => "要素間隔",
        "radius" => "角丸",
        "shadow" => "影の濃さ",
        "width" => "幅",
        "height" => "高さ",
        "offset-x" => "横オフセット",
        "offset-y" => "縦オフセット",
        "clip" => "はみ出しを切り抜く",
        "align" => {
            if matches!(kind, "text" | "text-field") {
                "テキスト揃え"
            } else {
                "整列"
            }
        }
        "wrap" => "折り返し",
        "placeholder" => "プレースホルダ",
        "bind" => "入力データ",
        "label" => "ラベル",
        "value" => "テキスト",
        "on-tap" => "タップ時の動作",
        "on-submit" => "送信時の動作",
        "animate" => "アニメーション",
        "duration" => "時間",
        "delay" => "開始まで",
        "loop" => "繰り返し",
        "easing" => "動きの緩急",
        other => other,
    }
}

fn keyword_display_label(keyword: &str) -> &str {
    match keyword.to_ascii_lowercase().as_str() {
        "leading" => "左揃え",
        "left" => "左揃え",
        "center" => "中央",
        "trailing" => "右揃え",
        "right" => "右揃え",
        "top" => "上揃え",
        "bottom" => "下揃え",
        "once" => "1回",
        "infinite" => "繰り返す",
        "alternate" => "往復",
        "linear" => "一定",
        "ease-in" => "ゆっくり開始",
        "ease-out" => "ゆっくり停止",
        "ease-in-out" => "なめらか",
        "spring" => "バネ",
        "fade-in" => "フェードイン",
        "slide-up" => "下から",
        "slide-down" => "上から",
        "slide-left" => "右から",
        "slide-right" => "左から",
        "pulse" => "脈動",
        "float" => "ふわふわ",
        "bounce" => "弾む",
        "shake" => "揺れる",
        "top-leading" => "左上",
        "top-trailing" => "右上",
        "bottom-leading" => "左下",
        "bottom-trailing" => "右下",
        "wrap" => "折り返す",
        "nowrap" => "折り返さない",
        "ellipsis" => "省略",
        _ => keyword,
    }
}

fn slider_range(prop_name: &str) -> (f64, f64) {
    match prop_name {
        "size" => (8.0, 72.0),
        "padding" | "margin" | "gap" => (0.0, 64.0),
        "radius" => (0.0, 40.0),
        "border" => (0.0, 24.0),
        "shadow" => (0.0, 100.0),
        "width" | "height" => (0.0, 400.0),
        "duration" => (50.0, 5000.0),
        "delay" => (0.0, 3000.0),
        _ => (0.0, 100.0),
    }
}

fn suggested_token_category(prop_name: &str, tokens: &TokensSnapshot) -> Option<TokenCategory> {
    match prop_name {
        "bg" | "color" | "border-color" if !tokens.colors.is_empty() => Some(TokenCategory::Color),
        "padding" | "margin" | "gap" | "border" if !tokens.spaces.is_empty() => {
            Some(TokenCategory::Space)
        }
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

pub fn format_number(val: f64) -> String {
    if (val - val.round()).abs() < 1e-6 {
        format!("{}", val.round() as i64)
    } else {
        format!("{val:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_node(kind: &str, props: Vec<ResolvedProp>) -> RenderNode {
        RenderNode {
            id: format!("sample_{kind}"),
            source_id: None,
            kind: kind.to_string(),
            props,
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            children: Vec::new(),
        }
    }

    #[test]
    fn expanded_color_picker_resyncs_on_external_change() {
        let mut state = InspectorUiState::default();
        let key = "lit_color:title:color";
        let blue_hsv = state.sync_color_picker_external(key, "#2563EB");
        let red_hsv = state.sync_color_picker_external(key, "#EF4444");
        assert!((red_hsv.0 - blue_hsv.0).abs() > 0.2);
    }

    #[test]
    fn text_node_exposes_all_configurable_slots_across_categories() {
        let node = sample_node(
            "text",
            vec![ResolvedProp {
                name: "value".to_string(),
                value: ResolvedPropValue::String {
                    value: "Hello".to_string(),
                },
                provenance: PropProvenance::Literal {
                    source: "\"Hello\"".to_string(),
                },
            }],
        );

        let text_slots: Vec<String> = category_prop_slots(&node, InspectorCategory::Text)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(
            text_slots,
            vec!["font", "weight", "size", "align", "wrap", "icon"]
        );

        let layout_slots = category_prop_slots(&node, InspectorCategory::Layout);
        assert_eq!(
            layout_slots
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            vec!["padding", "margin", "width", "height"]
        );

        let appearance_slots = category_prop_slots(&node, InspectorCategory::Appearance);
        assert_eq!(
            appearance_slots
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            vec!["color", "bg", "border-color", "radius", "shadow", "border"]
        );
        assert!(appearance_slots.iter().all(|s| s.prop.is_none()));
    }

    #[test]
    fn border_properties_expose_numeric_and_color_editors() {
        assert_eq!(
            InspectorCategory::for_prop("box", "border"),
            InspectorCategory::Appearance
        );
        assert_eq!(
            InspectorCategory::for_prop("box", "shadow"),
            InspectorCategory::Appearance
        );
        assert_eq!(
            InspectorCategory::for_prop("box", "radius"),
            InspectorCategory::Appearance
        );
        assert_eq!(
            InspectorCategory::for_prop("box", "border-color"),
            InspectorCategory::Appearance
        );
        assert_eq!(
            InspectorCategory::for_prop("box", "bg"),
            InspectorCategory::Appearance
        );
        assert_eq!(
            InspectorCategory::for_prop("text", "color"),
            InspectorCategory::Appearance
        );

        let node = sample_node(
            "box",
            vec![
                ResolvedProp {
                    name: "border".to_string(),
                    value: ResolvedPropValue::Number { value: 2.0 },
                    provenance: PropProvenance::Literal {
                        source: "2".to_string(),
                    },
                },
                ResolvedProp {
                    name: "border-color".to_string(),
                    value: ResolvedPropValue::Color {
                        light: "#EF4444".to_string(),
                        dark: "#F87171".to_string(),
                    },
                    provenance: PropProvenance::Literal {
                        source: "\"#EF4444\"".to_string(),
                    },
                },
            ],
        );
        let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
        client.snapshot = Some(refinel_core::RuntimeSnapshot {
            app_name: "Test".to_string(),
            screen: "Home".to_string(),
            tokens: TokensSnapshot {
                colors: Vec::new(),
                spaces: Vec::new(),
                radii: Vec::new(),
                styles: Vec::new(),
                usage_counts: std::collections::BTreeMap::new(),
            },
            capabilities: Vec::new(),
            state: std::collections::BTreeMap::new(),
            tree: node,
            revision: 1,
            component_prop_links: Default::default(),
        });
        client.selected_node_id = Some("sample_box".to_string());

        let mut ui = InspectorUiState::default();
        ui.set_category(InspectorCategory::Appearance);
        let appearance_specs = collect_inspector_input_specs(&client, &ui, false);
        let border_spec = appearance_specs
            .iter()
            .find(|s| s.key == "num:sample_box:border")
            .expect("border numeric input spec");
        assert_eq!(border_spec.initial_value, "2");
        assert!(border_spec.monospace);

        ui.expand_color_picker("lit_color:sample_box:border-color");
        let appearance_specs = collect_inspector_input_specs(&client, &ui, false);
        let color_spec = appearance_specs
            .iter()
            .find(|s| s.key == "hex:lit_color:sample_box:border-color")
            .expect("border color hex input spec");
        assert_eq!(color_spec.initial_value, "#EF4444");
    }

    #[test]
    fn all_element_kinds_share_canonical_category_tab_order() {
        let canonical = InspectorCategory::ALL;
        assert_eq!(InspectorCategory::Appearance.label(), "見た目");
        assert_eq!(
            InspectorCategory::parse("appearance"),
            Some(InspectorCategory::Appearance)
        );
        assert_eq!(
            InspectorCategory::parse("見た目"),
            Some(InspectorCategory::Appearance)
        );
        assert_eq!(
            InspectorCategory::parse("color"),
            Some(InspectorCategory::Appearance)
        );
        assert_eq!(
            canonical,
            [
                InspectorCategory::Text,
                InspectorCategory::Appearance,
                InspectorCategory::Layout,
                InspectorCategory::Motion,
            ]
        );

        for kind in ["text", "button", "text-field"] {
            assert_eq!(InspectorCategory::for_kind(kind), &canonical);
        }
        for kind in ["vstack", "hstack", "box"] {
            assert_eq!(
                InspectorCategory::for_kind(kind),
                &[
                    InspectorCategory::Appearance,
                    InspectorCategory::Layout,
                    InspectorCategory::Motion,
                ]
            );
        }
        for kind in ["text", "button", "text-field", "vstack", "hstack", "box"] {
            let positions: Vec<usize> = InspectorCategory::for_kind(kind)
                .iter()
                .map(|cat| {
                    canonical
                        .iter()
                        .position(|c| c == cat)
                        .expect("category present in canonical order")
                })
                .collect();
            assert!(
                positions.windows(2).all(|w| w[0] < w[1]),
                "tabs for '{kind}' must follow canonical order"
            );
        }
    }

    #[test]
    fn container_resolves_unavailable_text_category_to_first_tab() {
        let mut state = InspectorUiState::default();
        let vstack = sample_node("vstack", Vec::new());
        state.on_selection_changed(Some(&vstack), None);
        assert_eq!(state.active_category, InspectorCategory::Appearance);
    }

    #[test]
    fn each_element_restores_its_last_open_category() {
        let mut state = InspectorUiState::default();
        let text_a = sample_node("text", Vec::new());
        let text_b = RenderNode {
            id: "sample_text_b".to_string(),
            ..sample_node("text", Vec::new())
        };
        let vstack = sample_node("vstack", Vec::new());

        // Text -> container -> Text keeps the Text tab that was open.
        state.on_selection_changed(Some(&text_a), None);
        assert_eq!(state.active_category, InspectorCategory::Text);
        state.on_selection_changed(Some(&vstack), None);
        assert_eq!(state.active_category, InspectorCategory::Appearance);
        state.on_selection_changed(Some(&text_a), None);
        assert_eq!(state.active_category, InspectorCategory::Text);

        // Layout opened on one element does not leak to another element.
        state.set_category(InspectorCategory::Layout);
        state.on_selection_changed(Some(&text_b), None);
        assert_eq!(state.active_category, InspectorCategory::Text);
        state.on_selection_changed(Some(&text_a), None);
        assert_eq!(state.active_category, InspectorCategory::Layout);
        state.on_selection_changed(Some(&text_b), None);
        assert_eq!(state.active_category, InspectorCategory::Text);

        // A property-driven tab selection is remembered for its element as well.
        state.on_selection_changed(Some(&text_b), Some("bg"));
        assert_eq!(state.active_category, InspectorCategory::Appearance);
        state.on_selection_changed(Some(&vstack), None);
        state.on_selection_changed(Some(&text_b), None);
        assert_eq!(state.active_category, InspectorCategory::Appearance);
    }

    #[test]
    fn button_and_text_field_hide_non_manual_action_and_bind_props() {
        let btn = sample_node(
            "button",
            vec![
                ResolvedProp {
                    name: "label".to_string(),
                    value: ResolvedPropValue::String {
                        value: "+1".to_string(),
                    },
                    provenance: PropProvenance::Literal {
                        source: "\"+1\"".to_string(),
                    },
                },
                ResolvedProp {
                    name: "on-tap".to_string(),
                    value: ResolvedPropValue::Action {
                        name: "increment".to_string(),
                        args: Vec::new(),
                    },
                    provenance: PropProvenance::Literal {
                        source: "(call increment)".to_string(),
                    },
                },
            ],
        );
        let btn_names: Vec<String> = category_prop_slots(&btn, InspectorCategory::Text)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(btn_names, vec!["font", "weight", "size", "icon"]);

        let tf = sample_node(
            "text-field",
            vec![
                ResolvedProp {
                    name: "bind".to_string(),
                    value: ResolvedPropValue::StateBind {
                        state_name: "memo".to_string(),
                        value: String::new(),
                    },
                    provenance: PropProvenance::Literal {
                        source: "memo".to_string(),
                    },
                },
                ResolvedProp {
                    name: "on-submit".to_string(),
                    value: ResolvedPropValue::Action {
                        name: "submit-task".to_string(),
                        args: Vec::new(),
                    },
                    provenance: PropProvenance::Expression {
                        source: "(call submit-task)".to_string(),
                    },
                },
            ],
        );
        let tf_names: Vec<String> = category_prop_slots(&tf, InspectorCategory::Text)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(
            tf_names,
            vec!["placeholder", "font", "weight", "size", "align"]
        );
        assert_eq!(keyword_display_label("leading"), "左揃え");
        assert_eq!(keyword_display_label("top-trailing"), "右上");
        assert_eq!(keyword_display_label("wrap"), "折り返す");
        assert_eq!(keyword_display_label("nowrap"), "折り返さない");
        assert_eq!(keyword_display_label("ellipsis"), "省略");
        assert_eq!(prop_display_title("text", "wrap"), "折り返し");
    }

    #[test]
    fn align_defaults_to_leading_for_containers_and_text() {
        for kind in [
            "vstack",
            "hstack",
            "zstack",
            "box",
            "text",
            "text-field",
        ] {
            assert_eq!(
                default_prop_value(kind, "align", false),
                ResolvedPropValue::Keyword {
                    value: "leading".to_string(),
                },
                "align default for {kind}"
            );
        }
    }

    #[test]
    fn align_axis_editing_preserves_the_other_axis() {
        assert_eq!(
            align_axis_keyword(Some("top-leading"), Some(AxisAlign::End), None),
            "top-trailing"
        );
        assert_eq!(
            align_axis_keyword(Some("top-leading"), None, Some(AxisAlign::End)),
            "bottom-leading"
        );
        assert_eq!(align_axis_keyword(None, Some(AxisAlign::Start), None), "leading");
        assert_eq!(
            align_axis_keyword(None, None, Some(AxisAlign::Start)),
            "top-leading"
        );
        assert_eq!(
            align_axis_keyword(Some("top"), Some(AxisAlign::Center), None),
            "top"
        );
        assert_eq!(
            align_axis_keyword(Some("top"), Some(AxisAlign::Center), Some(AxisAlign::Center)),
            "center"
        );
        assert_eq!(axis_align_index(AxisAlign::Start), 0);
        assert_eq!(axis_align_index(AxisAlign::Center), 1);
        assert_eq!(axis_align_index(AxisAlign::End), 2);
    }

    #[test]
    fn icon_or_expression_text_keeps_inspector_text_field() {
        let literal = PropProvenance::Literal {
            source: "\"Hello\"".to_string(),
        };
        let icon_text = sample_node(
            "text",
            vec![
                ResolvedProp {
                    name: "value".to_string(),
                    value: ResolvedPropValue::String {
                        value: "Hello".to_string(),
                    },
                    provenance: literal.clone(),
                },
                ResolvedProp {
                    name: "icon".to_string(),
                    value: ResolvedPropValue::Icon {
                        name: "plus".to_string(),
                    },
                    provenance: literal.clone(),
                },
            ],
        );
        let icon_text_slots: Vec<String> =
            category_prop_slots(&icon_text, InspectorCategory::Text)
                .into_iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(
            icon_text_slots,
            vec!["value", "font", "weight", "size", "align", "wrap", "icon"]
        );

        let dynamic_button = sample_node(
            "button",
            vec![ResolvedProp {
                name: "label".to_string(),
                value: ResolvedPropValue::String {
                    value: "Save".to_string(),
                },
                provenance: PropProvenance::Expression {
                    source: "(str count)".to_string(),
                },
            }],
        );
        let dynamic_button_slots: Vec<String> =
            category_prop_slots(&dynamic_button, InspectorCategory::Text)
                .into_iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(
            dynamic_button_slots,
            vec!["label", "font", "weight", "size", "icon"]
        );
    }

    #[test]
    fn unset_numeric_shows_auto_while_explicit_zero_shows_zero() {
        let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
        let box_node = sample_node(
            "box",
            vec![ResolvedProp {
                name: "radius".to_string(),
                value: ResolvedPropValue::Number { value: 0.0 },
                provenance: PropProvenance::Literal {
                    source: "0".to_string(),
                },
            }],
        );
        let mut root_node = sample_node("vstack", Vec::new());
        root_node.id = "home".to_string();
        root_node.children.push(box_node);
        client.snapshot = Some(refinel_core::RuntimeSnapshot {
            app_name: "Test".to_string(),
            screen: "Home".to_string(),
            tokens: TokensSnapshot {
                colors: Vec::new(),
                spaces: Vec::new(),
                radii: Vec::new(),
                styles: Vec::new(),
                usage_counts: std::collections::BTreeMap::new(),
            },
            capabilities: Vec::new(),
            state: std::collections::BTreeMap::new(),
            tree: root_node,
            revision: 1,
            component_prop_links: Default::default(),
        });
        client.selected_node_id = Some("sample_box".to_string());

        let mut ui = InspectorUiState::default();
        ui.set_category(InspectorCategory::Appearance);
        let specs = collect_inspector_input_specs(&client, &ui, true);

        let radius = specs
            .iter()
            .find(|s| s.key == "num:sample_box:radius")
            .expect("explicit zero radius spec");
        assert_eq!(radius.initial_value, "0");
        assert!(radius.monospace);

        ui.set_category(InspectorCategory::Layout);
        let specs = collect_inspector_input_specs(&client, &ui, true);

        assert!(
            specs.iter().all(|s| s.key != "num:sample_box:width"),
            "content-sized width uses the 3-way mode control instead of a numeric input"
        );

        let padding = specs
            .iter()
            .find(|s| s.key == "num:sample_box:padding")
            .expect("unset padding spec");
        assert_eq!(padding.initial_value, "");
        assert_eq!(padding.placeholder, "自動");
        assert!(!padding.monospace);

        let margin = specs
            .iter()
            .find(|s| s.key == "num:sample_box:margin")
            .expect("unset margin spec");
        assert_eq!(margin.initial_value, "");
        assert_eq!(margin.placeholder, "自動");
        assert!(!margin.monospace);
    }

    #[test]
    fn for_node_is_skipped_from_static_prop_editing_and_labeled_in_japanese() {
        assert_eq!(node_kind_display_name("for"), "リスト");
        assert_eq!(node_kind_display_name("if"), "条件分岐");
        assert!(InspectorCategory::for_kind("for").is_empty());

        let row = RenderNode {
            id: "task_row#1".to_string(),
            source_id: Some("task_row".to_string()),
            kind: "hstack".to_string(),
            props: Vec::new(),
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            children: Vec::new(),
        };
        let for_node = RenderNode {
            id: "task_list".to_string(),
            source_id: None,
            kind: "for".to_string(),
            props: Vec::new(),
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            children: vec![row],
        };

        assert!(category_prop_slots(&for_node, InspectorCategory::Text).is_empty());
        assert!(category_prop_slots(&for_node, InspectorCategory::Layout).is_empty());
        assert!(category_prop_slots(&for_node, InspectorCategory::Appearance).is_empty());

        let mut flat = Vec::new();
        flatten_nodes(&for_node, &mut flat);
        let ids: Vec<&str> = flat.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["task_row#1"]);
    }

    #[test]
    fn inspector_specs_reflect_template_live_overrides_for_loop_items() {
        let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
        let row1 = RenderNode {
            id: "task_row#1".to_string(),
            source_id: Some("task_row".to_string()),
            kind: "hstack".to_string(),
            props: Vec::new(),
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            children: Vec::new(),
        };
        let row2 = RenderNode {
            id: "task_row#2".to_string(),
            source_id: Some("task_row".to_string()),
            kind: "hstack".to_string(),
            props: Vec::new(),
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            children: Vec::new(),
        };
        let root = RenderNode {
            id: "home".to_string(),
            source_id: None,
            kind: "vstack".to_string(),
            props: Vec::new(),
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            children: vec![RenderNode {
                id: "task_list".to_string(),
                source_id: None,
                kind: "for".to_string(),
                props: Vec::new(),
                base_props: Vec::new(),
                states: Vec::new(),
                active_branch: None,
                children: vec![row1, row2],
            }],
        };
        client.snapshot = Some(refinel_core::RuntimeSnapshot {
            app_name: "Test".to_string(),
            screen: "Home".to_string(),
            tokens: TokensSnapshot {
                colors: Vec::new(),
                spaces: Vec::new(),
                radii: Vec::new(),
                styles: Vec::new(),
                usage_counts: std::collections::BTreeMap::new(),
            },
            capabilities: Vec::new(),
            state: std::collections::BTreeMap::new(),
            tree: root,
            revision: 1,
            component_prop_links: Default::default(),
        });

        // Apply live override from row #1, then inspect sibling row #2!
        client.set_live_node_override(
            "task_row#1",
            "radius",
            ResolvedPropValue::Number { value: 18.0 },
        );
        client.selected_node_id = Some("task_row#2".to_string());

        let mut ui = InspectorUiState::default();
        ui.set_category(InspectorCategory::Appearance);
        let specs = collect_inspector_input_specs(&client, &ui, false);
        let radius = specs
            .iter()
            .find(|s| s.key == "num:task_row#2:radius")
            .expect("radius input spec for row #2");
        assert_eq!(radius.initial_value, "18");
        assert!(radius.monospace);
    }

    #[test]
    fn root_node_hides_width_and_height_even_when_present_while_children_keep_them() {
        let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
        let child_box = RenderNode {
            id: "card".to_string(),
            source_id: None,
            kind: "box".to_string(),
            props: vec![ResolvedProp {
                name: "width".to_string(),
                value: ResolvedPropValue::Number { value: 388.0 },
                provenance: PropProvenance::Literal {
                    source: "388".to_string(),
                },
            }],
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            children: Vec::new(),
        };
        let root = RenderNode {
            id: "home".to_string(),
            source_id: None,
            kind: "vstack".to_string(),
            props: vec![
                ResolvedProp {
                    name: "width".to_string(),
                    value: ResolvedPropValue::Number { value: 420.0 },
                    provenance: PropProvenance::Literal {
                        source: "420".to_string(),
                    },
                },
                ResolvedProp {
                    name: "height".to_string(),
                    value: ResolvedPropValue::Number { value: 800.0 },
                    provenance: PropProvenance::Literal {
                        source: "800".to_string(),
                    },
                },
            ],
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            children: vec![child_box],
        };
        client.snapshot = Some(refinel_core::RuntimeSnapshot {
            app_name: "Test".to_string(),
            screen: "Home".to_string(),
            tokens: TokensSnapshot {
                colors: Vec::new(),
                spaces: Vec::new(),
                radii: Vec::new(),
                styles: Vec::new(),
                usage_counts: std::collections::BTreeMap::new(),
            },
            capabilities: Vec::new(),
            state: std::collections::BTreeMap::new(),
            tree: root,
            revision: 1,
            component_prop_links: Default::default(),
        });

        let mut ui = InspectorUiState::default();
        ui.set_category(InspectorCategory::Layout);

        // Selecting root hides width and height while keeping layout spacing.
        client.selected_node_id = Some("home".to_string());
        let root_node = client.selected_node().expect("root selected");
        assert!(client.is_root_node(&root_node.id));
        let root_slot_names: Vec<String> =
            category_prop_slots_for_node(root_node, InspectorCategory::Layout, true)
                .into_iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(
            root_slot_names,
            vec!["gap", "padding", "margin", "align"]
        );

        let root_specs = collect_inspector_input_specs(&client, &ui, false);
        assert!(!root_specs.iter().any(|s| s.key == "num:home:width"));
        assert!(!root_specs.iter().any(|s| s.key == "num:home:height"));

        // Selecting child preserves width and height editing.
        client.selected_node_id = Some("card".to_string());
        let child_node = client.selected_node().expect("child selected");
        assert!(!client.is_root_node(&child_node.id));
        let child_specs = collect_inspector_input_specs(&client, &ui, false);
        assert!(child_specs.iter().any(|s| s.key == "num:card:width"));
        assert!(!child_specs.iter().any(|s| s.key == "num:card:height"));

        // Appearance properties remain available on the root node.
        client.selected_node_id = Some("home".to_string());
        ui.set_category(InspectorCategory::Appearance);
        let root_node = client.selected_node().expect("root selected");
        let root_appearance_names: Vec<String> =
            category_prop_slots_for_node(root_node, InspectorCategory::Appearance, true)
                .into_iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(
            root_appearance_names,
            vec!["bg", "border-color", "radius", "shadow", "border"]
        );
        let root_appearance_specs = collect_inspector_input_specs(&client, &ui, false);
        assert!(
            root_appearance_specs
                .iter()
                .any(|s| s.key == "num:home:radius")
        );
        assert!(
            root_appearance_specs
                .iter()
                .any(|s| s.key == "num:home:shadow")
        );
    }

    #[test]
    fn edit_pane_labels_and_parse_roundtrip() {
        assert_eq!(
            EditPane::ALL.map(EditPane::label),
            ["要素", "スタイル", "テーマ"]
        );
        for pane in EditPane::ALL {
            assert_eq!(EditPane::from_index(pane.index()), pane);
            assert_eq!(EditPane::parse(pane.label()), Some(pane));
        }
        assert_eq!(EditPane::parse("element"), Some(EditPane::Element));
        assert_eq!(EditPane::parse("style"), Some(EditPane::Style));
        assert_eq!(EditPane::parse("theme"), Some(EditPane::Theme));
        assert_eq!(EditPane::parse("unknown"), None);
    }

    #[test]
    fn element_color_token_slot_uses_detach_picker_input() {
        let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
        let btn = sample_node(
            "button",
            vec![ResolvedProp {
                name: "bg".to_string(),
                value: ResolvedPropValue::Color {
                    light: "#2563EB".to_string(),
                    dark: "#60A5FA".to_string(),
                },
                provenance: PropProvenance::Token {
                    token_ref: ":color/primary".to_string(),
                    category: "color".to_string(),
                    token_name: "primary".to_string(),
                },
            }],
        );
        client.snapshot = Some(refinel_core::RuntimeSnapshot {
            app_name: "Test".to_string(),
            screen: "Home".to_string(),
            tokens: TokensSnapshot {
                colors: vec![refinel_core::ColorTokenSnapshot {
                    name: "primary".to_string(),
                    light: "#2563EB".to_string(),
                    dark: "#60A5FA".to_string(),
                }],
                spaces: Vec::new(),
                radii: Vec::new(),
                styles: Vec::new(),
                usage_counts: std::collections::BTreeMap::new(),
            },
            capabilities: Vec::new(),
            state: std::collections::BTreeMap::new(),
            tree: btn,
            revision: 1,
            component_prop_links: Default::default(),
        });
        client.selected_node_id = Some("sample_button".to_string());

        let mut ui = InspectorUiState::default();
        ui.set_category(InspectorCategory::Appearance);
        ui.expand_color_picker("detach_color:sample_button:bg");
        ui.expand_color_picker("tok_color:sample_button:bg:primary");

        let specs = collect_inspector_input_specs(&client, &ui, false);
        assert!(
            specs
                .iter()
                .any(|s| s.key == "hex:detach_color:sample_button:bg")
        );
        assert!(
            !specs
                .iter()
                .any(|s| s.key == "hex:tok_color:sample_button:bg:primary")
        );
    }

    #[test]
    fn keyframe_helpers_insert_remove_interpolate_and_clamp() {
        let kfs = parse_keyframes("0% opacity=0 y=20; 100% opacity=100 y=0").unwrap();
        let (inserted, idx) = insert_keyframe_at_midpoint(&kfs, 0).expect("room for midpoint");
        assert_eq!(idx, 1);
        assert_eq!(inserted.len(), 3);
        assert!((inserted[1].at_percent - 50.0).abs() < 0.01);
        assert!((inserted[1].opacity - 0.5).abs() < 0.01);
        assert!((inserted[1].y - 10.0).abs() < 0.01);

        let mut edited = inserted.clone();
        let applied = update_keyframe_channel(&mut edited, 1, KeyframeChannel::Time, 140.0);
        assert_eq!(applied, 99.0, "internal time clamps below the 100% endpoint");
        let applied = update_keyframe_channel(&mut edited, 1, KeyframeChannel::X, -999.0);
        assert_eq!(applied, -(MAX_OFFSET_PX as f64));
        let applied = update_keyframe_channel(&mut edited, 0, KeyframeChannel::Opacity, 35.4);
        assert_eq!(applied, 35.0);
        assert!((edited[0].opacity - 0.35).abs() < 0.001);

        let (removed, next_idx) = remove_keyframe_at(&edited, 1).expect("internal removal");
        assert_eq!(removed.len(), 2);
        assert_eq!(next_idx, 0);
        assert_eq!(removed[0].at_percent, 0.0);
        assert_eq!(removed[1].at_percent, 100.0);
        assert!(remove_keyframe_at(&removed, 0).is_none());
        assert!(remove_keyframe_at(&removed, 1).is_none());
        assert!(insert_keyframe_at_midpoint(&kfs, 0).is_some());
    }

    #[test]
    fn keyframe_input_keys_roundtrip() {
        let key = keyframe_input_key("card", 2, KeyframeChannel::Y);
        assert_eq!(key, "kf:card:2:y");
        assert_eq!(
            parse_keyframe_input_key(&key),
            Some(("card".to_string(), 2, KeyframeChannel::Y))
        );
        assert_eq!(
            parse_keyframe_input_key("kf:node:with:colon:1:time"),
            Some(("node:with:colon".to_string(), 1, KeyframeChannel::Time))
        );
        assert!(parse_keyframe_input_key("num:card:y").is_none());
    }

    #[test]
    fn changing_keyframe_list_selection_clamps() {
        let kfs = default_custom_keyframes();
        let mut state = InspectorUiState::default();
        state.set_selected_keyframe("card", 5);
        assert_eq!(state.selected_keyframe("card", kfs.len()), 1);
        assert_eq!(state.selected_keyframe("other", kfs.len()), 0);
    }


    #[test]
    fn motion_preset_selection_removes_keyframes_and_none_clears_animation() {
        let source = r#"(app PresetSwitch
  (screen Home
    (view
      (vstack :id "root"
        (box :id "card" :animate :custom :duration 900
          :keyframes "0% opacity=0; 100% opacity=100")))))
"#;
        let app = refinel_core::parse_app(source).expect("parse");
        let card = app.screens[0].view.find_by_id("card").expect("card");
        let ops = motion_preset_selection_ops(
            "card",
            Some(AnimationPreset::FadeIn),
            card.prop("animate").is_some(),
            card.prop("keyframes").is_some(),
        );
        let updated = refinel_core::apply_rewrites(source, &ops).expect("apply preset");
        assert!(refinel_core::verify_source(&updated).valid);
        assert!(updated.contains(":animate :fade-in"));
        assert!(!updated.contains(":keyframes"));
        assert!(updated.contains(":duration 900"));

        let app2 = refinel_core::parse_app(&updated).expect("reparse");
        let card2 = app2.screens[0].view.find_by_id("card").expect("card");
        let ops = motion_preset_selection_ops(
            "card",
            None,
            card2.prop("animate").is_some(),
            card2.prop("keyframes").is_some(),
        );
        let cleared = refinel_core::apply_rewrites(&updated, &ops).expect("apply none");
        assert!(refinel_core::verify_source(&cleared).valid);
        assert!(!cleared.contains(":animate"));
        assert!(!cleared.contains(":keyframes"));
        assert!(cleared.contains(":duration 900"));

        let ops = motion_preset_selection_ops("card", None, false, false);
        assert!(ops.is_empty());
    }

    #[test]
    fn motion_custom_conversion_preserves_preset_and_verifies() {
        let source = r#"(app MotionConv
  (screen Home
    (view
      (vstack :id "root"
        (button :id "cta" :label "Go" :animate :slide-up :duration 700 :loop :alternate)))))
"#;
        let app = refinel_core::parse_app(source).expect("parse source");
        let node = app.screens[0]
            .view
            .find_by_id("cta")
            .expect("button node");
        let spec = AnimationSpec::from_view_node(node);
        assert!(spec.is_some());
        let ops = motion_custom_conversion_ops(
            "cta",
            spec.as_ref(),
            node.prop("duration").is_some(),
            node.prop("loop").is_some(),
        );
        let updated = refinel_core::apply_rewrites(source, &ops).expect("apply conversion");
        let report = refinel_core::verify_source(&updated);
        assert!(report.valid, "converted source valid: {:?}", report.diagnostics);
        assert!(updated.contains(":animate :custom"));
        assert!(updated.contains(":keyframes "));
        let app2 = refinel_core::parse_app(&updated).expect("reparse");
        let node2 = app2.screens[0]
            .view
            .find_by_id("cta")
            .expect("button node");
        let spec2 = AnimationSpec::from_view_node(node2).expect("custom spec");
        assert!(spec2.is_custom());
        assert_eq!(spec2.duration_ms, 700.0);
        assert_eq!(spec2.loop_mode, AnimationLoop::Alternate);
        assert_eq!(spec2.keyframes.len(), 2);
        assert!((spec2.keyframes[0].y - 18.0).abs() < 0.01);

        // A node with no animation converts to an editable default entrance.
        let plain = r#"(app PlainConv
  (screen Home
    (view
      (vstack :id "root"
        (text :id "title" :value "Hi")))))
"#;
        let app_plain = refinel_core::parse_app(plain).expect("parse plain");
        let title = app_plain.screens[0]
            .view
            .find_by_id("title")
            .expect("title node");
        let ops = motion_custom_conversion_ops(
            "title",
            None,
            title.prop("duration").is_some(),
            title.prop("loop").is_some(),
        );
        let updated_plain = refinel_core::apply_rewrites(plain, &ops).expect("apply plain conversion");
        assert!(refinel_core::verify_source(&updated_plain).valid);
        let app_plain2 = refinel_core::parse_app(&updated_plain).expect("reparse plain");
        let title2 = app_plain2.screens[0]
            .view
            .find_by_id("title")
            .expect("title node");
        let spec = AnimationSpec::from_view_node(title2).expect("default custom spec");
        assert!(spec.is_custom());
        assert_eq!(spec.keyframes.len(), 2);
        assert_eq!(spec.loop_mode, AnimationLoop::Once);
    }

    #[test]
    fn motion_input_specs_include_timing_and_selected_keyframe_fields() {
        let box_node = sample_node(
            "box",
            vec![
                ResolvedProp {
                    name: "animate".to_string(),
                    value: ResolvedPropValue::Keyword {
                        value: "custom".to_string(),
                    },
                    provenance: PropProvenance::Literal {
                        source: ":custom".to_string(),
                    },
                },
                ResolvedProp {
                    name: "duration".to_string(),
                    value: ResolvedPropValue::Number { value: 800.0 },
                    provenance: PropProvenance::Literal {
                        source: "800".to_string(),
                    },
                },
                ResolvedProp {
                    name: "keyframes".to_string(),
                    value: ResolvedPropValue::String {
                        value: "0% opacity=0 y=12; 50% opacity=100 y=-4; 100% opacity=100 y=0"
                            .to_string(),
                    },
                    provenance: PropProvenance::Literal {
                        source: "\"0% opacity=0 y=12; 50% opacity=100 y=-4; 100% opacity=100 y=0\""
                            .to_string(),
                    },
                },
                ResolvedProp {
                    name: "easing".to_string(),
                    value: ResolvedPropValue::String {
                        value: "0.2 0.8 0.4 1".to_string(),
                    },
                    provenance: PropProvenance::Literal {
                        source: "\"0.2 0.8 0.4 1\"".to_string(),
                    },
                },
                ResolvedProp {
                    name: "loop".to_string(),
                    value: ResolvedPropValue::Keyword {
                        value: "alternate".to_string(),
                    },
                    provenance: PropProvenance::Literal {
                        source: ":alternate".to_string(),
                    },
                },
            ],
        );
        let mut root_node = sample_node("vstack", Vec::new());
        root_node.id = "home".to_string();
        root_node.children.push(box_node);
        let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
        client.snapshot = Some(refinel_core::RuntimeSnapshot {
            app_name: "Motion".to_string(),
            screen: "Home".to_string(),
            tokens: TokensSnapshot {
                colors: Vec::new(),
                spaces: Vec::new(),
                radii: Vec::new(),
                styles: Vec::new(),
                usage_counts: std::collections::BTreeMap::new(),
            },
            capabilities: Vec::new(),
            state: std::collections::BTreeMap::new(),
            tree: root_node,
            revision: 1,
            component_prop_links: Default::default(),
        });
        client.selected_node_id = Some("sample_box".to_string());
        let mut ui = InspectorUiState::default();
        ui.set_category(InspectorCategory::Motion);
        let specs = collect_inspector_input_specs(&client, &ui, true);
        let find = |key: &str| specs.iter().find(|s| s.key == key).cloned();
        assert_eq!(find("num:sample_box:duration").expect("duration").initial_value, "800");
        assert_eq!(find("num:sample_box:delay").expect("delay").initial_value, "");
        assert_eq!(find("kf:sample_box:0:opacity").expect("opacity0").initial_value, "0");
        assert_eq!(find("kf:sample_box:0:y").expect("y0").initial_value, "12");
        assert!(find("kf:sample_box:0:time").is_none());

        ui.set_selected_keyframe("sample_box", 1);
        let specs = collect_inspector_input_specs(&client, &ui, true);
        let find = |key: &str| specs.iter().find(|s| s.key == key).cloned();
        assert_eq!(find("kf:sample_box:1:time").expect("time1").initial_value, "50");
        assert_eq!(find("kf:sample_box:1:opacity").expect("opacity1").initial_value, "100");
        assert_eq!(find("kf:sample_box:1:y").expect("y1").initial_value, "-4");
        assert_eq!(find("kf:sample_box:1:x").expect("x1").initial_value, "0");
    }

    #[test]
    fn motion_category_slots_and_icon_search_inputs_work() {
        let node = sample_node("text", Vec::new());
        let motion: Vec<String> = category_prop_slots(&node, InspectorCategory::Motion)
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(
            motion,
            vec!["animate", "duration", "delay", "easing", "loop"]
        );
        assert_eq!(
            InspectorCategory::parse("motion"),
            Some(InspectorCategory::Motion)
        );
        assert_eq!(
            InspectorCategory::parse("動き"),
            Some(InspectorCategory::Motion)
        );
        assert_eq!(
            InspectorCategory::for_prop("text", "duration"),
            InspectorCategory::Motion
        );
        assert_eq!(
            InspectorCategory::for_prop("button", "easing"),
            InspectorCategory::Motion
        );
        assert_eq!(
            InspectorCategory::for_prop("box", "keyframes"),
            InspectorCategory::Motion
        );
        assert_eq!(
            InspectorCategory::for_prop("box", "animate-on"),
            InspectorCategory::Motion
        );
    }
    #[test]
    fn named_style_editor_has_dedicated_input_keys() {
        let src = r##"(app StyleInspector
  (tokens
    (color :ink :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8)
    (radius :md 10))
  (styles
    (style :subtitle
      :font "Georgia"
      :size 12
      :weight :bold
      :color :color/ink))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "sub1" :value "COLLECTION" :style :style/subtitle)
        (text :id "sub2" :value "ATELIER" :style :style/subtitle)))))
"##;
        let runtime =
            refinel_core::Runtime::new(refinel_core::parse_app(src).expect("parse")).expect("rt");
        let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
        client.apply_server_message(refinel_server::ServerMessage::Snapshot {
            snapshot: runtime.snapshot(),
            source: src.to_string(),
            can_undo: false,
            can_redo: false,
        });
        client.selected_node_id = Some("sub1".to_string());
        let mut ui = InspectorUiState::default();
        ui.set_category(InspectorCategory::Text);

        // Element pane always edits the selected element, using its own input keys.
        let specs = collect_inspector_input_specs(&client, &ui, true);
        assert!(specs.iter().any(|s| {
            s.key == "num:sub1:size" && s.initial_value == "12"
        }));
        assert!(specs.iter().any(|s| {
            s.key == "font_custom:sub1:font" && s.initial_value == "Georgia"
        }));
        assert!(!specs.iter().any(|s| s.key.contains("@style/")));

        // Style pane edits the selected shared style definition directly.
        ui.edit_pane = EditPane::Style;
        ui.selected_style = Some("subtitle".to_string());
        let specs = collect_inspector_input_specs(&client, &ui, true);
        assert!(specs.iter().any(|s| {
            s.key == "num:@style/subtitle:size" && s.initial_value == "12"
        }));
        assert!(specs.iter().any(|s| {
            s.key == "font_custom:@style/subtitle:font" && s.initial_value == "Georgia"
        }));
        assert!(!specs.iter().any(|s| s.key.contains(":sub1:size")));

        // Theme pane exposes explicit Light / Dark color inputs for the active mode only.
        ui.edit_pane = EditPane::Theme;
        ui.theme_color_is_dark = Some(false);
        ui.expand_color_picker("tok_color:theme:light:ink");
        let specs = collect_inspector_input_specs(&client, &ui, true);
        assert!(specs.iter().any(|s| {
            s.key == "hex:tok_color:theme:light:ink" && s.initial_value == "#0F172A"
        }));
        assert!(
            !specs
                .iter()
                .any(|s| s.key == "hex:tok_color:theme:dark:ink")
        );
        ui.theme_color_is_dark = Some(true);
        ui.expand_color_picker("tok_color:theme:dark:ink");
        let specs = collect_inspector_input_specs(&client, &ui, true);
        assert!(specs.iter().any(|s| {
            s.key == "hex:tok_color:theme:dark:ink" && s.initial_value == "#F8FAFC"
        }));
        assert!(
            !specs
                .iter()
                .any(|s| s.key == "hex:tok_color:theme:light:ink")
        );
    }

    #[test]
    fn style_prop_resolution_uses_tokens_and_live_style_overrides() {
        let src = r##"(app StyleResolve
  (tokens
    (color :ink :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8))
  (styles
    (style :subtitle
      :color :color/ink
      :size :space/sm
      :weight :bold))
  (screen Home
    (view
      (vstack :id "root"
        (text :id "sub1" :value "Hello" :style :style/subtitle)))))
"##;
        let app = refinel_core::parse_app(src).expect("parse");
        let runtime = refinel_core::Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();
        let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
        client.apply_server_message(refinel_server::ServerMessage::Snapshot {
            snapshot: snap.clone(),
            source: src.to_string(),
            can_undo: false,
            can_redo: false,
        });
        let style = &parse_style_defs(&client)[0];
        let color_prop = style.prop("color").expect("color prop");
        assert_eq!(
            resolve_style_prop(&client, &snap.tokens, "subtitle", color_prop),
            ResolvedPropValue::Color {
                light: "#0F172A".to_string(),
                dark: "#F8FAFC".to_string(),
            }
        );
        let size_prop = style.prop("size").expect("size prop");
        assert_eq!(
            resolve_style_prop(&client, &snap.tokens, "subtitle", size_prop),
            ResolvedPropValue::Number { value: 8.0 }
        );
        client.set_live_node_override(
            "@style/subtitle",
            "size",
            ResolvedPropValue::Number { value: 14.0 },
        );
        let style = &parse_style_defs(&client)[0];
        let size_prop = style.prop("size").expect("size prop");
        assert_eq!(
            resolve_style_prop(&client, &snap.tokens, "subtitle", size_prop),
            ResolvedPropValue::Number { value: 14.0 }
        );
    }

    #[test]
    fn width_height_mode_switch_handles_content_fill_and_fixed() {
        let fill = ResolvedPropValue::Keyword {
            value: "fill".to_string(),
        };
        let number = ResolvedPropValue::Number { value: 388.0 };
        assert_eq!(size_mode_index(&fill, true), 1);
        assert_eq!(size_mode_index(&number, true), 2);
        assert_eq!(size_mode_index(&number, false), 0);

        let ops_to_fill = size_mode_ops("card", "width", 1, false, false, &number);
        assert!(matches!(
            ops_to_fill.as_slice(),
            [RewriteOp::SetNodePropLiteral {
                prop,
                value: LiteralValue::Keyword(kw),
                ..
            }] if prop == "width" && kw == "fill"
        ));

        let ops_to_content = size_mode_ops("card", "width", 0, true, true, &fill);
        assert!(matches!(
            ops_to_content.as_slice(),
            [RewriteOp::RemoveNodeProp { prop, .. }] if prop == "width"
        ));

        let ops_to_fixed = size_mode_ops("card", "width", 2, true, true, &fill);
        assert!(matches!(
            ops_to_fixed.as_slice(),
            [RewriteOp::SetNodePropLiteral {
                value: LiteralValue::Int(DEFAULT_FIXED_SIZE),
                ..
            }]
        ));
        assert!(size_mode_ops("card", "width", 1, true, true, &fill).is_empty());

        let box_node = sample_node(
            "box",
            vec![
                ResolvedProp {
                    name: "width".to_string(),
                    value: fill,
                    provenance: PropProvenance::Literal {
                        source: ":fill".to_string(),
                    },
                },
                ResolvedProp {
                    name: "height".to_string(),
                    value: number,
                    provenance: PropProvenance::Literal {
                        source: "388".to_string(),
                    },
                },
            ],
        );
        let mut root_node = sample_node("vstack", Vec::new());
        root_node.id = "home".to_string();
        root_node.children.push(box_node);
        let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
        client.snapshot = Some(refinel_core::RuntimeSnapshot {
            app_name: "Test".to_string(),
            screen: "Home".to_string(),
            tokens: TokensSnapshot {
                colors: Vec::new(),
                spaces: Vec::new(),
                radii: Vec::new(),
                styles: Vec::new(),
                usage_counts: std::collections::BTreeMap::new(),
            },
            capabilities: Vec::new(),
            state: std::collections::BTreeMap::new(),
            tree: root_node,
            revision: 1,
            component_prop_links: Default::default(),
        });
        client.selected_node_id = Some("sample_box".to_string());
        let mut ui = InspectorUiState::default();
        ui.set_category(InspectorCategory::Layout);
        let specs = collect_inspector_input_specs(&client, &ui, true);
        assert!(specs.iter().all(|s| s.key != "num:sample_box:width"));
        let height = specs
            .iter()
            .find(|s| s.key == "num:sample_box:height")
            .expect("fixed height spec");
        assert_eq!(height.initial_value, "388");
        assert!(height.monospace);
    }
    #[test]
    fn motion_trigger_selection_ops_set_remove_and_noop() {
        let set_ops = motion_trigger_selection_ops("card", Some("tap/press_btn"), false);
        assert_eq!(set_ops.len(), 1);
        assert!(matches!(
            &set_ops[0],
            RewriteOp::SetNodePropLiteral { node_id, prop, value: LiteralValue::Keyword(value) }
                if node_id == "card" && prop == "animate-on" && value == "tap/press_btn"
        ));
        let submit_ops = motion_trigger_selection_ops("result", Some("submit/search_input"), false);
        assert!(matches!(
            &submit_ops[0],
            RewriteOp::SetNodePropLiteral { node_id, prop, value: LiteralValue::Keyword(value) }
                if node_id == "result" && prop == "animate-on" && value == "submit/search_input"
        ));
        let remove_ops = motion_trigger_selection_ops("card", None, true);
        assert_eq!(remove_ops.len(), 1);
        assert!(matches!(
            &remove_ops[0],
            RewriteOp::RemoveNodeProp { node_id, prop }
                if node_id == "card" && prop == "animate-on"
        ));
        assert!(motion_trigger_selection_ops("card", None, false).is_empty());
    }

    fn trigger_test_node(
        id: &str,
        kind: &str,
        props: Vec<(&str, &str)>,
        children: Vec<RenderNode>,
    ) -> RenderNode {
        RenderNode {
            id: id.to_string(),
            source_id: None,
            kind: kind.to_string(),
            props: props
                .into_iter()
                .map(|(name, value)| ResolvedProp {
                    name: name.to_string(),
                    value: ResolvedPropValue::String {
                        value: value.to_string(),
                    },
                    provenance: PropProvenance::Literal {
                        source: format!("\"{value}\""),
                    },
                })
                .collect(),
            active_branch: None,
            base_props: Vec::new(),
            states: Vec::new(),
            children,
        }
    }

    #[test]
    fn animation_trigger_sources_collect_target_ids_for_events() {
        let tree = trigger_test_node(
            "root",
            "vstack",
            vec![],
            vec![
                trigger_test_node("press_btn", "button", vec![("label", "Press")], vec![]),
                trigger_test_node(
                    "search_input",
                    "text-field",
                    vec![("placeholder", "Search")],
                    vec![],
                ),
                trigger_test_node("reset_btn", "button", vec![("label", "Reset")], vec![]),
                trigger_test_node("plain_input", "text-field", vec![], vec![]),
            ],
        );
        let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
        client.snapshot = Some(refinel_core::RuntimeSnapshot {
            app_name: "Test".to_string(),
            screen: "Home".to_string(),
            tokens: TokensSnapshot {
                colors: Vec::new(),
                spaces: Vec::new(),
                radii: Vec::new(),
                styles: Vec::new(),
                usage_counts: std::collections::BTreeMap::new(),
            },
            capabilities: Vec::new(),
            state: std::collections::BTreeMap::new(),
            tree,
            revision: 1,
            component_prop_links: Default::default(),
        });
        let mut sources = Vec::new();
        let mut seen = std::collections::HashSet::new();
        collect_animation_trigger_sources(
            &client.snapshot.as_ref().unwrap().tree,
            &mut seen,
            &mut sources,
        );
        let rows: Vec<(&str, &str)> = sources
            .iter()
            .map(|source| (source.event, source.source_id.as_str()))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("tap", "press_btn"),
                ("submit", "search_input"),
                ("tap", "reset_btn"),
                ("submit", "plain_input"),
            ]
        );

        let tap_ids = |query: &str| -> Vec<String> {
            matching_animation_trigger_targets(&sources, "tap", query)
                .into_iter()
                .map(|source| source.source_id.clone())
                .collect()
        };
        let submit_ids = |query: &str| -> Vec<String> {
            matching_animation_trigger_targets(&sources, "submit", query)
                .into_iter()
                .map(|source| source.source_id.clone())
                .collect()
        };
        assert_eq!(tap_ids(""), vec!["press_btn", "reset_btn"]);
        assert_eq!(tap_ids("set_"), vec!["reset_btn"]);
        assert_eq!(tap_ids("PRESS"), vec!["press_btn"]);
        assert!(tap_ids("search").is_empty());
        assert_eq!(submit_ids(""), vec!["search_input", "plain_input"]);
        assert_eq!(submit_ids("inp"), vec!["search_input", "plain_input"]);
        assert_eq!(
            parse_animation_trigger_keyword(Some("tap/press_btn")),
            (Some("tap"), Some("press_btn"))
        );
        assert_eq!(
            parse_animation_trigger_keyword(Some(":submit/search_input")),
            (Some("submit"), Some("search_input"))
        );
        assert_eq!(
            parse_animation_trigger_keyword(Some("hold/press_btn")),
            (None, None)
        );
        assert_eq!(parse_animation_trigger_keyword(None), (None, None));
    }

    #[test]
    fn motion_trigger_event_and_target_ops_choose_event_and_target_separately() {
        let sources = vec![
            AnimationTriggerSource {
                event: "tap",
                source_id: "press_btn".to_string(),
            },
            AnimationTriggerSource {
                event: "tap",
                source_id: "reset_btn".to_string(),
            },
            AnimationTriggerSource {
                event: "submit",
                source_id: "search_input".to_string(),
            },
        ];
        let assert_keyword = |ops: Vec<RewriteOp>, expected: &str| {
            assert_eq!(ops.len(), 1);
            assert!(
                matches!(
                    &ops[0],
                    RewriteOp::SetNodePropLiteral { node_id, prop, value: LiteralValue::Keyword(value) }
                        if node_id == "card" && prop == "animate-on" && value == expected
                ),
                "unexpected ops: {ops:?}"
            );
        };

        let appear =
            motion_trigger_event_selection_ops("card", None, Some("press_btn"), &sources, true);
        assert_eq!(appear.len(), 1);
        assert!(matches!(
            &appear[0],
            RewriteOp::RemoveNodeProp { node_id, prop }
                if node_id == "card" && prop == "animate-on"
        ));
        assert!(motion_trigger_event_selection_ops("card", None, None, &sources, false).is_empty());

        assert_keyword(
            motion_trigger_event_selection_ops("card", Some("tap"), None, &sources, false),
            "tap/press_btn",
        );
        assert_keyword(
            motion_trigger_event_selection_ops(
                "card",
                Some("tap"),
                Some("reset_btn"),
                &sources,
                true,
            ),
            "tap/reset_btn",
        );
        assert_keyword(
            motion_trigger_event_selection_ops(
                "card",
                Some("tap"),
                Some("search_input"),
                &sources,
                true,
            ),
            "tap/press_btn",
        );
        assert_keyword(
            motion_trigger_event_selection_ops("card", Some("submit"), None, &sources, true),
            "submit/search_input",
        );
        assert_keyword(
            motion_trigger_target_selection_ops("card", "tap", "reset_btn"),
            "tap/reset_btn",
        );
        assert!(
            motion_trigger_event_selection_ops("card", Some("submit"), None, &sources[..2], true)
                .is_empty()
        );
    }

    #[test]
    fn component_state_bar_layout_and_editing_node_resolution() {
        use refinel_core::schema::{UiLocale, base_node_state_label, localize_node_state_label};

        assert_eq!(base_node_state_label(UiLocale::Ja), "通常");
        assert_eq!(base_node_state_label(UiLocale::En), "Default");
        assert_eq!(display_node_state_label("on"), "オン");
        assert_eq!(display_node_state_label("off"), "オフ");
        assert_eq!(display_node_state_label("active"), "選択中");
        assert_eq!(display_node_state_label("selected"), "選択中");
        assert_eq!(display_node_state_label("highlighted"), "強調");
        assert_eq!(display_node_state_label("disabled"), "無効");
        assert_eq!(display_node_state_label("loading"), "読込中");
        assert_eq!(display_node_state_label("error"), "エラー");
        assert_eq!(display_node_state_label("completed"), "完了");
        assert_eq!(display_node_state_label("pinned"), "ピン留め");
        assert_eq!(localize_node_state_label("selected", UiLocale::En), "Selected");
        assert_eq!(localize_node_state_label("pinned", UiLocale::En), "Pinned");
        assert_eq!(
            localize_node_state_label("out-of-stock", UiLocale::En),
            "Out of stock"
        );
        assert_eq!(display_node_state_label("out-of-stock"), "out-of-stock");

        assert!(should_use_state_segment_bar(&["通常", "点灯"], 312.0));
        assert!(should_use_state_segment_bar(&["通常", "オン", "オフ"], 312.0));
        assert!(should_use_state_segment_bar(
            &["通常", "オン", "オフ", "無効"],
            312.0
        ));
        // More than 4 segments or very long names fall back to the overflow menu.
        assert!(!should_use_state_segment_bar(
            &["通常", "オン", "オフ", "ホバー", "無効"],
            312.0
        ));
        assert!(!should_use_state_segment_bar(
            &["通常", "very-long-component-state-name", "another-long-state"],
            312.0
        ));

        let src = r##"(app StateUiTest
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#E2E8F0" :dark "#1E293B")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (state active :bool false)
    (view
      (vstack :id "root" :bg :color/bg
        (button :id "toggle_btn" :label "Off" :bg :color/surface :color :color/text :radius 12
          (when :on active
            :label "On"
            :bg :color/primary
            :color :color/on-accent))))))
"##;
        let app = refinel_core::parse_app(src).expect("parse");
        let runtime = refinel_core::Runtime::new(app).expect("runtime");
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(refinel_server::ServerMessage::Snapshot {
            snapshot: runtime.snapshot(),
            source: src.to_string(),
            can_undo: false,
            can_redo: false,
        });

        let tree = client.snapshot.as_ref().unwrap().tree.clone();
        let btn = tree.find_by_id("toggle_btn").expect("toggle_btn");

        let (base_edit, base_overridden) = resolve_editing_node(btn, None);
        assert_eq!(base_edit.id, "toggle_btn");
        assert!(base_overridden.is_none());
        assert_eq!(
            base_edit.props.iter().find(|p| p.name == "label").map(|p| &p.value),
            Some(&ResolvedPropValue::String {
                value: "Off".to_string()
            })
        );

        let (on_edit, on_overridden) = resolve_editing_node(btn, Some("on"));
        assert_eq!(on_edit.id, "@state/toggle_btn/on");
        let overridden = on_overridden.expect("overridden set");
        assert!(overridden.contains("label"));
        assert!(overridden.contains("bg"));
        assert!(overridden.contains("color"));
        assert!(!overridden.contains("radius"));
        assert_eq!(
            on_edit.props.iter().find(|p| p.name == "radius").map(|p| &p.value),
            Some(&ResolvedPropValue::Number { value: 12.0 })
        );
    }

    #[test]
    fn size_mode_recognizes_percent_and_switches_units() {
        let fixed = ResolvedPropValue::Number { value: 388.0 };
        let percent = ResolvedPropValue::Percent { value: 50.0 };
        let fill = ResolvedPropValue::Keyword {
            value: "fill".to_string(),
        };
        assert_eq!(size_mode_index(&percent, true), 2);
        assert_eq!(size_mode_index(&percent, false), 0);
        assert_eq!(size_mode_index(&fill, true), 1);
        assert!(size_unit_is_percent(&percent));
        assert!(!size_unit_is_percent(&fixed));

        let to_percent = size_unit_ops("card", "width", true, &fixed);
        assert_eq!(
            to_percent.as_slice(),
            [RewriteOp::SetNodePropLiteral {
                node_id: "card".to_string(),
                prop: "width".to_string(),
                value: LiteralValue::Percent(100.0),
            }]
        );
        let to_points = size_unit_ops("card", "width", false, &percent);
        assert_eq!(
            to_points.as_slice(),
            [RewriteOp::SetNodePropLiteral {
                node_id: "card".to_string(),
                prop: "width".to_string(),
                value: LiteralValue::Int(50),
            }]
        );
        assert!(size_unit_ops("card", "width", true, &percent).is_empty());
        assert!(size_unit_ops("card", "width", false, &fixed).is_empty());
        let fallback = size_unit_ops("card", "height", true, &fill);
        assert_eq!(
            fallback.as_slice(),
            [RewriteOp::SetNodePropLiteral {
                node_id: "card".to_string(),
                prop: "height".to_string(),
                value: LiteralValue::Percent(50.0),
            }]
        );
    }

    #[test]
    fn percent_width_produces_percent_input_spec_and_preview() {
        let src = r##"(app PercentInspector
  (screen Home
    (view
      (vstack :id "root"
        (box :id "half" :width 50% :height 25%)))))
"##;
        let runtime =
            refinel_core::Runtime::new(refinel_core::parse_app(src).expect("parse")).expect("rt");
        let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
        client.apply_server_message(refinel_server::ServerMessage::Snapshot {
            snapshot: runtime.snapshot(),
            source: src.to_string(),
            can_undo: false,
            can_redo: false,
        });
        client.selected_node_id = Some("half".to_string());
        let mut ui = InspectorUiState::default();
        ui.set_category(InspectorCategory::Layout);
        let specs = collect_inspector_input_specs(&client, &ui, true);
        let width = specs
            .iter()
            .find(|s| s.key == "num:half:width")
            .expect("percent width input spec");
        assert_eq!(width.initial_value, "50");
        let height = specs
            .iter()
            .find(|s| s.key == "num:half:height")
            .expect("percent height input spec");
        assert_eq!(height.initial_value, "25");
        let node = client.selected_node().expect("selected node");
        let width_prop = node
            .props
            .iter()
            .find(|p| p.name == "width")
            .expect("width prop");
        let effective = client.effective_value_for_node(node, width_prop);
        assert_eq!(effective, ResolvedPropValue::Percent { value: 50.0 });
    }

    #[test]
    fn state_tab_lists_only_overridden_or_armed_props_and_offers_remaining_in_add_menu() {
        let src = r##"(app StateOverrideListTest
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :primary :light "#2563EB" :dark "#3B82F6")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :on-accent :light "#FFFFFF" :dark "#FFFFFF"))
  (screen Home
    (state active :bool true)
    (view
      (vstack :id "root" :bg :color/bg
        (button :id "toggle_btn" :label "Off" :bg :color/surface :color :color/text :radius 12
          (when :selected active
            :label "On"
            :bg :color/primary
            :color :color/on-accent))))))
"##;
        let app = refinel_core::parse_app(src).expect("parse");
        let runtime = refinel_core::Runtime::new(app).expect("runtime");
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(refinel_server::ServerMessage::Snapshot {
            snapshot: runtime.snapshot(),
            source: src.to_string(),
            can_undo: false,
            can_redo: false,
        });
        client.selected_node_id = Some("toggle_btn".to_string());

        let node = client.selected_node().expect("toggle_btn").clone();
        let (base_node, _) = resolve_editing_node(&node, None);
        let (state_node, state_overridden) = resolve_editing_node(&node, Some("selected"));
        let overridden = state_overridden.expect("overridden props");
        let mut ui = InspectorUiState::default();
        ui.set_node_state("toggle_btn", Some("selected".to_string()));

        // Only overridden props (`color`, `bg`, `label`) appear on the state tab initially.
        let initial_slots = state_override_slots(
            &state_node,
            &overridden,
            &ui.armed_state_overrides,
            "toggle_btn",
            "selected",
            false,
        );
        let initial_names: Vec<&str> = initial_slots.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(initial_names, vec!["color", "bg", "label"]);

        // Remaining props (`radius`, etc.) are offered in `+ 項目を追加`, excluding already-active ones.
        let groups_before = available_state_override_groups(
            &base_node,
            &overridden,
            &ui.armed_state_overrides,
            "toggle_btn",
            "selected",
            false,
            false,
        );
        let all_addable_before: Vec<&str> = groups_before
            .iter()
            .flat_map(|(_, props)| props.iter().copied())
            .collect();
        assert!(all_addable_before.contains(&"radius"));
        assert!(!all_addable_before.contains(&"bg"));
        assert!(!all_addable_before.contains(&"color"));
        assert!(!all_addable_before.contains(&"label"));

        let specs_before = collect_inspector_input_specs(&client, &ui, false);
        assert!(specs_before
            .iter()
            .any(|s| s.key == "str:@state/toggle_btn/selected:label"));
        assert!(!specs_before.iter().any(|s| s.key.ends_with(":radius")));

        // Adding `radius` via `+ 項目を追加` exposes its card + state-targeted input spec.
        ui.armed_state_overrides.insert((
            "toggle_btn".to_string(),
            "selected".to_string(),
            "radius".to_string(),
        ));
        let slots_after = state_override_slots(
            &state_node,
            &overridden,
            &ui.armed_state_overrides,
            "toggle_btn",
            "selected",
            false,
        );
        let names_after: Vec<&str> = slots_after.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names_after, vec!["color", "bg", "radius", "label"]);

        let groups_after = available_state_override_groups(
            &base_node,
            &overridden,
            &ui.armed_state_overrides,
            "toggle_btn",
            "selected",
            false,
            false,
        );
        assert!(!groups_after
            .iter()
            .flat_map(|(_, props)| props.iter().copied())
            .any(|p| p == "radius"));

        let specs_after = collect_inspector_input_specs(&client, &ui, false);
        assert!(specs_after
            .iter()
            .any(|s| s.key == "num:@state/toggle_btn/selected:radius"));
    }
}
