//! Normalized, typed per-component intermediate representation (`view_ir`) for built-in
//! `ViewKind` nodes.
//!
//! User-defined `(component Name ...)` declarations live in [`crate::component`] and
//! [`crate::components`]. This module handles built-in rendering nodes after expansion:
//! - Separating [`CommonStyle`] (layout, padding, margin, surface, border, shadow, effects,
//!   accessibility, gestures, motion/transitions) from widget-specific `<Component>Ir` structs.
//! - Resolving canonical default values (such as `Button` padding, typography defaults,
//!   `AlignAnchor`, `ScrollAxis`, `TextWrap`, and `MainAxisJustify`) in one place.
//! - Ensuring every allowed schema property for every [`ViewKind`] is accounted for by
//!   `CommonStyle::HANDLED_PROPS` or the corresponding `<Component>Ir::HANDLED_PROPS`.

pub mod specs;

use crate::animation::AnimationSpec;
use crate::ast::{Expr, LiteralValue, PropEntry, PropValue, ViewKind, ViewNode, ViewStateOverride};
use std::borrow::Cow;

pub use specs::*;

/// Finite stack axis shared by placement and lazy-list metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackAxis {
    Vertical,
    Horizontal,
}

impl StackAxis {
    pub const fn keyword(self) -> &'static str {
        match self {
            StackAxis::Vertical => "vertical",
            StackAxis::Horizontal => "horizontal",
        }
    }
}

/// Finite, precomputed layout site of a normalized node within its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Root,
    StackItem {
        axis: StackAxis,
        parent_uses_flex: bool,
    },
    OverlayChild,
    GridCell,
    LazyListItem {
        axis: StackAxis,
    },
    InlineSpan,
}

/// Finite, precomputed scroll environment inherited from ancestors.
///
/// `lazy_axis` records the axis when this node itself is emitted as a lazy
/// list container (matching the legacy `lazy_kind` decision).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScrollEnv {
    pub ancestor_scroll_v: bool,
    pub ancestor_scroll_h: bool,
    pub lazy_axis: Option<StackAxis>,
}

/// A typed child item owned by its parent IR (option, tab, span, alert, sheet, dialog).
#[derive(Debug, Clone)]
pub struct ChildItemIr<'a, T> {
    pub id: &'a str,
    pub raw_kind: ViewKind,
    pub style: CommonStyle<'a>,
    pub placement: Placement,
    pub scroll_env: ScrollEnv,
    pub ir: T,
}

/// Screen-level normalized root and hoisted modal overlays.
#[derive(Debug, Clone)]
pub struct NormalizedScreen<'a> {
    pub root: NormalizedNode<'a>,
    pub sheets: Vec<ChildItemIr<'a, SheetIr<'a>>>,
    pub dialogs: Vec<ChildItemIr<'a, DialogIr<'a>>>,
}

/// A reference to a `:bind` property, which is forbidden inside `(when ...)` state overrides.
#[derive(Debug, Clone, Copy)]
pub struct BindProp<'a> {
    name: &'static str,
    entry: Option<&'a PropEntry>,
}

impl<'a> BindProp<'a> {
    pub fn from_node(node: &'a ViewNode, name: &'static str) -> Self {
        Self {
            name,
            entry: node.prop(name),
        }
    }

    pub fn is_present(&self) -> bool {
        self.entry.is_some()
    }

    pub fn entry(&self) -> Option<&'a PropEntry> {
        self.entry
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn state_name(&self) -> Option<&'a str> {
        match self.entry.map(|p| &p.value) {
            Some(PropValue::StateBind { name }) => Some(name.as_str()),
            _ => None,
        }
    }
}

/// A reference to a property plus the node's conditional `(when ...)` state overrides.
#[derive(Debug, Clone, Copy)]
pub struct StatefulProp<'a> {
    pub name: &'static str,
    base: Option<&'a PropEntry>,
    states: &'a [ViewStateOverride],
}

impl<'a> StatefulProp<'a> {
    pub fn from_node(node: &'a ViewNode, name: &'static str) -> Self {
        Self {
            name,
            base: node.prop(name),
            states: &node.states,
        }
    }

    pub const fn empty(name: &'static str) -> Self {
        Self {
            name,
            base: None,
            states: &[],
        }
    }

    pub fn is_present(&self) -> bool {
        self.base.is_some() || self.states.iter().any(|s| s.prop(self.name).is_some())
    }

