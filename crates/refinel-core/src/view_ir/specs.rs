//! Typed per-component IR structs covering all 36 built-in [`ViewKind`] variants.

use super::{BindProp, DefaultPadding, NormalizedNode, ResolvedTypographySpec, StatefulProp};
use crate::ast::{Expr, ForLoop, LiteralValue, PropValue, ViewKind, ViewNode};

/// Returns the effective [`ViewKind`] after applying `:direction` on stacks.
pub fn effective_view_kind(node: &ViewNode) -> ViewKind {
    match (node.kind, keyword_prop(node, "direction")) {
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
        _ => node.kind,
    }
}

/// Returns the canonical `(default_padding, default_radius_pt, always_clip)` tuple for a node.
pub fn canonical_surface_defaults(
    node: &ViewNode,
    effective_kind: ViewKind,
    is_root: bool,
) -> (DefaultPadding, f64, bool) {
    match effective_kind {
        ViewKind::VStack | ViewKind::HStack | ViewKind::Box | ViewKind::ZStack | ViewKind::Grid => {
            (DefaultPadding::Zero, 0.0, false)
        }
        ViewKind::Button => {
            let has_children = !node.children.is_empty();
            let has_icon = node.prop("icon").is_some();
            let is_icon_only = !has_children
                && has_icon
                && matches!(
                    node.prop("label").map(|p| &p.value),
                    Some(PropValue::Literal(LiteralValue::Str(s))) if s.is_empty()
                );
            let has_explicit_size =
                !is_root && (node.prop("width").is_some() || node.prop("height").is_some());
            let pad = if has_children || (is_icon_only && has_explicit_size) {
                DefaultPadding::None
            } else if is_icon_only {
                DefaultPadding::Uniform(10.0)
            } else {
                DefaultPadding::Symmetric {
                    horizontal: 16.0,
                    vertical: 10.0,
                }
            };
            (pad, 0.0, true)
        }
        ViewKind::PasswordField => (
            DefaultPadding::Symmetric {
                horizontal: 12.0,
                vertical: 10.0,
            },
            8.0,
            true,
        ),
        ViewKind::TextField => (
            DefaultPadding::Symmetric {
                horizontal: 12.0,
                vertical: 10.0,
            },
            0.0,
            true,
        ),
        ViewKind::TextArea => (
            DefaultPadding::Symmetric {
                horizontal: 12.0,
                vertical: 10.0,
            },
            8.0,
            true,
        ),
        ViewKind::Image => (DefaultPadding::None, 0.0, true),
        ViewKind::Select | ViewKind::DatePicker => (
            DefaultPadding::Symmetric {
                horizontal: 12.0,
                vertical: 10.0,
            },
            0.0,
            true,
        ),
        ViewKind::Sheet => (DefaultPadding::Uniform(20.0), 16.0, false),
        ViewKind::Dialog => (DefaultPadding::Uniform(20.0), 16.0, true),
        ViewKind::Text
        | ViewKind::Span
        | ViewKind::Icon
        | ViewKind::Toggle
        | ViewKind::Checkbox
        | ViewKind::Slider
        | ViewKind::Spinner
        | ViewKind::Divider
        | ViewKind::Spacer
        | ViewKind::Progress
        | ViewKind::Segmented
        | ViewKind::Stepper
        | ViewKind::Alert
        | ViewKind::Tabs
        | ViewKind::Tab
        | ViewKind::RadioGroup
        | ViewKind::Disclosure
        | ViewKind::DisclosureHeader
        | ViewKind::Option
        | ViewKind::Link
        | ViewKind::If
        | ViewKind::For => (DefaultPadding::None, 0.0, false),
    }
}

