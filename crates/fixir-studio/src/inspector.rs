use crate::backend::{InspectorPresentation, StudioClientState};
use crate::fonts::{self, CURATED_CUSTOM_FONTS, FixirWeight, FontCatalog};
use crate::icons::{ABSTRACT_ICON_NAMES, Icon, lucide_icon};
use crate::motion::MotionStore;
use crate::text_input::StudioTextInput;
use crate::theme::{self, ResolvedTheme};
use crate::widgets::{self, SegmentStyle};
use fixir_core::ast::{LiteralValue, TokenCategory};
use fixir_core::{
    ColorPair, PropProvenance, RenderNode, ResolvedProp, ResolvedPropValue, RewriteOp,
    TokensSnapshot,
};
use gpui::{
    AnyElement, Bounds, Entity, FontWeight, MouseButton, MouseDownEvent, Pixels, Point,
    ScrollHandle, SharedString, Window, div, prelude::*, px,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TokenEditMode {
    #[default]
    EditToken,
    DetachNode,
    AskAi,
}

impl TokenEditMode {
    pub fn index(self) -> usize {
        match self {
            Self::EditToken => 0,
            Self::DetachNode => 1,
            Self::AskAi => 2,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::EditToken,
            1 => Self::DetachNode,
            _ => Self::AskAi,
        }
    }
}

/// Persistent UI state for the Inspector (expanded HSV pickers, open drawers, token edit tabs, HSV caches).
#[derive(Debug, Default)]
pub struct InspectorUiState {
    pub token_modes: HashMap<String, TokenEditMode>,
    pub expanded_color_pickers: HashSet<String>,
    pub hsv_cache: HashMap<String, (f32, f32, f32)>,
    pub color_last_synced_hex: HashMap<String, String>,
    pub add_prop_menu_open: bool,
    pub font_menu_open_key: Option<String>,
}

impl InspectorUiState {
    pub fn on_selection_changed(&mut self) {
        self.add_prop_menu_open = false;
        self.font_menu_open_key = None;
        self.expanded_color_pickers.clear();
        self.hsv_cache.clear();
        self.color_last_synced_hex.clear();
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

    pub fn sync_color_picker_external(&mut self, picker_key: &str, current_hex: &str) -> (f32, f32, f32) {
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
        steps: Vec<FixirWeight>,
    },
    NodeNumber {
        node_id: String,
        prop: String,
        min: f64,
        max: f64,
    },
    TokenNumber {
        category: TokenCategory,
        token_name: String,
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
    pub on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_start_popover_drag: Rc<dyn Fn(Point<Pixels>, &mut Window, &mut gpui::App)>,
    pub on_select_node: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_toggle_add_menu: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_font_menu: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_set_token_mode: Rc<dyn Fn(String, TokenEditMode, &mut Window, &mut gpui::App)>,
    pub on_toggle_color_picker: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_commit_ops: Rc<dyn Fn(Vec<RewriteOp>, &mut Window, &mut gpui::App)>,
    pub on_start_slider_drag:
        Rc<dyn Fn(SliderTarget, Bounds<Pixels>, &MouseDownEvent, &mut Window, &mut gpui::App)>,
    pub on_start_hsv_sv_drag:
        Rc<dyn Fn(ColorTarget, Bounds<Pixels>, &MouseDownEvent, &mut Window, &mut gpui::App)>,
    pub on_start_hsv_hue_drag:
        Rc<dyn Fn(ColorTarget, Bounds<Pixels>, &MouseDownEvent, &mut Window, &mut gpui::App)>,
    pub on_send_ai_request:
        Rc<dyn Fn(String, Option<String>, String, &mut Window, &mut gpui::App)>,
}

/// Keyed inspector `StudioTextInput` entities + current drafts so every text/numeric/hex/AI field
/// renders natively in GPUI with full IME and keyboard support.
pub struct InspectorInputs<'a> {
    pub entities: &'a HashMap<String, Entity<StudioTextInput>>,
    pub drafts: &'a HashMap<String, String>,
}

/// Renders the full Inspector body inside either the draggable floating Popover (`336px`)
/// or the outward-expanding Side Panel (`336px`).
#[allow(clippy::too_many_arguments)]
pub fn render_inspector(
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    presentation: InspectorPresentation,
    panel_width: f32,
    scroll_handle: &ScrollHandle,
    hierarchy_scroll: &ScrollHandle,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let is_popover = presentation == InspectorPresentation::Popover;
    let card_outer_w = (panel_width - 24.0).max(200.0);
    let card_inner_w = (card_outer_w - 24.0).max(176.0);

    let mut root = div()
        .id("fixir_inspector_panel")
        .flex()
        .flex_col()
        .w(px(panel_width))
        .h_full()
        .bg(if is_popover {
            theme.popover_surface
        } else {
            theme.side_panel_surface
        })
        .when(is_popover, |el| {
            el.rounded(px(16.0)).shadow(theme.popover_shadows())
        })
        .when(!is_popover, |el| el.shadow(theme.side_panel_shadows()))
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

    // Header (drag grabber in Popover mode + node icon/ID + presentation toggle + close)
    root = root.child(render_header(
        client,
        theme,
        fonts,
        is_popover,
        callbacks,
    ));

    let Some(snapshot) = client.snapshot.as_ref() else {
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

    // Exact 0px-aligned horizontal hierarchy strip + `+ 追加` button (`26px` tall row)
    root = root.child(render_hierarchy_row(
        &snapshot.tree,
        client,
        ui_state,
        theme,
        fonts,
        hierarchy_scroll,
        callbacks,
    ));

    // Inline `+ 追加` drawer when expanded
    if ui_state.add_prop_menu_open
        && let Some(node) = client.selected_node()
    {
        root = root.child(render_add_property_drawer(node, theme, callbacks));
    }

    // Clean 10px immutable gap below fixed header/strip so scrolled cards never collide with chips
    root = root.child(div().h(px(10.0)).flex_shrink_0());

    // Scrollable property cards list (inner flex_col prevents Taffy from shrinking cards!)
    let mut cards_inner = div()
        .flex()
        .flex_col()
        .w_full()
        .px(px(12.0))
        .pb(px(16.0))
        .gap(px(10.0));

    if let Some(node) = client.selected_node() {
        // Layout axis toggle card (`縦並び` / `横並び`) on `vstack`/`hstack` containers
        if node.kind == "vstack" || node.kind == "hstack" {
            cards_inner = cards_inner.child(render_stack_axis_card(
                node,
                theme,
                motion,
                card_inner_w,
                callbacks,
            ));
        }

        let ordered = prioritized_props(node);
        if ordered.is_empty() {
            cards_inner = cards_inner.child(inspector_card(theme, false, |d| {
                d.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("プロパティなし"),
                )
            }));
        } else {
            for prop in &ordered {
                let focused = client.selected_property.as_deref() == Some(prop.name.as_str());
                cards_inner = cards_inner.child(render_property_card(
                    node,
                    prop,
                    &snapshot.tokens,
                    client,
                    ui_state,
                    theme,
                    fonts,
                    motion,
                    card_inner_w,
                    focused,
                    inputs,
                    callbacks,
                ));
            }
        }

        // Node-level AI Request card
        cards_inner = cards_inner.child(render_node_ai_card(
            node,
            theme,
            inputs,
            callbacks,
        ));
    } else {
        cards_inner = cards_inner.child(
            div()
                .w_full()
                .py(px(40.0))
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
        );
    }

    let cards_col = div()
        .id("fixir_inspector_scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .track_scroll(scroll_handle)
        .child(cards_inner);

    root.child(cards_col).into_any_element()
}

fn render_header(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    is_popover: bool,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut col = div().flex().flex_col().w_full().flex_shrink_0();

    if is_popover {
        let on_drag = Rc::clone(&callbacks.on_start_popover_drag);
        col = col.child(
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
                ),
        );
    }

    let on_drag_title = Rc::clone(&callbacks.on_start_popover_drag);
    let mut title_area = div()
        .id("inspector_header_title")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .flex_1()
        .min_w_0()
        .h(px(26.0))
        .overflow_hidden();

    if is_popover {
        title_area = title_area.cursor_grab().on_mouse_down(
            MouseButton::Left,
            move |ev, window, cx| {
                cx.stop_propagation();
                on_drag_title(ev.position, window, cx);
            },
        );
    }

    if let Some(node) = client.selected_node() {
        title_area = title_area
            .child(lucide_icon(
                Icon::for_node_kind(&node.kind),
                14.0,
                theme.text_secondary,
            ))
            .child(
                div()
                    .font_family(fonts.mono())
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .whitespace_nowrap()
                    .child(node.id.clone()),
            );
    } else {
        title_area = title_area.child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child("インスペクタ"),
        );
    }

    let on_toggle = Rc::clone(&callbacks.on_toggle_presentation);
    let on_close = Rc::clone(&callbacks.on_close);
    let toggle_icon = if is_popover {
        Icon::SidebarRight
    } else {
        Icon::FloatPanel
    };

    col.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .w_full()
            .px(px(14.0))
            .pt(px(if is_popover { 2.0 } else { 12.0 }))
            .pb(px(6.0))
            .child(title_area)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .flex_shrink_0()
                    .child(widgets::icon_circle_button(
                        "insp_toggle_pres",
                        toggle_icon,
                        26.0,
                        false,
                        true,
                        theme,
                        move |window, cx| on_toggle(window, cx),
                    ))
                    .child(widgets::icon_circle_button(
                        "insp_close",
                        Icon::CloseX,
                        26.0,
                        false,
                        true,
                        theme,
                        move |window, cx| on_close(window, cx),
                    )),
            ),
    )
    .into_any_element()
}