    pub fn base_entry(&self) -> Option<&'a PropEntry> {
        self.base
    }

    pub fn base_value(&self) -> Option<&'a PropValue> {
        self.base.map(|p| &p.value)
    }

    pub(crate) fn set_base(&mut self, entry: &'a PropEntry) {
        self.base = Some(entry);
        self.states = &[];
    }

    pub fn has_state_override(&self) -> bool {
        self.states.iter().any(|s| s.prop(self.name).is_some())
    }

    /// Returns the base entry and all `(when ...)` state overrides for shared lowering helpers.
    ///
    /// Component modules must route reads through shared stateful helpers rather than calling this
    /// directly, preventing accidental drops of `(when ...)` overrides.
    #[doc(hidden)]
    pub fn raw_parts(&self) -> (Option<&'a PropEntry>, &'a [ViewStateOverride]) {
        (self.base, self.states)
    }

    /// Resolves a keyword override value if this property has no `(when ...)` state overrides.
    pub fn static_keyword(&self) -> Option<&'a str> {
        if self.has_state_override() {
            return None;
        }
        match self.base.map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
                Some(kw.trim().trim_start_matches(':'))
            }
            _ => None,
        }
    }

    /// Resolves a literal boolean value if this property has no `(when ...)` state overrides.
    pub fn static_bool(&self) -> Option<bool> {
        if self.has_state_override() {
            return None;
        }
        match self.base.map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Bool(b))) => Some(*b),
            _ => None,
        }
    }

    /// Resolves a literal string value if this property has no `(when ...)` state overrides.
    pub fn static_literal_str(&self) -> Option<&'a str> {
        if self.has_state_override() {
            return None;
        }
        match self.base.map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Resolves the static icon name if this property has no `(when ...)` state overrides.
    pub fn static_icon_name(&self) -> Option<&'a str> {
        if self.has_state_override() {
            return None;
        }
        match self.base.map(|p| &p.value) {
            Some(PropValue::IconRef { name, .. }) => Some(name.as_str()),
            Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
                Some(kw.trim().trim_start_matches(':'))
            }
            Some(PropValue::Literal(LiteralValue::Str(s))) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Collects `(override_condition, override_value)` pairs for every state that overrides this prop.
    pub fn state_overrides(&self) -> Vec<(&'a crate::ast::Expr, &'a PropValue)> {
        self.states
            .iter()
            .filter_map(|s| s.prop(self.name).map(|p| (&s.condition, &p.value)))
            .collect()
    }

    /// Resolves the static scroll axis from a `:scroll` property (ignoring `(when ...)` overrides).
    pub fn static_scroll_axis(&self) -> crate::ast::ScrollAxis {
        use crate::ast::ScrollAxis;
        if let Some(b) = self.static_bool() {
            return if b {
                ScrollAxis::Vertical
            } else {
                ScrollAxis::None
            };
        }
        match self.static_keyword() {
            Some("vertical" | "y") => ScrollAxis::Vertical,
            Some("horizontal" | "x") => ScrollAxis::Horizontal,
            Some("both") => ScrollAxis::Both,
            _ => ScrollAxis::None,
        }
    }

    /// Resolves the base scroll axis even when `(when ...)` overrides exist.
    pub fn base_scroll_axis(&self) -> crate::ast::ScrollAxis {
        use crate::ast::ScrollAxis;
        match self.base.map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Bool(true))) => ScrollAxis::Vertical,
            Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
                match kw.trim().trim_start_matches(':') {
                    "vertical" | "y" => ScrollAxis::Vertical,
                    "horizontal" | "x" => ScrollAxis::Horizontal,
                    "both" => ScrollAxis::Both,
                    _ => ScrollAxis::None,
                }
            }
            _ => ScrollAxis::None,
        }
    }

    /// Resolves the base keyword even when `(when ...)` overrides exist.
    pub fn base_or_none_keyword(&self) -> Option<&'a str> {
        match self.base.map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
                Some(kw.trim().trim_start_matches(':'))
            }
            _ => None,
        }
    }

    /// Resolves the base boolean literal even when `(when ...)` overrides exist.
    pub fn base_or_none_bool(&self) -> Option<bool> {
        match self.base.map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Bool(b))) => Some(*b),
            _ => None,
        }
    }
}

/// Canonical default padding resolved once per built-in component.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DefaultPadding {
    None,
    Zero,
    Uniform(f64),
    Symmetric { horizontal: f64, vertical: f64 },
}

impl DefaultPadding {
    pub fn to_swift_default(self) -> Option<Cow<'static, str>> {
        match self {
            Self::None => None,
            Self::Zero => Some(Cow::Borrowed("0")),
            Self::Uniform(v) if (v - 8.0).abs() < f64::EPSILON => Some(Cow::Borrowed("8")),
            Self::Uniform(v) if (v - 10.0).abs() < f64::EPSILON => Some(Cow::Borrowed("10")),
            Self::Uniform(v) if (v - 20.0).abs() < f64::EPSILON => Some(Cow::Borrowed("20")),
            Self::Uniform(v) => Some(Cow::Owned(crate::sexpr::format_number(v))),
            Self::Symmetric {
                horizontal,
                vertical,
            } if (horizontal - 16.0).abs() < f64::EPSILON
                && (vertical - 10.0).abs() < f64::EPSILON =>
            {
                Some(Cow::Borrowed(
                    "EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16)",
                ))
            }
            Self::Symmetric {
                horizontal,
                vertical,
            } if (horizontal - 12.0).abs() < f64::EPSILON
                && (vertical - 10.0).abs() < f64::EPSILON =>
            {
                Some(Cow::Borrowed(
                    "EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12)",
                ))
            }
            Self::Symmetric {
                horizontal,
                vertical,
            } if (horizontal - 12.0).abs() < f64::EPSILON
                && (vertical - 8.0).abs() < f64::EPSILON =>
            {
                Some(Cow::Borrowed(
                    "EdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12)",
                ))
            }
            Self::Symmetric {
                horizontal,
                vertical,
            } => {
                let h = crate::sexpr::format_number(horizontal);
                let v = crate::sexpr::format_number(vertical);
                Some(Cow::Owned(format!(
                    "EdgeInsets(top: {v}, leading: {h}, bottom: {v}, trailing: {h})"
                )))
            }
        }
    }

    pub fn to_compose_default(self) -> Option<Cow<'static, str>> {
        match self {
            Self::None => None,
            Self::Zero => Some(Cow::Borrowed("0.dp")),
            Self::Uniform(v) if (v - 8.0).abs() < f64::EPSILON => Some(Cow::Borrowed("8.dp")),
            Self::Uniform(v) if (v - 10.0).abs() < f64::EPSILON => Some(Cow::Borrowed("10.dp")),
            Self::Uniform(v) if (v - 20.0).abs() < f64::EPSILON => Some(Cow::Borrowed("20.dp")),
            Self::Uniform(v) => Some(Cow::Owned(format!("{}.dp", crate::sexpr::format_number(v)))),
            Self::Symmetric {
                horizontal,
                vertical,
            } if (horizontal - 16.0).abs() < f64::EPSILON
                && (vertical - 10.0).abs() < f64::EPSILON =>
            {
                Some(Cow::Borrowed("horizontal = 16.dp, vertical = 10.dp"))
            }
            Self::Symmetric {
                horizontal,
                vertical,
            } if (horizontal - 12.0).abs() < f64::EPSILON
                && (vertical - 10.0).abs() < f64::EPSILON =>
            {
                Some(Cow::Borrowed("horizontal = 12.dp, vertical = 10.dp"))
            }
            Self::Symmetric {
                horizontal,
                vertical,
            } if (horizontal - 12.0).abs() < f64::EPSILON
                && (vertical - 8.0).abs() < f64::EPSILON =>
            {
                Some(Cow::Borrowed("horizontal = 12.dp, vertical = 8.dp"))
            }
            Self::Symmetric {
                horizontal,
                vertical,
            } => {
                let h = crate::sexpr::format_number(horizontal);
                let v = crate::sexpr::format_number(vertical);
                Some(Cow::Owned(format!(
                    "horizontal = {h}.dp, vertical = {v}.dp"
                )))
            }
        }
    }
}