/// Returns the component-specific `HANDLED_PROPS` slice for any [`ViewKind`].
pub const fn component_handled_props(kind: ViewKind) -> &'static [&'static str] {
    match kind {
        ViewKind::VStack | ViewKind::HStack => StackIr::HANDLED_PROPS,
        ViewKind::Box | ViewKind::ZStack => BoxIr::HANDLED_PROPS,
        ViewKind::Grid => GridIr::HANDLED_PROPS,
        ViewKind::Text => TextIr::HANDLED_PROPS,
        ViewKind::Span => SpanIr::HANDLED_PROPS,
        ViewKind::Button => ButtonIr::HANDLED_PROPS,
        ViewKind::TextField => TextFieldIr::HANDLED_PROPS,
        ViewKind::TextArea => TextAreaIr::HANDLED_PROPS,
        ViewKind::PasswordField => PasswordFieldIr::HANDLED_PROPS,
        ViewKind::Image => ImageIr::HANDLED_PROPS,
        ViewKind::Icon => IconIr::HANDLED_PROPS,
        ViewKind::Toggle => ToggleIr::HANDLED_PROPS,
        ViewKind::Checkbox => CheckboxIr::HANDLED_PROPS,
        ViewKind::Slider => SliderIr::HANDLED_PROPS,
        ViewKind::Select => SelectIr::HANDLED_PROPS,
        ViewKind::DatePicker => DatePickerIr::HANDLED_PROPS,
        ViewKind::Spinner => SpinnerIr::HANDLED_PROPS,
        ViewKind::Divider => DividerIr::HANDLED_PROPS,
        ViewKind::Spacer => SpacerIr::HANDLED_PROPS,
        ViewKind::Progress => ProgressIr::HANDLED_PROPS,
        ViewKind::Segmented => SegmentedIr::HANDLED_PROPS,
        ViewKind::Stepper => StepperIr::HANDLED_PROPS,
        ViewKind::Alert => AlertIr::HANDLED_PROPS,
        ViewKind::Sheet => SheetIr::HANDLED_PROPS,
        ViewKind::Dialog => DialogIr::HANDLED_PROPS,
        ViewKind::Tabs => TabsIr::HANDLED_PROPS,
        ViewKind::Tab => TabIr::HANDLED_PROPS,
        ViewKind::RadioGroup => RadioGroupIr::HANDLED_PROPS,
        ViewKind::Disclosure => DisclosureIr::HANDLED_PROPS,
        ViewKind::DisclosureHeader => DisclosureHeaderIr::HANDLED_PROPS,
        ViewKind::Option => OptionIr::HANDLED_PROPS,
        ViewKind::Link => LinkIr::HANDLED_PROPS,
        ViewKind::If => IfIr::HANDLED_PROPS,
        ViewKind::For => ForIr::HANDLED_PROPS,
    }
}

