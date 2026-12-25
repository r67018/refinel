use crate::backend::{LeftDrawerKind, StudioClientState};
use crate::fonts::FontCatalog;
use crate::icons::{Icon, catalog_icon, lucide_icon};
use crate::inspector::{self, InspectorCallbacks, InspectorInputs, InspectorUiState};
use crate::left_rail::build_studio_tooltip;
use crate::motion::MotionStore;
use crate::text_input::StudioTextInput;
use crate::theme::ResolvedTheme;
use gpui::{
    AnyElement, Entity, FontWeight, MouseButton, ScrollHandle, SharedString, Window, div,
    prelude::*, px,
};
use refinel_core::TokensSnapshot;
use refinel_server::EditTarget;
use std::rc::Rc;

pub const LEFT_DRAWER_WIDTH: f32 = 248.0;
pub const LEFT_EDITOR_DRAWER_WIDTH: f32 = 312.0;
pub const LEFT_DRAWER_PIN_MIN_CANVAS_AND_DRAWER_WIDTH: f32 = 620.0;
const MIN_CANVAS_WIDTH_FOR_DOCKED_DRAWER: f32 =
    LEFT_DRAWER_PIN_MIN_CANVAS_AND_DRAWER_WIDTH - LEFT_DRAWER_WIDTH;
pub const HOVER_PREVIEW_DWELL_MS: u64 = 180;

pub fn drawer_width_for(kind: LeftDrawerKind) -> f32 {
    if kind.is_editor() {
        LEFT_EDITOR_DRAWER_WIDTH
    } else {
        LEFT_DRAWER_WIDTH
    }
}

pub fn min_workspace_width_for_dock(kind: LeftDrawerKind) -> f32 {
    drawer_width_for(kind) + MIN_CANVAS_WIDTH_FOR_DOCKED_DRAWER
}

#[derive(Debug, Default)]
pub struct HoverPreviewDwell {
    pending: Option<(DrawerRowKey, std::time::Instant)>,
}