/// Shared typography specification for text-bearing widgets.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedTypographySpec<'a> {
    pub default_size_pt: f64,
    pub default_weight: &'static str,
    pub size: StatefulProp<'a>,
    pub weight: StatefulProp<'a>,
    pub font: StatefulProp<'a>,
    pub color: StatefulProp<'a>,
    pub italic: StatefulProp<'a>,
    pub tabular_nums: StatefulProp<'a>,
    pub line_height: StatefulProp<'a>,
    pub letter_spacing: StatefulProp<'a>,
    pub underline: StatefulProp<'a>,
    pub strikethrough: StatefulProp<'a>,
    pub text_transform: StatefulProp<'a>,
}

impl<'a> ResolvedTypographySpec<'a> {
    pub fn from_node(
        node: &'a ViewNode,
        default_size_pt: f64,
        default_weight: &'static str,
    ) -> Self {
        Self {
            default_size_pt,
            default_weight,
            size: StatefulProp::from_node(node, "size"),
            weight: StatefulProp::from_node(node, "weight"),
            font: StatefulProp::from_node(node, "font"),
            color: StatefulProp::from_node(node, "color"),
            italic: StatefulProp::from_node(node, "italic"),
            tabular_nums: StatefulProp::from_node(node, "tabular-nums"),
            line_height: StatefulProp::from_node(node, "line-height"),
            letter_spacing: StatefulProp::from_node(node, "letter-spacing"),
            underline: StatefulProp::from_node(node, "underline"),
            strikethrough: StatefulProp::from_node(node, "strikethrough"),
            text_transform: StatefulProp::from_node(node, "text-transform"),
        }
    }
}

/// Common styling, layout, surface, effects, gesture, accessibility, and motion properties
/// shared across built-in nodes and applied uniformly by each target's modifier pipeline.
#[derive(Debug, Clone, Copy)]
pub struct CommonStyle<'a> {
    pub default_padding: DefaultPadding,
    pub default_radius_pt: f64,
    pub always_clip: bool,
    pub id: &'a str,
    pub effective_kind: ViewKind,
    pub placement: Placement,
    pub scroll_env: ScrollEnv,
    pub states: &'a [ViewStateOverride],
    pub tracks_hover: bool,
    pub tracks_press: bool,
    pub tracks_focus: bool,
    pub has_percent_size: bool,
    pub children_need_parent_size: bool,
    pub has_flex_control_flow: bool,
    pub if_transition_spec: Option<(&'a str, f64)>,
    pub visible: StatefulProp<'a>,
    pub flex: StatefulProp<'a>,
    pub layout_direction: StatefulProp<'a>,
    pub padding: StatefulProp<'a>,
    pub padding_x: StatefulProp<'a>,
    pub padding_y: StatefulProp<'a>,
    pub padding_top: StatefulProp<'a>,
    pub padding_right: StatefulProp<'a>,
    pub padding_bottom: StatefulProp<'a>,
    pub padding_left: StatefulProp<'a>,
    pub margin: StatefulProp<'a>,
    pub margin_x: StatefulProp<'a>,
    pub margin_y: StatefulProp<'a>,
    pub margin_top: StatefulProp<'a>,
    pub margin_right: StatefulProp<'a>,
    pub margin_bottom: StatefulProp<'a>,
    pub margin_left: StatefulProp<'a>,
    pub width: StatefulProp<'a>,
    pub height: StatefulProp<'a>,
    pub min_width: StatefulProp<'a>,
    pub max_width: StatefulProp<'a>,
    pub min_height: StatefulProp<'a>,
    pub max_height: StatefulProp<'a>,
    pub aspect_ratio: StatefulProp<'a>,
    pub offset_x: StatefulProp<'a>,
    pub offset_y: StatefulProp<'a>,
    pub bg: StatefulProp<'a>,
    pub backdrop_blur: StatefulProp<'a>,
    pub blur: StatefulProp<'a>,
    pub border: StatefulProp<'a>,
    pub border_top: StatefulProp<'a>,
    pub border_right: StatefulProp<'a>,
    pub border_bottom: StatefulProp<'a>,
    pub border_left: StatefulProp<'a>,
    pub border_color: StatefulProp<'a>,
    pub border_style: StatefulProp<'a>,
    pub radius: StatefulProp<'a>,
    pub radius_top: StatefulProp<'a>,
    pub radius_bottom: StatefulProp<'a>,
    pub radius_top_left: StatefulProp<'a>,
    pub radius_top_right: StatefulProp<'a>,
    pub radius_bottom_right: StatefulProp<'a>,
    pub radius_bottom_left: StatefulProp<'a>,
    pub shadow: StatefulProp<'a>,
    pub shadow_color: StatefulProp<'a>,
    pub shadow_x: StatefulProp<'a>,
    pub shadow_y: StatefulProp<'a>,
    pub shadow_blur: StatefulProp<'a>,
    pub shadow_spread: StatefulProp<'a>,
    pub opacity: StatefulProp<'a>,
    pub scale: StatefulProp<'a>,
    pub rotate: StatefulProp<'a>,
    pub z_index: StatefulProp<'a>,
    pub clip: StatefulProp<'a>,
    pub ignores_safe_area: StatefulProp<'a>,
    pub on_tap: StatefulProp<'a>,
    pub on_long_press: StatefulProp<'a>,
    pub on_double_tap: StatefulProp<'a>,
    pub animate: StatefulProp<'a>,
    pub animate_on: StatefulProp<'a>,
    pub duration: StatefulProp<'a>,
    pub delay: StatefulProp<'a>,
    pub loop_mode: StatefulProp<'a>,
    pub easing: StatefulProp<'a>,
    pub keyframes: StatefulProp<'a>,
    pub transition_duration: StatefulProp<'a>,
    pub transition_easing: StatefulProp<'a>,
    pub style_ref: StatefulProp<'a>,
    pub a11y_label: StatefulProp<'a>,
    pub a11y_hidden: StatefulProp<'a>,
    pub a11y_role: StatefulProp<'a>,
    pub scroll: StatefulProp<'a>,
    pub wrap: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub transition: StatefulProp<'a>,
}