/// Exhaustive typed IR enum covering all 36 [`ViewKind`] variants.
#[derive(Debug, Clone)]
pub enum ViewIrKind<'a> {
    VStack(StackIr<'a>),
    HStack(StackIr<'a>),
    ZStack(BoxIr<'a>),
    Box(BoxIr<'a>),
    Grid(GridIr<'a>),
    Text(TextIr<'a>),
    Span(SpanIr<'a>),
    Button(ButtonIr<'a>),
    TextField(TextFieldIr<'a>),
    TextArea(TextAreaIr<'a>),
    PasswordField(PasswordFieldIr<'a>),
    Image(ImageIr<'a>),
    Icon(IconIr<'a>),
    Toggle(ToggleIr<'a>),
    Checkbox(CheckboxIr<'a>),
    Slider(SliderIr<'a>),
    Select(SelectIr<'a>),
    DatePicker(DatePickerIr<'a>),
    Spinner(SpinnerIr<'a>),
    Divider(DividerIr<'a>),
    Spacer(SpacerIr),
    Progress(ProgressIr<'a>),
    Segmented(SegmentedIr<'a>),
    Stepper(StepperIr<'a>),
    Alert(AlertIr<'a>),
    Sheet(SheetIr<'a>),
    Dialog(DialogIr<'a>),
    Tabs(TabsIr<'a>),
    Tab(TabIr<'a>),
    RadioGroup(RadioGroupIr<'a>),
    Disclosure(DisclosureIr<'a>),
    DisclosureHeader(DisclosureHeaderIr<'a>),
    Option(OptionIr<'a>),
    Link(LinkIr<'a>),
    If(IfIr<'a>),
    For(ForIr<'a>),
}

fn keyword_prop<'a>(node: &'a ViewNode, name: &str) -> Option<&'a str> {
    match node.prop(name).map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
            Some(kw.trim().trim_start_matches(':'))
        }
        _ => None,
    }
}

fn normalize_children(children: &[ViewNode]) -> Vec<NormalizedNode<'_>> {
    children
        .iter()
        .map(|child| NormalizedNode::from_view_node(child, false))
        .collect()
}

pub(crate) fn build_view_ir_kind<'a>(
    node: &'a ViewNode,
    effective_kind: ViewKind,
) -> ViewIrKind<'a> {
    match effective_kind {
        ViewKind::VStack => ViewIrKind::VStack(StackIr::from_node(node)),
        ViewKind::HStack => ViewIrKind::HStack(StackIr::from_node(node)),
        ViewKind::ZStack => ViewIrKind::ZStack(BoxIr::from_node(node)),
        ViewKind::Box => ViewIrKind::Box(BoxIr::from_node(node)),
        ViewKind::Grid => ViewIrKind::Grid(GridIr::from_node(node)),
        ViewKind::Text => ViewIrKind::Text(TextIr::from_node(node)),
        ViewKind::Span => ViewIrKind::Span(SpanIr::from_node(node)),
        ViewKind::Button => ViewIrKind::Button(ButtonIr::from_node(node)),
        ViewKind::TextField => ViewIrKind::TextField(TextFieldIr::from_node(node)),
        ViewKind::TextArea => ViewIrKind::TextArea(TextAreaIr::from_node(node)),
        ViewKind::PasswordField => ViewIrKind::PasswordField(PasswordFieldIr::from_node(node)),
        ViewKind::Image => ViewIrKind::Image(ImageIr::from_node(node)),
        ViewKind::Icon => ViewIrKind::Icon(IconIr::from_node(node)),
        ViewKind::Toggle => ViewIrKind::Toggle(ToggleIr::from_node(node)),
        ViewKind::Checkbox => ViewIrKind::Checkbox(CheckboxIr::from_node(node)),
        ViewKind::Slider => ViewIrKind::Slider(SliderIr::from_node(node)),
        ViewKind::Select => ViewIrKind::Select(SelectIr::from_node(node)),
        ViewKind::DatePicker => ViewIrKind::DatePicker(DatePickerIr::from_node(node)),
        ViewKind::Spinner => ViewIrKind::Spinner(SpinnerIr::from_node(node)),
        ViewKind::Divider => ViewIrKind::Divider(DividerIr::from_node(node)),
        ViewKind::Spacer => ViewIrKind::Spacer(SpacerIr),
        ViewKind::Progress => ViewIrKind::Progress(ProgressIr::from_node(node)),
        ViewKind::Segmented => ViewIrKind::Segmented(SegmentedIr::from_node(node)),
        ViewKind::Stepper => ViewIrKind::Stepper(StepperIr::from_node(node)),
        ViewKind::Alert => ViewIrKind::Alert(AlertIr::from_node(node)),
        ViewKind::Sheet => ViewIrKind::Sheet(SheetIr::from_node(node)),
        ViewKind::Dialog => ViewIrKind::Dialog(DialogIr::from_node(node)),
        ViewKind::Tabs => ViewIrKind::Tabs(TabsIr::from_node(node)),
        ViewKind::Tab => ViewIrKind::Tab(TabIr::from_node(node)),
        ViewKind::RadioGroup => ViewIrKind::RadioGroup(RadioGroupIr::from_node(node)),
        ViewKind::Disclosure => ViewIrKind::Disclosure(DisclosureIr::from_node(node)),
        ViewKind::DisclosureHeader => {
            ViewIrKind::DisclosureHeader(DisclosureHeaderIr::from_node(node))
        }
        ViewKind::Option => ViewIrKind::Option(OptionIr::from_node(node)),
        ViewKind::Link => ViewIrKind::Link(LinkIr::from_node(node)),
        ViewKind::If => ViewIrKind::If(IfIr::from_node(node)),
        ViewKind::For => ViewIrKind::For(ForIr::from_node(node)),
    }
}

#[derive(Debug, Clone)]
pub struct StackIr<'a> {
    pub direction: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub justify: StatefulProp<'a>,
    pub gap: StatefulProp<'a>,
    pub wrap: StatefulProp<'a>,
    pub scroll: StatefulProp<'a>,
    pub on_refresh: StatefulProp<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> StackIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "direction",
        "gap",
        "align",
        "justify",
        "wrap",
        "scroll",
        "on-refresh",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            direction: StatefulProp::from_node(node, "direction"),
            align: StatefulProp::from_node(node, "align"),
            justify: StatefulProp::from_node(node, "justify"),
            gap: StatefulProp::from_node(node, "gap"),
            wrap: StatefulProp::from_node(node, "wrap"),
            scroll: StatefulProp::from_node(node, "scroll"),
            on_refresh: StatefulProp::from_node(node, "on-refresh"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BoxIr<'a> {
    pub align: StatefulProp<'a>,
    pub scroll: StatefulProp<'a>,
    pub on_refresh: StatefulProp<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> BoxIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &["align", "scroll", "on-refresh"];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            align: StatefulProp::from_node(node, "align"),
            scroll: StatefulProp::from_node(node, "scroll"),
            on_refresh: StatefulProp::from_node(node, "on-refresh"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct GridIr<'a> {
    pub columns: StatefulProp<'a>,
    pub gap: StatefulProp<'a>,
    pub column_gap: StatefulProp<'a>,
    pub row_gap: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub scroll: StatefulProp<'a>,
    pub on_refresh: StatefulProp<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> GridIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "columns",
        "gap",
        "column-gap",
        "row-gap",
        "align",
        "scroll",
        "on-refresh",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            columns: StatefulProp::from_node(node, "columns"),
            gap: StatefulProp::from_node(node, "gap"),
            column_gap: StatefulProp::from_node(node, "column-gap"),
            row_gap: StatefulProp::from_node(node, "row-gap"),
            align: StatefulProp::from_node(node, "align"),
            scroll: StatefulProp::from_node(node, "scroll"),
            on_refresh: StatefulProp::from_node(node, "on-refresh"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TextIr<'a> {
    pub value: StatefulProp<'a>,
    pub icon: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub align: StatefulProp<'a>,
    pub max_lines: StatefulProp<'a>,
    pub wrap: StatefulProp<'a>,
    pub spans: Vec<NormalizedNode<'a>>,
}

impl<'a> TextIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "value",
        "icon",
        "size",
        "weight",
        "font",
        "italic",
        "tabular-nums",
        "line-height",
        "letter-spacing",
        "text-transform",
        "max-lines",
        "underline",
        "strikethrough",
        "color",
        "align",
        "wrap",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            value: StatefulProp::from_node(node, "value"),
            icon: StatefulProp::from_node(node, "icon"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
            align: StatefulProp::from_node(node, "align"),
            max_lines: StatefulProp::from_node(node, "max-lines"),
            wrap: StatefulProp::from_node(node, "wrap"),
            spans: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SpanIr<'a> {
    pub value: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub bg: StatefulProp<'a>,
    pub opacity: StatefulProp<'a>,
    pub transition_duration: StatefulProp<'a>,
    pub transition_easing: StatefulProp<'a>,
}

impl<'a> SpanIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "value",
        "color",
        "bg",
        "size",
        "weight",
        "font",
        "italic",
        "tabular-nums",
        "letter-spacing",
        "text-transform",
        "underline",
        "strikethrough",
        "opacity",
        "transition-duration",
        "transition-easing",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            value: StatefulProp::from_node(node, "value"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
            bg: StatefulProp::from_node(node, "bg"),
            opacity: StatefulProp::from_node(node, "opacity"),
            transition_duration: StatefulProp::from_node(node, "transition-duration"),
            transition_easing: StatefulProp::from_node(node, "transition-easing"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum ButtonContentIr<'a> {
    Children(Vec<NormalizedNode<'a>>),
    IconOnly,
    IconAndLabel { gap_pt: f64 },
    LabelOnly,
}

#[derive(Debug, Clone)]
pub struct ButtonIr<'a> {
    pub content: ButtonContentIr<'a>,
    pub label: StatefulProp<'a>,
    pub icon: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub on_tap: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
}

impl<'a> ButtonIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "label",
        "icon",
        "disabled",
        "size",
        "weight",
        "font",
        "italic",
        "tabular-nums",
        "line-height",
        "letter-spacing",
        "text-transform",
        "underline",
        "strikethrough",
        "color",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        let content = if !node.children.is_empty() {
            ButtonContentIr::Children(normalize_children(&node.children))
        } else if node.prop("icon").is_some() {
            let is_empty_label = matches!(
                node.prop("label").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Str(s))) if s.is_empty()
            );
            if is_empty_label {
                ButtonContentIr::IconOnly
            } else {
                ButtonContentIr::IconAndLabel { gap_pt: 6.0 }
            }
        } else {
            ButtonContentIr::LabelOnly
        };
        Self {
            content,
            label: StatefulProp::from_node(node, "label"),
            icon: StatefulProp::from_node(node, "icon"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "medium"),
            on_tap: StatefulProp::from_node(node, "on-tap"),
            disabled: StatefulProp::from_node(node, "disabled"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TextFieldIr<'a> {
    pub placeholder: StatefulProp<'a>,
    pub bind: BindProp<'a>,
    pub on_submit: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub ime_action: StatefulProp<'a>,
    pub keyboard_type: StatefulProp<'a>,
    pub max_length: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
}

impl<'a> TextFieldIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "placeholder",
        "bind",
        "on-submit",
        "on-change",
        "ime-action",
        "keyboard-type",
        "max-length",
        "disabled",
        "font",
        "weight",
        "size",
        "italic",
        "tabular-nums",
        "line-height",
        "letter-spacing",
        "text-transform",
        "color",
        "align",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            placeholder: StatefulProp::from_node(node, "placeholder"),
            bind: BindProp::from_node(node, "bind"),
            on_submit: StatefulProp::from_node(node, "on-submit"),
            on_change: StatefulProp::from_node(node, "on-change"),
            ime_action: StatefulProp::from_node(node, "ime-action"),
            keyboard_type: StatefulProp::from_node(node, "keyboard-type"),
            max_length: StatefulProp::from_node(node, "max-length"),
            disabled: StatefulProp::from_node(node, "disabled"),
            align: StatefulProp::from_node(node, "align"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TextAreaIr<'a> {
    pub placeholder: StatefulProp<'a>,
    pub bind: BindProp<'a>,
    pub rows: StatefulProp<'a>,
    pub keyboard_type: StatefulProp<'a>,
    pub max_length: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
}

impl<'a> TextAreaIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "placeholder",
        "bind",
        "rows",
        "keyboard-type",
        "max-length",
        "on-change",
        "disabled",
        "font",
        "weight",
        "size",
        "italic",
        "tabular-nums",
        "line-height",
        "letter-spacing",
        "text-transform",
        "color",
        "align",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            placeholder: StatefulProp::from_node(node, "placeholder"),
            bind: BindProp::from_node(node, "bind"),
            rows: StatefulProp::from_node(node, "rows"),
            keyboard_type: StatefulProp::from_node(node, "keyboard-type"),
            max_length: StatefulProp::from_node(node, "max-length"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            align: StatefulProp::from_node(node, "align"),
            typography: ResolvedTypographySpec::from_node(node, 15.0, "regular"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PasswordFieldIr<'a> {
    pub placeholder: StatefulProp<'a>,
    pub bind: BindProp<'a>,
    pub on_submit: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub ime_action: StatefulProp<'a>,
    pub max_length: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
}

impl<'a> PasswordFieldIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "placeholder",
        "bind",
        "on-submit",
        "on-change",
        "ime-action",
        "max-length",
        "disabled",
        "font",
        "weight",
        "size",
        "italic",
        "tabular-nums",
        "line-height",
        "letter-spacing",
        "text-transform",
        "color",
        "align",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            placeholder: StatefulProp::from_node(node, "placeholder"),
            bind: BindProp::from_node(node, "bind"),
            on_submit: StatefulProp::from_node(node, "on-submit"),
            on_change: StatefulProp::from_node(node, "on-change"),
            ime_action: StatefulProp::from_node(node, "ime-action"),
            max_length: StatefulProp::from_node(node, "max-length"),
            disabled: StatefulProp::from_node(node, "disabled"),
            align: StatefulProp::from_node(node, "align"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImageIr<'a> {
    pub src: StatefulProp<'a>,
    pub alt: StatefulProp<'a>,
    pub fit: StatefulProp<'a>,
}

impl<'a> ImageIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &["src", "alt", "fit"];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            src: StatefulProp::from_node(node, "src"),
            alt: StatefulProp::from_node(node, "alt"),
            fit: StatefulProp::from_node(node, "fit"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct IconIr<'a> {
    pub icon: StatefulProp<'a>,
    pub size: StatefulProp<'a>,
    pub color: StatefulProp<'a>,
}

impl<'a> IconIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &["icon", "size", "color"];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            icon: StatefulProp::from_node(node, "icon"),
            size: StatefulProp::from_node(node, "size"),
            color: StatefulProp::from_node(node, "color"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToggleIr<'a> {
    pub label: StatefulProp<'a>,
    pub bind: BindProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> ToggleIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "label",
        "bind",
        "on-change",
        "disabled",
        "font",
        "weight",
        "size",
        "color",
        "accent",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            label: StatefulProp::from_node(node, "label"),
            bind: BindProp::from_node(node, "bind"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CheckboxIr<'a> {
    pub label: StatefulProp<'a>,
    pub bind: BindProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> CheckboxIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "label",
        "bind",
        "on-change",
        "disabled",
        "font",
        "weight",
        "size",
        "color",
        "accent",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            label: StatefulProp::from_node(node, "label"),
            bind: BindProp::from_node(node, "bind"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SliderIr<'a> {
    pub bind: BindProp<'a>,
    pub min: StatefulProp<'a>,
    pub max: StatefulProp<'a>,
    pub step: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub color: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
}

impl<'a> SliderIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "bind",
        "min",
        "max",
        "step",
        "on-change",
        "disabled",
        "color",
        "accent",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            min: StatefulProp::from_node(node, "min"),
            max: StatefulProp::from_node(node, "max"),
            step: StatefulProp::from_node(node, "step"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            color: StatefulProp::from_node(node, "color"),
            accent: StatefulProp::from_node(node, "accent"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SelectIr<'a> {
    pub bind: BindProp<'a>,
    pub options: StatefulProp<'a>,
    pub placeholder: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub option_children: Vec<NormalizedNode<'a>>,
}

impl<'a> SelectIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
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
        "align",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            options: StatefulProp::from_node(node, "options"),
            placeholder: StatefulProp::from_node(node, "placeholder"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            accent: StatefulProp::from_node(node, "accent"),
            align: StatefulProp::from_node(node, "align"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
            option_children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DatePickerIr<'a> {
    pub bind: BindProp<'a>,
    pub min: StatefulProp<'a>,
    pub max: StatefulProp<'a>,
    pub placeholder: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
}

impl<'a> DatePickerIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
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
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            min: StatefulProp::from_node(node, "min"),
            max: StatefulProp::from_node(node, "max"),
            placeholder: StatefulProp::from_node(node, "placeholder"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SpinnerIr<'a> {
    pub size: StatefulProp<'a>,
    pub color: StatefulProp<'a>,
}

impl<'a> SpinnerIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &["size", "color"];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            size: StatefulProp::from_node(node, "size"),
            color: StatefulProp::from_node(node, "color"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DividerIr<'a> {
    pub orientation: StatefulProp<'a>,
    pub thickness: StatefulProp<'a>,
    pub color: StatefulProp<'a>,
}

impl<'a> DividerIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &["orientation", "thickness", "color"];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            orientation: StatefulProp::from_node(node, "orientation"),
            thickness: StatefulProp::from_node(node, "thickness"),
            color: StatefulProp::from_node(node, "color"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SpacerIr;

impl SpacerIr {
    pub const HANDLED_PROPS: &'static [&'static str] = &[];
}

#[derive(Debug, Clone)]
pub struct ProgressIr<'a> {
    pub value: StatefulProp<'a>,
    pub max: StatefulProp<'a>,
    pub color: StatefulProp<'a>,
}

impl<'a> ProgressIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &["value", "max", "color"];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            value: StatefulProp::from_node(node, "value"),
            max: StatefulProp::from_node(node, "max"),
            color: StatefulProp::from_node(node, "color"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SegmentedIr<'a> {
    pub bind: BindProp<'a>,
    pub options: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub color: StatefulProp<'a>,
    pub option_children: Vec<NormalizedNode<'a>>,
}

impl<'a> SegmentedIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "bind",
        "options",
        "on-change",
        "disabled",
        "accent",
        "color",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            options: StatefulProp::from_node(node, "options"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            accent: StatefulProp::from_node(node, "accent"),
            color: StatefulProp::from_node(node, "color"),
            option_children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StepperIr<'a> {
    pub bind: BindProp<'a>,
    pub label: StatefulProp<'a>,
    pub min: StatefulProp<'a>,
    pub max: StatefulProp<'a>,
    pub step: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> StepperIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "bind",
        "label",
        "min",
        "max",
        "step",
        "on-change",
        "disabled",
        "font",
        "weight",
        "size",
        "accent",
        "color",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            label: StatefulProp::from_node(node, "label"),
            min: StatefulProp::from_node(node, "min"),
            max: StatefulProp::from_node(node, "max"),
            step: StatefulProp::from_node(node, "step"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AlertIr<'a> {
    pub bind: BindProp<'a>,
    pub title: StatefulProp<'a>,
    pub message: StatefulProp<'a>,
    pub confirm_label: StatefulProp<'a>,
    pub cancel_label: StatefulProp<'a>,
    pub on_confirm: StatefulProp<'a>,
    pub on_dismiss: StatefulProp<'a>,
}

impl<'a> AlertIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "bind",
        "title",
        "message",
        "confirm-label",
        "cancel-label",
        "on-confirm",
        "on-dismiss",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            title: StatefulProp::from_node(node, "title"),
            message: StatefulProp::from_node(node, "message"),
            confirm_label: StatefulProp::from_node(node, "confirm-label"),
            cancel_label: StatefulProp::from_node(node, "cancel-label"),
            on_confirm: StatefulProp::from_node(node, "on-confirm"),
            on_dismiss: StatefulProp::from_node(node, "on-dismiss"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SheetIr<'a> {
    pub bind: BindProp<'a>,
    pub on_dismiss: StatefulProp<'a>,
    pub gap: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> SheetIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &["bind", "on-dismiss", "gap", "align"];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            on_dismiss: StatefulProp::from_node(node, "on-dismiss"),
            gap: StatefulProp::from_node(node, "gap"),
            align: StatefulProp::from_node(node, "align"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DialogIr<'a> {
    pub bind: BindProp<'a>,
    pub on_dismiss: StatefulProp<'a>,
    pub dismissible: StatefulProp<'a>,
    pub gap: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> DialogIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] =
        &["bind", "on-dismiss", "dismissible", "gap", "align"];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            on_dismiss: StatefulProp::from_node(node, "on-dismiss"),
            dismissible: StatefulProp::from_node(node, "dismissible"),
            gap: StatefulProp::from_node(node, "gap"),
            align: StatefulProp::from_node(node, "align"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TabsIr<'a> {
    pub bind: BindProp<'a>,
    pub position: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub tabs: Vec<NormalizedNode<'a>>,
}

impl<'a> TabsIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "bind",
        "position",
        "on-change",
        "accent",
        "color",
        "size",
        "weight",
        "font",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            position: StatefulProp::from_node(node, "position"),
            on_change: StatefulProp::from_node(node, "on-change"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 14.0, "medium"),
            tabs: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TabIr<'a> {
    pub value: StatefulProp<'a>,
    pub label: StatefulProp<'a>,
    pub icon: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> TabIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "value",
        "label",
        "icon",
        "disabled",
        "font",
        "weight",
        "size",
        "text-transform",
        "color",
        "accent",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            value: StatefulProp::from_node(node, "value"),
            label: StatefulProp::from_node(node, "label"),
            icon: StatefulProp::from_node(node, "icon"),
            disabled: StatefulProp::from_node(node, "disabled"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 14.0, "medium"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RadioGroupIr<'a> {
    pub bind: BindProp<'a>,
    pub options: StatefulProp<'a>,
    pub direction: StatefulProp<'a>,
    pub gap: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub option_children: Vec<NormalizedNode<'a>>,
}

impl<'a> RadioGroupIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "bind",
        "options",
        "direction",
        "gap",
        "on-change",
        "disabled",
        "accent",
        "color",
        "size",
        "weight",
        "font",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            bind: BindProp::from_node(node, "bind"),
            options: StatefulProp::from_node(node, "options"),
            direction: StatefulProp::from_node(node, "direction"),
            gap: StatefulProp::from_node(node, "gap"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 15.0, "regular"),
            option_children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DisclosureIr<'a> {
    pub bind: BindProp<'a>,
    pub label: StatefulProp<'a>,
    pub on_change: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub icon: StatefulProp<'a>,
    pub gap: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub header: Option<Box<NormalizedNode<'a>>>,
    pub body_children: Vec<NormalizedNode<'a>>,
}

impl<'a> DisclosureIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "bind",
        "label",
        "on-change",
        "disabled",
        "icon",
        "gap",
        "accent",
        "color",
        "size",
        "weight",
        "font",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        let mut header = None;
        let mut body_children = Vec::new();
        for child in &node.children {
            if child.kind == ViewKind::DisclosureHeader && header.is_none() {
                header = Some(Box::new(NormalizedNode::from_view_node(child, false)));
            } else {
                body_children.push(NormalizedNode::from_view_node(child, false));
            }
        }
        Self {
            bind: BindProp::from_node(node, "bind"),
            label: StatefulProp::from_node(node, "label"),
            on_change: StatefulProp::from_node(node, "on-change"),
            disabled: StatefulProp::from_node(node, "disabled"),
            icon: StatefulProp::from_node(node, "icon"),
            gap: StatefulProp::from_node(node, "gap"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 15.0, "medium"),
            header,
            body_children,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DisclosureHeaderIr<'a> {
    pub gap: StatefulProp<'a>,
    pub align: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> DisclosureHeaderIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "gap",
        "align",
        "color",
        "accent",
        "size",
        "weight",
        "font",
        "text-transform",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            gap: StatefulProp::from_node(node, "gap"),
            align: StatefulProp::from_node(node, "align"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 15.0, "medium"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct OptionIr<'a> {
    pub value: StatefulProp<'a>,
    pub label: StatefulProp<'a>,
    pub icon: StatefulProp<'a>,
    pub disabled: StatefulProp<'a>,
    pub accent: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> OptionIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "value",
        "label",
        "icon",
        "disabled",
        "font",
        "weight",
        "size",
        "text-transform",
        "color",
        "accent",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            value: StatefulProp::from_node(node, "value"),
            label: StatefulProp::from_node(node, "label"),
            icon: StatefulProp::from_node(node, "icon"),
            disabled: StatefulProp::from_node(node, "disabled"),
            accent: StatefulProp::from_node(node, "accent"),
            typography: ResolvedTypographySpec::from_node(node, 15.0, "regular"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LinkIr<'a> {
    pub url: StatefulProp<'a>,
    pub label: StatefulProp<'a>,
    pub icon: StatefulProp<'a>,
    pub typography: ResolvedTypographySpec<'a>,
    pub children: Vec<NormalizedNode<'a>>,
}

impl<'a> LinkIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[
        "url",
        "label",
        "icon",
        "color",
        "size",
        "weight",
        "font",
        "italic",
        "tabular-nums",
        "text-transform",
        "underline",
        "strikethrough",
    ];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            url: StatefulProp::from_node(node, "url"),
            label: StatefulProp::from_node(node, "label"),
            icon: StatefulProp::from_node(node, "icon"),
            typography: ResolvedTypographySpec::from_node(node, 16.0, "regular"),
            children: normalize_children(&node.children),
        }
    }
}

#[derive(Debug, Clone)]
pub struct IfIr<'a> {
    pub condition: Option<&'a Expr>,
    pub transition: StatefulProp<'a>,
    pub duration: StatefulProp<'a>,
    pub then_branch: Option<Box<NormalizedNode<'a>>>,
    pub else_branch: Option<Box<NormalizedNode<'a>>>,
}

impl<'a> IfIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &["transition", "duration"];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            condition: node.condition.as_ref(),
            transition: StatefulProp::from_node(node, "transition"),
            duration: StatefulProp::from_node(node, "duration"),
            then_branch: node
                .children
                .first()
                .map(|c| Box::new(NormalizedNode::from_view_node(c, false))),
            else_branch: node
                .children
                .get(1)
                .map(|c| Box::new(NormalizedNode::from_view_node(c, false))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ForIr<'a> {
    pub for_loop: Option<&'a ForLoop>,
    pub body: Option<Box<NormalizedNode<'a>>>,
}

impl<'a> ForIr<'a> {
    pub const HANDLED_PROPS: &'static [&'static str] = &[];

    pub fn from_node(node: &'a ViewNode) -> Self {
        Self {
            for_loop: node.for_loop.as_ref(),
            body: node
                .children
                .first()
                .map(|c| Box::new(NormalizedNode::from_view_node(c, false))),
        }
    }
}
