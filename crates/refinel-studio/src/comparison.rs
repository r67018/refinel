use crate::backend::StudioClientState;
use crate::canvas_view::{self, CanvasCallbacks, CanvasRenderOptions, NodeBoundsRegistry};
use crate::fonts::FontCatalog;
use crate::text_input::StudioTextInput;
use crate::theme::ResolvedTheme;
use crate::widgets;
use gpui::{AnyElement, Entity, FontWeight, Window, div, prelude::*, px};
use refinel_core::RuntimeValue;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub struct ComparisonCallbacks {
    pub on_adopt_variant: Rc<dyn Fn(String, &mut Window, &mut gpui::App)>,
    pub on_invoke_variant_action:
        Rc<dyn Fn(String, String, Vec<RuntimeValue>, &mut Window, &mut gpui::App)>,
}

/// Side-by-side live comparison mode for AI-proposed UI variants.
/// Renders 16px elevated borderless cards with 12px rounded inner canvases, live synced interaction,
/// solid accent `採用` CTA, and ZERO bottom scrollbar artifact.
pub fn render_comparison_workspace(
    client: &StudioClientState,
    theme: &ResolvedTheme,
    preview_theme: &ResolvedTheme,
    fonts: &FontCatalog,
    text_inputs: &HashMap<String, Entity<StudioTextInput>>,
    callbacks: &ComparisonCallbacks,
) -> AnyElement {
    let mut row = div()
        .flex()
        .flex_row()
        .w_full()
        .h_full()
        .gap(px(16.0))
        .px(px(20.0))
        .pt(px(58.0))
        .pb(px(20.0))
        .bg(theme.comparison_bg)
        .overflow_hidden();

    for variant in &client.variants {
        let on_adopt = Rc::clone(&callbacks.on_adopt_variant);
        let vid_adopt = variant.id.clone();

        let on_act = Rc::clone(&callbacks.on_invoke_variant_action);
        let vid_act = variant.id.clone();

        let variant_callbacks = CanvasCallbacks {
            on_invoke_action: Rc::new(move |action, args, window, cx| {
                on_act(vid_act.clone(), action, args, window, cx);
            }),
            on_invoke_event: Rc::new(|_, _, _, _| {}),
            on_set_state: Rc::new(|_, _, _, _| {}),
            on_start_canvas_slider_drag: Rc::new(|_, _, _| {}),
            on_start_long_press: Rc::new(|_, _, _| {}),
            on_toggle_select: Rc::new(|_, _, _| {}),
            on_toggle_date_picker: Rc::new(|_, _, _, _, _| {}),
            on_navigate_date_picker: Rc::new(|_, _, _, _| {}),
            on_toggle_password_visibility: Rc::new(|_, _, _| {}),
            on_select_node: Rc::new(|_, _, _| {}),
            on_edit_text_node: Rc::new(|_, _, _| {}),
            on_right_click_node: Rc::new(|_, _, _, _| {}),
            on_start_node_drag: Rc::new(|_, _, _, _| {}),
            on_start_spacing_drag: Rc::new(|_, _, _, _, _, _| {}),
        };

        let scope = format!("variant:{}", variant.id);
        let opts = CanvasRenderOptions {
            scope_id: &scope,
            allow_editing: false,
            apply_live_overrides: false,
            root_corner_radius: 12.0,
            hovered_node_id: None,
            hovered_spacing_handle: None,
            active_spacing_drag: None,
            active_drop_preview: None,
            animation_now_ms: None,
            animation_starts: None,
            inline_text_edit: None,
            open_select_id: None,
            open_date_picker: None,
            revealed_passwords: None,
            if_transitions: None,
            state_transitions: None,
            prepared: None,
            is_component_preview: false,
            is_ui_test_active: false,
        };
        let bounds_reg = Rc::new(RefCell::new(NodeBoundsRegistry::default()));

        let body_tree = canvas_view::render_canvas_tree(
            &variant.snapshot.tree,
            client,
            preview_theme,
            theme,
            fonts,
            text_inputs,
            bounds_reg,
            &opts,
            &variant_callbacks,
        );

        let card = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(px(16.0))
            .bg(theme.card_surface)
            .shadow(theme.card_shadows(true))
            .overflow_hidden()
            .child(
                // Card Header: variant title + solid accent `採用` CTA (ZERO subtitle!)
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .h(px(48.0))
                    .px(px(14.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .child(variant.title.clone()),
                    )
                    .child(widgets::pill_button(
                        format!("adopt_variant:{}", variant.id),
                        "採用",
                        None,
                        true,
                        true,
                        true,
                        Some(56.0),
                        27.0,
                        12.0,
                        theme,
                        move |window, cx| on_adopt(vid_adopt.clone(), window, cx),
                    )),
            )
            .child(
                // Live interactive inner variant canvas with crisp 12px rounded corners
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px(px(10.0))
                    .pb(px(10.0))
                    .child(
                        div()
                            .w_full()
                            .h_full()
                            .rounded(px(12.0))
                            .bg(preview_theme.canvas_bg)
                            .overflow_hidden()
                            .child(body_tree),
                    ),
            );

        row = row.child(card);
    }

    row.into_any_element()
}