impl HoverPreviewDwell {
    pub fn schedule(&mut self, row: DrawerRowKey, now: std::time::Instant) {
        self.pending = Some((
            row,
            now + std::time::Duration::from_millis(HOVER_PREVIEW_DWELL_MS),
        ));
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn is_pending_for(&self, row: &DrawerRowKey) -> bool {
        self.pending.as_ref().is_some_and(|(r, _)| r == row)
    }

    pub fn poll_ready(&mut self, now: std::time::Instant) -> Option<DrawerRowKey> {
        let ready = self
            .pending
            .as_ref()
            .is_some_and(|(_, deadline)| now >= *deadline);
        if ready {
            self.pending.take().map(|(row, _)| row)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerSection {
    ScreenPrevious,
    ScreenNext,
    ScreenAll,
    ComponentUsed,
    ComponentAll,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawerRowKey {
    pub section: DrawerSection,
    pub target: EditTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenDrawerItem {
    pub name: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenDrawerSections {
    pub previous: Vec<ScreenDrawerItem>,
    pub next: Vec<ScreenDrawerItem>,
    pub all: Vec<ScreenDrawerItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentDrawerItem {
    pub name: String,
    pub used_screen_count: usize,
    pub is_active: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComponentDrawerSections {
    pub used_in_active_screen: Vec<ComponentDrawerItem>,
    pub all: Vec<ComponentDrawerItem>,
}

fn matches_query_terms(
    query_lower: &str,
    primary: &str,
    heading: Option<&str>,
    texts: &[String],
) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if primary.to_ascii_lowercase().contains(query_lower) {
        return true;
    }
    if let Some(h) = heading
        && h.to_lowercase().contains(query_lower)
    {
        return true;
    }
    texts
        .iter()
        .any(|text| text.to_lowercase().contains(query_lower))
}

/// Builds the flat screen list separated into:
/// - `previous` (遷移元): screens that navigate/replace into `active_screen`
/// - `next` (遷移先): screens that `active_screen` navigates/replaces to
/// - `all` (すべて): all screens in deterministic declaration order, filtered by screen name
///   or any visible static text inside the screen.
pub fn build_screen_drawer_sections(
    tokens: &TokensSnapshot,
    active_screen: Option<&str>,
    query: &str,
) -> ScreenDrawerSections {
    let q = query.trim().to_lowercase();
    let mut sections = ScreenDrawerSections::default();

    if tokens.screen_summaries.is_empty() {
        for name in &tokens.screens {
            if q.is_empty() || name.to_lowercase().contains(&q) {
                sections.all.push(ScreenDrawerItem {
                    name: name.clone(),
                    is_active: active_screen == Some(name.as_str()),
                });
            }
        }
        return sections;
    }

    if q.is_empty()
        && let Some(active_name) = active_screen
        && let Some(active_summary) = tokens
            .screen_summaries
            .iter()
            .find(|s| s.name == active_name)
    {
        let prev_names: Vec<&str> = active_summary
            .navigated_from
            .iter()
            .map(String::as_str)
            .filter(|name| *name != active_name)
            .collect();
        let next_names: Vec<&str> = active_summary
            .navigates_to
            .iter()
            .map(String::as_str)
            .filter(|name| *name != active_name)
            .collect();

        for summary in &tokens.screen_summaries {
            if prev_names.contains(&summary.name.as_str()) {
                sections.previous.push(ScreenDrawerItem {
                    name: summary.name.clone(),
                    is_active: false,
                });
            }
            if next_names.contains(&summary.name.as_str()) {
                sections.next.push(ScreenDrawerItem {
                    name: summary.name.clone(),
                    is_active: false,
                });
            }
        }
    }

    for summary in &tokens.screen_summaries {
        if matches_query_terms(
            &q,
            &summary.name,
            summary.primary_heading.as_deref(),
            &summary.searchable_texts,
        ) {
            sections.all.push(ScreenDrawerItem {
                name: summary.name.clone(),
                is_active: active_screen == Some(summary.name.as_str()),
            });
        }
    }

    sections
}

/// Builds the 2-section flat component list:
/// - Upper section (`used_in_active_screen`): components instantiated on the currently active app
///   screen, hidden while searching.
/// - Lower section (`all`): all declared components in declaration order with screen usage counts.
pub fn build_component_drawer_sections(
    tokens: &TokensSnapshot,
    active_app_screen: Option<&str>,
    active_component: Option<&str>,
    query: &str,
) -> ComponentDrawerSections {
    let q = query.trim().to_lowercase();
    let mut sections = ComponentDrawerSections::default();

    if q.is_empty()
        && let Some(screen_name) = active_app_screen
    {
        let screen_used_order: Vec<&str> = tokens
            .screen_summaries
            .iter()
            .find(|s| s.name == screen_name)
            .map(|s| s.used_components.iter().map(String::as_str).collect())
            .unwrap_or_default();

        for comp in &tokens.components {
            let used_here = comp.used_in_screens.iter().any(|s| s == screen_name)
                || screen_used_order.contains(&comp.name.as_str());
            if used_here {
                sections.used_in_active_screen.push(ComponentDrawerItem {
                    name: comp.name.clone(),
                    used_screen_count: comp.used_in_screens.len(),
                    is_active: active_component == Some(comp.name.as_str()),
                });
            }
        }
    }

    for comp in &tokens.components {
        if matches_query_terms(&q, &comp.name, None, &comp.searchable_texts) {
            sections.all.push(ComponentDrawerItem {
                name: comp.name.clone(),
                used_screen_count: comp.used_in_screens.len(),
                is_active: active_component == Some(comp.name.as_str()),
            });
        }
    }

    sections
}

/// Returns the ordered list of visible drawer rows for keyboard `↑` / `↓` stepping.
pub fn ordered_drawer_rows(
    kind: LeftDrawerKind,
    tokens: &TokensSnapshot,
    active_app_screen: Option<&str>,
    active_component: Option<&str>,
    query: &str,
) -> Vec<DrawerRowKey> {
    let mut out = Vec::new();
    match kind {
        LeftDrawerKind::None
        | LeftDrawerKind::Styles
        | LeftDrawerKind::Theme
        | LeftDrawerKind::Assets => {}
        LeftDrawerKind::Screens => {
            let secs = build_screen_drawer_sections(tokens, active_app_screen, query);
            for item in &secs.previous {
                out.push(DrawerRowKey {
                    section: DrawerSection::ScreenPrevious,
                    target: EditTarget::Screen {
                        name: item.name.clone(),
                    },
                });
            }
            for item in &secs.next {
                out.push(DrawerRowKey {
                    section: DrawerSection::ScreenNext,
                    target: EditTarget::Screen {
                        name: item.name.clone(),
                    },
                });
            }
            for item in &secs.all {
                out.push(DrawerRowKey {
                    section: DrawerSection::ScreenAll,
                    target: EditTarget::Screen {
                        name: item.name.clone(),
                    },
                });
            }
        }
        LeftDrawerKind::Components => {
            let secs =
                build_component_drawer_sections(tokens, active_app_screen, active_component, query);
            for item in &secs.used_in_active_screen {
                out.push(DrawerRowKey {
                    section: DrawerSection::ComponentUsed,
                    target: EditTarget::Component {
                        name: item.name.clone(),
                    },
                });
            }
            for item in &secs.all {
                out.push(DrawerRowKey {
                    section: DrawerSection::ComponentAll,
                    target: EditTarget::Component {
                        name: item.name.clone(),
                    },
                });
            }
        }
    }
    out
}

pub struct LeftDrawerCallbacks {
    pub on_hover_row: Rc<dyn Fn(DrawerRowKey, &mut Window, &mut gpui::App)>,
    pub on_leave_drawer: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_confirm_row: Rc<dyn Fn(DrawerRowKey, &mut Window, &mut gpui::App)>,
    pub on_toggle_pin: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_clear_search: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_toggle_new_component: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_submit_new_component: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    pub on_key_nav: Rc<dyn Fn(i32, &mut Window, &mut gpui::App)>,
}

#[allow(clippy::too_many_arguments)]
pub fn render_left_drawer(
    kind: LeftDrawerKind,
    client: &StudioClientState,
    theme: &ResolvedTheme,
    is_docked: bool,
    can_pin: bool,
    hovered_row: Option<&DrawerRowKey>,
    confirmed_row: Option<&DrawerRowKey>,
    search_input: &Entity<StudioTextInput>,
    search_query: &str,
    new_component_open: bool,
    new_component_input: &Entity<StudioTextInput>,
    new_component_draft: &str,
    scroll_handle: &ScrollHandle,
    callbacks: &LeftDrawerCallbacks,
) -> AnyElement {
    let mut surface = if is_docked {
        theme.side_panel_surface
    } else {
        theme.popover_surface
    };
    surface.a = 1.0;

    let title = kind.title();

    let mut header = div()
        .w_full()
        .flex_shrink_0()
        .px(px(12.0))
        .pt(px(10.0))
        .pb(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title),
        );

    let mut header_actions = div().flex().flex_row().items_center().gap(px(4.0));
    if kind == LeftDrawerKind::Components {
        let on_toggle_new = Rc::clone(&callbacks.on_toggle_new_component);
        header_actions = header_actions.child(small_icon_btn(
            "drawer_add_component_btn",
            "新規部品を作成",
            lucide_icon(
                Icon::Plus,
                13.0,
                if new_component_open {
                    theme.on_accent
                } else {
                    theme.text_secondary
                },
            )
            .into_any_element(),
            new_component_open,
            theme,
            move |w, cx| on_toggle_new(w, cx),
        ));
    }
    if can_pin {
        let on_pin = Rc::clone(&callbacks.on_toggle_pin);
        let pinned = client.left_drawer_pinned;
        header_actions = header_actions.child(small_icon_btn(
            "drawer_pin_btn",
            if pinned {
                "ピン留め解除"
            } else {
                "ピン留め"
            },
            catalog_icon(
                if pinned { "pin" } else { "pin-off" },
                12.5,
                if pinned {
                    theme.on_accent
                } else {
                    theme.text_secondary
                },
            )
            .into_any_element(),
            pinned,
            theme,
            move |w, cx| on_pin(w, cx),
        ));
    }
    let on_close = Rc::clone(&callbacks.on_close);
    header_actions = header_actions.child(small_icon_btn(
        "drawer_close_btn",
        "閉じる",
        lucide_icon(Icon::CloseX, 12.5, theme.text_secondary).into_any_element(),
        false,
        theme,
        move |w, cx| on_close(w, cx),
    ));
    header = header.child(header_actions);

    // Search field (borderless soft fill)
    let mut search_bar = div()
        .w_full()
        .flex_shrink_0()
        .px(px(10.0))
        .pb(px(8.0))
        .child({
            let mut inner = div()
                .w_full()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(9.0))
                .bg(theme.control_fill)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(lucide_icon(Icon::Search, 12.5, theme.text_tertiary))
                .child(div().flex_1().min_w_0().child(search_input.clone()));
            if !search_query.is_empty() {
                let on_clear = Rc::clone(&callbacks.on_clear_search);
                inner = inner.child(
                    div()
                        .id("drawer_search_clear")
                        .w(px(18.0))
                        .h(px(18.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.control_hover))
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            cx.stop_propagation();
                            on_clear(w, cx);
                        })
                        .child(lucide_icon(Icon::CloseX, 10.5, theme.text_secondary)),
                );
            }
            inner
        });

    if kind == LeftDrawerKind::Components && new_component_open {
        let on_submit = Rc::clone(&callbacks.on_submit_new_component);
        let can_create = !new_component_draft.trim().is_empty();
        search_bar = search_bar.child(
            div()
                .w_full()
                .pt(px(6.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(9.0))
                        .bg(theme.control_fill)
                        .child(new_component_input.clone()),
                )
                .child(
                    div()
                        .id("drawer_create_component_submit")
                        .h(px(28.0))
                        .px(px(10.0))
                        .rounded(px(8.0))
                        .bg(if can_create {
                            theme.accent
                        } else {
                            theme.control_fill
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(can_create, |el| {
                            el.cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    cx.stop_propagation();
                                    on_submit(w, cx);
                                })
                        })
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if can_create {
                                    theme.on_accent
                                } else {
                                    theme.text_tertiary
                                })
                                .child("作成"),
                        ),
                ),
        );
    }

    let active_app_screen = client.active_app_screen_name();
    let active_component = client.active_component_name();

    let mut list = div()
        .id("refinel_left_drawer_list")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .track_scroll(scroll_handle)
        .px(px(8.0))
        .pb(px(12.0))
        .flex()
        .flex_col()
        .gap(px(10.0));

    if let Some(snap) = client.snapshot.as_ref() {
        match kind {
            LeftDrawerKind::Screens => {
                let sections =
                    build_screen_drawer_sections(&snap.tokens, active_app_screen, search_query);
                if !sections.previous.is_empty() {
                    let mut sec = div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(section_header("遷移元", theme));
                    for (idx, item) in sections.previous.iter().enumerate() {
                        let row_key = DrawerRowKey {
                            section: DrawerSection::ScreenPrevious,
                            target: EditTarget::Screen {
                                name: item.name.clone(),
                            },
                        };
                        let is_hovered = hovered_row == Some(&row_key);
                        sec = sec.child(render_screen_row(
                            format!("drawer_screen_prev_{idx}_{}", item.name),
                            row_key,
                            item,
                            is_hovered,
                            theme,
                            &callbacks.on_hover_row,
                            &callbacks.on_confirm_row,
                        ));
                    }
                    list = list.child(sec);
                }

                if !sections.next.is_empty() {
                    let mut sec = div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(section_header("遷移先", theme));
                    for (idx, item) in sections.next.iter().enumerate() {
                        let row_key = DrawerRowKey {
                            section: DrawerSection::ScreenNext,
                            target: EditTarget::Screen {
                                name: item.name.clone(),
                            },
                        };
                        let is_hovered = hovered_row == Some(&row_key);
                        sec = sec.child(render_screen_row(
                            format!("drawer_screen_next_{idx}_{}", item.name),
                            row_key,
                            item,
                            is_hovered,
                            theme,
                            &callbacks.on_hover_row,
                            &callbacks.on_confirm_row,
                        ));
                    }
                    list = list.child(sec);
                }

                let mut all_sec = div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(section_header("すべて", theme));
                if sections.all.is_empty() {
                    all_sec = all_sec.child(empty_list_label("該当する画面がありません", theme));
                } else {
                    for (idx, item) in sections.all.iter().enumerate() {
                        let row_key = DrawerRowKey {
                            section: DrawerSection::ScreenAll,
                            target: EditTarget::Screen {
                                name: item.name.clone(),
                            },
                        };
                        let is_hovered = hovered_row == Some(&row_key);
                        all_sec = all_sec.child(render_screen_row(
                            format!("drawer_screen_all_{idx}_{}", item.name),
                            row_key,
                            item,
                            is_hovered,
                            theme,
                            &callbacks.on_hover_row,
                            &callbacks.on_confirm_row,
                        ));
                    }
                }
                list = list.child(all_sec);
            }
            LeftDrawerKind::Components => {
                let sections = build_component_drawer_sections(
                    &snap.tokens,
                    active_app_screen,
                    active_component,
                    search_query,
                );
                let active_in_used_section = active_component.is_some_and(|name| {
                    confirmed_row.is_some_and(|row| {
                        row.section == DrawerSection::ComponentUsed
                            && row.target
                                == EditTarget::Component {
                                    name: name.to_string(),
                                }
                    }) && sections
                        .used_in_active_screen
                        .iter()
                        .any(|item| item.name == name)
                });

                if !sections.used_in_active_screen.is_empty() {
                    let mut sec = div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(section_header("この画面で使用中", theme));
                    for (idx, item) in sections.used_in_active_screen.iter().enumerate() {
                        let row_key = DrawerRowKey {
                            section: DrawerSection::ComponentUsed,
                            target: EditTarget::Component {
                                name: item.name.clone(),
                            },
                        };
                        let is_hovered = hovered_row == Some(&row_key);
                        let is_active = item.is_active && active_in_used_section;
                        sec = sec.child(render_component_row(
                            format!("drawer_comp_used_{idx}_{}", item.name),
                            row_key,
                            item,
                            is_active,
                            is_hovered,
                            theme,
                            &callbacks.on_hover_row,
                            &callbacks.on_confirm_row,
                        ));
                    }
                    list = list.child(sec);
                }

                let mut all_sec = div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(section_header("すべての部品", theme));
                if sections.all.is_empty() {
                    let msg = if search_query.trim().is_empty() {
                        "まだ部品がありません"
                    } else {
                        "該当する部品がありません"
                    };
                    all_sec = all_sec.child(empty_list_label(msg, theme));
                } else {
                    for (idx, item) in sections.all.iter().enumerate() {
                        let row_key = DrawerRowKey {
                            section: DrawerSection::ComponentAll,
                            target: EditTarget::Component {
                                name: item.name.clone(),
                            },
                        };
                        let is_hovered = hovered_row == Some(&row_key);
                        let is_active = item.is_active && !active_in_used_section;
                        all_sec = all_sec.child(render_component_row(
                            format!("drawer_comp_all_{idx}_{}", item.name),
                            row_key,
                            item,
                            is_active,
                            is_hovered,
                            theme,
                            &callbacks.on_hover_row,
                            &callbacks.on_confirm_row,
                        ));
                    }
                }
                list = list.child(all_sec);
            }
            LeftDrawerKind::None
            | LeftDrawerKind::Styles
            | LeftDrawerKind::Theme
            | LeftDrawerKind::Assets => {}
        }
    }

    let on_leave = Rc::clone(&callbacks.on_leave_drawer);
    let on_key_nav = Rc::clone(&callbacks.on_key_nav);
    let mut drawer = div()
        .id("refinel_left_drawer")
        .w(px(LEFT_DRAWER_WIDTH))
        .h_full()
        .flex_shrink_0()
        .bg(surface)
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_hover(move |hovered, window, cx| {
            if !*hovered {
                on_leave(window, cx);
            }
        })
        .capture_key_down(move |ev, window, cx| {
            if ev.keystroke.modifiers.control
                || ev.keystroke.modifiers.platform
                || ev.keystroke.modifiers.alt
            {
                return;
            }
            match ev.keystroke.key.as_str() {
                "up" => {
                    cx.stop_propagation();
                    on_key_nav(-1, window, cx);
                }
                "down" => {
                    cx.stop_propagation();
                    on_key_nav(1, window, cx);
                }
                _ => {}
            }
        })
        .child(header)
        .child(search_bar)
        .child(list);

    if !is_docked {
        drawer = drawer.rounded(px(14.0)).shadow(theme.popover_shadows());
    } else {
        drawer = drawer.shadow(theme.side_panel_shadows());
    }

    drawer.into_any_element()
}

/// Renders a project-level resource editor drawer (`Styles` / `Theme` / `Assets`) anchored beside
/// the left tool rail.
#[allow(clippy::too_many_arguments)]
pub fn render_left_editor_drawer(
    kind: LeftDrawerKind,
    client: &StudioClientState,
    ui_state: &mut InspectorUiState,
    theme: &ResolvedTheme,
    preview_is_dark: bool,
    fonts: &FontCatalog,
    motion: &mut MotionStore,
    is_docked: bool,
    scroll_handle: &ScrollHandle,
    inputs: &InspectorInputs<'_>,
    callbacks: &InspectorCallbacks,
    on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
) -> AnyElement {
    let mut surface = if is_docked {
        theme.side_panel_surface
    } else {
        theme.popover_surface
    };
    surface.a = 1.0;

    let drawer_w = drawer_width_for(kind);
    let header = div()
        .w_full()
        .flex_shrink_0()
        .px(px(12.0))
        .pt(px(10.0))
        .pb(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(kind.title()),
        )
        .child(small_icon_btn(
            "drawer_close_btn",
            "閉じる",
            lucide_icon(Icon::CloseX, 12.5, theme.text_secondary).into_any_element(),
            false,
            theme,
            move |w, cx| on_close(w, cx),
        ));

    let content = inspector::render_resource_editor(
        kind,
        client,
        ui_state,
        theme,
        preview_is_dark,
        fonts,
        motion,
        drawer_w,
        inputs,
        callbacks,
    );

    let body: AnyElement = if client.snapshot.is_some() {
        let cards_inner = div()
            .flex()
            .flex_col()
            .w(px(drawer_w))
            .px(px(12.0))
            .pt(px(4.0))
            .pb(px(16.0))
            .gap(px(10.0))
            .child(content);
        div()
            .id("refinel_left_drawer_editor_scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(scroll_handle)
            .child(cards_inner)
            .into_any_element()
    } else {
        content
    };

    let mut drawer = div()
        .id("refinel_left_drawer")
        .w(px(drawer_w))
        .h_full()
        .flex_shrink_0()
        .bg(surface)
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(header)
        .child(body);

    if !is_docked {
        drawer = drawer.rounded(px(14.0)).shadow(theme.popover_shadows());
    } else {
        drawer = drawer.shadow(theme.side_panel_shadows());
    }

    drawer.into_any_element()
}

fn section_header(label: &'static str, theme: &ResolvedTheme) -> AnyElement {
    div()
        .px(px(8.0))
        .pb(px(3.0))
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_tertiary)
        .child(label)
        .into_any_element()
}

fn empty_list_label(label: &'static str, theme: &ResolvedTheme) -> AnyElement {
    div()
        .px(px(10.0))
        .py(px(8.0))
        .text_size(px(12.0))
        .text_color(theme.text_tertiary)
        .child(label)
        .into_any_element()
}

fn small_icon_btn(
    id: &'static str,
    tooltip_label: &'static str,
    icon_el: AnyElement,
    active: bool,
    theme: &ResolvedTheme,
    on_click: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let bg = if active {
        theme.accent
    } else {
        gpui::transparent_black()
    };
    let hover_bg = if active {
        theme.accent
    } else {
        theme.control_fill
    };
    div()
        .id(SharedString::from(id))
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px(7.0))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .tooltip(build_studio_tooltip(tooltip_label, theme))
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_click(w, cx);
        })
        .child(icon_el)
        .into_any_element()
}