impl<'a> CommonStyle<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "visible",
        "flex",
        "layout-direction",
        "padding",
        "padding-x",
        "padding-y",
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
        "margin",
        "margin-x",
        "margin-y",
        "margin-top",
        "margin-right",
        "margin-bottom",
        "margin-left",
        "width",
        "height",
        "min-width",
        "max-width",
        "min-height",
        "max-height",
        "aspect-ratio",
        "offset-x",
        "offset-y",
        "bg",
        "backdrop-blur",
        "blur",
        "border",
        "border-top",
        "border-right",
        "border-bottom",
        "border-left",
        "border-color",
        "border-style",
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
        "opacity",
        "scale",
        "rotate",
        "z-index",
        "clip",
        "ignores-safe-area",
        "on-tap",
        "on-long-press",
        "on-double-tap",
        "animate",
        "animate-on",
        "duration",
        "delay",
        "loop",
        "easing",
        "keyframes",
        "transition-duration",
        "transition-easing",
        "style",
        "a11y-label",
        "a11y-hidden",
        "a11y-role",
    ];

    pub fn from_node(
        node: &'a ViewNode,
        default_padding: DefaultPadding,
        default_radius_pt: f64,
        always_clip: bool,
    ) -> Self {
        Self {
            default_padding,
            default_radius_pt,
            always_clip,
            visible: StatefulProp::from_node(node, "visible"),
            flex: StatefulProp::from_node(node, "flex"),
            layout_direction: StatefulProp::from_node(node, "layout-direction"),
            padding: StatefulProp::from_node(node, "padding"),
            padding_x: StatefulProp::from_node(node, "padding-x"),
            padding_y: StatefulProp::from_node(node, "padding-y"),
            padding_top: StatefulProp::from_node(node, "padding-top"),
            padding_right: StatefulProp::from_node(node, "padding-right"),
            padding_bottom: StatefulProp::from_node(node, "padding-bottom"),
            padding_left: StatefulProp::from_node(node, "padding-left"),
            margin: StatefulProp::from_node(node, "margin"),
            margin_x: StatefulProp::from_node(node, "margin-x"),
            margin_y: StatefulProp::from_node(node, "margin-y"),
            margin_top: StatefulProp::from_node(node, "margin-top"),
            margin_right: StatefulProp::from_node(node, "margin-right"),
            margin_bottom: StatefulProp::from_node(node, "margin-bottom"),
            margin_left: StatefulProp::from_node(node, "margin-left"),
            width: StatefulProp::from_node(node, "width"),
            height: StatefulProp::from_node(node, "height"),
            min_width: StatefulProp::from_node(node, "min-width"),
            max_width: StatefulProp::from_node(node, "max-width"),
            min_height: StatefulProp::from_node(node, "min-height"),
            max_height: StatefulProp::from_node(node, "max-height"),
            aspect_ratio: StatefulProp::from_node(node, "aspect-ratio"),
            offset_x: StatefulProp::from_node(node, "offset-x"),
            offset_y: StatefulProp::from_node(node, "offset-y"),
            bg: StatefulProp::from_node(node, "bg"),
            backdrop_blur: StatefulProp::from_node(node, "backdrop-blur"),
            blur: StatefulProp::from_node(node, "blur"),
            border: StatefulProp::from_node(node, "border"),
            border_top: StatefulProp::from_node(node, "border-top"),
            border_right: StatefulProp::from_node(node, "border-right"),
            border_bottom: StatefulProp::from_node(node, "border-bottom"),
            border_left: StatefulProp::from_node(node, "border-left"),
            border_color: StatefulProp::from_node(node, "border-color"),
            border_style: StatefulProp::from_node(node, "border-style"),
            radius: StatefulProp::from_node(node, "radius"),
            radius_top: StatefulProp::from_node(node, "radius-top"),
            radius_bottom: StatefulProp::from_node(node, "radius-bottom"),
            radius_top_left: StatefulProp::from_node(node, "radius-top-left"),
            radius_top_right: StatefulProp::from_node(node, "radius-top-right"),
            radius_bottom_right: StatefulProp::from_node(node, "radius-bottom-right"),
            radius_bottom_left: StatefulProp::from_node(node, "radius-bottom-left"),
            shadow: StatefulProp::from_node(node, "shadow"),
            shadow_color: StatefulProp::from_node(node, "shadow-color"),
            shadow_x: StatefulProp::from_node(node, "shadow-x"),
            shadow_y: StatefulProp::from_node(node, "shadow-y"),
            shadow_blur: StatefulProp::from_node(node, "shadow-blur"),
            shadow_spread: StatefulProp::from_node(node, "shadow-spread"),
            opacity: StatefulProp::from_node(node, "opacity"),
            scale: StatefulProp::from_node(node, "scale"),
            rotate: StatefulProp::from_node(node, "rotate"),
            z_index: StatefulProp::from_node(node, "z-index"),
            clip: StatefulProp::from_node(node, "clip"),
            ignores_safe_area: StatefulProp::from_node(node, "ignores-safe-area"),
            on_tap: StatefulProp::from_node(node, "on-tap"),
            on_long_press: StatefulProp::from_node(node, "on-long-press"),
            on_double_tap: StatefulProp::from_node(node, "on-double-tap"),
            animate: StatefulProp::from_node(node, "animate"),
            animate_on: StatefulProp::from_node(node, "animate-on"),
            duration: StatefulProp::from_node(node, "duration"),
            delay: StatefulProp::from_node(node, "delay"),
            loop_mode: StatefulProp::from_node(node, "loop"),
            easing: StatefulProp::from_node(node, "easing"),
            keyframes: StatefulProp::from_node(node, "keyframes"),
            transition_duration: StatefulProp::from_node(node, "transition-duration"),
            transition_easing: StatefulProp::from_node(node, "transition-easing"),
            style_ref: StatefulProp::from_node(node, "style"),
            a11y_label: StatefulProp::from_node(node, "a11y-label"),
            a11y_hidden: StatefulProp::from_node(node, "a11y-hidden"),
            a11y_role: StatefulProp::from_node(node, "a11y-role"),
            id: node.id.as_deref().unwrap_or(""),
            effective_kind: specs::effective_view_kind(node),
            placement: Placement::Root,
            scroll_env: ScrollEnv::default(),
            states: &node.states,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
            has_percent_size: false,
            children_need_parent_size: false,
            has_flex_control_flow: false,
            if_transition_spec: None,
            scroll: StatefulProp::from_node(node, "scroll"),
            wrap: StatefulProp::from_node(node, "wrap"),
            align: StatefulProp::from_node(node, "align"),
            transition: StatefulProp::from_node(node, "transition"),
        }
    }
}

