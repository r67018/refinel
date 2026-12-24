//! Single source of truth for Refinel language metadata.
//!
//! Both the verifier (`verify.rs`) and AI tooling (`mcp.rs`, `ai_providers.rs`)
//! derive allowed view kinds, properties, animation keywords, and structured
//! document schemas from this module so newly added language features never
//! drift out of sync with what the AI can discover and edit.

use crate::animation::{
    AnimationEasing, AnimationLoop, AnimationPreset, CUSTOM_ANIMATE_KEYWORD, DEFAULT_DURATION_MS,
    MAX_KEYFRAMES, MAX_OFFSET_PX, MIN_KEYFRAMES,
};
use crate::ast::{BUILTIN_PURE_FUNCTIONS, ViewKind};
use crate::verify::{known_capabilities, lookup_capability};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLocale {
    Ja,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StandardNodeStateSpec {
    pub id: &'static str,
    pub aliases: &'static [&'static str],
    pub label_ja: &'static str,
    pub label_en: &'static str,
}

/// Canonical language-neutral component state IDs shared between the DSL, AI tooling,
/// and Studio UI localization. Custom ASCII identifiers are still allowed; using these
/// canonical IDs guarantees automatic localization across Studio display languages.
pub const STANDARD_NODE_STATES: &[StandardNodeStateSpec] = &[
    StandardNodeStateSpec { id: "selected", aliases: &["active", "current"], label_ja: "選択中", label_en: "Selected" },
    StandardNodeStateSpec { id: "unselected", aliases: &["inactive"], label_ja: "未選択", label_en: "Unselected" },
    StandardNodeStateSpec { id: "on", aliases: &[], label_ja: "オン", label_en: "On" },
    StandardNodeStateSpec { id: "off", aliases: &[], label_ja: "オフ", label_en: "Off" },
    StandardNodeStateSpec { id: "checked", aliases: &[], label_ja: "チェック済", label_en: "Checked" },
    StandardNodeStateSpec { id: "unchecked", aliases: &[], label_ja: "未チェック", label_en: "Unchecked" },
    StandardNodeStateSpec { id: "disabled", aliases: &[], label_ja: "無効", label_en: "Disabled" },
    StandardNodeStateSpec { id: "enabled", aliases: &[], label_ja: "有効", label_en: "Enabled" },
    StandardNodeStateSpec { id: "hover", aliases: &["hovered"], label_ja: "ホバー", label_en: "Hover" },
    StandardNodeStateSpec { id: "pressed", aliases: &[], label_ja: "押下中", label_en: "Pressed" },
    StandardNodeStateSpec { id: "focused", aliases: &["focus"], label_ja: "フォーカス", label_en: "Focused" },
    StandardNodeStateSpec { id: "highlighted", aliases: &["lit"], label_ja: "強調", label_en: "Highlighted" },
    StandardNodeStateSpec { id: "loading", aliases: &["busy", "pending"], label_ja: "読込中", label_en: "Loading" },
    StandardNodeStateSpec { id: "completed", aliases: &["done"], label_ja: "完了", label_en: "Completed" },
    StandardNodeStateSpec { id: "error", aliases: &["invalid", "failed"], label_ja: "エラー", label_en: "Error" },
    StandardNodeStateSpec { id: "success", aliases: &["valid"], label_ja: "成功", label_en: "Success" },
    StandardNodeStateSpec { id: "warning", aliases: &[], label_ja: "警告", label_en: "Warning" },
    StandardNodeStateSpec { id: "empty", aliases: &[], label_ja: "空", label_en: "Empty" },
    StandardNodeStateSpec { id: "expanded", aliases: &["open"], label_ja: "展開中", label_en: "Expanded" },
    StandardNodeStateSpec { id: "collapsed", aliases: &["closed"], label_ja: "折りたたみ", label_en: "Collapsed" },
    StandardNodeStateSpec { id: "editing", aliases: &[], label_ja: "編集中", label_en: "Editing" },
    StandardNodeStateSpec { id: "readonly", aliases: &["read-only"], label_ja: "読み取り専用", label_en: "Read-only" },
    StandardNodeStateSpec { id: "playing", aliases: &["running"], label_ja: "再生中", label_en: "Playing" },
    StandardNodeStateSpec { id: "paused", aliases: &[], label_ja: "一時停止", label_en: "Paused" },
    StandardNodeStateSpec { id: "muted", aliases: &[], label_ja: "ミュート", label_en: "Muted" },
    StandardNodeStateSpec { id: "recording", aliases: &[], label_ja: "録音中", label_en: "Recording" },
    StandardNodeStateSpec { id: "liked", aliases: &[], label_ja: "いいね済", label_en: "Liked" },
    StandardNodeStateSpec { id: "favorited", aliases: &["starred"], label_ja: "お気に入り", label_en: "Favorited" },
    StandardNodeStateSpec { id: "bookmarked", aliases: &["saved"], label_ja: "保存済", label_en: "Bookmarked" },
    StandardNodeStateSpec { id: "subscribed", aliases: &["following"], label_ja: "登録済", label_en: "Subscribed" },
    StandardNodeStateSpec { id: "pinned", aliases: &[], label_ja: "ピン留め", label_en: "Pinned" },
    StandardNodeStateSpec { id: "unread", aliases: &[], label_ja: "未読", label_en: "Unread" },
    StandardNodeStateSpec { id: "read", aliases: &[], label_ja: "既読", label_en: "Read" },
    StandardNodeStateSpec { id: "archived", aliases: &[], label_ja: "アーカイブ", label_en: "Archived" },
    StandardNodeStateSpec { id: "locked", aliases: &[], label_ja: "ロック中", label_en: "Locked" },
    StandardNodeStateSpec { id: "online", aliases: &["connected"], label_ja: "オンライン", label_en: "Online" },
    StandardNodeStateSpec { id: "offline", aliases: &["disconnected"], label_ja: "オフライン", label_en: "Offline" },
    StandardNodeStateSpec { id: "compact", aliases: &["mobile", "narrow"], label_ja: "狭い画面", label_en: "Compact" },
    StandardNodeStateSpec { id: "medium", aliases: &["tablet"], label_ja: "中画面", label_en: "Medium" },
    StandardNodeStateSpec { id: "wide", aliases: &["desktop", "large"], label_ja: "広い画面", label_en: "Wide" },
];

pub fn standard_node_state_ids() -> Vec<&'static str> {
    STANDARD_NODE_STATES.iter().map(|s| s.id).collect()
}

pub fn base_node_state_label(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::Ja => "通常",
        UiLocale::En => "Default",
    }
}