fn render_hierarchy_row(
    tree: &RenderNode,
    client: &StudioClientState,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    hierarchy_scroll: &ScrollHandle,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut flat = Vec::new();
    flatten_nodes(tree, &mut flat);

    let mut strip = div()
        .id("hierarchy_strip")
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .h(px(26.0))
        .gap(px(6.0))
        .overflow_x_scroll()
        .track_scroll(hierarchy_scroll);

    for node in &flat {
        let is_sel = client.selected_node_id.as_deref() == Some(node.id.as_str());
        let fg = if is_sel {
            theme.on_accent
        } else {
            theme.text_primary
        };
        let fill = if is_sel {
            theme.accent
        } else {
            theme.card_surface
        };
        let hover_fill = if is_sel {
            theme.accent_hover
        } else {
            theme.control_hover
        };
        let on_sel = Rc::clone(&callbacks.on_select_node);
        let nid = node.id.clone();

        strip = strip.child(
            div()
                .id(SharedString::from(format!("hier_chip:{}", node.id)))
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .gap(px(5.0))
                .h(px(26.0))
                .px(px(8.0))
                .rounded(px(8.0))
                .bg(fill)
                .when(is_sel, |el| el.shadow(theme.pill_shadows()))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_fill))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_sel(nid.clone(), window, cx);
                })
                .child(lucide_icon(Icon::for_node_kind(&node.kind), 11.5, fg))
                .child(
                    div()
                        .font_family(fonts.mono())
                        .text_size(px(11.0))
                        .font_weight(if is_sel {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(fg)
                        .whitespace_nowrap()
                        .child(node.id.clone()),
                ),
        );
    }

    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .w_full()
        .h(px(30.0))
        .px(px(14.0))
        .flex_shrink_0()
        .child(strip);

    if client.selected_node_id.is_some() {
        let on_add = Rc::clone(&callbacks.on_toggle_add_menu);
        row = row.child(widgets::pill_button(
            "add_prop_btn",
            "追加",
            Some(Icon::Plus),
            ui_state.add_prop_menu_open,
            true,
            true,
            Some(64.0),
            26.0,
            11.5,
            theme,
            move |window, cx| on_add(window, cx),
        ));
    }

    row.into_any_element()
}

fn render_add_property_drawer(
    node: &RenderNode,
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let existing: HashSet<&str> = node.props.iter().map(|p| p.name.as_str()).collect();
    let candidates: Vec<AddablePropSpec> = addable_props_for_kind(&node.kind)
        .into_iter()
        .filter(|spec| !existing.contains(spec.name))
        .collect();

    div()
        .w_full()
        .px(px(12.0))
        .pt(px(6.0))
        .flex_shrink_0()
        .child(inspector_card(theme, false, |card| {
            if candidates.is_empty() {
                card.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme.text_secondary)
                        .child("追加可能なプロパティなし"),
                )
            } else {
                let mut wrap = div().flex().flex_row().flex_wrap().gap(px(6.0));
                for spec in candidates {
                    let on_commit = Rc::clone(&callbacks.on_commit_ops);
                    let on_toggle = Rc::clone(&callbacks.on_toggle_add_menu);
                    let nid = node.id.clone();
                    let op = match spec.default_kind {
                        AddableDefault::Literal(lit) => RewriteOp::SetNodePropLiteral {
                            node_id: nid,
                            prop: spec.name.to_string(),
                            value: lit,
                        },
                        AddableDefault::Icon(icon_ref) => RewriteOp::SetNodePropIcon {
                            node_id: nid,
                            prop: spec.name.to_string(),
                            icon_ref: icon_ref.to_string(),
                        },
                    };
                    wrap = wrap.child(widgets::pill_button(
                        format!("add_prop:{}", spec.name),
                        spec.label,
                        Some(Icon::Plus),
                        false,
                        true,
                        true,
                        None,
                        25.0,
                        11.5,
                        theme,
                        move |window, cx| {
                            on_commit(vec![op.clone()], window, cx);
                            on_toggle(window, cx);
                        },
                    ));
                }
                card.child(wrap)
            }
        }))
        .into_any_element()
}

