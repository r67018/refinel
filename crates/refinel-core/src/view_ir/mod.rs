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

use crate::ast::{LiteralValue, PropEntry, PropValue, ViewKind, ViewNode, ViewStateOverride};
use std::borrow::Cow;

pub use specs::*;

/// A reference to a `:bind` property, which is forbidden inside `(when ...)` state overrides.
#[derive(Debug, Clone, Copy)]
pub struct BindProp<'a> {
    entry: Option<&'a PropEntry>,
}

impl<'a> BindProp<'a> {
    pub fn from_node(node: &'a ViewNode, name: &'static str) -> Self {
        Self {
            entry: node.prop(name),
        }
    }

    pub fn is_present(&self) -> bool {
        self.entry.is_some()
    }

    pub fn entry(&self) -> Option<&'a PropEntry> {
        self.entry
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
    /// Underlying AST node consumed by target-specific shared modifier pipeline helpers.
    #[doc(hidden)]
    pub raw_node: &'a ViewNode,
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
            raw_node: node,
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
}

impl<'a> NormalizedNode<'a> {
    /// Normalize a single AST [`ViewNode`] into its typed [`NormalizedNode`] representation.
    pub fn from_view_node(node: &'a ViewNode, is_root: bool) -> Self {
        let effective_kind = effective_view_kind(node);
        let (default_padding, default_radius_pt, always_clip) =
            canonical_surface_defaults(node, effective_kind, is_root);
        let style = CommonStyle::from_node(node, default_padding, default_radius_pt, always_clip);
        let kind = build_view_ir_kind(node, effective_kind);
        Self {
            id: node.id.as_deref().unwrap_or(""),
            is_root,
            raw_kind: node.kind,
            effective_kind,
            style,
            kind,
        }
    }
}