pub fn localize_node_state_label(name: &str, locale: UiLocale) -> String {
    let clean = name
        .trim()
        .trim_start_matches(':')
        .trim_start_matches("state/");
    let lower = clean.to_ascii_lowercase();
    if let Some(spec) = STANDARD_NODE_STATES
        .iter()
        .find(|s| s.id == lower || s.aliases.iter().any(|&alias| alias == lower))
    {
        return match locale {
            UiLocale::Ja => spec.label_ja.to_string(),
            UiLocale::En => spec.label_en.to_string(),
        };
    }
    match locale {
        UiLocale::En if clean.is_ascii() && !clean.is_empty() => {
            let spaced = clean.replace(['-', '_'], " ");
            let mut chars = spaced.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
        _ => clean.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewKindSpec {
    pub kind: ViewKind,
    pub tag: &'static str,
    pub description: &'static str,
    pub is_container: bool,
    pub allowed_props: &'static [&'static str],
}

pub const STACK_PROPS: &[&str] = &[
    "direction",
    "visible",
    "gap",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "align",
    "justify",
    "wrap",
    "scroll",
    "on-tap",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "clip",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const BOX_OR_ZSTACK_PROPS: &[&str] = &[
    "visible",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "align",
    "scroll",
    "on-tap",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "clip",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const GRID_PROPS: &[&str] = &[
    "visible",
    "columns",
    "gap",
    "column-gap",
    "row-gap",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "bg",
    "border",
    "border-color",
    "radius",
    "shadow",
    "align",
    "scroll",
    "on-tap",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "clip",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const TEXT_PROPS: &[&str] = &[
    "visible",
    "value",
    "icon",
    "size",
    "weight",
    "font",
    "line-height",
    "letter-spacing",
    "max-lines",
    "underline",
    "strikethrough",
    "color",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "align",
    "wrap",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const SPAN_PROPS: &[&str] = &[
    "value",
    "color",
    "bg",
    "size",
    "weight",
    "font",
    "letter-spacing",
    "underline",
    "strikethrough",
    "opacity",
    "style",
];

pub const BUTTON_PROPS: &[&str] = &[
    "visible",
    "label",
    "icon",
    "on-tap",
    "size",
    "weight",
    "font",
    "line-height",
    "letter-spacing",
    "underline",
    "strikethrough",
    "color",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const TEXT_FIELD_PROPS: &[&str] = &[
    "visible",
    "placeholder",
    "bind",
    "on-submit",
    "on-change",
    "disabled",
    "font",
    "weight",
    "size",
    "line-height",
    "letter-spacing",
    "color",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "align",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const TEXT_AREA_PROPS: &[&str] = &[
    "visible",
    "placeholder",
    "bind",
    "rows",
    "on-change",
    "disabled",
    "font",
    "weight",
    "size",
    "line-height",
    "letter-spacing",
    "color",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "align",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const PASSWORD_FIELD_PROPS: &[&str] = &[
    "visible",
    "placeholder",
    "bind",
    "on-submit",
    "on-change",
    "disabled",
    "font",
    "weight",
    "size",
    "line-height",
    "letter-spacing",
    "color",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "align",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const IMAGE_PROPS: &[&str] = &[
    "visible",
    "src",
    "alt",
    "fit",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "clip",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const TOGGLE_PROPS: &[&str] = &[
    "visible",
    "label",
    "bind",
    "on-change",
    "disabled",
    "font",
    "weight",
    "size",
    "color",
    "accent",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const CHECKBOX_PROPS: &[&str] = &[
    "visible",
    "label",
    "bind",
    "on-change",
    "disabled",
    "font",
    "weight",
    "size",
    "color",
    "accent",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const SLIDER_PROPS: &[&str] = &[
    "visible",
    "bind",
    "min",
    "max",
    "step",
    "on-change",
    "disabled",
    "color",
    "accent",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const SELECT_PROPS: &[&str] = &[
    "visible",
    "bind",
    "options",
    "placeholder",
    "on-change",
    "disabled",
    "font",
    "weight",
    "size",
    "color",
    "accent",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "align",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const DATE_PICKER_PROPS: &[&str] = &[
    "visible",
    "bind",
    "min",
    "max",
    "placeholder",
    "on-change",
    "disabled",
    "font",
    "weight",
    "size",
    "color",
    "accent",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const SPINNER_PROPS: &[&str] = &[
    "visible",
    "size",
    "color",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const DIVIDER_PROPS: &[&str] = &[
    "visible",
    "orientation",
    "thickness",
    "color",
    "opacity",
    "scale",
    "rotate",
    "margin",
    "margin-x",
    "margin-y",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "animate",
    "animate-on",
    "duration",
    "delay",
    "loop",
    "easing",
    "keyframes",
    "style",
];

pub const SPACER_PROPS: &[&str] = &[
    "visible",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "style",
];

pub const STYLEABLE_PROPS: &[&str] = &[
    "direction",
    "visible",
    "columns",
    "gap",
    "column-gap",
    "row-gap",
    "padding",
    "padding-x",
    "padding-y",
    "margin",
    "margin-x",
    "margin-y",
    "bg",
    "backdrop-blur",
    "blur",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "shadow",
    "opacity",
    "scale",
    "rotate",
    "align",
    "justify",
    "wrap",
    "scroll",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "color",
    "accent",
    "icon",
    "size",
    "weight",
    "font",
    "line-height",
    "letter-spacing",
    "max-lines",
    "underline",
    "strikethrough",
    "fit",
    "orientation",
    "thickness",
];

pub const FONT_WEIGHT_KEYWORDS: &[&str] = &[
    "ultra-light",
    "thin",
    "light",
    "regular",
    "medium",
    "semibold",
    "bold",
    "heavy",
    "black",
];

pub const FONT_PRESET_KEYWORDS: &[&str] = &[
    "system",
    "default",
    "rounded",
    "serif",
    "mono",
    "monospaced",
];

pub const CONTAINER_ALIGN_KEYWORDS: &[&str] = &[
    "leading",
    "left",
    "center",
    "trailing",
    "right",
    "top",
    "bottom",
    "top-leading",
    "left-top",
    "top-trailing",
    "right-top",
    "bottom-leading",
    "left-bottom",
    "bottom-trailing",
    "right-bottom",
];

pub const TEXT_ALIGN_KEYWORDS: &[&str] = &["leading", "left", "center", "trailing", "right"];

pub const TEXT_WRAP_KEYWORDS: &[&str] = &["wrap", "nowrap", "ellipsis"];

pub const JUSTIFY_KEYWORDS: &[&str] = &[
    "start",
    "center",
    "end",
    "space-between",
    "space-around",
    "space-evenly",
];

pub const SCROLL_KEYWORDS: &[&str] = &["none", "vertical", "horizontal", "both"];

pub const IMAGE_FIT_KEYWORDS: &[&str] = &["cover", "contain", "fill"];

pub const ORIENTATION_KEYWORDS: &[&str] = &["horizontal", "vertical"];

pub const LANGUAGE_REFERENCE_TOPICS: &[&str] = &[
    "all",
    "views",
    "props",
    "components",
    "assets",
    "animation",
    "ticks",
    "lifecycle",
    "screen",
    "expressions",
    "statements",
    "types",
    "functions",
    "capabilities",
];

/// Returns canonical metadata for a view kind.
///
/// Exhaustive match guarantees adding a new `ViewKind` variant forces updating
/// the schema metadata exported to both the verifier and AI tools.
pub const fn view_kind_spec(kind: ViewKind) -> ViewKindSpec {
    match kind {
        ViewKind::VStack => ViewKindSpec {
            kind,
            tag: "vstack",
            description: "Vertical stack container arranging children top-to-bottom.",
            is_container: true,
            allowed_props: STACK_PROPS,
        },
        ViewKind::HStack => ViewKindSpec {
            kind,
            tag: "hstack",
            description: "Horizontal stack container arranging children left-to-right.",
            is_container: true,
            allowed_props: STACK_PROPS,
        },
        ViewKind::ZStack => ViewKindSpec {
            kind,
            tag: "zstack",
            description: "Overlay/layered container stacking children on top of each other; sizes to the first child when width/height are omitted, or use explicit size with align, clip, and offset-x/offset-y for stages and games.",
            is_container: true,
            allowed_props: BOX_OR_ZSTACK_PROPS,
        },
        ViewKind::Box => ViewKindSpec {
            kind,
            tag: "box",
            description: "Single-surface container or rectangular visual shape (supports bg, radius, width, height, on-tap, scroll, offset-x/offset-y, clip).",
            is_container: true,
            allowed_props: BOX_OR_ZSTACK_PROPS,
        },
        ViewKind::Grid => ViewKindSpec {
            kind,
            tag: "grid",
            description: "Equal-width multi-column grid container (CSS Grid / LazyVGrid) arranging children into fixed columns with optional dynamic :columns, :gap, :column-gap, and :row-gap.",
            is_container: true,
            allowed_props: GRID_PROPS,
        },
        ViewKind::Text => ViewKindSpec {
            kind,
            tag: "text",
            description: "Text label with optional icon, dynamic string expression in 'value', or inline rich-text (span ...) children.",
            is_container: true,
            allowed_props: TEXT_PROPS,
        },
        ViewKind::Span => ViewKindSpec {
            kind,
            tag: "span",
            description: "Inline rich-text segment inside a 'text' node that overrides color, weight, size, font, bg, letter-spacing, underline, strikethrough, or opacity.",
            is_container: false,
            allowed_props: SPAN_PROPS,
        },
        ViewKind::Button => ViewKindSpec {
            kind,
            tag: "button",
            description: "Interactive button triggering an action via 'on-tap'; renders 'label'/'icon' or optional custom child views.",
            is_container: true,
            allowed_props: BUTTON_PROPS,
        },
        ViewKind::TextField => ViewKindSpec {
            kind,
            tag: "text-field",
            description: "Single-line text input bound to a string state via 'bind' with optional 'on-change' and 'on-submit' actions.",
            is_container: false,
            allowed_props: TEXT_FIELD_PROPS,
        },
        ViewKind::TextArea => ViewKindSpec {
            kind,
            tag: "text-area",
            description: "Multi-line text input bound to a string state via 'bind' with optional 'rows' height hint and 'on-change' action.",
            is_container: false,
            allowed_props: TEXT_AREA_PROPS,
        },
        ViewKind::PasswordField => ViewKindSpec {
            kind,
            tag: "password-field",
            description: "Masked password input bound to a string state via 'bind' with optional 'on-change' and 'on-submit' actions.",
            is_container: false,
            allowed_props: PASSWORD_FIELD_PROPS,
        },
        ViewKind::Image => ViewKindSpec {
            kind,
            tag: "image",
            description: "Image display referencing a project asset (':asset/<name>'), local relative path, or URL via 'src'.",
            is_container: false,
            allowed_props: IMAGE_PROPS,
        },
        ViewKind::Toggle => ViewKindSpec {
            kind,
            tag: "toggle",
            description: "On/off switch control bound to a bool state via 'bind' with optional 'label' and 'on-change'.",
            is_container: false,
            allowed_props: TOGGLE_PROPS,
        },
        ViewKind::Checkbox => ViewKindSpec {
            kind,
            tag: "checkbox",
            description: "Checkbox control bound to a bool state via 'bind' with optional 'label' and 'on-change'.",
            is_container: false,
            allowed_props: CHECKBOX_PROPS,
        },
        ViewKind::Slider => ViewKindSpec {
            kind,
            tag: "slider",
            description: "Range slider bound to an int or float state via 'bind' with 'min', 'max', 'step', and optional 'on-change'.",
            is_container: false,
            allowed_props: SLIDER_PROPS,
        },
        ViewKind::Select => ViewKindSpec {
            kind,
            tag: "select",
            description: "Dropdown selector bound to a string state via 'bind' with a (list :string) in 'options' and optional 'on-change'.",
            is_container: false,
            allowed_props: SELECT_PROPS,
        },
        ViewKind::DatePicker => ViewKindSpec {
            kind,
            tag: "date-picker",
            description: "Calendar date picker bound to an ISO YYYY-MM-DD string state via 'bind' with optional 'min', 'max', and 'on-change'.",
            is_container: false,
            allowed_props: DATE_PICKER_PROPS,
        },
        ViewKind::Spinner => ViewKindSpec {
            kind,
            tag: "spinner",
            description: "Animated loading indicator with configurable 'size' and 'color'.",
            is_container: false,
            allowed_props: SPINNER_PROPS,
        },
        ViewKind::Divider => ViewKindSpec {
            kind,
            tag: "divider",
            description: "Visual separator line with configurable 'orientation' (:horizontal or :vertical), 'thickness', and 'color'.",
            is_container: false,
            allowed_props: DIVIDER_PROPS,
        },
        ViewKind::Spacer => ViewKindSpec {
            kind,
            tag: "spacer",
            description: "Flexible empty space expanding along the parent stack's main axis (or fixed width/height when specified).",
            is_container: false,
            allowed_props: SPACER_PROPS,
        },
        ViewKind::If => ViewKindSpec {
            kind,
            tag: "if",
            description: "Conditional view node requiring 'condition' (bool expr) and 1 or 2 children: [then_node] or [then_node, else_node]. Takes no props.",
            is_container: true,
            allowed_props: &[],
        },
        ViewKind::For => ViewKindSpec {
            kind,
            tag: "for",
            description: "Loop view node requiring 'for': {item, items, key?} and exactly 1 child template. Takes no props.",
            is_container: true,
            allowed_props: &[],
        },
    }
}

pub fn allowed_props_for_view(kind: ViewKind) -> &'static [&'static str] {
    view_kind_spec(kind).allowed_props
}

pub fn all_view_kind_tags() -> Vec<&'static str> {
    ViewKind::ALL.iter().map(ViewKind::as_str).collect()
}

pub fn valid_align_keywords(kind: ViewKind) -> &'static [&'static str] {
    match kind {
        ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Box | ViewKind::Grid => {
            CONTAINER_ALIGN_KEYWORDS
        }
        ViewKind::Text
        | ViewKind::TextField
        | ViewKind::TextArea
        | ViewKind::PasswordField
        | ViewKind::Select => TEXT_ALIGN_KEYWORDS,
        ViewKind::Span
        | ViewKind::Button
        | ViewKind::Image
        | ViewKind::Toggle
        | ViewKind::Checkbox
        | ViewKind::Slider
        | ViewKind::DatePicker
        | ViewKind::Spinner
        | ViewKind::Divider
        | ViewKind::Spacer
        | ViewKind::If
        | ViewKind::For => &[],
    }
}

pub fn animation_preset_keywords() -> Vec<String> {
    let mut values: Vec<String> = AnimationPreset::ALL
        .iter()
        .map(|preset| format!(":{}", preset.keyword()))
        .collect();
    values.push(format!(":{CUSTOM_ANIMATE_KEYWORD}"));
    values
}

pub fn animation_loop_keywords() -> Vec<String> {
    AnimationLoop::ALL
        .iter()
        .map(|lp| format!(":{}", lp.keyword()))
        .collect()
}

pub fn animation_easing_keywords() -> Vec<String> {
    AnimationEasing::ALL
        .iter()
        .map(|easing| format!(":{}", easing.keyword()))
        .collect()
}

pub fn prop_description(prop: &str) -> &'static str {
    match prop {
        "columns" => "Number of equal-width columns for grid: positive integer (>= 1) or int expression (e.g. responsive on viewport-width). Defaults to 2.",
        "gap" => "Spacing between stack or grid children: non-negative number or ':space/<name>'.",
        "column-gap" => "Horizontal spacing between grid columns (overrides gap): non-negative number or ':space/<name>'.",
        "row-gap" => "Vertical spacing between grid rows (overrides gap): non-negative number or ':space/<name>'.",
        "padding" => "Inner padding on all sides: non-negative number or ':space/<name>'.",
        "padding-x" => "Horizontal inner padding (overrides padding on left/right): non-negative number or ':space/<name>'.",
        "padding-y" => "Vertical inner padding (overrides padding on top/bottom): non-negative number or ':space/<name>'.",
        "margin" => "Outer margin on all sides: non-negative number or ':space/<name>'.",
        "margin-x" => "Horizontal outer margin (overrides margin on left/right): non-negative number or ':space/<name>'.",
        "margin-y" => "Vertical outer margin (overrides margin on top/bottom): non-negative number or ':space/<name>'.",
        "bg" => "Background fill: '#RRGGBB'/'#RRGGBBAA' string, ':color/<name>', or (linear-gradient [angle] <color1> <color2> ...).",
        "backdrop-blur" => "Frosted glass background blur radius in logical pixels: non-negative number, ':space/<name>', or numeric expression.",
        "blur" => "Foreground element blur radius in logical pixels: non-negative number, ':space/<name>', or numeric expression.",
        "color" => "Foreground/text color: '#RRGGBB'/'#RRGGBBAA' string, ':color/<name>', or string expression.",
        "border" => "Border width on all sides: non-negative number or ':space/<name>'.",
        "border-top" => "Top border width (overrides border on top): non-negative number or ':space/<name>'.",
        "border-right" => "Right border width (overrides border on right): non-negative number or ':space/<name>'.",
        "border-bottom" => "Bottom border width (overrides border on bottom): non-negative number or ':space/<name>'.",
        "border-left" => "Left border width (overrides border on left): non-negative number or ':space/<name>'.",
        "border-color" => "Border color: '#RRGGBB'/'#RRGGBBAA' string, ':color/<name>', or string expression.",
        "radius" => "Corner radius on all corners: non-negative number or ':radius/<name>'.",
        "radius-top" => "Top-left and top-right corner radius: non-negative number or ':radius/<name>'.",
        "radius-bottom" => "Bottom-left and bottom-right corner radius: non-negative number or ':radius/<name>'.",
        "radius-top-left" => "Top-left corner radius: non-negative number or ':radius/<name>'.",
        "radius-top-right" => "Top-right corner radius: non-negative number or ':radius/<name>'.",
        "radius-bottom-right" => "Bottom-right corner radius: non-negative number or ':radius/<name>'.",
        "radius-bottom-left" => "Bottom-left corner radius: non-negative number or ':radius/<name>'.",
        "shadow" => "Drop shadow elevation strength: number between 0 and 100.",
        "opacity" => "Static element opacity: number between 0 and 1, percentage 0%..100%, or numeric expression.",
        "scale" => "Static element uniform scale factor: non-negative number (1 = normal), percentage (e.g. 120%), or numeric expression.",
        "rotate" => "Static clockwise rotation in degrees: finite number or numeric expression.",
        "line-height" => "Text line height: positive number in points, ':space/<name>', percentage relative to font size (e.g. 150%), or numeric expression.",
        "letter-spacing" => "Text character tracking/spacing in points: finite number (positive or negative) or numeric expression.",
        "max-lines" => "Maximum number of displayed text lines with tail ellipsis truncation: positive integer or int expression.",
        "underline" => "Draws an underline beneath text when true: bool literal or bool expression.",
        "strikethrough" => "Draws a strikethrough line across text when true: bool literal or bool expression.",
        "align" => "Alignment keyword (defaults to :top-leading for vstack/box/zstack, :leading for hstack/text/text-field). Containers: :top-leading (:left-top), :leading (:left), :center, :trailing (:right), :top, :bottom, :top-trailing (:right-top), :bottom-leading (:left-bottom), :bottom-trailing (:right-bottom). Text/TextField: :leading (:left), :center, :trailing (:right).",
        "justify" => "Main-axis distribution for vstack/hstack: :start, :center, :end, :space-between, :space-around, or :space-evenly.",
        "scroll" => "Container scrolling mode for vstack/hstack/box: :none (false), :vertical (true), :horizontal, or :both.",
        "width" => "Explicit width (omitted hugs content except the root, which fills viewport width; use ':fill' on headers, cards, rows, and inputs that should span parent width): non-negative number, percentage string from '0%' to '100%' relative to parent, ':fill', or int/float expression.",
        "height" => "Explicit height (omitted hugs content except the root, which fills viewport height; use ':fill' to expand to parent height): non-negative number, percentage string from '0%' to '100%' relative to parent, ':fill', or int/float expression.",
        "min-width" => "Minimum width constraint: non-negative number, percentage string ('0%' to '100%'), ':space/<name>', or int/float expression.",
        "max-width" => "Maximum width constraint (e.g. 720 for readable prose width with :width :fill): non-negative number, percentage string ('0%' to '100%'), ':space/<name>', or int/float expression.",
        "min-height" => "Minimum height constraint: non-negative number, percentage string ('0%' to '100%'), ':space/<name>', or int/float expression.",
        "max-height" => "Maximum height constraint: non-negative number, percentage string ('0%' to '100%'), ':space/<name>', or int/float expression.",
        "aspect-ratio" => "Width-to-height aspect ratio (e.g. \"16:9\", \"4:3\", \"1:1\", 1.5, or positive numeric expression).",
        "offset-x" => "Horizontal position offset in pixels: finite number or dynamic int/float expression (ideal for game sprites and animated elements inside zstack).",
        "offset-y" => "Vertical position offset in pixels: finite number or dynamic int/float expression (negative moves up from bottom-leading).",
        "clip" => "Clip children to container bounds: bool literal or bool expression.",
        "visible" => "Whether the view is shown in layout (defaults to true): bool literal or bool expression. Ideal inside responsive (when ...) states to hide sidebars or panels on narrow screens.",
        "direction" => "Stack layout axis override for vstack/hstack: ':vertical' or ':horizontal'. Useful inside responsive (when ...) states to switch horizontal rows to vertical stacks on narrow screens.",
        "value" => "Text content: string literal or string expression.",
        "label" => "Button label: string literal or string expression.",
        "placeholder" => "TextField placeholder: string literal or string expression.",
        "icon" => "Icon token ref like ':icon/play' or string expression.",
        "size" => "Font size: positive number.",
        "weight" => "Font weight keyword: :ultra-light, :thin, :light, :regular, :medium, :semibold, :bold, :heavy, :black.",
        "font" => "Font family preset keyword (:system, :default, :rounded, :serif, :mono, :monospaced) or font family string.",
        "wrap" => "For text: :wrap, :nowrap, :ellipsis, or bool. For hstack/vstack: true/:wrap wraps overflowing children onto new lines.",
        "on-tap" => "Tap handler on button or container (vstack/hstack/zstack/box): {\"action\": \"<name>\", \"args\": [...]}.",
        "bind" => "Two-way state binding: {\"bind\": \"<state_name>\"}. String state for text-field/text-area/password-field/select/date-picker (ISO YYYY-MM-DD), bool state for toggle/checkbox, int/float state for slider.",
        "on-submit" => "Submit handler for text-field and password-field: {\"action\": \"<name>\", \"args\": [...]}.",
        "on-change" => "Value change handler for text-field, text-area, password-field, toggle, checkbox, slider, select, and date-picker: {\"action\": \"<name>\", \"args\": [...]}.",
        "disabled" => "Disables user interaction when true: bool literal or bool expression.",
        "accent" => "Control accent/active color: '#RRGGBB'/'#RRGGBBAA' string or ':color/<name>'.",
        "src" => "Image source: registered asset ref ':asset/<name>', relative path string, URL, or string expression.",
        "alt" => "Accessible alternative text for image nodes: string literal or string expression.",
        "fit" => "Image scaling mode keyword: ':cover' (default), ':contain', or ':fill'.",
        "min" => "Minimum value: number/numeric expression on slider, or 'YYYY-MM-DD' string on date-picker.",
        "max" => "Maximum value: number/numeric expression on slider, or 'YYYY-MM-DD' string on date-picker.",
        "step" => "Step increment for slider: positive number or numeric expression.",
        "options" => "Selectable choices for select: (list :string) expression, e.g. [\"Small\" \"Medium\" \"Large\"].",
        "rows" => "Visible line count hint for text-area: positive integer or int expression (defaults to 4).",
        "orientation" => "Divider orientation keyword: ':horizontal' (default) or ':vertical'.",
        "thickness" => "Divider line thickness in pixels: positive number or ':space/<name>' (defaults to 1).",
        "animate" => "Static animation preset keyword (:fade-in, :slide-up, :slide-down, :slide-left, :slide-right, :pulse, :float, :bounce, :shake, or :custom). Expressions are not allowed here.",
        "animate-on" => "Trigger keyword for an animated node (requires 'animate' on the same node): ':tap/<button-id>' or ':submit/<text-field-id>'.",
        "duration" => "Animation duration in milliseconds: positive number or numeric expression.",
        "delay" => "Animation start delay in milliseconds: non-negative number or numeric expression.",
        "loop" => "Animation repeat mode keyword: ':once', ':infinite', or ':alternate'.",
        "easing" => "Animation easing keyword (:ease-out, :ease-in, :ease-in-out, :linear, :spring) or custom cubic-bezier string like \"0.33 1 0.68 1\".",
        "keyframes" => "Timeline string required when 'animate' is ':custom' (2..=8 stops with percentage and transforms/opacity).",
        "style" => "Named style reference string like ':style/card'.",
        _ => "Node property.",
    }
}

/// Compact, always up-to-date capability summary injected into the AI system prompt.
pub fn prompt_language_summary() -> String {
    let view_kinds = all_view_kind_tags().join(",");
    format!(
        "要素:{view_kinds}。既定:左上・中身サイズ、親幅 width :fill、幅分岐 viewport-width。共有:states/actions/components。画面:states/functions/actions/ticks/on_appear/on_disappear/on_change/view。動き:ticks+offset、遷移:animate。詳細:get_language_reference。"
    )
}

/// Returns the structured language reference JSON for the requested topic.
pub fn language_reference_json(topic: Option<&str>) -> Result<Value, String> {
    let normalized = topic.unwrap_or("all").trim().to_ascii_lowercase();
    let topic = if normalized.is_empty() {
        "all"
    } else {
        normalized.as_str()
    };

    match topic {
        "all" => Ok(json!({
            "topic": "all",
            "available_topics": LANGUAGE_REFERENCE_TOPICS,
            "views": views_reference(),
            "components": components_reference(),
            "assets": assets_reference(),
            "screen": screen_reference(),
            "ticks": ticks_reference(),
            "lifecycle": lifecycle_reference(),
            "animation": animation_reference(),
            "props": props_reference(),
            "expressions": expressions_reference(),
            "statements": statements_reference(),
            "types": types_reference(),
            "functions": functions_reference(),
            "capabilities": capabilities_reference(),
        })),
        "views" => Ok(json!({ "topic": "views", "views": views_reference() })),
        "props" => Ok(json!({ "topic": "props", "props": props_reference() })),
        "components" => Ok(json!({ "topic": "components", "components": components_reference() })),
        "assets" => Ok(json!({ "topic": "assets", "assets": assets_reference() })),
        "animation" => Ok(json!({ "topic": "animation", "animation": animation_reference() })),
        "ticks" => Ok(json!({ "topic": "ticks", "ticks": ticks_reference() })),
        "lifecycle" => Ok(json!({ "topic": "lifecycle", "lifecycle": lifecycle_reference() })),
        "screen" => Ok(json!({ "topic": "screen", "screen": screen_reference() })),
        "expressions" => Ok(json!({ "topic": "expressions", "expressions": expressions_reference() })),
        "statements" => Ok(json!({ "topic": "statements", "statements": statements_reference() })),
        "types" => Ok(json!({ "topic": "types", "types": types_reference() })),
        "functions" => Ok(json!({ "topic": "functions", "functions": functions_reference() })),
        "capabilities" => Ok(json!({ "topic": "capabilities", "capabilities": capabilities_reference() })),
        other => Err(format!(
            "unknown topic '{other}' (allowed: {})",
            LANGUAGE_REFERENCE_TOPICS.join(", ")
        )),
    }
}

fn components_reference() -> Value {
    json!({
        "purpose": "Define reusable UI components (navigation bars, tab bars, sidebars, headers, cards, list items, stat tiles) once via upsert_component and instantiate them on screens by setting node 'kind' to the PascalCase component name.",
        "separation_guideline": "Proactively extract repeated or reusable UI units (shared chrome, cards, list rows, KPI/stat blocks, badges, form rows) into components via upsert_component, batched with screen edits in apply_edits. Keep separation moderate: avoid over-fragmenting trivial one-off text, button, or wrapper nodes.",
        "shared_chrome_rule": "Never duplicate navigation bars, tab bars, sidebars, or shared headers per screen. Define shared navigation actions at app level (upsert_action with shared:true) and call them directly from a single shared component reused across all screens.",
        "capabilities": [
            "Components can directly read app-level shared states (upsert_state with shared:true) and call app-level shared actions (upsert_action with shared:true).",
            "upsert_component can be called directly or batched inside apply_edits alongside upsert_action (shared:true), upsert_state (shared:true), and replace_screen in one atomic commit.",
            "Use node states (when) inside the component to highlight the active tab or screen (e.g. comparing an 'active' :string param)."
        ],
        "tools": ["list_components", "get_component", "upsert_component", "remove_component", "apply_edits"],
        "example_shared_navbar": {
            "shared_actions": [
                { "op": "upsert_action", "shared": true, "name": "go-home", "body": { "kind": "replace", "screen": "Home" } },
                { "op": "upsert_action", "shared": true, "name": "go-settings", "body": { "kind": "replace", "screen": "Settings" } }
            ],
            "component": {
                "op": "upsert_component",
                "name": "AppNavBar",
                "params": [{ "name": "active", "type": "string" }],
                "view": {
                    "id": "root",
                    "kind": "hstack",
                    "props": { "gap": ":space/compact", "padding": ":space/compact", "bg": ":color/surface", "radius": ":radius/medium", "width": ":fill", "align": ":center" },
                    "children": [
                        {
                            "id": "home_tab",
                            "kind": "button",
                            "props": { "label": "Home", "bg": ":color/surface", "color": ":color/text", "radius": ":radius/medium", "on-tap": { "action": "go-home", "args": [] } },
                            "states": [{ "name": "active", "when": { "kind": "binary", "op": "=", "left": { "kind": "var", "name": "active" }, "right": "Home" }, "props": { "bg": ":color/primary", "color": ":color/background" } }]
                        },
                        {
                            "id": "settings_tab",
                            "kind": "button",
                            "props": { "label": "Settings", "bg": ":color/surface", "color": ":color/text", "radius": ":radius/medium", "on-tap": { "action": "go-settings", "args": [] } },
                            "states": [{ "name": "active", "when": { "kind": "binary", "op": "=", "left": { "kind": "var", "name": "active" }, "right": "Settings" }, "props": { "bg": ":color/primary", "color": ":color/background" } }]
                        }
                    ]
                }
            },
            "screen_usage": { "id": "nav", "kind": "AppNavBar", "props": { "active": "Home" } }
        }
    })
}

fn assets_reference() -> Value {
    json!({
        "declaration": "Declare named image assets at app level under (assets (image :<name> \"<relative-path>\") ...).",
        "usage": "Reference declared assets in image nodes with :src :asset/<name>, or pass a relative path / URL string directly.",
        "tools": ["list_assets", "upsert_asset", "remove_asset"],
        "supported_extensions": ["png", "jpg", "jpeg", "webp", "gif", "svg", "bmp", "ico", "avif"],
        "fit_keywords": IMAGE_FIT_KEYWORDS
    })
}

fn views_reference() -> Value {
    let items: Vec<Value> = ViewKind::ALL
        .iter()
        .map(|&kind| {
            let spec = view_kind_spec(kind);
            json!({
                "kind": spec.tag,
                "description": spec.description,
                "is_container": spec.is_container,
                "allowed_props": spec.allowed_props,
                "align_keywords": valid_align_keywords(kind),
            })
        })
        .collect();
    Value::Array(items)
}

fn screen_reference() -> Value {
    json!({
        "shape": {
            "name": "string (screen identifier)",
            "params": "optional [{name, type}] typed read-only screen parameters (entry screen must not declare params)",
            "states": "[{name, type, initial}] (screen-local states; app-level shared states live on document.states)",
            "functions": "[{name, params: [{name, type}], return_type, body}]",
            "actions": "[{name, params?: [{name, type?}], body}]",
            "ticks": "[{every_ms?: number (>0), once_ms?: number (>0), when?: bool_expr, key?: expr, action: string, args?: [expr]}]",
            "on_appear": "[{action: string, args?: [expr]}] (runs when the screen opens or becomes active again)",
            "on_disappear": "[{action: string, args?: [expr]}] (runs when navigating away from or leaving the screen)",
            "on_change": "[{watch: expr, action: string, args?: [expr]}] (runs whenever 'watch' evaluates to a different value)",
            "view": "{id?, kind, props?, states?, condition?, for?, children?}"
        },
        "component_states": {
            "shape": "[{name: string, when: bool_expr, props?: object}]",
            "naming": "Use lowercase English kebab-case IDs (prefer standard IDs so Studio localizes them automatically).",
            "standard_ids": standard_node_state_ids()
        },
        "navigation": {
            "navigate": { "kind": "navigate", "screen": "TargetScreen", "args": ["optional_arg_expr"] },
            "replace": { "kind": "replace", "screen": "TargetScreen", "args": ["optional_arg_expr"] },
            "back": { "kind": "back" }
        },
        "separation_guideline": "When building an app with distinct user flows (such as list/home, detail, search, profile, or settings), proactively split into a moderate number of screens (typically 2-4) connected from the active screen via navigate/replace/back and shared actions. Keep simple single-purpose screens (counters, timers, calculators) and minor edits on a single screen.",
        "notes": [
            "App-level shared states can be declared with upsert_state (shared: true) and are readable/writable from every screen and shared component.",
            "App-level shared actions can be declared with upsert_action (shared: true) and called from every screen and shared component (ideal for shared navigation bars and tab bars).",
            "Reusable app chrome (navigation bars, tab bars, sidebars, headers) must be defined once via upsert_component and reused across screens rather than duplicated per screen.",
            "Node IDs are unique per screen; pass screen or 'ScreenName::node_id' when editing nodes across multiple screens.",
            "Screens can declare time-based loops in 'ticks' (on-tick) without needing any capability.",
            "Screens can declare lifecycle hooks in 'on_appear' (on-appear), 'on_disappear' (on-disappear), and 'on_change' (on-change) for initial data fetching, reacting to state changes, and cleanup.",
            "Use upsert_tick / remove_tick for incremental timer edits, upsert/remove with target 'on_appear', 'on_disappear', or 'on_change' for lifecycle hooks, or pass them inside replace_screen.",
            "Prefer zstack with align ':bottom-leading' (or ':top-leading'), clip: true, and dynamic offset-x / offset-y for 2D stages, scrolling scenes, and games.",
            "Built-in read-only float variables 'viewport-width' and 'viewport-height' are available in screen views, components, actions, and ticks for responsive branching (e.g. switching 1-column vs 2-column grid or showing a sidebar when viewport-width >= 768)."
        ]
    })
}

fn lifecycle_reference() -> Value {
    json!({
        "purpose": "Screen lifecycle hooks that run actions when a screen becomes visible ('on_appear' / on-appear), stops being visible ('on_disappear' / on-disappear), or when a watched expression changes ('on_change' / on-change). Ideal for initial data fetching, search/filter reactivity, auth redirects, and cleanup.",
        "schema": {
            "on_appear": "[{action: string, args?: [expr]}] (also accepts a single {action, args?} object or action name string)",
            "on_disappear": "[{action: string, args?: [expr]}] (also accepts a single {action, args?} object or action name string)",
            "on_change": "[{watch: expr, action: string, args?: [expr]}] (also accepts a single {watch, action, args?} object)"
        },
        "semantics": [
            "on_appear runs when the initial screen opens, when navigating to or replacing with the screen, and when returning to the screen via 'back'.",
            "on_disappear runs when navigating away via 'navigate', 'replace', or 'back', or when the screen unmounts.",
            "on_change watches any non-unit expression and runs the action whenever its evaluated value changes (does not fire on initial screen mount).",
            "Hooks can call either screen-local actions or app-level shared actions, including async actions using capabilities such as 'http/get'.",
            "Arguments can reference screen parameters, screen states, app shared states, and pure functions."
        ],
        "tools": [
            "upsert (target: 'on_appear' | 'on_disappear' | 'on_change')",
            "remove (target: 'on_appear' | 'on_disappear' | 'on_change')",
            "replace_screen (via screen.on_appear / screen.on_disappear / screen.on_change)"
        ],
        "example_initial_fetch": {
            "on_appear": [{ "action": "load-items" }],
            "on_disappear": [{ "action": "clear-selection" }]
        },
        "example_watch_state": {
            "on_change": [{ "watch": { "kind": "var", "name": "query" }, "action": "search" }]
        },
        "example_with_screen_param": {
            "on_appear": [{ "action": "load-detail", "args": [{ "kind": "var", "name": "item-id" }] }]
        }
    })
}

fn ticks_reference() -> Value {
    json!({
        "purpose": "Time-based timer/frame trigger on a screen. Use 'every_ms' for repeating intervals (e.g. game loops) or 'once_ms' for one-shot delayed callbacks (e.g. auto-dismissing a notice). Optional 'when' gates execution and resets on false; optional 'key' restarts countdown whenever its value changes.",
        "schema": {
            "every_ms": "positive finite number in milliseconds for repeating timers (mutually exclusive with once_ms)",
            "once_ms": "positive finite number in milliseconds for one-shot delayed timers (mutually exclusive with every_ms)",
            "when": "optional boolean expression (e.g. {\"kind\": \"var\", \"name\": \"running\"})",
            "key": "optional expression whose value change resets the countdown and re-arms once_ms",
            "action": "name of an action defined on the same screen",
            "args": "optional array of argument expressions matching the action parameters"
        },
        "tools": ["upsert_tick", "remove_tick", "replace_screen (via screen.ticks)"],
        "example_tick": {
            "every_ms": 16,
            "when": { "kind": "var", "name": "running" },
            "action": "step"
        },
        "example_once_tick": {
            "once_ms": 3000,
            "when": { "kind": "var", "name": "copied" },
            "key": { "kind": "var", "name": "copy-seq" },
            "action": "hide-notice"
        },
        "example_stage_pattern": {
            "description": "Use zstack with clip: true and dynamic offset-x / offset-y driven by state updated inside the tick action.",
            "stage_node": {
                "id": "stage",
                "kind": "zstack",
                "props": {
                    "width": 480,
                    "height": 200,
                    "align": ":bottom-leading",
                    "clip": true
                },
                "children": [
                    {
                        "id": "player",
                        "kind": "box",
                        "props": {
                            "width": 32,
                            "height": 36,
                            "offset-x": 56,
                            "offset-y": { "kind": "binary", "op": "-", "left": -20.0, "right": { "kind": "var", "name": "player-y" } }
                        }
                    }
                ]
            }
        }
    })
}

fn animation_reference() -> Value {
    json!({
        "two_mechanisms": {
            "declarative_ui_animation": "Use node properties 'animate', 'duration', 'delay', 'loop', 'easing', 'keyframes', 'animate-on', and action statement {\"kind\":\"animate\",\"node\":\"<id>\"} for UI transitions and micro-interactions.",
            "time_based_continuous_motion": "For games, physics, scrolling obstacles, collision detection, or state-driven animation, use screen 'ticks' (on-tick) + actions updating state + dynamic 'offset-x'/'offset-y' inside a 'zstack'. There are NO 'animate-end' or 'on-animate-end' properties."
        },
        "props": {
            "animate": {
                "required_type": "static keyword string (expressions are NOT allowed)",
                "values": animation_preset_keywords()
            },
            "animate-on": {
                "requires": "'animate' must also be set on the same node",
                "format": "':tap/<button-id>' or ':submit/<text-field-id>'"
            },
            "duration": {
                "unit": "milliseconds",
                "default_ms": DEFAULT_DURATION_MS,
                "type": "positive number or numeric expression"
            },
            "delay": {
                "unit": "milliseconds",
                "type": "non-negative number or numeric expression"
            },
            "loop": {
                "values": animation_loop_keywords()
            },
            "easing": {
                "keywords": animation_easing_keywords(),
                "custom_curve": "four space-separated numbers string like \"0.33 1 0.68 1\""
            },
            "keyframes": {
                "requires": "animate must be ':custom'",
                "stops": format!("{MIN_KEYFRAMES}..={MAX_KEYFRAMES}"),
                "max_offset_px": MAX_OFFSET_PX
            },
            "offset-x": "dynamic int/float expression or number (pixels)",
            "offset-y": "dynamic int/float expression or number (pixels)",
            "clip": "bool literal or bool expression (containers: vstack, hstack, zstack, box)"
        },
        "action_statement": {
            "kind": "animate",
            "node": "<target-node-id> (target node must declare an 'animate' property)"
        }
    })
}

fn props_reference() -> Value {
    let mut unique_props: Vec<&'static str> = Vec::new();
    for &kind in &ViewKind::ALL {
        for &prop in allowed_props_for_view(kind) {
            if !unique_props.contains(&prop) {
                unique_props.push(prop);
            }
        }
    }
    let mut map = serde_json::Map::new();
    for prop in unique_props {
        let supported_views: Vec<&'static str> = ViewKind::ALL
            .iter()
            .filter(|&&kind| allowed_props_for_view(kind).contains(&prop))
            .map(ViewKind::as_str)
            .collect();
        map.insert(
            prop.to_string(),
            json!({
                "description": prop_description(prop),
                "views": supported_views,
                "styleable": STYLEABLE_PROPS.contains(&prop),
            }),
        );
    }
    json!({
        "by_name": Value::Object(map),
        "keywords": {
            "weight": FONT_WEIGHT_KEYWORDS,
            "font": FONT_PRESET_KEYWORDS,
            "container_align": CONTAINER_ALIGN_KEYWORDS,
            "text_align": TEXT_ALIGN_KEYWORDS,
            "justify": JUSTIFY_KEYWORDS,
            "scroll": SCROLL_KEYWORDS,
            "wrap": TEXT_WRAP_KEYWORDS,
            "fit": IMAGE_FIT_KEYWORDS,
            "orientation": ORIENTATION_KEYWORDS,
            "animate": animation_preset_keywords(),
            "loop": animation_loop_keywords(),
            "easing": animation_easing_keywords(),
        }
    })
}

fn expressions_reference() -> Value {
    json!({
        "literals": "JSON int, float, bool, string directly (for literal strings that start with ':' use {\"kind\":\"string\",\"value\":\"...\"} in props).",
        "builtin_vars": {
            "viewport-width": "Read-only :float representing the current screen/viewport width in logical points/dp.",
            "viewport-height": "Read-only :float representing the current screen/viewport height in logical points/dp."
        },
        "kinds": {
            "var": { "kind": "var", "name": "state_or_param_name" },
            "binary": { "kind": "binary", "op": "+|-|*|/|mod|=|!=|<|<=|>|>=|and|or", "left": "expr", "right": "expr" },
            "unary": { "kind": "unary", "op": "not|-", "expr": "expr" },
            "if": { "kind": "if", "cond": "bool_expr", "then": "expr", "else": "expr" },
            "str": { "kind": "str", "args": ["expr", "..."] },
            "call": { "kind": "call", "name": "fn_or_builtin_name", "args": ["expr", "..."] },
            "let": { "kind": "let", "bindings": [{ "name": "x", "value": "expr" }], "body": "expr" },
            "lambda": { "kind": "lambda", "params": [{ "name": "x", "type": "optional_type" }], "body": "expr" },
            "list": { "kind": "list", "items": ["expr"], "elem_type": "optional_type_for_empty_list" },
            "record": { "kind": "record", "type": "RecordName", "fields": { "field": "expr" } },
            "field": { "kind": "field", "target": "expr", "field": "field_name" },
            "record_update": { "kind": "record_update", "base": "expr", "updates": { "field": "expr" } },
            "enum": { "kind": "enum", "enum": "EnumName", "variant": "VariantName", "payload": "optional_expr" },
            "some": { "kind": "some", "value": "expr" },
            "none": { "kind": "none", "type": "optional_type" },
            "ok": { "kind": "ok", "value": "expr" },
            "err": { "kind": "err", "value": "expr" },
            "match": { "kind": "match", "scrutinee": "expr", "arms": [{ "pattern": "pattern_obj", "body": "expr" }] },
            "interaction_query": { "kind": "interaction_query", "query": "hovered|pressed|focused", "target": "optional_node_id_string (defaults to current node)" },
            "capability_call": { "kind": "capability_call", "name": "capability/name", "args": ["expr"] }
        }
    })
}

fn statements_reference() -> Value {
    json!({
        "kinds": {
            "do": { "kind": "do", "stmts": ["stmt", "..."] },
            "set": { "kind": "set", "target": "state_name", "value": "expr" },
            "if": { "kind": "if", "cond": "bool_expr", "then": "stmt", "else": "optional_stmt" },
            "let": { "kind": "let", "bindings": [{ "name": "x", "value": "expr" }], "body": "stmt" },
            "match": { "kind": "match", "scrutinee": "expr", "arms": [{ "pattern": "pattern_obj", "body": "stmt" }] },
            "animate": { "kind": "animate", "node": "node_id_with_animate_prop" },
            "navigate": { "kind": "navigate", "screen": "TargetScreen", "args": ["optional_arg_expr", "..."] },
            "replace": { "kind": "replace", "screen": "TargetScreen", "args": ["optional_arg_expr", "..."] },
            "back": { "kind": "back" },
            "await": { "kind": "await", "expr": "async_capability_expr" },
            "expr": { "kind": "expr", "expr": "expr" }
        },
        "shorthand": "A JSON array of statements is automatically treated as a 'do' block."
    })
}

fn types_reference() -> Value {
    json!({
        "primitives": ["int", "float", "bool", "string", "unit"],
        "named": "Record or Enum name string (e.g. \"Obstacle\")",
        "compound": {
            "list": { "list": "<Type>" },
            "option": { "option": "<Type>" },
            "result": { "result": { "ok": "<Type>", "err": "<Type>" } }
        }
    })
}

fn functions_reference() -> Value {
    json!({
        "builtin_pure_functions": BUILTIN_PURE_FUNCTIONS,
        "notes": [
            "Pure functions can be declared at app level (omit screen) or screen level via upsert_function.",
            "Numeric conversions: to-float, to-int. Math: abs, min, max, clamp. Modulo uses binary op 'mod'."
        ]
    })
}

fn capabilities_reference() -> Value {
    let items: Vec<Value> = known_capabilities()
        .iter()
        .filter_map(|name| lookup_capability(name))
        .map(|sig| {
            json!({
                "name": sig.name,
                "async": sig.is_async,
                "targets": sig.supported_targets.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "capabilities": items,
        "note": "Declare needed capabilities with set_capabilities before calling them. Animations and on-tick do NOT require any capability."
    })
}
