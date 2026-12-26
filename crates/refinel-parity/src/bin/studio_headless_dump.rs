//! Headless GPUI layout dump worker for cross-target parity tests.
//!
//! Runs on the OS main thread with a hidden borderless window, renders each
//! requested app/step with the real Studio canvas pipeline, and prints one
//! `@@CASE:<name>:<json>` line per case containing every measured `:id` surface
//! rectangle (`canvas_bounds.origin` relative).

use gpui::{
    App, Application, Bounds, Context, Entity, Render, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, point, prelude::*, px, size,
};
use refinel_core::{ControlInteraction, RenderNode, Runtime, RuntimeSnapshot, parse_app};
use refinel_parity::ahem_font::ahem_ttf_bytes;
use refinel_parity::layout::{LayoutSnapshot, NodeRect, StudioHeadlessInput};
use refinel_studio::backend::StudioClientState;
use refinel_studio::canvas_view::{self, CanvasCallbacks, CanvasRenderOptions, NodeBoundsRegistry};
use refinel_studio::fonts::FontCatalog;
use refinel_studio::text_input::StudioTextInput;
use refinel_studio::theme::ResolvedTheme;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context as TaskContext, Poll, Waker};

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::noop();
    let mut task_cx = TaskContext::from_waker(waker);
    let mut future = std::pin::pin!(future);
    loop {
        match Pin::new(&mut future).poll(&mut task_cx) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

struct HeadlessView {
    client: StudioClientState,
    theme: ResolvedTheme,
    fonts: FontCatalog,
    bounds_reg: Rc<RefCell<NodeBoundsRegistry>>,
    viewport_width: f32,
    viewport_height: f32,
}

impl HeadlessView {
    fn set_tree(&mut self, snapshot: RuntimeSnapshot) {
        self.client.snapshot = Some(snapshot);
    }

    fn collect_rects(&self) -> BTreeMap<String, NodeRect> {
        let reg = self.bounds_reg.borrow();
        let cx0 = reg
            .canvas_bounds
            .map(|b| f32::from(b.origin.x))
            .unwrap_or(0.0) as f64;
        let cy0 = reg
            .canvas_bounds
            .map(|b| f32::from(b.origin.y))
            .unwrap_or(0.0) as f64;
        let mut out = BTreeMap::new();
        for (id, geom) in &reg.nodes {
            if id.is_empty() {
                continue;
            }
            let x = f32::from(geom.bounds.origin.x) as f64 - cx0;
            let y = f32::from(geom.bounds.origin.y) as f64 - cy0;
            let width = f32::from(geom.bounds.size.width) as f64;
            let height = f32::from(geom.bounds.size.height) as f64;
            out.insert(
                id.clone(),
                NodeRect {
                    x,
                    y,
                    width,
                    height,
                },
            );
        }
        out
    }
}

impl Render for HeadlessView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let canvas_tree = if let Some(snapshot) = &self.client.snapshot {
            let callbacks = CanvasCallbacks {
                on_invoke_action: Rc::new(|_, _, _, _| {}),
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
            let text_inputs: HashMap<String, Entity<StudioTextInput>> = HashMap::new();
            let opts = CanvasRenderOptions {
                scope_id: "parity",
                allow_editing: false,
                apply_live_overrides: false,
                root_corner_radius: 0.0,
                hovered_node_id: None,
                hovered_spacing_handle: None,
                active_spacing_drag: None,
                active_drop_preview: None,
                animation_now_ms: Some(0.0),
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
            let root: &RenderNode = &snapshot.tree;
            canvas_view::render_canvas_tree(
                root,
                &self.client,
                &self.theme,
                &self.theme,
                &self.fonts,
                &text_inputs,
                Rc::clone(&self.bounds_reg),
                &opts,
                &callbacks,
            )
        } else {
            div().into_any_element()
        };
        div()
            .w(px(self.viewport_width))
            .h(px(self.viewport_height))
            .child(canvas_tree)
    }
}

fn state_from_runtime(app: &refinel_core::ast::App, runtime: &Runtime) -> BTreeMap<String, String> {
    let mut state = BTreeMap::new();
    for decl in &app.states {
        if let Some(value) = runtime.shared_state().get(&decl.name) {
            state.insert(decl.name.clone(), value.to_display_string());
        }
    }
    for (name, value) in runtime.derived_state() {
        state.insert(name, value.to_display_string());
    }
    state
}

fn main() {
    let input: StudioHeadlessInput =
        serde_json::from_reader(std::io::stdin()).expect("valid StudioHeadlessInput JSON on stdin");
    let viewport_width = input.viewport_width as f32;
    let viewport_height = input.viewport_height as f32;

    Application::new().run(move |cx: &mut App| {
        cx.text_system()
            .add_fonts(vec![Cow::Owned(ahem_ttf_bytes())])
            .expect("register RefinelAhem in GPUI text system");
        let mut font_names = cx.text_system().all_font_names();
        if !font_names.iter().any(|n| n == "RefinelAhem") {
            font_names.push("RefinelAhem".to_string());
        }
        let fonts = FontCatalog::from_names(font_names);
        let theme = ResolvedTheme::for_dark(false);
        let bounds = Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(viewport_width), px(viewport_height)),
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: None,
                appears_transparent: true,
                traffic_light_position: None,
            }),
            focus: false,
            show: false,
            ..Default::default()
        };
        let input = Rc::new(input);
        let _ = cx.open_window(options, move |window, cx| {
            let entity = cx.new(|_cx| HeadlessView {
                client: StudioClientState::new("headless://parity".into(), true),
                theme,
                fonts,
                bounds_reg: Rc::new(RefCell::new(NodeBoundsRegistry::default())),
                viewport_width,
                viewport_height,
            });
            let weak = entity.downgrade();
            let input = Rc::clone(&input);
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(20))
                        .await;
                    for case in &input.cases {
                        let app = parse_app(&case.rfl).expect("parse layout app");
                        let host = refinel_parity::ParityCapabilityHost::new();
                        let mut runtime = Runtime::new(app.clone()).expect("create runtime");
                        block_on(runtime.dispatch_initial_appear(&host)).expect("initial appear");
                        let mut snapshots: Vec<LayoutSnapshot> = Vec::new();
                        for (step_idx, step) in case.steps.iter().enumerate() {
                            match step {
                                refinel_parity::TraceStep::InspectState => {}
                                refinel_parity::TraceStep::Tap { node_id } => {
                                    block_on(runtime.perform_interaction(
                                        ControlInteraction::Tap { node_id },
                                        &host,
                                    ))
                                    .expect("tap interaction");
                                }
                                refinel_parity::TraceStep::ToggleControl { node_id } => {
                                    block_on(runtime.perform_interaction(
                                        ControlInteraction::ToggleControl { node_id },
                                        &host,
                                    ))
                                    .expect("toggle interaction");
                                }
                                refinel_parity::TraceStep::InputText { node_id, value } => {
                                    block_on(runtime.perform_interaction(
                                        ControlInteraction::InputText { node_id, value },
                                        &host,
                                    ))
                                    .expect("input interaction");
                                }
                                refinel_parity::TraceStep::AdvanceTimeMs { ms } => {
                                    block_on(runtime.advance_ticks(*ms as f64, &host))
                                        .expect("advance ticks");
                                }
                            }
                            let snapshot = runtime.snapshot();
                            let state = state_from_runtime(&app, &runtime);
                            let mut rendered = BTreeMap::new();
                            let ok = cx
                                .update(|window, cx| {
                                    weak.update(cx, |view, cx| {
                                        view.set_tree(snapshot);
                                        cx.notify();
                                    })
                                    .ok();
                                    let _ = window.draw(cx);
                                    let _ = window.draw(cx);
                                    if let Ok(rects) =
                                        weak.update(cx, |view, _| view.collect_rects())
                                    {
                                        rendered = rects;
                                    }
                                })
                                .is_ok();
                            if !ok {
                                return;
                            }
                            snapshots.push(LayoutSnapshot {
                                step: step_idx,
                                state,
                                rects: rendered,
                            });
                        }
                        let json =
                            serde_json::to_string(&snapshots).expect("serialize layout snapshots");
                        println!("@@CASE:{}:{}", case.name, json);
                        use std::io::Write;
                        let _ = std::io::stdout().flush();
                    }
                    let _ = cx.update(|_window, cx| cx.quit());
                })
                .detach();
            entity
        });
    });
}