impl<'a> CommonStyle<'a> {
    /// Returns the typed stateful property for a property name.
    pub fn stateful(&self, name: &str) -> Option<StatefulProp<'a>> {
        match name {
            "visible" => Some(self.visible),
            "flex" => Some(self.flex),
            "layout-direction" => Some(self.layout_direction),
            "padding" => Some(self.padding),
            "padding-x" => Some(self.padding_x),
            "padding-y" => Some(self.padding_y),
            "padding-top" => Some(self.padding_top),
            "padding-right" => Some(self.padding_right),
            "padding-bottom" => Some(self.padding_bottom),
            "padding-left" => Some(self.padding_left),
            "margin" => Some(self.margin),
            "margin-x" => Some(self.margin_x),
            "margin-y" => Some(self.margin_y),
            "margin-top" => Some(self.margin_top),
            "margin-right" => Some(self.margin_right),
            "margin-bottom" => Some(self.margin_bottom),
            "margin-left" => Some(self.margin_left),
            "width" => Some(self.width),
            "height" => Some(self.height),
            "min-width" => Some(self.min_width),
            "max-width" => Some(self.max_width),
            "min-height" => Some(self.min_height),
            "max-height" => Some(self.max_height),
            "aspect-ratio" => Some(self.aspect_ratio),
            "offset-x" => Some(self.offset_x),
            "offset-y" => Some(self.offset_y),
            "bg" => Some(self.bg),
            "backdrop-blur" => Some(self.backdrop_blur),
            "blur" => Some(self.blur),
            "border" => Some(self.border),
            "border-top" => Some(self.border_top),
            "border-right" => Some(self.border_right),
            "border-bottom" => Some(self.border_bottom),
            "border-left" => Some(self.border_left),
            "border-color" => Some(self.border_color),
            "border-style" => Some(self.border_style),
            "radius" => Some(self.radius),
            "radius-top" => Some(self.radius_top),
            "radius-bottom" => Some(self.radius_bottom),
            "radius-top-left" => Some(self.radius_top_left),
            "radius-top-right" => Some(self.radius_top_right),
            "radius-bottom-right" => Some(self.radius_bottom_right),
            "radius-bottom-left" => Some(self.radius_bottom_left),
            "shadow" => Some(self.shadow),
            "shadow-color" => Some(self.shadow_color),
            "shadow-x" => Some(self.shadow_x),
            "shadow-y" => Some(self.shadow_y),
            "shadow-blur" => Some(self.shadow_blur),
            "shadow-spread" => Some(self.shadow_spread),
            "opacity" => Some(self.opacity),
            "scale" => Some(self.scale),
            "rotate" => Some(self.rotate),
            "z-index" => Some(self.z_index),
            "clip" => Some(self.clip),
            "ignores-safe-area" => Some(self.ignores_safe_area),
            "on-tap" => Some(self.on_tap),
            "on-long-press" => Some(self.on_long_press),
            "on-double-tap" => Some(self.on_double_tap),
            "animate" => Some(self.animate),
            "animate-on" => Some(self.animate_on),
            "duration" => Some(self.duration),
            "delay" => Some(self.delay),
            "loop" => Some(self.loop_mode),
            "easing" => Some(self.easing),
            "keyframes" => Some(self.keyframes),
            "transition-duration" => Some(self.transition_duration),
            "transition-easing" => Some(self.transition_easing),
            "style" => Some(self.style_ref),
            "a11y-label" => Some(self.a11y_label),
            "a11y-hidden" => Some(self.a11y_hidden),
            "a11y-role" => Some(self.a11y_role),
            "scroll" => Some(self.scroll),
            "wrap" => Some(self.wrap),
            "align" => Some(self.align),
            "transition" => Some(self.transition),
            _ => None,
        }
    }

    /// Returns the base property entry for a property name, if present.
    pub fn prop(&self, name: &str) -> Option<&'a PropEntry> {
        self.stateful(name).and_then(|p| p.base_entry())
    }

    /// Returns the stateful property for a property name, falling back to an empty prop.
    pub fn stateful_or_empty(&self, name: &'static str) -> StatefulProp<'a> {
        self.stateful(name)
            .unwrap_or_else(|| StatefulProp::empty(name))
    }

    fn set_prop_base(&mut self, name: &str, entry: &'a PropEntry) -> bool {
        match name {
            "visible" => {
                self.visible.set_base(entry);
                true
            }
            "flex" => {
                self.flex.set_base(entry);
                true
            }
            "layout-direction" => {
                self.layout_direction.set_base(entry);
                true
            }
            "padding" => {
                self.padding.set_base(entry);
                true
            }
            "padding-x" => {
                self.padding_x.set_base(entry);
                true
            }
            "padding-y" => {
                self.padding_y.set_base(entry);
                true
            }
            "padding-top" => {
                self.padding_top.set_base(entry);
                true
            }
            "padding-right" => {
                self.padding_right.set_base(entry);
                true
            }
            "padding-bottom" => {
                self.padding_bottom.set_base(entry);
                true
            }
            "padding-left" => {
                self.padding_left.set_base(entry);
                true
            }
            "margin" => {
                self.margin.set_base(entry);
                true
            }
            "margin-x" => {
                self.margin_x.set_base(entry);
                true
            }
            "margin-y" => {
                self.margin_y.set_base(entry);
                true
            }
            "margin-top" => {
                self.margin_top.set_base(entry);
                true
            }
            "margin-right" => {
                self.margin_right.set_base(entry);
                true
            }
            "margin-bottom" => {
                self.margin_bottom.set_base(entry);
                true
            }
            "margin-left" => {
                self.margin_left.set_base(entry);
                true
            }
            "width" => {
                self.width.set_base(entry);
                true
            }
            "height" => {
                self.height.set_base(entry);
                true
            }
            "min-width" => {
                self.min_width.set_base(entry);
                true
            }
            "max-width" => {
                self.max_width.set_base(entry);
                true
            }
            "min-height" => {
                self.min_height.set_base(entry);
                true
            }
            "max-height" => {
                self.max_height.set_base(entry);
                true
            }
            "aspect-ratio" => {
                self.aspect_ratio.set_base(entry);
                true
            }
            "offset-x" => {
                self.offset_x.set_base(entry);
                true
            }
            "offset-y" => {
                self.offset_y.set_base(entry);
                true
            }
            "bg" => {
                self.bg.set_base(entry);
                true
            }
            "backdrop-blur" => {
                self.backdrop_blur.set_base(entry);
                true
            }
            "blur" => {
                self.blur.set_base(entry);
                true
            }
            "border" => {
                self.border.set_base(entry);
                true
            }
            "border-top" => {
                self.border_top.set_base(entry);
                true
            }
            "border-right" => {
                self.border_right.set_base(entry);
                true
            }
            "border-bottom" => {
                self.border_bottom.set_base(entry);
                true
            }
            "border-left" => {
                self.border_left.set_base(entry);
                true
            }
            "border-color" => {
                self.border_color.set_base(entry);
                true
            }
            "border-style" => {
                self.border_style.set_base(entry);
                true
            }
            "radius" => {
                self.radius.set_base(entry);
                true
            }
            "radius-top" => {
                self.radius_top.set_base(entry);
                true
            }
            "radius-bottom" => {
                self.radius_bottom.set_base(entry);
                true
            }
            "radius-top-left" => {
                self.radius_top_left.set_base(entry);
                true
            }
            "radius-top-right" => {
                self.radius_top_right.set_base(entry);
                true
            }
            "radius-bottom-right" => {
                self.radius_bottom_right.set_base(entry);
                true
            }
            "radius-bottom-left" => {
                self.radius_bottom_left.set_base(entry);
                true
            }
            "shadow" => {
                self.shadow.set_base(entry);
                true
            }
            "shadow-color" => {
                self.shadow_color.set_base(entry);
                true
            }
            "shadow-x" => {
                self.shadow_x.set_base(entry);
                true
            }
            "shadow-y" => {
                self.shadow_y.set_base(entry);
                true
            }
            "shadow-blur" => {
                self.shadow_blur.set_base(entry);
                true
            }
            "shadow-spread" => {
                self.shadow_spread.set_base(entry);
                true
            }
            "opacity" => {
                self.opacity.set_base(entry);
                true
            }
            "scale" => {
                self.scale.set_base(entry);
                true
            }
            "rotate" => {
                self.rotate.set_base(entry);
                true
            }
            "z-index" => {
                self.z_index.set_base(entry);
                true
            }
            "clip" => {
                self.clip.set_base(entry);
                true
            }
            "ignores-safe-area" => {
                self.ignores_safe_area.set_base(entry);
                true
            }
            "on-tap" => {
                self.on_tap.set_base(entry);
                true
            }
            "on-long-press" => {
                self.on_long_press.set_base(entry);
                true
            }
            "on-double-tap" => {
                self.on_double_tap.set_base(entry);
                true
            }
            "animate" => {
                self.animate.set_base(entry);
                true
            }
            "animate-on" => {
                self.animate_on.set_base(entry);
                true
            }
            "duration" => {
                self.duration.set_base(entry);
                true
            }
            "delay" => {
                self.delay.set_base(entry);
                true
            }
            "loop" => {
                self.loop_mode.set_base(entry);
                true
            }
            "easing" => {
                self.easing.set_base(entry);
                true
            }
            "keyframes" => {
                self.keyframes.set_base(entry);
                true
            }
            "transition-duration" => {
                self.transition_duration.set_base(entry);
                true
            }
            "transition-easing" => {
                self.transition_easing.set_base(entry);
                true
            }
            "style" => {
                self.style_ref.set_base(entry);
                true
            }
            "a11y-label" => {
                self.a11y_label.set_base(entry);
                true
            }
            "a11y-hidden" => {
                self.a11y_hidden.set_base(entry);
                true
            }
            "a11y-role" => {
                self.a11y_role.set_base(entry);
                true
            }
            "scroll" => {
                self.scroll.set_base(entry);
                true
            }
            "wrap" => {
                self.wrap.set_base(entry);
                true
            }
            "align" => {
                self.align.set_base(entry);
                true
            }
            "transition" => {
                self.transition.set_base(entry);
                true
            }
            _ => false,
        }
    }

    pub fn stateful_prop(&self, name: &'static str) -> StatefulProp<'a> {
        self.stateful(name)
            .unwrap_or_else(|| StatefulProp::empty(name))
    }

    pub fn animate_on(&self) -> Option<(&'a str, &'a str)> {
        self.animate_on_event()
    }

    /// Creates a merged style with state props applied as base entries and no state overrides.
    pub fn with_state_props(&self, props: &'a [PropEntry]) -> Self {
        let mut out = *self;
        out.states = &[];
        for entry in props {
            out.set_prop_base(entry.name.as_str(), entry);
        }
        out
    }

    /// Resolves the animation spec from the base animation props on this style.
    pub fn animation_spec(&self) -> Option<AnimationSpec> {
        let kw = |name: &str| -> Option<String> {
            self.prop(name).and_then(|p| match &p.value {
                PropValue::Literal(LiteralValue::Keyword(k)) => Some(k.clone()),
                _ => None,
            })
        };
        let text = |name: &str| -> Option<String> {
            self.prop(name).and_then(|p| match &p.value {
                PropValue::Literal(LiteralValue::Str(s)) => Some(s.clone()),
                _ => None,
            })
        };
        let easing_raw = self.prop("easing").and_then(|p| match &p.value {
            PropValue::Literal(LiteralValue::Keyword(k)) => Some(k.clone()),
            PropValue::Literal(LiteralValue::Str(s)) => Some(s.clone()),
            _ => None,
        });
        let num = |name: &str| -> Option<f64> {
            self.prop(name).and_then(|p| match &p.value {
                PropValue::Literal(LiteralValue::Int(i)) => Some(*i as f64),
                PropValue::Literal(LiteralValue::Float(f)) => Some(*f),
                _ => None,
            })
        };
        AnimationSpec::from_raw(
            kw("animate").as_deref(),
            text("keyframes").as_deref(),
            num("duration"),
            num("delay"),
            kw("loop").as_deref(),
            easing_raw.as_deref(),
        )
    }

    /// Resolves the `:animate-on` trigger keyword, if present.
    pub fn animate_on_event(&self) -> Option<(&'a str, &'a str)> {
        let prop = self.prop("animate-on")?;
        match &prop.value {
            PropValue::Literal(LiteralValue::Keyword(raw)) => {
                crate::ast::parse_animation_trigger_keyword(raw)
            }
            _ => None,
        }
    }

    /// Creates an empty common style for implicit container roots.
    pub fn empty(
        default_padding: DefaultPadding,
        default_radius_pt: f64,
        always_clip: bool,
    ) -> Self {
        Self {
            default_padding,
            default_radius_pt,
            always_clip,
            visible: StatefulProp::empty("visible"),
            flex: StatefulProp::empty("flex"),
            layout_direction: StatefulProp::empty("layout-direction"),
            padding: StatefulProp::empty("padding"),
            padding_x: StatefulProp::empty("padding-x"),
            padding_y: StatefulProp::empty("padding-y"),
            padding_top: StatefulProp::empty("padding-top"),
            padding_right: StatefulProp::empty("padding-right"),
            padding_bottom: StatefulProp::empty("padding-bottom"),
            padding_left: StatefulProp::empty("padding-left"),
            margin: StatefulProp::empty("margin"),
            margin_x: StatefulProp::empty("margin-x"),
            margin_y: StatefulProp::empty("margin-y"),
            margin_top: StatefulProp::empty("margin-top"),
            margin_right: StatefulProp::empty("margin-right"),
            margin_bottom: StatefulProp::empty("margin-bottom"),
            margin_left: StatefulProp::empty("margin-left"),
            width: StatefulProp::empty("width"),
            height: StatefulProp::empty("height"),
            min_width: StatefulProp::empty("min-width"),
            max_width: StatefulProp::empty("max-width"),
            min_height: StatefulProp::empty("min-height"),
            max_height: StatefulProp::empty("max-height"),
            aspect_ratio: StatefulProp::empty("aspect-ratio"),
            offset_x: StatefulProp::empty("offset-x"),
            offset_y: StatefulProp::empty("offset-y"),
            bg: StatefulProp::empty("bg"),
            backdrop_blur: StatefulProp::empty("backdrop-blur"),
            blur: StatefulProp::empty("blur"),
            border: StatefulProp::empty("border"),
            border_top: StatefulProp::empty("border-top"),
            border_right: StatefulProp::empty("border-right"),
            border_bottom: StatefulProp::empty("border-bottom"),
            border_left: StatefulProp::empty("border-left"),
            border_color: StatefulProp::empty("border-color"),
            border_style: StatefulProp::empty("border-style"),
            radius: StatefulProp::empty("radius"),
            radius_top: StatefulProp::empty("radius-top"),
            radius_bottom: StatefulProp::empty("radius-bottom"),
            radius_top_left: StatefulProp::empty("radius-top-left"),
            radius_top_right: StatefulProp::empty("radius-top-right"),
            radius_bottom_right: StatefulProp::empty("radius-bottom-right"),
            radius_bottom_left: StatefulProp::empty("radius-bottom-left"),
            shadow: StatefulProp::empty("shadow"),
            shadow_color: StatefulProp::empty("shadow-color"),
            shadow_x: StatefulProp::empty("shadow-x"),
            shadow_y: StatefulProp::empty("shadow-y"),
            shadow_blur: StatefulProp::empty("shadow-blur"),
            shadow_spread: StatefulProp::empty("shadow-spread"),
            opacity: StatefulProp::empty("opacity"),
            scale: StatefulProp::empty("scale"),
            rotate: StatefulProp::empty("rotate"),
            z_index: StatefulProp::empty("z-index"),
            clip: StatefulProp::empty("clip"),
            ignores_safe_area: StatefulProp::empty("ignores-safe-area"),
            on_tap: StatefulProp::empty("on-tap"),
            on_long_press: StatefulProp::empty("on-long-press"),
            on_double_tap: StatefulProp::empty("on-double-tap"),
            animate: StatefulProp::empty("animate"),
            animate_on: StatefulProp::empty("animate-on"),
            duration: StatefulProp::empty("duration"),
            delay: StatefulProp::empty("delay"),
            loop_mode: StatefulProp::empty("loop"),
            easing: StatefulProp::empty("easing"),
            keyframes: StatefulProp::empty("keyframes"),
            transition_duration: StatefulProp::empty("transition-duration"),
            transition_easing: StatefulProp::empty("transition-easing"),
            style_ref: StatefulProp::empty("style"),
            a11y_label: StatefulProp::empty("a11y-label"),
            a11y_hidden: StatefulProp::empty("a11y-hidden"),
            a11y_role: StatefulProp::empty("a11y-role"),
            id: "",
            effective_kind: ViewKind::VStack,
            placement: Placement::Root,
            scroll_env: ScrollEnv::default(),
            states: &[],
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
            has_percent_size: false,
            children_need_parent_size: false,
            has_flex_control_flow: false,
            if_transition_spec: None,
            scroll: StatefulProp::empty("scroll"),
            wrap: StatefulProp::empty("wrap"),
            align: StatefulProp::empty("align"),
            transition: StatefulProp::empty("transition"),
        }
    }
}

/// Normalized view node passed to code generators and contract checks.
#[derive(Debug, Clone)]
pub struct NormalizedNode<'a> {
    pub id: &'a str,
    pub is_root: bool,
    pub raw_kind: ViewKind,
    pub effective_kind: ViewKind,
    pub style: CommonStyle<'a>,
    pub kind: ViewIrKind<'a>,
    pub placement: Placement,
    pub scroll_env: ScrollEnv,
    pub hoisted_alerts: Vec<ChildItemIr<'a, AlertIr<'a>>>,
    pub states: &'a [ViewStateOverride],
    pub tracks_hover: bool,
    pub tracks_press: bool,
    pub tracks_focus: bool,
}