fn render_screen_row(
    id: String,
    row_key: DrawerRowKey,
    item: &ScreenDrawerItem,
    is_hovered: bool,
    theme: &ResolvedTheme,
    on_hover: &Rc<dyn Fn(DrawerRowKey, &mut Window, &mut gpui::App)>,
    on_confirm: &Rc<dyn Fn(DrawerRowKey, &mut Window, &mut gpui::App)>,
) -> AnyElement {
    let hover_key = row_key.clone();
    let confirm_key = row_key;
    let on_hover = Rc::clone(on_hover);
    let on_confirm = Rc::clone(on_confirm);

    let bg = if item.is_active {
        theme.accent.opacity(0.16)
    } else if is_hovered {
        theme.control_hover
    } else {
        gpui::transparent_black()
    };
    let hover_bg = if item.is_active {
        theme.accent.opacity(0.22)
    } else {
        theme.control_hover
    };
    let icon_color = if item.is_active {
        theme.accent
    } else {
        theme.text_secondary
    };
    let primary_color = if item.is_active {
        theme.accent
    } else {
        theme.text_primary
    };

    div()
        .id(SharedString::from(id))
        .w_full()
        .h(px(30.0))
        .px(px(8.0))
        .rounded(px(8.0))
        .bg(bg)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_hover(move |hovered, window, cx| {
            if *hovered {
                on_hover(hover_key.clone(), window, cx);
            }
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_confirm(confirm_key.clone(), window, cx);
        })
        .child(catalog_icon("smartphone", 12.5, icon_color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.0))
                .font_weight(if item.is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(primary_color)
                .child(item.name.clone()),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_component_row(
    id: String,
    row_key: DrawerRowKey,
    item: &ComponentDrawerItem,
    is_active: bool,
    is_hovered: bool,
    theme: &ResolvedTheme,
    on_hover: &Rc<dyn Fn(DrawerRowKey, &mut Window, &mut gpui::App)>,
    on_confirm: &Rc<dyn Fn(DrawerRowKey, &mut Window, &mut gpui::App)>,
) -> AnyElement {
    let hover_key = row_key.clone();
    let confirm_key = row_key;
    let on_hover = Rc::clone(on_hover);
    let on_confirm = Rc::clone(on_confirm);

    let bg = if is_active {
        theme.accent.opacity(0.16)
    } else if is_hovered {
        theme.control_hover
    } else {
        gpui::transparent_black()
    };
    let hover_bg = if is_active {
        theme.accent.opacity(0.22)
    } else {
        theme.control_hover
    };
    let icon_color = if is_active {
        theme.accent
    } else {
        theme.text_secondary
    };
    let primary_color = if is_active {
        theme.accent
    } else {
        theme.text_primary
    };
    let badge_text = if item.used_screen_count == 0 {
        "未使用".to_string()
    } else {
        format!("{}画面", item.used_screen_count)
    };
    let badge_color = if item.used_screen_count == 0 {
        theme.text_tertiary
    } else if is_active {
        theme.accent
    } else {
        theme.text_secondary
    };

    div()
        .id(SharedString::from(id))
        .w_full()
        .h(px(30.0))
        .px(px(8.0))
        .rounded(px(8.0))
        .bg(bg)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_hover(move |hovered, window, cx| {
            if *hovered {
                on_hover(hover_key.clone(), window, cx);
            }
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            on_confirm(confirm_key.clone(), window, cx);
        })
        .child(catalog_icon("component", 12.5, icon_color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.0))
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(primary_color)
                .child(item.name.clone()),
        )
        .child(
            div()
                .flex_shrink_0()
                .px(px(6.0))
                .py(px(1.5))
                .rounded(px(6.0))
                .bg(theme.control_fill)
                .text_size(px(10.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(badge_color)
                .child(badge_text),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use refinel_core::{Runtime, parse_app};
    use refinel_server::ServerMessage;

    fn notes_runtime() -> Runtime {
        let app = parse_app(include_str!("../../../examples/notes.rfl")).expect("parse notes.rfl");
        Runtime::new(app).expect("runtime")
    }

    #[test]
    fn screen_drawer_splits_previous_and_next_and_supports_reverse_text_search() {
        let rt = notes_runtime();
        let snap = rt.snapshot();

        // From Detail: previous = [Home], next = [Home, Settings]
        let detail_secs = build_screen_drawer_sections(&snap.tokens, Some("Detail"), "");
        let prev_names: Vec<&str> = detail_secs
            .previous
            .iter()
            .map(|i| i.name.as_str())
            .collect();
        let next_names: Vec<&str> = detail_secs.next.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(prev_names, vec!["Home"]);
        assert_eq!(next_names, vec!["Home", "Settings"]);
        assert_eq!(detail_secs.all.len(), 3);
        assert!(detail_secs.all[1].is_active);

        // From Settings: previous = [Home, Detail], next = [Home]
        let settings_secs = build_screen_drawer_sections(&snap.tokens, Some("Settings"), "");
        assert_eq!(
            settings_secs
                .previous
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Home", "Detail"]
        );
        assert_eq!(
            settings_secs
                .next
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Home"]
        );

        // Reverse search by text inside Settings ("Author Name") matches Settings.
        let filtered = build_screen_drawer_sections(&snap.tokens, Some("Home"), "Author Name");
        assert!(filtered.previous.is_empty());
        assert!(filtered.next.is_empty());
        assert_eq!(filtered.all.len(), 1);
        assert_eq!(filtered.all[0].name, "Settings");
    }

    #[test]
    fn component_drawer_and_ordered_rows_track_exact_section_keys() {
        let rt = notes_runtime();
        let snap = rt.snapshot();

        let secs = build_component_drawer_sections(&snap.tokens, Some("Home"), None, "");
        assert_eq!(secs.used_in_active_screen.len(), 1);
        assert_eq!(secs.used_in_active_screen[0].name, "NotesNavBar");
        assert_eq!(secs.used_in_active_screen[0].used_screen_count, 3);
        assert_eq!(secs.all.len(), 1);

        let ordered = ordered_drawer_rows(
            LeftDrawerKind::Screens,
            &snap.tokens,
            Some("Detail"),
            None,
            "",
        );
        // Each section row has a distinct DrawerRowKey so hovering one never highlights another.
        let prev_home = DrawerRowKey {
            section: DrawerSection::ScreenPrevious,
            target: EditTarget::Screen {
                name: "Home".to_string(),
            },
        };
        let next_home = DrawerRowKey {
            section: DrawerSection::ScreenNext,
            target: EditTarget::Screen {
                name: "Home".to_string(),
            },
        };
        let all_home = DrawerRowKey {
            section: DrawerSection::ScreenAll,
            target: EditTarget::Screen {
                name: "Home".to_string(),
            },
        };
        assert_ne!(prev_home, next_home);
        assert_ne!(next_home, all_home);
        assert_eq!(ordered[0], prev_home);
        assert_eq!(ordered[1], next_home);
        assert!(ordered.contains(&all_home));
    }

    #[test]
    fn studio_client_hover_preview_is_cached_and_restores_selection_on_clear() {
        let rt = notes_runtime();
        let home_snap = rt.snapshot();
        let settings_preview = rt.preview_screen("Settings").expect("preview Settings");

        let mut client = StudioClientState::new("ws://localhost:0/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: home_snap.clone(),
            source: String::new(),
            can_undo: true,
            can_redo: false,
        });
        client.selected_node_id = Some("title".to_string());

        let target = EditTarget::Screen {
            name: "Settings".to_string(),
        };
        assert!(client.set_hover_preview(Some(target.clone())).is_some());
        client.apply_server_message(ServerMessage::TargetPreview {
            target: target.clone(),
            snapshot: settings_preview,
        });
        assert!(client.is_hover_preview_active());
        assert_eq!(
            client.canvas_snapshot().map(|s| s.screen.as_str()),
            Some("Settings")
        );
        // Second hover at same revision hits cache with zero extra server request.
        assert!(client.set_hover_preview(Some(target)).is_none());

        // Clearing hover preview immediately restores live Home snapshot and selection intact.
        client.clear_hover_preview();
        assert!(!client.is_hover_preview_active());
        assert_eq!(
            client.canvas_snapshot().map(|s| s.screen.as_str()),
            Some("Home")
        );
        assert_eq!(client.selected_node_id.as_deref(), Some("title"));
        assert!(client.can_undo);
    }

    #[test]
    fn hover_preview_dwell_delays_until_180ms_and_resets_on_row_switch() {
        let mut dwell = HoverPreviewDwell::default();
        let t0 = std::time::Instant::now();
        let row_a = DrawerRowKey {
            section: DrawerSection::ScreenAll,
            target: EditTarget::Screen {
                name: "Detail".to_string(),
            },
        };
        let row_b = DrawerRowKey {
            section: DrawerSection::ScreenAll,
            target: EditTarget::Screen {
                name: "Settings".to_string(),
            },
        };

        dwell.schedule(row_a.clone(), t0);
        assert!(dwell.is_pending_for(&row_a));
        assert!(
            dwell
                .poll_ready(t0 + std::time::Duration::from_millis(120))
                .is_none()
        );

        // Moving to another row before 180ms replaces the timer so row_a never flashes.
        let t1 = t0 + std::time::Duration::from_millis(120);
        dwell.schedule(row_b.clone(), t1);
        assert!(!dwell.is_pending_for(&row_a));
        assert!(dwell.is_pending_for(&row_b));
        assert!(
            dwell
                .poll_ready(t0 + std::time::Duration::from_millis(200))
                .is_none()
        );
        assert_eq!(
            dwell.poll_ready(t1 + std::time::Duration::from_millis(HOVER_PREVIEW_DWELL_MS)),
            Some(row_b)
        );
        // Fires only once.
        assert!(
            dwell
                .poll_ready(t1 + std::time::Duration::from_millis(HOVER_PREVIEW_DWELL_MS + 50))
                .is_none()
        );

        // Canceling prevents firing.
        dwell.schedule(row_a, t1);
        dwell.cancel();
        assert!(
            dwell
                .poll_ready(t1 + std::time::Duration::from_millis(500))
                .is_none()
        );
    }
}