fn render_stack_axis_card(
    node: &RenderNode,
    theme: &ResolvedTheme,
    motion: &mut MotionStore,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let is_hstack = node.kind == "hstack";
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = node.id.clone();

    inspector_card(theme, false, |card| {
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
    elevated: bool,
    build: impl FnOnce(gpui::Div) -> gpui::Div,
) -> AnyElement {
    let base = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w_full()
        .p(px(12.0))
        .gap(px(10.0))
        .rounded(px(12.0))
        .bg(theme.card_surface)
        .shadow(theme.card_shadows(elevated))
        .overflow_hidden();
    build(base).into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_property_card(
    node: &RenderNode,
    prop: &ResolvedProp,
    tokens: &TokensSnapshot,
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    focused: bool,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let effective = client.effective_value(&node.id, prop);

    inspector_card(theme, focused, |mut card| {
        // Card header: title + provenance dot pill (+ Light/Dark & N箇所 for color tokens) + optional delete
        let mut left = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap(px(5.0))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .whitespace_nowrap()
                    .child(prop_display_title(&prop.name).to_string()),
            );

        match &prop.provenance {
            PropProvenance::Literal { .. } => {
                left = left.child(widgets::status_dot_pill(
                    theme.status_green,
                    "直接値",
                    false,
                    fonts.mono(),
                    theme,
                ));
            }
            PropProvenance::Token {
                category,
                token_name,
                ..
            } => {
                left = left.child(widgets::status_dot_pill(
                    theme.accent,
                    token_name.clone(),
                    true,
                    fonts.mono(),
                    theme,
                ));
                if category == "color" {
                    left = left.child(widgets::neutral_badge_pill(
                        if theme.is_dark { "Dark" } else { "Light" },
                        true,
                        theme,
                    ));
                }
                let count = client.token_usage_count(category, token_name);
                if count > 0 {
                    left = left.child(widgets::neutral_badge_pill(
                        format!("{count}箇所"),
                        false,
                        theme,
                    ));
                }
            }
            PropProvenance::Expression { .. } => {
                left = left.child(widgets::status_dot_pill(
                    theme.status_orange,
                    "式",
                    false,
                    fonts.mono(),
                    theme,
                ));
            }
        }

        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .w_full()
            .child(left);

        if can_remove_prop(&node.kind, &prop.name) {
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = node.id.clone();
            let pname = prop.name.clone();
            header = header.child(widgets::icon_circle_button(
                format!("del:{}:{}", node.id, prop.name),
                Icon::Trash,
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

        // Card body
        let body = match &prop.provenance {
            PropProvenance::Literal { .. } => render_literal_editor(
                node,
                prop,
                &effective,
                tokens,
                ui_state,
                theme,
                fonts,
                motion,
                card_inner_w,
                inputs,
                callbacks,
            ),
            PropProvenance::Token {
                category,
                token_name,
                ..
            } => render_token_editor(
                node,
                prop,
                &effective,
                category,
                token_name,
                tokens,
                client,
                ui_state,
                theme,
                fonts,
                motion,
                card_inner_w,
                inputs,
                callbacks,
            ),
            PropProvenance::Expression { source } => render_expression_editor(
                node,
                prop,
                source,
                theme,
                fonts,
                inputs,
                callbacks,
            ),
        };
        card.child(body)
    })
}

#[allow(clippy::too_many_arguments)]
fn render_literal_editor(
    node: &RenderNode,
    prop: &ResolvedProp,
    effective: &ResolvedPropValue,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    match prop.name.as_str() {
        "font" => render_font_editor(
            &node.id,
            &prop.name,
            effective,
            ui_state,
            theme,
            fonts,
            motion,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "weight" => render_weight_editor(
            &node.id,
            &prop.name,
            effective,
            theme,
            card_inner_w,
            callbacks,
        ),
        "bg" | "color" => render_literal_color_editor(
            &node.id,
            &prop.name,
            effective,
            tokens,
            ui_state,
            theme,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "icon" => render_icon_editor(&node.id, &prop.name, effective, theme, callbacks),
        "size" | "padding" | "gap" | "radius" | "width" | "height" => render_numeric_editor(
            &node.id,
            prop,
            effective,
            tokens,
            theme,
            fonts,
            card_inner_w,
            inputs,
            callbacks,
        ),
        "align" => render_keyword_pills(
            &node.id,
            &prop.name,
            effective,
            align_options(&node.kind),
            theme,
            callbacks,
        ),
        _ => match effective {
            ResolvedPropValue::String { .. } => {
                render_literal_string_editor(&node.id, &prop.name, theme, inputs, callbacks)
            }
            ResolvedPropValue::Number { .. } => render_numeric_editor(
                &node.id,
                prop,
                effective,
                tokens,
                theme,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ),
            ResolvedPropValue::Bool { value } => {
                let current = *value;
                let on_commit = Rc::clone(&callbacks.on_commit_ops);
                let nid = node.id.clone();
                let pname = prop.name.clone();
                widgets::segmented_control(
                    "bool_seg",
                    &format!("bool:{}:{}", node.id, prop.name),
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
                &node.id,
                &prop.name,
                effective,
                tokens,
                ui_state,
                theme,
                fonts,
                card_inner_w,
                inputs,
                callbacks,
            ),
            ResolvedPropValue::Icon { .. } => {
                render_icon_editor(&node.id, &prop.name, effective, theme, callbacks)
            }
            ResolvedPropValue::Keyword { value } => {
                let kw = fonts::normalize_keyword(value).to_string();
                render_keyword_pills(&node.id, &prop.name, effective, &[kw.as_str()], theme, callbacks)
            }
            ResolvedPropValue::Action { name }
            | ResolvedPropValue::StateBind {
                state_name: name, ..
            } => div()
                .font_family(fonts.mono())
                .text_size(px(12.0))
                .text_color(theme.text_primary)
                .child(name.clone())
                .into_any_element(),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn render_font_editor(
    node_id: &str,
    prop_name: &str,
    effective: &ResolvedPropValue,
    ui_state: &InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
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
    let key = format!("{node_id}:{prop_name}");
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();

    if let Some(preset_kw) = active_preset {
        let sel_idx = PRESETS
            .iter()
            .position(|(k, _)| *k == preset_kw)
            .unwrap_or(0);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = node_id.to_string();
        let pname = prop_name.to_string();
        col = col.child(widgets::segmented_control(
            "font_seg",
            &format!("font_seg:{key}"),
            &["System", "Rounded", "Serif", "Mono"],
            sel_idx,
            card_inner_w,
            30.0,
            11.5,
            false,
            SegmentStyle::Accent,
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
            let nid = node_id.to_string();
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
                11.5,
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

    // Custom font picker dropdown button + direct custom font text input
    let on_menu = Rc::clone(&callbacks.on_toggle_font_menu);
    let key_menu = key.clone();
    let btn_label = active_custom.as_deref().unwrap_or("カスタム").to_string();
    let input_key = format!("font_custom:{key}");

    let mut custom_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .w_full()
        .child(widgets::pill_button(
            format!("font_custom_menu:{key}"),
            btn_label,
            Some(Icon::ChevronUpDown),
            active_custom.is_some(),
            true,
            false,
            Some(94.0),
            28.0,
            11.5,
            theme,
            move |window, cx| on_menu(key_menu.clone(), window, cx),
        ));

    if let Some(entity) = inputs.entities.get(&input_key) {
        custom_row = custom_row.child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(28.0))
                .rounded(px(8.0))
                .bg(theme.recessed_fill)
                .flex()
                .items_center()
                .child(entity.clone()),
        );
    }
    col = col.child(custom_row);

    // Inline borderless curated + system font picker drawer
    if ui_state.font_menu_open_key.as_deref() == Some(key.as_str()) {
        let mut choices: Vec<String> = CURATED_CUSTOM_FONTS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        for f in fonts.sorted_public.iter().take(48) {
            if !choices.iter().any(|c| c.eq_ignore_ascii_case(f)) {
                choices.push(f.clone());
            }
        }

        let mut list = div()
            .id(SharedString::from(format!("font_drawer:{key}")))
            .flex()
            .flex_col()
            .gap(px(3.0))
            .w_full()
            .max_h(px(156.0))
            .p(px(6.0))
            .rounded(px(10.0))
            .bg(theme.recessed_fill)
            .overflow_y_scroll();

        for font_name in choices {
            let selected = active_custom.as_deref() == Some(font_name.as_str());
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let on_close_menu = Rc::clone(&callbacks.on_toggle_font_menu);
            let nid = node_id.to_string();
            let pname = prop_name.to_string();
            let fname = font_name.clone();
            let k_close = key.clone();

            list = list.child(widgets::pill_button(
                format!("font_pick:{key}:{font_name}"),
                font_name,
                selected.then_some(Icon::Check),
                selected,
                true,
                false,
                Some((card_inner_w - 14.0).max(120.0)),
                26.0,
                11.5,
                theme,
                move |window, cx| {
                    on_commit(
                        vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: pname.clone(),
                            value: LiteralValue::Str(fname.clone()),
                        }],
                        window,
                        cx,
                    );
                    on_close_menu(k_close.clone(), window, cx);
                },
            ));
        }
        col = col.child(list);
    }

    col.into_any_element()
}

fn render_weight_editor(
    node_id: &str,
    prop_name: &str,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    card_inner_w: f32,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let current = match effective {
        ResolvedPropValue::Keyword { value } => {
            FixirWeight::from_keyword(Some(value), FixirWeight::Regular)
        }
        _ => FixirWeight::Regular,
    };

    let mut steps: Vec<FixirWeight> = FixirWeight::PRIMARY_SIX.to_vec();
    if !steps.contains(&current) {
        steps.push(current);
    }
    let current_idx = steps.iter().position(|w| *w == current).unwrap_or(1);

    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let target = SliderTarget::Weight {
        node_id: node_id.to_string(),
        prop: prop_name.to_string(),
        steps: steps.clone(),
    };

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .w_full()
        .child(widgets::swiftui_slider(
            format!("weight_slider:{node_id}:{prop_name}"),
            card_inner_w,
            current_idx as f64,
            0.0,
            (steps.len() - 1) as f64,
            Some(steps.len()),
            theme,
            move |ev, bounds, window, cx| {
                on_drag(target.clone(), bounds, ev, window, cx);
            },
        ));

    // Compact 3x2 grid of instant weight pills
    let cols = 3;
    let gap = 6.0_f32;
    let cell_w = ((card_inner_w - gap * (cols - 1) as f32) / cols as f32)
        .floor()
        .max(48.0);
    for row_weights in steps.chunks(cols) {
        let mut row = div().flex().flex_row().gap(px(gap)).w_full();
        for &w in row_weights {
            let is_sel = w == current;
            let on_commit = Rc::clone(&callbacks.on_commit_ops);
            let nid = node_id.to_string();
            let pname = prop_name.to_string();
            row = row.child(widgets::pill_button(
                format!("w_pill:{node_id}:{}", w.keyword()),
                w.label(),
                None,
                is_sel,
                true,
                false,
                Some(cell_w),
                27.0,
                11.5,
                theme,
                move |window, cx| {
                    on_commit(
                        vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.clone(),
                            prop: pname.clone(),
                            value: LiteralValue::Keyword(w.keyword().to_string()),
                        }],
                        window,
                        cx,
                    );
                },
            ));
        }
        col = col.child(row);
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_numeric_editor(
    node_id: &str,
    prop: &ResolvedProp,
    effective: &ResolvedPropValue,
    tokens: &TokensSnapshot,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let (min_v, max_v) = slider_range(&prop.name);
    let current = match effective {
        ResolvedPropValue::Number { value } => *value,
        _ => 0.0,
    };
    let clamped = current.clamp(min_v, max_v);
    let key = format!("{node_id}:{}", prop.name);
    let num_box_w = 68.0_f32;
    let gap = 8.0_f32;
    let slider_w = (card_inner_w - num_box_w - gap).max(70.0);

    let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
    let target = SliderTarget::NodeNumber {
        node_id: node_id.to_string(),
        prop: prop.name.clone(),
        min: min_v,
        max: max_v,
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
        num_box = num_box.child(div().w(px(36.0)).child(entity.clone()));
    } else {
        num_box = num_box.child(
            div()
                .font_family(fonts.mono())
                .text_size(px(11.5))
                .text_color(theme.text_primary)
                .child(format_number(current)),
        );
    }
    num_box = num_box.child(
        div()
            .text_size(px(10.5))
            .text_color(theme.text_secondary)
            .child("pt"),
    );

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(7.0))
        .w_full()
        .child(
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
                    theme,
                    move |ev, bounds, window, cx| {
                        on_drag(target.clone(), bounds, ev, window, cx);
                    },
                ))
                .child(num_box),
        );

    if let Some(cat) = suggested_token_category(&prop.name, tokens) {
        col = col.child(render_token_picker_strip(
            node_id, &prop.name, cat, None, tokens, theme, fonts, callbacks,
        ));
    }

    col.into_any_element()
}

fn render_icon_editor(
    node_id: &str,
    prop_name: &str,
    effective: &ResolvedPropValue,
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let current = match effective {
        ResolvedPropValue::Icon { name } => name.as_str(),
        ResolvedPropValue::Keyword { value } => value
            .trim()
            .trim_start_matches(':')
            .strip_prefix("icon/")
            .unwrap_or(value.trim()),
        _ => "",
    };

    let mut grid = div().flex().flex_row().flex_wrap().gap(px(6.0)).w_full();
    for &name in ABSTRACT_ICON_NAMES {
        let Some(ic) = Icon::from_abstract_name(name) else {
            continue;
        };
        let selected = name.eq_ignore_ascii_case(current);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = node_id.to_string();
        let pname = prop_name.to_string();
        let ref_str = format!(":icon/{name}");
        grid = grid.child(widgets::icon_circle_button(
            format!("icon_pick:{node_id}:{name}"),
            ic,
            28.0,
            selected,
            true,
            theme,
            move |window, cx| {
                on_commit(
                    vec![RewriteOp::SetNodePropIcon {
                        node_id: nid.clone(),
                        prop: pname.clone(),
                        icon_ref: ref_str.clone(),
                    }],
                    window,
                    cx,
                );
            },
        ));
    }

    grid.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_literal_color_editor(
    node_id: &str,
    prop_name: &str,
    effective: &ResolvedPropValue,
    tokens: &TokensSnapshot,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut col = div().flex().flex_col().gap(px(8.0)).w_full();
    if !tokens.colors.is_empty() {
        col = col.child(render_token_picker_strip(
            node_id,
            prop_name,
            TokenCategory::Color,
            None,
            tokens,
            theme,
            fonts,
            callbacks,
        ));
    }
    let current_hex = extract_hex(effective, theme.is_dark)
        .unwrap_or("#2563EB")
        .to_string();
    let picker_key = format!("lit_color:{node_id}:{prop_name}");
    let target = ColorTarget::LiteralNodeProp {
        picker_key: picker_key.clone(),
        node_id: node_id.to_string(),
        prop: prop_name.to_string(),
    };
    col = col.child(render_inline_color_picker(
        &picker_key,
        "カスタム",
        &current_hex,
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
                .child(
                    div()
                        .font_family(fonts.mono())
                        .text_size(px(11.5))
                        .text_color(theme.text_badge)
                        .child(current_hex.to_string()),
                )
                .child(
                    div()
                        .w(px(17.0))
                        .h(px(17.0))
                        .rounded_full()
                        .bg(swatch_col)
                        .shadow(theme.knob_shadows()),
                ),
        );

    let mut col = div().flex().flex_col().gap(px(7.0)).w_full().child(trigger_row);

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
    prop: &ResolvedProp,
    effective: &ResolvedPropValue,
    category: &str,
    token_name: &str,
    tokens: &TokensSnapshot,
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    card_inner_w: f32,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let is_color = category == "color";
    let mode_key = format!("tok_mode:{}:{}", node.id, prop.name);
    let current_mode = *ui_state
        .token_modes
        .get(&mode_key)
        .unwrap_or(&TokenEditMode::EditToken);

    let labels: [&'static str; 3] = if is_color {
        ["テーマ色を変更", "この要素だけ変更", "AIに任せる"]
    } else {
        ["トークンを変更", "この要素だけ変更", "AIに任せる"]
    };

    let on_mode = Rc::clone(&callbacks.on_set_token_mode);
    let mk = mode_key.clone();

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(9.0))
        .w_full()
        .child(widgets::segmented_control(
            "tok_seg",
            &format!("tok_seg:{mode_key}"),
            &labels,
            current_mode.index(),
            card_inner_w,
            29.0,
            10.2,
            false,
            SegmentStyle::Elevated,
            theme,
            motion,
            move |idx, window, cx| {
                on_mode(mk.clone(), TokenEditMode::from_index(idx), window, cx);
            },
        ));

    match current_mode {
        TokenEditMode::EditToken => {
            if is_color {
                let pair = client
                    .effective_color_token(token_name)
                    .unwrap_or(ColorPair {
                        light: "#2563EB".to_string(),
                        dark: "#60A5FA".to_string(),
                    });
                let is_dark = theme.is_dark;
                let active_hex = if is_dark { &pair.dark } else { &pair.light };
                let other_hex = if is_dark { &pair.light } else { &pair.dark };
                let picker_key = format!("tok_color:{}:{}:{}", node.id, prop.name, token_name);
                let target = ColorTarget::TokenColor {
                    picker_key: picker_key.clone(),
                    token_name: token_name.to_string(),
                    is_dark,
                    other_hex: other_hex.clone(),
                };
                col = col
                    .child(render_inline_color_picker(
                        &picker_key,
                        if is_dark { "Dark" } else { "Light" },
                        active_hex,
                        target,
                        ui_state,
                        theme,
                        fonts,
                        card_inner_w,
                        inputs,
                        callbacks,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(color_pair_preview_pill(
                                "Light",
                                &pair.light,
                                !is_dark,
                                fonts,
                                theme,
                            ))
                            .child(color_pair_preview_pill(
                                "Dark",
                                &pair.dark,
                                is_dark,
                                fonts,
                                theme,
                            )),
                    );
            } else if let Some(cat) = parse_token_category(category) {
                let (min_v, max_v) = match cat {
                    TokenCategory::Space => (0.0, 64.0),
                    TokenCategory::Radius => (0.0, 40.0),
                    TokenCategory::Color => (0.0, 64.0),
                };
                let current_val = client
                    .effective_number_token(cat, token_name)
                    .or(match effective {
                        ResolvedPropValue::Number { value } => Some(*value),
                        _ => None,
                    })
                    .unwrap_or(12.0)
                    .clamp(min_v, max_v);

                let label_w = 46.0_f32;
                let gap = 8.0_f32;
                let slider_w = (card_inner_w - label_w - gap).max(70.0);
                let on_drag = Rc::clone(&callbacks.on_start_slider_drag);
                let target = SliderTarget::TokenNumber {
                    category: cat,
                    token_name: token_name.to_string(),
                    min: min_v,
                    max: max_v,
                };

                col = col.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(gap))
                        .w_full()
                        .child(widgets::swiftui_slider(
                            format!("tok_num:{}:{}:{}", node.id, prop.name, token_name),
                            slider_w,
                            current_val,
                            min_v,
                            max_v,
                            None,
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
        }
        TokenEditMode::DetachNode => {
            if let Some(cat) = parse_token_category(category) {
                col = col.child(render_token_picker_strip(
                    &node.id,
                    &prop.name,
                    cat,
                    Some(token_name),
                    tokens,
                    theme,
                    fonts,
                    callbacks,
                ));
            }
            if is_color {
                let current_hex = extract_hex(effective, theme.is_dark)
                    .unwrap_or("#2563EB")
                    .to_string();
                let picker_key = format!("detach_color:{}:{}", node.id, prop.name);
                let target = ColorTarget::LiteralNodeProp {
                    picker_key: picker_key.clone(),
                    node_id: node.id.clone(),
                    prop: prop.name.clone(),
                };
                col = col.child(render_inline_color_picker(
                    &picker_key,
                    "直接指定",
                    &current_hex,
                    target,
                    ui_state,
                    theme,
                    fonts,
                    card_inner_w,
                    inputs,
                    callbacks,
                ));
            } else {
                let (min_v, max_v) = slider_range(&prop.name);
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
                    node_id: node.id.clone(),
                    prop: prop.name.clone(),
                    min: min_v,
                    max: max_v,
                };
                col = col.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(gap))
                        .w_full()
                        .child(widgets::swiftui_slider(
                            format!("detach_num:{}:{}", node.id, prop.name),
                            slider_w,
                            current_val,
                            min_v,
                            max_v,
                            None,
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
        }
        TokenEditMode::AskAi => {
            col = col.child(render_prop_ai_row(
                &node.id,
                &prop.name,
                theme,
                inputs,
                callbacks,
            ));
        }
    }

    col.into_any_element()
}

fn render_expression_editor(
    node: &RenderNode,
    prop: &ResolvedProp,
    source: &str,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .w_full()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .w_full()
                .h(px(30.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .bg(theme.recessed_fill)
                .overflow_hidden()
                .child(lucide_icon(Icon::CodeAction, 13.0, theme.text_secondary))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(fonts.mono())
                        .text_size(px(11.5))
                        .text_color(theme.text_primary)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(source.to_string()),
                ),
        )
        .child(render_prop_ai_row(
            &node.id,
            &prop.name,
            theme,
            inputs,
            callbacks,
        ))
        .into_any_element()
}

fn render_prop_ai_row(
    node_id: &str,
    prop_name: &str,
    theme: &ResolvedTheme,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let key = format!("prop_ai:{node_id}:{prop_name}");
    let draft = inputs
        .drafts
        .get(&key)
        .map(String::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let can_send = !draft.is_empty();
    let on_send = Rc::clone(&callbacks.on_send_ai_request);
    let nid = node_id.to_string();
    let pname = prop_name.to_string();

    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .w_full();

    if let Some(entity) = inputs.entities.get(&key) {
        row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(28.0))
                .rounded(px(8.0))
                .bg(theme.recessed_fill)
                .flex()
                .items_center()
                .child(entity.clone()),
        );
    }

    row.child(widgets::pill_button(
        format!("prop_ai_send:{node_id}:{prop_name}"),
        "送信",
        None,
        can_send,
        can_send,
        false,
        Some(52.0),
        28.0,
        11.5,
        theme,
        move |window, cx| {
            on_send(nid.clone(), Some(pname.clone()), draft.clone(), window, cx);
        },
    ))
    .into_any_element()
}

fn render_node_ai_card(
    node: &RenderNode,
    theme: &ResolvedTheme,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let key = "node_ai".to_string();
    let draft = inputs
        .drafts
        .get(&key)
        .map(String::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let can_send = !draft.is_empty();
    let on_send = Rc::clone(&callbacks.on_send_ai_request);
    let nid = node.id.clone();

    inspector_card(theme, false, |card| {
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .w_full();
        if let Some(entity) = inputs.entities.get(&key) {
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(28.0))
                    .rounded(px(8.0))
                    .bg(theme.recessed_fill)
                    .flex()
                    .items_center()
                    .child(entity.clone()),
            );
        }
        row = row.child(widgets::pill_button(
            "node_ai_send",
            "送信",
            None,
            can_send,
            can_send,
            false,
            Some(52.0),
            28.0,
            11.5,
            theme,
            move |window, cx| {
                on_send(nid.clone(), None, draft.clone(), window, cx);
            },
        ));

        card.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(lucide_icon(Icon::Sparkles, 13.0, theme.text_secondary))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child("AIに依頼"),
                ),
        )
        .child(row)
    })
}

fn render_literal_string_editor(
    node_id: &str,
    prop_name: &str,
    theme: &ResolvedTheme,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let key = format!("str:{node_id}:{prop_name}");
    let draft = inputs
        .drafts
        .get(&key)
        .cloned()
        .unwrap_or_default();
    let on_commit = Rc::clone(&callbacks.on_commit_ops);
    let nid = node_id.to_string();
    let pname = prop_name.to_string();

    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .w_full();
    if let Some(entity) = inputs.entities.get(&key) {
        row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(28.0))
                .rounded(px(8.0))
                .bg(theme.recessed_fill)
                .flex()
                .items_center()
                .child(entity.clone()),
        );
    }
    row.child(widgets::pill_button(
        format!("str_apply:{node_id}:{prop_name}"),
        "適用",
        None,
        false,
        true,
        false,
        Some(52.0),
        28.0,
        11.5,
        theme,
        move |window, cx| {
            on_commit(
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: nid.clone(),
                    prop: pname.clone(),
                    value: LiteralValue::Str(draft.clone()),
                }],
                window,
                cx,
            );
        },
    ))
    .into_any_element()
}

fn render_keyword_pills(
    node_id: &str,
    prop_name: &str,
    effective: &ResolvedPropValue,
    options: &[&str],
    theme: &ResolvedTheme,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let current = match effective {
        ResolvedPropValue::Keyword { value } => fonts::normalize_keyword(value).to_string(),
        _ => options.first().copied().unwrap_or("center").to_string(),
    };
    let mut wrap = div().flex().flex_row().flex_wrap().gap(px(5.0)).w_full();
    for &opt in options {
        let is_sel = opt.eq_ignore_ascii_case(&current);
        let on_commit = Rc::clone(&callbacks.on_commit_ops);
        let nid = node_id.to_string();
        let pname = prop_name.to_string();
        let opt_s = opt.to_string();
        wrap = wrap.child(widgets::pill_button(
            format!("kw:{node_id}:{prop_name}:{opt}"),
            opt.to_string(),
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

#[allow(clippy::too_many_arguments)]
fn render_token_picker_strip(
    node_id: &str,
    prop_name: &str,
    category: TokenCategory,
    active_token: Option<&str>,
    tokens: &TokensSnapshot,
    theme: &ResolvedTheme,
    fonts: &FontCatalog,
    callbacks: &InspectorCallbacks,
) -> AnyElement {
    let mut row = div()
        .id(SharedString::from(format!("tok_strip:{node_id}:{prop_name}")))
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
                let hex = if theme.is_dark { &tok.dark } else { &tok.light };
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
                let nid = node_id.to_string();
                let pname = prop_name.to_string();
                let tref = format!(":color/{}", tok.name);

                row = row.child(
                    div()
                        .id(SharedString::from(format!(
                            "ctok:{node_id}:{prop_name}:{}",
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
                                .font_family(fonts.mono())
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
                let nid = node_id.to_string();
                let pname = prop_name.to_string();
                let tref = format!(":space/{}", tok.name);
                row = row.child(widgets::pill_button(
                    format!("stok:{node_id}:{prop_name}:{}", tok.name),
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
                let nid = node_id.to_string();
                let pname = prop_name.to_string();
                let tref = format!(":radius/{}", tok.name);
                row = row.child(widgets::pill_button(
                    format!("rtok:{node_id}:{prop_name}:{}", tok.name),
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

fn color_pair_preview_pill(
    label: &str,
    hex: &str,
    active: bool,
    fonts: &FontCatalog,
    theme: &ResolvedTheme,
) -> impl IntoElement {
    let swatch = theme::parse_hex_hsla(hex).unwrap_or(theme.text_secondary);
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(5.0))
        .h(px(21.0))
        .px(px(8.0))
        .rounded_full()
        .bg(if active {
            theme.control_hover
        } else {
            theme.badge_fill
        })
        .child(
            div()
                .w(px(9.0))
                .h(px(9.0))
                .rounded_full()
                .bg(swatch)
                .shadow(theme.pill_shadows()),
        )
        .child(
            div()
                .font_family(fonts.mono())
                .text_size(px(10.5))
                .text_color(if active {
                    theme.text_primary
                } else {
                    theme.text_badge
                })
                .whitespace_nowrap()
                .child(format!("{label} {hex}")),
        )
}

/// Collects desired text-input descriptors needed by the currently selected node in the Inspector,
/// so `StudioView` can keep GPUI `Entity<StudioTextInput>` instances up to date.
pub struct InspectorInputSpec {
    pub key: String,
    pub initial_value: String,
    pub placeholder: String,
    pub monospace: bool,
    pub align_right: bool,
    pub sync_from_external: bool,
}

pub fn collect_inspector_input_specs(
    client: &StudioClientState,
    ui_state: &InspectorUiState,
    is_dark: bool,
) -> Vec<InspectorInputSpec> {
    let mut specs = Vec::new();
    let Some(node) = client.selected_node() else {
        return specs;
    };

    specs.push(InspectorInputSpec {
        key: "node_ai".to_string(),
        initial_value: String::new(),
        placeholder: "変更内容を入力".to_string(),
        monospace: false,
        align_right: false,
        sync_from_external: false,
    });

    for prop in prioritized_props(node) {
        let effective = client.effective_value(&node.id, &prop);
        match &prop.provenance {
            PropProvenance::Literal { .. } => match prop.name.as_str() {
                "font" => {
                    let custom = match &effective {
                        ResolvedPropValue::String { value } => value.trim().to_string(),
                        _ => String::new(),
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("font_custom:{}:{}", node.id, prop.name),
                        initial_value: custom,
                        placeholder: "フォント名".to_string(),
                        monospace: false,
                        align_right: false,
                        sync_from_external: true,
                    });
                }
                "size" | "padding" | "gap" | "radius" | "width" | "height" => {
                    let val = match &effective {
                        ResolvedPropValue::Number { value } => format_number(*value),
                        _ => "0".to_string(),
                    };
                    specs.push(InspectorInputSpec {
                        key: format!("num:{}:{}", node.id, prop.name),
                        initial_value: val,
                        placeholder: "0".to_string(),
                        monospace: true,
                        align_right: true,
                        sync_from_external: true,
                    });
                }
                "bg" | "color" => {
                    let pk = format!("lit_color:{}:{}", node.id, prop.name);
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
                        });
                    }
                }
                _ => {
                    if let ResolvedPropValue::String { value } = &effective {
                        specs.push(InspectorInputSpec {
                            key: format!("str:{}:{}", node.id, prop.name),
                            initial_value: value.clone(),
                            placeholder: "テキスト".to_string(),
                            monospace: false,
                            align_right: false,
                            sync_from_external: true,
                        });
                    }
                }
            },
            PropProvenance::Token {
                category,
                token_name,
                ..
            } => {
                let mode_key = format!("tok_mode:{}:{}", node.id, prop.name);
                let mode = *ui_state
                    .token_modes
                    .get(&mode_key)
                    .unwrap_or(&TokenEditMode::EditToken);
                match mode {
                    TokenEditMode::EditToken if category == "color" => {
                        let pk = format!("tok_color:{}:{}:{}", node.id, prop.name, token_name);
                        if ui_state.expanded_color_pickers.contains(&pk) {
                            let hex = client
                                .effective_color_token(token_name)
                                .map(|p| if is_dark { p.dark } else { p.light })
                                .unwrap_or_else(|| "#2563EB".to_string());
                            specs.push(InspectorInputSpec {
                                key: format!("hex:{pk}"),
                                initial_value: hex,
                                placeholder: "#2563EB".to_string(),
                                monospace: true,
                                align_right: false,
                                sync_from_external: true,
                            });
                        }
                    }
                    TokenEditMode::DetachNode if category == "color" => {
                        let pk = format!("detach_color:{}:{}", node.id, prop.name);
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
                            });
                        }
                    }
                    TokenEditMode::AskAi => {
                        specs.push(InspectorInputSpec {
                            key: format!("prop_ai:{}:{}", node.id, prop.name),
                            initial_value: String::new(),
                            placeholder: "変更内容を入力".to_string(),
                            monospace: false,
                            align_right: false,
                            sync_from_external: false,
                        });
                    }
                    _ => {}
                }
            }
            PropProvenance::Expression { .. } => {
                specs.push(InspectorInputSpec {
                    key: format!("prop_ai:{}:{}", node.id, prop.name),
                    initial_value: String::new(),
                    placeholder: "AIへの変更依頼を入力".to_string(),
                    monospace: false,
                    align_right: false,
                    sync_from_external: false,
                });
            }
        }
    }

    specs
}

// MARK: - Metadata & Ordering Helpers

enum AddableDefault {
    Literal(LiteralValue),
    Icon(&'static str),
}

struct AddablePropSpec {
    name: &'static str,
    label: &'static str,
    default_kind: AddableDefault,
}

fn addable_props_for_kind(kind: &str) -> Vec<AddablePropSpec> {
    match kind {
        "text-field" => vec![
            AddablePropSpec { name: "font", label: "フォント", default_kind: AddableDefault::Literal(LiteralValue::Keyword("rounded".into())) },
            AddablePropSpec { name: "weight", label: "ウェイト", default_kind: AddableDefault::Literal(LiteralValue::Keyword("medium".into())) },
            AddablePropSpec { name: "size", label: "サイズ", default_kind: AddableDefault::Literal(LiteralValue::Int(16)) },
            AddablePropSpec { name: "color", label: "文字色", default_kind: AddableDefault::Literal(LiteralValue::Str("#0F172A".into())) },
            AddablePropSpec { name: "placeholder", label: "プレースホルダ", default_kind: AddableDefault::Literal(LiteralValue::Str("Type here".into())) },
            AddablePropSpec { name: "align", label: "テキスト揃え", default_kind: AddableDefault::Literal(LiteralValue::Keyword("leading".into())) },
            AddablePropSpec { name: "bg", label: "背景色", default_kind: AddableDefault::Literal(LiteralValue::Str("#FFFFFF".into())) },
            AddablePropSpec { name: "padding", label: "内側余白", default_kind: AddableDefault::Literal(LiteralValue::Int(12)) },
            AddablePropSpec { name: "radius", label: "角丸", default_kind: AddableDefault::Literal(LiteralValue::Int(12)) },
            AddablePropSpec { name: "width", label: "幅", default_kind: AddableDefault::Literal(LiteralValue::Int(240)) },
            AddablePropSpec { name: "height", label: "高さ", default_kind: AddableDefault::Literal(LiteralValue::Int(44)) },
        ],
        "text" => vec![
            AddablePropSpec { name: "font", label: "フォント", default_kind: AddableDefault::Literal(LiteralValue::Keyword("rounded".into())) },
            AddablePropSpec { name: "weight", label: "ウェイト", default_kind: AddableDefault::Literal(LiteralValue::Keyword("semibold".into())) },
            AddablePropSpec { name: "size", label: "サイズ", default_kind: AddableDefault::Literal(LiteralValue::Int(16)) },
            AddablePropSpec { name: "color", label: "文字色", default_kind: AddableDefault::Literal(LiteralValue::Str("#2563EB".into())) },
            AddablePropSpec { name: "icon", label: "アイコン", default_kind: AddableDefault::Icon(":icon/sparkles") },
            AddablePropSpec { name: "align", label: "テキスト揃え", default_kind: AddableDefault::Literal(LiteralValue::Keyword("center".into())) },
            AddablePropSpec { name: "bg", label: "背景色", default_kind: AddableDefault::Literal(LiteralValue::Str("#E2E8F0".into())) },
            AddablePropSpec { name: "padding", label: "内側余白", default_kind: AddableDefault::Literal(LiteralValue::Int(8)) },
            AddablePropSpec { name: "radius", label: "角丸", default_kind: AddableDefault::Literal(LiteralValue::Int(8)) },
        ],
        "button" => vec![
            AddablePropSpec { name: "icon", label: "アイコン", default_kind: AddableDefault::Icon(":icon/copy") },
            AddablePropSpec { name: "font", label: "フォント", default_kind: AddableDefault::Literal(LiteralValue::Keyword("rounded".into())) },
            AddablePropSpec { name: "weight", label: "ウェイト", default_kind: AddableDefault::Literal(LiteralValue::Keyword("semibold".into())) },
            AddablePropSpec { name: "size", label: "サイズ", default_kind: AddableDefault::Literal(LiteralValue::Int(16)) },
            AddablePropSpec { name: "color", label: "文字色", default_kind: AddableDefault::Literal(LiteralValue::Str("#FFFFFF".into())) },
            AddablePropSpec { name: "bg", label: "背景色", default_kind: AddableDefault::Literal(LiteralValue::Str("#2563EB".into())) },
            AddablePropSpec { name: "padding", label: "内側余白", default_kind: AddableDefault::Literal(LiteralValue::Int(12)) },
            AddablePropSpec { name: "radius", label: "角丸", default_kind: AddableDefault::Literal(LiteralValue::Int(12)) },
        ],
        "vstack" | "hstack" => vec![
            AddablePropSpec { name: "gap", label: "要素間隔", default_kind: AddableDefault::Literal(LiteralValue::Int(12)) },
            AddablePropSpec { name: "padding", label: "内側余白", default_kind: AddableDefault::Literal(LiteralValue::Int(16)) },
            AddablePropSpec { name: "align", label: "整列", default_kind: AddableDefault::Literal(LiteralValue::Keyword("center".into())) },
            AddablePropSpec { name: "bg", label: "背景色", default_kind: AddableDefault::Literal(LiteralValue::Str("#F1F5F9".into())) },
            AddablePropSpec { name: "radius", label: "角丸", default_kind: AddableDefault::Literal(LiteralValue::Int(12)) },
        ],
        "box" => vec![
            AddablePropSpec { name: "padding", label: "内側余白", default_kind: AddableDefault::Literal(LiteralValue::Int(12)) },
            AddablePropSpec { name: "align", label: "整列", default_kind: AddableDefault::Literal(LiteralValue::Keyword("center".into())) },
            AddablePropSpec { name: "bg", label: "背景色", default_kind: AddableDefault::Literal(LiteralValue::Str("#F1F5F9".into())) },
            AddablePropSpec { name: "radius", label: "角丸", default_kind: AddableDefault::Literal(LiteralValue::Int(12)) },
        ],
        _ => Vec::new(),
    }
}

pub fn prioritized_props(node: &RenderNode) -> Vec<ResolvedProp> {
    if !matches!(node.kind.as_str(), "text-field" | "text" | "button") {
        return node.props.clone();
    }
    const PRIORITY: [&str; 4] = ["font", "weight", "size", "color"];
    let mut out = Vec::with_capacity(node.props.len());
    for name in PRIORITY {
        if let Some(p) = node.props.iter().find(|p| p.name == name) {
            out.push(p.clone());
        }
    }
    for p in &node.props {
        if !PRIORITY.contains(&p.name.as_str()) {
            out.push(p.clone());
        }
    }
    out
}

pub fn flatten_nodes<'a>(node: &'a RenderNode, out: &mut Vec<&'a RenderNode>) {
    if !node.id.is_empty() && node.kind != "if" {
        out.push(node);
    }
    for child in &node.children {
        flatten_nodes(child, out);
    }
}

fn can_remove_prop(kind: &str, prop: &str) -> bool {
    if prop == "on-tap" {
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

fn prop_display_title(name: &str) -> &str {
    match name {
        "font" => "フォント",
        "weight" => "ウェイト",
        "size" => "サイズ",
        "color" => "文字色",
        "bg" => "背景色",
        "icon" => "アイコン",
        "padding" => "内側余白",
        "gap" => "要素間隔",
        "radius" => "角丸",
        "width" => "幅",
        "height" => "高さ",
        "align" => "整列",
        "placeholder" => "プレースホルダ",
        "bind" => "バインド",
        "label" => "ラベル",
        "value" => "テキスト",
        "on-tap" => "アクション",
        other => other,
    }
}

fn slider_range(prop_name: &str) -> (f64, f64) {
    match prop_name {
        "size" => (8.0, 72.0),
        "padding" | "gap" => (0.0, 64.0),
        "radius" => (0.0, 40.0),
        "width" | "height" => (0.0, 400.0),
        _ => (0.0, 100.0),
    }
}

fn align_options(kind: &str) -> &'static [&'static str] {
    match kind {
        "vstack" | "text" | "text-field" => &["leading", "center", "trailing"],
        "hstack" => &["top", "center", "bottom"],
        "box" => &[
            "center",
            "leading",
            "trailing",
            "top",
            "bottom",
            "top-leading",
            "top-trailing",
            "bottom-leading",
            "bottom-trailing",
        ],
        _ => &["center"],
    }
}

fn suggested_token_category(prop_name: &str, tokens: &TokensSnapshot) -> Option<TokenCategory> {
    match prop_name {
        "bg" | "color" if !tokens.colors.is_empty() => Some(TokenCategory::Color),
        "padding" | "gap" if !tokens.spaces.is_empty() => Some(TokenCategory::Space),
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

    #[test]
    fn expanded_color_picker_resyncs_on_external_change() {
        let mut state = InspectorUiState::default();
        let key = "lit_color:title:color";
        let blue_hsv = state.sync_color_picker_external(key, "#2563EB");
        let red_hsv = state.sync_color_picker_external(key, "#EF4444");
        assert!((red_hsv.0 - blue_hsv.0).abs() > 0.2);
    }
}