impl<'a> NormalizedNode<'a> {
    /// Normalize a single AST [`ViewNode`] into its typed [`NormalizedNode`] representation.
    pub fn from_view_node(node: &'a ViewNode, is_root: bool) -> Self {
        specs::normalize_standalone_node(node, is_root)
    }

    pub fn prop(&self, name: &str) -> Option<&'a PropEntry> {
        self.style.prop(name)
    }

    pub fn stateful_prop(&self, name: &'static str) -> StatefulProp<'a> {
        self.style
            .stateful(name)
            .unwrap_or_else(|| StatefulProp::empty(name))
    }

    pub fn animate_on(&self) -> Option<(&'a str, &'a str)> {
        self.style.animate_on_event()
    }

    pub fn condition(&self) -> Option<&'a Expr> {
        match &self.kind {
            ViewIrKind::If(ir) => ir.condition,
            _ => None,
        }
    }

    /// Returns direct child normalized nodes in document order.
    pub fn children(&self) -> Vec<&NormalizedNode<'a>> {
        let mut out = Vec::new();
        match &self.kind {
            ViewIrKind::VStack(ir) | ViewIrKind::HStack(ir) => out.extend(ir.children.iter()),
            ViewIrKind::Box(ir) | ViewIrKind::ZStack(ir) => out.extend(ir.children.iter()),
            ViewIrKind::Grid(ir) => out.extend(ir.children.iter()),
            ViewIrKind::Toggle(ir) => out.extend(ir.children.iter()),
            ViewIrKind::Checkbox(ir) => out.extend(ir.children.iter()),
            ViewIrKind::Stepper(ir) => out.extend(ir.children.iter()),
            ViewIrKind::Link(ir) => out.extend(ir.children.iter()),
            ViewIrKind::Button(ir) => {
                if let ButtonContentIr::Children(children) = &ir.content {
                    out.extend(children.iter());
                }
            }
            ViewIrKind::Select(ir) => {
                for item in &ir.option_items {
                    out.extend(item.ir.children.iter());
                }
            }
            ViewIrKind::Segmented(ir) => {
                for item in &ir.option_items {
                    out.extend(item.ir.children.iter());
                }
            }
            ViewIrKind::RadioGroup(ir) => {
                for item in &ir.option_items {
                    out.extend(item.ir.children.iter());
                }
            }
            ViewIrKind::Tabs(ir) => {
                for item in &ir.tab_items {
                    out.extend(item.ir.children.iter());
                }
            }
            ViewIrKind::Disclosure(ir) => {
                if let Some(header) = &ir.header {
                    out.extend(header.ir.children.iter());
                }
                out.extend(ir.body_children.iter());
            }
            ViewIrKind::If(ir) => {
                if let Some(branch) = ir.then_branch.as_deref() {
                    out.push(branch);
                }
                if let Some(branch) = ir.else_branch.as_deref() {
                    out.push(branch);
                }
            }
            ViewIrKind::For(ir) => {
                if let Some(body) = ir.body.as_deref() {
                    out.push(body);
                }
            }
            _ => {}
        }
        out
    }

    pub fn has_flex_with_control_flow(&self) -> bool {
        if self.style.flex.is_present() {
            return true;
        }
        if matches!(self.effective_kind, ViewKind::If | ViewKind::For) {
            return self
                .children()
                .into_iter()
                .any(NormalizedNode::has_flex_with_control_flow);
        }
        false
    }

    pub fn has_percent_size(&self) -> bool {
        let percent = |name: &str| self.prop(name).and_then(|p| p.percent()).is_some();
        percent("width")
            || percent("height")
            || percent("min-width")
            || percent("max-width")
            || percent("min-height")
            || percent("max-height")
            || self
                .children()
                .into_iter()
                .any(NormalizedNode::has_percent_size)
    }

    pub fn children_need_parent_size(&self) -> bool {
        self.children()
            .into_iter()
            .any(NormalizedNode::has_percent_size)
    }

    pub fn with_state_props(&self, props: &'a [PropEntry]) -> Self {
        let mut out = self.clone();
        out.style = self.style.with_state_props(props);
        out.states = &[];
        out
    }
}

impl<'a> NormalizedScreen<'a> {
    pub fn from_screen(screen: &'a crate::ast::Screen) -> Self {
        specs::normalize_screen_view(&screen.view)
    }

    pub fn from_view_node(node: &'a ViewNode, is_root: bool) -> Self {
        let mut screen = specs::normalize_screen_view(node);
        if !is_root {
            screen.root.is_root = false;
        }
        screen
    }
}
